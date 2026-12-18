//! RuSteam installer: one standalone executable with the release files embedded.
//! `uninstall.exe --uninstall` (the copy it leaves in the install folder) opens it in uninstall-only mode.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod i18n;
mod install;
mod ui;
mod win;

use std::process::ExitCode;

/// The release files, zipped by `build.rs` (empty unless built through `scripts/dist.ps1`).
static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zip"));

fn main() -> ExitCode {
    let uninstall_only = std::env::args().any(|a| a == "--uninstall");
    match ui::run(uninstall_only) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            rusteam_core::platform::show_message("RuSteam Setup", &e);
            ExitCode::FAILURE
        }
    }
}
