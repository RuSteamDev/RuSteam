//! Library utilities and panel settings: shortcuts, random game, launch options, anti-cheat badge,
//! settings transfer and the in-app update.

use std::path::PathBuf;
use std::sync::Arc;

use rusteam_injector::art;
use serde_json::{json, Value};

use super::App;
use crate::config::ShortcutsConfig;
use crate::engine::{self, Engine};
use crate::state::State;
use crate::{anticheat, fps, hltb, pcgw, steam_settings, transfer};

type Reply = Result<Value, String>;

/// The only launch options the panel can add or remove.
fn all_flags() -> impl Iterator<Item = &'static str> {
    [
        Some(Engine::Source),
        Some(Engine::Unity),
        Some(Engine::Unreal),
    ]
    .into_iter()
    .flat_map(engine::launch_flags)
    .copied()
}

fn app_id(args: &Value) -> Result<u32, String> {
    args.get("app_id")
        .and_then(Value::as_u64)
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| "invalid game ID (app_id)".to_string())
}

fn random_script(mode: &str) -> Option<String> {
    let (source, filter) = match mode {
        "installed" => ("allAppsCollection", "a.installed"),
        "favorites" => ("GetCollection('favorite')", "true"),
        "unplayed" => (
            "allAppsCollection",
            "!a.minutes_playtime_forever && !a.rt_last_time_played",
        ),
        "all" => ("allAppsCollection", "true"),
        _ => return None,
    };
    Some(format!(
        "(() => {{ const pool = (collectionStore.{source}?.allApps || []).filter((a) => a.app_type === 1 && ({filter})); \
         if (!pool.length) return null; const g = pool[Math.floor(Math.random() * pool.length)]; \
         SteamClient.URL.ExecuteSteamURL('steam://nav/games/details/' + g.appid); \
         return {{ app_id: g.appid, name: g.display_name }}; }})()"
    ))
}
/// `Ctrl`/`Alt` plus one letter or digit (optionally `Shift`), in canonical order; empty turns it off.
fn normalize_combo(text: &str) -> Option<String> {
    if text.is_empty() {
        return Some(String::new());
    }
    let (mut ctrl, mut alt, mut shift, mut key) = (false, false, false, None);
    for part in text.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            p if p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric() && key.is_none() => {
                key = Some(p.to_ascii_uppercase());
            }
            _ => return None,
        }
    }
    let key = key.filter(|_| ctrl || alt)?;
    let mut out = String::new();
    for (on, name) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(&key);
    Some(out)
}

fn set_combo(shortcuts: &mut ShortcutsConfig, key: &str, combo: String) -> Result<(), String> {
    let slots = [
        ("panel", &mut shortcuts.panel),
        ("potato_mode", &mut shortcuts.potato_mode),
        ("sleep_mode", &mut shortcuts.sleep_mode),
        ("game_tools", &mut shortcuts.game_tools),
    ];
    let taken = !combo.is_empty()
        && slots
            .iter()
            .any(|(name, value)| *name != key && normalize_combo(value).as_ref() == Some(&combo));
    if taken {
        return Err("shortcut_taken".to_string());
    }
    let (_, slot) = slots
        .into_iter()
        .find(|(name, _)| *name == key)
        .ok_or("unknown shortcut")?;
    *slot = combo;
    Ok(())
}

impl App {
    pub(super) async fn dispatch_extras(self: &Arc<Self>, command: &str, args: Value) -> Reply {
        match command {
            "set_shortcut" => self.set_shortcut(&args),
            "random_game" => self.random_game(&args).await,
            "launch_options" => self.launch_options(&args).await,
            "set_launch_option" => self.set_launch_option(&args).await,
            "popups" => self.popups().await,
            "set_popups" => self.set_popups(&args).await,
            "anticheat" => self.anticheat_badge(&args).await,
            "game_extras" => self.game_extras(&args).await,
            "restore_steam_settings" => self.restore_steam_settings().await,
            "export_settings" => self.export_settings().await,
            "import_settings" => self.import_settings().await,
            "update_install" => self.update_install().await,
            other => self.dispatch_library(other, args).await,
        }
    }

    fn set_shortcut(&self, args: &Value) -> Reply {
        let text = |name: &str| args.get(name).and_then(Value::as_str);
        let key = text("key").ok_or("missing key")?;
        let combo = text("combo")
            .and_then(normalize_combo)
            .ok_or("shortcut_invalid")?;
        self.update_config(|config| set_combo(&mut config.shortcuts, key, combo.clone()))?;
        Ok(json!({ "key": key, "combo": combo }))
    }

    async fn steam_eval(&self, script: &str) -> Reply {
        art::eval_in_steam_ui(self.port, script)
            .await
            .map_err(|e| e.to_string())
    }

    async fn random_game(&self, args: &Value) -> Reply {
        let script = args
            .get("mode")
            .and_then(Value::as_str)
            .and_then(random_script)
            .ok_or("unknown mode")?;
        let game = self.steam_eval(&script).await?;
        Ok(json!({ "game": game }))
    }

    async fn launch_options(&self, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        let current = steam_settings::read_launch_options(self.port, app_id).await?;
        let steam = self.steam.clone();
        let wiki = pcgw::Store::new(self.cache_dir().join("pcgw"));
        // The game folder first; PCGamingWiki covers games that are not installed.
        let engine = tokio::task::spawn_blocking(move || {
            anticheat::find_install_dir(&steam, app_id)
                .and_then(|dir| engine::detect(&dir))
                .or_else(|| Engine::from_name(&wiki.get(app_id).ok()??.engine?))
        })
        .await
        .map_err(|e| e.to_string())?;
        let is_set = |flag: &str| current.split(' ').any(|t| t == flag);
        let mut shown = engine::launch_flags(engine).to_vec();
        // A flag that is already set stays visible, so it can always be removed.
        for flag in all_flags() {
            if is_set(flag) && !shown.contains(&flag) {
                shown.push(flag);
            }
        }
        let flags: Vec<Value> = shown
            .iter()
            .map(|flag| json!({ "flag": flag, "on": is_set(flag) }))
            .collect();
        Ok(json!({ "options": current, "flags": flags, "engine": engine.map(Engine::name) }))
    }

    async fn set_launch_option(&self, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        let flag = args
            .get("flag")
            .and_then(Value::as_str)
            .filter(|f| all_flags().any(|known| known == *f))
            .ok_or("unknown launch option")?;
        let on = args
            .get("value")
            .and_then(Value::as_bool)
            .ok_or("missing value")?;
        let current = steam_settings::read_launch_options(self.port, app_id).await?;
        let was_on = current.split(' ').any(|t| t == flag);
        self.remember(|state| steam_settings::remember_flag(state, app_id, flag, was_on, on))?;
        let updated = steam_settings::with_flag(&current, flag, on);
        steam_settings::write_launch_options(self.port, app_id, &updated).await?;
        Ok(json!({ "options": updated }))
    }

    /// Writes the previous value to `state.toml` before Steam is changed, for `cleanup`.
    fn remember(&self, record: impl FnOnce(&mut State)) -> Result<(), String> {
        let path = State::path_next_to(&self.config_path);
        let mut state = State::load(&path).map_err(|e| e.to_string())?;
        record(&mut state);
        state.save(&path).map_err(|e| e.to_string())
    }

    async fn restore_steam_settings(&self) -> Reply {
        let path = State::path_next_to(&self.config_path);
        match steam_settings::restore(self.port, &path).await? {
            (restored, None) => Ok(json!({ "restored": restored })),
            (_, Some(error)) => Err(error),
        }
    }

    /// HowLongToBeat times and the FPS estimate, each only if the user turned it on.
    async fn game_extras(&self, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        let (show_hltb, show_fps) = {
            let config = self.config();
            (config.ui.show_hltb, config.ui.show_fps)
        };
        let name = if show_hltb {
            let script = format!("appStore.GetAppOverviewByAppID({app_id})?.display_name ?? null");
            let value = self.steam_eval(&script).await.unwrap_or_default();
            value.as_str().map(str::to_string)
        } else {
            None
        };
        let cache = self.config_path.with_file_name("hltb.json");
        tokio::task::spawn_blocking(move || {
            let hltb = name.and_then(|name| hltb::lookup(&name, &cache));
            let fps = show_fps.then(|| fps::estimate(app_id)).flatten();
            json!({ "hltb": hltb, "fps": fps })
        })
        .await
        .map_err(|e| e.to_string())
    }

    /// Steam's own "news and special offers" popups setting.
    async fn popups(&self) -> Reply {
        let value = self
            .steam_eval("settingsStore.clientSettings.enable_marketing_messages")
            .await?;
        let enabled = value.as_bool().ok_or("popups_unreadable")?;
        Ok(json!({ "enabled": enabled }))
    }

    async fn set_popups(&self, args: &Value) -> Reply {
        let value = args
            .get("value")
            .and_then(Value::as_bool)
            .ok_or("missing value")?;
        let was = self.popups().await?["enabled"] == true;
        self.remember(|state| steam_settings::remember_popups(state, was, value))?;
        steam_settings::write_popups(self.port, value).await?;
        Ok(json!({ "enabled": value }))
    }

    async fn anticheat_badge(self: &Arc<Self>, args: &Value) -> Reply {
        let app_id = app_id(args)?;
        let this = Arc::clone(self);
        let status = tokio::task::spawn_blocking(move || {
            // The badge describes the game, so running processes (e.g. Vanguard's `vgc.exe`, which is
            // always on) are left out.
            let local = anticheat::check_local_with(&this.steam, app_id, Vec::new());
            let listed = this.store_anticheat().lookup(app_id).unwrap_or_default();
            anticheat::with_listed(local, &listed)
        })
        .await
        .map_err(|e| e.to_string())?;
        let kinds: Vec<String> = status.kinds().iter().map(ToString::to_string).collect();
        Ok(json!({ "kinds": kinds }))
    }

    async fn export_settings(&self) -> Reply {
        let config = self.config().clone();
        let themes = self.themes_dir.clone();
        tokio::task::spawn_blocking(move || -> Reply {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("zip", &["zip"])
                .set_file_name("rusteam-settings.zip")
                .save_file()
            else {
                return Ok(json!({ "path": null }));
            };
            transfer::export(&config, &themes, &path)?;
            Ok(json!({ "path": path }))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn import_settings(&self) -> Reply {
        let picked: Option<PathBuf> = tokio::task::spawn_blocking(|| {
            rfd::FileDialog::new()
                .add_filter("zip", &["zip"])
                .pick_file()
        })
        .await
        .map_err(|e| e.to_string())?;
        match picked {
            Some(path) => self.import_from(&path),
            None => Ok(json!({ "imported": false })),
        }
    }

    fn import_from(&self, path: &std::path::Path) -> Reply {
        let bundle = transfer::read(path)?;
        let skipped = bundle.write_themes(&self.themes_dir)?;
        let (performance, selection) = self.update_config(|config| {
            bundle.apply(config, &self.themes_dir);
            Ok((
                config.performance.clone(),
                crate::theme::Selection {
                    interface: config.theme.interface.clone(),
                    theme: config.theme.active.clone(),
                },
            ))
        })?;
        self.perf_tx.send_replace(performance);
        self.active_tx.send_replace(selection);
        Ok(json!({ "imported": true, "skipped": skipped }))
    }

    async fn update_install(&self) -> Reply {
        static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _running = RUNNING.try_lock().map_err(|_| "update_failed|busy")?;
        let info = self.available_update().await.ok_or("update_none")?;
        let version = info.version.clone();
        let exe = crate::updater::updater_exe().ok_or("update_manual")?;
        let dir = exe.parent().ok_or("update_manual")?.to_path_buf();
        let status = tokio::task::spawn_blocking(move || {
            std::process::Command::new(exe).arg(version).status()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("update_failed|{e}"))?;
        if !status.success() {
            return Err(format!("update_failed|{}", status.code().unwrap_or(-1)));
        }
        std::process::Command::new(dir.join("rusteam.exe"))
            .arg(crate::updater::AFTER_UPDATE_ARG)
            .spawn()
            .map_err(|e| format!("update_failed|{e}"))?;
        self.quit_tx.send_replace(true);
        Ok(json!({ "restarting": true }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_validated_and_stay_unique() {
        assert_eq!(normalize_combo("shift + alt+r").unwrap(), "Alt+Shift+R");
        assert_eq!(normalize_combo("").unwrap(), "");
        for bad in ["R", "Shift+R", "Alt+", "Alt+F1", "Alt+R+T", "Alt+;"] {
            assert_eq!(normalize_combo(bad), None, "{bad}");
        }
        let mut s = ShortcutsConfig::default();
        assert!(set_combo(&mut s, "panel", "Alt+P".into()).is_err());
        set_combo(&mut s, "panel", "Ctrl+K".into()).unwrap();
        assert_eq!(s.panel, "Ctrl+K");
        assert!(set_combo(&mut s, "nope", "Ctrl+J".into()).is_err());
    }
}
