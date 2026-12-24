//! Download manager: downloading while the computer is idle, and sleep/shutdown when downloads finish.
//!
//! Steam's own download state is read and managed through `downloadsStore` / `SteamClient.Downloads`
//! inside `SharedJSContext`; RuSteam only uses Steam's own pause/resume calls.
//! The decision logic (`Planner`) is pure and testable; the system parts (idle time, power action, CDP)
//! are kept separate.
//!
//! - **Download when idle:** downloads are paused while the user is using the computer (keyboard/mouse)
//!   and resumed after `idle_minutes` minutes of inactivity. Downloads the user paused themselves are
//!   left alone; if the user resumes one themselves, RuSteam does not interfere for 10 minutes.
//! - **Sleep/shutdown when finished:** only armed manually (one-shot). When the download finishes, a
//!   60-second countdown starts; it can be cancelled while it runs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::{interval, MissedTickBehavior};
use tracing::{info, warn};

use crate::app::App;

pub const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// Quiet period to wait after a download finishes before starting the countdown.
pub const QUIET_BEFORE_COUNTDOWN: Duration = Duration::from_secs(30);
/// How often the freezer refreshes the manifest lock (in number of polls).
const ENFORCE_EVERY: u32 = 12;
pub const COUNTDOWN: Duration = Duration::from_secs(60);
/// If the user resumes a download themselves, RuSteam does not interfere for this long.
pub const SNOOZE: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishAction {
    Sleep,
    Shutdown,
}

impl std::str::FromStr for FinishAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "sleep" => Ok(Self::Sleep),
            "shutdown" => Ok(Self::Shutdown),
            other => Err(format!("unknown action: {other}")),
        }
    }
}

/// A snapshot of Steam's download state.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Snapshot {
    pub state: String,
    pub paused: bool,
    pub app_id: u32,
    pub queued: u32,
}

impl Snapshot {
    /// Is a download in progress, paused or queued?
    pub fn active(&self) -> bool {
        self.state != "None" || self.queued > 0
    }

    fn running(&self) -> bool {
        self.state != "None" && !self.paused && self.app_id != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Pause(u32),
    Resume(u32),
    Execute(FinishAction),
}

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub idle_only: bool,
    pub idle_threshold: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FinishStatus {
    pub armed: Option<FinishAction>,
    pub countdown_secs: Option<u64>,
}

#[derive(Debug)]
struct Armed {
    action: FinishAction,
    seen_activity: bool,
    quiet_since: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Planner {
    paused_by_us: Option<u32>,
    snooze_until: Option<Instant>,
    armed: Option<Armed>,
    countdown: Option<(FinishAction, Instant)>,
}

impl Planner {
    /// Is there any need to read the state? (When idle and nothing is armed, Steam is never contacted.)
    pub fn needs_snapshot(&self, settings: &Settings) -> bool {
        settings.idle_only
            || self.paused_by_us.is_some()
            || self.armed.is_some()
            || self.countdown.is_some()
    }

    pub fn arm(&mut self, action: FinishAction, snapshot: Option<&Snapshot>) -> Result<(), String> {
        if !snapshot.is_some_and(Snapshot::active) {
            return Err("no_download".to_string());
        }
        self.countdown = None;
        self.armed = Some(Armed {
            action,
            seen_activity: true,
            quiet_since: None,
        });
        Ok(())
    }

    /// A changed idle setting applies at once, even right after the user resumed a download.
    pub fn clear_snooze(&mut self) {
        self.snooze_until = None;
    }

    pub fn cancel(&mut self) {
        self.armed = None;
        self.countdown = None;
    }

    pub fn finish_status(&self, now: Instant) -> FinishStatus {
        FinishStatus {
            armed: self
                .armed
                .as_ref()
                .map(|a| a.action)
                .or(self.countdown.map(|(a, _)| a)),
            countdown_secs: self
                .countdown
                .map(|(_, at)| at.saturating_duration_since(now).as_secs()),
        }
    }

    pub fn step(
        &mut self,
        snapshot: Option<&Snapshot>,
        idle: Duration,
        now: Instant,
        settings: &Settings,
    ) -> Vec<Effect> {
        let Some(snap) = snapshot else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        self.step_idle(snap, idle, now, settings, &mut effects);
        self.step_finish(snap, now, &mut effects);
        effects
    }

    fn step_idle(
        &mut self,
        snap: &Snapshot,
        idle: Duration,
        now: Instant,
        settings: &Settings,
        effects: &mut Vec<Effect>,
    ) {
        if !settings.idle_only {
            if let Some(app) = self.paused_by_us.take() {
                effects.push(Effect::Resume(app));
            }
            return;
        }
        if let Some(app) = self.paused_by_us {
            if snap.app_id != app && snap.state != "None" {
                // The download we paused is gone and Steam now shows another one: never resume
                // (or snooze) on behalf of a download we did not pause.
                self.paused_by_us = None;
            } else if !snap.paused {
                // The user resumed it (or the download finished/was cancelled).
                self.paused_by_us = None;
                if snap.state != "None" {
                    self.snooze_until = Some(now + SNOOZE);
                }
            } else if idle >= settings.idle_threshold {
                self.paused_by_us = None;
                effects.push(Effect::Resume(app));
            }
            return;
        }
        let snoozed = self.snooze_until.is_some_and(|until| now < until);
        if snap.running() && idle < settings.idle_threshold && !snoozed {
            self.paused_by_us = Some(snap.app_id);
            effects.push(Effect::Pause(snap.app_id));
        }
    }

    fn step_finish(&mut self, snap: &Snapshot, now: Instant, effects: &mut Vec<Effect>) {
        if let Some((action, at)) = self.countdown {
            if snap.active() {
                // A new download started: the countdown is cancelled and must be armed again.
                self.countdown = None;
            } else if now >= at {
                self.countdown = None;
                effects.push(Effect::Execute(action));
            }
            return;
        }
        let Some(armed) = self.armed.as_mut() else {
            return;
        };
        if snap.active() {
            armed.seen_activity = true;
            armed.quiet_since = None;
        } else if armed.seen_activity {
            let since = *armed.quiet_since.get_or_insert(now);
            if now.duration_since(since) >= QUIET_BEFORE_COUNTDOWN {
                self.countdown = Some((armed.action, now + COUNTDOWN));
                self.armed = None;
            }
        }
    }
}

// ---------------------------------------------------------------- system

/// Time elapsed since the last keyboard/mouse activity.
#[cfg(windows)]
pub fn idle_time() -> Option<Duration> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a local struct initialized with the correct size.
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return None;
    }
    // SAFETY: a system call with no arguments and no side effects.
    let now = unsafe { GetTickCount() };
    Some(Duration::from_millis(u64::from(
        now.wrapping_sub(info.dwTime),
    )))
}

#[cfg(not(windows))]
pub fn idle_time() -> Option<Duration> {
    None
}

#[cfg(windows)]
pub fn power_action(action: FinishAction) -> std::io::Result<()> {
    match action {
        FinishAction::Shutdown => std::process::Command::new("shutdown.exe")
            .args(["/s", "/t", "0", "/c", "RuSteam: download complete"])
            .spawn()
            .map(|_| ()),
        FinishAction::Sleep => {
            use windows_sys::Win32::System::Power::SetSuspendState;
            // SAFETY: the parameters are plain flags; sleep is requested rather than hibernation.
            let ok = unsafe { SetSuspendState(false, false, false) };
            if !ok {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        }
    }
}

#[cfg(not(windows))]
pub fn power_action(_action: FinishAction) -> std::io::Result<()> {
    Err(std::io::Error::other("Windows only"))
}

const SNAPSHOT_JS: &str = "(() => { \
  const o = downloadsStore.LocalDownloadOverview; \
  const q = downloadsStore.QueuedTransfers; \
  return JSON.stringify({ \
    state: o ? String(o.update_state) : 'None', \
    paused: !!(o && o.paused), \
    app_id: o ? (Number(o.update_appid) || 0) : 0, \
    queued: Array.isArray(q) ? q.length : 0 \
  }); \
})()";

pub async fn read_snapshot(port: u16) -> Option<Snapshot> {
    let value = rusteam_injector::art::eval_in_steam_ui(port, SNAPSHOT_JS)
        .await
        .ok()?;
    serde_json::from_str(value.as_str()?).ok()
}

async fn steam_call(
    port: u16,
    call: &str,
    app_id: u32,
) -> Result<Value, rusteam_injector::CdpError> {
    rusteam_injector::art::eval_in_steam_ui(
        port,
        &format!("(() => {{ SteamClient.Downloads.{call}({app_id}); return true; }})()"),
    )
    .await
}

pub async fn run(app: Arc<App>, mut shutdown: watch::Receiver<bool>, poll: Duration) {
    let mut ticker = interval(poll);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut ticks: u32 = 0;
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = ticker.tick() => {}
        }
        ticks += 1;
        let enforce_now = ticks >= ENFORCE_EVERY;
        if enforce_now {
            ticks = 0;
        }
        if enforce_now && app.enforce_freezes() > 0 {
            info!("manifest lock re-applied for frozen games");
        }
        let settings = app.download_settings();
        let frozen = app.frozen_apps();
        if !app.downloads_need_snapshot(&settings) && frozen.is_empty() {
            continue;
        }
        let snapshot = read_snapshot(app.port()).await;
        // If the idle time cannot be read, assume "idle": treating it as "active" would pause
        // downloads and never resume them.
        let idle = idle_time().unwrap_or(settings.idle_threshold);
        let mut effects = app.downloads_step(snapshot.as_ref(), idle, &settings);
        if let Some(snap) = snapshot.as_ref().filter(|s| s.running()) {
            if frozen.contains(&snap.app_id) && !effects.contains(&Effect::Pause(snap.app_id)) {
                effects.push(Effect::Pause(snap.app_id));
            }
        }
        for effect in effects {
            let result = match &effect {
                Effect::Pause(id) => steam_call(app.port(), "PauseAppUpdate", *id)
                    .await
                    .map(|_| ()),
                Effect::Resume(id) => steam_call(app.port(), "ResumeAppUpdate", *id)
                    .await
                    .map(|_| ()),
                Effect::Execute(action) => {
                    info!(?action, "download finished; performing power action");
                    if let Err(e) = power_action(*action) {
                        warn!(error = %e, "power action failed");
                    }
                    Ok(())
                }
            };
            match result {
                Ok(()) => info!(?effect, "download manager"),
                Err(e) => warn!(?effect, error = %e, "download manager call failed"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(state: &str, paused: bool, app_id: u32, queued: u32) -> Snapshot {
        Snapshot {
            state: state.into(),
            paused,
            app_id,
            queued,
        }
    }

    const IDLE_ON: Settings = Settings {
        idle_only: true,
        idle_threshold: Duration::from_secs(300),
    };
    const IDLE_OFF: Settings = Settings {
        idle_only: false,
        idle_threshold: Duration::from_secs(300),
    };
    const ACTIVE: Duration = Duration::from_secs(3);
    const LONG_IDLE: Duration = Duration::from_secs(900);

    #[test]
    fn pauses_while_user_is_active_and_resumes_when_idle() {
        let mut p = Planner::default();
        let t0 = Instant::now();
        let running = snap("Updating", false, 7, 1);
        assert_eq!(
            p.step(Some(&running), ACTIVE, t0, &IDLE_ON),
            vec![Effect::Pause(7)]
        );
        let paused = snap("Updating", true, 7, 1);
        assert!(p.step(Some(&paused), ACTIVE, t0, &IDLE_ON).is_empty());
        assert_eq!(
            p.step(Some(&paused), LONG_IDLE, t0, &IDLE_ON),
            vec![Effect::Resume(7)]
        );
        let resumed = snap("Updating", false, 7, 1);
        assert!(p.step(Some(&resumed), LONG_IDLE, t0, &IDLE_ON).is_empty());
    }

    #[test]
    fn leaves_downloads_alone_when_the_pc_is_already_idle_or_the_feature_is_off() {
        let mut p = Planner::default();
        let t0 = Instant::now();
        let running = snap("Updating", false, 7, 1);
        assert!(p.step(Some(&running), LONG_IDLE, t0, &IDLE_ON).is_empty());
        assert!(p.step(Some(&running), ACTIVE, t0, &IDLE_OFF).is_empty());
        assert!(!p.needs_snapshot(&IDLE_OFF));
        assert!(p.needs_snapshot(&IDLE_ON));
    }

    #[test]
    fn user_paused_downloads_are_never_resumed_and_user_resume_is_respected() {
        let mut p = Planner::default();
        let t0 = Instant::now();
        let user_paused = snap("Updating", true, 7, 1);
        assert!(p
            .step(Some(&user_paused), LONG_IDLE, t0, &IDLE_ON)
            .is_empty());

        // We paused it, the user resumed it manually: no interference for 10 minutes.
        let running = snap("Updating", false, 7, 1);
        assert_eq!(
            p.step(Some(&running), ACTIVE, t0, &IDLE_ON),
            vec![Effect::Pause(7)]
        );
        assert!(p.step(Some(&running), ACTIVE, t0, &IDLE_ON).is_empty());
        assert!(p
            .step(
                Some(&running),
                ACTIVE,
                t0 + Duration::from_secs(60),
                &IDLE_ON
            )
            .is_empty());
        let later = t0 + SNOOZE + Duration::from_secs(1);
        assert_eq!(
            p.step(Some(&running), ACTIVE, later, &IDLE_ON),
            vec![Effect::Pause(7)]
        );
    }

    #[test]
    fn turning_the_feature_off_resumes_what_we_paused() {
        let mut p = Planner::default();
        let t0 = Instant::now();
        p.step(Some(&snap("Updating", false, 7, 1)), ACTIVE, t0, &IDLE_ON);
        let paused = snap("Updating", true, 7, 1);
        assert_eq!(
            p.step(Some(&paused), ACTIVE, t0, &IDLE_OFF),
            vec![Effect::Resume(7)]
        );
        assert!(p.step(Some(&paused), ACTIVE, t0, &IDLE_OFF).is_empty());
    }

    #[test]
    fn does_not_resume_a_different_download_than_the_one_we_paused() {
        let mut p = Planner::default();
        let t0 = Instant::now();
        p.step(Some(&snap("Updating", false, 7, 1)), ACTIVE, t0, &IDLE_ON);
        // App 7 vanished; the user's own paused download 9 is now shown.
        let other = snap("Updating", true, 9, 1);
        assert!(p.step(Some(&other), LONG_IDLE, t0, &IDLE_ON).is_empty());
        assert!(p.step(Some(&other), LONG_IDLE, t0, &IDLE_ON).is_empty());
    }

    #[test]
    fn no_snapshot_means_no_action() {
        let mut p = Planner::default();
        assert!(p.step(None, ACTIVE, Instant::now(), &IDLE_ON).is_empty());
    }

    #[test]
    fn finish_action_requires_a_download_and_counts_down_after_it_ends() {
        let mut p = Planner::default();
        let t0 = Instant::now();
        let none = snap("None", false, 0, 0);
        assert!(p.arm(FinishAction::Shutdown, Some(&none)).is_err());
        assert!(p.arm(FinishAction::Shutdown, None).is_err());

        let running = snap("Updating", false, 7, 1);
        p.arm(FinishAction::Shutdown, Some(&running)).unwrap();
        assert!(p.step(Some(&running), ACTIVE, t0, &IDLE_OFF).is_empty());
        assert!(p.needs_snapshot(&IDLE_OFF));

        // Finished, but the quiet period has not elapsed yet.
        assert!(p.step(Some(&none), ACTIVE, t0, &IDLE_OFF).is_empty());
        assert!(p
            .step(Some(&none), ACTIVE, t0 + Duration::from_secs(10), &IDLE_OFF)
            .is_empty());
        let counting = t0 + QUIET_BEFORE_COUNTDOWN;
        assert!(p.step(Some(&none), ACTIVE, counting, &IDLE_OFF).is_empty());
        let status = p.finish_status(counting);
        assert_eq!(status.armed, Some(FinishAction::Shutdown));
        assert_eq!(status.countdown_secs, Some(60));

        // Nothing happens while the countdown runs; when it ends, the action is executed (once).
        assert!(p
            .step(
                Some(&none),
                ACTIVE,
                counting + Duration::from_secs(30),
                &IDLE_OFF
            )
            .is_empty());
        assert_eq!(
            p.step(Some(&none), ACTIVE, counting + COUNTDOWN, &IDLE_OFF),
            vec![Effect::Execute(FinishAction::Shutdown)]
        );
        assert!(p
            .step(Some(&none), ACTIVE, counting + COUNTDOWN * 2, &IDLE_OFF)
            .is_empty());
        assert_eq!(p.finish_status(counting).armed, None);
    }

    #[test]
    fn countdown_can_be_cancelled_and_new_downloads_cancel_it() {
        let mut p = Planner::default();
        let t0 = Instant::now();
        let none = snap("None", false, 0, 0);
        let running = snap("Updating", false, 7, 1);

        p.arm(FinishAction::Sleep, Some(&running)).unwrap();
        p.step(Some(&none), ACTIVE, t0, &IDLE_OFF);
        p.step(Some(&none), ACTIVE, t0 + QUIET_BEFORE_COUNTDOWN, &IDLE_OFF);
        p.cancel();
        assert!(p
            .step(
                Some(&none),
                ACTIVE,
                t0 + Duration::from_secs(500),
                &IDLE_OFF
            )
            .is_empty());
        assert_eq!(p.finish_status(t0).armed, None);

        p.arm(FinishAction::Sleep, Some(&running)).unwrap();
        p.step(Some(&none), ACTIVE, t0, &IDLE_OFF);
        p.step(Some(&none), ACTIVE, t0 + QUIET_BEFORE_COUNTDOWN, &IDLE_OFF);
        // A new download started during the countdown: cancelled.
        assert!(p
            .step(
                Some(&running),
                ACTIVE,
                t0 + QUIET_BEFORE_COUNTDOWN,
                &IDLE_OFF
            )
            .is_empty());
        assert!(p
            .step(
                Some(&none),
                ACTIVE,
                t0 + Duration::from_secs(900),
                &IDLE_OFF
            )
            .is_empty());
    }

    #[test]
    fn a_pause_in_the_middle_does_not_count_as_finished() {
        let mut p = Planner::default();
        let t0 = Instant::now();
        p.arm(FinishAction::Shutdown, Some(&snap("Updating", false, 7, 1)))
            .unwrap();
        let paused = snap("Updating", true, 7, 1);
        for secs in [0, 60, 600, 3600] {
            assert!(p
                .step(
                    Some(&paused),
                    ACTIVE,
                    t0 + Duration::from_secs(secs),
                    &IDLE_OFF
                )
                .is_empty());
        }
        assert_eq!(p.finish_status(t0).countdown_secs, None);
    }

    #[test]
    fn snapshot_parses_the_script_output() {
        let s: Snapshot =
            serde_json::from_str(r#"{"state":"None","paused":false,"app_id":0,"queued":0}"#)
                .unwrap();
        assert!(!s.active());
        assert!(snap("Updating", false, 1, 0).active());
        assert!(snap("None", false, 0, 2).active());
        assert!("sleep".parse::<FinishAction>().is_ok());
        assert!("reboot".parse::<FinishAction>().is_err());
    }
}
