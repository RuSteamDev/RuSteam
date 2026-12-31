//! `state.toml`: lets RuSteam remember the changes it made itself.
//!
//! User settings live in `config.toml`; state managed by the program is kept here.
//! For now the only purpose is: did RuSteam create the debug flag file? If it
//! didn't, RuSteam never deletes that file.

use std::collections::BTreeMap;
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
    /// Has the one-time "RuSteam is active" callout in Steam been dismissed or used?
    pub onboarding_shown: bool,
    /// IDs of the series collections RuSteam created; no other collection is ever changed or deleted.
    pub series_collections: Vec<String>,
    /// File names of the save backups RuSteam created; only these are ever pruned.
    pub backups: std::collections::BTreeSet<String>,
    /// Steam's news popups setting before the panel first changed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub popups_before: Option<bool>,
    /// Launch flags the panel changed: app ID -> flag -> was it set before the first change.
    pub launch_flags_before: BTreeMap<String, BTreeMap<String, bool>>,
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

    /// Like [`State::load`], but a file with corrupt content is moved aside to `state.toml.bak`
    /// and the default state is returned, so a later save cannot silently overwrite the only copy.
    ///
    /// Other errors (file locked, access denied) are returned as they are: the content may be
    /// fine, and starting fresh would forget that RuSteam owns the debug flag file.
    pub fn load_or_recover(path: &Path) -> Result<Self, ConfigError> {
        let error = match Self::load(path) {
            Err(e) if is_corrupt(&e) => e,
            other => return other,
        };
        let mut bak = path.as_os_str().to_owned();
        bak.push(".bak");
        fs::rename(path, PathBuf::from(bak)).map_err(|e| ConfigError::io(path, e))?;
        tracing::warn!(%error, "state.toml is corrupt; keeping a .bak copy and starting fresh");
        Ok(Self::default())
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        write_atomic(path, &toml::to_string_pretty(self)?)
    }

    /// Load, change and save as one step, so concurrent writers cannot drop each other's entries.
    pub fn update(path: &Path, change: impl FnOnce(&mut Self)) -> Result<(), ConfigError> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = Self::load(path)?;
        change(&mut state);
        state.save(path)
    }
}

/// Is the content itself unusable (invalid TOML or not UTF-8), as opposed to the file being
/// temporarily unreadable?
fn is_corrupt(error: &ConfigError) -> bool {
    match error {
        ConfigError::Parse { .. } => true,
        ConfigError::Io { source, .. } => source.kind() == io::ErrorKind::InvalidData,
        _ => false,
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
            onboarding_shown: true,
            series_collections: vec!["uc-1".to_string()],
            ..State::default()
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
        assert_eq!(State::load_or_recover(&path).unwrap(), State::default());
        assert!(!path.exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("state.toml.bak")).unwrap(),
            "owned_debug_flag = ["
        );
    }

    #[test]
    fn state_that_is_not_utf8_is_moved_to_bak() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(State::load_or_recover(&path).unwrap(), State::default());
        assert!(dir.path().join("state.toml.bak").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn a_temporarily_locked_state_is_kept_in_place() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 4;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        let state = State {
            owned_debug_flag: Some(PathBuf::from("flag")),
            ..State::default()
        };
        state.save(&path).unwrap();
        // Like a virus scanner: nobody else can read the file, but it could still be renamed.
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_DELETE)
            .open(&path)
            .unwrap();
        assert!(State::load_or_recover(&path).is_err());
        drop(lock);
        assert_eq!(State::load(&path).unwrap(), state);
        assert!(!dir.path().join("state.toml.bak").exists());
    }
}
