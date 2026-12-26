//! Theme engine: reads, validates and live-watches `themes/<name>/` folders.
//!
//! A theme folder consists of:
//!
//! ```text
//! themes/midnight/
//! ├── theme.toml   # optional: name, author, version, description, files
//! └── theme.css    # default CSS file (when `files` is not given)
//! ```
//!
//! Security: the theme name and the `files` paths come from the config/theme file, so they are
//! treated as untrusted. The name may only contain `[A-Za-z0-9._-]`; file paths must be relative,
//! free of `..` and end in `.css`, and their resolved form must stay inside the theme folder.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rusteam_injector::payload::Palette;
use rusteam_injector::style::{check_untrusted, MAX_CSS_BYTES};
use serde::Deserialize;
use tokio::sync::watch;
use tokio::time::{interval, sleep, MissedTickBehavior};
use tracing::{info, warn};

use crate::error::ThemeError;

pub const THEMES_DIR_NAME: &str = "themes";
pub const THEME_MANIFEST: &str = "theme.toml";
pub const DEFAULT_CSS_FILE: &str = "theme.css";
/// Structural rules (shapes, borders, density) kept apart from the palette; loaded after `theme.css`.
pub const LAYOUT_CSS_FILE: &str = "layout.css";

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_FILES: usize = 32;
const MAX_NAME_LEN: usize = 64;
const SNAPSHOT_MAX_DEPTH: usize = 4;

const RELOAD_POLL: Duration = Duration::from_millis(500);
const RELOAD_SETTLE: Duration = Duration::from_millis(150);
const MAX_RELOAD_RETRIES: u8 = 10;

/// Themes live under `themes/`, in the same folder as `config.toml`.
pub fn themes_dir(config_path: &Path) -> PathBuf {
    config_path.with_file_name(THEMES_DIR_NAME)
}

/// Copies the themes shipped with the installation (folders under `bundled`) into the user's theme folder.
/// Existing folders/files are never overwritten (user edits are preserved); themes added by a newer
/// version show up on the next launch. Returns the number of themes copied.
pub fn seed_bundled(bundled: &Path, themes_dir: &Path) -> usize {
    if bundled == themes_dir {
        return 0;
    }
    let Ok(read) = fs::read_dir(bundled) else {
        return 0;
    };
    let mut copied = 0;
    for entry in read.flatten() {
        let source = entry.path();
        let target = themes_dir.join(entry.file_name());
        if source.is_dir() && source.join("theme.toml").is_file() && !target.exists() {
            if copy_dir(&source, &target, 0).is_ok() {
                copied += 1;
            } else {
                let _ = fs::remove_dir_all(&target);
            }
        }
    }
    copied
}

fn copy_dir(from: &Path, to: &Path, depth: usize) -> std::io::Result<()> {
    if depth > SNAPSHOT_MAX_DEPTH {
        return Ok(());
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)?.flatten() {
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &target, depth + 1)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Contents of `theme.toml`. All fields are optional.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ThemeMeta {
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    /// CSS files to load (concatenated in order). Defaults to `theme.css` when empty.
    pub files: Vec<String>,
    /// Color palette theme: Steam's colors are remapped at runtime (no CSS file needed).
    pub palette: Option<Palette>,
    /// `"interface"` restyles the layout; anything else is a color theme. One of each can be active.
    pub kind: String,
    /// Listed under "For high-end PCs" (blur and animations).
    pub high_end: bool,
}

/// The two independent picks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub interface: Option<String>,
    pub theme: Option<String>,
}

/// Theme content sent to Steam: CSS and/or a color palette.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ThemeContent {
    pub css: String,
    pub palette: Option<Palette>,
}

/// A loaded theme.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Folder name (the value of `theme.active`).
    pub id: String,
    pub dir: PathBuf,
    pub meta: ThemeMeta,
    /// The files' CSS, concatenated.
    pub css: String,
}

impl Theme {
    pub fn content(&self) -> ThemeContent {
        ThemeContent {
            css: self.css.clone(),
            palette: self.meta.palette.clone(),
        }
    }
}

/// A folder in the `list` output.
#[derive(Debug)]
pub struct ThemeEntry {
    pub id: String,
    pub meta: Result<ThemeMeta, ThemeError>,
}

/// Validates a theme name. Path separators, `..` and hidden names (starting with `.`) are rejected.
pub fn validate_name(name: &str) -> Result<(), ThemeError> {
    let invalid = |reason| ThemeError::InvalidName {
        name: name.to_string(),
        reason,
    };
    if name.is_empty() {
        return Err(invalid("cannot be empty"));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(invalid("too long"));
    }
    if name.starts_with('.') {
        return Err(invalid("cannot start with a dot"));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(invalid(
            "may only contain letters, digits, '-', '_' and '.'",
        ));
    }
    Ok(())
}

fn theme_dir(themes_dir: &Path, name: &str) -> Result<PathBuf, ThemeError> {
    validate_name(name)?;
    let dir = themes_dir.join(name);
    if !dir.is_dir() {
        return Err(ThemeError::NotFound {
            name: name.to_string(),
            dir: themes_dir.to_path_buf(),
        });
    }
    Ok(dir)
}

fn read_manifest(dir: &Path) -> Result<ThemeMeta, ThemeError> {
    let path = dir.join(THEME_MANIFEST);
    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(ThemeMeta::default()),
        Err(e) => return Err(ThemeError::io(&path, e)),
    };
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err(ThemeError::InvalidFile {
            file: THEME_MANIFEST.to_string(),
            reason: "too large",
        });
    }
    let text = fs::read_to_string(&path).map_err(|e| ThemeError::io(&path, e))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let meta: ThemeMeta = toml::from_str(text).map_err(|source| ThemeError::Manifest {
        path,
        source: Box::new(source),
    })?;
    if let Some(palette) = &meta.palette {
        palette
            .validate()
            .map_err(|reason| ThemeError::InvalidFile {
                file: THEME_MANIFEST.to_string(),
                reason,
            })?;
    }
    Ok(meta)
}

/// Reads the theme, validating and concatenating its CSS files.
pub fn load(themes_dir: &Path, name: &str) -> Result<Theme, ThemeError> {
    let dir = theme_dir(themes_dir, name)?;
    let meta = read_manifest(&dir)?;
    let canonical_dir = fs::canonicalize(&dir).map_err(|e| ThemeError::io(&dir, e))?;

    let files: Vec<&str> = if meta.files.is_empty() {
        let present: Vec<&str> = [DEFAULT_CSS_FILE, LAYOUT_CSS_FILE]
            .into_iter()
            .filter(|f| dir.join(f).exists())
            .collect();
        if present.is_empty() && meta.palette.is_none() {
            vec![DEFAULT_CSS_FILE]
        } else {
            present
        }
    } else {
        meta.files.iter().map(String::as_str).collect()
    };
    if files.len() > MAX_FILES {
        return Err(ThemeError::InvalidFile {
            file: THEME_MANIFEST.to_string(),
            reason: "too many files listed",
        });
    }

    let mut css = String::new();
    for file in files {
        let text = read_css_file(&canonical_dir, file)?;
        if css.len() + text.len() > MAX_CSS_BYTES {
            return Err(ThemeError::TooLarge {
                size: (css.len() + text.len()) as u64,
                max: MAX_CSS_BYTES,
            });
        }
        css.push_str(&text);
        css.push('\n');
    }

    // Checked on the joined text: a comment or string can run from one file into the next.
    check_untrusted(&css).map_err(|reason| ThemeError::InvalidFile {
        file: "theme CSS".to_string(),
        reason,
    })?;

    Ok(Theme {
        id: name.to_string(),
        dir,
        meta,
        css,
    })
}

fn read_css_file(canonical_dir: &Path, file: &str) -> Result<String, ThemeError> {
    let invalid = |reason| ThemeError::InvalidFile {
        file: file.to_string(),
        reason,
    };
    let rel = Path::new(file);
    if rel.as_os_str().is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(invalid(
            "must be a relative path; '..' and absolute paths are not allowed",
        ));
    }
    if !rel
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("css"))
    {
        return Err(invalid("only .css files can be loaded"));
    }

    let path = canonical_dir.join(rel);
    let resolved = fs::canonicalize(&path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            invalid("file not found")
        } else {
            ThemeError::io(&path, e)
        }
    })?;
    if !resolved.starts_with(canonical_dir) {
        return Err(invalid("escapes the theme folder"));
    }
    let meta = fs::metadata(&resolved).map_err(|e| ThemeError::io(&resolved, e))?;
    if !meta.is_file() {
        return Err(invalid("not a file"));
    }
    if meta.len() > MAX_CSS_BYTES as u64 {
        return Err(ThemeError::TooLarge {
            size: meta.len(),
            max: MAX_CSS_BYTES,
        });
    }

    let text = fs::read_to_string(&resolved).map_err(|e| {
        if e.kind() == io::ErrorKind::InvalidData {
            invalid("not UTF-8")
        } else {
            ThemeError::io(&resolved, e)
        }
    })?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

/// Lists the theme folders under `themes/`, sorted by name.
/// Returns an empty list if the folder does not exist. Folders with invalid names are skipped.
pub fn list(themes_dir: &Path) -> Result<Vec<ThemeEntry>, ThemeError> {
    let read = match fs::read_dir(themes_dir) {
        Ok(read) => read,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(ThemeError::io(themes_dir, e)),
    };

    let mut entries = Vec::new();
    for entry in read.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if validate_name(&id).is_err() {
            continue;
        }
        let meta = read_manifest(&entry.path()).map(|mut meta| {
            upgrade_old_bundled(&id, &mut meta);
            meta
        });
        // No longer shipped, but older versions copied it into the user's folder.
        if id == "example-hue-shift" && meta.as_ref().is_ok_and(|m| m.name == "Example: Hue Shift")
        {
            continue;
        }
        entries.push(ThemeEntry { id, meta });
    }
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(entries)
}

pub fn is_interface(themes_dir: &Path, name: &str) -> bool {
    theme_dir(themes_dir, name)
        .and_then(|dir| read_manifest(&dir))
        .is_ok_and(|mut meta| {
            upgrade_old_bundled(name, &mut meta);
            meta.kind == "interface"
        })
}

/// Bundled themes are never overwritten in the user's folder, so copies made by older versions
/// still carry the year-numbered names and no `kind`. A name the user changed is left alone.
fn upgrade_old_bundled(id: &str, meta: &mut ThemeMeta) {
    if id == "adwaita" {
        meta.kind = "interface".to_string();
    }
    let new = match (id, meta.name.as_str()) {
        ("army-green-2004", "2004 Army Green") => "Old VGUI",
        ("dark-grey-2010", "2010 Dark Grey") => "Classic",
        ("blue-black-2013", "2013 Blue Black") => "Classic Blue",
        _ => return,
    };
    meta.name = new.to_string();
}

/// List of the folder's files (path, modified time, size), used to detect changes.
pub type Snapshot = Vec<(PathBuf, Option<SystemTime>, u64)>;

pub fn snapshot(dir: &Path) -> Snapshot {
    let mut out = Vec::new();
    collect(dir, 0, &mut out);
    out.sort();
    out
}

fn collect(dir: &Path, depth: usize, out: &mut Snapshot) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if depth < SNAPSHOT_MAX_DEPTH {
                collect(&path, depth + 1, out);
            }
        } else if let Ok(meta) = fs::metadata(&path) {
            out.push((path, meta.modified().ok(), meta.len()));
        }
    }
}

/// Watches the selected themes and publishes their combined CSS through `tx`.
///
/// - When `active` changes (e.g. a theme is picked in the UI), it is loaded immediately; an empty selection removes the CSS.
/// - If `watch_files` is on, the theme is also reloaded when its files change (live reload).
/// - If a reload fails, the previous CSS is kept and a warning is logged.
pub async fn watch_active(
    themes_dir: PathBuf,
    active: watch::Receiver<Selection>,
    tx: watch::Sender<Option<Arc<ThemeContent>>>,
    watch_files: bool,
    shutdown: watch::Receiver<bool>,
) {
    watch_active_with(
        themes_dir,
        active,
        tx,
        watch_files,
        shutdown,
        RELOAD_POLL,
        RELOAD_SETTLE,
    )
    .await;
}

async fn watch_active_with(
    themes_dir: PathBuf,
    mut active: watch::Receiver<Selection>,
    tx: watch::Sender<Option<Arc<ThemeContent>>>,
    watch_files: bool,
    mut shutdown: watch::Receiver<bool>,
    poll: Duration,
    settle: Duration,
) {
    let mut ticker = interval(poll);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        let selection = active.borrow_and_update().clone();
        let outcome = publish_theme(&themes_dir, &selection, &tx);
        let dirs: Vec<PathBuf> = [&selection.interface, &selection.theme]
            .into_iter()
            .flatten()
            .filter_map(|n| watch_dir(&themes_dir, n))
            .collect();
        let snapshot_all = || dirs.iter().flat_map(|d| snapshot(d)).collect::<Snapshot>();
        let mut last = snapshot_all();
        let mut active_fixed = false;
        // A transient read error (e.g. an editor still holding the file) is retried a few times
        // even if the files do not change again.
        let mut retry = outcome == Publish::Retry;
        let mut retries = 0u8;

        loop {
            tokio::select! {
                _ = shutdown.changed() => return,
                changed = active.changed(), if !active_fixed => {
                    if changed.is_err() {
                        // The selection channel closed; keep watching the files.
                        active_fixed = true;
                        continue;
                    }
                    break;
                }
                _ = ticker.tick(), if watch_files && !dirs.is_empty() => {}
            }
            if dirs.is_empty() {
                continue;
            }
            if snapshot_all() == last {
                if !retry {
                    continue;
                }
            } else {
                retries = 0;
            }
            // Editors may write a file in pieces; wait for it to settle.
            sleep(settle).await;
            last = snapshot_all();
            let outcome = publish_theme(&themes_dir, &selection, &tx);
            retry = outcome == Publish::Retry && retries < MAX_RELOAD_RETRIES;
            retries = retries.saturating_add(1);
        }
    }
}

/// The folder to watch for `name`. A name that fails validation (it comes from the config) is not
/// watched: joining something like `..` would make the watcher scan arbitrary directories.
fn watch_dir(themes_dir: &Path, name: &str) -> Option<PathBuf> {
    validate_name(name).ok().map(|_| themes_dir.join(name))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Publish {
    Done,
    /// Loading failed with an I/O error that may be temporary.
    Retry,
}

/// Colors first, interface second, so the interface's shapes win over a color theme's.
fn compose(themes_dir: &Path, selection: &Selection) -> Result<ThemeContent, ThemeError> {
    let mut content = ThemeContent::default();
    if let Some(name) = &selection.theme {
        content = load(themes_dir, name)?.content();
    }
    if let Some(name) = &selection.interface {
        let interface = load(themes_dir, name)?.content();
        content.css.push_str(&interface.css);
        content.palette = content.palette.or(interface.palette);
    }
    Ok(content)
}

fn publish_theme(
    themes_dir: &Path,
    selection: &Selection,
    tx: &watch::Sender<Option<Arc<ThemeContent>>>,
) -> Publish {
    if *selection == Selection::default() {
        tx.send_if_modified(|current| current.take().is_some());
        return Publish::Done;
    }
    match compose(themes_dir, selection) {
        Ok(content) => {
            let bytes = content.css.len();
            let changed = tx.send_if_modified(|current| {
                if current.as_deref() == Some(&content) {
                    return false;
                }
                *current = Some(Arc::new(content));
                true
            });
            if changed {
                info!(?selection, bytes, "theme loaded");
            }
            Publish::Done
        }
        Err(e) => {
            warn!(?selection, error = %e, "failed to load theme; keeping the previous version");
            if matches!(e, ThemeError::Io { .. }) {
                Publish::Retry
            } else {
                Publish::Done
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    fn css_now(rx: &watch::Receiver<Option<Arc<ThemeContent>>>) -> Option<String> {
        rx.borrow().as_ref().map(|c| c.css.clone())
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn themes() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(THEMES_DIR_NAME);
        fs::create_dir_all(&dir).unwrap();
        (tmp, dir)
    }

    #[test]
    fn bundled_themes_are_seeded_without_overwriting_user_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("bundled");
        let user = tmp.path().join("user");
        for name in ["a", "b"] {
            fs::create_dir_all(bundled.join(name).join("sub")).unwrap();
            fs::write(
                bundled.join(name).join("theme.toml"),
                format!("name = \"{name}\""),
            )
            .unwrap();
            fs::write(bundled.join(name).join("sub").join("x.css"), "x{}").unwrap();
        }
        fs::create_dir_all(bundled.join("not-a-theme")).unwrap();
        fs::create_dir_all(user.join("a")).unwrap();
        fs::write(user.join("a").join("theme.toml"), "name = \"mine\"").unwrap();
        assert_eq!(seed_bundled(&bundled, &user), 1);
        assert_eq!(
            fs::read_to_string(user.join("a").join("theme.toml")).unwrap(),
            "name = \"mine\""
        );
        assert!(user.join("b").join("sub").join("x.css").is_file());
        assert!(!user.join("not-a-theme").exists());
        assert_eq!(seed_bundled(&bundled, &user), 0);
        assert_eq!(seed_bundled(&bundled, &bundled), 0);
        assert_eq!(seed_bundled(&tmp.path().join("missing"), &user), 0);
    }

    #[test]
    fn themes_dir_sits_next_to_config() {
        let p = themes_dir(Path::new("a/b/config.toml"));
        assert_eq!(p, Path::new("a/b").join(THEMES_DIR_NAME));
    }

    #[test]
    fn validates_names() {
        for ok in ["midnight", "AMOLED-black", "neon_2", "v1.2", "a"] {
            assert!(validate_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".hidden",
            "a/b",
            "a\\b",
            "..\\x",
            "C:",
            "a b",
            "ş",
            "x\0y",
            &"a".repeat(65),
        ] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn loads_default_css_without_manifest() {
        let (_tmp, dir) = themes();
        write(&dir, "plain/theme.css", "a{}");
        let theme = load(&dir, "plain").unwrap();
        assert_eq!(theme.id, "plain");
        assert_eq!(theme.css.trim(), "a{}");
        assert_eq!(theme.meta, ThemeMeta::default());
    }

    #[test]
    fn loads_manifest_and_concatenates_files_in_order() {
        let (_tmp, dir) = themes();
        write(
            &dir,
            "t/theme.toml",
            "name = \"T\"\nauthor = \"x\"\nfiles = [\"b.css\", \"sub/a.css\"]\n",
        );
        write(&dir, "t/b.css", "B{}");
        write(&dir, "t/sub/a.css", "A{}");
        let theme = load(&dir, "t").unwrap();
        assert_eq!(theme.meta.name, "T");
        assert_eq!(theme.css, "B{}\nA{}\n");
    }

    #[test]
    fn strips_utf8_bom() {
        let (_tmp, dir) = themes();
        write(&dir, "t/theme.css", "\u{feff}a{}");
        assert_eq!(load(&dir, "t").unwrap().css.trim(), "a{}");
    }

    #[test]
    fn manifest_with_bom_is_accepted() {
        let (_tmp, dir) = themes();
        write(&dir, "t/theme.toml", "\u{feff}name = \"T\"\n");
        write(&dir, "t/theme.css", "a{}");
        assert_eq!(load(&dir, "t").unwrap().meta.name, "T");
    }

    #[test]
    fn palette_only_theme_needs_no_css_file() {
        let (_tmp, dir) = themes();
        write(
            &dir,
            "p/theme.toml",
            "name = \"P\"\n[palette.surface]\nhue = 265.0\nsat = 0.3\n[palette.accent]\nhue = 180.0\n",
        );
        let theme = load(&dir, "p").unwrap();
        assert_eq!(theme.css, "");
        let palette = theme.meta.palette.as_ref().unwrap();
        assert_eq!(palette.surface.as_ref().unwrap().hue, Some(265.0));
        assert_eq!(palette.accent.as_ref().unwrap().hue, Some(180.0));
        assert_eq!(theme.content().palette, theme.meta.palette);
    }

    #[test]
    fn palette_theme_may_also_ship_css() {
        let (_tmp, dir) = themes();
        write(&dir, "p/theme.toml", "[palette.surface]\nsat = 0.0\n");
        write(&dir, "p/theme.css", "a{}");
        let theme = load(&dir, "p").unwrap();
        assert_eq!(theme.css.trim(), "a{}");
        assert!(theme.meta.palette.is_some());
    }

    #[test]
    fn layout_css_loads_after_theme_css_next_to_a_palette() {
        let (_tmp, dir) = themes();
        write(&dir, "p/theme.toml", "[palette.surface]\nsat = 0.0\n");
        write(&dir, "p/layout.css", "L{}");
        let theme = load(&dir, "p").unwrap();
        assert_eq!(theme.css, "L{}\n");
        write(&dir, "p/theme.css", "T{}");
        assert_eq!(load(&dir, "p").unwrap().css, "T{}\nL{}\n");
    }

    #[test]
    fn invalid_palette_values_are_rejected() {
        let (_tmp, dir) = themes();
        for bad in [
            "hue = 999.0",
            "sat = 2.0",
            "light_scale = 50.0",
            "light_offset = 3.0",
        ] {
            write(&dir, "p/theme.toml", &format!("[palette.surface]\n{bad}\n"));
            assert!(
                matches!(load(&dir, "p"), Err(ThemeError::InvalidFile { .. })),
                "{bad}"
            );
        }
    }

    #[test]
    fn bundled_themes_in_the_repository_are_valid() {
        let repo_themes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes");
        let entries = list(&repo_themes).unwrap();
        assert!(entries.len() >= 6, "bundled themes should be present");
        for entry in entries {
            assert!(entry.meta.is_ok(), "{}: {:?}", entry.id, entry.meta.err());
            let theme = load(&repo_themes, &entry.id).unwrap();
            assert!(
                theme.meta.palette.is_some() || !theme.css.is_empty(),
                "{} has no content",
                entry.id
            );
        }
    }

    #[test]
    fn remote_css_is_refused_and_old_bundled_names_are_replaced() {
        let (_tmp, dir) = themes();
        for (id, file, text) in [
            (
                "evil",
                "theme.css",
                "a{background:url(https://evil.example/x)}",
            ),
            ("dark-grey-2010", "theme.toml", "name = \"2010 Dark Grey\""),
            ("army-green-2004", "theme.toml", "name = \"My Green\""),
        ] {
            fs::create_dir_all(dir.join(id)).unwrap();
            fs::write(dir.join(id).join(file), text).unwrap();
        }
        assert!(matches!(
            load(&dir, "evil"),
            Err(ThemeError::InvalidFile { reason, .. }) if reason.contains("url()")
        ));
        let name = |id: &str| {
            let entry = list(&dir).unwrap().into_iter().find(|e| e.id == id);
            entry.unwrap().meta.unwrap().name
        };
        assert_eq!(name("dark-grey-2010"), "Classic");
        assert_eq!(name("army-green-2004"), "My Green");
    }

    fn pick(name: &str) -> Selection {
        Selection {
            theme: Some(name.to_string()),
            ..Selection::default()
        }
    }

    #[test]
    fn interface_and_color_theme_combine_with_the_interface_last() {
        let (_tmp, dir) = themes();
        write(&dir, "i/theme.toml", "kind = \"interface\"\n");
        write(&dir, "i/layout.css", "I{}");
        write(&dir, "c/theme.toml", "[palette.surface]\nsat = 0.0\n");
        write(&dir, "c/theme.css", "C{}");
        write(&dir, "adwaita/theme.css", "a{}");
        let selection = Selection {
            interface: Some("i".to_string()),
            theme: Some("c".to_string()),
        };
        let content = compose(&dir, &selection).unwrap();
        assert_eq!(content.css, "C{}\nI{}\n");
        assert!(content.palette.is_some());
        assert!(is_interface(&dir, "i"));
        assert!(
            is_interface(&dir, "adwaita"),
            "copies seeded by 0.1.5 have no kind"
        );
        assert!(!is_interface(&dir, "c"));
    }

    #[test]
    fn missing_theme_is_not_found() {
        let (_tmp, dir) = themes();
        assert!(matches!(
            load(&dir, "missing"),
            Err(ThemeError::NotFound { .. })
        ));
    }

    #[test]
    fn missing_css_file_is_reported() {
        let (_tmp, dir) = themes();
        fs::create_dir_all(dir.join("empty")).unwrap();
        assert!(matches!(
            load(&dir, "empty"),
            Err(ThemeError::InvalidFile { reason, .. }) if reason.contains("not found")
        ));
    }

    #[test]
    fn rejects_path_escapes_and_wrong_extensions() {
        let (tmp, dir) = themes();
        write(tmp.path(), "secret.css", "secret{}");
        write(&dir, "t/notes.txt", "x");
        let abs = tmp
            .path()
            .join("secret.css")
            .display()
            .to_string()
            .replace('\\', "/");

        for (files, why) in [
            ("../../secret.css", "parent dir"),
            ("sub/../../../secret.css", "parent dir"),
            (abs.as_str(), "absolute"),
            ("notes.txt", "extension"),
            ("", "empty"),
        ] {
            write(&dir, "t/theme.toml", &format!("files = [\"{files}\"]\n"));
            assert!(
                matches!(load(&dir, "t"), Err(ThemeError::InvalidFile { .. })),
                "{why}: {files}"
            );
        }
    }

    #[test]
    fn rejects_invalid_manifest() {
        let (_tmp, dir) = themes();
        write(&dir, "t/theme.toml", "files = [");
        assert!(matches!(load(&dir, "t"), Err(ThemeError::Manifest { .. })));
    }

    #[test]
    fn rejects_oversized_css() {
        let (_tmp, dir) = themes();
        write(&dir, "t/theme.css", &"a".repeat(MAX_CSS_BYTES + 1));
        assert!(matches!(load(&dir, "t"), Err(ThemeError::TooLarge { .. })));
    }

    #[test]
    fn rejects_non_utf8_css() {
        let (_tmp, dir) = themes();
        fs::create_dir_all(dir.join("t")).unwrap();
        fs::write(dir.join("t/theme.css"), [0xff, 0xfe, 0xfd]).unwrap();
        assert!(matches!(
            load(&dir, "t"),
            Err(ThemeError::InvalidFile { reason, .. }) if reason.contains("UTF-8")
        ));
    }

    #[test]
    fn lists_sorted_and_skips_invalid_names_and_files() {
        let (_tmp, dir) = themes();
        write(&dir, "zeta/theme.css", "");
        write(&dir, "alpha/theme.toml", "name = \"Alpha\"\n");
        write(&dir, "broken/theme.toml", "files = [");
        write(&dir, ".hidden/theme.css", "");
        write(&dir, "file.txt", "");

        let list = list(&dir).unwrap();
        let ids: Vec<_> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["alpha", "broken", "zeta"]);
        assert_eq!(list[0].meta.as_ref().unwrap().name, "Alpha");
        assert!(list[1].meta.is_err());
    }

    #[test]
    fn listing_missing_dir_is_empty() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(list(&tmp.path().join("missing")).unwrap().is_empty());
    }

    #[tokio::test]
    async fn watch_active_loads_publishes_changes_and_keeps_last_good_css_on_errors() {
        let (_tmp, dir) = themes();
        write(&dir, "t/theme.css", "a{}");
        let (active_tx, active_rx) = watch::channel(pick("t"));
        let (tx, mut rx) = watch::channel::<Option<Arc<ThemeContent>>>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(watch_active_with(
            dir.clone(),
            active_rx,
            tx,
            true,
            stop_rx,
            Duration::from_millis(20),
            Duration::from_millis(20),
        ));

        // Initial load
        timeout(Duration::from_secs(5), async {
            while rx.borrow_and_update().is_none() {
                rx.changed().await.unwrap();
            }
        })
        .await
        .expect("initial CSS should be published");
        assert_eq!(css_now(&rx).as_deref(), Some("a{}\n"));
        sleep(Duration::from_millis(150)).await;

        write(&dir, "t/theme.css", "b{}");
        timeout(Duration::from_secs(5), rx.changed())
            .await
            .expect("change should be published")
            .unwrap();
        assert_eq!(css_now(&rx).as_deref(), Some("b{}\n"));

        // Broken manifest: the previous CSS is kept and nothing is published.
        write(&dir, "t/theme.toml", "files = [");
        let nothing = timeout(Duration::from_millis(400), rx.changed()).await;
        assert!(nothing.is_err(), "nothing should be published on error");
        assert_eq!(css_now(&rx).as_deref(), Some("b{}\n"));

        // Once fixed, it is published again.
        write(&dir, "t/theme.toml", "files = [\"theme.css\"]\n");
        write(&dir, "t/theme.css", "c{}");
        timeout(Duration::from_secs(5), rx.changed())
            .await
            .expect("fix should be published")
            .unwrap();
        assert_eq!(css_now(&rx).as_deref(), Some("c{}\n"));

        // Switch to another theme, then remove the theme.
        write(&dir, "u/theme.css", "u{}");
        active_tx.send(pick("u")).unwrap();
        timeout(Duration::from_secs(5), rx.changed())
            .await
            .expect("theme switch should be published")
            .unwrap();
        assert_eq!(css_now(&rx).as_deref(), Some("u{}\n"));

        active_tx.send(Selection::default()).unwrap();
        timeout(Duration::from_secs(5), rx.changed())
            .await
            .expect("removal should be published")
            .unwrap();
        assert_eq!(*rx.borrow(), None);

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn watch_dir_rejects_unsafe_names() {
        let base = Path::new("themes");
        assert_eq!(watch_dir(base, "ok"), Some(base.join("ok")));
        for bad in ["..", "../..", "a/b", "a\\b", "", ".hidden"] {
            assert_eq!(watch_dir(base, bad), None, "{bad}");
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn watch_active_retries_when_the_file_is_temporarily_locked() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_tmp, dir) = themes();
        write(&dir, "t/theme.css", "a{}");
        // Hold the file exclusively (no sharing), like an editor or antivirus scan would.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(dir.join("t/theme.css"))
            .unwrap();
        let (_active_tx, active_rx) = watch::channel(pick("t"));
        let (tx, mut rx) = watch::channel::<Option<Arc<ThemeContent>>>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(watch_active_with(
            dir.clone(),
            active_rx,
            tx,
            true,
            stop_rx,
            Duration::from_millis(20),
            Duration::from_millis(20),
        ));

        sleep(Duration::from_millis(150)).await;
        assert!(css_now(&rx).is_none(), "locked file cannot be loaded yet");
        // Release the lock without changing the file: only the retry can pick it up.
        drop(lock);
        timeout(Duration::from_secs(5), rx.changed())
            .await
            .expect("the reload should be retried after the lock is released")
            .unwrap();
        assert_eq!(css_now(&rx).as_deref(), Some("a{}\n"));

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn watch_active_without_file_watching_still_follows_selection() {
        let (_tmp, dir) = themes();
        write(&dir, "t/theme.css", "a{}");
        let (active_tx, active_rx) = watch::channel(Selection::default());
        let (tx, mut rx) = watch::channel::<Option<Arc<ThemeContent>>>(None);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(watch_active_with(
            dir.clone(),
            active_rx,
            tx,
            false,
            stop_rx,
            Duration::from_millis(20),
            Duration::from_millis(20),
        ));

        active_tx.send(pick("t")).unwrap();
        timeout(Duration::from_secs(5), rx.changed())
            .await
            .expect("selected theme should be published")
            .unwrap();
        assert_eq!(css_now(&rx).as_deref(), Some("a{}\n"));

        // File changes are not watched.
        sleep(Duration::from_millis(100)).await;
        write(&dir, "t/theme.css", "b{}");
        let nothing = timeout(Duration::from_millis(300), rx.changed()).await;
        assert!(nothing.is_err());

        stop_tx.send(true).unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }
}
