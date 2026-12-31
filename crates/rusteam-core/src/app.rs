//! Live state of the service and the commands used by the in-Steam UI.
//!
//! The UI (JS) can only call the fixed command list below; unknown commands are
//! rejected. Settings are saved to `config.toml` and applied immediately.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::future::BoxFuture;
use rusteam_injector::bridge::{Bridge, BridgeResult};
use rusteam_injector::supervisor::Css;
use rusteam_injector::{probe_debug_port, PortProbe};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use tokio::time::sleep;

use crate::compat::{self, Decision};
use crate::config::{CompatConfig, Config, PerformanceConfig};
use crate::memory::{self, MemoryInfo};
use crate::performance;
use crate::state::State;
use crate::steam::SteamInstall;
use crate::theme::{self, Selection, ThemeContent};

/// How long to wait after cleaning memory before measuring the result.
const CLEAN_SETTLE: Duration = Duration::from_secs(2);

mod extras;
mod games;
mod library;
mod updates;

pub struct App {
    config: Mutex<Config>,
    config_path: PathBuf,
    themes_dir: PathBuf,
    steam: SteamInstall,
    port: u16,
    perf_tx: watch::Sender<PerformanceConfig>,
    active_tx: watch::Sender<Selection>,
    quit_tx: watch::Sender<bool>,
    compat_tx: watch::Sender<CompatConfig>,
    sleep_state: std::sync::OnceLock<watch::Receiver<crate::sleep::SleepState>>,
    library: library::LibraryState,
    /// The GitHub release check runs at most once per start; this holds its answer.
    update: tokio::sync::OnceCell<Option<crate::update::UpdateInfo>>,
    /// Path of the program for "Start with Windows"; `None` means the feature is off (e.g. the console program).
    autostart_exe: Option<PathBuf>,
}

impl App {
    pub fn new(
        config: Config,
        config_path: PathBuf,
        steam: SteamInstall,
        autostart_exe: Option<PathBuf>,
    ) -> Self {
        let (perf_tx, _) = watch::channel(config.performance.clone());
        let themes_dir = theme::themes_dir(&config_path);
        let mut config = config;
        // Before 0.1.6 an interface was picked like any theme.
        let is_interface = |n: &String| theme::is_interface(&themes_dir, n);
        if config.theme.interface.is_none()
            && config.theme.active.as_ref().is_some_and(is_interface)
        {
            config.theme.interface = config.theme.active.take();
        }
        let (active_tx, _) = watch::channel(Selection {
            interface: config.theme.interface.clone(),
            theme: config.theme.active.clone(),
        });
        let (quit_tx, _) = watch::channel(false);
        let (compat_tx, _) = watch::channel(config.compat.clone());
        Self {
            themes_dir,
            port: config.injector.debug_port,
            config: Mutex::new(config),
            config_path,
            steam,
            perf_tx,
            active_tx,
            quit_tx,
            compat_tx,
            sleep_state: std::sync::OnceLock::new(),
            library: library::LibraryState::new(),
            update: tokio::sync::OnceCell::new(),
            autostart_exe,
        }
    }

    /// Connects the sleep-mode controller's state channel (once).
    pub fn set_sleep_state(&self, rx: watch::Receiver<crate::sleep::SleepState>) {
        let _ = self.sleep_state.set(rx);
    }

    fn sleep_json(&self) -> Value {
        use crate::sleep::SleepState as S;
        let Some(rx) = self.sleep_state.get() else {
            return json!({ "state": "off" });
        };
        match &*rx.borrow() {
            S::Off => json!({ "state": "off" }),
            S::Idle => json!({ "state": "idle" }),
            S::TrimmedHidden => json!({ "state": "trimmed_hidden" }),
            S::Active { app_id } => json!({ "state": "active", "app_id": app_id }),
            S::SkippedAntiCheat { app_id, kinds } => json!({
                "state": "skipped_anticheat",
                "app_id": app_id,
                "kinds": kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>(),
            }),
            S::SkippedUnknown { app_id, reason } => json!({
                "state": "skipped_unknown", "app_id": app_id, "reason": reason,
            }),
        }
    }

    pub fn compat_receiver(&self) -> watch::Receiver<CompatConfig> {
        self.compat_tx.subscribe()
    }

    /// The user agreed to try this Steam build: it is added to `allowed_builds` and saved.
    pub fn allow_build(&self, build: u64) -> Result<(), String> {
        let compat = self.update_config(|config| {
            if !config.compat.allowed_builds.contains(&build) {
                config.compat.allowed_builds.push(build);
            }
            Ok(config.compat.clone())
        })?;
        self.compat_tx.send_replace(compat);
        Ok(())
    }

    /// The service shuts down when this becomes `true` (the "Quit RuSteam" button in the UI).
    pub fn quit_receiver(&self) -> watch::Receiver<bool> {
        self.quit_tx.subscribe()
    }

    /// Is automatic backup on game exit enabled and the backup folder set?
    pub fn auto_backup_enabled(&self) -> bool {
        let config = self.config();
        config.backup.auto && config.backup.dir.is_some()
    }

    pub fn themes_dir(&self) -> &std::path::Path {
        &self.themes_dir
    }

    pub fn perf_receiver(&self) -> watch::Receiver<PerformanceConfig> {
        self.perf_tx.subscribe()
    }

    pub fn active_theme_receiver(&self) -> watch::Receiver<Selection> {
        self.active_tx.subscribe()
    }

    fn config(&self) -> MutexGuard<'_, Config> {
        self.config.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, config: &Config) -> Result<(), String> {
        config.save(&self.config_path).map_err(|e| e.to_string())
    }

    /// Applies `change` to a copy of the config and keeps it only if it was saved: a failed
    /// write must not leave the in-memory settings out of step with `config.toml` (the next
    /// successful save would otherwise persist a change the UI was told had failed).
    pub(crate) fn update_config<R>(
        &self,
        change: impl FnOnce(&mut Config) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut guard = self.config();
        let mut updated = guard.clone();
        let result = change(&mut updated)?;
        self.save(&updated)?;
        *guard = updated;
        Ok(result)
    }

    /// Handles a command coming from the UI.
    pub async fn dispatch(self: &Arc<Self>, command: &str, args: Value) -> BridgeResult {
        match command {
            "status" => Ok(self.status()),
            "settings" => Ok(self.settings()),
            "set_setting" => self.set_setting(args),
            "set_language" => self.set_language(&args),
            "themes" => self.themes(),
            "set_theme" => self.set_theme(args, false),
            "set_interface" => self.set_theme(args, true),
            "memory" => blocking_memory().await.map(|m| json!(m)),
            "clean_memory" => self.clean_memory().await,
            "set_autostart" => self.set_autostart(args),
            "onboarding_status" => self.onboarding(false),
            "onboarding_done" => self.onboarding(true),
            "update_status" => Ok(self.update_status().await),
            "update_link" => self.update_link(&args).await,
            "quit" => {
                self.quit_tx.send_replace(true);
                Ok(json!({ "quitting": true }))
            }
            other => self.dispatch_games(other, args).await,
        }
    }

    fn status(&self) -> Value {
        let config = self.config().clone();
        let build = self.steam.client_version().ok();
        let decision = compat::decide(build, &config.compat);
        let (state, text) = match decision {
            Decision::Allow => ("ok", "Compatible".to_string()),
            Decision::AllowWithWarning(reason) => ("warn", format!("{reason} (warn mode)")),
            Decision::Block(reason) => ("blocked", reason.to_string()),
        };
        json!({
            "rusteam_version": env!("CARGO_PKG_VERSION"),
            "steam_build": build,
            "compat": { "state": state, "text": text },
            "port_open": probe_debug_port(self.port) != PortProbe::Closed,
            "sleep": self.sleep_json(),
            "sgdb": { "configured": config.sgdb.api_key.is_some() },
            "backup": { "dir": config.backup.dir },
            "autostart": {
                "supported": self.autostart_exe.is_some(),
                "enabled": crate::autostart::is_enabled(),
            },
        })
    }

    fn set_autostart(&self, args: Value) -> BridgeResult {
        #[derive(Deserialize)]
        struct Args {
            value: bool,
        }
        let Args { value } = serde_json::from_value(args).map_err(|e| e.to_string())?;
        let exe = self
            .autostart_exe
            .as_deref()
            .ok_or("autostart is not supported in this program")?;
        crate::autostart::set(value, exe).map_err(|e| e.to_string())?;
        Ok(json!({ "enabled": crate::autostart::is_enabled() }))
    }

    /// Reads (`done == false`) or sets (`done == true`) the one-time onboarding callout flag in `state.toml`.
    fn onboarding(&self, done: bool) -> BridgeResult {
        let path = State::path_next_to(&self.config_path);
        let state = State::load(&path).map_err(|e| e.to_string())?;
        if done && !state.onboarding_shown {
            State::update(&path, |state| state.onboarding_shown = true)
                .map_err(|e| e.to_string())?;
        }
        Ok(json!({ "shown": done || state.onboarding_shown }))
    }

    fn settings(&self) -> Value {
        let config = self.config().clone();
        let perf = &config.performance;
        json!({
            "potato_mode": perf.potato_mode,
            "disable_animations": perf.disable_animations,
            "block_background_video": perf.block_background_video,
            "sleep_mode": perf.sleep_mode,
            "trim_when_hidden": perf.trim_when_hidden,
            "backup_auto": config.backup.auto,
            "idle_only": config.downloads.idle_only,
            "disable_gpu_compositing": config.launch.disable_gpu_compositing,
            "language": config.ui.language_or_default(),
            "update_check": config.updates.check,
            "hide_whats_new": config.ui.hide_whats_new,
            "show_hltb": config.ui.show_hltb,
            "show_fps": config.ui.show_fps,
            "shortcuts": if config.shortcuts.enabled { json!({
                "panel": config.shortcuts.panel,
                "potato_mode": config.shortcuts.potato_mode,
                "sleep_mode": config.shortcuts.sleep_mode,
                "game_tools": config.shortcuts.game_tools,
            }) } else { Value::Null },
        })
    }

    fn set_language(&self, args: &Value) -> BridgeResult {
        let code = args
            .get("code")
            .and_then(Value::as_str)
            .ok_or("language code missing")?;
        if !crate::config::SUPPORTED_LANGUAGES.contains(&code) {
            return Err(format!("unsupported language: {code}"));
        }
        self.update_config(|config| {
            config.ui.language = code.to_string();
            Ok(())
        })?;
        Ok(json!({ "language": code }))
    }

    fn set_setting(&self, args: Value) -> BridgeResult {
        #[derive(Deserialize)]
        struct Args {
            key: String,
            value: bool,
        }
        let Args { key, value } = serde_json::from_value(args).map_err(|e| e.to_string())?;

        let performance = self.update_config(|config| {
            match key.as_str() {
                "potato_mode" => config.performance.potato_mode = value,
                "disable_animations" => config.performance.disable_animations = value,
                "block_background_video" => config.performance.block_background_video = value,
                "idle_only" => config.downloads.idle_only = value,
                "backup_auto" => {
                    if value && config.backup.dir.is_none() {
                        return Err("backup_dir_unset".to_string());
                    }
                    config.backup.auto = value;
                }
                "backup_prune" => config.backup.prune = value,
                "disable_gpu_compositing" => config.launch.disable_gpu_compositing = value,
                "sleep_mode" => config.performance.sleep_mode = value,
                "trim_when_hidden" => config.performance.trim_when_hidden = value,
                "update_check" => config.updates.check = value,
                "hide_whats_new" => config.ui.hide_whats_new = value,
                "show_hltb" => config.ui.show_hltb = value,
                "show_fps" => config.ui.show_fps = value,
                other => return Err(format!("unknown setting: {other}")),
            }
            Ok(config.performance.clone())
        })?;
        self.perf_tx.send_replace(performance);
        Ok(json!({ "key": key, "value": value }))
    }

    fn themes(&self) -> BridgeResult {
        let entries = theme::list(&self.themes_dir).map_err(|e| e.to_string())?;
        let items: Vec<Value> = entries
            .into_iter()
            .map(|entry| match entry.meta {
                Ok(meta) => json!({
                    "id": entry.id, "name": meta.name, "error": null, "palette": meta.palette,
                    "interface": meta.kind == "interface", "high_end": meta.high_end,
                }),
                Err(e) => json!({ "id": entry.id, "name": "", "error": e.to_string() }),
            })
            .collect();
        Ok(json!({
            "dir": self.themes_dir.display().to_string(),
            "active": self.config().theme.active,
            "interface": self.config().theme.interface,
            "items": items,
        }))
    }

    fn set_theme(&self, args: Value, interface: bool) -> BridgeResult {
        #[derive(Deserialize)]
        struct Args {
            name: Option<String>,
        }
        let Args { name } = serde_json::from_value(args).map_err(|e| e.to_string())?;
        if let Some(name) = &name {
            // Validate before selecting: an invalid theme must not corrupt the setting.
            theme::load(&self.themes_dir, name).map_err(|e| e.to_string())?;
            if theme::is_interface(&self.themes_dir, name) != interface {
                return Err("wrong kind of theme".to_string());
            }
        }
        let selection = self.update_config(|config| {
            let slot = if interface {
                &mut config.theme.interface
            } else {
                &mut config.theme.active
            };
            *slot = name.clone();
            Ok(Selection {
                interface: config.theme.interface.clone(),
                theme: config.theme.active.clone(),
            })
        })?;
        self.active_tx.send_replace(selection);
        Ok(json!({ "active": name }))
    }

    async fn clean_memory(&self) -> BridgeResult {
        let before = blocking_memory().await?;
        rusteam_injector::art::release_memory(self.port)
            .await
            .map_err(|e| e.to_string())?;
        sleep(CLEAN_SETTLE).await;
        let after = blocking_memory().await?;
        Ok(json!({ "before_mb": before.private_mb, "after_mb": after.private_mb }))
    }
}

async fn blocking_memory() -> Result<MemoryInfo, String> {
    tokio::task::spawn_blocking(memory::steam_memory)
        .await
        .map_err(|e| e.to_string())
}

/// `Bridge` implementation: forwards commands coming from JS to `App`.
pub struct AppBridge(pub Arc<App>);

impl Bridge for AppBridge {
    fn handle(&self, command: String, args: Value) -> BoxFuture<'static, BridgeResult> {
        let app = self.0.clone();
        Box::pin(async move { app.dispatch(&command, args).await })
    }
}

/// Combines the theme CSS and performance settings and publishes the content to send to Steam.
pub async fn run_publisher(
    mut theme_css: watch::Receiver<Option<Arc<ThemeContent>>>,
    mut perf: watch::Receiver<PerformanceConfig>,
    ui: bool,
    tx: watch::Sender<Css>,
    mut shutdown: watch::Receiver<bool>,
) {
    let (mut theme_fixed, mut perf_fixed) = (false, false);
    loop {
        let mut payload = performance::payload(theme_css.borrow().as_deref(), &perf.borrow());
        payload.ui = ui;
        let next = (!payload.is_empty()).then(|| Arc::new(payload));
        tx.send_if_modified(|current| {
            let changed = *current != next;
            if changed {
                *current = next;
            }
            changed
        });

        tokio::select! {
            _ = shutdown.changed() => return,
            changed = theme_css.changed(), if !theme_fixed => {
                if changed.is_err() { theme_fixed = true; }
            }
            changed = perf.changed(), if !perf_fixed => {
                if changed.is_err() { perf_fixed = true; }
            }
        }
        if theme_fixed && perf_fixed {
            // Both sources are closed; the last content stays in effect, wait for shutdown.
            let _ = shutdown.changed().await;
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::testing::fake_steam;
    use tokio::time::timeout;

    fn app_with(config: Config) -> (tempfile::TempDir, Arc<App>) {
        let (dir, steam, _) = fake_steam();
        let config_path = dir.path().join("cfg").join("config.toml");
        config.save(&config_path).unwrap();
        (dir, Arc::new(App::new(config, config_path, steam, None)))
    }

    #[tokio::test]
    async fn allowing_a_build_updates_config_file_and_channel_once() {
        let (_dir, app) = app_with(Config::default());
        let mut rx = app.compat_receiver();
        rx.borrow_and_update();

        app.allow_build(42).unwrap();
        app.allow_build(42).unwrap();

        assert!(rx.has_changed().unwrap());
        assert_eq!(rx.borrow().allowed_builds, vec![42]);
        let saved = Config::load_or_create(&app.config_path).unwrap();
        assert_eq!(saved.compat.allowed_builds, vec![42]);
    }

    /// Makes saving fail: the temporary file name is taken by a directory.
    fn break_saving(app: &App) {
        std::fs::create_dir_all(app.config_path.with_extension("toml.tmp")).unwrap();
    }

    #[tokio::test]
    async fn failed_save_leaves_memory_and_channels_unchanged() {
        let (_dir, app) = app_with(Config::default());
        let mut perf = app.perf_receiver();
        let mut active = app.active_theme_receiver();
        let mut compat = app.compat_receiver();
        perf.borrow_and_update();
        active.borrow_and_update();
        compat.borrow_and_update();
        let themes = app.themes_dir.join("good");
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(themes.join("theme.css"), "a{}").unwrap();
        break_saving(&app);

        assert!(app
            .dispatch(
                "set_setting",
                json!({ "key": "potato_mode", "value": true })
            )
            .await
            .is_err());
        assert!(app
            .dispatch("set_theme", json!({ "name": "good" }))
            .await
            .is_err());
        assert!(app
            .dispatch("set_language", json!({ "code": "tr" }))
            .await
            .is_err());
        assert!(app.allow_build(7).is_err());

        let config = app.config().clone();
        assert!(!config.performance.potato_mode);
        assert_eq!(config.theme.active, None);
        assert!(config.compat.allowed_builds.is_empty());
        assert_eq!(config.ui, Config::default().ui);
        assert!(!perf.has_changed().unwrap());
        assert!(!active.has_changed().unwrap());
        assert!(!compat.has_changed().unwrap());
    }

    #[tokio::test]
    async fn idle_minutes_are_saved_and_used_at_once() {
        let (_dir, app) = app_with(Config::default());
        app.dispatch("set_idle_minutes", json!({ "value": 1 }))
            .await
            .unwrap();
        let saved = Config::load_or_create(&app.config_path).unwrap();
        assert_eq!(saved.downloads.idle_minutes, 1);
        assert_eq!(app.download_settings().idle_threshold.as_secs(), 60);
    }

    #[tokio::test]
    async fn backup_auto_needs_a_backup_folder_and_language_is_validated() {
        let (_dir, app) = app_with(Config::default());
        let err = app
            .dispatch(
                "set_setting",
                json!({ "key": "backup_auto", "value": true }),
            )
            .await
            .unwrap_err();
        assert_eq!(err, "backup_dir_unset");
        let i18n = include_str!("../../rusteam-injector/assets/i18n.js");
        assert_eq!(i18n.matches(&format!("err_{err}:")).count(), 6);
        for args in [json!({ "code": "xx" }), json!({}), json!({ "code": 5 })] {
            assert!(app.dispatch("set_language", args).await.is_err());
        }
        app.dispatch("set_language", json!({ "code": "tr" }))
            .await
            .unwrap();
        assert_eq!(app.settings()["language"], json!("tr"));
    }

    #[tokio::test]
    async fn onboarding_is_shown_until_marked_done_and_keeps_other_state() {
        let (_dir, app) = app_with(Config::default());
        let state_path = State::path_next_to(&app.config_path);
        State {
            autostart_asked: true,
            ..State::default()
        }
        .save(&state_path)
        .unwrap();

        let shown = |v: Value| v["shown"].as_bool().unwrap();
        assert!(!shown(
            app.dispatch("onboarding_status", Value::Null)
                .await
                .unwrap()
        ));
        assert!(shown(
            app.dispatch("onboarding_done", Value::Null).await.unwrap()
        ));
        assert!(shown(
            app.dispatch("onboarding_status", Value::Null)
                .await
                .unwrap()
        ));

        let saved = State::load(&state_path).unwrap();
        assert!(saved.onboarding_shown && saved.autostart_asked);
    }

    #[tokio::test]
    async fn settings_expose_shortcuts_unless_disabled() {
        let (_dir, app) = app_with(Config::default());
        let settings = app.dispatch("settings", Value::Null).await.unwrap();
        assert_eq!(settings["shortcuts"]["panel"], "Alt+R");

        let mut config = Config::default();
        config.shortcuts.enabled = false;
        let (_dir, app) = app_with(config);
        let settings = app.dispatch("settings", Value::Null).await.unwrap();
        assert!(settings["shortcuts"].is_null());
    }

    #[tokio::test]
    async fn updates_switched_off_never_touch_the_network() {
        let mut config = Config::default();
        config.updates.check = false;
        let (_dir, app) = app_with(config);
        let status = app.dispatch("update_status", Value::Null).await.unwrap();
        assert_eq!(status["available"], false);
        let args = json!({ "which": "release" });
        let err = app.dispatch("update_link", args).await.unwrap_err();
        assert_eq!(err, "update_none");
    }

    #[tokio::test]
    async fn the_update_check_can_be_switched_off_from_the_panel() {
        let (_dir, app) = app_with(Config::default());
        let args = json!({ "key": "update_check", "value": false });
        app.dispatch("set_setting", args).await.unwrap();
        let settings = app.dispatch("settings", Value::Null).await.unwrap();
        assert_eq!(settings["update_check"], false);
    }

    #[tokio::test]
    async fn unknown_commands_are_rejected() {
        let (_dir, app) = app_with(Config::default());
        let err = app.dispatch("rm_rf", Value::Null).await.unwrap_err();
        assert!(err.contains("unknown command"));
    }

    #[tokio::test]
    async fn set_setting_updates_config_file_and_channel() {
        let (_dir, app) = app_with(Config::default());
        let mut perf = app.perf_receiver();
        perf.borrow_and_update();

        app.dispatch(
            "set_setting",
            json!({ "key": "potato_mode", "value": true }),
        )
        .await
        .unwrap();

        assert!(perf.has_changed().unwrap());
        assert!(perf.borrow().potato_mode);
        let saved = Config::load_or_create(&app.config_path).unwrap();
        assert!(saved.performance.potato_mode);
        assert_eq!(app.settings()["potato_mode"], json!(true));
    }

    #[tokio::test]
    async fn set_setting_rejects_unknown_keys_and_bad_args() {
        let (_dir, app) = app_with(Config::default());
        for args in [
            json!({ "key": "sleep_cap_mb", "value": true }),
            json!({ "key": "steam_path", "value": true }),
            json!({ "key": "potato_mode", "value": "yes" }),
            json!({ "value": true }),
            Value::Null,
        ] {
            assert!(
                app.dispatch("set_setting", args.clone()).await.is_err(),
                "{args}"
            );
        }
        assert_eq!(app.config().performance, PerformanceConfig::default());
    }

    #[tokio::test]
    async fn backup_keep_is_validated() {
        let (_dir, app) = app_with(Config::default());
        for args in [json!({ "keep": 0 }), json!({ "keep": 101 }), json!({})] {
            assert!(app.dispatch("set_backup_keep", args).await.is_err());
        }
        app.dispatch("set_backup_keep", json!({ "keep": 3 }))
            .await
            .unwrap();
        let saved = Config::load_or_create(&app.config_path).unwrap();
        assert_eq!(saved.backup.keep, 3);
        assert!(!saved.backup.prune);
    }

    #[tokio::test]
    async fn set_theme_validates_before_changing_anything() {
        let (dir, app) = app_with(Config::default());
        let themes = dir.path().join("cfg").join("themes");
        std::fs::create_dir_all(themes.join("good")).unwrap();
        std::fs::write(themes.join("good").join("theme.css"), "a{}").unwrap();
        let mut active = app.active_theme_receiver();
        active.borrow_and_update();

        assert!(app
            .dispatch("set_theme", json!({ "name": "../escape" }))
            .await
            .is_err());
        assert!(app
            .dispatch("set_theme", json!({ "name": "missing" }))
            .await
            .is_err());
        assert!(!active.has_changed().unwrap());
        assert_eq!(app.config().theme.active, None);

        app.dispatch("set_theme", json!({ "name": "good" }))
            .await
            .unwrap();
        assert_eq!(active.borrow().theme.as_deref(), Some("good"));
        assert_eq!(
            Config::load_or_create(&app.config_path)
                .unwrap()
                .theme
                .active,
            Some("good".to_string())
        );

        app.dispatch("set_theme", json!({ "name": null }))
            .await
            .unwrap();
        assert_eq!(*active.borrow(), Selection::default());
    }

    #[tokio::test]
    async fn an_interface_is_picked_separately_from_the_color_theme() {
        let (dir, app) = app_with(Config::default());
        let themes = dir.path().join("cfg").join("themes");
        for (name, manifest) in [("flat", "kind = \"interface\""), ("red", "name = \"Red\"")] {
            std::fs::create_dir_all(themes.join(name)).unwrap();
            std::fs::write(themes.join(name).join("theme.toml"), manifest).unwrap();
            std::fs::write(themes.join(name).join("theme.css"), "a{}").unwrap();
        }
        assert!(app
            .dispatch("set_theme", json!({ "name": "flat" }))
            .await
            .is_err());
        assert!(app
            .dispatch("set_interface", json!({ "name": "red" }))
            .await
            .is_err());
        app.dispatch("set_theme", json!({ "name": "red" }))
            .await
            .unwrap();
        app.dispatch("set_interface", json!({ "name": "flat" }))
            .await
            .unwrap();
        let picked = app.active_theme_receiver().borrow().clone();
        assert_eq!(picked.interface.as_deref(), Some("flat"));
        assert_eq!(picked.theme.as_deref(), Some("red"));
    }

    #[test]
    fn an_interface_saved_as_the_theme_moves_to_its_own_setting() {
        let (dir, steam, _) = fake_steam();
        let config_path = dir.path().join("cfg").join("config.toml");
        let adwaita = dir.path().join("cfg").join("themes").join("adwaita");
        std::fs::create_dir_all(adwaita).unwrap();
        let mut config = Config::default();
        config.theme.active = Some("adwaita".to_string());
        let app = App::new(config, config_path, steam, None);
        let picked = app.active_theme_receiver().borrow().clone();
        assert_eq!(picked.interface.as_deref(), Some("adwaita"));
        assert_eq!(picked.theme, None);
    }

    #[tokio::test]
    async fn themes_lists_installed_themes_and_marks_active() {
        let (dir, app) = app_with(Config::default());
        let themes = dir.path().join("cfg").join("themes");
        std::fs::create_dir_all(themes.join("a")).unwrap();
        std::fs::write(themes.join("a").join("theme.toml"), "name = \"Alpha\"\n").unwrap();
        let result = app.dispatch("themes", Value::Null).await.unwrap();
        assert_eq!(result["items"][0]["id"], json!("a"));
        assert_eq!(result["items"][0]["name"], json!("Alpha"));
        assert_eq!(result["active"], Value::Null);
    }

    #[tokio::test]
    async fn status_reports_compat_for_the_detected_steam() {
        let (_dir, app) = app_with(Config::default());
        let status = app.dispatch("status", Value::Null).await.unwrap();
        // The fake Steam carries a tested build.
        assert_eq!(status["compat"]["state"], json!("ok"));
        assert_eq!(status["steam_build"], json!(compat::TESTED_BUILDS[0]));
    }

    #[tokio::test]
    async fn publisher_combines_theme_and_performance_and_ui_flag() {
        let (theme_tx, theme_rx) = watch::channel::<Option<Arc<ThemeContent>>>(None);
        let (perf_tx, perf_rx) = watch::channel(PerformanceConfig::default());
        let (out_tx, mut out_rx) = watch::channel::<Css>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_publisher(theme_rx, perf_rx, true, out_tx, stop_rx));

        // Only the UI is on: the content is not empty.
        timeout(Duration::from_secs(5), async {
            while out_rx.borrow_and_update().is_none() {
                out_rx.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert!(out_rx.borrow().as_ref().unwrap().ui);

        theme_tx
            .send(Some(Arc::new(ThemeContent {
                css: "a{}\n".to_string(),
                palette: None,
            })))
            .unwrap();
        out_rx.changed().await.unwrap();
        assert!(out_rx
            .borrow_and_update()
            .as_ref()
            .unwrap()
            .css
            .contains("a{}"));

        let perf = PerformanceConfig {
            disable_animations: true,
            ..PerformanceConfig::default()
        };
        perf_tx.send(perf).unwrap();
        out_rx.changed().await.unwrap();
        assert!(out_rx
            .borrow_and_update()
            .as_ref()
            .unwrap()
            .css
            .contains("animation-duration"));

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn publisher_without_ui_and_features_publishes_nothing() {
        let (_theme_tx, theme_rx) = watch::channel::<Option<Arc<ThemeContent>>>(None);
        let (_perf_tx, perf_rx) = watch::channel(PerformanceConfig::default());
        let (out_tx, out_rx) = watch::channel::<Css>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run_publisher(theme_rx, perf_rx, false, out_tx, stop_rx));
        sleep(Duration::from_millis(100)).await;
        assert!(out_rx.borrow().is_none());
        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }
}
