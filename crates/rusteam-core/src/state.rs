//! `state.toml`: lets RuSteam remember the changes it made itself.
//!
//! User settings live in `config.toml`; state managed by the program is kept here.
//! For now the only purpose is: did RuSteam create the debug flag file? If it
//! didn't, RuSteam never deletes that file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{strip_bom, write_atomic};
use crate::error::ConfigError;

pub const STATE_FILE: &str = "state.toml";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Full path of the debug flag file created by RuSteam.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owned_debug_flag: Option<PathBuf>,
    /// Has the "Start with Windows" question been asked once already?
    pub autostart_asked: bool,
}

impl State {
    /// The `state.toml` in the same folder as `config.toml`.
    pub fn path_next_to(config_path: &Path) -> PathBuf {
        config_path.with_file_name(STATE_FILE)
    }

    /// Returns the default state if the file doesn't exist (does not create the file).
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(strip_bom(&text)).map_err(|source| ConfigError::Parse {
                path: path.to_path_buf(),
                source: Box::new(source),
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(ConfigError::io(path, e)),
        }
    }

    /// Like [`State::load`], but a corrupt file is moved aside to `state.toml.bak` and the
    /// default state is returned, so a later save cannot silently overwrite the only copy.
    pub fn load_or_recover(path: &Path) -> Self {
        match Self::load(path) {
            Ok(state) => state,
            Err(e) => {
                let mut bak = path.as_os_str().to_owned();
                bak.push(".bak");
                tracing::warn!(error = %e, "state.toml is unreadable; keeping a .bak copy and starting fresh");
                let _ = fs::rename(path, PathBuf::from(bak));
                Self::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        write_atomic(path, &toml::to_string_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_default_without_creating_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        assert_eq!(State::load(&path).unwrap(), State::default());
        assert!(!path.exists());
    }

    #[test]
    fn save_then_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        let state = State {
            owned_debug_flag: Some(PathBuf::from(r"C:\Steam\.cef-enable-remote-debugging")),
            autostart_asked: true,
        };
        state.save(&path).unwrap();
        assert_eq!(State::load(&path).unwrap(), state);
    }

    #[test]
    fn sits_next_to_config() {
        let p = State::path_next_to(Path::new("a/b/config.toml"));
        assert_eq!(p, Path::new("a/b").join(STATE_FILE));
    }

    #[test]
    fn corrupt_state_is_moved_to_bak_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        std::fs::write(&path, "owned_debug_flag = [").unwrap();
        assert!(State::load(&path).is_err());
        assert_eq!(State::load_or_recover(&path), State::default());
        assert!(!path.exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("state.toml.bak")).unwrap(),
            "owned_debug_flag = ["
        );
    }
}
