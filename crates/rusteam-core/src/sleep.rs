//! Sleep mode ("Game Launcher Booster") and memory trimming while hidden.
//!
//! - **While a game is running** (`sleep_mode`): the working set of the Steam UI processes is trimmed,
//!   a hard per-process cap is applied and EcoQoS is enabled; everything is reverted when the game
//!   exits. The game process itself is never touched. **If anti-cheat is detected (AC Safe Mode),
//!   nothing is done.**
//! - **While the window is hidden** (`trim_when_hidden`): when Steam is minimized to the tray, the
//!   working set is trimmed once and EcoQoS is enabled; EcoQoS is turned off when the window becomes
//!   visible again.
//!
//! Why the cap applies only during games: while the UI is in active use, a hard cap significantly
//! increases page faults (and CPU usage) (see `docs/findings.md`); during a game the UI is idle anyway.

use std::future::Future;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{interval, MissedTickBehavior};
use tracing::{info, warn};

use crate::anticheat::{AcStatus, Kind};
use crate::config::PerformanceConfig;
use crate::winproc::Tune;

pub const POLL_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SleepState {
    /// Feature is off.
    Off,
    /// Enabled; no game is running right now and the window is visible.
    Idle,
    /// A game is running; the cap and EcoQoS are applied.
    Active { app_id: u32 },
    /// The Steam window is hidden; the working set was trimmed.
    TrimmedHidden,
    /// AC Safe Mode: anti-cheat was detected for this game, so no intervention.
    SkippedAntiCheat { app_id: u32, kinds: Vec<Kind> },
    /// Could not decide (e.g. game folder not found); stayed on the safe side.
    SkippedUnknown { app_id: u32, reason: &'static str },
}

/// The outside world: game, anti-cheat and window state (mocked in tests).
pub trait Env {
    fn running_game(&self) -> Option<u32>;
    fn anticheat(&self, app_id: u32) -> impl Future<Output = AcStatus> + Send;
    /// Is the main Steam window hidden (minimized/in the tray)? `None` if unknown.
    fn window_hidden(&self) -> impl Future<Output = Option<bool>> + Send;
    /// Tries to release the browser caches (best effort).
    fn release_caches(&self) -> impl Future<Output = ()> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Settings {
    sleep: bool,
    trim_hidden: bool,
    cap_mb: u32,
}

impl From<&PerformanceConfig> for Settings {
    fn from(cfg: &PerformanceConfig) -> Self {
        Self {
            sleep: cfg.sleep_mode,
            trim_hidden: cfg.trim_when_hidden,
            cap_mb: cfg.sleep_cap_mb.clamp(MIN_CAP_MB, MAX_CAP_MB),
        }
    }
}

/// The running game as reported by Steam. In debug builds, to allow testing without launching a real
/// game, each call reads the appid from the file pointed to by `RUSTEAM_FAKE_RUNNING_APP_FILE` (0/empty = no game).
pub fn current_game() -> Option<u32> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("RUSTEAM_FAKE_RUNNING_APP_FILE") {
        return std::fs::read_to_string(path)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
            .filter(|id| *id != 0);
    }
    crate::steam::restart::running_game_id()
}

/// The real system: registry, processes, files and CDP.
pub struct SystemEnv {
    pub steam: crate::steam::SteamInstall,
    pub port: u16,
    /// Where store anti-cheat notices are cached.
    pub store_cache: std::path::PathBuf,
}

impl Env for SystemEnv {
    fn running_game(&self) -> Option<u32> {
        current_game()
    }

    async fn anticheat(&self, app_id: u32) -> AcStatus {
        let steam = self.steam.clone();
        let store = crate::anticheat::StoreListing::new(self.store_cache.clone());
        tokio::task::spawn_blocking(move || {
            let local = crate::anticheat::check_local(&steam, app_id);
            // Offline, the local result stands.
            let listed = store.lookup(app_id).unwrap_or_default();
            crate::anticheat::with_listed(local, &listed)
        })
        .await
        .unwrap_or(AcStatus::Unknown("anti-cheat check failed"))
    }

    async fn window_hidden(&self) -> Option<bool> {
        rusteam_injector::art::main_window_hidden(self.port)
            .await
            .ok()
    }

    async fn release_caches(&self) {
        let _ = rusteam_injector::art::release_memory(self.port).await;
    }
}

/// Sensible range for the cap: anything lower causes constant page faults.
pub const MIN_CAP_MB: u32 = 32;
pub const MAX_CAP_MB: u32 = 1024;

/// Controller: when it stops (or shuts down) it reverts everything it did.
pub async fn run<E: Env + Send + Sync, T: Tune + Send>(
    env: E,
    mut tuner: T,
    perf: watch::Receiver<PerformanceConfig>,
    state_tx: watch::Sender<SleepState>,
    mut shutdown: watch::Receiver<bool>,
    poll: Duration,
) {
    let mut perf = perf;
    let mut ticker = interval(poll);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let mut engaged_game: Option<u32> = None;
    // The game that was judged unsafe (or undecidable), with the state reported for it.
    let mut skipped: Option<(u32, SleepState)> = None;
    let mut hidden_trimmed = false;
    let mut applied_settings: Option<Settings> = None;
    let mut perf_fixed = false;

    loop {
        let settings = Settings::from(&*perf.borrow_and_update());
        let game = env.running_game();

        // A setting changed (e.g. the cap): re-apply what was applied.
        let settings_changed = applied_settings.is_some_and(|a| a != settings);
        applied_settings = Some(settings);

        // Revert if the feature was turned off or the game ended.
        let sleeping_wanted = settings.sleep && game.is_some();
        if engaged_game.is_some() && (!sleeping_wanted || engaged_game != game || settings_changed)
        {
            let report = tuner.restore();
            info!(?report, "sleep mode ended; settings reverted");
            engaged_game = None;
        }
        if hidden_trimmed && (!settings.trim_hidden || game.is_some()) {
            tuner.set_eco_qos(false);
            hidden_trimmed = false;
        }
        if game.is_none() {
            skipped = None;
        }

        let state = if let Some(app_id) = game.filter(|_| sleeping_wanted) {
            if engaged_game == Some(app_id) {
                // Also catch newly spawned UI processes.
                tuner.apply_hard_cap(settings.cap_mb);
                tuner.set_eco_qos(true);
                SleepState::Active { app_id }
            } else if let Some((_, skipped_state)) =
                skipped.as_ref().filter(|(id, _)| *id == app_id)
            {
                // Reported again as-is: the shared state may be Off/Idle if the feature was
                // switched off and on again while this game kept running.
                skipped_state.clone()
            } else {
                match env.anticheat(app_id).await {
                    status if status.allows_intervention() => {
                        env.release_caches().await;
                        let trimmed = tuner.trim();
                        let capped = tuner.apply_hard_cap(settings.cap_mb);
                        let eco = tuner.set_eco_qos(true);
                        info!(
                            app_id,
                            cap_mb = settings.cap_mb,
                            ?trimmed,
                            ?capped,
                            ?eco,
                            "sleep mode active"
                        );
                        engaged_game = Some(app_id);
                        SleepState::Active { app_id }
                    }
                    AcStatus::Detected(kinds) => {
                        warn!(
                            app_id,
                            ?kinds,
                            "AC Safe Mode: anti-cheat detected; sleep mode not applied"
                        );
                        let state = SleepState::SkippedAntiCheat { app_id, kinds };
                        skipped = Some((app_id, state.clone()));
                        state
                    }
                    AcStatus::Unknown(reason) => {
                        warn!(
                            app_id,
                            reason, "anti-cheat status unknown; staying on the safe side"
                        );
                        let state = SleepState::SkippedUnknown { app_id, reason };
                        skipped = Some((app_id, state.clone()));
                        state
                    }
                    // Handled by the guard above; if that ever changes, doing nothing is the safe side.
                    AcStatus::NoneFound => SleepState::Idle,
                }
            }
        } else if settings.trim_hidden && game.is_none() {
            match env.window_hidden().await {
                Some(true) if !hidden_trimmed => {
                    let trimmed = tuner.trim();
                    tuner.set_eco_qos(true);
                    hidden_trimmed = true;
                    info!(?trimmed, "Steam window hidden; working set trimmed");
                    SleepState::TrimmedHidden
                }
                Some(true) => SleepState::TrimmedHidden,
                Some(false) if hidden_trimmed => {
                    tuner.set_eco_qos(false);
                    hidden_trimmed = false;
                    SleepState::Idle
                }
                _ => {
                    if hidden_trimmed {
                        SleepState::TrimmedHidden
                    } else {
                        SleepState::Idle
                    }
                }
            }
        } else if settings.sleep || settings.trim_hidden {
            SleepState::Idle
        } else {
            SleepState::Off
        };
        state_tx.send_if_modified(|current| {
            let changed = *current != state;
            if changed {
                *current = state;
            }
            changed
        });

        tokio::select! {
            _ = shutdown.changed() => break,
            _ = ticker.tick() => {}
            changed = perf.changed(), if !perf_fixed => {
                if changed.is_err() {
                    perf_fixed = true;
                }
            }
        }
    }

    let report = tuner.restore();
    if report.processed > 0 {
        info!(?report, "memory settings reverted on shutdown");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::time::{sleep, timeout};

    use crate::winproc::TuneReport;

    const FAST: Duration = Duration::from_millis(20);

    #[derive(Default)]
    struct Shared {
        game: AtomicU32,
        hidden: AtomicBool,
        ac: Mutex<Option<AcStatus>>,
        ac_calls: AtomicU32,
        releases: AtomicU32,
    }

    #[derive(Clone)]
    struct FakeEnv(Arc<Shared>);

    impl Env for FakeEnv {
        fn running_game(&self) -> Option<u32> {
            match self.0.game.load(Ordering::SeqCst) {
                0 => None,
                id => Some(id),
            }
        }
        async fn anticheat(&self, _app_id: u32) -> AcStatus {
            self.0.ac_calls.fetch_add(1, Ordering::SeqCst);
            self.0
                .ac
                .lock()
                .unwrap()
                .clone()
                .unwrap_or(AcStatus::NoneFound)
        }
        async fn window_hidden(&self) -> Option<bool> {
            Some(self.0.hidden.load(Ordering::SeqCst))
        }
        async fn release_caches(&self) {
            self.0.releases.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[derive(Clone, Default)]
    struct FakeTuner(Arc<Mutex<Vec<String>>>);

    impl FakeTuner {
        fn calls(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
        fn count(&self, prefix: &str) -> usize {
            self.calls()
                .iter()
                .filter(|c| c.starts_with(prefix))
                .count()
        }
    }

    impl Tune for FakeTuner {
        fn apply_hard_cap(&mut self, cap_mb: u32) -> TuneReport {
            self.0.lock().unwrap().push(format!("cap:{cap_mb}"));
            TuneReport {
                processed: 1,
                failed: 0,
            }
        }
        fn trim(&mut self) -> TuneReport {
            self.0.lock().unwrap().push("trim".into());
            TuneReport {
                processed: 1,
                failed: 0,
            }
        }
        fn set_eco_qos(&mut self, enabled: bool) -> TuneReport {
            self.0.lock().unwrap().push(format!("eco:{enabled}"));
            TuneReport {
                processed: 1,
                failed: 0,
            }
        }
        fn restore(&mut self) -> TuneReport {
            self.0.lock().unwrap().push("restore".into());
            TuneReport {
                processed: 1,
                failed: 0,
            }
        }
    }

    fn perf(sleep: bool, hidden: bool, cap: u32) -> PerformanceConfig {
        PerformanceConfig {
            sleep_mode: sleep,
            trim_when_hidden: hidden,
            sleep_cap_mb: cap,
            ..PerformanceConfig::default()
        }
    }

    struct Rig {
        shared: Arc<Shared>,
        tuner: FakeTuner,
        perf_tx: watch::Sender<PerformanceConfig>,
        state_rx: watch::Receiver<SleepState>,
        stop_tx: watch::Sender<bool>,
        task: tokio::task::JoinHandle<()>,
    }

    fn start(config: PerformanceConfig) -> Rig {
        let shared = Arc::new(Shared::default());
        let tuner = FakeTuner::default();
        let (perf_tx, perf_rx) = watch::channel(config);
        let (state_tx, state_rx) = watch::channel(SleepState::Off);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(run(
            FakeEnv(shared.clone()),
            tuner.clone(),
            perf_rx,
            state_tx,
            stop_rx,
            FAST,
        ));
        Rig {
            shared,
            tuner,
            perf_tx,
            state_rx,
            stop_tx,
            task,
        }
    }

    async fn until(rx: &mut watch::Receiver<SleepState>, expected: SleepState) {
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
            "expected state not reached: {expected:?}; current: {:?}",
            rx.borrow()
        );
    }

    async fn stop(rig: Rig) -> FakeTuner {
        rig.stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), rig.task)
            .await
            .unwrap()
            .unwrap();
        rig.tuner
    }

    #[tokio::test]
    async fn disabled_does_nothing() {
        let mut rig = start(perf(false, false, 96));
        rig.shared.game.store(413150, Ordering::SeqCst);
        sleep(FAST * 6).await;
        assert_eq!(*rig.state_rx.borrow_and_update(), SleepState::Off);
        assert_eq!(rig.shared.ac_calls.load(Ordering::SeqCst), 0);
        let tuner = stop(rig).await;
        assert_eq!(tuner.count("cap"), 0);
        assert_eq!(tuner.count("trim"), 0);
    }

    #[tokio::test]
    async fn sleeps_while_a_clean_game_runs_and_restores_when_it_exits() {
        let mut rig = start(perf(true, false, 96));
        until(&mut rig.state_rx, SleepState::Idle).await;

        rig.shared.game.store(413150, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::Active { app_id: 413150 }).await;
        assert_eq!(rig.shared.releases.load(Ordering::SeqCst), 1);
        assert!(rig.tuner.calls().contains(&"cap:96".to_string()));
        assert!(rig.tuner.calls().contains(&"eco:true".to_string()));

        // While the game runs, the cap is re-applied for new processes.
        timeout(Duration::from_secs(5), async {
            while rig.tuner.count("cap:96") < 2 {
                sleep(FAST).await;
            }
        })
        .await
        .expect("the cap must be re-applied while the game runs");
        assert_eq!(
            rig.shared.ac_calls.load(Ordering::SeqCst),
            1,
            "AC is asked only once"
        );

        rig.shared.game.store(0, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::Idle).await;
        assert!(rig.tuner.count("restore") >= 1);
        stop(rig).await;
    }

    #[tokio::test]
    async fn anticheat_game_is_left_completely_alone() {
        let mut rig = start(perf(true, false, 96));
        *rig.shared.ac.lock().unwrap() = Some(AcStatus::Detected(vec![Kind::EasyAntiCheat]));
        rig.shared.game.store(252950, Ordering::SeqCst);
        until(
            &mut rig.state_rx,
            SleepState::SkippedAntiCheat {
                app_id: 252950,
                kinds: vec![Kind::EasyAntiCheat],
            },
        )
        .await;
        sleep(FAST * 8).await;
        assert_eq!(rig.tuner.count("cap"), 0);
        assert_eq!(rig.tuner.count("trim"), 0);
        assert_eq!(rig.tuner.count("eco:true"), 0);
        assert_eq!(rig.shared.releases.load(Ordering::SeqCst), 0);
        assert_eq!(
            rig.shared.ac_calls.load(Ordering::SeqCst),
            1,
            "not asked again on every tick"
        );
        stop(rig).await;
    }

    #[tokio::test]
    async fn unknown_anticheat_status_is_treated_as_unsafe() {
        let mut rig = start(perf(true, false, 96));
        *rig.shared.ac.lock().unwrap() = Some(AcStatus::Unknown("game folder not found"));
        rig.shared.game.store(7, Ordering::SeqCst);
        until(
            &mut rig.state_rx,
            SleepState::SkippedUnknown {
                app_id: 7,
                reason: "game folder not found",
            },
        )
        .await;
        assert_eq!(rig.tuner.count("cap"), 0);
        stop(rig).await;
    }

    #[tokio::test]
    async fn a_new_game_is_checked_again() {
        let mut rig = start(perf(true, false, 96));
        *rig.shared.ac.lock().unwrap() = Some(AcStatus::Detected(vec![Kind::BattlEye]));
        rig.shared.game.store(1, Ordering::SeqCst);
        until(
            &mut rig.state_rx,
            SleepState::SkippedAntiCheat {
                app_id: 1,
                kinds: vec![Kind::BattlEye],
            },
        )
        .await;

        rig.shared.game.store(0, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::Idle).await;
        *rig.shared.ac.lock().unwrap() = None;
        rig.shared.game.store(2, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::Active { app_id: 2 }).await;
        stop(rig).await;
    }

    #[tokio::test]
    async fn turning_the_feature_off_midway_restores_everything() {
        let mut rig = start(perf(true, false, 96));
        rig.shared.game.store(413150, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::Active { app_id: 413150 }).await;

        rig.perf_tx.send(perf(false, false, 96)).unwrap();
        until(&mut rig.state_rx, SleepState::Off).await;
        assert!(rig.tuner.count("restore") >= 1);
        stop(rig).await;
    }

    #[tokio::test]
    async fn skipped_game_keeps_its_state_after_the_feature_is_toggled() {
        let mut rig = start(perf(true, false, 96));
        *rig.shared.ac.lock().unwrap() = Some(AcStatus::Detected(vec![Kind::BattlEye]));
        rig.shared.game.store(5, Ordering::SeqCst);
        let skipped = SleepState::SkippedAntiCheat {
            app_id: 5,
            kinds: vec![Kind::BattlEye],
        };
        until(&mut rig.state_rx, skipped.clone()).await;

        rig.perf_tx.send(perf(false, false, 96)).unwrap();
        until(&mut rig.state_rx, SleepState::Off).await;
        rig.perf_tx.send(perf(true, false, 96)).unwrap();
        until(&mut rig.state_rx, skipped).await;
        sleep(FAST * 4).await;
        assert_eq!(rig.tuner.count("cap"), 0);
        assert_eq!(rig.tuner.count("trim"), 0);
        stop(rig).await;
    }

    #[tokio::test]
    async fn changing_the_cap_reapplies_it() {
        let mut rig = start(perf(true, false, 96));
        rig.shared.game.store(413150, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::Active { app_id: 413150 }).await;
        rig.perf_tx.send(perf(true, false, 200)).unwrap();
        timeout(Duration::from_secs(5), async {
            while rig.tuner.count("cap:200") == 0 {
                sleep(FAST).await;
            }
        })
        .await
        .expect("the new cap should be applied");
        stop(rig).await;
    }

    #[tokio::test]
    async fn trims_when_window_gets_hidden_and_releases_eco_when_visible() {
        let mut rig = start(perf(false, true, 96));
        until(&mut rig.state_rx, SleepState::Idle).await;

        rig.shared.hidden.store(true, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::TrimmedHidden).await;
        assert_eq!(rig.tuner.count("trim"), 1);
        sleep(FAST * 6).await;
        assert_eq!(
            rig.tuner.count("trim"),
            1,
            "only once while it stays hidden"
        );
        assert_eq!(rig.tuner.count("cap"), 0, "hard cap only during games");

        rig.shared.hidden.store(false, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::Idle).await;
        assert!(rig.tuner.calls().contains(&"eco:false".to_string()));
        stop(rig).await;
    }

    #[tokio::test]
    async fn shutdown_restores_even_if_a_game_is_still_running() {
        let mut rig = start(perf(true, false, 96));
        rig.shared.game.store(413150, Ordering::SeqCst);
        until(&mut rig.state_rx, SleepState::Active { app_id: 413150 }).await;
        let tuner = stop(rig).await;
        assert_eq!(tuner.calls().last().map(String::as_str), Some("restore"));
    }

    #[test]
    fn cap_is_clamped_to_a_sane_range() {
        let low = Settings::from(&perf(true, false, 1));
        let high = Settings::from(&perf(true, false, 999_999));
        assert_eq!(low.cap_mb, MIN_CAP_MB);
        assert_eq!(high.cap_mb, MAX_CAP_MB);
    }
}
