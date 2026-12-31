//! `rusteam-core cleanup`: undoes every change RuSteam made to the system and to Steam.
//!
//! The uninstaller runs this before deleting any files. Each step is independent and best-effort; one
//! failing step never stops the others. Nothing here touches files RuSteam did not create:
//!
//! 1. Removes everything injected into the open Steam windows (CSS, tab/panel, palette, video blocker).
//! 2. Unfreezes games frozen with the update freezer (clears the read-only attribute on
//!    `appmanifest_<id>.acf`, restores Steam's default auto-update behaviour).
//! 3. Deletes the "Series: ..." collections RuSteam created.
//! 4. Removes the "start with Windows" registry value.
//! 5. Removes the debug flag file **only if RuSteam created it**.
//! 6. Puts back launch options and the news popup setting the panel changed.
//!
//! Custom artwork applied through Steam's own API is stored by Steam itself and is not tracked by
//! RuSteam; clear it from the game's "Game Tools > Artwork" tab before uninstalling if you want it gone.

use std::path::Path;

use rusteam_injector::{art, probe_debug_port, style, PortProbe};

use crate::config::Config;
use crate::state::State;
use crate::steam::flag::{self, DisableOutcome};
use crate::steam::SteamInstall;
use crate::{autostart, freezer, series, steam_settings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub name: &'static str,
    pub outcome: Result<String, String>,
}

fn ok(name: &'static str, text: impl Into<String>) -> Step {
    Step {
        name,
        outcome: Ok(text.into()),
    }
}

fn failed(name: &'static str, text: impl ToString) -> Step {
    Step {
        name,
        outcome: Err(text.to_string()),
    }
}

async fn restore_settings(state_path: &Path, port: u16, steam_online: bool) -> Step {
    const NAME: &str = "Steam settings";
    let changed = State::load(state_path)
        .map(|state| steam_settings::has_changes(&state))
        .unwrap_or(false);
    if !changed {
        return ok(NAME, "no launch option or popup setting to restore");
    }
    if !steam_online {
        return ok(
            NAME,
            "not restored (Steam is not reachable): launch options and news popups stay as the panel set them; start Steam and run `rusteam-core cleanup` again",
        );
    }
    match steam_settings::restore(port, state_path).await {
        Ok((n, None)) => ok(NAME, format!("restored {n} setting(s)")),
        Ok((n, Some(e))) => failed(NAME, format!("restored {n}, the rest failed: {e}")),
        Err(e) => failed(NAME, e),
    }
}

pub async fn run(
    config: &Config,
    steam: Option<&SteamInstall>,
    state_path: &Path,
    exe: Option<&Path>,
) -> Vec<Step> {
    let port = config.injector.debug_port;
    let steam_online = probe_debug_port(port) == PortProbe::Steam;
    let mut steps = Vec::new();

    steps.push(if steam_online {
        match style::remove_from_all(port).await {
            Ok(reports) => {
                let cleaned = reports.iter().filter(|r| r.outcome.is_ok()).count();
                ok(
                    "Steam interface",
                    format!("removed RuSteam from {cleaned} window(s)"),
                )
            }
            Err(e) => failed("Steam interface", e),
        }
    } else {
        ok(
            "Steam interface",
            "Steam is not running with the debug port; in-page changes disappear when Steam restarts",
        )
    });

    steps.push(unfreeze_all(config, steam, port, steam_online).await);

    steps.push(if steam_online {
        let owned = State::load(state_path)
            .map(|state| state.series_collections)
            .unwrap_or_default();
        match art::eval_in_steam_ui(port, &series::remove_script(&owned)).await {
            Ok(removed) => ok(
                "Series collections",
                format!("removed {} collection(s)", removed.as_u64().unwrap_or(0)),
            ),
            Err(e) => failed("Series collections", e),
        }
    } else {
        ok(
            "Series collections",
            "skipped (Steam is not reachable); remove them from the RuSteam panel if you want them gone",
        )
    });

    steps.push(restore_settings(state_path, port, steam_online).await);

    steps.push(match exe {
        Some(exe) if autostart::is_enabled() => match autostart::set(false, exe) {
            Ok(()) => ok("Start with Windows", "removed"),
            Err(e) => failed("Start with Windows", e),
        },
        _ => ok("Start with Windows", "was not enabled"),
    });

    steps.push(match steam {
        None => ok("Debug flag", "Steam not found; nothing to do"),
        Some(steam) => match flag::disable(steam, state_path) {
            Ok(DisableOutcome::Removed) => ok(
                "Debug flag",
                "removed (it was created by RuSteam); restart Steam to close the debug port",
            ),
            Ok(DisableOutcome::Absent) => ok("Debug flag", "was not present"),
            Ok(DisableOutcome::NotOwned) => {
                ok("Debug flag", "left in place: it was not created by RuSteam")
            }
            Err(e) => failed("Debug flag", e),
        },
    });
    steps
}

async fn unfreeze_all(
    config: &Config,
    steam: Option<&SteamInstall>,
    port: u16,
    steam_online: bool,
) -> Step {
    let name = "Frozen games";
    let apps = &config.freezer.apps;
    if apps.is_empty() {
        return ok(name, "none");
    }
    let Some(steam) = steam else {
        return failed(name, "Steam not found");
    };
    let mut unlocked = 0;
    let mut errors = Vec::new();
    for app_id in apps {
        if let Some(manifest) = freezer::manifest_path(steam, *app_id) {
            match freezer::set_readonly(&manifest, false) {
                Ok(()) => unlocked += 1,
                Err(e) => errors.push(format!("{app_id}: {e}")),
            }
        }
        if steam_online {
            let script = format!(
                "(() => {{ SteamClient.Apps.SetAppAutoUpdateBehavior({app_id}, 0); return true; }})()"
            );
            if let Err(e) = art::eval_in_steam_ui(port, &script).await {
                errors.push(format!("{app_id}: could not restore auto-update: {e}"));
            }
        }
    }
    if errors.is_empty() {
        ok(name, format!("unlocked {unlocked} game(s)"))
    } else {
        failed(name, errors.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::testing::fake_steam;

    #[tokio::test]
    async fn cleanup_without_steam_online_unlocks_manifests_and_keeps_foreign_flag() {
        let (_tmp, steam, state_path) = fake_steam();
        let steamapps = steam.root().join("steamapps");
        std::fs::create_dir_all(&steamapps).unwrap();
        let manifest = steamapps.join("appmanifest_5.acf");
        std::fs::write(&manifest, "\"AppState\"\n{\n}\n").unwrap();
        freezer::set_readonly(&manifest, true).unwrap();
        std::fs::write(steam.debug_flag_path(), b"").unwrap();

        let mut config = Config::default();
        config.injector.debug_port = 1; // nothing listens here
        config.freezer.apps = vec![5];

        let steps = run(&config, Some(&steam), &state_path, None).await;
        assert!(steps.iter().all(|s| s.outcome.is_ok()), "{steps:?}");
        assert!(!freezer::is_readonly(&manifest));
        assert!(
            steam.debug_flag_path().exists(),
            "a flag we did not create must stay"
        );
        let flag_step = steps.iter().find(|s| s.name == "Debug flag").unwrap();
        assert!(flag_step
            .outcome
            .as_ref()
            .unwrap()
            .contains("not created by RuSteam"));
    }
}
