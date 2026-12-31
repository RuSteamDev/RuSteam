//! Library management commands: download manager, update freezer and series grouping.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rusteam_injector::art::eval_in_steam_ui;
use serde_json::{json, Value};

use super::App;
use crate::downloads::{self, FinishAction, Planner, Settings, Snapshot};
use crate::state::State;
use crate::{freezer, series};

type Reply = Result<Value, String>;

fn app_id(args: &Value) -> Result<u32, String> {
    args.get("app_id")
        .and_then(Value::as_u64)
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| "invalid game id (app_id)".to_string())
}

/// Codes the panel translates (`err_<code>` in `i18n.js`); the CLI keeps the English text.
fn refusal_code(refusal: freezer::Refusal) -> String {
    use freezer::Refusal;
    match refusal {
        Refusal::NotInstalled => "not_installed".to_string(),
        Refusal::AntiCheat(kinds) => format!("anticheat_locked|{}", kinds.join(", ")),
        Refusal::Unverified(_) => "anticheat_unverified".to_string(),
    }
}

pub(super) struct LibraryState {
    pub planner: std::sync::Mutex<Planner>,
    pub last_groups: std::sync::Mutex<Vec<series::Group>>,
}

impl LibraryState {
    pub fn new() -> Self {
        Self {
            planner: std::sync::Mutex::new(Planner::default()),
            last_groups: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl App {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn download_settings(&self) -> Settings {
        let config = self.config();
        Settings {
            idle_only: config.downloads.idle_only,
            idle_threshold: Duration::from_secs(
                u64::from(config.downloads.idle_minutes.max(1)) * 60,
            ),
        }
    }

    pub fn frozen_apps(&self) -> Vec<u32> {
        self.config().freezer.apps.clone()
    }

    pub fn downloads_need_snapshot(&self, settings: &Settings) -> bool {
        self.library
            .planner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .needs_snapshot(settings)
    }

    pub fn downloads_step(
        &self,
        snapshot: Option<&Snapshot>,
        idle: Duration,
        settings: &Settings,
    ) -> Vec<downloads::Effect> {
        self.library
            .planner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .step(snapshot, idle, Instant::now(), settings)
    }

    fn planner(&self) -> std::sync::MutexGuard<'_, Planner> {
        self.library
            .planner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub(super) async fn dispatch_library(self: &Arc<Self>, command: &str, args: Value) -> Reply {
        match command {
            "downloads_status" => self.downloads_status().await,
            "set_idle_minutes" => self.set_idle_minutes(&args),
            "finish_arm" => self.finish_arm(&args).await,
            "finish_status" => {
                let finish = self.planner().finish_status(Instant::now());
                Ok(json!(finish))
            }
            "finish_cancel" => {
                self.planner().cancel();
                Ok(json!({ "cancelled": true }))
            }
            "freeze_app" => self.freeze_app(&args).await,
            "unfreeze_app" => self.unfreeze_app(&args).await,
            "series_scan" => self.series_scan().await,
            "series_progress" => self.series_progress().await,
            "series_apply" => self.series_apply(&args).await,
            "series_remove" => self.series_remove().await,
            other => Err(format!("unknown command: {other}")),
        }
    }

    async fn downloads_status(&self) -> Reply {
        let snapshot = downloads::read_snapshot(self.port).await;
        let config = self.config().downloads.clone();
        let finish = self.planner().finish_status(Instant::now());
        Ok(json!({
            "idle_only": config.idle_only,
            "idle_minutes": config.idle_minutes,
            "snapshot": snapshot.as_ref().map(|s| json!({
                "state": s.state, "paused": s.paused, "app_id": s.app_id, "queued": s.queued,
            })),
            "finish": finish,
            "idle_seconds": downloads::idle_time().map(|d| d.as_secs()),
        }))
    }

    fn set_idle_minutes(&self, args: &Value) -> Reply {
        let minutes = args
            .get("value")
            .and_then(Value::as_u64)
            .filter(|m| (1..=240).contains(m))
            .ok_or("minutes must be between 1 and 240")?;
        self.update_config(|config| {
            config.downloads.idle_minutes = minutes as u32;
            Ok(())
        })?;
        self.planner().clear_snooze();
        Ok(json!({ "idle_minutes": minutes }))
    }

    async fn finish_arm(&self, args: &Value) -> Reply {
        let action: FinishAction = args
            .get("action")
            .and_then(Value::as_str)
            .ok_or("missing action")?
            .parse()?;
        let snapshot = downloads::read_snapshot(self.port).await;
        self.planner().arm(action, snapshot.as_ref())?;
        Ok(json!({ "armed": action }))
    }

    async fn freeze_app(&self, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        let (steam, store) = (self.steam.clone(), self.store_anticheat());
        let manifest =
            tokio::task::spawn_blocking(move || freezer::check_freezable(&steam, &store, app_id))
                .await
                .map_err(|e| e.to_string())?
                .map_err(refusal_code)?;
        let behavior = eval_in_steam_ui(
            self.port,
            &format!("(() => {{ SteamClient.Apps.SetAppAutoUpdateBehavior({app_id}, 1); return true; }})()"),
        )
        .await;
        if behavior.is_ok() {
            for _ in 0..20 {
                if freezer::auto_update_behavior(&manifest) == Some(1) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
        freezer::set_readonly(&manifest, true)
            .map_err(|e| format!("could not lock the manifest: {e}"))?;
        self.update_config(|config| {
            if !config.freezer.apps.contains(&app_id) {
                config.freezer.apps.push(app_id);
            }
            Ok(())
        })?;
        Ok(json!({ "frozen": true, "steam_setting_applied": behavior.is_ok() }))
    }

    async fn unfreeze_app(&self, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        if let Some(manifest) = freezer::manifest_path(&self.steam, app_id) {
            freezer::set_readonly(&manifest, false)
                .map_err(|e| format!("could not unlock the manifest: {e}"))?;
        }
        let _ = eval_in_steam_ui(
            self.port,
            &format!("(() => {{ SteamClient.Apps.SetAppAutoUpdateBehavior({app_id}, 0); return true; }})()"),
        )
        .await;
        self.update_config(|config| {
            config.freezer.apps.retain(|id| *id != app_id);
            Ok(())
        })?;
        Ok(json!({ "frozen": false }))
    }

    pub(crate) fn is_frozen(&self, app_id: u32) -> bool {
        self.config().freezer.apps.contains(&app_id)
    }

    /// Re-applies the manifest lock of frozen games.
    pub fn enforce_freezes(&self) -> usize {
        freezer::enforce(&self.steam, &self.frozen_apps())
    }

    async fn series_scan(&self) -> Reply {
        eval_in_steam_ui(self.port, series::scan_start_script())
            .await
            .map_err(|e| e.to_string())?;
        Ok(json!({ "started": true }))
    }

    async fn series_progress(&self) -> Reply {
        let raw = eval_in_steam_ui(self.port, series::scan_poll_script())
            .await
            .map_err(|e| e.to_string())?;
        let games = match series::parse_scan(&raw)? {
            series::Scan::Running { done, total } => {
                return Ok(json!({ "done": done, "total": total, "finished": false }))
            }
            series::Scan::Done(games) => games,
        };
        let groups = series::group(&games, 2);
        *self
            .library
            .last_groups
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = groups.clone();
        Ok(json!({
            "done": games.len(), "total": games.len(), "finished": true,
            "games": games.len(), "groups": groups
        }))
    }

    async fn series_apply(&self, args: &Value) -> Reply {
        let names: Vec<String> = args
            .get("names")
            .and_then(Value::as_array)
            .ok_or("missing names")?
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        let selected: Vec<(String, Vec<u32>)> = {
            let last = self
                .library
                .last_groups
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            last.iter()
                .filter(|g| names.contains(&g.name))
                .map(|g| (g.name.clone(), g.apps.clone()))
                .collect()
        };
        if selected.is_empty() {
            return Err("no_series_selected".to_string());
        }
        let path = State::path_next_to(&self.config_path);
        let state = State::load(&path).map_err(|e| e.to_string())?;
        let script = series::apply_script(&selected, &state.series_collections);
        let made = eval_in_steam_ui(self.port, &script)
            .await
            .map_err(|e| e.to_string())?;
        let made: Vec<String> = serde_json::from_value(made).map_err(|e| e.to_string())?;
        State::update(&path, |state| {
            for id in &made {
                if !state.series_collections.contains(id) {
                    state.series_collections.push(id.clone());
                }
            }
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({ "collections": made.len() }))
    }

    async fn series_remove(&self) -> Reply {
        let path = State::path_next_to(&self.config_path);
        let state = State::load(&path).map_err(|e| e.to_string())?;
        let script = series::remove_script(&state.series_collections);
        let removed = eval_in_steam_ui(self.port, &script)
            .await
            .map_err(|e| e.to_string())?;
        State::update(&path, |now| {
            now.series_collections
                .retain(|id| !state.series_collections.contains(id));
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({ "removed": removed }))
    }
}
