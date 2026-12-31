//! `config.toml` management.
//!
//! Missing fields in the file are filled in with defaults, so settings added in a newer
//! version do not break older config files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::error::ConfigError;

/// Name of the config file.
pub const CONFIG_FILE: &str = "config.toml";

/// Environment variable for overriding the config directory during development.
pub const CONFIG_DIR_ENV: &str = "RUSTEAM_CONFIG_DIR";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub injector: InjectorConfig,
    pub theme: ThemeConfig,
    pub performance: PerformanceConfig,
    pub compat: CompatConfig,
    pub ui: UiConfig,
    pub sgdb: SgdbConfig,
    pub backup: BackupConfig,
    pub launch: LaunchConfig,
    pub downloads: DownloadsConfig,
    pub freezer: FreezerConfig,
    pub shortcuts: ShortcutsConfig,
    pub updates: UpdatesConfig,
}

/// Keyboard shortcuts inside Steam, written like `Alt+R` (modifiers `Ctrl`, `Alt`, `Shift` plus one key).
/// An empty string turns that shortcut off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsConfig {
    pub enabled: bool,
    /// Opens or closes the RuSteam panel.
    pub panel: String,
    pub potato_mode: String,
    pub sleep_mode: String,
    /// Opens Game tools for the selected library game.
    pub game_tools: String,
}

impl Default for ShortcutsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            panel: "Alt+R".to_string(),
            potato_mode: "Alt+P".to_string(),
            sleep_mode: "Alt+S".to_string(),
            game_tools: "Alt+G".to_string(),
        }
    }
}

/// Update notifications. RuSteam never downloads anything without the user's consent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    /// Ask GitHub once at startup whether a newer release exists. Turn off to never check.
    pub check: bool,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self { check: true }
    }
}

/// Download manager settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadsConfig {
    /// Download only while the computer is idle (pause while it is in use).
    pub idle_only: bool,
    /// How many idle minutes before downloads resume.
    pub idle_minutes: u32,
}

impl Default for DownloadsConfig {
    fn default() -> Self {
        Self {
            idle_only: false,
            idle_minutes: 5,
        }
    }
}

/// Update freezer: (modded) games that are blocked from updating automatically.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FreezerConfig {
    pub apps: Vec<u32>,
}

/// Save backup settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupConfig {
    /// Folder backups are written to (e.g. `D:\Backups` or a OneDrive folder). Backups are disabled if empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    /// Automatically back up saves when a game exits.
    pub auto: bool,
    /// Number of backups to keep per game when `prune` is on.
    pub keep: u32,
    /// Remove old backups beyond `keep`. Off by default: nothing is ever removed.
    pub prune: bool,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            dir: None,
            auto: false,
            keep: 10,
            prune: false,
        }
    }
}

/// Optional flags RuSteam uses when it launches Steam (e.g. the restart during first-time setup).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchConfig {
    /// Disables GPU compositing in the Steam UI (`-cef-disable-gpu-compositing`).
    pub disable_gpu_compositing: bool,
}

impl LaunchConfig {
    /// Command-line arguments passed to Steam (only vetted flags).
    pub fn steam_args(&self) -> Vec<&'static str> {
        let mut args = Vec::new();
        if self.disable_gpu_compositing {
            args.push("-cef-disable-gpu-compositing");
        }
        args
    }
}

/// SteamGridDB settings. The API key is **secret**: it is never written to logs or debug output.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SgdbConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

impl std::fmt::Debug for SgdbConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SgdbConfig")
            .field("api_key", &self.api_key.as_ref().map(|_| "***"))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// Injects the RuSteam menu entry and panel into Steam.
    pub enabled: bool,
    /// Interface language code (see `SUPPORTED_LANGUAGES`).
    pub language: String,
    /// Hides the "What's New" shelf on the library home page.
    pub hide_whats_new: bool,
    /// Sends the game's name to howlongtobeat.com.
    pub show_hltb: bool,
    /// Sends the app ID and this PC's CPU, GPU and RAM to doesitrun.com.
    pub show_fps: bool,
}

/// Languages the Steam-side interface is translated into.
pub const SUPPORTED_LANGUAGES: &[&str] = &["en", "tr", "ru", "fr", "es", "pt"];
pub const DEFAULT_LANGUAGE: &str = "en";

impl UiConfig {
    /// The configured language, or English if the stored value is not a supported code.
    pub fn language_or_default(&self) -> &str {
        SUPPORTED_LANGUAGES
            .iter()
            .copied()
            .find(|code| *code == self.language)
            .unwrap_or(DEFAULT_LANGUAGE)
    }
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            language: DEFAULT_LANGUAGE.to_string(),
            hide_whats_new: false,
            show_hltb: false,
            show_fps: false,
        }
    }
}

/// What to do on untested Steam versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompatMode {
    /// Injection is stopped on an untested (or unreadable) version.
    #[default]
    Block,
    /// A warning is shown but injection continues.
    Warn,
    /// No version check is performed.
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CompatConfig {
    pub mode: CompatMode,
    /// Steam build numbers you have tested yourself, in addition to RuSteam's tested list.
    pub allowed_builds: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// `trace`, `debug`, `info`, `warn`, `error`. `RUST_LOG` overrides this.
    pub log_level: String,
    /// Manually specified Steam directory, used instead of auto-detection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steam_path: Option<PathBuf>,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            log_level: "info".to_string(),
            steam_path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InjectorConfig {
    /// If `false`, nothing is injected.
    pub enabled: bool,
    /// Steam CEF debug port.
    pub debug_port: u16,
}

impl Default for InjectorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            debug_port: rusteam_injector::DEFAULT_DEBUG_PORT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ThemeConfig {
    /// Name of the active color theme folder under `themes/`. If empty, Steam's colors are kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// Name of the active interface folder (`kind = "interface"`), independent of the colors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    /// Live-reload when a theme file changes.
    pub hot_reload: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceConfig {
    /// Makes the Steam UI as lightweight as possible.
    pub potato_mode: bool,
    /// Disables fade, blur, shadow and transition animations.
    pub disable_animations: bool,
    /// Prevents trailers on store pages from autoplaying.
    pub block_background_video: bool,
    /// Limits the Steam UI's memory while a game is running (disabled if anti-cheat is detected).
    pub sleep_mode: bool,
    /// Per-process working set cap (MB) for the Steam UI processes in sleep mode.
    pub sleep_cap_mb: u32,
    /// Frees memory while the Steam window is hidden (minimized to the tray).
    pub trim_when_hidden: bool,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            potato_mode: false,
            disable_animations: false,
            block_background_video: false,
            sleep_mode: false,
            sleep_cap_mb: 96,
            trim_when_hidden: false,
        }
    }
}

/// Portable mode: if `portable.flag` or `config.toml` exists next to `rusteam.exe`, settings,
/// themes and the log are kept in that folder (nothing is written to `%APPDATA%`).
pub fn portable_dir(exe_dir: &Path) -> Option<PathBuf> {
    (exe_dir.join(PORTABLE_FLAG).is_file() || exe_dir.join(CONFIG_FILE).is_file())
        .then(|| exe_dir.to_path_buf())
}

pub const PORTABLE_FLAG: &str = "portable.flag";

impl Config {
    /// Default location of the config file.
    ///
    /// If `RUSTEAM_CONFIG_DIR` is set, that folder is used; otherwise the operating system's
    /// per-user config directory (`%APPDATA%` on Windows).
    pub fn default_path() -> Result<PathBuf, ConfigError> {
        if let Some(dir) = std::env::var_os(CONFIG_DIR_ENV) {
            return Ok(PathBuf::from(dir).join(CONFIG_FILE));
        }
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|exe| portable_dir(exe.parent()?))
        {
            return Ok(dir.join(CONFIG_FILE));
        }
        let dirs =
            ProjectDirs::from("dev", "rusteam", "RuSteam").ok_or(ConfigError::NoConfigDir)?;
        Ok(dirs.config_dir().join(CONFIG_FILE))
    }

    /// Reads the file. If it does not exist, writes the defaults and returns them.
    pub fn load_or_create(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(strip_bom(&text)).map_err(|source| ConfigError::Parse {
                path: path.to_path_buf(),
                source: Box::new(source),
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let config = Config::default();
                config.save(path)?;
                info!(path = %path.display(), "default config created");
                Ok(config)
            }
            Err(e) => Err(ConfigError::io(path, e)),
        }
    }

    /// Writes to the file. Writes to a temporary file first and then renames it, so an
    /// interrupted write does not corrupt the existing config.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        write_atomic(path, &toml::to_string_pretty(self)?)
    }
}

/// Removes a leading UTF-8 byte order mark (Notepad on Windows may add one when a user edits the file).
pub(crate) fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Creates the parent folder and writes the contents via a temporary file.
///
/// The data is flushed to disk before the rename, and the temporary file is removed if the
/// rename fails (e.g. the target is locked), so no stray `.tmp` files accumulate.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<(), ConfigError> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| ConfigError::io(parent, e))?;
    }
    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(".tmp");
    let tmp = PathBuf::from(tmp_name);
    let written = fs::File::create(&tmp).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(ConfigError::io(&tmp, e));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(ConfigError::io(path, e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_mode_is_detected_by_flag_or_existing_config() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(portable_dir(tmp.path()), None);
        fs::write(tmp.path().join(PORTABLE_FLAG), "").unwrap();
        assert_eq!(portable_dir(tmp.path()), Some(tmp.path().to_path_buf()));
        fs::remove_file(tmp.path().join(PORTABLE_FLAG)).unwrap();
        fs::write(tmp.path().join(CONFIG_FILE), "").unwrap();
        assert_eq!(portable_dir(tmp.path()), Some(tmp.path().to_path_buf()));
    }

    #[test]
    fn default_roundtrip() {
        let config = Config::default();
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(config, back);
    }

    #[test]
    fn partial_file_fills_defaults() {
        let config: Config = toml::from_str("[performance]\npotato_mode = true\n").unwrap();
        assert!(config.performance.potato_mode);
        assert!(!config.performance.sleep_mode);
        assert_eq!(config.general, GeneralConfig::default());
        assert!(config.injector.enabled);
    }

    #[test]
    fn load_or_create_writes_default_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join(CONFIG_FILE);

        let created = Config::load_or_create(&path).unwrap();
        assert!(path.exists());
        assert_eq!(created, Config::default());

        let loaded = Config::load_or_create(&path).unwrap();
        assert_eq!(created, loaded);
    }

    #[test]
    fn save_then_load_keeps_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);

        let mut config = Config::default();
        config.theme.active = Some("amoled".to_string());
        config.performance.disable_animations = true;
        config.save(&path).unwrap();

        assert_eq!(Config::load_or_create(&path).unwrap(), config);
    }

    #[test]
    fn invalid_toml_is_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "this = [ is not valid toml").unwrap();

        assert!(matches!(
            Config::load_or_create(&path),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn utf8_bom_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "\u{feff}[performance]\npotato_mode = true\n").unwrap();
        assert!(
            Config::load_or_create(&path)
                .unwrap()
                .performance
                .potato_mode
        );
    }

    #[test]
    fn corrupt_file_is_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "potato_mode = [oops").unwrap();
        assert!(Config::load_or_create(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "potato_mode = [oops");
    }

    #[test]
    fn write_atomic_replaces_existing_file_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dir with spaces").join(CONFIG_FILE);
        write_atomic(&path, "a = 1\n").unwrap();
        write_atomic(&path, "a = 2\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a = 2\n");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn failed_rename_removes_the_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        // A directory in the target's place makes the rename fail.
        let path = dir.path().join(CONFIG_FILE);
        fs::create_dir(&path).unwrap();
        assert!(write_atomic(&path, "a = 1\n").is_err());
        assert!(!dir.path().join("config.toml.tmp").exists());
    }
}
