//! RuSteam (console-less app). Starts with a double-click and does not open a console window.
//! Log: `rusteam.log` (same folder as config.toml). To quit, use the RUSTEAM panel inside Steam.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use rusteam_core::setup::{self, Outcome, SystemHost};
use rusteam_core::{crash, daemon, logging, platform, steam, Config, State};

const LOG_FILE: &str = "rusteam.log";

fn main() {
    std::process::exit(run());
}

/// Asked when Steam updates to a build that RuSteam has not tested.
fn ask_about_blocked_build(build: Option<u64>) -> bool {
    let which = build.map_or("an unknown build".to_string(), |b| format!("build {b}"));
    platform::ask_yes_no(
        setup::TITLE,
        &format!(
            "Steam has been updated ({which}). RuSteam has not tested this build yet, so it is \
             paused for now to avoid breaking the Steam interface.\n\n\
             Do you want to try it on this build anyway?\n\n\
             Yes: RuSteam will run on this build too (if you notice any problem, quit RuSteam from the panel).\n\
             No: RuSteam stays off until a tested build is released."
        ),
    )
}

fn fatal(text: &str) -> i32 {
    platform::show_message(setup::TITLE, text);
    1
}

/// After an update the old process needs a moment to exit and release the lock.
fn acquire_instance() -> Option<platform::SingleInstance> {
    let updated = std::env::args().any(|a| a == rusteam_core::updater::AFTER_UPDATE_ARG);
    for _ in 0..if updated { 120 } else { 0 } {
        if let Some(lock) = platform::acquire_single_instance(daemon::INSTANCE_NAME) {
            return Some(lock);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    platform::acquire_single_instance(daemon::INSTANCE_NAME)
}

fn run() -> i32 {
    // A second instance exits silently.
    let Some(_instance) = acquire_instance() else {
        return 0;
    };

    let config_path = match Config::default_path() {
        Ok(path) => path,
        Err(e) => return fatal(&format!("Could not determine the settings folder.\n\n{e}")),
    };
    let config = match Config::load_or_create(&config_path) {
        Ok(config) => config,
        Err(e) => return fatal(&format!("Could not read config.toml.\n\n{e}")),
    };
    let log_path = config_path.with_file_name(LOG_FILE);
    if let Err(e) = logging::init_file(&log_path, &config.general.log_level) {
        return fatal(&format!("Could not open the log file.\n\n{e}"));
    }
    crash::install(
        log_path.clone(),
        config.ui.language_or_default().to_string(),
    );

    let steam = match steam::detect(config.general.steam_path.as_deref()) {
        Ok(steam) => steam,
        Err(e) => {
            return fatal(&format!(
                "Steam not found.\n\n{e}\n\nIf Steam is not installed, install it first; if it is \
                 in a different location, set `steam_path` in config.toml."
            ));
        }
    };

    let state_path = State::path_next_to(&config_path);
    let exe: Option<PathBuf> = std::env::current_exe().ok();
    if let Some(bundled) = exe
        .as_deref()
        .and_then(|e| e.parent())
        .map(|d| d.join("themes"))
    {
        let copied = rusteam_core::theme::seed_bundled(
            &bundled,
            &rusteam_core::theme::themes_dir(&config_path),
        );
        if copied > 0 {
            tracing::info!(
                copied,
                "themes shipped with the installer were copied to the user folder"
            );
        }
    }
    let host = SystemHost {
        autostart_exe: exe.clone(),
        steam_args: config.launch.steam_args(),
    };
    match setup::ensure_ready(
        &host,
        &steam,
        &state_path,
        config.injector.debug_port,
        exe.is_some(),
    ) {
        Outcome::Ready => {}
        Outcome::Declined => return 0,
        Outcome::Failed(_) => return 1,
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => return fatal(&format!("Could not start the async runtime.\n\n{e}")),
    };
    let params = daemon::Params {
        config,
        config_path,
        state_path,
        steam,
        autostart_exe: exe,
        on_blocked: Some(std::sync::Arc::new(ask_about_blocked_build)),
    };
    // Shut down on a console event (e.g. system shutdown); if the signal can't be installed, wait forever.
    let result = runtime.block_on(daemon::run(params, daemon::shutdown_signal()));
    // Don't let an open dialog keep the runtime waiting.
    runtime.shutdown_background();
    match result {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!(error = %e, "RuSteam stopped");
            fatal(&format!(
                "RuSteam stopped.\n\n{e}\n\nDetails: {}",
                log_path.display()
            ))
        }
    }
}
