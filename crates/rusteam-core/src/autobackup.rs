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

pub async fn run(app: Arc<App>, mut shutdown: watch::Receiver<bool>, poll: Duration) {
    let mut ticker = interval(poll);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut previous: Option<u32> = None;
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = ticker.tick() => {}
        }
        let now = crate::sleep::current_game();
        if let Some(app_id) = finished_game(previous, now) {
            if app.auto_backup_enabled() {
                let worker = app.clone();
                match tokio::task::spawn_blocking(move || worker.backup_game(app_id)).await {
                    Ok(Ok(path)) => info!(app_id, backup = %path.display(), "saves backed up"),
                    Ok(Err(reason)) => warn!(app_id, %reason, "could not back up saves"),
                    Err(e) => warn!(app_id, error = %e, "backup task crashed"),
                }
            }
        }
        previous = now;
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
}
