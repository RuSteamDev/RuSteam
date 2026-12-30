//! Update notice commands. The page can only ask for the cached answer or open one of two links;
//! it never supplies a URL (see `crate::update`).

use serde_json::{json, Value};

use super::App;
use crate::update::{self, UpdateInfo};

const VERSION: &str = env!("CARGO_PKG_VERSION");

type Reply = Result<Value, String>;

impl App {
    /// The newer release, if any. Asked once per start and only when `[updates] check` is on.
    pub(super) async fn available_update(&self) -> Option<&UpdateInfo> {
        let enabled = self.config().updates.check;
        if !enabled {
            return None;
        }
        self.update
            .get_or_init(|| async {
                match tokio::task::spawn_blocking(|| update::check(VERSION)).await {
                    Ok(Ok(info)) => info,
                    Ok(Err(e)) => {
                        tracing::warn!("update check failed: {e}");
                        None
                    }
                    Err(_) => None,
                }
            })
            .await
            .as_ref()
    }

    pub(super) async fn update_status(&self) -> Value {
        match self.available_update().await {
            Some(info) => json!({
                "available": true, "current": VERSION, "info": info,
                "can_install": crate::updater::updater_exe().is_some(),
            }),
            None => json!({ "available": false }),
        }
    }

    pub(super) async fn update_link(&self, args: &Value) -> Reply {
        let info = self.available_update().await.ok_or("update_none")?;
        let url = match args.get("which").and_then(Value::as_str) {
            Some("release") => &info.release_url,
            Some("diff") => &info.diff_url,
            _ => return Err("unknown link".to_string()),
        };
        crate::platform::open_in_browser(url).map_err(|e| e.to_string())?;
        Ok(json!({ "opened": true }))
    }
}
