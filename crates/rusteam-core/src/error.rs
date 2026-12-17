use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Errors that can occur while finding and loading themes.
#[derive(Debug, Error)]
pub enum ThemeError {
    #[error("invalid theme name '{name}': {reason}")]
    InvalidName { name: String, reason: &'static str },

    #[error("theme not found: '{name}' (searched in: {dir})")]
    NotFound { name: String, dir: PathBuf },

    #[error("invalid theme.toml ({path}): {source}")]
    Manifest {
        path: PathBuf,
        #[source]
        source: Box<toml::de::Error>,
    },

    #[error("invalid theme file '{file}': {reason}")]
    InvalidFile { file: String, reason: &'static str },

    #[error("theme CSS is too large ({size} bytes, at most {max})")]
    TooLarge { size: u64, max: usize },

    #[error("file operation failed ({path}): {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl ThemeError {
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Errors that can occur while reading/writing the config.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not determine the config directory (the operating system's user directory was not found)")]
    NoConfigDir,

    #[error("file operation failed ({path}): {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not read the config file ({path}): {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: Box<toml::de::Error>,
    },

    #[error("could not serialize the config: {0}")]
    Serialize(#[from] toml::ser::Error),
}

/// Errors that can occur while detecting Steam and operating on the Steam directory.
#[derive(Debug, Error)]
pub enum SteamError {
    #[error("Steam not found; paths tried: {}", join_paths(.tried))]
    NotFound { tried: Vec<PathBuf> },

    #[error("invalid Steam directory ({path}): {reason}")]
    InvalidRoot { path: PathBuf, reason: &'static str },

    #[error("invalid Steam manifest file ({path}): {reason}")]
    Manifest { path: PathBuf, reason: &'static str },

    #[error("file operation failed ({path}): {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error(transparent)]
    State(#[from] ConfigError),

    #[error("a game is running (appid {0}); Steam was not restarted")]
    GameRunning(u32),

    #[error("Steam did not shut down (timed out); restart aborted")]
    RestartTimeout,
}

impl SteamError {
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

fn join_paths(paths: &[PathBuf]) -> String {
    if paths.is_empty() {
        return "(none)".to_string();
    }
    paths
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

impl ConfigError {
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}
