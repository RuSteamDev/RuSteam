//! Service loop: stays connected to Steam and applies the theme, performance settings and UI.
//! Both the console program (`rusteam-core`) and the windowless app (`rusteam`) use it.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{bail, Result};
use rusteam_injector::bridge::Bridge;
use rusteam_injector::{probe_debug_port, supervisor, PortProbe};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::app::{self, App, AppBridge};
use crate::config::Config;
use crate::steam::flag::{self, FlagStatus};
use crate::steam::SteamInstall;
use crate::{compat, performance, theme};

pub struct Params {
    pub config: Config,
    pub config_path: PathBuf,
    pub state_path: PathBuf,
    pub steam: SteamInstall,
    /// Program to use for "Start with Windows" (the windowless app); if `None`, it is disabled in the panel.
    pub autostart_exe: Option<PathBuf>,
    /// Called when Steam updates to an untested build (the build number). If it returns `true`,
    /// that build is added to `allowed_builds` and injection continues. If `None`, the user is not asked.
    pub on_blocked: Option<BlockedCallback>,
}

/// Asks the user about a blocked build; `true` = "try anyway".
pub type BlockedCallback = Arc<dyn Fn(Option<u64>) -> bool + Send + Sync>;

pub fn flag_label(status: FlagStatus) -> &'static str {
    match status {
        FlagStatus::Absent => "absent",
        FlagStatus::Owned => "present (created by RuSteam)",
        FlagStatus::Foreign => "present (not created by RuSteam; we won't delete it)",
    }
}

pub fn port_label(probe: PortProbe) -> &'static str {
    match probe {
        PortProbe::Closed => "closed",
        PortProbe::Steam => "open (Steam is responding)",
        PortProbe::Other => "open, but could not be verified as Steam (may be another program)",
    }
}

/// The service stops and the Steam UI is restored when `stop` completes or "Quit" is chosen in the UI.
pub async fn run(params: Params, stop: impl Future<Output = ()>) -> Result<()> {
    let Params {
        config,
        config_path,
        state_path,
        steam,
        autostart_exe,
        on_blocked,
    } = params;
    info!(
        version = env!("CARGO_PKG_VERSION"),
        config = %config_path.display(),
        "RuSteam started"
    );
    info!(path = %steam.root().display(), "Steam found");
    match steam.client_version() {
        Ok(v) => info!(build = v, "Steam version"),
        Err(e) => warn!(error = %e, "could not read the Steam version"),
    }

    let flag_status = flag::status(&steam, &state_path)?;
    let port = config.injector.debug_port;
    let probe = probe_debug_port(port);
    info!(
        flag = flag_label(flag_status),
        port,
        probe = port_label(probe),
        "status"
    );
    if flag_status == FlagStatus::Absent {
        warn!("debug flag file is missing; cannot connect to Steam");
    }
    if probe == PortProbe::Other {
        warn!(port, "the port may be in use by another program");
    }

    if !config.injector.enabled {
        bail!("injection is disabled in the config (injector.enabled = false); nothing to do");
    }
    let perf = &config.performance;
    let features = performance::Features::from_config(perf);

    let ui_enabled = config.ui.enabled;
    if config.theme.active.is_none()
        && config.theme.interface.is_none()
        && !features.any()
        && !perf.sleep_mode
        && !perf.trim_when_hidden
        && !ui_enabled
    {
        bail!(
            "nothing to apply. In config.toml, set `[ui] enabled = true`, pick a theme \
             (`[theme] active = \"<name>\"`) or enable an option under `[performance]`"
        );
    }
    if features.any() {
        info!(
            animations = features.animations,
            video_block = features.video,
            visual_effects = features.effects,
            "performance options"
        );
    }

    // Content flows along this path:
    //   theme (watcher) + performance settings → publisher → version lock → Steam-connected loop
    // Changes made from the UI (App) write to the same channels.
    let hot_reload = config.theme.hot_reload;
    let app = Arc::new(App::new(config, config_path, steam.clone(), autostart_exe));
    let (theme_tx, theme_rx) = watch::channel(None);
    let (desired_tx, desired_rx) = watch::channel(None);
    let (effective_tx, effective_rx) = watch::channel(None);
    let (stop_tx, stop_rx) = watch::channel(false);

    if hot_reload {
        info!("live reload enabled");
    }
    let watcher = tokio::spawn(theme::watch_active(
        app.themes_dir().to_path_buf(),
        app.active_theme_receiver(),
        theme_tx,
        hot_reload,
        stop_rx.clone(),
    ));
    let publisher = tokio::spawn(app::run_publisher(
        theme_rx,
        app.perf_receiver(),
        ui_enabled,
        desired_tx,
        stop_rx.clone(),
    ));
    let steam_for_gate = steam.clone();
    let (notice_tx, mut notice_rx) = tokio::sync::mpsc::unbounded_channel();
    let guard = tokio::spawn(compat::gate(
        move || steam_for_gate.client_version().ok(),
        app.compat_receiver(),
        desired_rx,
        effective_tx,
        stop_rx.clone(),
        compat::RECHECK_INTERVAL,
        on_blocked.is_some().then_some(notice_tx),
    ));
    let asker = on_blocked.map(|callback| {
        let app = app.clone();
        tokio::spawn(async move {
            while let Some(notice) = notice_rx.recv().await {
                let callback = callback.clone();
                let build = notice.build;
                let allow = tokio::task::spawn_blocking(move || callback(build))
                    .await
                    .unwrap_or(false);
                if let (true, Some(build)) = (allow, build) {
                    info!(build, "user approved trying this Steam version");
                    if let Err(e) = app.allow_build(build) {
                        warn!(error = %e, "could not save the allowed build");
                    }
                }
            }
        })
    });
    let (sleep_tx, sleep_rx) = watch::channel(crate::sleep::SleepState::Off);
    app.set_sleep_state(sleep_rx);
    let sleeper = tokio::spawn(crate::sleep::run(
        crate::sleep::SystemEnv {
            steam: steam.clone(),
            port,
            store_cache: app.anticheat_cache_dir(),
        },
        crate::winproc::Tuner::new(steam.root().to_path_buf()),
        app.perf_receiver(),
        sleep_tx,
        stop_rx.clone(),
        crate::sleep::POLL_INTERVAL,
    ));
    let downloader = tokio::spawn(crate::downloads::run(
        app.clone(),
        stop_rx.clone(),
        crate::downloads::POLL_INTERVAL,
    ));
    let backuper = tokio::spawn(crate::autobackup::run(
        app.clone(),
        stop_rx.clone(),
        crate::autobackup::POLL_INTERVAL,
    ));
    let bridge: Option<Arc<dyn Bridge>> = ui_enabled.then(|| {
        info!("RuSteam UI enabled (RuSteam entry in Steam's top-left menu)");
        Arc::new(AppBridge(app.clone())) as Arc<dyn Bridge>
    });
    let supervisor = tokio::spawn(supervisor::run(port, effective_rx, stop_rx, bridge));

    info!("running");
    let mut quit = app.quit_receiver();
    tokio::select! {
        () = stop => info!("shutdown requested"),
        _ = quit.wait_for(|requested| *requested) => info!("shutdown requested from the UI"),
    }
    info!("shutting down; restoring the Steam UI");
    // Join every task even if one of them failed: the supervisor removes the injected content,
    // so an early return here must never skip the remaining tasks.
    let _ = stop_tx.send(true);
    let mut first_error: Option<anyhow::Error> = None;
    let mut note = |name: &str, result: std::result::Result<(), tokio::task::JoinError>| {
        if let Err(e) = result {
            warn!(task = name, error = %e, "task ended abnormally");
            first_error.get_or_insert_with(|| anyhow::Error::new(e));
        }
    };
    note("supervisor", supervisor.await.map(drop));
    note("version gate", guard.await.map(drop));
    if let Some(asker) = asker {
        asker.abort();
    }
    note("publisher", publisher.await.map(drop));
    note("theme watcher", watcher.await.map(drop));
    note("sleep tuner", sleeper.await.map(drop));
    note("auto backup", backuper.await.map(drop));
    note("downloads", downloader.await.map(drop));
    if let Some(e) = first_error {
        return Err(e);
    }
    info!("shut down");
    Ok(())
}

/// Name of the single-instance lock shared by the console program and the windowless app, so the
/// two can never run side by side and fight over the same Steam UI.
pub const INSTANCE_NAME: &str = "RuSteam.SingleInstance";

/// Completes on a console shutdown event. If the handlers cannot be installed it never completes
/// (the service keeps running) instead of stopping the service immediately.
pub async fn shutdown_signal() {
    if let Err(e) = console_shutdown_signal().await {
        warn!(error = %e, "could not install the shutdown handlers");
        std::future::pending::<()>().await;
    }
}

/// Ctrl+C; on Windows also Ctrl+Break, closing the console window and system shutdown.
#[cfg(windows)]
pub async fn console_shutdown_signal() -> std::io::Result<()> {
    use tokio::signal::windows;
    let mut ctrl_c = windows::ctrl_c()?;
    let mut ctrl_break = windows::ctrl_break()?;
    let mut ctrl_close = windows::ctrl_close()?;
    let mut ctrl_shutdown = windows::ctrl_shutdown()?;
    tokio::select! {
        _ = ctrl_c.recv() => {}
        _ = ctrl_break.recv() => {}
        _ = ctrl_close.recv() => {}
        _ = ctrl_shutdown.recv() => {}
    }
    Ok(())
}

#[cfg(not(windows))]
pub async fn console_shutdown_signal() -> std::io::Result<()> {
    tokio::signal::ctrl_c().await
}
