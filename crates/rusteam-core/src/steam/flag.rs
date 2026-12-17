//! Management of the debug flag file (`.cef-enable-remote-debugging`).
//!
//! Safety rules:
//! - We create the file only when explicitly requested.
//! - We record the file's owner in `state.toml`. RuSteam never touches or
//!   deletes a file it did not create.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;

use super::SteamInstall;
use crate::error::SteamError;
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagStatus {
    Absent,
    /// Exists and was created by RuSteam.
    Owned,
    /// Exists but was not created by RuSteam (by the user or another tool).
    Foreign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnableOutcome {
    Created,
    /// Already existed; `owned` tells whether RuSteam created it.
    AlreadyPresent {
        owned: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisableOutcome {
    Removed,
    Absent,
    /// The file exists but doesn't belong to RuSteam; left untouched.
    NotOwned,
}

pub fn status(steam: &SteamInstall, state_path: &Path) -> Result<FlagStatus, SteamError> {
    let flag = steam.debug_flag_path();
    if !exists(&flag)? {
        return Ok(FlagStatus::Absent);
    }
    let state = State::load(state_path)?;
    Ok(if is_recorded_owner(&state, &flag) {
        FlagStatus::Owned
    } else {
        FlagStatus::Foreign
    })
}

pub fn enable(steam: &SteamInstall, state_path: &Path) -> Result<EnableOutcome, SteamError> {
    let flag = steam.debug_flag_path();
    match OpenOptions::new().write(true).create_new(true).open(&flag) {
        Ok(_) => {
            let state = State {
                owned_debug_flag: Some(flag.clone()),
                ..State::load(state_path).unwrap_or_default()
            };
            if let Err(e) = state.save(state_path) {
                // If we can't record ownership we don't leave the file behind: it could never be removed later.
                let _ = fs::remove_file(&flag);
                return Err(e.into());
            }
            Ok(EnableOutcome::Created)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let owned = status(steam, state_path)? == FlagStatus::Owned;
            Ok(EnableOutcome::AlreadyPresent { owned })
        }
        Err(e) => Err(SteamError::io(&flag, e)),
    }
}

pub fn disable(steam: &SteamInstall, state_path: &Path) -> Result<DisableOutcome, SteamError> {
    let flag = steam.debug_flag_path();
    let mut state = State::load(state_path)?;
    let owned = is_recorded_owner(&state, &flag);

    if !exists(&flag)? {
        // Only clear our own record: ownership of another installation's flag must survive.
        if owned {
            state.owned_debug_flag = None;
            state.save(state_path)?;
        }
        return Ok(DisableOutcome::Absent);
    }
    if !owned {
        return Ok(DisableOutcome::NotOwned);
    }
    fs::remove_file(&flag).map_err(|e| SteamError::io(&flag, e))?;
    state.owned_debug_flag = None;
    state.save(state_path)?;
    Ok(DisableOutcome::Removed)
}

/// Does `state` record `flag` as created by RuSteam? Windows paths are case-insensitive, and the
/// registry (`c:/program files/...`) and default paths spell the same directory differently.
fn is_recorded_owner(state: &State, flag: &Path) -> bool {
    let Some(recorded) = state.owned_debug_flag.as_deref() else {
        return false;
    };
    if recorded == flag {
        return true;
    }
    // Compare component-wise so mixed `/` and `\\` separators and differing case still match.
    cfg!(windows) && {
        let norm = |p: &Path| -> Vec<String> {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
                .collect()
        };
        norm(recorded) == norm(flag)
    }
}

fn exists(path: &Path) -> Result<bool, SteamError> {
    path.try_exists().map_err(|e| SteamError::io(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::testing::fake_steam;

    #[test]
    fn enable_creates_and_records_ownership() {
        let (_dir, steam, state) = fake_steam();
        assert_eq!(status(&steam, &state).unwrap(), FlagStatus::Absent);

        assert_eq!(enable(&steam, &state).unwrap(), EnableOutcome::Created);
        assert!(steam.debug_flag_path().is_file());
        assert_eq!(status(&steam, &state).unwrap(), FlagStatus::Owned);
    }

    #[test]
    fn enable_twice_reports_already_present_and_owned() {
        let (_dir, steam, state) = fake_steam();
        enable(&steam, &state).unwrap();
        assert_eq!(
            enable(&steam, &state).unwrap(),
            EnableOutcome::AlreadyPresent { owned: true }
        );
    }

    #[test]
    fn disable_removes_owned_flag() {
        let (_dir, steam, state) = fake_steam();
        enable(&steam, &state).unwrap();

        assert_eq!(disable(&steam, &state).unwrap(), DisableOutcome::Removed);
        assert!(!steam.debug_flag_path().exists());
        assert_eq!(State::load(&state).unwrap(), State::default());
    }

    #[test]
    fn foreign_flag_is_never_removed() {
        let (_dir, steam, state) = fake_steam();
        fs::write(steam.debug_flag_path(), b"").unwrap();

        assert_eq!(status(&steam, &state).unwrap(), FlagStatus::Foreign);
        assert_eq!(
            enable(&steam, &state).unwrap(),
            EnableOutcome::AlreadyPresent { owned: false }
        );
        assert_eq!(disable(&steam, &state).unwrap(), DisableOutcome::NotOwned);
        assert!(steam.debug_flag_path().is_file());
    }

    #[test]
    fn disable_without_flag_clears_stale_ownership() {
        let (_dir, steam, state) = fake_steam();
        enable(&steam, &state).unwrap();
        fs::remove_file(steam.debug_flag_path()).unwrap();

        assert_eq!(disable(&steam, &state).unwrap(), DisableOutcome::Absent);
        assert_eq!(State::load(&state).unwrap(), State::default());
    }

    #[test]
    fn ownership_of_a_different_steam_dir_does_not_count() {
        let (_dir, steam, state) = fake_steam();
        State {
            owned_debug_flag: Some("elsewhere/.cef-enable-remote-debugging".into()),
            ..State::default()
        }
        .save(&state)
        .unwrap();
        fs::write(steam.debug_flag_path(), b"").unwrap();

        assert_eq!(status(&steam, &state).unwrap(), FlagStatus::Foreign);
    }

    #[test]
    fn disable_keeps_ownership_record_of_another_install() {
        let (_dir, steam, state) = fake_steam();
        let other = std::path::PathBuf::from("elsewhere/.cef-enable-remote-debugging");
        State {
            owned_debug_flag: Some(other.clone()),
            ..State::default()
        }
        .save(&state)
        .unwrap();

        assert_eq!(disable(&steam, &state).unwrap(), DisableOutcome::Absent);
        assert_eq!(State::load(&state).unwrap().owned_debug_flag, Some(other));
    }

    #[cfg(windows)]
    #[test]
    fn ownership_ignores_path_case_on_windows() {
        let (_dir, steam, state) = fake_steam();
        let flag = steam.debug_flag_path();
        State {
            owned_debug_flag: Some(flag.to_string_lossy().to_uppercase().into()),
            ..State::default()
        }
        .save(&state)
        .unwrap();
        fs::write(&flag, b"").unwrap();

        assert_eq!(status(&steam, &state).unwrap(), FlagStatus::Owned);
        assert_eq!(disable(&steam, &state).unwrap(), DisableOutcome::Removed);
    }

    #[cfg(windows)]
    #[test]
    fn ownership_ignores_separator_style_and_case_on_windows() {
        let (_dir, steam, state) = fake_steam();
        let flag = steam.debug_flag_path();
        let mixed = flag.to_string_lossy().replace('\\', "/").to_uppercase();
        State {
            owned_debug_flag: Some(mixed.into()),
            ..State::default()
        }
        .save(&state)
        .unwrap();
        fs::write(&flag, b"").unwrap();

        assert_eq!(status(&steam, &state).unwrap(), FlagStatus::Owned);
    }
}
