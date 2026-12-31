//! Game info from PCGamingWiki: video support (FOV, 60 FPS lock, ultrawide, ...) and save locations.
//!
//! The data belongs to **PCGamingWiki** and is licensed under CC BY-NC-SA 3.0 (see `CREDITS.md`); the
//! UI links back to the source. Per the API rules: a meaningful `User-Agent`, at most 60 requests per
//! minute and a local cache (results are stored on disk; the network is not hit every time for the same game).
//!
//! The `cargoquery` endpoint is not used because it requires authentication (anonymous access is
//! closed); instead the anonymously accessible `idlookup` (Steam appid → page name) and `parse`
//! (page wikitext) endpoints are used, and the `{{Video}}` and `{{Game data/...}}` templates in the
//! wikitext are parsed.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::net::{self, NetError};

const STORE_URL: &str = "https://store.steampowered.com/api/appdetails";
pub const API_URL: &str = "https://www.pcgamingwiki.com/w/api.php";
pub const ALLOWED_HOSTS: &[&str] = &["pcgamingwiki.com"];
const MAX_WIKITEXT_BYTES: usize = 3 * 1024 * 1024;
/// Cache validity period.
pub const CACHE_TTL: Duration = Duration::from_secs(14 * 24 * 3600);

#[derive(Debug, Error)]
pub enum PcgwError {
    #[error(transparent)]
    Net(#[from] NetError),
    #[error("could not understand the PCGamingWiki response: {0}")]
    BadResponse(&'static str),
}

/// The status of a feature (in PCGW terms).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Yes,
    No,
    Hackable,
    Limited,
    AlwaysOn,
    NotApplicable,
    Unknown,
}

impl Support {
    fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "true" => Self::Yes,
            "false" => Self::No,
            "hackable" => Self::Hackable,
            "limited" => Self::Limited,
            "always on" => Self::AlwaysOn,
            "n/a" => Self::NotApplicable,
            _ => Self::Unknown,
        }
    }
}

/// The badges on the card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct VideoInfo {
    pub widescreen: Option<Support>,
    pub ultrawide: Option<Support>,
    pub fov: Option<Support>,
    pub fps60: Option<Support>,
    pub fps120: Option<Support>,
    pub borderless: Option<Support>,
    pub vsync: Option<Support>,
    pub hdr: Option<Support>,
    pub fov_notes: String,
    pub fps60_notes: String,
}

impl VideoInfo {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Compiled info for a game (the format written to the cache).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GameInfo {
    pub page: String,
    pub video: VideoInfo,
    /// Windows save locations: raw PCGW paths (placeholders unresolved).
    pub save_paths: Vec<String>,
    pub config_paths: Vec<String>,
    #[serde(default)]
    pub engine: Option<String>,
    /// When it was cached (UNIX seconds).
    pub fetched_at: u64,
}

impl GameInfo {
    pub fn page_url(&self) -> String {
        format!(
            "https://www.pcgamingwiki.com/wiki/{}",
            wiki_path_encode(&self.page)
        )
    }

    pub fn is_fresh(&self, now: SystemTime) -> bool {
        let fetched = std::time::UNIX_EPOCH + Duration::from_secs(self.fetched_at);
        now.duration_since(fetched).is_ok_and(|age| age < CACHE_TTL)
    }
}

/// Extracts the top-level `|key = value` pairs from a template body. Nested `{{...}}` and `[[...]]` are preserved.
fn template_fields(body: &str) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    let (mut depth_curly, mut depth_square) = (0i32, 0i32);
    let mut current = String::new();
    let mut parts: Vec<String> = Vec::new();
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match (c, next) {
            ('{', Some('{')) => {
                depth_curly += 1;
                current.push_str("{{");
                i += 2;
                continue;
            }
            ('}', Some('}')) => {
                depth_curly -= 1;
                current.push_str("}}");
                i += 2;
                continue;
            }
            ('[', Some('[')) => {
                depth_square += 1;
                current.push_str("[[");
                i += 2;
                continue;
            }
            (']', Some(']')) => {
                depth_square -= 1;
                current.push_str("]]");
                i += 2;
                continue;
            }
            ('|', _) if depth_curly == 0 && depth_square == 0 => {
                parts.push(std::mem::take(&mut current));
                i += 1;
                continue;
            }
            _ => current.push(c),
        }
        i += 1;
    }
    parts.push(current);
    for part in parts.into_iter().skip(1) {
        if let Some((key, value)) = part.split_once('=') {
            fields.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    fields
}

/// The body of the first instance of the `{{Name ...}}` template (up to the matching closing braces).
fn find_template<'a>(wikitext: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{{{{{name}");
    let mut search_from = 0;
    while let Some(rel) = wikitext[search_from..].find(&needle) {
        let start = search_from + rel;
        let after = &wikitext[start + needle.len()..];
        // The name must match exactly: it must be followed by whitespace, `|` or end of input (e.g. `{{Video` ≠ `{{Videos`).
        if after
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || c == '|' || c == '}')
        {
            let bytes = wikitext.as_bytes();
            let mut depth = 0i32;
            let mut i = start;
            while i + 1 < bytes.len() {
                if &bytes[i..i + 2] == b"{{" {
                    depth += 1;
                    i += 2;
                } else if &bytes[i..i + 2] == b"}}" {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        return Some(&wikitext[start + 2 + name.len()..i - 2]);
                    }
                } else {
                    i += 1;
                }
            }
            return None;
        }
        search_from = start + needle.len();
    }
    None
}

pub fn parse_video(wikitext: &str) -> VideoInfo {
    let Some(body) = find_template(wikitext, "Video") else {
        return VideoInfo::default();
    };
    let f = template_fields(body);
    let support = |key: &str| {
        f.get(key)
            .filter(|v| !v.is_empty())
            .map(|v| Support::parse(v))
    };
    let note = |key: &str| clean_note(f.get(key).map_or("", String::as_str));
    VideoInfo {
        widescreen: support("widescreen resolution"),
        ultrawide: support("ultrawidescreen"),
        fov: support("fov"),
        fps60: support("60 fps"),
        fps120: support("120 fps"),
        borderless: support("borderless windowed"),
        vsync: support("vsync"),
        hdr: support("hdr"),
        fov_notes: note("fov notes"),
        fps60_notes: note("60 fps notes"),
    }
}

/// Roughly strips wikitext markup (`<ref>`, `[[a|b]]`, `{{...}}`, HTML); at most 200 characters.
/// Removes `<ref>...</ref>` and `<ref ... />` citations together with the text inside them.
fn strip_refs(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find("<ref") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let Some(open_end) = after.find('>') else {
            return out;
        };
        if after[..open_end].ends_with('/') {
            rest = &after[open_end + 1..];
        } else if let Some(close) = after.find("</ref>") {
            rest = &after[close + "</ref>".len()..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn clean_note(raw: &str) -> String {
    let raw = strip_refs(raw);
    let raw = raw.as_str();
    let mut text = String::new();
    let mut depth = 0i32;
    let mut in_tag = false;
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match (c, next) {
            ('{', Some('{')) => {
                depth += 1;
                i += 2;
                continue;
            }
            ('}', Some('}')) if depth > 0 => {
                depth -= 1;
                i += 2;
                continue;
            }
            // Only a real tag opener starts a tag; a stray `<` ("FOV < 90") is kept as text.
            ('<', Some(n)) if n.is_ascii_alphabetic() || n == '/' || n == '!' => in_tag = true,
            ('>', _) if in_tag => {
                in_tag = false;
                i += 1;
                continue;
            }
            _ => {}
        }
        if depth == 0 && !in_tag {
            text.push(c);
        }
        i += 1;
    }
    let text = text
        .replace("[[", "")
        .replace("]]", "")
        .replace("'''", "")
        .replace("''", "");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(200).collect()
}

/// Windows paths from `{{Game data/saves|Windows|path1|path2}}` and `{{Game data/config|...}}` lines.
fn game_data_paths(wikitext: &str, kind: &str) -> Vec<String> {
    let needle = format!("{{{{Game data/{kind}|");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = wikitext[from..].find(&needle) {
        let start = from + rel;
        let tail = &wikitext[start..];
        // Take up to the end of the line (templates are single-line).
        let line_end = tail.find('\n').unwrap_or(tail.len());
        let line = &tail[..line_end];
        from = start + line_end.max(1);
        // Strip exactly one outer `{{` / `}}`: a path may end in a nested `{{p|game}}`, and the
        // line may carry a trailing `\r`.
        let line = line.trim_end();
        let inner = line.strip_prefix("{{").unwrap_or(line);
        let inner = inner.strip_suffix("}}").unwrap_or(inner);
        let fields = split_top_level(inner);
        // fields[0] = "Game data/saves", fields[1] = platform, the rest are paths
        if fields
            .get(1)
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("Windows"))
        {
            for path in fields.iter().skip(2) {
                let path = path.trim();
                if !path.is_empty() {
                    out.push(path.to_string());
                }
            }
        }
    }
    out
}

/// Splits on `|` without splitting inside `{{...}}`.
fn split_top_level(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '{' && next == Some('{') {
            depth += 1;
            current.push_str("{{");
            i += 2;
        } else if c == '}' && next == Some('}') {
            depth -= 1;
            current.push_str("}}");
            i += 2;
        } else if c == '|' && depth == 0 {
            parts.push(std::mem::take(&mut current));
            i += 1;
        } else {
            current.push(c);
            i += 1;
        }
    }
    parts.push(current);
    parts
}

/// The first engine listed in the infobox.
fn parse_engine(wikitext: &str) -> Option<String> {
    let (_, rest) = wikitext.split_once("{{Infobox game/row/engine|")?;
    let name = rest.split(['|', '}']).next()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

pub fn parse_game_info(page: &str, wikitext: &str, now: SystemTime) -> GameInfo {
    GameInfo {
        page: page.to_string(),
        video: parse_video(wikitext),
        save_paths: game_data_paths(wikitext, "saves"),
        config_paths: game_data_paths(wikitext, "config"),
        engine: parse_engine(wikitext),
        fetched_at: now
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Encodes a page title for the `/wiki/<title>` path: spaces become `_`, and characters that would
/// end the path (`?`, `#`, `%`, `&`, ...) are percent-encoded. Characters MediaWiki leaves readable stay.
fn wiki_path_encode(title: &str) -> String {
    let mut out = String::new();
    for b in title.replace(' ', "_").bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'~' | b':' | b'/' | b'(' | b')' | b',' | b'!' | b'\''
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Steam appid → PCGW page name.
pub fn lookup_page(
    agent: &ureq::Agent,
    base: &str,
    app_id: u32,
) -> Result<Option<String>, PcgwError> {
    let url = format!("{base}?action=idlookup&format=json&field=steamappid&value={app_id}");
    let body = net::get_limited(agent, &url, None, 64 * 1024)?;
    let value: Value =
        serde_json::from_slice(&body).map_err(|_| PcgwError::BadResponse("not JSON"))?;
    Ok(value
        .pointer("/idlookup/0/title/Page")
        .and_then(Value::as_str)
        .filter(|page| !page.trim().is_empty())
        .map(String::from))
}

pub fn fetch_wikitext(agent: &ureq::Agent, base: &str, page: &str) -> Result<String, PcgwError> {
    let url = format!(
        "{base}?action=parse&format=json&prop=wikitext&redirects=1&page={}",
        url_encode(page)
    );
    let body = net::get_limited(agent, &url, None, MAX_WIKITEXT_BYTES)?;
    let value: Value =
        serde_json::from_slice(&body).map_err(|_| PcgwError::BadResponse("not JSON"))?;
    value
        .pointer("/parse/wikitext/*")
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or(PcgwError::BadResponse("no wikitext"))
}

/// Is this the page of `app_id`, according to its infobox?
fn is_page_of(wikitext: &str, app_id: u32) -> bool {
    wikitext.lines().any(|line| {
        line.split_once('=').is_some_and(|(key, value)| {
            key.trim() == "|steam appid" && value.trim() == app_id.to_string()
        })
    })
}

/// The wiki's ID lookup misses some games that do have a page (Euro Truck Simulator 2). Those are
/// found by their Steam name, and accepted only if the page names the same app ID.
fn find_by_name(
    agent: &ureq::Agent,
    base: &str,
    store: &str,
    app_id: u32,
) -> Option<(String, String)> {
    let url = format!("{store}?appids={app_id}&filters=basic");
    let body = net::get_limited(agent, &url, None, 256 * 1024).ok()?;
    let value: Value = serde_json::from_slice(&body).ok()?;
    let name = value.get(app_id.to_string())?.pointer("/data/name")?;
    let page = name.as_str()?.replace(['™', '®'], "").trim().to_string();
    let wikitext = fetch_wikitext(agent, base, &page).ok()?;
    is_page_of(&wikitext, app_id).then_some((page, wikitext))
}

/// Fetches the game info from the network. Returns `Ok(None)` if there is no page.
pub fn fetch_game_info(
    base: &str,
    store: &str,
    app_id: u32,
) -> Result<Option<GameInfo>, PcgwError> {
    let agent = net::agent();
    let (page, wikitext) = match lookup_page(&agent, base, app_id)? {
        Some(page) => {
            let wikitext = fetch_wikitext(&agent, base, &page)?;
            (page, wikitext)
        }
        None => match find_by_name(&agent, base, store, app_id) {
            Some(found) => found,
            None => return Ok(None),
        },
    };
    Ok(Some(parse_game_info(&page, &wikitext, SystemTime::now())))
}

/// Disk-cached game info store (`<folder>\<appid>.json`).
pub struct Store {
    dir: std::path::PathBuf,
    base: String,
    store: String,
}

impl Store {
    pub fn new(dir: std::path::PathBuf) -> Self {
        Self {
            dir,
            base: API_URL.to_string(),
            store: STORE_URL.to_string(),
        }
    }

    #[cfg(test)]
    fn with_base(mut self, base: &str) -> Self {
        self.base = base.to_string();
        self.store = format!("{base}-store");
        self
    }

    fn path(&self, app_id: u32) -> std::path::PathBuf {
        self.dir.join(format!("{app_id}.json"))
    }

    /// Returns the cached value if it is fresh; otherwise fetches it from the network, caches it and returns it.
    /// A game without a page yields `None` (which is cached as well, so the network is not hit every time).
    pub fn get(&self, app_id: u32) -> Result<Option<GameInfo>, PcgwError> {
        if let Some(cached) = self.read_fresh(app_id) {
            return Ok((!cached.page.is_empty()).then_some(cached));
        }
        let fetched = fetch_game_info(&self.base, &self.store, app_id)?;
        let to_store = fetched.clone().unwrap_or_else(|| GameInfo {
            fetched_at: SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            ..GameInfo::default()
        });
        self.write(app_id, &to_store);
        Ok(fetched)
    }

    fn read_fresh(&self, app_id: u32) -> Option<GameInfo> {
        let text = std::fs::read_to_string(self.path(app_id)).ok()?;
        let info: GameInfo = serde_json::from_str(&text).ok()?;
        info.is_fresh(SystemTime::now()).then_some(info)
    }

    /// If the cache cannot be written, this is silently ignored (it is simply fetched again on the next request).
    fn write(&self, app_id: u32, info: &GameInfo) {
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let tmp = self.dir.join(format!("{app_id}.json.tmp"));
        if let Ok(text) = serde_json::to_string(info) {
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, self.path(app_id));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn the_first_listed_engine_is_read() {
        let text = "|engines = {{Infobox game/row/engine|Unity|name=Unity 2022}} {{Infobox game/row/engine|RAGE}}";
        assert_eq!(super::parse_engine(text).as_deref(), Some("Unity"));
        assert_eq!(super::parse_engine("|engines = "), None);
    }

    use super::*;
    use crate::net::testing::serve;

    const STARDEW: &str = "{{Infobox game\n|steam appid = 413150\n}}\n\
==Game data==\n===Save game data location===\n{{Game data|\n\
{{Game data/saves|Windows|{{p|appdata}}\\StardewValley\\Saves\\}}\n\
{{Game data/saves|OS X|{{p|osxhome}}/.config/StardewValley/Saves/}}\n}}\n\
{{Game data/config|Windows|{{p|appdata}}\\StardewValley\\default_options}}\n\
==Video==\n{{Video\n|wsgf link = https://x\n|widescreen resolution      = true\n\
|ultrawidescreen            = true\n|fov                        = n/a\n\
|fov notes                  = You can choose to zoom in and out in the [[menu]]s to see '''more''' stuff.<ref>source</ref>\n\
|60 fps                     = true\n|60 fps notes               = Capped at 60 FPS.\n\
|120 fps                    = false\n|borderless windowed        = true\n|vsync = always on\n|hdr = hackable\n\
|upscaling = unknown\n}}\n===Input===\n{{Input\n|key remap = true\n}}\n";

    #[test]
    fn parses_video_support_and_notes() {
        let v = parse_video(STARDEW);
        assert_eq!(v.widescreen, Some(Support::Yes));
        assert_eq!(v.ultrawide, Some(Support::Yes));
        assert_eq!(v.fov, Some(Support::NotApplicable));
        assert_eq!(v.fps60, Some(Support::Yes));
        assert_eq!(v.fps120, Some(Support::No));
        assert_eq!(v.borderless, Some(Support::Yes));
        assert_eq!(v.vsync, Some(Support::AlwaysOn));
        assert_eq!(v.hdr, Some(Support::Hackable));
        assert_eq!(
            v.fov_notes,
            "You can choose to zoom in and out in the menus to see more stuff."
        );
        assert_eq!(v.fps60_notes, "Capped at 60 FPS.");
    }

    #[test]
    fn missing_video_template_gives_empty_info() {
        assert!(parse_video("{{Videos|x=1}} none").is_empty());
        assert!(parse_video("").is_empty());
        // A template that starts with `{{Video` but has a different name is not mistaken for it.
        assert!(parse_video("{{VideoX\n|fov = true\n}}").is_empty());
    }

    #[test]
    fn unknown_values_and_blank_fields_are_handled() {
        let v = parse_video("{{Video\n|fov = \n|60 fps = banana\n}}");
        assert_eq!(v.fov, None);
        assert_eq!(v.fps60, Some(Support::Unknown));
    }

    #[test]
    fn extracts_windows_save_and_config_paths_only() {
        let info = parse_game_info("Stardew Valley", STARDEW, SystemTime::UNIX_EPOCH);
        assert_eq!(
            info.save_paths,
            vec![r"{{p|appdata}}\StardewValley\Saves\".to_string()]
        );
        assert_eq!(
            info.config_paths,
            vec![r"{{p|appdata}}\StardewValley\default_options".to_string()]
        );
        assert_eq!(
            info.page_url(),
            "https://www.pcgamingwiki.com/wiki/Stardew_Valley"
        );
    }

    #[test]
    fn multiple_save_paths_per_line_are_kept() {
        let text =
            "{{Game data/saves|Windows|{{p|userprofile\\Documents}}\\A|{{p|game}}\\saves}}\n";
        assert_eq!(
            game_data_paths(text, "saves"),
            vec![
                r"{{p|userprofile\Documents}}\A".to_string(),
                r"{{p|game}}\saves".to_string()
            ]
        );
    }

    #[test]
    fn cache_freshness_follows_the_ttl() {
        let now = SystemTime::now();
        let fresh = parse_game_info("X", "", now);
        assert!(fresh.is_fresh(now));
        let old = GameInfo {
            fetched_at: 1,
            ..GameInfo::default()
        };
        assert!(!old.is_fresh(now));
    }

    #[test]
    fn path_ending_in_placeholder_and_crlf_lines_are_kept_intact() {
        let text = "{{Game data/saves|Windows|{{p|game}}}}\r\n{{Game data/saves|Windows|{{p|appdata}}\\X}}\r\n";
        assert_eq!(
            game_data_paths(text, "saves"),
            vec!["{{p|game}}".to_string(), r"{{p|appdata}}\X".to_string()]
        );
    }

    #[test]
    fn stray_angle_bracket_does_not_swallow_notes() {
        assert_eq!(
            clean_note("Works if FOV < 90 only"),
            "Works if FOV < 90 only"
        );
        assert_eq!(clean_note("a <b>bold</b> c"), "a bold c");
    }

    #[test]
    fn page_url_encodes_special_characters() {
        let info = GameInfo {
            page: "What? #1 & 100% (Beta): Part 2".into(),
            ..GameInfo::default()
        };
        assert_eq!(
            info.page_url(),
            "https://www.pcgamingwiki.com/wiki/What%3F_%231_%26_100%25_(Beta):_Part_2"
        );
    }

    #[test]
    fn empty_page_name_counts_as_no_page() {
        let (base, _rx) = serve(vec![(
            "/a?action=idlookup",
            200,
            br#"{"idlookup":[{"title":{"Page":" "}}]}"#.to_vec(),
        )]);
        assert!(
            fetch_game_info(&format!("{base}/a"), &format!("{base}/store"), 1)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn unexpected_json_shapes_are_errors_not_panics() {
        let (base, _rx) = serve(vec![
            ("/a?action=idlookup", 200, b"[1,2".to_vec()),
            (
                "/b?action=idlookup",
                200,
                br#"{"idlookup":{"x":1}}"#.to_vec(),
            ),
        ]);
        assert!(matches!(
            fetch_game_info(&format!("{base}/a"), &format!("{base}/store"), 1),
            Err(PcgwError::BadResponse(_))
        ));
        assert!(
            fetch_game_info(&format!("{base}/b"), &format!("{base}/store"), 1)
                .unwrap()
                .is_none()
        );
        assert!(parse_video("{{Video\n|fov = \u{e9}\u{4e2d}{{").is_empty());
        let _ = parse_game_info(
            "x",
            "{{Game data/saves|Windows|\u{4e2d}",
            SystemTime::UNIX_EPOCH,
        );
    }

    #[test]
    fn url_encoding_escapes_unsafe_characters() {
        assert_eq!(
            url_encode("Half-Life 2: Episode One"),
            "Half-Life%202%3A%20Episode%20One"
        );
        assert_eq!(url_encode("a&b=c"), "a%26b%3Dc");
    }

    #[test]
    fn full_lookup_flow_against_a_fake_server() {
        let lookup = br#"{"idlookup":[{"title":{"Page":"Stardew Valley"}}]}"#.to_vec();
        let parse =
            serde_json::json!({"parse": {"title": "Stardew Valley", "wikitext": {"*": STARDEW}}})
                .to_string()
                .into_bytes();
        let (base, rx) = serve(vec![
            ("/api?action=idlookup", 200, lookup),
            ("/api?action=parse", 200, parse),
        ]);
        let info = fetch_game_info(&format!("{base}/api"), &format!("{base}/store"), 413150)
            .unwrap()
            .unwrap();
        assert_eq!(info.page, "Stardew Valley");
        assert_eq!(info.video.fps60, Some(Support::Yes));
        assert_eq!(info.save_paths.len(), 1);
        let paths: Vec<String> = (0..2).map(|_| rx.recv().unwrap().0).collect();
        assert!(paths[0].contains("value=413150"));
        assert!(paths[1].contains("page=Stardew%20Valley"));
    }

    #[test]
    fn store_caches_results_including_missing_games() {
        let lookup = br#"{"idlookup":[{"title":{"Page":"Stardew Valley"}}]}"#.to_vec();
        let parse = serde_json::json!({"parse": {"wikitext": {"*": STARDEW}}})
            .to_string()
            .into_bytes();
        let (base, rx) = serve(vec![
            ("/a?action=idlookup", 200, lookup),
            ("/a?action=parse", 200, parse),
            ("/b?action=idlookup", 200, br#"{"idlookup":[]}"#.to_vec()),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf()).with_base(&format!("{base}/a"));
        let first = store.get(413150).unwrap().unwrap();
        assert_eq!(first.page, "Stardew Valley");
        let requests_after_first = rx.try_iter().count();
        assert_eq!(requests_after_first, 2);
        // The second call does not hit the network.
        let second = store.get(413150).unwrap().unwrap();
        assert_eq!(second.video, first.video);
        assert_eq!(rx.try_iter().count(), 0, "should be read from the cache");

        // A game without a page is cached as well.
        let missing_store = Store::new(dir.path().join("m")).with_base(&format!("{base}/b"));
        assert!(missing_store.get(5).unwrap().is_none());
        let _ = rx.try_iter().count();
        assert!(missing_store.get(5).unwrap().is_none());
        assert_eq!(rx.try_iter().count(), 0);
    }

    #[test]
    fn unknown_game_is_none_and_errors_propagate() {
        let (base, _rx) = serve(vec![
            ("/a?action=idlookup", 200, br#"{"idlookup":[]}"#.to_vec()),
            ("/b?action=idlookup", 429, b"{}".to_vec()),
        ]);
        assert!(
            fetch_game_info(&format!("{base}/a"), &format!("{base}/store"), 1)
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            fetch_game_info(&format!("{base}/b"), &format!("{base}/store"), 1),
            Err(PcgwError::Net(NetError::Status { status: 429 }))
        ));
    }

    #[test]
    fn a_page_is_recognised_by_its_own_app_id_only() {
        let text = "|steam appid  = 227300\n|steam appid side = 227310, 231120";
        assert!(is_page_of(text, 227300));
        assert!(!is_page_of(text, 227310));
        assert!(!is_page_of(text, 22730));
    }
}
