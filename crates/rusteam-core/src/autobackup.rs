//! Automatically backs up saves when a game exits.
//!
//! It only reads and writes to the backup folder; it runs while the game is not running (after it exits).
//! It is also safe for games with anti-cheat because the game process no longer exists and none of the
//! game's files are modified (only the save folder is read).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{interval, MissedTickBehavior};
use tracing::{info, warn};

use crate::app::App;

pub const POLL_INTERVAL: Duration = Duration::from_secs(4);

/// ID of the game that was running in the previous round if it has ended in this one (or was replaced by another game).
pub fn finished_game(previous: Option<u32>, now: Option<u32>) -> Option<u32> {
    match (previous, now) {
        (Some(prev), now) if now != Some(prev) => Some(prev),
        _ => None,
    }
}

/// Polls in a row without a game before an exit is believed. A single empty reading can be a transient
/// registry glitch or Steam clearing `RunningAppID` between launcher and game; backing up then would
/// read the saves while the game is still running.
const EXIT_CONFIRMATIONS: u32 = 2;

/// Turns raw per-poll readings into confirmed game exits.
#[derive(Debug, Default)]
pub struct ExitTracker {
    running: Option<u32>,
    missing: u32,
}

impl ExitTracker {
    /// Feeds one reading; returns the game that has just been confirmed as finished, if any.
    pub fn observe(&mut self, now: Option<u32>) -> Option<u32> {
        match (self.running, now) {
            (Some(prev), None) => {
                self.missing += 1;
                if self.missing >= EXIT_CONFIRMATIONS {
                    self.running = None;
                    self.missing = 0;
                    Some(prev)
                } else {
                    None
                }
            }
            (previous, now) => {
                self.missing = 0;
                self.running = now;
                finished_game(previous, now)
            }
        }
    }
}

pub async fn run(app: Arc<App>, mut shutdown: watch::Receiver<bool>, poll: Duration) {
    let mut ticker = interval(poll);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut tracker = ExitTracker::default();
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = ticker.tick() => {}
        }
        let now = crate::sleep::current_game();
        if let Some(app_id) = tracker.observe(now) {
            if app.auto_backup_enabled() {
                let worker = app.clone();
                match tokio::task::spawn_blocking(move || worker.backup_game(app_id)).await {
                    Ok(Ok(path)) => info!(app_id, backup = %path.display(), "saves backed up"),
                    Ok(Err(reason)) => warn!(app_id, %reason, "could not back up saves"),
                    Err(e) => warn!(app_id, error = %e, "backup task crashed"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_when_a_game_exits_or_is_replaced() {
        assert_eq!(finished_game(Some(7), None), Some(7));
        assert_eq!(finished_game(Some(7), Some(8)), Some(7));
        assert_eq!(finished_game(Some(7), Some(7)), None);
        assert_eq!(finished_game(None, Some(7)), None);
        assert_eq!(finished_game(None, None), None);
    }

    #[test]
    fn exit_needs_consecutive_empty_readings() {
        let mut t = ExitTracker::default();
        assert_eq!(t.observe(Some(7)), None);
        // A single empty reading (glitch) followed by the game again is not an exit.
        assert_eq!(t.observe(None), None);
        assert_eq!(t.observe(Some(7)), None);
        assert_eq!(t.observe(None), None);
        assert_eq!(t.observe(None), Some(7));
        // Reported once only.
        assert_eq!(t.observe(None), None);
        assert_eq!(t.observe(None), None);
    }

    #[test]
    fn replacing_a_game_reports_the_old_one_immediately() {
        let mut t = ExitTracker::default();
        t.observe(Some(7));
        assert_eq!(t.observe(Some(8)), Some(7));
        assert_eq!(t.observe(None), None);
        assert_eq!(t.observe(None), Some(8));
    }
}
