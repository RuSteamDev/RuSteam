//! Detecting whether Steam is running and restarting it (with user consent).
//!
//! The debug flag file is only read when Steam *starts*; so after enabling it,
//! Steam must be restarted once. RuSteam does this only after the user confirms,
//! and never while a game is running.

use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

use super::SteamInstall;
use crate::error::SteamError;

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(500);
/// Wait after Steam exits so that file locks and processes are fully gone.
const SETTLE: Duration = Duration::from_secs(2);

/// Are Steam's main processes running? (`steam.exe` or `steamwebhelper.exe`)
pub fn steam_running() -> bool {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    system.processes().values().any(|p| {
        let name = p.name().to_string_lossy().to_ascii_lowercase();
        is_steam_process_name(&name)
    })
}

fn is_steam_process_name(lowercase_name: &str) -> bool {
    matches!(
        lowercase_name,
        "steam.exe" | "steamwebhelper.exe" | "steam" | "steamwebhelper"
    )
}

/// App ID of the running game as reported by Steam (`None` if none).
#[cfg(windows)]
pub fn running_game_id() -> Option<u32> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let id: u32 = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .ok()?
        .get_value("RunningAppID")
        .ok()?;
    (id != 0).then_some(id)
}

#[cfg(not(windows))]
pub fn running_game_id() -> Option<u32> {
    None
}

/// ID of the active Steam account (the `userdata` folder name).
#[cfg(windows)]
pub fn active_user_id() -> Option<u32> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let id: u32 = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam\ActiveProcess")
        .ok()?
        .get_value("ActiveUser")
        .ok()?;
    (id != 0).then_some(id)
}

#[cfg(not(windows))]
pub fn active_user_id() -> Option<u32> {
    None
}

/// Shuts Steam down and starts it again. Does nothing if a game is running.
///
/// This function blocks (up to ≈1 minute); don't call it on the UI thread.
pub fn restart(steam: &SteamInstall) -> Result<(), SteamError> {
    restart_with_args(steam, &[])
}

/// Same as `restart`; also passes `args` when Steam is started again.
pub fn restart_with_args(steam: &SteamInstall, args: &[&str]) -> Result<(), SteamError> {
    if let Some(app_id) = running_game_id() {
        return Err(SteamError::GameRunning(app_id));
    }
    let exe = steam.exe();

    if steam_running() {
        Command::new(&exe)
            .arg("-shutdown")
            .current_dir(steam.root())
            .spawn()
            .map_err(|e| SteamError::io(&exe, e))?;

        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        while steam_running() {
            if Instant::now() >= deadline {
                return Err(SteamError::RestartTimeout);
            }
            sleep(POLL);
        }
        sleep(SETTLE);
    }

    Command::new(&exe)
        .args(args)
        .current_dir(steam.root())
        .spawn()
        .map_err(|e| SteamError::io(&exe, e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_steam_process_names() {
        for name in ["steam.exe", "steamwebhelper.exe", "steam", "steamwebhelper"] {
            assert!(is_steam_process_name(name), "{name}");
        }
        for name in [
            "steamservice.exe",
            "steam_monitor.exe",
            "notsteam.exe",
            "game.exe",
            "",
        ] {
            assert!(!is_steam_process_name(name), "{name}");
        }
    }

    #[test]
    fn detection_calls_do_not_panic() {
        let _ = steam_running();
        let _ = running_game_id();
    }
}
