//! Bridge between the RuSteam UI (JS) inside Steam and Rust.
//!
//! The page calls the `window.rusteamBridge(text)` function added via CDP
//! `Runtime.addBinding`; this reaches us as a `Runtime.bindingCalled` event. **No extra
//! port is opened.** The reply goes back by calling `window.__rusteamUi.onReply(...)` in the page.
//!
//! Security: the bridge is added only to the main Steam window. Requests have the form
//! `{id, cmd, args}` and `cmd` values are restricted to a fixed list on the Rust side
//! (see the `Bridge` implementation); the page cannot make it perform arbitrary actions.

use futures_util::future::BoxFuture;
use serde_json::{json, Value};

/// Name of the binding added to the page (`window.rusteamBridge`).
pub const BINDING_NAME: &str = "rusteamBridge";

/// Maximum size of a single request.
pub const MAX_REQUEST_BYTES: usize = 256 * 1024;

/// Longest accepted command name.
pub const MAX_COMMAND_BYTES: usize = 64;

/// Largest request id a JS number can represent exactly; larger ids would come back altered.
const MAX_SAFE_ID: u64 = (1 << 53) - 1;

pub type BridgeResult = Result<Value, String>;

/// The side that handles commands coming from the UI (implemented in the core).
pub trait Bridge: Send + Sync + 'static {
    fn handle(&self, command: String, args: Value) -> BoxFuture<'static, BridgeResult>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: u64,
    pub command: String,
    pub args: Value,
}

/// Parses the `Runtime.bindingCalled` payload (JSON text).
pub fn parse_request(payload: &str) -> Result<Request, &'static str> {
    if payload.len() > MAX_REQUEST_BYTES {
        return Err("request too large");
    }
    let value: Value = serde_json::from_str(payload).map_err(|_| "request is not JSON")?;
    let id = value
        .get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id <= MAX_SAFE_ID)
        .ok_or("request has no valid id")?;
    let command = value
        .get("cmd")
        .and_then(Value::as_str)
        .ok_or("request has no cmd")?
        .to_string();
    let well_formed = !command.is_empty()
        && command.len() <= MAX_COMMAND_BYTES
        && command
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.');
    if !well_formed {
        return Err("invalid command name");
    }
    let args = value.get("args").cloned().unwrap_or(Value::Null);
    Ok(Request { id, command, args })
}

/// JS expression that delivers the result to the page. The data is embedded as a
/// double-encoded JSON string so the content cannot escape into code.
pub fn reply_script(id: u64, result: &BridgeResult) -> String {
    let (ok, body) = match result {
        Ok(data) => (true, data.clone()),
        Err(message) => (false, json!(message)),
    };
    let literal = crate::style::js_string_literal(&body.to_string());
    format!(
        "(() => {{ const u = window.__rusteamUi; \
           if (u && u.onReply) u.onReply({id}, {ok}, JSON.parse({literal})); }})()"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_valid_request() {
        let r = parse_request(r#"{"id":7,"cmd":"status","args":{"a":1}}"#).unwrap();
        assert_eq!(r.id, 7);
        assert_eq!(r.command, "status");
        assert_eq!(r.args, json!({"a": 1}));
    }

    #[test]
    fn args_are_optional() {
        let r = parse_request(r#"{"id":1,"cmd":"status"}"#).unwrap();
        assert_eq!(r.args, Value::Null);
    }

    #[test]
    fn rejects_malformed_requests() {
        for bad in [
            "",
            "plain text",
            r#"{"cmd":"x"}"#,
            r#"{"id":"1","cmd":"x"}"#,
            r#"{"id":1}"#,
            r#"{"id":1,"cmd":5}"#,
            r#"{"id":-1,"cmd":"x"}"#,
        ] {
            assert!(parse_request(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_oversized_requests() {
        let big = format!(r#"{{"id":1,"cmd":"{}"}}"#, "a".repeat(MAX_REQUEST_BYTES));
        assert!(parse_request(&big).is_err());
    }

    #[test]
    fn reply_embeds_data_as_escaped_json_string() {
        let evil = json!({"x": "'); alert(1); (' \" \\ \n </script>"});
        let script = reply_script(3, &Ok(evil.clone()));
        assert!(script.contains("onReply(3, true, JSON.parse("));
        let literal = serde_json::to_string(&evil.to_string()).unwrap();
        assert!(script.contains(&literal));
    }

    #[test]
    fn rejects_bad_command_names_and_unsafe_ids() {
        let long = "a".repeat(MAX_COMMAND_BYTES + 1);
        for bad in [
            r#"{"id":1,"cmd":""}"#.to_string(),
            r#"{"id":1,"cmd":"a b"}"#.to_string(),
            r#"{"id":1,"cmd":"x');alert(1)"}"#.to_string(),
            format!(r#"{{"id":1,"cmd":"{long}"}}"#),
            r#"{"id":9007199254740993,"cmd":"x"}"#.to_string(),
        ] {
            assert!(parse_request(&bad).is_err(), "{bad}");
        }
        assert!(parse_request(r#"{"id":9007199254740991,"cmd":"set_setting"}"#).is_ok());
    }

    #[test]
    fn reply_escapes_line_separators() {
        let script = reply_script(1, &Ok(json!("a\u{2028}b\u{2029}c")));
        assert!(!script.contains('\u{2028}') && !script.contains('\u{2029}'));
    }

    #[test]
    fn error_replies_carry_the_message() {
        let script = reply_script(9, &Err("broken".to_string()));
        assert!(script.contains("onReply(9, false, JSON.parse("));
        assert!(script.contains("broken"));
    }
}
