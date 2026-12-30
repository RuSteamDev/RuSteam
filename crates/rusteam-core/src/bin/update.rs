//! `update.exe <version>`: replaces the RuSteam files next to it with that signed release.
//! The exit code tells the service whether to restart.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(version) = std::env::args().nth(1) else {
        return ExitCode::from(2);
    };
    let dir = std::env::current_exe().ok();
    let Some(dir) = dir.as_deref().and_then(std::path::Path::parent) else {
        return ExitCode::from(2);
    };
    match rusteam_core::updater::run(dir, &version) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = std::fs::write(std::env::temp_dir().join("rusteam-update.log"), e);
            ExitCode::FAILURE
        }
    }
}
