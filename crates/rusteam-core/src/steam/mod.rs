//! Locating and validating the Steam installation.
//!
//! Order: `steam_path` from `config.toml` (if given) → Windows registry →
//! default Program Files paths. If a manually given path is invalid we don't
//! silently look elsewhere; we show the error to the user.

pub mod flag;
pub mod manifest;
pub mod restart;

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::error::SteamError;

pub const STEAM_EXE: &str = "steam.exe";

/// File the version is read from (relative to the Steam directory).
const CLIENT_MANIFEST: [&str; 2] = ["package", "steam_client_win64.manifest"];

/// A validated Steam installation directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamInstall {
    root: PathBuf,
}

impl SteamInstall {
    /// Validates the path: it must be absolute, contain no `..`, be a directory and contain `steam.exe`.
    pub fn from_root(path: &Path) -> Result<Self, SteamError> {
        let invalid = |reason| SteamError::InvalidRoot {
            path: path.to_path_buf(),
            reason,
        };

        if !path.is_absolute() {
            return Err(invalid("path must be absolute"));
        }
        if path.components().any(|c| c == Component::ParentDir) {
            return Err(invalid("path must not contain '..'"));
        }
        if !path.is_dir() {
            return Err(invalid("directory not found"));
        }
        if !path.join(STEAM_EXE).is_file() {
            return Err(invalid("steam.exe not found in directory"));
        }
        Ok(Self {
            root: path.components().collect(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn exe(&self) -> PathBuf {
        self.root.join(STEAM_EXE)
    }

    pub fn debug_flag_path(&self) -> PathBuf {
        self.root.join(rusteam_injector::DEBUG_FLAG_FILE)
    }

    pub fn client_manifest_path(&self) -> PathBuf {
        CLIENT_MANIFEST
            .iter()
            .fold(self.root.clone(), |p, part| p.join(part))
    }

    /// Steam client version (`version` in the manifest). Matches the running Steam's `-buildid` value.
    pub fn client_version(&self) -> Result<u64, SteamError> {
        let path = self.client_manifest_path();
        let text = fs::read_to_string(&path).map_err(|e| SteamError::io(&path, e))?;
        manifest::parse_version(&text).ok_or(SteamError::Manifest {
            path,
            reason: "version field not found",
        })
    }
}

/// Finds Steam: `override_path` first, then the registry and default paths.
pub fn detect(override_path: Option<&Path>) -> Result<SteamInstall, SteamError> {
    detect_from(override_path, candidate_roots())
}

pub fn detect_from(
    override_path: Option<&Path>,
    candidates: impl IntoIterator<Item = PathBuf>,
) -> Result<SteamInstall, SteamError> {
    if let Some(path) = override_path {
        return SteamInstall::from_root(path);
    }

    let mut tried = Vec::new();
    for candidate in candidates {
        if tried.contains(&candidate) {
            continue;
        }
        if let Ok(install) = SteamInstall::from_root(&candidate) {
            return Ok(install);
        }
        tried.push(candidate);
    }
    Err(SteamError::NotFound { tried })
}

/// Candidate directories from the registry and default paths (in priority order).
pub fn candidate_roots() -> Vec<PathBuf> {
    let mut roots = registry_roots();
    roots.extend(default_roots());
    roots
}

#[cfg(windows)]
fn registry_roots() -> Vec<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let lookups = [
        (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Valve\Steam",
            "InstallPath",
        ),
    ];

    lookups
        .into_iter()
        .filter_map(|(hive, key, value)| {
            let text: String = RegKey::predef(hive)
                .open_subkey(key)
                .ok()?
                .get_value(value)
                .ok()?;
            // The registry stores it in the form "c:/program files (x86)/steam".
            Some(Path::new(&text.replace('/', "\\")).components().collect())
        })
        .collect()
}

#[cfg(not(windows))]
fn registry_roots() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(windows)]
fn default_roots() -> Vec<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|base| PathBuf::from(base).join("Steam"))
        .chain([PathBuf::from(r"C:\Program Files (x86)\Steam")])
        .collect()
}

#[cfg(not(windows))]
fn default_roots() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub const MANIFEST: &str = "\"win64\"\n{\n\t\"version\"\t\t\"1794536281\"\n}\n";

    /// Sets up a fake Steam directory containing `steam.exe` and the version manifest.
    /// Returns: the temp folder (deleted on drop), the installation and the `state.toml` path.
    pub fn fake_steam() -> (tempfile::TempDir, SteamInstall, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        fs::create_dir_all(root.join("package")).unwrap();
        fs::write(root.join(STEAM_EXE), b"").unwrap();
        fs::write(root.join("package").join(CLIENT_MANIFEST[1]), MANIFEST).unwrap();

        let steam = SteamInstall::from_root(&root).unwrap();
        let state = dir.path().join("config").join(crate::state::STATE_FILE);
        (dir, steam, state)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::fake_steam;
    use super::*;

    #[test]
    fn accepts_valid_root() {
        let (_dir, steam, _) = fake_steam();
        assert!(steam.exe().is_file());
        assert_eq!(steam.client_version().unwrap(), 1794536281);
    }

    #[test]
    fn rejects_relative_path() {
        let err = SteamInstall::from_root(Path::new("Steam")).unwrap_err();
        assert!(matches!(err, SteamError::InvalidRoot { .. }));
    }

    #[test]
    fn rejects_parent_dir_components() {
        let (_dir, steam, _) = fake_steam();
        let sneaky = steam.root().join("..").join("Steam");
        let err = SteamInstall::from_root(&sneaky).unwrap_err();
        assert!(matches!(
            err,
            SteamError::InvalidRoot { reason, .. } if reason.contains("..")
        ));
    }

    #[test]
    fn rejects_directory_without_steam_exe() {
        let dir = tempfile::tempdir().unwrap();
        let err = SteamInstall::from_root(dir.path()).unwrap_err();
        assert!(matches!(
            err,
            SteamError::InvalidRoot { reason, .. } if reason.contains("steam.exe")
        ));
    }

    #[test]
    fn rejects_file_instead_of_directory() {
        let (_dir, steam, _) = fake_steam();
        let err = SteamInstall::from_root(&steam.exe()).unwrap_err();
        assert!(matches!(err, SteamError::InvalidRoot { .. }));
    }

    #[test]
    fn invalid_override_is_an_error_even_if_candidates_are_valid() {
        let (dir, steam, _) = fake_steam();
        let bad = dir.path().join("missing");
        let err = detect_from(Some(&bad), [steam.root().to_path_buf()]).unwrap_err();
        assert!(matches!(err, SteamError::InvalidRoot { .. }));
    }

    #[test]
    fn valid_override_wins_over_candidates() {
        let (_dir, steam, _) = fake_steam();
        let found = detect_from(Some(steam.root()), []).unwrap();
        assert_eq!(found, steam);
    }

    #[test]
    fn first_valid_candidate_is_used() {
        let (dir, steam, _) = fake_steam();
        let bad = dir.path().join("missing");
        let found = detect_from(None, [bad, steam.root().to_path_buf()]).unwrap();
        assert_eq!(found, steam);
    }

    #[test]
    fn no_candidates_is_not_found_with_tried_list() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let err = detect_from(None, [a.clone(), a.clone()]).unwrap_err();
        match err {
            SteamError::NotFound { tried } => assert_eq!(tried, vec![a]),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn missing_manifest_is_io_error() {
        let (_dir, steam, _) = fake_steam();
        fs::remove_file(steam.client_manifest_path()).unwrap();
        assert!(matches!(steam.client_version(), Err(SteamError::Io { .. })));
    }

    #[test]
    fn manifest_without_version_is_manifest_error() {
        let (_dir, steam, _) = fake_steam();
        fs::write(steam.client_manifest_path(), "\"win64\"\n{\n}\n").unwrap();
        assert!(matches!(
            steam.client_version(),
            Err(SteamError::Manifest { .. })
        ));
    }
}
