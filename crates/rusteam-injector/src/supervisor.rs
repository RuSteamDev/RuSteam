//! The loop that stays attached to Steam and keeps applying the CSS.
//!
//! - Scans Steam's page targets at regular intervals and attaches to newly opened windows.
//! - On each target, applies the CSS immediately and also registers it as a "new document"
//!   script, so the CSS comes back even when the page reloads (Steam drops the
//!   registration when the connection closes).
//! - When the CSS changes (live reload), all attached targets are updated.
//! - On shutdown, undoes everything RuSteam added.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{interval, timeout, MissedTickBehavior};
use tracing::{debug, info, warn};

use crate::bridge::{parse_request, reply_script, Bridge, BINDING_NAME};
use crate::cdp::{list_targets_at, Session};
use crate::error::CdpError;
use crate::payload::{apply_source, persistent_source, remove_source, Payload, WindowRole};
use crate::webpalette::{self, WebPalette};

/// Content to apply. If `None` (or empty), everything RuSteam added is removed.
pub type Css = Option<Arc<Payload>>;

const POLL_INTERVAL: Duration = Duration::from_secs(1);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(4);

/// Title of the main Steam window; the UI and bridge are only set up here.
const MAIN_WINDOW_TITLE: &str = "Steam";

/// Title of the popup behind the top-left "Steam" menu; it gets the RuSteam menu entry.
const STEAM_MENU_TITLE: &str = "Steam Root Menu";

/// Runs until stopped. When `shutdown` becomes `true` (or the sender is dropped),
/// it detaches from all targets and returns.
pub async fn run(
    port: u16,
    css: watch::Receiver<Css>,
    shutdown: watch::Receiver<bool>,
    bridge: Option<Arc<dyn Bridge>>,
) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    run_at(addr, POLL_INTERVAL, css, shutdown, bridge).await;
}

pub(crate) async fn run_at(
    addr: SocketAddr,
    poll: Duration,
    css: watch::Receiver<Css>,
    mut shutdown: watch::Receiver<bool>,
    bridge: Option<Arc<dyn Bridge>>,
) {
    let port = addr.port();
    let mut tasks: HashMap<String, JoinHandle<()>> = HashMap::new();
    let mut ticker = interval(poll);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut connected = false;

    // `changed()` only reports changes after this receiver was created; a value that is
    // already `true` (stop requested before we started) must not be missed.
    while !*shutdown.borrow() {
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = ticker.tick() => {}
        }
        tasks.retain(|_, handle| !handle.is_finished());

        // Connecting to a closed port can take seconds; shutdown must not wait for it.
        let listed = tokio::select! {
            listed = list_targets_at(addr) => listed,
            _ = shutdown.changed() => break,
        };
        match listed {
            Ok(targets) => {
                if !connected {
                    info!(port, "Connected to the Steam debug port");
                    connected = true;
                }
                for target in targets.iter().filter(|t| t.is_page()) {
                    if tasks.contains_key(&target.id) {
                        continue;
                    }
                    let Some(url) = target.debugger_url(port) else {
                        continue;
                    };
                    let handle = tokio::spawn(attach(
                        url.to_string(),
                        Window {
                            title: target.title.clone(),
                            role: window_role(&target.title, &target.url),
                            web_palette: webpalette::wanted(&target.url),
                        },
                        port,
                        css.clone(),
                        shutdown.clone(),
                        bridge.clone(),
                    ));
                    tasks.insert(target.id.clone(), handle);
                }
            }
            Err(e) => {
                if connected {
                    info!(error = %e, "Steam debug port closed; waiting for it again");
                    connected = false;
                } else {
                    debug!(error = %e, "Steam debug port not ready yet");
                }
            }
        }
    }

    // Wait for all targets together: each one may need several seconds to revert when Steam
    // is unresponsive, and waiting one after another would multiply the delay by the number
    // of windows. Whatever is still running after the grace period is aborted.
    let mut handles: Vec<_> = tasks.into_values().collect();
    let all_done = futures_util::future::join_all(handles.iter_mut());
    if timeout(SHUTDOWN_GRACE, all_done).await.is_err() {
        warn!("Some Steam windows did not detach in time; giving up on them");
        for handle in &handles {
            handle.abort();
        }
    }
}

/// Decides what a window gets from its title. A web page can set any title, so a page that is
/// loaded from the web (steamcommunity.com, the store, ...) never gets the bridge or the UI.
/// Steam's own windows are listed with an `about:blank?...` or `steamloopback.host` URL.
fn window_role(title: &str, url: &str) -> WindowRole {
    let from_web = url.starts_with("http://")
        || (url.starts_with("https://") && !url.starts_with("https://steamloopback.host/"));
    match title {
        _ if from_web => WindowRole::Other,
        MAIN_WINDOW_TITLE => WindowRole::Main,
        STEAM_MENU_TITLE => WindowRole::SteamMenu,
        _ => WindowRole::Other,
    }
}

/// What is known about a target when RuSteam attaches to it.
struct Window {
    title: String,
    role: WindowRole,
    /// A web page whose cross-origin stylesheets are themed through the CSS domain.
    web_palette: bool,
}

async fn attach(
    url: String,
    window: Window,
    port: u16,
    mut css: watch::Receiver<Css>,
    mut shutdown: watch::Receiver<bool>,
    bridge: Option<Arc<dyn Bridge>>,
) {
    let Window {
        title,
        role,
        web_palette,
    } = window;
    if *shutdown.borrow() {
        return;
    }
    let mut session = match Session::connect(&url, port).await {
        Ok(session) => session,
        Err(e) => {
            debug!(target = %title, error = %e, "could not connect to target");
            return;
        }
    };
    let mut script_id = None;

    // The Page domain must be enabled for "new document" scripts to run.
    if let Err(e) = session.call("Page.enable", json!({})).await {
        debug!(target = %title, error = %e, "Page.enable failed");
    }

    // The bridge exists only in the main window: the page can call `window.rusteamBridge(...)`.
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<String>();
    let bridge = bridge.filter(|_| role == WindowRole::Main);
    if bridge.is_some() {
        for (method, params) in [
            ("Runtime.enable", json!({})),
            ("Runtime.addBinding", json!({ "name": BINDING_NAME })),
        ] {
            if let Err(e) = session.call(method, params).await {
                warn!(target = %title, error = %e, method, "could not set up bridge");
            }
        }
    }

    let current = css.borrow_and_update().clone();
    match apply(&mut session, &mut script_id, current.as_deref(), role).await {
        Ok(()) => debug!(target = %title, "attached to target"),
        Err(e) => warn!(target = %title, error = %e, "could not apply CSS"),
    }
    let mut web = WebPalette::default();
    if web_palette {
        web.sync(&mut session, has_palette(current.as_deref()))
            .await;
    }

    let mut css_fixed = false;
    loop {
        tokio::select! {
            event = session.next_event() => {
                let Some(event) = event else {
                    debug!(target = %title, "target closed");
                    return;
                };
                if let Some(bridge) = &bridge {
                    dispatch_binding_call(bridge, &event, &reply_tx);
                }
                web.on_event(&mut session, &event).await;
            }
            Some(script) = reply_rx.recv() => {
                if let Err(e) = session.evaluate(&script).await {
                    debug!(target = %title, error = %e, "could not deliver reply to the UI");
                }
            }
            changed = css.changed(), if !css_fixed => {
                // If the sender was dropped, the CSS will never change again; we stay attached to the target.
                if changed.is_err() {
                    css_fixed = true;
                    continue;
                }
                let current = css.borrow_and_update().clone();
                // Not raced against `shutdown`: dropping `apply` between registering the
                // persistent script and storing its id would leave that script in the page for
                // good. A stuck update is bounded by SHUTDOWN_GRACE in `run_at`.
                if let Err(e) =
                    apply(&mut session, &mut script_id, current.as_deref(), role).await
                {
                    warn!(target = %title, error = %e, "could not update CSS");
                }
                if web_palette {
                    web.sync(&mut session, has_palette(current.as_deref())).await;
                }
            }
            _ = shutdown.changed() => {
                web.stop(&mut session).await;
                cleanup(&mut session, &mut script_id).await;
                debug!(target = %title, "reverted");
                return;
            }
        }
    }
}

fn has_palette(payload: Option<&Payload>) -> bool {
    payload.is_some_and(|p| {
        p.palette
            .as_ref()
            .is_some_and(|palette| !palette.is_empty())
    })
}

/// Deletes the previous registration, then both applies the new CSS and registers it for new documents.
async fn apply(
    session: &mut Session,
    script_id: &mut Option<String>,
    payload: Option<&Payload>,
    role: WindowRole,
) -> Result<(), CdpError> {
    forget_script(session, script_id).await;

    let Some(payload) = payload.filter(|p| !p.is_empty()) else {
        session.evaluate(&remove_source()).await?;
        return Ok(());
    };

    let registration = session
        .call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": persistent_source(payload, role)? }),
        )
        .await;
    match registration {
        Ok(reply) => {
            *script_id = reply
                .get("identifier")
                .and_then(Value::as_str)
                .map(String::from);
        }
        // If the target doesn't support this command, we continue with immediate application only.
        Err(CdpError::Protocol { code, message }) => {
            debug!(code, message, "could not register persistent script");
        }
        Err(e) => return Err(e),
    }
    session.evaluate(&apply_source(payload, role)?).await?;
    Ok(())
}

/// Handles a `Runtime.bindingCalled` event as a task; the reply comes back through `reply_tx`.
fn dispatch_binding_call(
    bridge: &Arc<dyn Bridge>,
    event: &crate::cdp::Event,
    reply_tx: &mpsc::UnboundedSender<String>,
) {
    if event.method != "Runtime.bindingCalled"
        || event.params.get("name").and_then(Value::as_str) != Some(BINDING_NAME)
    {
        return;
    }
    let Some(payload) = event.params.get("payload").and_then(Value::as_str) else {
        return;
    };
    let request = match parse_request(payload) {
        Ok(request) => request,
        Err(reason) => {
            debug!(reason, "ignored invalid bridge request");
            return;
        }
    };
    let future = bridge.handle(request.command, request.args);
    let reply_tx = reply_tx.clone();
    tokio::spawn(async move {
        let result = future.await;
        let _ = reply_tx.send(reply_script(request.id, &result));
    });
}

async fn forget_script(session: &mut Session, script_id: &mut Option<String>) {
    if let Some(id) = script_id.take() {
        let _ = session
            .call(
                "Page.removeScriptToEvaluateOnNewDocument",
                json!({ "identifier": id }),
            )
            .await;
    }
}

async fn cleanup(session: &mut Session, script_id: &mut Option<String>) {
    forget_script(session, script_id).await;
    let _ = session.evaluate(&remove_source()).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::fake_steam;
    use tokio::sync::mpsc::UnboundedReceiver;
    use tokio::time::sleep;

    const FAST: Duration = Duration::from_millis(30);

    /// Waits until the first record satisfying `pred`; also returns the other records seen.
    async fn wait_for(
        rx: &mut UnboundedReceiver<String>,
        what: &str,
        pred: impl Fn(&str) -> bool,
    ) -> Vec<String> {
        let mut seen = Vec::new();
        let result = timeout(Duration::from_secs(5), async {
            while let Some(msg) = rx.recv().await {
                let hit = pred(&msg);
                seen.push(msg);
                if hit {
                    return true;
                }
            }
            false
        })
        .await;
        assert!(
            matches!(result, Ok(true)),
            "expected record never arrived: {what}; seen: {seen:?}"
        );
        seen
    }

    fn css(text: &str) -> Css {
        Some(Arc::new(Payload {
            css: text.to_string(),
            block_video: false,
            ui: false,
            palette: None,
        }))
    }

    #[tokio::test]
    async fn attaches_applies_updates_and_cleans_up() {
        let (addr, mut rx) = fake_steam().await;
        let (css_tx, css_rx) = watch::channel(css("a{color:red}"));
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_at(addr, FAST, css_rx, stop_rx, None));

        // Initial apply: persistent registration + immediate application for the two valid pages.
        let seen = wait_for(&mut rx, "initial apply", |m| {
            m.starts_with("CALL Runtime.evaluate") && m.contains("a{color:red}")
        })
        .await;
        assert!(seen.iter().any(
            |m| m.starts_with("CALL Page.addScriptToEvaluateOnNewDocument")
                && m.contains("a{color:red}")
        ));

        // Live reload: the old registration is deleted and a new one is added.
        css_tx.send(css("b{color:blue}")).unwrap();
        let seen = wait_for(&mut rx, "update", |m| {
            m.starts_with("CALL Runtime.evaluate") && m.contains("b{color:blue}")
        })
        .await;
        assert!(seen
            .iter()
            .any(|m| m.starts_with("CALL Page.removeScriptToEvaluateOnNewDocument S")));
        assert!(seen.iter().any(
            |m| m.starts_with("CALL Page.addScriptToEvaluateOnNewDocument")
                && m.contains("b{color:blue}")
        ));

        // Shutdown: the registration is deleted and the <style> is removed.
        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        let mut rest = Vec::new();
        while let Ok(m) = rx.try_recv() {
            rest.push(m);
        }
        assert!(rest
            .iter()
            .any(|m| m.starts_with("CALL Page.removeScriptToEvaluateOnNewDocument S")));
        assert!(rest
            .iter()
            .any(|m| m.starts_with("CALL Runtime.evaluate") && m.contains(".remove()")));
    }

    #[tokio::test]
    async fn connects_each_page_only_once_and_skips_invalid_targets() {
        let (addr, mut rx) = fake_steam().await;
        let (_css_tx, css_rx) = watch::channel(css("x{}"));
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_at(addr, FAST, css_rx, stop_rx, None));

        // Let a few scan rounds pass.
        tokio::time::sleep(FAST * 10).await;
        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();

        let mut paths = Vec::new();
        while let Ok(m) = rx.try_recv() {
            if let Some(p) = m.strip_prefix("PATH ") {
                paths.push(p.to_string());
            }
        }
        paths.sort();
        assert_eq!(paths, ["/devtools/page/1", "/devtools/page/4"]);
    }

    #[tokio::test]
    async fn stays_attached_and_cleans_up_when_css_sender_is_dropped() {
        let (addr, mut rx) = fake_steam().await;
        let (css_tx, css_rx) = watch::channel(css("x{}"));
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_at(addr, FAST, css_rx, stop_rx, None));
        wait_for(&mut rx, "initial apply", |m| {
            m.contains("CALL Runtime.evaluate")
        })
        .await;

        drop(css_tx);
        tokio::time::sleep(FAST * 5).await;
        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();

        let mut all = Vec::new();
        while let Ok(m) = rx.try_recv() {
            all.push(m);
        }
        assert!(
            all.iter()
                .any(|m| m.starts_with("CALL Runtime.evaluate") && m.contains(".remove()")),
            "must revert on shutdown: {all:?}"
        );
    }

    #[tokio::test]
    async fn video_block_only_payload_is_registered_without_css() {
        let (addr, mut rx) = fake_steam().await;
        let payload = Payload {
            css: String::new(),
            block_video: true,
            ui: false,
            palette: None,
        };
        let (_css_tx, css_rx) = watch::channel(Some(Arc::new(payload)));
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_at(addr, FAST, css_rx, stop_rx, None));

        let seen = wait_for(&mut rx, "persistent registration", |m| {
            m.starts_with("CALL Page.addScriptToEvaluateOnNewDocument")
        })
        .await;
        let reg = seen.last().unwrap();
        assert!(reg.contains("videoBlock = {"));
        assert!(
            !reg.contains("createElement"),
            "no style must be added when there is no CSS"
        );

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    struct Echo;
    impl Bridge for Echo {
        fn handle(
            &self,
            command: String,
            _args: Value,
        ) -> futures_util::future::BoxFuture<'static, crate::bridge::BridgeResult> {
            Box::pin(async move { Ok(json!({ "echo": command })) })
        }
    }

    #[tokio::test]
    async fn bridge_calls_from_the_main_window_are_answered_and_menus_get_no_bridge() {
        let (addr, mut rx) = fake_steam().await;
        let payload = Payload {
            css: String::new(),
            block_video: false,
            ui: true,
            palette: None,
        };
        let (_css_tx, css_rx) = watch::channel(Some(Arc::new(payload)));
        let (stop_tx, stop_rx) = watch::channel(false);
        let bridge: Arc<dyn Bridge> = Arc::new(Echo);
        let task = tokio::spawn(run_at(addr, FAST, css_rx, stop_rx, Some(bridge)));

        let seen = wait_for(&mut rx, "bridge reply", |m| {
            m.starts_with("CALL Runtime.evaluate") && m.contains("onReply(1, true, JSON.parse(")
        })
        .await;
        assert!(seen.last().unwrap().contains("echo"));
        assert!(seen.last().unwrap().contains("ping"));

        // No binding must be added for other windows (Menu): collect all records.
        sleep(FAST * 6).await;
        let mut all = seen;
        while let Ok(m) = rx.try_recv() {
            all.push(m);
        }
        let bindings = all
            .iter()
            .filter(|m| m.starts_with("CALL Runtime.addBinding"))
            .count();
        assert_eq!(bindings, 1, "main window only: {all:?}");

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn a_web_page_cannot_get_the_bridge_by_naming_itself_steam() {
        use WindowRole::*;
        let loopback = "https://steamloopback.host/index.html?x=1";
        let blank = "about:blank?createflags=274";
        assert_eq!(window_role("Steam", blank), Main);
        assert_eq!(window_role("Steam", loopback), Main);
        assert_eq!(window_role("Steam", "u1"), Main);
        assert_eq!(window_role("Steam Root Menu", blank), SteamMenu);
        for url in [
            "https://steamcommunity.com/",
            "https://store.steampowered.com/app/10",
            "http://127.0.0.1/",
            "https://steamloopback.host.evil.example/",
        ] {
            assert_eq!(window_role("Steam", url), Other, "{url}");
            assert_eq!(window_role("Steam Root Menu", url), Other, "{url}");
        }
        assert_eq!(window_role("Library Supernav", blank), Other);
    }

    #[tokio::test]
    async fn none_css_removes_the_style() {
        let (addr, mut rx) = fake_steam().await;
        let (css_tx, css_rx) = watch::channel(css("x{}"));
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_at(addr, FAST, css_rx, stop_rx, None));
        wait_for(&mut rx, "initial apply", |m| {
            m.contains("CALL Runtime.evaluate")
        })
        .await;

        css_tx.send(None).unwrap();
        wait_for(&mut rx, "removal", |m| {
            m.starts_with("CALL Runtime.evaluate") && m.contains(".remove()")
        })
        .await;

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn waits_quietly_while_port_is_closed_and_stops_on_request() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);

        let (_css_tx, css_rx) = watch::channel(css("x{}"));
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_at(addr, FAST, css_rx, stop_rx, None));
        tokio::time::sleep(FAST * 3).await;
        assert!(!task.is_finished());

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn returns_immediately_when_shutdown_was_already_requested() {
        let (addr, mut rx) = fake_steam().await;
        let (_css_tx, css_rx) = watch::channel(css("x{}"));
        // The value is already `true` when the receiver is handed to the supervisor.
        let (_stop_tx, stop_rx) = watch::channel(true);

        timeout(
            Duration::from_secs(2),
            run_at(addr, FAST, css_rx, stop_rx, None),
        )
        .await
        .expect("must not wait for a change that already happened");
        assert!(rx.try_recv().is_err(), "must not connect to anything");
    }

    /// Serves three pages that answer the first three commands (the initial apply) and
    /// then go silent, so that reverting them at shutdown times out.
    async fn serve_hanging_pages() -> SocketAddr {
        use futures_util::{SinkExt, StreamExt};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let targets: Vec<Value> = (1..=3)
            .map(|id| {
                json!({"id": id.to_string(), "type": "page", "title": format!("T{id}"),
                       "url": "u",
                       "webSocketDebuggerUrl":
                           format!("ws://127.0.0.1:{}/devtools/page/{id}", addr.port())})
            })
            .collect();
        let body = Value::Array(targets).to_string();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let body = body.clone();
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
                    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    let mut answered = 0;
                    while let Some(Ok(msg)) = ws.next().await {
                        let Message::Text(text) = msg else { continue };
                        if answered >= 3 {
                            continue; // hung: never answers again
                        }
                        answered += 1;
                        let req: Value = serde_json::from_str(&text).unwrap();
                        let reply = json!({"id": req["id"], "result": {"identifier": "S"}});
                        let _ = ws.send(Message::text(reply.to_string())).await;
                    }
                });
            }
        });
        addr
    }

    #[tokio::test]
    async fn unresponsive_windows_are_waited_for_together_not_one_by_one() {
        let addr = serve_hanging_pages().await;
        let (_css_tx, css_rx) = watch::channel(css("x{}"));
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_at(addr, FAST, css_rx, stop_rx, None));
        // Let all three windows attach and finish the initial apply.
        sleep(Duration::from_millis(600)).await;

        let started = tokio::time::Instant::now();
        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(20), task)
            .await
            .unwrap()
            .unwrap();
        // Sequential waiting would take about 3 x SHUTDOWN_GRACE.
        assert!(
            started.elapsed() < SHUTDOWN_GRACE * 2,
            "shutdown took {:?}",
            started.elapsed()
        );
    }
}
