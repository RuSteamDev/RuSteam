//! Chrome DevTools Protocol client: target list and a session attached to a single target.
//!
//! Talks only to `127.0.0.1`. WebSocket addresses reported by the browser are
//! never used without validation.

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{client_async, WebSocketStream};

use crate::error::CdpError;

const IO_TIMEOUT: Duration = Duration::from_secs(3);
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HTTP_BYTES: u64 = 1024 * 1024;

/// A CEF target (window/page) from the `/json` list.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(rename = "webSocketDebuggerUrl", default)]
    ws_url: Option<String>,
}

impl Target {
    /// The target's WebSocket address; only the `ws://127.0.0.1:<port>/devtools/page/…` form is accepted.
    pub fn debugger_url(&self, port: u16) -> Option<&str> {
        let url = self.ws_url.as_deref()?;
        let prefix = format!("ws://127.0.0.1:{port}/devtools/page/");
        let rest = url.strip_prefix(&prefix)?;
        let valid = !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        valid.then_some(url)
    }

    pub fn is_page(&self) -> bool {
        self.kind == "page"
    }
}

fn parse_event(message: &Value) -> Option<Event> {
    Some(Event {
        method: message.get("method")?.as_str()?.to_string(),
        params: message.get("params").cloned().unwrap_or(Value::Null),
    })
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

async fn connect_tcp(addr: SocketAddr) -> Result<TcpStream, CdpError> {
    match timeout(IO_TIMEOUT, TcpStream::connect(addr)).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(source)) => Err(CdpError::Connect { addr, source }),
        Err(_) => Err(CdpError::Timeout("while connecting")),
    }
}

/// Fetches the target list with `GET /json`.
pub async fn list_targets(port: u16) -> Result<Vec<Target>, CdpError> {
    list_targets_at(local(port)).await
}

pub(crate) async fn list_targets_at(addr: SocketAddr) -> Result<Vec<Target>, CdpError> {
    let body = http_get(addr, "/json").await?;
    Ok(serde_json::from_slice(&body)?)
}

async fn http_get(addr: SocketAddr, path: &str) -> Result<Vec<u8>, CdpError> {
    let mut stream = connect_tcp(addr).await?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        addr.port()
    );

    // Steam doesn't close the connection even when `Connection: close` is requested, so
    // instead of waiting for EOF we read `Content-Length` bytes of body.
    let exchange = async {
        stream.write_all(request.as_bytes()).await?;
        let mut raw = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(split) = find_header_end(&raw) {
                let head = parse_head(&raw[..split])?;
                if let Some(len) = head.content_length {
                    if raw.len() - (split + 4) >= len {
                        return Ok(raw[split + 4..split + 4 + len].to_vec());
                    }
                }
            }
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&chunk[..n]);
            if raw.len() as u64 > MAX_HTTP_BYTES {
                return Err(CdpError::Http("response too large"));
            }
        }
        // If the server closed the connection: when the headers are complete, treat the rest as the body.
        let split = find_header_end(&raw).ok_or(CdpError::Http("end of headers not found"))?;
        let head = parse_head(&raw[..split])?;
        let body = &raw[split + 4..];
        if head.content_length.is_some_and(|len| body.len() < len) {
            return Err(CdpError::Http("response body is truncated"));
        }
        Ok(body.to_vec())
    };
    timeout(IO_TIMEOUT, exchange)
        .await
        .map_err(|_| CdpError::Timeout("while waiting for the HTTP response"))?
}

struct Head {
    content_length: Option<usize>,
}

fn find_header_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_head(head: &[u8]) -> Result<Head, CdpError> {
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    let mut lines = head.lines();
    // Status line: `HTTP/1.1 200 OK`; the code must be the second token.
    if lines.next().and_then(|l| l.split_whitespace().nth(1)) != Some("200") {
        return Err(CdpError::Http("status code is not 200"));
    }
    let mut content_length = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim() {
            "content-length" => {
                let len: usize = value
                    .trim()
                    .parse()
                    .map_err(|_| CdpError::Http("invalid Content-Length"))?;
                if len as u64 > MAX_HTTP_BYTES {
                    return Err(CdpError::Http("response too large"));
                }
                if content_length.is_some_and(|prev| prev != len) {
                    return Err(CdpError::Http("conflicting Content-Length headers"));
                }
                content_length = Some(len);
            }
            "transfer-encoding" if value.contains("chunked") => {
                return Err(CdpError::Http("chunked responses are not supported"));
            }
            _ => {}
        }
    }
    Ok(Head { content_length })
}

/// A CDP session open to a single target.
/// A CDP event coming from the target (e.g. `Runtime.bindingCalled`).
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub method: String,
    pub params: Value,
}

/// Upper bound on events received while waiting in `call`; when exceeded, the oldest is dropped.
const MAX_QUEUED_EVENTS: usize = 256;

pub struct Session {
    ws: WebSocketStream<TcpStream>,
    next_id: u64,
    events: VecDeque<Event>,
}

impl Session {
    /// Connects to the target. The address must have the form `ws://127.0.0.1:<port>/devtools/page/<id>`.
    pub async fn connect(ws_url: &str, port: u16) -> Result<Self, CdpError> {
        let prefix = format!("ws://127.0.0.1:{port}/devtools/page/");
        if !ws_url.starts_with(&prefix) {
            return Err(CdpError::InvalidWsUrl(ws_url.to_string()));
        }
        let stream = connect_tcp(local(port)).await?;
        let (ws, _) = timeout(IO_TIMEOUT, client_async(ws_url, stream))
            .await
            .map_err(|_| CdpError::Timeout("WebSocket handshake"))??;
        Ok(Self {
            ws,
            next_id: 1,
            events: VecDeque::new(),
        })
    }

    /// Sends a CDP command and returns the `result` field of the matching reply.
    /// Event messages arriving in between are queued (see `next_event`).
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, CdpError> {
        let id = self.next_id;
        self.next_id += 1;

        let request = json!({ "id": id, "method": method, "params": params });

        let wait = async {
            // Sending is inside the timeout too: a peer that stops reading must not hang us.
            self.ws.send(Message::text(request.to_string())).await?;
            loop {
                match self.ws.next().await {
                    None | Some(Ok(Message::Close(_))) => return Err(CdpError::Closed),
                    Some(Err(e)) => return Err(e.into()),
                    Some(Ok(Message::Text(text))) => {
                        let reply: Value = serde_json::from_str(&text)?;
                        match reply.get("id").and_then(Value::as_u64) {
                            Some(reply_id) if reply_id == id => {}
                            Some(_) => continue,
                            None => {
                                if let Some(event) = parse_event(&reply) {
                                    if self.events.len() >= MAX_QUEUED_EVENTS {
                                        self.events.pop_front();
                                    }
                                    self.events.push_back(event);
                                }
                                continue;
                            }
                        }
                        if let Some(err) = reply.get("error") {
                            return Err(CdpError::Protocol {
                                code: err.get("code").and_then(Value::as_i64).unwrap_or(0),
                                message: err
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                            });
                        }
                        return Ok(reply.get("result").cloned().unwrap_or(Value::Null));
                    }
                    Some(Ok(_)) => {}
                }
            }
        };
        timeout(CALL_TIMEOUT, wait)
            .await
            .map_err(|_| CdpError::Timeout("while waiting for the CDP reply"))?
    }

    /// Returns the next event, or `None` if the connection closed (target closed, Steam exited).
    /// Events received during `call` are not lost; they are returned first.
    pub async fn next_event(&mut self) -> Option<Event> {
        if let Some(event) = self.events.pop_front() {
            return Some(event);
        }
        loop {
            match self.ws.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return None,
                Some(Ok(Message::Text(text))) => {
                    if let Some(event) = serde_json::from_str::<Value>(&text)
                        .ok()
                        .filter(|v| v.get("id").is_none())
                        .and_then(|v| parse_event(&v))
                    {
                        return Some(event);
                    }
                }
                Some(Ok(_)) => {}
            }
        }
    }

    /// Runs a JS expression in the page and returns its value. Returns `CdpError::Script` if the script throws.
    pub async fn evaluate(&mut self, expression: &str) -> Result<Value, CdpError> {
        self.eval(expression, false).await
    }

    /// Like `evaluate`, but if the expression returns a `Promise`, waits for its result.
    pub async fn evaluate_awaited(&mut self, expression: &str) -> Result<Value, CdpError> {
        self.eval(expression, true).await
    }

    async fn eval(&mut self, expression: &str, await_promise: bool) -> Result<Value, CdpError> {
        let result = self
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": await_promise,
                }),
            )
            .await?;
        if let Some(details) = result.get("exceptionDetails") {
            let text = details
                .pointer("/exception/description")
                .or_else(|| details.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            return Err(CdpError::Script(text.to_string()));
        }
        Ok(result
            .pointer("/result/value")
            .cloned()
            .unwrap_or(Value::Null))
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    /// Fake HTTP server that returns a fixed body for `/json`.
    pub async fn serve_http(body: String) -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        addr
    }

    /// Fake CDP target. Sends an event message before each command.
    /// Returns a script error if the `Runtime.evaluate` expression contains `boom`, and a protocol error for the `fail` method.
    /// Received expressions are handed out through the `Sender`.
    pub async fn serve_ws(expressions: tokio::sync::mpsc::UnboundedSender<String>) -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let expressions = expressions.clone();
                tokio::spawn(async move {
                    let mut ws = accept_async(stream).await.unwrap();
                    while let Some(Ok(Message::Text(text))) = ws.next().await {
                        let req: Value = serde_json::from_str(&text).unwrap();
                        let id = req["id"].clone();
                        let method = req["method"].as_str().unwrap_or("");
                        let _ = ws
                            .send(Message::text(json!({"method": "Some.event"}).to_string()))
                            .await;

                        let reply = match method {
                            "fail" => {
                                json!({"id": id, "error": {"code": -32601, "message": "not found"}})
                            }
                            "Runtime.evaluate" => {
                                let expr = req["params"]["expression"].as_str().unwrap_or("");
                                let _ = expressions.send(expr.to_string());
                                if expr.contains("boom") {
                                    json!({"id": id, "result": {"exceptionDetails": {
                                        "text": "Uncaught",
                                        "exception": {"description": "Error: boom"}}}})
                                } else {
                                    json!({"id": id, "result": {"result": {"type": "boolean", "value": true}}})
                                }
                            }
                            _ => json!({"id": id, "result": {}}),
                        };
                        let _ = ws.send(Message::text(reply.to_string())).await;
                    }
                });
            }
        });
        addr
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    fn target(ws_url: Option<&str>) -> Target {
        Target {
            id: "A".into(),
            kind: "page".into(),
            title: "t".into(),
            url: "u".into(),
            ws_url: ws_url.map(String::from),
        }
    }

    #[test]
    fn accepts_only_local_page_urls_on_expected_port() {
        let ok = "ws://127.0.0.1:8080/devtools/page/ABC-123_x";
        assert_eq!(target(Some(ok)).debugger_url(8080), Some(ok));
        assert_eq!(target(Some(ok)).debugger_url(9999), None);
        assert_eq!(target(None).debugger_url(8080), None);
        for bad in [
            "ws://evil.example:8080/devtools/page/A",
            "ws://127.0.0.1:8080/devtools/browser/A",
            "ws://127.0.0.1:8080/devtools/page/",
            "ws://127.0.0.1:8080/devtools/page/../x",
            "wss://127.0.0.1:8080/devtools/page/A",
        ] {
            assert_eq!(target(Some(bad)).debugger_url(8080), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn lists_targets_from_json() {
        let body = r#"[
          {"id":"1","type":"page","title":"Steam","url":"about:blank?x",
           "webSocketDebuggerUrl":"ws://127.0.0.1:8080/devtools/page/1"},
          {"id":"2","type":"service_worker","title":"","url":"u"}
        ]"#;
        let addr = serve_http(body.to_string()).await;
        let targets = list_targets_at(addr).await.unwrap();
        assert_eq!(targets.len(), 2);
        assert!(targets[0].is_page());
        assert!(!targets[1].is_page());
        assert_eq!(targets[1].debugger_url(8080), None);
    }

    /// Like the real Steam: sends `Content-Length:` (without a space) and keeps the connection open.
    #[tokio::test]
    async fn reads_by_content_length_when_server_keeps_connection_open() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf).await;
            let body = "[]";
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length:{}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let started = std::time::Instant::now();
        assert!(list_targets_at(addr).await.unwrap().is_empty());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// Serves each chunk as a separate write (with a pause), then keeps the socket open.
    async fn serve_raw(chunks: Vec<Vec<u8>>) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf).await;
            for chunk in chunks {
                let _ = stream.write_all(&chunk).await;
                let _ = stream.flush().await;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        addr
    }

    #[tokio::test]
    async fn header_case_and_split_reads_are_handled() {
        let addr = serve_raw(vec![
            b"HTTP/1.1 200 OK\r\nCONTENT-LENGTH :  2 \r\n\r".to_vec(),
            b"\n[".to_vec(),
            b"]".to_vec(),
        ])
        .await;
        assert!(list_targets_at(addr).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn oversized_or_invalid_content_length_is_rejected_quickly() {
        for value in [
            "99999999999999999999999",
            "18446744073709551615",
            "5000000",
            "abc",
        ] {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {value}\r\n\r\n[");
            let addr = serve_raw(vec![head.into_bytes()]).await;
            let started = std::time::Instant::now();
            assert!(
                matches!(list_targets_at(addr).await, Err(CdpError::Http(_))),
                "{value}"
            );
            assert!(started.elapsed() < Duration::from_secs(2), "{value}");
        }
    }

    #[tokio::test]
    async fn non_200_status_is_rejected() {
        for status in [
            "HTTP/1.1 500 Internal Server Error 200",
            "HTTP/1.1 404 Not Found",
        ] {
            let reply = format!("{status}\r\nContent-Length: 2\r\n\r\n[]");
            let addr = serve_raw(vec![reply.into_bytes()]).await;
            assert!(matches!(
                list_targets_at(addr).await,
                Err(CdpError::Http(_))
            ));
        }
    }

    #[tokio::test]
    async fn truncated_body_on_close_is_an_error() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n[{")
                .await;
        });
        assert!(matches!(
            list_targets_at(addr).await,
            Err(CdpError::Http("response body is truncated"))
        ));
    }

    #[tokio::test]
    async fn stalled_headers_time_out() {
        let addr = serve_raw(vec![b"HTTP/1.1 200 OK\r\nContent-Len".to_vec()]).await;
        assert!(matches!(
            list_targets_at(addr).await,
            Err(CdpError::Timeout(_))
        ));
    }

    #[tokio::test]
    async fn invalid_json_is_an_error() {
        let addr = serve_http("this is not json".into()).await;
        assert!(matches!(
            list_targets_at(addr).await,
            Err(CdpError::Json(_))
        ));
    }

    #[tokio::test]
    async fn closed_port_is_connect_error() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        assert!(matches!(
            list_targets_at(addr).await,
            Err(CdpError::Connect { .. })
        ));
    }

    async fn session_to(addr: SocketAddr, path: &str) -> Session {
        let stream = connect_tcp(addr).await.unwrap();
        let url = format!("ws://127.0.0.1:{}{path}", addr.port());
        let (ws, _) = client_async(url, stream).await.unwrap();
        Session {
            ws,
            next_id: 1,
            events: VecDeque::new(),
        }
    }

    #[tokio::test]
    async fn call_skips_events_and_matches_ids() {
        let (tx, _rx) = unbounded_channel();
        let addr = serve_ws(tx).await;
        let mut s = session_to(addr, "/devtools/page/A").await;

        assert_eq!(s.call("Any.method", json!({})).await.unwrap(), json!({}));
        assert_eq!(s.evaluate("1+1").await.unwrap(), json!(true));
    }

    #[tokio::test]
    async fn events_seen_during_a_call_are_queued_not_lost() {
        let (tx, _rx) = unbounded_channel();
        let addr = serve_ws(tx).await;
        let mut s = session_to(addr, "/devtools/page/A").await;

        // The fake target sends `Some.event` before every reply.
        s.call("Any.method", json!({})).await.unwrap();
        let event = s
            .next_event()
            .await
            .expect("event must come from the queue");
        assert_eq!(event.method, "Some.event");
    }

    #[tokio::test]
    async fn protocol_and_script_errors_are_reported() {
        let (tx, _rx) = unbounded_channel();
        let addr = serve_ws(tx).await;
        let mut s = session_to(addr, "/devtools/page/A").await;

        assert!(matches!(
            s.call("fail", json!({})).await,
            Err(CdpError::Protocol { code: -32601, .. })
        ));
        match s.evaluate("boom").await {
            Err(CdpError::Script(msg)) => assert!(msg.contains("boom")),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[tokio::test]
    async fn call_fails_with_closed_when_target_drops_mid_call() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let _ = ws.next().await;
            drop(ws);
        });
        let mut s = session_to(addr, "/devtools/page/A").await;
        let err = s.call("Any.method", json!({})).await.unwrap_err();
        assert!(
            matches!(err, CdpError::Closed | CdpError::WebSocket(_)),
            "{err:?}"
        );
        assert!(s.next_event().await.is_none());
    }

    #[tokio::test]
    async fn connect_rejects_foreign_urls_without_connecting() {
        let err = Session::connect("ws://evil.example:1/devtools/page/A", 1)
            .await
            .err()
            .unwrap();
        assert!(matches!(err, CdpError::InvalidWsUrl(_)));
    }
}
