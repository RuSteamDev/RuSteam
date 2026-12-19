//! Palette for Steam Community pages.
//!
//! Their stylesheets come from another origin, so the palette engine inside the page cannot read
//! them. The debugger's CSS domain can: each sheet's text is read, remapped by the page's palette
//! engine (`remapText`) and written back. The original text is kept so the change can be undone.
//! Nothing is written to disk and nothing persists once the sheets are reloaded.

use std::collections::HashMap;

use serde_json::{json, Value};
use tracing::debug;

use crate::cdp::{Event, Session};
use crate::style::js_string_literal;

/// Only these pages get this treatment: web content that Steam shows inside its own window.
const PAGE_PREFIX: &str = "https://steamcommunity.com/";

pub fn wanted(page_url: &str) -> bool {
    page_url.starts_with(PAGE_PREFIX)
}

/// The sheet in a `CSS.styleSheetAdded` event, if it is a loaded stylesheet worth remapping
/// (not an inline `<style>`, not the one RuSteam added itself, not an injected/user-agent one).
fn sheet_to_process(params: &Value) -> Option<String> {
    let header = params.get("header")?;
    let text = |key: &str| header.get(key).and_then(Value::as_str).unwrap_or("");
    let usable = text("origin") == "regular"
        && header.get("isInline").and_then(Value::as_bool) != Some(true)
        && text("sourceURL").starts_with("http");
    usable.then(|| text("styleSheetId").to_string())
}

#[derive(Default)]
pub struct WebPalette {
    enabled: bool,
    /// Original text of every sheet seen, by `styleSheetId`.
    originals: HashMap<String, String>,
}

impl WebPalette {
    /// Brings the page in line with the current payload: starts, re-applies after a palette change,
    /// or reverts when the palette is gone. Call after the in-page engine has been (re)configured.
    pub async fn sync(&mut self, session: &mut Session, has_palette: bool) {
        if !has_palette {
            self.stop(session).await;
        } else if self.enabled {
            let ids: Vec<String> = self.originals.keys().cloned().collect();
            for id in ids {
                self.remap(session, &id).await;
            }
        } else {
            self.enabled = true;
            for method in ["DOM.enable", "CSS.enable"] {
                if let Err(e) = session.call(method, json!({})).await {
                    debug!(error = %e, method, "web palette could not start");
                    self.enabled = false;
                    return;
                }
            }
            debug!("web palette started");
        }
    }

    pub async fn on_event(&mut self, session: &mut Session, event: &Event) {
        if !self.enabled {
            return;
        }
        match event.method.as_str() {
            "CSS.styleSheetAdded" => {
                if let Some(id) = sheet_to_process(&event.params) {
                    if let Some(text) = self.read(session, &id).await {
                        debug!(id, bytes = text.len(), "web palette sheet");
                        self.originals.insert(id.clone(), text);
                        self.remap(session, &id).await;
                    }
                }
            }
            "CSS.styleSheetRemoved" => {
                if let Some(id) = event.params.get("styleSheetId").and_then(Value::as_str) {
                    self.originals.remove(id);
                }
            }
            _ => {}
        }
    }

    /// Puts every sheet back as it was and stops listening.
    pub async fn stop(&mut self, session: &mut Session) {
        if !self.enabled {
            return;
        }
        self.enabled = false;
        for (id, text) in std::mem::take(&mut self.originals) {
            Self::write(session, &id, &text).await;
        }
        let _ = session.call("CSS.disable", json!({})).await;
    }

    async fn read(&self, session: &mut Session, id: &str) -> Option<String> {
        let reply = session
            .call("CSS.getStyleSheetText", json!({ "styleSheetId": id }))
            .await;
        match reply {
            Ok(reply) => reply.get("text")?.as_str().map(String::from),
            Err(e) => {
                debug!(error = %e, "web palette could not read a sheet");
                None
            }
        }
    }

    /// Remaps the stored original of `id` with the palette currently set in the page.
    async fn remap(&self, session: &mut Session, id: &str) {
        let Some(original) = self.originals.get(id) else {
            return;
        };
        let script = format!(
            "(() => {{ const p = window.__rusteamPalette; \
               return p && p.remapText ? p.remapText({}) : null; }})()",
            js_string_literal(original)
        );
        match session.evaluate(&script).await {
            Ok(Value::String(text)) if !text.is_empty() => Self::write(session, id, &text).await,
            Ok(_) => Self::write(session, id, original).await,
            Err(e) => debug!(error = %e, "web palette could not remap a sheet"),
        }
    }

    async fn write(session: &mut Session, id: &str, text: &str) {
        let result = session
            .call(
                "CSS.setStyleSheetText",
                json!({ "styleSheetId": id, "text": text }),
            )
            .await;
        if let Err(e) = result {
            debug!(error = %e, "web palette could not write a sheet");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(origin: &str, inline: bool, url: &str) -> Value {
        json!({ "header": {
            "styleSheetId": "7", "origin": origin, "isInline": inline, "sourceURL": url } })
    }

    #[test]
    fn only_community_pages_are_wanted() {
        assert!(wanted("https://steamcommunity.com/"));
        assert!(wanted("https://steamcommunity.com/id/someone"));
        for url in [
            "https://steamcommunity.com.evil.example/",
            "http://steamcommunity.com/",
            "https://store.steampowered.com/",
            "https://steamloopback.host/index.html",
            "about:blank",
        ] {
            assert!(!wanted(url), "{url}");
        }
    }

    #[test]
    fn only_loaded_regular_stylesheets_are_processed() {
        let css = "https://community.fastly.steamstatic.com/public/css/a.css";
        assert_eq!(
            sheet_to_process(&added("regular", false, css)).as_deref(),
            Some("7")
        );
        assert_eq!(sheet_to_process(&added("regular", true, css)), None);
        assert_eq!(sheet_to_process(&added("inspector", false, css)), None);
        assert_eq!(sheet_to_process(&added("regular", false, "")), None);
        assert_eq!(
            sheet_to_process(&added("regular", false, "data:text/css,a{}")),
            None
        );
        assert_eq!(sheet_to_process(&json!({})), None);
    }
}
