//! Custom artwork for game images (cover, hero, logo, icon).
//!
//! We don't write any files ourselves: Steam's own UI API
//! (`SteamClient.Apps.SetCustomArtworkForApp` / `ClearCustomArtworkForApp`) is called.
//! Steam saves the image to its own folder and updates the UI without a restart;
//! it can be reverted with `ClearCustomArtworkForApp`.

use std::net::{Ipv4Addr, SocketAddr};
use std::str::FromStr;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

use crate::cdp::{list_targets_at, Session, Target};
use crate::error::CdpError;

/// Maximum image size.
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// Title of Steam's UI context (the page that hosts the whole `SteamClient` API).
const UI_CONTEXT_TITLE: &str = "SharedJSContext";

/// Image kinds that can be replaced. The numeric values are Steam's `eAssetType` values.
///
/// Icon (4 and above) is deliberately absent: in this Steam version `SetCustomArtworkForApp`
/// rejects those values with `{result: 2}` (see `docs/findings.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    /// Vertical cover (600×900).
    Portrait = 0,
    /// Wide top banner (hero).
    Hero = 1,
    /// Game logo (transparent PNG).
    Logo = 2,
    /// Horizontal cover (460×215 / 920×430).
    Landscape = 3,
}

impl AssetKind {
    pub const ALL: [(&'static str, AssetKind); 4] = [
        ("portrait", AssetKind::Portrait),
        ("hero", AssetKind::Hero),
        ("logo", AssetKind::Logo),
        ("landscape", AssetKind::Landscape),
    ];
}

impl FromStr for AssetKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(s))
            .map(|(_, kind)| *kind)
            .ok_or_else(|| {
                let names: Vec<_> = Self::ALL.iter().map(|(n, _)| *n).collect();
                format!("unknown kind '{s}'; valid kinds: {}", names.join(", "))
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

/// Looks at the content's signature (magic bytes), not the file extension.
pub fn detect_format(bytes: &[u8]) -> Result<ImageFormat, CdpError> {
    if bytes.is_empty() {
        return Err(CdpError::InvalidImage("file is empty"));
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(CdpError::InvalidImage("file is too large (16 MiB maximum)"));
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Ok(ImageFormat::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Ok(ImageFormat::Jpeg)
    } else {
        Err(CdpError::InvalidImage("only PNG and JPEG are supported"))
    }
}

/// JS expression that sets the custom artwork (returns a `Promise`).
/// `app_id` is a number and `data` is base64, so no other text leaks into the script.
pub fn set_script(app_id: u32, kind: AssetKind, bytes: &[u8]) -> Result<String, CdpError> {
    let format = detect_format(bytes)?;
    let data = STANDARD.encode(bytes);
    Ok(format!(
        "(async () => {{ \
           const api = typeof SteamClient !== 'undefined' && SteamClient.Apps; \
           if (!api || typeof api.SetCustomArtworkForApp !== 'function') \
             throw new Error('SetCustomArtworkForApp is not available in this Steam version'); \
           try {{ await api.SetCustomArtworkForApp({app_id}, \"{data}\", \"{}\", {}); }} \
           catch (e) {{ throw new Error((e && e.message) || ('Steam rejected it: ' + JSON.stringify(e))); }} \
           return true; \
         }})()",
        format.extension(),
        kind as u8
    ))
}

/// JS expression that removes the custom artwork (reverts to Steam's default image).
pub fn clear_script(app_id: u32, kind: AssetKind) -> String {
    format!(
        "(async () => {{ \
           const api = typeof SteamClient !== 'undefined' && SteamClient.Apps; \
           if (!api || typeof api.ClearCustomArtworkForApp !== 'function') \
             throw new Error('ClearCustomArtworkForApp is not available in this Steam version'); \
           try {{ await api.ClearCustomArtworkForApp({app_id}, {}); }} \
           catch (e) {{ throw new Error((e && e.message) || ('Steam rejected it: ' + JSON.stringify(e))); }} \
           return true; \
         }})()",
        kind as u8
    )
}

fn find_ui_target(targets: &[Target]) -> Option<&Target> {
    find_titled(targets, UI_CONTEXT_TITLE)
}

fn find_titled<'a>(targets: &'a [Target], title: &str) -> Option<&'a Target> {
    targets.iter().find(|t| t.is_page() && t.title == title)
}

/// Title of the main Steam window.
const MAIN_WINDOW_TITLE: &str = "Steam";

/// Is the main Steam window hidden (minimized / in the tray)? Returns an error if there is no window.
pub async fn main_window_hidden(port: u16) -> Result<bool, CdpError> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let targets = list_targets_at(addr).await?;
    let target =
        find_titled(&targets, MAIN_WINDOW_TITLE).ok_or(CdpError::NoTarget(MAIN_WINDOW_TITLE))?;
    let url = target
        .debugger_url(port)
        .ok_or_else(|| CdpError::InvalidWsUrl(target.title.clone()))?;
    let mut session = Session::connect(url, port).await?;
    let value = session
        .evaluate("document.visibilityState === 'hidden'")
        .await?;
    Ok(value.as_bool().unwrap_or(false))
}

/// Runs `script` in Steam's main JS context and waits for it to finish.
pub async fn run_in_steam_ui(port: u16, script: &str) -> Result<(), CdpError> {
    run_in_steam_ui_at(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), script).await
}

async fn run_in_steam_ui_at(addr: SocketAddr, script: &str) -> Result<(), CdpError> {
    let mut session = connect_ui_context(addr).await?;
    session.evaluate_awaited(script).await?;
    Ok(())
}

/// Runs `script` in Steam's main JS context and returns its result (awaiting it if it is a Promise).
pub async fn eval_in_steam_ui(port: u16, script: &str) -> Result<serde_json::Value, CdpError> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut session = connect_ui_context(addr).await?;
    session.evaluate_awaited(script).await
}

/// Opens a session to Steam's main JS context (`SharedJSContext`).
pub(crate) async fn connect_ui_context(addr: SocketAddr) -> Result<Session, CdpError> {
    let port = addr.port();
    let targets = list_targets_at(addr).await?;
    let target = find_ui_target(&targets).ok_or(CdpError::NoTarget(UI_CONTEXT_TITLE))?;
    let url = target
        .debugger_url(port)
        .ok_or_else(|| CdpError::InvalidWsUrl(target.title.clone()))?;
    Session::connect(url, port).await
}

/// Signals "critical memory pressure" to Chromium so caches are flushed (reversible, harmless).
pub async fn release_memory(port: u16) -> Result<(), CdpError> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut session = connect_ui_context(addr).await?;
    session
        .call(
            "Memory.simulatePressureNotification",
            serde_json::json!({ "level": "critical" }),
        )
        .await?;
    Ok(())
}

pub async fn set_artwork(
    port: u16,
    app_id: u32,
    kind: AssetKind,
    bytes: &[u8],
) -> Result<(), CdpError> {
    run_in_steam_ui(port, &set_script(app_id, kind, bytes)?).await
}

pub async fn clear_artwork(port: u16, app_id: u32, kind: AssetKind) -> Result<(), CdpError> {
    run_in_steam_ui(port, &clear_script(app_id, kind)).await
}

/// The Steam app id shown in the main window right now, read from the page targets' URLs.
///
/// Steam keeps exactly one content view alive for the active tab: the library shows a tracking
/// target whose URL ends in `/library/app/<id>`, the store shows `https://store.steampowered.com/app/<id>/...`.
/// This is far more reliable than guessing from the artwork on screen. `None` on any other page.
pub async fn current_app_id(port: u16) -> Result<Option<u32>, CdpError> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let targets = list_targets_at(addr).await?;
    Ok(targets
        .iter()
        .filter(|t| t.is_page())
        .find_map(|t| app_id_from_url(&t.url)))
}

/// Extracts an app id from a library tracking URL or a store app URL.
pub fn app_id_from_url(url: &str) -> Option<u32> {
    const MARKERS: [&str; 2] = ["/library/app/", "store.steampowered.com/app/"];
    let (start, marker) = MARKERS.iter().find_map(|m| url.find(m).map(|i| (i, *m)))?;
    let rest = &url[start + marker.len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u32>().ok().filter(|id| *id > 0)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::fake_steam;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0];
    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0];

    #[test]
    fn extracts_app_ids_from_view_urls() {
        let tracking =
            "data:text/html,%3Cbody%3E%3C%2Fbody%3E%3C!--tracking:1m1xgm:/library/app/264710--%3E";
        assert_eq!(app_id_from_url(tracking), Some(264_710));
        assert_eq!(
            app_id_from_url("https://store.steampowered.com/app/413150/Stardew_Valley/"),
            Some(413_150)
        );
        assert_eq!(app_id_from_url("https://store.steampowered.com/"), None);
        assert_eq!(
            app_id_from_url("data:text/html,<!--tracking:x:/library/home-->"),
            None
        );
        assert_eq!(app_id_from_url("x/library/app/99999999999"), None);
        assert_eq!(app_id_from_url("x/library/app/"), None);
    }

    #[test]
    fn parses_kinds_case_insensitively() {
        assert_eq!("hero".parse::<AssetKind>().unwrap(), AssetKind::Hero);
        assert_eq!("LOGO".parse::<AssetKind>().unwrap(), AssetKind::Logo);
        let err = "banner".parse::<AssetKind>().unwrap_err();
        assert!(err.contains("portrait") && err.contains("landscape"));
    }

    #[test]
    fn detects_format_from_content_not_extension() {
        assert_eq!(detect_format(PNG).unwrap(), ImageFormat::Png);
        assert_eq!(detect_format(JPEG).unwrap(), ImageFormat::Jpeg);
        for bad in [&b""[..], b"GIF89a....", b"<svg></svg>", b"MZ\x90\x00"] {
            assert!(matches!(detect_format(bad), Err(CdpError::InvalidImage(_))));
        }
    }

    #[test]
    fn rejects_oversized_images() {
        let mut big = PNG.to_vec();
        big.resize(MAX_IMAGE_BYTES + 1, 0);
        assert!(matches!(
            detect_format(&big),
            Err(CdpError::InvalidImage(_))
        ));
    }

    #[test]
    fn set_script_embeds_only_number_kind_and_base64() {
        let script = set_script(413150, AssetKind::Hero, PNG).unwrap();
        assert!(script.contains("SetCustomArtworkForApp(413150, \""));
        assert!(script.contains("\"png\", 1)"));
        let b64 = STANDARD.encode(PNG);
        assert!(script.contains(&b64));
        // For JPEG the extension is jpg.
        let script = set_script(7, AssetKind::Logo, JPEG).unwrap();
        assert!(script.contains("\"jpg\", 2)"));
    }

    #[test]
    fn set_script_rejects_non_images() {
        assert!(set_script(1, AssetKind::Logo, b"not an image").is_err());
    }

    #[test]
    fn clear_script_targets_the_given_asset() {
        let script = clear_script(413150, AssetKind::Portrait);
        assert!(script.contains("ClearCustomArtworkForApp(413150, 0)"));
    }

    #[test]
    fn asset_numbers_match_steams_asset_types() {
        assert_eq!(AssetKind::Portrait as u8, 0);
        assert_eq!(AssetKind::Hero as u8, 1);
        assert_eq!(AssetKind::Logo as u8, 2);
        assert_eq!(AssetKind::Landscape as u8, 3);
    }

    #[tokio::test]
    async fn fails_clearly_when_ui_context_is_missing() {
        // The fake Steam has no "SharedJSContext" target.
        let (addr, _rx) = fake_steam().await;
        let err = run_in_steam_ui_at(addr, "1").await.unwrap_err();
        assert!(matches!(err, CdpError::NoTarget(_)));
    }
}
