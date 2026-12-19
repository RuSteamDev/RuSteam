//! First-run / setup flow (no console): enabling debug mode, restarting Steam
//! and the "Start with Windows" question. Every step is confirmed with the user; if the user says
//! no, nothing is changed.

use std::io;
use std::path::Path;

use rusteam_injector::PortProbe;
use tracing::{info, warn};

use crate::error::SteamError;
use crate::state::State;
use crate::steam::flag::{self, EnableOutcome, FlagStatus};
use crate::steam::{restart, SteamInstall};

pub const TITLE: &str = "RuSteam";

const ASK_ENABLE_DEBUG: &str = "For RuSteam to connect to Steam, \"remote debugging\" \
(debug mode) must be enabled in Steam.\n\n\
This places an empty file in the Steam folder (.cef-enable-remote-debugging). The port is only \
reachable from this computer (127.0.0.1:8080), but while it is open, other programs on the \
computer can also control the Steam interface. You can undo this at any time from the RuSteam \
panel.\n\n\
Enable debug mode?";

const ASK_RESTART_STEAM: &str = "Steam needs to restart once for the change to take effect.\n\n\
Steam will now be closed and reopened (downloads in progress will be paused).\n\n\
Restart Steam?";

const ASK_AUTOSTART: &str = "Should RuSteam start automatically when Windows starts?\n\n\
(RuSteam will be ready when you open Steam. You can change this later from the RuSteam panel.)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The service can continue running.
    Ready,
    /// The user declined to enable debug mode; RuSteam cannot connect to Steam.
    Declined,
    /// Something went wrong; the user has been notified.
    Failed(String),
}

/// All contact with the outside world (dialogs, processes, registry); mocked in tests.
pub trait Host {
    fn yes_no(&self, title: &str, text: &str) -> bool;
    fn info(&self, title: &str, text: &str);
    fn steam_running(&self) -> bool;
    fn probe_port(&self, port: u16) -> PortProbe;
    fn restart_steam(&self, steam: &SteamInstall) -> Result<(), SteamError>;
    fn autostart_enabled(&self) -> bool;
    fn set_autostart(&self, enabled: bool) -> io::Result<()>;
}

/// The real system.
pub struct SystemHost {
    /// Program to launch for "Start with Windows"; if absent, the question is not asked.
    pub autostart_exe: Option<std::path::PathBuf>,
    /// Optional flags passed when Steam is restarted (the `[launch]` setting).
    pub steam_args: Vec<&'static str>,
}

impl Host for SystemHost {
    fn yes_no(&self, title: &str, text: &str) -> bool {
        crate::platform::ask_yes_no(title, text)
    }

    fn info(&self, title: &str, text: &str) {
        crate::platform::show_message(title, text);
    }

    fn steam_running(&self) -> bool {
        restart::steam_running()
    }

    fn probe_port(&self, port: u16) -> PortProbe {
        rusteam_injector::probe_debug_port(port)
    }

    fn restart_steam(&self, steam: &SteamInstall) -> Result<(), SteamError> {
        restart::restart_with_args(steam, &self.steam_args)
    }

    fn autostart_enabled(&self) -> bool {
        crate::autostart::is_enabled()
    }

    fn set_autostart(&self, enabled: bool) -> io::Result<()> {
        let exe = self.autostart_exe.as_deref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "the program to launch is unknown",
            )
        })?;
        crate::autostart::set(enabled, exe)
    }
}

/// Runs before the service is started.
pub fn ensure_ready(
    host: &dyn Host,
    steam: &SteamInstall,
    state_path: &Path,
    port: u16,
    can_autostart: bool,
) -> Outcome {
    // A corrupt state.toml must not block startup: keep it as .bak and continue with defaults
    // (the debug flag is then treated as foreign, so RuSteam will never delete it).
    if let Err(e) = State::load_or_recover(state_path) {
        warn!(error = %e, "could not read state.toml");
    }
    let outcome = ensure_debug_ready(host, steam, state_path, port);
    if outcome != Outcome::Ready {
        return outcome;
    }
    if can_autostart {
        ask_autostart_once(host, state_path);
    }
    Outcome::Ready
}

fn ensure_debug_ready(
    host: &dyn Host,
    steam: &SteamInstall,
    state_path: &Path,
    port: u16,
) -> Outcome {
    let mut created = false;
    match flag::status(steam, state_path) {
        Ok(FlagStatus::Absent) => {
            if !host.yes_no(TITLE, ASK_ENABLE_DEBUG) {
                host.info(
                    TITLE,
                    "Debug mode was not enabled; RuSteam cannot connect to Steam and will exit.\n\n\
                     You will be asked again the next time you open RuSteam.",
                );
                return Outcome::Declined;
            }
            match flag::enable(steam, state_path) {
                Ok(EnableOutcome::Created) => created = true,
                Ok(EnableOutcome::AlreadyPresent { .. }) => {}
                Err(e) => return fail(host, "Could not enable debug mode", &e.to_string()),
            }
        }
        Ok(_) => {}
        Err(e) => return fail(host, "Could not read the debug mode status", &e.to_string()),
    }

    let running = host.steam_running();
    let probe = host.probe_port(port);
    if probe == PortProbe::Other {
        return fail(
            host,
            "Port in use",
            &format!(
                "A program other than Steam is responding on port {port}; Steam cannot open its \
                 debug port. Close that program and reopen RuSteam."
            ),
        );
    }

    if running && (created || probe == PortProbe::Closed) {
        if host.yes_no(TITLE, ASK_RESTART_STEAM) {
            info!("Restarting Steam (confirmed by the user)");
            match host.restart_steam(steam) {
                Ok(()) => {}
                Err(SteamError::GameRunning(app_id)) => {
                    host.info(
                        TITLE,
                        &format!(
                            "A game is running (appid {app_id}); Steam was left untouched.\n\n\
                             After you exit the game, restart Steam yourself; RuSteam will appear then."
                        ),
                    );
                }
                Err(e) => return fail(host, "Could not restart Steam", &e.to_string()),
            }
        } else {
            host.info(
                TITLE,
                "Once you restart Steam yourself, RuSteam will appear in Steam's top-left menu.",
            );
        }
    }
    Outcome::Ready
}

fn ask_autostart_once(host: &dyn Host, state_path: &Path) {
    let mut state = match State::load_or_recover(state_path) {
        Ok(state) => state,
        Err(e) => {
            // Saving now would overwrite a file we could not read; ask again next time.
            warn!(error = %e, "could not read state.toml; skipping the autostart question");
            return;
        }
    };
    if state.autostart_asked {
        return;
    }
    if !host.autostart_enabled() && host.yes_no(TITLE, ASK_AUTOSTART) {
        if let Err(e) = host.set_autostart(true) {
            warn!(error = %e, "could not set up autostart");
            host.info(TITLE, &format!("Could not set up autostart: {e}"));
        }
    }
    state.autostart_asked = true;
    if let Err(e) = state.save(state_path) {
        warn!(error = %e, "could not write state.toml");
    }
}

fn fail(host: &dyn Host, title: &str, detail: &str) -> Outcome {
    warn!(%detail, "{title}");
    host.info(TITLE, &format!("{title}.\n\n{detail}"));
    Outcome::Failed(format!("{title}: {detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::testing::fake_steam;
    use std::cell::{Cell, RefCell};

    struct FakeHost {
        answers: RefCell<Vec<bool>>,
        asked: RefCell<Vec<String>>,
        infos: RefCell<Vec<String>>,
        steam_running: Cell<bool>,
        probe: Cell<PortProbe>,
        restart_result: RefCell<Option<SteamError>>,
        restarts: Cell<u32>,
        autostart: Cell<bool>,
    }

    impl FakeHost {
        fn new(answers: &[bool]) -> Self {
            Self {
                answers: RefCell::new(answers.iter().rev().copied().collect()),
                asked: RefCell::default(),
                infos: RefCell::default(),
                steam_running: Cell::new(false),
                probe: Cell::new(PortProbe::Closed),
                restart_result: RefCell::new(None),
                restarts: Cell::new(0),
                autostart: Cell::new(false),
            }
        }
    }

    impl Host for FakeHost {
        fn yes_no(&self, _title: &str, text: &str) -> bool {
            self.asked
                .borrow_mut()
                .push(text.chars().take(24).collect());
            self.answers
                .borrow_mut()
                .pop()
                .expect("unexpected question")
        }
        fn info(&self, _title: &str, text: &str) {
            self.infos.borrow_mut().push(text.to_string());
        }
        fn steam_running(&self) -> bool {
            self.steam_running.get()
        }
        fn probe_port(&self, _port: u16) -> PortProbe {
            self.probe.get()
        }
        fn restart_steam(&self, _steam: &SteamInstall) -> Result<(), SteamError> {
            self.restarts.set(self.restarts.get() + 1);
            match self.restart_result.borrow_mut().take() {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
        fn autostart_enabled(&self) -> bool {
            self.autostart.get()
        }
        fn set_autostart(&self, enabled: bool) -> io::Result<()> {
            self.autostart.set(enabled);
            Ok(())
        }
    }

    #[test]
    fn declining_debug_mode_changes_nothing() {
        let (_dir, steam, state) = fake_steam();
        let host = FakeHost::new(&[false]);
        let out = ensure_ready(&host, &steam, &state, 8080, true);
        assert_eq!(out, Outcome::Declined);
        assert!(!steam.debug_flag_path().exists());
        assert_eq!(host.restarts.get(), 0);
        assert!(!state.exists() || !State::load(&state).unwrap().autostart_asked);
    }

    #[test]
    fn accepting_creates_the_flag_and_restarts_a_running_steam() {
        let (_dir, steam, state) = fake_steam();
        let host = FakeHost::new(&[true, true, false]);
        host.steam_running.set(true);
        let out = ensure_ready(&host, &steam, &state, 8080, true);
        assert_eq!(out, Outcome::Ready);
        assert!(steam.debug_flag_path().is_file());
        assert_eq!(host.restarts.get(), 1);
        assert_eq!(flag::status(&steam, &state).unwrap(), FlagStatus::Owned);
        assert!(!host.autostart.get(), "autostart was declined");
        assert!(State::load(&state).unwrap().autostart_asked);
    }

    #[test]
    fn no_restart_question_when_steam_is_not_running() {
        let (_dir, steam, state) = fake_steam();
        let host = FakeHost::new(&[true, false]);
        let out = ensure_ready(&host, &steam, &state, 8080, true);
        assert_eq!(out, Outcome::Ready);
        assert_eq!(host.restarts.get(), 0);
        assert_eq!(host.asked.borrow().len(), 2, "debug + autostart");
    }

    #[test]
    fn refusing_restart_leaves_steam_alone_and_explains() {
        let (_dir, steam, state) = fake_steam();
        let host = FakeHost::new(&[true, false, false]);
        host.steam_running.set(true);
        ensure_ready(&host, &steam, &state, 8080, true);
        assert_eq!(host.restarts.get(), 0);
        assert!(host
            .infos
            .borrow()
            .iter()
            .any(|m| m.contains("restart Steam")));
    }

    #[test]
    fn running_game_blocks_the_restart_with_a_message() {
        let (_dir, steam, state) = fake_steam();
        let host = FakeHost::new(&[true, true, false]);
        host.steam_running.set(true);
        *host.restart_result.borrow_mut() = Some(SteamError::GameRunning(413150));
        let out = ensure_ready(&host, &steam, &state, 8080, true);
        assert_eq!(out, Outcome::Ready);
        assert!(host.infos.borrow().iter().any(|m| m.contains("413150")));
    }

    #[test]
    fn foreign_flag_with_open_port_asks_nothing() {
        let (_dir, steam, state) = fake_steam();
        std::fs::write(steam.debug_flag_path(), b"").unwrap();
        let host = FakeHost::new(&[false]);
        host.steam_running.set(true);
        host.probe.set(PortProbe::Steam);
        ensure_ready(&host, &steam, &state, 8080, true);
        assert_eq!(host.asked.borrow().len(), 1, "only the autostart question");
        assert_eq!(host.restarts.get(), 0);
    }

    #[test]
    fn existing_flag_but_closed_port_with_running_steam_offers_a_restart() {
        let (_dir, steam, state) = fake_steam();
        std::fs::write(steam.debug_flag_path(), b"").unwrap();
        let host = FakeHost::new(&[true, false]);
        host.steam_running.set(true);
        host.probe.set(PortProbe::Closed);
        ensure_ready(&host, &steam, &state, 8080, true);
        assert_eq!(host.restarts.get(), 1);
        assert_eq!(
            flag::status(&steam, &state).unwrap(),
            FlagStatus::Foreign,
            "the user's file is not considered RuSteam's"
        );
    }

    #[test]
    fn foreign_service_on_the_port_is_reported_and_stops_setup() {
        let (_dir, steam, state) = fake_steam();
        std::fs::write(steam.debug_flag_path(), b"").unwrap();
        let host = FakeHost::new(&[]);
        host.probe.set(PortProbe::Other);
        let out = ensure_ready(&host, &steam, &state, 8080, true);
        assert!(matches!(out, Outcome::Failed(_)));
        assert!(host.infos.borrow()[0].contains("8080"));
    }

    #[test]
    fn autostart_is_asked_only_once() {
        let (_dir, steam, state) = fake_steam();
        std::fs::write(steam.debug_flag_path(), b"").unwrap();
        let host = FakeHost::new(&[true]);
        host.probe.set(PortProbe::Steam);
        ensure_ready(&host, &steam, &state, 8080, true);
        assert!(host.autostart.get());
        // Second run: no question (the answer queue is empty; asking would panic).
        ensure_ready(&host, &steam, &state, 8080, true);
    }

    #[test]
    fn autostart_is_not_asked_when_unsupported() {
        let (_dir, steam, state) = fake_steam();
        std::fs::write(steam.debug_flag_path(), b"").unwrap();
        let host = FakeHost::new(&[]);
        host.probe.set(PortProbe::Steam);
        ensure_ready(&host, &steam, &state, 8080, false);
        assert!(!State::load(&state).unwrap_or_default().autostart_asked);
    }

    #[test]
    fn corrupt_state_is_backed_up_and_does_not_block_setup() {
        let (_dir, steam, state) = fake_steam();
        std::fs::write(steam.debug_flag_path(), b"").unwrap();
        std::fs::create_dir_all(state.parent().unwrap()).unwrap();
        std::fs::write(&state, "owned_debug_flag = [").unwrap();
        let host = FakeHost::new(&[false]);
        host.probe.set(PortProbe::Steam);
        let out = ensure_ready(&host, &steam, &state, 8080, true);
        assert_eq!(out, Outcome::Ready);
        let mut bak = state.as_os_str().to_owned();
        bak.push(".bak");
        assert_eq!(
            std::fs::read_to_string(bak).unwrap(),
            "owned_debug_flag = ["
        );
    }
}
