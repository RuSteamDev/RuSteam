//! Fake Steam for tests: serves both `/json` and the CDP WebSocket on the same port.

use std::net::{Ipv4Addr, SocketAddr};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::Message;

/// Starts the fake Steam. Targets:
/// `Steam` (page, valid), `sw` (not a page), `Bad` (invalid address), `Menu` (page, valid).
///
/// The returned channel receives these records:
/// - `PATH /devtools/page/<id>`: a WebSocket connection was accepted
/// - `CALL <method> <main parameter>`: the expression for `Runtime.evaluate`,
///   the source for `Page.addScriptToEvaluateOnNewDocument`, the identifier for `Page.removeScript…`
/// - `CLOSED`: a WebSocket closed
pub async fn fake_steam() -> (SocketAddr, UnboundedReceiver<String>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let port = addr.port();
    let (tx, rx) = unbounded_channel();

    let body = json!([
        {"id":"1","type":"page","title":"Steam","url":"u1",
         "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/page/1")},
        {"id":"2","type":"service_worker","title":"sw","url":"u2",
         "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/page/2")},
        {"id":"3","type":"page","title":"Bad","url":"u3",
         "webSocketDebuggerUrl": "ws://evil.example:1/devtools/page/3"},
        {"id":"4","type":"page","title":"Menu","url":"u4",
         "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/page/4")}
    ])
    .to_string();

    tokio::spawn(async move {
        let mut script_counter = 0u32;
        while let Ok((mut stream, _)) = listener.accept().await {
            let body = body.clone();
            let tx = tx.clone();
            script_counter += 1;
            let counter = script_counter;
            tokio::spawn(async move {
                let mut peek = [0u8; 16];
                let n = stream.peek(&mut peek).await.unwrap_or(0);
                if peek[..n].starts_with(b"GET /json") {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf).await;
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                    return;
                }
                let path_tx = tx.clone();
                let mut ws = tokio_tungstenite::accept_hdr_async(
                    stream,
                    move |req: &Request, resp: Response| {
                        let _ = path_tx.send(format!("PATH {}", req.uri().path()));
                        Ok(resp)
                    },
                )
                .await
                .unwrap();
                while let Some(Ok(Message::Text(text))) = ws.next().await {
                    let req: Value = serde_json::from_str(&text).unwrap();
                    let method = req["method"].as_str().unwrap_or("");
                    let params = &req["params"];
                    let main = params["expression"]
                        .as_str()
                        .or_else(|| params["source"].as_str())
                        .or_else(|| params["identifier"].as_str())
                        .unwrap_or("");
                    let _ = tx.send(format!("CALL {method} {main}"));

                    let result = match method {
                        "Runtime.evaluate" => json!({"result": {"value": true}}),
                        "Page.addScriptToEvaluateOnNewDocument" => {
                            json!({"identifier": format!("S{counter}")})
                        }
                        _ => json!({}),
                    };
                    let reply = json!({"id": req["id"], "result": result});
                    let _ = ws.send(Message::text(reply.to_string())).await;
                    if method == "Runtime.addBinding" {
                        let call = json!({
                            "method": "Runtime.bindingCalled",
                            "params": {
                                "name": params["name"],
                                "payload": "{\"id\":1,\"cmd\":\"ping\",\"args\":null}",
                            },
                        });
                        let _ = ws.send(Message::text(call.to_string())).await;
                    }
                }
                let _ = tx.send("CLOSED".to_string());
            });
        }
    });
    (addr, rx)
}
