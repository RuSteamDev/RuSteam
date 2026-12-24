//! Update freezer: prevents Steam from automatically updating a modded game.
//!
//! Three layers, all reversible:
//! 1. Steam's own setting: the game is switched to "only update when I launch it"
//!    (`SteamClient.Apps.SetAppAutoUpdateBehavior`).
//! 2. The `appmanifest_<AppID>.acf` file is made read-only (Steam cannot modify the file, so it
//!    cannot write the update record). If Steam recreates the file, RuSteam puts the attribute back.
//! 3. If an update for a frozen game enters the download queue, RuSteam pauses it.
//!
//! The file contents are never modified; only the "read-only" attribute is toggled.
//! Freezing is refused for games with anti-cheat (a version mismatch breaks online play).

use std::fs;
use std::path::{Path, PathBuf};

use crate::anticheat::{self, AcStatus, StoreListing};
use crate::steam::SteamInstall;

/// The game's `appmanifest_<id>.acf` file (in whichever library folder it lives).
pub fn manifest_path(steam: &SteamInstall, app_id: u32) -> Option<PathBuf> {
    anticheat::library_roots(steam)
        .into_iter()
        .map(|root| {
            root.join("steamapps")
                .join(format!("appmanifest_{app_id}.acf"))
        })
        .find(|p| p.is_file())
}

/// The `AutoUpdateBehavior` value in the manifest (Steam's own setting).
pub fn auto_update_behavior(path: &Path) -> Option<u8> {
    let text = fs::read_to_string(path).ok()?;
    anticheat::vdf_values(&text, "AutoUpdateBehavior")
        .first()?
        .parse()
        .ok()
}

pub fn is_readonly(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

/// Sets the read-only attribute; does not touch the file contents.
pub fn set_readonly(path: &Path, readonly: bool) -> std::io::Result<()> {
    let mut perms = fs::metadata(path)?.permissions();
    if perms.readonly() == readonly {
        return Ok(());
    }
    perms.set_readonly(readonly);
    fs::set_permissions(path, perms)
}

/// Re-applies the read-only attribute to frozen games. Returns the number re-applied.
pub fn enforce(steam: &SteamInstall, apps: &[u32]) -> usize {
    apps.iter()
        .filter_map(|id| manifest_path(steam, *id))
        .filter(|path| !is_readonly(path))
        .filter(|path| set_readonly(path, true).is_ok())
        .count()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    NotInstalled,
    AntiCheat(Vec<String>),
    /// The anti-cheat check could not decide (e.g. the game folder could not be read).
    Unverified(&'static str),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("game is not installed (appmanifest not found)"),
            Self::AntiCheat(kinds) => write!(
                f,
                "anti-cheat detected ({}); not frozen, because a version mismatch would break online play",
                kinds.join(", ")
            ),
            Self::Unverified(reason) => write!(
                f,
                "could not check the game for anti-cheat ({reason}); not frozen, to stay on the safe side"
            ),
        }
    }
}

/// Safety check before freezing. On success, returns the `appmanifest` path.
pub fn check_freezable(
    steam: &SteamInstall,
    store: &StoreListing,
    app_id: u32,
) -> Result<PathBuf, Refusal> {
    check_freezable_with(
        steam,
        app_id,
        anticheat::running_processes(),
        store.lookup(app_id),
    )
}

fn check_freezable_with(
    steam: &SteamInstall,
    app_id: u32,
    processes: Vec<anticheat::Kind>,
    listed: Option<Vec<anticheat::Kind>>,
) -> Result<PathBuf, Refusal> {
    let path = manifest_path(steam, app_id).ok_or(Refusal::NotInstalled)?;
    let local = anticheat::check_local_with(steam, app_id, processes);
    match anticheat::with_listed(local, listed.as_deref().unwrap_or_default()) {
        AcStatus::NoneFound if listed.is_none() => Err(Refusal::Unverified(
            "the Steam store page could not be reached",
        )),
        AcStatus::NoneFound => Ok(path),
        AcStatus::Detected(kinds) => Err(Refusal::AntiCheat(
            kinds.iter().map(ToString::to_string).collect(),
        )),
        AcStatus::Unknown(reason) => Err(Refusal::Unverified(reason)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::testing::fake_steam;

    fn install(steam: &SteamInstall, app_id: u32, dir_name: &str) -> PathBuf {
        let steamapps = steam.root().join("steamapps");
        fs::create_dir_all(steamapps.join("common").join(dir_name)).unwrap();
        let manifest = steamapps.join(format!("appmanifest_{app_id}.acf"));
        fs::write(
            &manifest,
            format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"installdir\"\t\t\"{dir_name}\"\n}}\n"),
        )
        .unwrap();
        manifest
    }

    #[test]
    fn readonly_toggles_without_touching_content() {
        let (_tmp, steam, _) = fake_steam();
        let manifest = install(&steam, 10, "Game");
        let before = fs::read(&manifest).unwrap();
        set_readonly(&manifest, true).unwrap();
        assert!(is_readonly(&manifest));
        assert!(fs::write(&manifest, b"x").is_err());
        set_readonly(&manifest, true).unwrap();
        set_readonly(&manifest, false).unwrap();
        assert!(!is_readonly(&manifest));
        assert_eq!(fs::read(&manifest).unwrap(), before);
    }

    #[test]
    fn reads_the_auto_update_behavior() {
        let (_tmp, steam, _) = fake_steam();
        let manifest = install(&steam, 11, "Game");
        assert_eq!(auto_update_behavior(&manifest), None);
        let text = fs::read_to_string(&manifest)
            .unwrap()
            .replace("}\n", "\t\"AutoUpdateBehavior\"\t\t\"1\"\n}\n");
        fs::write(&manifest, text).unwrap();
        assert_eq!(auto_update_behavior(&manifest), Some(1));
    }

    #[test]
    fn enforce_restores_the_attribute_when_steam_recreated_the_file() {
        let (_tmp, steam, _) = fake_steam();
        let manifest = install(&steam, 10, "Game");
        assert_eq!(enforce(&steam, &[10, 999]), 1);
        assert!(is_readonly(&manifest));
        assert_eq!(enforce(&steam, &[10]), 0);
        set_readonly(&manifest, false).unwrap();
        assert_eq!(enforce(&steam, &[10]), 1);
        set_readonly(&manifest, false).unwrap();
    }

    #[test]
    fn refuses_uninstalled_and_anticheat_games() {
        let (_tmp, steam, _) = fake_steam();
        assert_eq!(
            check_freezable_with(&steam, 1, vec![], Some(vec![])),
            Err(Refusal::NotInstalled)
        );

        install(&steam, 20, "Plain");
        assert!(check_freezable_with(&steam, 20, vec![], Some(vec![])).is_ok());

        install(&steam, 30, "EacGame");
        let game = steam
            .root()
            .join("steamapps")
            .join("common")
            .join("EacGame");
        fs::create_dir_all(game.join("EasyAntiCheat")).unwrap();
        fs::write(
            game.join("EasyAntiCheat")
                .join("EasyAntiCheat_EOS_Setup.exe"),
            b"x",
        )
        .unwrap();
        assert!(matches!(
            check_freezable_with(&steam, 30, vec![], Some(vec![])),
            Err(Refusal::AntiCheat(_))
        ));
    }

    #[test]
    fn refuses_games_whose_store_page_lists_anticheat_or_cannot_be_read() {
        let (_tmp, steam, _) = fake_steam();
        install(&steam, 20, "Brawlhalla");
        assert_eq!(
            check_freezable_with(
                &steam,
                20,
                vec![],
                Some(vec![anticheat::Kind::EasyAntiCheat])
            ),
            Err(Refusal::AntiCheat(vec!["Easy Anti-Cheat".into()]))
        );
        assert!(matches!(
            check_freezable_with(&steam, 20, vec![], None),
            Err(Refusal::Unverified(_))
        ));
    }

    #[test]
    fn refuses_while_an_anticheat_process_is_running() {
        let (_tmp, steam, _) = fake_steam();
        install(&steam, 20, "Plain");
        assert_eq!(
            check_freezable_with(&steam, 20, vec![anticheat::Kind::Vanguard], Some(vec![])),
            Err(Refusal::AntiCheat(vec!["Vanguard".into()]))
        );
    }

    #[test]
    fn an_undecided_check_is_not_reported_as_anticheat() {
        let (_tmp, steam, _) = fake_steam();
        install(&steam, 20, "Gone");
        fs::remove_dir(steam.root().join("steamapps").join("common").join("Gone")).unwrap();
        let refusal = check_freezable_with(&steam, 20, vec![], Some(vec![])).unwrap_err();
        assert!(matches!(refusal, Refusal::Unverified(_)), "{refusal:?}");
        assert!(!refusal.to_string().contains("detected"), "{refusal}");
    }
}
