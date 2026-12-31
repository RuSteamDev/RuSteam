//! Settings export and import as one zip: `config.toml` plus the theme folders.
//!
//! Secrets and machine paths are never exported. An imported zip is untrusted: names are checked,
//! sizes are limited, CSS goes through the sanitizer and existing theme files are never replaced.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use rusteam_injector::style::{check_untrusted, MAX_CSS_BYTES};
use zip::write::SimpleFileOptions;

use crate::config::Config;
use crate::theme;

const MAX_ENTRIES: usize = 500;
const MAX_TOTAL: usize = 16 * 1024 * 1024;

fn theme_file_name(name: &str) -> bool {
    let plain = !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_. ".contains(c));
    plain && (name.ends_with(".css") || name.ends_with(".toml"))
}

pub fn export(config: &Config, themes_dir: &Path, dest: &Path) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("export_failed|{e}");
    let mut config = config.clone();
    config.sgdb.api_key = None;
    config.backup.dir = None;
    config.backup.auto = false;
    config.general.steam_path = None;
    let file = fs::File::create(dest).map_err(|e| fail(&e))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    let mut add = |name: &str, bytes: &[u8]| -> Result<(), String> {
        zip.start_file(name, options).map_err(|e| fail(&e))?;
        zip.write_all(bytes).map_err(|e| fail(&e))
    };
    let text = toml::to_string_pretty(&config).map_err(|e| fail(&e))?;
    add("config.toml", text.as_bytes())?;
    for entry in theme::list(themes_dir).map_err(|e| fail(&e))? {
        let dir = themes_dir.join(&entry.id);
        for file in fs::read_dir(dir).map_err(|e| fail(&e))? {
            let file = file.map_err(|e| fail(&e))?;
            let name = file.file_name().to_string_lossy().into_owned();
            if theme_file_name(&name) && file.file_type().is_ok_and(|t| t.is_file()) {
                let bytes = fs::read(file.path()).map_err(|e| fail(&e))?;
                add(&format!("themes/{}/{name}", entry.id), &bytes)?;
            }
        }
    }
    zip.finish().map_err(|e| fail(&e))?;
    Ok(())
}

/// A fully validated import, not yet written anywhere.
pub struct Bundle {
    config: Config,
    themes: BTreeMap<String, Vec<(String, Vec<u8>)>>,
}

pub fn read(path: &Path) -> Result<Bundle, String> {
    let bad = || "import_invalid".to_string();
    let file = fs::File::open(path).map_err(|_| bad())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| bad())?;
    if zip.len() > MAX_ENTRIES {
        return Err(bad());
    }
    let mut config = None;
    let mut themes: BTreeMap<String, Vec<(String, Vec<u8>)>> = BTreeMap::new();
    let mut total = 0;
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|_| bad())?;
        let name = entry.name().map_err(|_| bad())?.into_owned();
        let mut bytes = Vec::new();
        entry
            .take(MAX_CSS_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| bad())?;
        total += bytes.len();
        if bytes.len() > MAX_CSS_BYTES || total > MAX_TOTAL {
            return Err(bad());
        }
        let parts: Vec<&str> = name.split('/').collect();
        match parts.as_slice() {
            ["config.toml"] => {
                let text = String::from_utf8(bytes).map_err(|_| bad())?;
                config = Some(toml::from_str::<Config>(&text).map_err(|_| bad())?);
            }
            ["themes", id, file] if theme::validate_name(id).is_ok() && theme_file_name(file) => {
                if file.ends_with(".css") {
                    let css = std::str::from_utf8(&bytes).map_err(|_| bad())?;
                    check_untrusted(css).map_err(|_| "import_unsafe_css".to_string())?;
                }
                themes
                    .entry(id.to_string())
                    .or_default()
                    .push((file.to_string(), bytes));
            }
            _ => return Err(bad()),
        }
    }
    Ok(Bundle {
        config: config.ok_or_else(bad)?,
        themes,
    })
}

impl Bundle {
    /// Adds missing theme files. A theme that differs from an installed one is left alone;
    /// returns how many were skipped for that reason.
    pub fn write_themes(&self, themes_dir: &Path) -> Result<usize, String> {
        let mut skipped = 0;
        for (id, files) in &self.themes {
            let dir = themes_dir.join(id);
            let differs = files.iter().any(|(name, bytes)| {
                let path = dir.join(name);
                path.exists() && fs::read(path).map_or(true, |old| old != *bytes)
            });
            if differs {
                skipped += 1;
                continue;
            }
            let fail = |e| format!("import_failed|{e}");
            fs::create_dir_all(&dir).map_err(fail)?;
            for (name, bytes) in files {
                if !dir.join(name).exists() {
                    fs::write(dir.join(name), bytes).map_err(fail)?;
                }
            }
        }
        Ok(skipped)
    }

    /// Copies the portable preferences. Paths, the debug port, compatibility overrides and keys
    /// stay as they are on this PC.
    pub fn apply(&self, config: &mut Config, themes_dir: &Path) {
        let from = &self.config;
        let usable =
            |name: &Option<String>| name.clone().filter(|n| theme::load(themes_dir, n).is_ok());
        config.theme.active = usable(&from.theme.active);
        config.theme.interface = usable(&from.theme.interface);
        config.performance = from.performance.clone();
        config.ui.language = from.ui.language_or_default().to_string();
        config.ui.hide_whats_new = from.ui.hide_whats_new;
        config.ui.show_hltb = from.ui.show_hltb;
        config.ui.show_fps = from.ui.show_fps;
        config.shortcuts = from.shortcuts.clone();
        config.downloads = from.downloads.clone();
        config.updates = from.updates.clone();
        config.launch = from.launch.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_of(dir: &Path, entries: &[(&str, &str)]) -> std::path::PathBuf {
        let path = dir.join("in.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, text) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn round_trip_drops_secrets_and_keeps_local_themes() {
        let tmp = tempfile::tempdir().unwrap();
        let themes = tmp.path().join("themes");
        fs::create_dir_all(themes.join("mine")).unwrap();
        fs::write(themes.join("mine").join("theme.css"), "a{}").unwrap();
        let mut config = Config::default();
        config.sgdb.api_key = Some("SECRET".into());
        config.theme.active = Some("mine".into());
        config.performance.potato_mode = true;
        let zip = tmp.path().join("out.zip");
        export(&config, &themes, &zip).unwrap();

        let bundle = read(&zip).unwrap();
        assert_eq!(bundle.config.sgdb.api_key, None);
        let other = tmp.path().join("other");
        assert_eq!(bundle.write_themes(&other).unwrap(), 0);
        let mut here = Config::default();
        here.sgdb.api_key = Some("MINE".into());
        bundle.apply(&mut here, &other);
        assert!(here.performance.potato_mode);
        assert_eq!(here.theme.active.as_deref(), Some("mine"));
        assert_eq!(here.sgdb.api_key.as_deref(), Some("MINE"));

        fs::write(other.join("mine").join("theme.css"), "b{}").unwrap();
        assert_eq!(bundle.write_themes(&other).unwrap(), 1);
        let kept = fs::read_to_string(other.join("mine").join("theme.css")).unwrap();
        assert_eq!(kept, "b{}");
    }

    #[test]
    fn hostile_zips_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        for entry in [
            ("themes/../x.css", "a{}"),
            ("themes/a/../../x.css", "a{}"),
            ("themes/a/run.exe", "MZ"),
            (
                "themes/a/theme.css",
                "@import url(https://evil.example/x.css);",
            ),
            ("other.txt", ""),
        ] {
            let zip = zip_of(tmp.path(), &[("config.toml", ""), entry]);
            assert!(read(&zip).is_err(), "{}", entry.0);
        }
        assert!(read(&zip_of(tmp.path(), &[])).is_err());
    }
}
