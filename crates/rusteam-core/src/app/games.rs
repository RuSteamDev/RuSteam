//! Game page tools: technical info card (PCGamingWiki), save location/backup and artwork
//! (SteamGridDB). Network and disk work runs via `spawn_blocking`; only results are sent to the
//! page (nothing secret leaks other than the API key and local paths; the paths are save folders
//! on the user's own machine).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::SystemTime;

use rusteam_injector::art::{self, AssetKind};
use serde::Deserialize;
use serde_json::{json, Value};

use super::App;
use crate::anticheat::{self, AcStatus, StoreListing};
use crate::diagnostics;
use crate::disk;
use crate::error::ConfigError;
use crate::pcgw::{self, GameInfo};
use crate::saves::{self, Location, PathVars};
use crate::sgdb;
use crate::state::State;
use crate::steam::restart;

type Reply = Result<Value, String>;

fn app_id(args: &Value) -> Result<u32, String> {
    args.get("app_id")
        .and_then(Value::as_u64)
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| "invalid game ID (app_id)".to_string())
}

fn kind(args: &Value) -> Result<AssetKind, String> {
    args.get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing kind".to_string())?
        .parse()
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|e| e.to_string())
}

/// Opens only https URLs of known sites in the default browser (the page cannot launch arbitrary programs).
const OPENABLE_HOSTS: &[&str] = &[
    "www.pcgamingwiki.com",
    "pcgamingwiki.com",
    "www.steamgriddb.com",
];

pub(crate) fn url_openable(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    OPENABLE_HOSTS.contains(&host)
        && url.chars().all(|c| c.is_ascii_graphic())
        && !url.contains(['"', '^', '&', '<', '>', '|', '%', '`'])
}

fn open_url(args: &Value) -> Reply {
    let url = args
        .get("url")
        .and_then(Value::as_str)
        .ok_or("missing url")?;
    if !url_openable(url) {
        return Err("url_not_openable".to_string());
    }
    crate::platform::open_in_browser(url).map_err(|e| e.to_string())?;
    Ok(json!({ "opened": true }))
}

fn open_feedback(args: &Value, open: impl FnOnce(&str) -> std::io::Result<()>) -> Reply {
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("missing kind")?
        .parse()?;
    let url = crate::feedback::issue_url(
        kind,
        env!("CARGO_PKG_VERSION"),
        &crate::feedback::os_version(),
    );
    open(&url).map_err(|e| e.to_string())?;
    Ok(json!({ "opened": true }))
}

/// Native folder dialog. `dir` is `null` when the user cancels.
async fn pick_folder() -> Reply {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::SeqCst) {
        return Ok(json!({ "dir": null }));
    }
    let picked = blocking(|| rfd::FileDialog::new().pick_folder()).await;
    OPEN.store(false, Ordering::SeqCst);
    Ok(json!({ "dir": picked? }))
}

impl App {
    pub(super) async fn dispatch_games(self: &Arc<Self>, command: &str, args: Value) -> Reply {
        match command {
            "game_info" => self.game_info(&args).await,
            "open_saves" => self.open_saves(&args).await,
            "backup_now" => self.backup_now(&args).await,
            "restore_backup" => self.restore(&args).await,
            "set_backup_dir" => self.set_backup_dir(&args),
            "set_backup_keep" => self.set_backup_keep(&args),
            "disk_games" => self.disk_games().await,
            "uninstall_game" => self.uninstall_game(&args).await,
            "sgdb_set_key" => self.sgdb_set_key(&args).await,
            "sgdb_assets" => self.sgdb_assets(&args).await,
            "art_apply" => self.art_apply(&args).await,
            "art_clear" => self.art_clear(&args).await,
            "restart_steam" => self.restart_steam(),
            "open_url" => open_url(&args),
            "open_feedback" => open_feedback(&args, crate::platform::open_in_browser),
            "pick_folder" => pick_folder().await,
            "current_app" => self.current_app().await,
            "diagnostics" => self.diagnostics().await,
            other => self.dispatch_extras(other, args).await,
        }
    }

    async fn diagnostics(&self) -> Reply {
        let log_path = self.config_path.with_file_name("rusteam.log");
        let steam = self.steam.clone();
        let key = self.config().sgdb.api_key.clone().unwrap_or_default();
        let text = blocking(move || {
            let account = restart::active_user_id().map(|id| id.to_string());
            let account = account.unwrap_or_default();
            let log = std::fs::read(log_path).unwrap_or_default();
            let log = String::from_utf8_lossy(&log);
            let report = diagnostics::report(
                env!("CARGO_PKG_VERSION"),
                &crate::feedback::os_version(),
                steam.client_version().ok(),
                &diagnostics::recent_problems(&log, 20),
            );
            let profile = std::env::var("USERPROFILE").ok();
            diagnostics::redact(&report, profile.as_deref(), &[&key, &account])
        })
        .await?;
        Ok(json!({ "text": text }))
    }

    /// The game page currently open in the main window (`null` elsewhere).
    async fn current_app(&self) -> Reply {
        let app_id = art::current_app_id(self.port)
            .await
            .map_err(|e| e.to_string())?;
        Ok(json!({ "app_id": app_id }))
    }

    pub(super) fn cache_dir(&self) -> PathBuf {
        self.config_path.with_file_name("cache")
    }

    pub(crate) fn anticheat_cache_dir(&self) -> PathBuf {
        self.cache_dir().join("anticheat")
    }

    pub(super) fn store_anticheat(&self) -> StoreListing {
        StoreListing::new(self.anticheat_cache_dir())
    }

    fn game_vars(&self, app_id: u32) -> PathVars {
        PathVars::from_system(
            self.steam.root(),
            anticheat::find_install_dir(&self.steam, app_id),
            restart::active_user_id(),
        )
    }

    /// PCGW info and the save locations that actually exist on disk.
    fn info_and_locations(&self, app_id: u32) -> Result<Option<(GameInfo, Vec<Location>)>, String> {
        let store = pcgw::Store::new(self.cache_dir().join("pcgw"));
        let Some(info) = store.get(app_id).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let vars = self.game_vars(app_id);
        let locations = saves::drop_nested(saves::existing_locations(&info.save_paths, &vars));
        Ok(Some((info, locations)))
    }

    fn backup_settings(&self) -> (Option<PathBuf>, u32) {
        let config = self.config();
        (config.backup.dir.clone(), config.backup.keep.max(1))
    }

    async fn game_info(self: &Arc<Self>, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        let this = Arc::clone(self);
        let result = blocking(move || this.info_and_locations(app_id)).await??;
        let (backup_dir, keep) = self.backup_settings();
        let backups = backup_dir
            .as_deref()
            .map(|dir| saves::list_backups(dir, app_id))
            .unwrap_or_default();
        let all_bytes = backup_dir.as_deref().map_or(0, saves::folder_size);
        let backup = json!({
            "dir": backup_dir,
            "auto": self.config().backup.auto,
            "items": backups,
            "prune": self.config().backup.prune,
            "keep": keep,
            "all_bytes": all_bytes,
        });
        // The backup settings are global, so they are shown for games without wiki data too.
        let Some((info, locations)) = result else {
            return Ok(json!({ "found": false, "backup": backup }));
        };
        Ok(json!({
            "found": true,
            "frozen": self.is_frozen(app_id),
            "page": info.page,
            "page_url": info.page_url(),
            "video": info.video,
            "saves": locations,
            "backup": backup,
        }))
    }

    async fn open_saves(self: &Arc<Self>, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        let this = Arc::clone(self);
        let (_, locations) = blocking(move || this.info_and_locations(app_id))
            .await??
            .ok_or("no_pcgw_saves")?;
        let first = locations.first().ok_or("no_save_folder")?;
        saves::open_in_explorer(first).map_err(|e| e.to_string())?;
        Ok(json!({ "opened": first.path }))
    }

    /// Backs up the saves (shared path for the automatic backup on game exit and the manual button).
    pub(crate) fn backup_game(&self, app_id: u32) -> Result<PathBuf, String> {
        let (dir, keep) = self.backup_settings();
        let dir = dir.ok_or("backup_dir_unset")?;
        let (_, locations) = self.info_and_locations(app_id)?.ok_or("no_pcgw_saves")?;
        if locations.is_empty() {
            return Err("no_saves_to_back_up".to_string());
        }
        let mut avoid: Vec<PathBuf> = locations.iter().map(|l| l.path.clone()).collect();
        avoid.extend(anticheat::find_install_dir(&self.steam, app_id));
        saves::validate_backup_dir(&dir, &avoid).map_err(|e| e.to_string())?;
        let path = saves::create_backup(app_id, &locations, &dir, SystemTime::now(), usize::MAX)
            .map_err(|e| e.to_string())?;
        // The backup itself succeeded: a failure here only means nothing gets pruned.
        if let Err(error) = self.record_backup(app_id, &dir, &path, keep as usize) {
            tracing::warn!(%error, "could not record the backup in state.toml");
        }
        Ok(path)
    }

    fn record_backup(
        &self,
        app_id: u32,
        dir: &Path,
        path: &Path,
        keep: usize,
    ) -> Result<(), ConfigError> {
        let state_path = State::path_next_to(&self.config_path);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let prune = self.config().backup.prune;
        State::update(&state_path, |state| {
            state.backups.insert(name.into_owned());
            if prune {
                for old in saves::prune(app_id, dir, keep, |name| state.backups.contains(name)) {
                    state.backups.remove(&old);
                }
            }
        })
    }

    fn set_backup_keep(&self, args: &Value) -> Reply {
        let keep = args
            .get("keep")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1..=100).contains(n))
            .ok_or("keep_invalid")?;
        self.update_config(|config| {
            config.backup.keep = keep;
            Ok(())
        })?;
        Ok(json!({ "keep": keep }))
    }

    async fn disk_games(&self) -> Reply {
        let steam = self.steam.clone();
        let games = blocking(move || disk::installed_games(&steam)).await?;
        Ok(json!({ "games": games, "running": restart::running_game_id() }))
    }

    /// Only opens Steam's own uninstall dialog; RuSteam deletes nothing.
    async fn uninstall_game(&self, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        if restart::running_game_id() == Some(app_id)
            || crate::sleep::current_game() == Some(app_id)
        {
            return Err("game_running_uninstall".to_string());
        }
        let steam = self.steam.clone();
        let installed = blocking(move || disk::installed_games(&steam)).await?;
        if !installed.iter().any(|game| game.app_id == app_id) {
            return Err("game_not_installed".to_string());
        }
        let script =
            format!("(SteamClient.URL.ExecuteSteamURL('steam://uninstall/{app_id}'), true)");
        art::eval_in_steam_ui(self.port, &script)
            .await
            .map_err(|e| e.to_string())?;
        Ok(json!({ "opened": true }))
    }

    async fn backup_now(self: &Arc<Self>, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        let this = Arc::clone(self);
        let path = blocking(move || this.backup_game(app_id)).await??;
        Ok(json!({ "name": path.file_name().map(|n| n.to_string_lossy().into_owned()) }))
    }

    async fn restore(self: &Arc<Self>, args: &Value) -> Reply {
        #[derive(Deserialize)]
        struct Args {
            app_id: u32,
            name: String,
        }
        let Args { app_id, name } =
            serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        if restart::running_game_id() == Some(app_id)
            || crate::sleep::current_game() == Some(app_id)
        {
            return Err("game_running_restore".to_string());
        }
        let (dir, _) = self.backup_settings();
        let dir = dir.ok_or("backup_dir_unset")?;
        let this = Arc::clone(self);
        let report = blocking(move || -> Result<saves::RestoreReport, String> {
            // Restoring writes files: locked for anti-cheat games.
            let local = anticheat::check_local(&this.steam, app_id);
            let listed = this.store_anticheat().lookup(app_id).unwrap_or_default();
            if let AcStatus::Detected(kinds) = anticheat::with_listed(local, &listed) {
                let kinds: Vec<String> = kinds.iter().map(ToString::to_string).collect();
                return Err(format!("anticheat_locked|{}", kinds.join(", ")));
            }
            // Only listed backups: a name coming from the page is never turned into a path.
            let backup = saves::list_backups(&dir, app_id)
                .into_iter()
                .find(|b| b.name == name)
                .ok_or("backup_not_found")?;
            let (_, locations) = this.info_and_locations(app_id)?.ok_or("no_pcgw_saves")?;
            saves::restore_backup(app_id, &backup.path, &locations, &dir, SystemTime::now())
                .map_err(|e| e.to_string())
        })
        .await??;
        Ok(json!(report))
    }

    fn set_backup_dir(&self, args: &Value) -> Reply {
        let dir = match args.get("dir") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.trim().is_empty() => None,
            Some(Value::String(s)) => Some(PathBuf::from(s.trim())),
            _ => return Err("dir must be a string".to_string()),
        };
        if let Some(dir) = &dir {
            saves::validate_backup_dir(dir, &[self.steam.root().to_path_buf()])
                .map_err(|e| e.to_string())?;
            std::fs::create_dir_all(dir).map_err(|e| format!("folder_create_failed|{e}"))?;
            // Writability test.
            let probe = dir.join(".rusteam-write-test");
            std::fs::write(&probe, b"").map_err(|e| format!("folder_not_writable|{e}"))?;
            let _ = std::fs::remove_file(probe);
        }
        self.update_config(|config| {
            config.backup.dir = dir.clone();
            if dir.is_none() {
                config.backup.auto = false;
            }
            Ok(())
        })?;
        Ok(json!({ "dir": dir }))
    }

    fn sgdb_key(&self) -> Result<String, String> {
        self.config()
            .sgdb
            .api_key
            .clone()
            .ok_or_else(|| sgdb::SgdbError::NoKey.to_string())
    }

    async fn sgdb_set_key(self: &Arc<Self>, args: &Value) -> Reply {
        let key = match args.get("key") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.trim().is_empty() => None,
            Some(Value::String(s)) => Some(s.trim().to_string()),
            _ => return Err("key must be a string".to_string()),
        };
        if let Some(key) = key.clone() {
            blocking(move || {
                sgdb::Client::new(&key)
                    .and_then(|client| client.check_key())
                    .map_err(|e| e.to_string())
            })
            .await??;
        }
        self.update_config(|config| {
            config.sgdb.api_key = key.clone();
            Ok(())
        })?;
        Ok(json!({ "configured": key.is_some() }))
    }

    async fn sgdb_assets(self: &Arc<Self>, args: &Value) -> Reply {
        let (app_id, kind) = (app_id(args)?, kind(args)?);
        let key = self.sgdb_key()?;
        let assets = blocking(move || -> Result<Vec<sgdb::Asset>, String> {
            let client = sgdb::Client::new(&key).map_err(|e| e.to_string())?;
            let game = client
                .game_id_for_steam_app(app_id)
                .map_err(|e| e.to_string())?;
            client.assets(game, kind).map_err(|e| e.to_string())
        })
        .await??;
        Ok(json!({ "assets": assets }))
    }

    async fn art_apply(self: &Arc<Self>, args: &Value) -> Reply {
        let (app_id, kind) = (app_id(args)?, kind(args)?);
        let url = args
            .get("url")
            .and_then(Value::as_str)
            .ok_or("missing url")?
            .to_string();
        let key = self.sgdb_key()?;
        let png = blocking(move || -> Result<Vec<u8>, String> {
            sgdb::Client::new(&key)
                .and_then(|client| client.download_as_png(&url))
                .map_err(|e| e.to_string())
        })
        .await??;
        art::set_artwork(self.port, app_id, kind, &png)
            .await
            .map_err(|e| e.to_string())?;
        Ok(json!({ "applied": true }))
    }

    async fn art_clear(self: &Arc<Self>, args: &Value) -> Reply {
        let (app_id, kind) = (app_id(args)?, kind(args)?);
        art::clear_artwork(self.port, app_id, kind)
            .await
            .map_err(|e| e.to_string())?;
        Ok(json!({ "cleared": true }))
    }

    /// Restarts Steam (with the saved flags). The reply returns immediately; the page goes away anyway when Steam closes.
    fn restart_steam(&self) -> Reply {
        if let Some(app_id) = restart::running_game_id() {
            return Err(format!("game_running_restart|{app_id}"));
        }
        let steam = self.steam.clone();
        let args = self.config().launch.steam_args();
        std::thread::spawn(move || {
            if let Err(e) = restart::restart_with_args(&steam, &args) {
                tracing::warn!(error = %e, "could not restart Steam");
            }
        });
        Ok(json!({ "restarting": true }))
    }
}

#[cfg(test)]
mod tests {
    use super::{open_feedback, url_openable};
    use serde_json::json;

    #[test]
    fn feedback_buttons_open_the_prefilled_github_issue_url() {
        for (kind, template) in [
            ("bug", "bug_report.yml"),
            ("feature", "feature_request.yml"),
        ] {
            let mut opened = String::new();
            open_feedback(&json!({ "kind": kind }), |url| {
                opened = url.to_string();
                Ok(())
            })
            .unwrap();
            let expected = format!(
                "https://github.com/RuSteamDev/RuSteam/issues/new?template={template}&version="
            );
            assert!(opened.starts_with(&expected), "{opened}");
        }
        assert!(crate::platform::open_in_browser("C:\\Users").is_err());
    }

    #[test]
    fn only_known_https_hosts_open() {
        assert!(url_openable(
            "https://www.pcgamingwiki.com/wiki/Stardew_Valley"
        ));
        assert!(url_openable(
            "https://www.steamgriddb.com/profile/preferences/api"
        ));
        for bad in [
            "http://www.pcgamingwiki.com/",
            "https://evil.com/",
            "https://www.pcgamingwiki.com.evil.com/",
            "https://pcgamingwiki.com@evil.com/",
            "file:///C:/Windows/System32/calc.exe",
            "calc.exe",
            "https://www.steamgriddb.com/a b",
            "https://www.steamgriddb.com/?x=\"&calc",
            "",
        ] {
            assert!(!url_openable(bad), "{bad}");
        }
    }
}
