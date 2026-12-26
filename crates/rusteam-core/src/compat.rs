//! Steam version lock (compatibility protection).
//!
//! Valve changes the Steam UI; RuSteam's CSS/JS may behave unexpectedly on a new version.
//! That is why RuSteam only injects into Steam builds it has tested
//! (or builds the user has explicitly allowed).
//! The version is read from Steam's `package\steam_client_win64.manifest` file.

use std::time::Duration;

use rusteam_injector::supervisor::Css;
use tokio::sync::watch;
use tokio::time::{interval, MissedTickBehavior};
use tracing::{info, warn};

use crate::config::{CompatConfig, CompatMode};

/// Steam client builds RuSteam has been tested against.
pub const TESTED_BUILDS: &[u64] = &[1794536281, 1797451042, 1797911173];

/// How often the version is re-read (Steam may update and restart).
pub const RECHECK_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The build is known but untested.
    Untested(u64),
    /// The build could not be read; it cannot be verified.
    Unreadable,
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Untested(build) => write!(f, "Steam build {build} has not been tested"),
            Self::Unreadable => write!(f, "could not read the Steam version"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The version is tested (or the check is off).
    Allow,
    /// Untested, but the user chose `warn`; continue.
    AllowWithWarning(Reason),
    /// Untested; no injection.
    Block(Reason),
}

impl Decision {
    pub fn allows_injection(&self) -> bool {
        !matches!(self, Self::Block(_))
    }
}

pub fn is_known(build: u64, cfg: &CompatConfig) -> bool {
    TESTED_BUILDS.contains(&build) || cfg.allowed_builds.contains(&build)
}

pub fn decide(build: Option<u64>, cfg: &CompatConfig) -> Decision {
    if cfg.mode == CompatMode::Off || build.is_some_and(|b| is_known(b, cfg)) {
        return Decision::Allow;
    }
    let reason = build.map_or(Reason::Unreadable, Reason::Untested);
    match cfg.mode {
        CompatMode::Block => Decision::Block(reason),
        CompatMode::Warn => Decision::AllowWithWarning(reason),
        CompatMode::Off => Decision::Allow,
    }
}

/// Passes the `desired` content through the version lock and publishes it on the `effective` channel.
///
/// If the version is not supported (and `mode = "block"`), `effective` becomes `None`, so
/// everything RuSteam added is removed from all connected Steam windows. When the version is
/// acceptable again (e.g. the user adds it to the allow list and restarts, or Steam rolls
/// back), the content is applied again.
/// Notification sent when a version is blocked (once per build change).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockedNotice {
    pub build: Option<u64>,
}

pub async fn gate(
    read_build: impl Fn() -> Option<u64>,
    mut cfg_rx: watch::Receiver<CompatConfig>,
    mut desired: watch::Receiver<Css>,
    effective: watch::Sender<Css>,
    mut shutdown: watch::Receiver<bool>,
    poll: Duration,
    notify: Option<tokio::sync::mpsc::UnboundedSender<BlockedNotice>>,
) {
    let mut ticker = interval(poll);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_build: Option<Option<u64>> = None;
    let mut last_decision: Option<Decision> = None;
    let mut desired_fixed = false;
    let mut cfg_fixed = false;
    let mut last_notified: Option<Option<u64>> = None;

    loop {
        let cfg = cfg_rx.borrow_and_update().clone();
        let build = read_build();
        if last_build.is_some_and(|prev| prev != build) {
            info!(?build, "Steam version changed");
        }
        last_build = Some(build);

        let decision = decide(build, &cfg);
        if last_decision != Some(decision) {
            log_decision(decision, last_decision);
            last_decision = Some(decision);
        }
        if matches!(decision, Decision::Block(_)) && last_notified != Some(build) {
            last_notified = Some(build);
            if let Some(notify) = &notify {
                let _ = notify.send(BlockedNotice { build });
            }
        }

        let next = if decision.allows_injection() {
            desired.borrow().clone()
        } else {
            None
        };
        effective.send_if_modified(|current| {
            let changed = *current != next;
            if changed {
                *current = next;
            }
            changed
        });

        tokio::select! {
            _ = shutdown.changed() => return,
            _ = ticker.tick() => {}
            changed = cfg_rx.changed(), if !cfg_fixed => {
                if changed.is_err() {
                    cfg_fixed = true;
                }
            }
            changed = desired.changed(), if !desired_fixed => {
                // If the sender was dropped, the content will no longer change; keep checking the version.
                if changed.is_err() {
                    desired_fixed = true;
                }
            }
        }
    }
}

fn log_decision(decision: Decision, previous: Option<Decision>) {
    match decision {
        Decision::Allow => {
            if previous.is_some() {
                info!("Steam version is supported; injection enabled");
            }
        }
        Decision::AllowWithWarning(reason) => warn!(
            %reason,
            "untested version; continuing because `compat.mode = \"warn\"`"
        ),
        Decision::Block(reason) => warn!(
            %reason,
            "injection STOPPED (to avoid breaking the Steam UI). Wait for a new RuSteam \
             release; to try at your own risk, add `[compat] allowed_builds = [<build>]` \
             to the config or set `mode = \"warn\"`"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusteam_injector::payload::Payload;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use tokio::time::{sleep, timeout};

    const TESTED: u64 = TESTED_BUILDS[0];
    const OTHER: u64 = 1;

    fn cfg(mode: CompatMode, allowed: &[u64]) -> CompatConfig {
        CompatConfig {
            mode,
            allowed_builds: allowed.to_vec(),
        }
    }

    #[test]
    fn tested_build_is_allowed_in_every_mode() {
        for mode in [CompatMode::Block, CompatMode::Warn, CompatMode::Off] {
            assert_eq!(decide(Some(TESTED), &cfg(mode, &[])), Decision::Allow);
        }
    }

    #[test]
    fn untested_build_follows_mode() {
        assert_eq!(
            decide(Some(OTHER), &cfg(CompatMode::Block, &[])),
            Decision::Block(Reason::Untested(OTHER))
        );
        assert_eq!(
            decide(Some(OTHER), &cfg(CompatMode::Warn, &[])),
            Decision::AllowWithWarning(Reason::Untested(OTHER))
        );
        assert_eq!(
            decide(Some(OTHER), &cfg(CompatMode::Off, &[])),
            Decision::Allow
        );
    }

    #[test]
    fn user_allow_list_extends_tested_builds() {
        assert_eq!(
            decide(Some(OTHER), &cfg(CompatMode::Block, &[OTHER])),
            Decision::Allow
        );
        assert!(!decide(Some(OTHER + 1), &cfg(CompatMode::Block, &[OTHER])).allows_injection());
    }

    #[test]
    fn unreadable_build_cannot_be_verified() {
        assert_eq!(
            decide(None, &cfg(CompatMode::Block, &[])),
            Decision::Block(Reason::Unreadable)
        );
        assert_eq!(
            decide(None, &cfg(CompatMode::Warn, &[])),
            Decision::AllowWithWarning(Reason::Unreadable)
        );
        assert_eq!(decide(None, &cfg(CompatMode::Off, &[])), Decision::Allow);
    }

    #[test]
    fn default_config_blocks_untested_builds() {
        let default = CompatConfig::default();
        assert_eq!(default.mode, CompatMode::Block);
        assert!(!decide(Some(OTHER), &default).allows_injection());
    }

    fn payload(css: &str) -> Css {
        Some(Arc::new(Payload {
            css: css.to_string(),
            block_video: false,
            ui: false,
            palette: None,
        }))
    }

    async fn until(rx: &mut watch::Receiver<Css>, expected: Css) {
        let result = timeout(Duration::from_secs(5), async {
            loop {
                if *rx.borrow_and_update() == expected {
                    return;
                }
                rx.changed().await.unwrap();
            }
        })
        .await;
        assert!(
            result.is_ok(),
            "expected state not reached: {expected:?}, current: {:?}",
            rx.borrow()
        );
    }

    const FAST: Duration = Duration::from_millis(20);

    fn cfg_channel(cfg: CompatConfig) -> watch::Receiver<CompatConfig> {
        let (tx, rx) = watch::channel(cfg);
        std::mem::forget(tx);
        rx
    }

    #[tokio::test]
    async fn gate_blocks_and_restores_when_build_changes() {
        let build = Arc::new(AtomicU64::new(TESTED));
        let reader = {
            let build = build.clone();
            move || Some(build.load(Ordering::SeqCst))
        };
        let (desired_tx, desired_rx) = watch::channel(payload("a{}"));
        let (eff_tx, mut eff_rx) = watch::channel::<Css>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(gate(
            reader,
            cfg_channel(cfg(CompatMode::Block, &[])),
            desired_rx,
            eff_tx,
            stop_rx,
            FAST,
            None,
        ));

        until(&mut eff_rx, payload("a{}")).await;

        // Steam updated: unsupported version → everything is rolled back.
        build.store(OTHER, Ordering::SeqCst);
        until(&mut eff_rx, None).await;

        // New content that arrives while blocked is not applied.
        desired_tx.send(payload("b{}")).unwrap();
        sleep(FAST * 5).await;
        assert_eq!(*eff_rx.borrow(), None);

        // When the version returns, the current content is applied.
        build.store(TESTED, Ordering::SeqCst);
        until(&mut eff_rx, payload("b{}")).await;

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn gate_in_warn_mode_keeps_injecting_untested_builds() {
        let (_desired_tx, desired_rx) = watch::channel(payload("a{}"));
        let (eff_tx, mut eff_rx) = watch::channel::<Css>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(gate(
            || Some(OTHER),
            cfg_channel(cfg(CompatMode::Warn, &[])),
            desired_rx,
            eff_tx,
            stop_rx,
            FAST,
            None,
        ));
        until(&mut eff_rx, payload("a{}")).await;
        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn gate_blocks_from_the_start_on_untested_build() {
        let (_desired_tx, desired_rx) = watch::channel(payload("a{}"));
        let (eff_tx, eff_rx) = watch::channel::<Css>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(gate(
            || Some(OTHER),
            cfg_channel(cfg(CompatMode::Block, &[])),
            desired_rx,
            eff_tx,
            stop_rx,
            FAST,
            None,
        ));
        sleep(FAST * 5).await;
        assert_eq!(*eff_rx.borrow(), None);
        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn gate_keeps_checking_after_content_sender_is_dropped() {
        let build = Arc::new(AtomicU64::new(TESTED));
        let reader = {
            let build = build.clone();
            move || Some(build.load(Ordering::SeqCst))
        };
        let (desired_tx, desired_rx) = watch::channel(payload("a{}"));
        let (eff_tx, mut eff_rx) = watch::channel::<Css>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(gate(
            reader,
            cfg_channel(cfg(CompatMode::Block, &[])),
            desired_rx,
            eff_tx,
            stop_rx,
            FAST,
            None,
        ));
        until(&mut eff_rx, payload("a{}")).await;
        drop(desired_tx);

        build.store(OTHER, Ordering::SeqCst);
        until(&mut eff_rx, None).await;

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn gate_notifies_once_per_blocked_build_and_unblocks_when_config_allows_it() {
        let (cfg_tx, cfg_rx) = watch::channel(cfg(CompatMode::Block, &[]));
        let (_desired_tx, desired_rx) = watch::channel(payload("a{}"));
        let (eff_tx, mut eff_rx) = watch::channel::<Css>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let (notice_tx, mut notice_rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(gate(
            || Some(OTHER),
            cfg_rx,
            desired_rx,
            eff_tx,
            stop_rx,
            FAST,
            Some(notice_tx),
        ));

        let notice = timeout(Duration::from_secs(5), notice_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(notice, BlockedNotice { build: Some(OTHER) });
        // There must be no second notification for the same build.
        sleep(FAST * 6).await;
        assert!(notice_rx.try_recv().is_err());
        assert_eq!(*eff_rx.borrow(), None);

        // Once the user allows it (the config changes), injection starts.
        cfg_tx.send(cfg(CompatMode::Block, &[OTHER])).unwrap();
        until(&mut eff_rx, payload("a{}")).await;

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }
}
