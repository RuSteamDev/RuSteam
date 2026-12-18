//! SteamGridDB (https://www.steamgriddb.com) integration: searching for and downloading game artwork.
//!
//! Each user uses their own (free) API key; the key lives only in `config.toml` and is **never
//! sent** to the page in the Steam UI: Rust performs the search and the download.
//! The approach is inspired by the MIT-licensed `steam-easygrid` plugin (see `CREDITS.md`);
//! no code was copied. Because WebP images crash Steam on some setups, every downloaded image is
//! converted to PNG before being saved to the local artwork folder.

use std::io::Cursor;

use rusteam_injector::art::{AssetKind, MAX_IMAGE_BYTES};
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use crate::net::{self, NetError};

pub const API_BASE: &str = "https://www.steamgriddb.com/api/v2";
/// Host names images may be downloaded from.
pub const ALLOWED_HOSTS: &[&str] = &["steamgriddb.com"];
/// Maximum number of images sent to the UI in a search result.
pub const MAX_RESULTS: usize = 30;
/// Maximum size of an image to download (compressed).
pub const MAX_DOWNLOAD_BYTES: usize = 25 * 1024 * 1024;
/// Maximum side length of an image to convert (pixels).
const MAX_DIMENSION: u32 = 8192;
/// Maximum number of pixels of an image to convert (bounds decoder memory: 32 MP is ~128 MB as RGBA).
const MAX_PIXELS: u64 = 32 * 1000 * 1000;

#[derive(Debug, Error)]
pub enum SgdbError {
    #[error("SteamGridDB API key is not set")]
    NoKey,
    #[error("API key is invalid (SteamGridDB rejected it)")]
    Unauthorized,
    #[error("invalid key format")]
    BadKey,
    #[error("game not found on SteamGridDB")]
    GameNotFound,
    #[error("SteamGridDB is rate limiting requests; try again in a minute")]
    RateLimited,
    #[error(transparent)]
    Net(#[from] NetError),
    #[error("could not understand the SteamGridDB response: {0}")]
    BadResponse(&'static str),
    #[error("could not process image: {0}")]
    Image(String),
}

/// The key must contain only letters/digits and be a reasonable length (it is safely embedded in a header).
pub fn validate_key(key: &str) -> Result<(), SgdbError> {
    let ok = (16..=128).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then_some(()).ok_or(SgdbError::BadKey)
}

/// Image summary sent to the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Asset {
    pub id: u64,
    pub url: String,
    pub thumb: String,
    pub width: u32,
    pub height: u32,
    pub style: String,
    pub mime: String,
    pub score: i64,
}

pub struct Client {
    agent: ureq::Agent,
    key: String,
    base: String,
}

impl Client {
    pub fn new(key: &str) -> Result<Self, SgdbError> {
        validate_key(key)?;
        Ok(Self {
            agent: net::agent(),
            key: key.to_string(),
            base: API_BASE.to_string(),
        })
    }

    #[cfg(test)]
    fn with_base(mut self, base: &str) -> Self {
        self.base = base.to_string();
        self
    }

    fn get_json(&self, path: &str) -> Result<Value, SgdbError> {
        let url = format!("{}{path}", self.base);
        let body = match net::get_limited(&self.agent, &url, Some(&self.key), 2 * 1024 * 1024) {
            Ok(body) => body,
            Err(NetError::Status { status: 401 | 403 }) => return Err(SgdbError::Unauthorized),
            Err(NetError::Status { status: 404 }) => return Err(SgdbError::GameNotFound),
            Err(NetError::Status { status: 429 }) => return Err(SgdbError::RateLimited),
            Err(e) => return Err(e.into()),
        };
        let value: Value =
            serde_json::from_slice(&body).map_err(|_| SgdbError::BadResponse("not JSON"))?;
        if value.get("success").and_then(Value::as_bool) == Some(false) {
            return Err(SgdbError::BadResponse("success=false"));
        }
        Ok(value)
    }

    /// Verifies the key is valid (a lightweight search).
    pub fn check_key(&self) -> Result<(), SgdbError> {
        self.get_json("/search/autocomplete/steam").map(|_| ())
    }

    /// The SteamGridDB game ID corresponding to a Steam appid.
    pub fn game_id_for_steam_app(&self, app_id: u32) -> Result<u64, SgdbError> {
        let value = self.get_json(&format!("/games/steam/{app_id}"))?;
        value
            .pointer("/data/id")
            .and_then(Value::as_u64)
            .ok_or(SgdbError::GameNotFound)
    }

    pub fn assets(&self, game_id: u64, kind: AssetKind) -> Result<Vec<Asset>, SgdbError> {
        let (route, query) = match kind {
            AssetKind::Portrait => ("grids", "dimensions=600x900,342x482,660x930&"),
            AssetKind::Landscape => ("grids", "dimensions=920x430,460x215&"),
            AssetKind::Hero => ("heroes", ""),
            AssetKind::Logo => ("logos", ""),
        };
        let value = self.get_json(&format!(
            "/{route}/game/{game_id}?{query}types=static&nsfw=false&humor=false"
        ))?;
        let list = value
            .get("data")
            .and_then(Value::as_array)
            .ok_or(SgdbError::BadResponse("no data list"))?;
        Ok(list
            .iter()
            .filter_map(parse_asset)
            .take(MAX_RESULTS)
            .collect())
    }

    /// Downloads the image and converts it to a PNG that Steam accepts.
    pub fn download_as_png(&self, url: &str) -> Result<Vec<u8>, SgdbError> {
        if !net::url_allowed(url, ALLOWED_HOSTS) {
            return Err(NetError::ForbiddenUrl(url.to_string()).into());
        }
        let bytes = match net::get_limited(&self.agent, url, None, MAX_DOWNLOAD_BYTES) {
            Ok(bytes) => bytes,
            Err(NetError::Status { status: 429 }) => return Err(SgdbError::RateLimited),
            Err(e) => return Err(e.into()),
        };
        to_png(&bytes)
    }
}

fn parse_asset(item: &Value) -> Option<Asset> {
    let text = |key: &str| item.get(key).and_then(Value::as_str).map(String::from);
    let number = |key: &str| item.get(key).and_then(Value::as_u64);
    let url = text("url")?;
    // Only images on allowed hosts are listed.
    if !net::url_allowed(&url, ALLOWED_HOSTS) {
        return None;
    }
    let thumb = text("thumb")
        .filter(|t| net::url_allowed(t, ALLOWED_HOSTS))
        .unwrap_or_else(|| url.clone());
    Some(Asset {
        id: number("id")?,
        url,
        thumb,
        width: u32::try_from(number("width")?).ok()?,
        height: u32::try_from(number("height")?).ok()?,
        style: text("style").unwrap_or_default(),
        mime: text("mime").unwrap_or_default(),
        score: item.get("score").and_then(Value::as_i64).unwrap_or(0),
    })
}

/// Decodes PNG, JPEG and WebP and re-encodes as PNG. Returns an error if the output exceeds `MAX_IMAGE_BYTES`.
pub fn to_png(bytes: &[u8]) -> Result<Vec<u8>, SgdbError> {
    let image_err = |e: &dyn std::fmt::Display| SgdbError::Image(e.to_string());
    // Read only the header first so a decompression bomb is refused before any pixel is allocated.
    let (width, height) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| image_err(&e))?
        .into_dimensions()
        .map_err(|e| image_err(&e))?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(SgdbError::Image(format!(
            "image dimensions {width}x{height} are not supported"
        )));
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| image_err(&e))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|e| SgdbError::Image(e.to_string()))?;
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| SgdbError::Image(e.to_string()))?;
    if out.len() > MAX_IMAGE_BYTES {
        return Err(SgdbError::Image(format!(
            "converted image is too large ({} bytes)",
            out.len()
        )));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::serve;
    use serde_json::json;

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    fn client(base: &str) -> Client {
        Client::new(KEY).unwrap().with_base(base)
    }

    fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 200, 30, 255]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn webp_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 20, 30, 255]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::WebP)
            .unwrap();
        out
    }

    #[test]
    fn key_validation_rejects_unsafe_values() {
        assert!(validate_key(KEY).is_ok());
        for bad in [
            "",
            "short",
            "has space 0123456789abcdef",
            "a\r\nX-Evil: 1aaaaaaaaaaaa",
            &"a".repeat(200),
            "quote\"0123456789abcdef",
        ] {
            assert!(
                matches!(validate_key(bad), Err(SgdbError::BadKey)),
                "{bad:?}"
            );
        }
        assert!(Client::new("short").is_err());
    }

    #[test]
    fn finds_game_and_lists_assets_with_bearer_auth() {
        let games = json!({"success": true, "data": {"id": 5260961, "name": "X"}}).to_string();
        let heroes = json!({"success": true, "data": [
            {"id": 1, "score": 5, "style": "alternate", "width": 1920, "height": 620, "mime": "image/png",
             "url": "https://cdn2.steamgriddb.com/hero/a.png", "thumb": "https://cdn2.steamgriddb.com/hero_thumb/a.jpg"},
            {"id": 2, "score": 1, "style": "blurred", "width": 3840, "height": 1240, "mime": "image/webp",
             "url": "https://cdn2.steamgriddb.com/hero/b.webp", "thumb": "https://evil.example/t.jpg"},
            {"id": 3, "score": 9, "width": 10, "height": 10, "url": "https://evil.example/c.png", "thumb": "https://evil.example/c.png"},
            {"id": 4}
        ]})
        .to_string();
        let (base, rx) = serve(vec![
            ("/games/steam/413150", 200, games.into_bytes()),
            ("/heroes/game/5260961", 200, heroes.into_bytes()),
        ]);
        let c = client(&base);
        let id = c.game_id_for_steam_app(413150).unwrap();
        assert_eq!(id, 5260961);
        let assets = c.assets(id, AssetKind::Hero).unwrap();

        assert_eq!(
            assets.len(),
            2,
            "entries on foreign hosts or with missing fields are filtered out"
        );
        assert_eq!(assets[0].width, 1920);
        assert_eq!(
            assets[0].thumb,
            "https://cdn2.steamgriddb.com/hero_thumb/a.jpg"
        );
        assert_eq!(
            assets[1].thumb, assets[1].url,
            "the original URL is used instead of the disallowed thumbnail URL"
        );
        for _ in 0..2 {
            let (_path, auth) = rx.recv().unwrap();
            assert_eq!(auth.as_deref(), Some(&*format!("Bearer {KEY}")));
        }
    }

    #[test]
    fn asset_queries_use_the_right_routes_and_filters() {
        let (base, rx) = serve(vec![("/", 200, br#"{"success":true,"data":[]}"#.to_vec())]);
        let c = client(&base);
        for kind in [
            AssetKind::Portrait,
            AssetKind::Landscape,
            AssetKind::Hero,
            AssetKind::Logo,
        ] {
            c.assets(9, kind).unwrap();
        }
        let paths: Vec<String> = (0..4).map(|_| rx.recv().unwrap().0).collect();
        assert!(paths[0].starts_with("/grids/game/9?dimensions=600x900"));
        assert!(paths[1].starts_with("/grids/game/9?dimensions=920x430"));
        assert!(paths[2].starts_with("/heroes/game/9?"));
        assert!(paths[3].starts_with("/logos/game/9?"));
        for p in &paths {
            assert!(
                p.contains("nsfw=false") && p.contains("humor=false") && p.contains("types=static"),
                "{p}"
            );
        }
    }

    #[test]
    fn api_errors_map_to_clear_variants() {
        let (base, _rx) = serve(vec![
            ("/games/steam/1", 401, b"{}".to_vec()),
            ("/games/steam/2", 404, b"{}".to_vec()),
            ("/games/steam/3", 200, b"this is not json".to_vec()),
            (
                "/games/steam/4",
                200,
                br#"{"success":true,"data":{}}"#.to_vec(),
            ),
        ]);
        let c = client(&base);
        assert!(matches!(
            c.game_id_for_steam_app(1),
            Err(SgdbError::Unauthorized)
        ));
        assert!(matches!(
            c.game_id_for_steam_app(2),
            Err(SgdbError::GameNotFound)
        ));
        assert!(matches!(
            c.game_id_for_steam_app(3),
            Err(SgdbError::BadResponse(_))
        ));
        assert!(matches!(
            c.game_id_for_steam_app(4),
            Err(SgdbError::GameNotFound)
        ));
    }

    #[test]
    fn download_refuses_foreign_hosts_without_any_request() {
        let c = Client::new(KEY).unwrap();
        for url in [
            "https://evil.example/a.png",
            "http://cdn2.steamgriddb.com/a.png",
            "https://127.0.0.1/a.png",
        ] {
            assert!(
                matches!(
                    c.download_as_png(url),
                    Err(SgdbError::Net(NetError::ForbiddenUrl(_)))
                ),
                "{url}"
            );
        }
    }

    #[test]
    fn converts_png_jpeg_and_webp_to_png() {
        for input in [png_bytes(40, 20), webp_bytes(40, 20)] {
            let out = to_png(&input).unwrap();
            assert!(out.starts_with(&[0x89, b'P', b'N', b'G']));
            let decoded = image::load_from_memory(&out).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (40, 20));
        }
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3])))
            .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .unwrap();
        assert!(to_png(&jpeg)
            .unwrap()
            .starts_with(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn garbage_and_oversized_images_are_rejected() {
        assert!(matches!(to_png(b"not a png"), Err(SgdbError::Image(_))));
        assert!(matches!(to_png(b""), Err(SgdbError::Image(_))));
        // Very wide image (limit is 8192).
        let wide = png_bytes(9000, 2);
        assert!(matches!(to_png(&wide), Err(SgdbError::Image(_))));
    }

    #[test]
    fn images_with_too_many_pixels_are_rejected_before_decoding() {
        // 6000x6000 = 36 MP: each side is within MAX_DIMENSION but the pixel count is not.
        let mut out = Vec::new();
        image::DynamicImage::ImageLuma8(image::GrayImage::new(6000, 6000))
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        assert!(out.len() < 1024 * 1024, "a blank image compresses well");
        match to_png(&out) {
            Err(SgdbError::Image(msg)) => assert!(msg.contains("6000x6000"), "{msg}"),
            other => panic!("expected an image error, got {other:?}"),
        }
    }

    #[test]
    fn rate_limit_and_server_errors_are_reported_clearly() {
        let (base, _rx) = serve(vec![
            ("/games/steam/1", 429, b"{}".to_vec()),
            ("/games/steam/2", 503, b"{}".to_vec()),
        ]);
        let c = client(&base);
        assert!(matches!(
            c.game_id_for_steam_app(1),
            Err(SgdbError::RateLimited)
        ));
        assert!(matches!(
            c.game_id_for_steam_app(2),
            Err(SgdbError::Net(NetError::Status { status: 503 }))
        ));
    }

    #[test]
    fn debug_output_never_contains_the_key() {
        let cfg = crate::config::SgdbConfig {
            api_key: Some(KEY.to_string()),
        };
        assert!(!format!("{cfg:?}").contains(KEY));
    }
}
