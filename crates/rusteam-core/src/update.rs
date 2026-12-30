//! Upgrade-only update check.
//!
//! Rules: nothing is downloaded without a click; installing needs a signed release (see
//! `crate::updater`), otherwise only the release page is opened. Only a strictly newer, stable release is offered, and every link is built here from
//! parsed version numbers, never taken from the page or the API answer.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::net::{self, NetError};

const REPO: &str = "https://github.com/RuSteamDev/RuSteam";
const API_URL: &str = "https://api.github.com/repos/RuSteamDev/RuSteam/releases/latest";
const MAX_API_BYTES: usize = 512 * 1024;

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("network: {0}")]
    Net(#[from] NetError),
    #[error("the release answer could not be read")]
    BadRelease,
}

/// A newer release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub release_url: String,
    pub diff_url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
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
    Some(UpdateInfo {
        release_url: format!("{REPO}/releases/tag/v{version}"),
        diff_url: format!("{REPO}/compare/v{local}...v{version}"),
        version,
    })
}

/// Asks GitHub for the latest release. `Ok(None)` means "up to date".
pub fn check(local: &str) -> Result<Option<UpdateInfo>, UpdateError> {
    let body = net::get_limited(&net::agent(), API_URL, None, MAX_API_BYTES)?;
    let release: Release = serde_json::from_slice(&body).map_err(|_| UpdateError::BadRelease)?;
    Ok(select(release, local))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, draft: bool, prerelease: bool) -> Release {
        Release {
            tag_name: tag.to_string(),
            draft,
            prerelease,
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
    fn select_offers_stable_upgrades_only() {
        let info = select(release("v0.1.4", false, false), "0.1.3").unwrap();
        assert_eq!(info.version, "0.1.4");
        assert_eq!(info.release_url, format!("{REPO}/releases/tag/v0.1.4"));
        assert_eq!(info.diff_url, format!("{REPO}/compare/v0.1.3...v0.1.4"));

        assert!(select(release("v0.1.4", true, false), "0.1.3").is_none());
        assert!(select(release("v0.1.4", false, true), "0.1.3").is_none());
        assert!(select(release("v0.1.3", false, false), "0.1.3").is_none());
        assert!(select(release("v0.1.2", false, false), "0.1.3").is_none());
    }
}
