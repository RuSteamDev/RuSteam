//! Upgrade-only update check and verified download.
//!
//! Rules: nothing is downloaded until the user presses Update; only a strictly newer, stable release
//! is ever offered (no downgrades, no pre-releases); every URL comes from the GitHub API or is
//! built here from parsed version numbers, never from the page; the installer is launched only after its
//! SHA-256 matches `SHA256SUMS.txt` and Windows reports a valid Authenticode signature from the
//! SignPath Foundation. The installer itself does the replacing, and it asks again.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::net::{self, NetError};

const REPO: &str = "https://github.com/RuSteamDev/RuSteam";
const API_URL: &str = "https://api.github.com/repos/RuSteamDev/RuSteam/releases/latest";
/// GitHub serves release assets from these hosts (with a redirect from `github.com`).
const HOSTS: &[&str] = &["github.com", "githubusercontent.com"];
const SIGNER: &str = "SignPath Foundation";
const MAX_API_BYTES: usize = 512 * 1024;
const MAX_SUMS_BYTES: usize = 64 * 1024;
const MAX_SETUP_BYTES: usize = 200 * 1024 * 1024;
const MAX_HOPS: usize = 5;

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("no update is available")]
    NoUpdate,
    #[error("network: {0}")]
    Net(#[from] NetError),
    #[error("redirected somewhere that is not allowed: {0}")]
    BadRedirect(String),
    #[error("the release answer could not be read")]
    BadRelease,
    #[error("the downloaded file does not match SHA256SUMS.txt")]
    ChecksumMismatch,
    #[error("SHA256SUMS.txt has no entry for {0}")]
    MissingChecksum(String),
    #[error("the installer is not signed by the {SIGNER}")]
    BadSignature,
    #[error("could not run: {0}")]
    Io(#[from] std::io::Error),
}

/// A newer release. The asset URLs are not exposed to the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub release_url: String,
    pub diff_url: String,
    #[serde(skip)]
    setup_name: String,
    #[serde(skip)]
    setup_url: String,
    #[serde(skip)]
    sums_url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// `v0.1.4` or `0.1.4` as numbers. Anything else (pre-release suffixes, extra parts) is `None`.
pub fn parse_version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut out = [0u64; 3];
    for slot in &mut out {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Strictly newer only: an equal or older remote version is never an update.
pub fn is_upgrade(remote: &str, local: &str) -> bool {
    matches!((parse_version(remote), parse_version(local)), (Some(r), Some(l)) if r > l)
}

fn version_string(v: [u64; 3]) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

fn select(release: Release, local: &str) -> Option<UpdateInfo> {
    if release.draft || release.prerelease || !is_upgrade(&release.tag_name, local) {
        return None;
    }
    let version = version_string(parse_version(&release.tag_name)?);
    let setup_name = format!("RuSteam-{version}-setup.exe");
    let url_of = |name: &str| {
        release
            .assets
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.browser_download_url.clone())
    };
    Some(UpdateInfo {
        release_url: format!("{REPO}/releases/tag/v{version}"),
        diff_url: format!("{REPO}/compare/v{local}...v{version}"),
        setup_url: url_of(&setup_name)?,
        sums_url: url_of("SHA256SUMS.txt")?,
        setup_name,
        version,
    })
}

/// Asks GitHub for the latest release. `Ok(None)` means "up to date" (or the release is not complete yet).
pub fn check(local: &str) -> Result<Option<UpdateInfo>, UpdateError> {
    let body = net::get_limited(&net::agent(), API_URL, None, MAX_API_BYTES)?;
    let release: Release = serde_json::from_slice(&body).map_err(|_| UpdateError::BadRelease)?;
    Ok(select(release, local))
}

/// GET that follows a few redirects, re-checking the host allow-list on every hop.
fn download(url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdateError> {
    let agent = net::agent();
    let mut url = url.to_string();
    for _ in 0..=MAX_HOPS {
        if !net::url_allowed(&url, HOSTS) {
            return Err(UpdateError::BadRedirect(url));
        }
        let response = match agent.get(&url).call() {
            Ok(response) => response,
            Err(ureq::Error::Status(status, _)) => return Err(NetError::Status { status }.into()),
            Err(e) => return Err(NetError::Transport(e.to_string()).into()),
        };
        if (300..400).contains(&response.status()) {
            url = response
                .header("Location")
                .ok_or(NetError::Status {
                    status: response.status(),
                })?
                .to_string();
            continue;
        }
        let mut body = Vec::new();
        std::io::Read::read_to_end(
            &mut std::io::Read::take(response.into_reader(), max_bytes as u64 + 1),
            &mut body,
        )
        .map_err(NetError::Read)?;
        if body.len() > max_bytes {
            return Err(NetError::TooLarge { max: max_bytes }.into());
        }
        return Ok(body);
    }
    Err(UpdateError::BadRedirect(url))
}

/// The SHA-256 listed for `name` in a `sha256sum`-style file (`<hex>  <name>`).
fn listed_hash(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| hash.to_ascii_lowercase())
    })
}

fn verify_checksum(sums: &str, name: &str, data: &[u8]) -> Result<(), UpdateError> {
    let expected =
        listed_hash(sums, name).ok_or_else(|| UpdateError::MissingChecksum(name.to_string()))?;
    let actual: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual == expected {
        Ok(())
    } else {
        Err(UpdateError::ChecksumMismatch)
    }
}

/// Windows decides whether the signature is valid; we also require the SignPath Foundation as the signer.
/// The path travels in an environment variable so it can never be read as PowerShell code.
fn verify_signature(path: &Path) -> Result<(), UpdateError> {
    let script = format!(
        "$s = Get-AuthenticodeSignature -LiteralPath $env:RUSTEAM_VERIFY; \
         if ($s.Status -eq 'Valid' -and $s.SignerCertificate.Subject -like '*{SIGNER}*') {{ exit 0 }} else {{ exit 1 }}"
    );
    let status = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env("RUSTEAM_VERIFY", path)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(UpdateError::BadSignature)
    }
}

/// Downloads the installer into `dir`, verifies it and returns its path. Nothing is launched here.
pub fn download_verified(
    info: &UpdateInfo,
    local: &str,
    dir: &Path,
) -> Result<PathBuf, UpdateError> {
    if !is_upgrade(&info.version, local) {
        return Err(UpdateError::NoUpdate);
    }
    let sums = download(&info.sums_url, MAX_SUMS_BYTES)?;
    let sums = String::from_utf8_lossy(&sums);
    let setup = download(&info.setup_url, MAX_SETUP_BYTES)?;
    verify_checksum(&sums, &info.setup_name, &setup)?;

    std::fs::create_dir_all(dir)?;
    let path = dir.join(&info.setup_name);
    std::fs::write(&path, &setup)?;
    if let Err(e) = verify_signature(&path) {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, draft: bool, prerelease: bool, assets: &[&str]) -> Release {
        Release {
            tag_name: tag.to_string(),
            draft,
            prerelease,
            assets: assets
                .iter()
                .map(|n| Asset {
                    name: n.to_string(),
                    browser_download_url: format!("https://github.com/x/{n}"),
                })
                .collect(),
        }
    }

    #[test]
    fn versions_parse_strictly() {
        assert_eq!(parse_version("v0.1.4"), Some([0, 1, 4]));
        assert_eq!(parse_version("0.10.2"), Some([0, 10, 2]));
        for bad in [
            "",
            "v1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1.2.3-rc1",
            "1..3",
            "v-1.0.0",
        ] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_strictly_newer_versions_are_upgrades() {
        assert!(is_upgrade("v0.1.4", "0.1.3"));
        assert!(is_upgrade("v0.10.0", "0.9.9"));
        assert!(!is_upgrade("v0.1.3", "0.1.3"));
        assert!(!is_upgrade("v0.1.2", "0.1.3"));
        assert!(!is_upgrade("v0.0.9", "0.1.3"));
        assert!(!is_upgrade("garbage", "0.1.3"));
    }

    #[test]
    fn select_offers_complete_stable_upgrades_only() {
        let assets = ["RuSteam-0.1.4-setup.exe", "SHA256SUMS.txt"];
        let info = select(release("v0.1.4", false, false, &assets), "0.1.3").unwrap();
        assert_eq!(info.version, "0.1.4");
        assert_eq!(info.release_url, format!("{REPO}/releases/tag/v0.1.4"));
        assert_eq!(info.diff_url, format!("{REPO}/compare/v0.1.3...v0.1.4"));

        assert!(select(release("v0.1.4", true, false, &assets), "0.1.3").is_none());
        assert!(select(release("v0.1.4", false, true, &assets), "0.1.3").is_none());
        assert!(select(release("v0.1.3", false, false, &assets), "0.1.3").is_none());
        assert!(select(release("v0.1.2", false, false, &assets), "0.1.3").is_none());
        assert!(select(release("v0.1.4", false, false, &assets[..1]), "0.1.3").is_none());
    }

    #[test]
    fn checksum_is_matched_by_file_name() {
        let data = b"installer bytes";
        let hash: String = Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let sums = format!(
            "{}  other.zip\n{}  RuSteam-0.1.4-setup.exe\n",
            "0".repeat(64),
            hash.to_uppercase()
        );
        assert!(verify_checksum(&sums, "RuSteam-0.1.4-setup.exe", data).is_ok());
        assert!(matches!(
            verify_checksum(&sums, "RuSteam-0.1.4-setup.exe", b"tampered"),
            Err(UpdateError::ChecksumMismatch)
        ));
        assert!(matches!(
            verify_checksum(&sums, "missing.exe", data),
            Err(UpdateError::MissingChecksum(_))
        ));
    }

    #[test]
    fn downloads_never_leave_github() {
        assert!(!net::url_allowed("http://github.com/a", HOSTS));
        assert!(!net::url_allowed(
            "https://evil.example/githubusercontent.com",
            HOSTS
        ));
        assert!(net::url_allowed(
            "https://objects.githubusercontent.com/a",
            HOSTS
        ));
        assert!(net::url_allowed(
            "https://github.com/RuSteamDev/RuSteam/releases",
            HOSTS
        ));
        assert!(matches!(
            download("https://evil.example/x", 10),
            Err(UpdateError::BadRedirect(_))
        ));
    }

    #[test]
    fn a_downgrade_is_refused_before_any_download() {
        let info = UpdateInfo {
            version: "0.1.2".into(),
            release_url: String::new(),
            diff_url: String::new(),
            setup_name: "RuSteam-0.1.2-setup.exe".into(),
            setup_url: "https://github.com/x".into(),
            sums_url: "https://github.com/y".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            download_verified(&info, "0.1.3", dir.path()),
            Err(UpdateError::NoUpdate)
        ));
    }
}
