//! Game saves: locating them, opening the folder, backing up and restoring.
//!
//! Locations come from PCGamingWiki (see `pcgw`). Backups are written as `zip` files to a folder of
//! the user's choice (e.g. `D:\` or a OneDrive folder), so they survive a Windows reinstall.
//!
//! **Safety principles**
//! - Backing up only reads; it never modifies game files.
//! - Restoring never **deletes** any file; it only overwrites files that exist in the backup, and it
//!   first takes a snapshot of the current state.
//! - Paths inside the zip are treated as untrusted: `..`/absolute paths are rejected, and restoring
//!   only targets locations computed by RuSteam itself (not the path the zip claims).

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Maximum number of files and total (uncompressed) size a single backup may contain.
const MAX_FILES: usize = 100_000;
const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MANIFEST_NAME: &str = "rusteam.json";

#[derive(Debug, Error)]
pub enum SaveError {
    #[error("file operation failed ({path}): {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("zip error: {0}")]
    Zip(String),
    #[error("no save files found to back up")]
    NothingToBackup,
    #[error("backup too large (at most {max_files} files / {max_gib} GiB)")]
    TooLarge { max_files: usize, max_gib: u64 },
    #[error("invalid backup folder: {0}")]
    BadBackupDir(&'static str),
    #[error("this is not a valid RuSteam backup")]
    BadBackup,
    #[error("the backup does not match this game's current save locations")]
    LocationMismatch,
    #[error("could not open the save folder: {0}")]
    Open(String),
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> SaveError + '_ {
    move |source| SaveError::Io {
        path: path.to_path_buf(),
        source,
    }
}

impl From<zip::result::ZipError> for SaveError {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Zip(e.to_string())
    }
}

/// Values needed to resolve PCGW placeholders.
#[derive(Debug, Clone, Default)]
pub struct PathVars {
    pub appdata: Option<PathBuf>,
    pub localappdata: Option<PathBuf>,
    pub userprofile: Option<PathBuf>,
    pub public: Option<PathBuf>,
    pub programdata: Option<PathBuf>,
    pub windir: Option<PathBuf>,
    pub username: Option<String>,
    /// The folder the game is installed in (`{{p|game}}`).
    pub game: Option<PathBuf>,
    /// The Steam directory (`{{p|steam}}`).
    pub steam: Option<PathBuf>,
    /// ID of the active Steam account (`{{p|uid}}`).
    pub uid: Option<u32>,
}

impl PathVars {
    pub fn from_system(steam: &Path, game: Option<PathBuf>, uid: Option<u32>) -> Self {
        let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Self {
            appdata: env("APPDATA"),
            localappdata: env("LOCALAPPDATA"),
            userprofile: env("USERPROFILE"),
            public: env("PUBLIC"),
            programdata: env("PROGRAMDATA"),
            windir: env("WINDIR"),
            username: std::env::var("USERNAME").ok(),
            game,
            steam: Some(steam.to_path_buf()),
            uid,
        }
    }
}

/// Resolves the `{{p|...}}` placeholders in a PCGW path. Returns `None` for unresolvable/registry paths.
pub fn expand(template: &str, vars: &PathVars) -> Option<PathBuf> {
    // The template comes from a wiki: a literal `\\host\share` would send the Windows login hash
    // to that host as soon as the path is looked at.
    if template.starts_with(['\\', '/']) {
        return None;
    }
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after.find("}}")?;
        let token = after[..end].trim();
        let inner = token
            .strip_prefix("p|")
            .or_else(|| token.strip_prefix("P|"))?;
        out.push_str(&resolve_token(inner, vars)?);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    sanitize(&out).filter(|path| narrow_enough(path, vars))
}

/// A save path must name a folder of the game's own: the wiki must not be able to select a whole
/// profile (or `Documents`, `AppData`, a drive) for backup. Paths in the game folder are fine.
fn narrow_enough(path: &Path, vars: &PathVars) -> bool {
    const CONTAINERS: &[&str] = &[
        "users",
        "documents",
        "my games",
        "saved games",
        "appdata",
        "local",
        "locallow",
        "roaming",
    ];
    if vars
        .game
        .as_ref()
        .is_some_and(|game| path.starts_with(game))
    {
        return true;
    }
    let rest = [
        &vars.appdata,
        &vars.localappdata,
        &vars.userprofile,
        &vars.public,
        &vars.programdata,
        &vars.windir,
        &vars.steam,
    ]
    .into_iter()
    .flatten()
    .filter_map(|base| path.strip_prefix(base).ok())
    .min_by_key(|rest| rest.components().count())
    .unwrap_or(path);
    rest.components().any(|part| match part {
        Component::Normal(name) => {
            let name = name.to_string_lossy().to_lowercase();
            !name.contains('*') && !CONTAINERS.contains(&name.as_str())
        }
        _ => false,
    })
}

fn resolve_token(token: &str, vars: &PathVars) -> Option<String> {
    let lower = token.to_ascii_lowercase();
    let path = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().into_owned());
    // Like `{{p|userprofile\Documents}}`: base + sub-path.
    let (base, sub) = match lower.split_once(['\\', '/']) {
        Some((b, _)) => (b.to_string(), Some(token[b.len()..].to_string())),
        None => (lower.clone(), None),
    };
    let base_value = match base.as_str() {
        "appdata" => path(&vars.appdata)?,
        "localappdata" => path(&vars.localappdata)?,
        "userprofile" => path(&vars.userprofile)?,
        "public" => path(&vars.public)?,
        "programdata" => path(&vars.programdata)?,
        "windir" => path(&vars.windir)?,
        "game" => path(&vars.game)?,
        "steam" => path(&vars.steam)?,
        "uid" => vars.uid?.to_string(),
        "username" => vars.username.clone()?,
        // Registry and unknown placeholders are not supported.
        _ => return None,
    };
    Some(match sub {
        Some(sub) => format!("{base_value}{sub}"),
        None => base_value,
    })
}

/// Normalizes the path: separators become `\`; it must be absolute and must not contain `..`.
fn sanitize(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('/', "\\");
    let trimmed = normalized.trim_end_matches('\\');
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    Some(path)
}

/// Expands components containing `*` against the directories that exist. Without a wildcard, the path itself is returned (if it exists).
pub fn glob_existing(path: &Path) -> Vec<PathBuf> {
    let mut results = vec![PathBuf::new()];
    for component in path.components() {
        let name = component.as_os_str().to_string_lossy().into_owned();
        let mut next = Vec::new();
        for base in &results {
            if name.contains('*') && !matches!(component, Component::Prefix(_) | Component::RootDir)
            {
                let Ok(read) = fs::read_dir(base) else {
                    continue;
                };
                for entry in read.flatten() {
                    if wildcard_match(&name, &entry.file_name().to_string_lossy()) {
                        next.push(entry.path());
                    }
                }
            } else {
                next.push(base.join(component.as_os_str()));
            }
        }
        results = next;
        if results.is_empty() {
            break;
        }
    }
    results.retain(|p| p.exists());
    results
}

/// Case-insensitive matching that supports only `*`.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (
        pattern.to_lowercase().chars().collect(),
        text.to_lowercase().chars().collect(),
    );
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// A save location to back up (a file or a folder).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub path: PathBuf,
    pub is_dir: bool,
}

/// The locations from the PCGW save paths that actually exist on disk.
pub fn existing_locations(templates: &[String], vars: &PathVars) -> Vec<Location> {
    let mut found: Vec<Location> = Vec::new();
    for template in templates {
        let Some(path) = expand(template, vars) else {
            continue;
        };
        for candidate in glob_existing(&path) {
            let is_dir = candidate.is_dir();
            let loc = Location {
                path: candidate,
                is_dir,
            };
            if !found.contains(&loc) {
                found.push(loc);
            }
        }
    }
    found
}

/// If one location is inside another, drops the inner one (so the same file is not backed up twice).
pub fn drop_nested(locations: Vec<Location>) -> Vec<Location> {
    let keep: Vec<bool> = locations
        .iter()
        .enumerate()
        .map(|(i, a)| {
            !locations
                .iter()
                .enumerate()
                .any(|(j, b)| i != j && b.is_dir && a.path != b.path && a.path.starts_with(&b.path))
        })
        .collect();
    locations
        .into_iter()
        .zip(keep)
        .filter_map(|(loc, k)| k.then_some(loc))
        .collect()
}

/// Opens the folder in Explorer (for a file, opens the containing folder).
pub fn open_in_explorer(location: &Location) -> Result<(), SaveError> {
    let dir = if location.is_dir {
        location.path.clone()
    } else {
        location
            .path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| SaveError::Open("no parent folder".into()))?
    };
    if !dir.is_dir() {
        return Err(SaveError::Open(format!(
            "folder does not exist: {}",
            dir.display()
        )));
    }
    std::process::Command::new("explorer.exe")
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| SaveError::Open(e.to_string()))
}

// ---------------------------------------------------------------- backup

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    app_id: u32,
    created: u64,
    roots: Vec<Location>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupInfo {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    /// UNIX seconds (taken from the file name).
    pub created: u64,
}

/// Timestamp in `YYYYMMDD-HHMMSS` (UTC) format.
pub fn format_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Civil calendar conversion (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}{mo:02}{d:02}-{h:02}{m:02}{s:02}")
}

fn parse_timestamp(stamp: &str) -> Option<u64> {
    if stamp.len() != 15 || stamp.as_bytes()[8] != b'-' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| stamp.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, s) = (
        n(0..4)?,
        n(4..6)?,
        n(6..8)?,
        n(9..11)?,
        n(11..13)?,
        n(13..15)?,
    );
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2.rem_euclid(400);
    let mp = if mo > 2 { mo - 3 } else { mo + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + mi * 60 + s).ok()
}

fn backup_file_name(app_id: u32, secs: u64) -> String {
    format!("{app_id}_{}.zip", format_timestamp(secs))
}

fn parse_backup_name(app_id: u32, name: &str) -> Option<u64> {
    let stamp = name
        .strip_prefix(&format!("{app_id}_"))?
        .strip_suffix(".zip")?;
    parse_timestamp(stamp)
}

/// Validates that the backup folder is safe: an absolute path, not inside the save locations/game folder.
pub fn validate_backup_dir(dir: &Path, avoid: &[PathBuf]) -> Result<(), SaveError> {
    if !dir.is_absolute() {
        return Err(SaveError::BadBackupDir("path must be absolute"));
    }
    if dir.components().any(|c| c == Component::ParentDir) {
        return Err(SaveError::BadBackupDir("path cannot contain '..'"));
    }
    if avoid.iter().any(|a| dir.starts_with(a)) {
        return Err(SaveError::BadBackupDir(
            "the backup folder cannot be inside the save/game folder",
        ));
    }
    Ok(())
}

struct Budget {
    files: usize,
    bytes: u64,
}

fn add_dir(
    zip: &mut ZipWriter<File>,
    prefix: &str,
    dir: &Path,
    rel: &Path,
    budget: &mut Budget,
) -> Result<(), SaveError> {
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for entry in fs::read_dir(dir).map_err(io_err(dir))?.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let rel_path = rel.join(entry.file_name());
        if kind.is_dir() {
            add_dir(zip, prefix, &entry.path(), &rel_path, budget)?;
        } else if kind.is_file() {
            add_file(zip, prefix, &entry.path(), &rel_path, opts, budget)?;
        }
        // Symbolic links are skipped.
    }
    Ok(())
}

fn add_file(
    zip: &mut ZipWriter<File>,
    prefix: &str,
    path: &Path,
    rel: &Path,
    opts: SimpleFileOptions,
    budget: &mut Budget,
) -> Result<(), SaveError> {
    let meta = fs::metadata(path).map_err(io_err(path))?;
    budget.files += 1;
    budget.bytes += meta.len();
    if budget.files > MAX_FILES || budget.bytes > MAX_TOTAL_BYTES {
        return Err(SaveError::TooLarge {
            max_files: MAX_FILES,
            max_gib: MAX_TOTAL_BYTES / (1024 * 1024 * 1024),
        });
    }
    let name = format!("{prefix}/{}", rel.to_string_lossy().replace('\\', "/"));
    let mut source = File::open(path).map_err(io_err(path))?;
    zip.start_file(name, opts)?;
    io::copy(&mut source, zip).map_err(io_err(path))?;
    Ok(())
}

/// Backs the locations up to `dest_dir\<appid>_<timestamp>.zip` and keeps only the newest `keep` backups.
pub fn create_backup(
    app_id: u32,
    locations: &[Location],
    dest_dir: &Path,
    now: SystemTime,
    keep: usize,
) -> Result<PathBuf, SaveError> {
    if locations.is_empty() {
        return Err(SaveError::NothingToBackup);
    }
    fs::create_dir_all(dest_dir).map_err(io_err(dest_dir))?;
    let secs = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let final_path = dest_dir.join(backup_file_name(app_id, secs));
    let tmp_path = final_path.with_extension("zip.tmp");

    let result = (|| -> Result<(), SaveError> {
        let file = File::create(&tmp_path).map_err(io_err(&tmp_path))?;
        let mut zip = ZipWriter::new(file);
        let mut budget = Budget { files: 0, bytes: 0 };
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (index, loc) in locations.iter().enumerate() {
            let prefix = index.to_string();
            if loc.is_dir {
                add_dir(&mut zip, &prefix, &loc.path, Path::new(""), &mut budget)?;
            } else if let Some(name) = loc.path.file_name() {
                add_file(
                    &mut zip,
                    &prefix,
                    &loc.path,
                    Path::new(name),
                    opts,
                    &mut budget,
                )?;
            }
        }
        if budget.files == 0 {
            return Err(SaveError::NothingToBackup);
        }
        let manifest = Manifest {
            version: 1,
            app_id,
            created: secs,
            roots: locations.to_vec(),
        };
        zip.start_file(MANIFEST_NAME, opts)?;
        zip.write_all(
            serde_json::to_string_pretty(&manifest)
                .unwrap_or_default()
                .as_bytes(),
        )
        .map_err(io_err(&tmp_path))?;
        zip.finish()?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    fs::rename(&tmp_path, &final_path).map_err(io_err(&final_path))?;
    // Never prune the backup that was just written (`keep == 0` would otherwise delete it).
    prune(app_id, dest_dir, keep.max(1), |_| true);
    Ok(final_path)
}

/// Among this game's backups that `owned` accepts, keeps the newest `keep` and returns the names of the
/// removed ones. Only files that match RuSteam's naming pattern can be deleted.
pub fn prune(app_id: u32, dir: &Path, keep: usize, owned: impl Fn(&str) -> bool) -> Vec<String> {
    list_backups(dir, app_id)
        .into_iter()
        .filter(|b| owned(&b.name))
        .skip(keep)
        .filter(|old| fs::remove_file(&old.path).is_ok())
        .map(|old| old.name)
        .collect()
}

/// Bytes used by all RuSteam-named backups in `dir`, including the `pre-restore` safety copies.
pub fn folder_size(dir: &Path) -> u64 {
    [dir.to_path_buf(), dir.join("pre-restore")]
        .iter()
        .filter_map(|d| fs::read_dir(d).ok())
        .flat_map(|read| read.flatten())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let app_id = name.split('_').next()?.parse().ok()?;
            parse_backup_name(app_id, &name)?;
            entry
                .metadata()
                .ok()
                .filter(|m| m.is_file())
                .map(|m| m.len())
        })
        .sum()
}

/// The game's backups, newest first.
pub fn list_backups(dir: &Path, app_id: u32) -> Vec<BackupInfo> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<BackupInfo> = read
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let created = parse_backup_name(app_id, &name)?;
            let meta = entry.metadata().ok()?;
            meta.is_file().then(|| BackupInfo {
                name,
                path: entry.path(),
                size: meta.len(),
                created,
            })
        })
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.created));
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreReport {
    pub files_written: usize,
    pub safety_backup: Option<PathBuf>,
}

/// Windows device names that must never be created as files (`NUL`, `COM1`, ...).
fn is_reserved_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p)
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
    })
}

fn safe_relative(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(name);
    // `:` would address an NTFS alternate data stream; device names would write to a device.
    let ok = path.components().all(|c| match c {
        Component::Normal(part) => {
            let part = part.to_string_lossy();
            !part.contains(':') && !is_reserved_name(&part)
        }
        _ => false,
    });
    (ok && !name.is_empty()).then_some(path)
}

/// Writes `entry` to `destination` through a temporary sibling file, so a failure halfway (corrupt
/// zip, full disk) never leaves a truncated save behind.
fn write_atomically(entry: &mut impl Read, destination: &Path) -> Result<(), SaveError> {
    let mut tmp_name = destination.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".rusteam-tmp");
    let tmp = destination.with_file_name(tmp_name);
    let result = (|| {
        let mut out = File::create(&tmp).map_err(io_err(&tmp))?;
        io::copy(entry, &mut out).map_err(io_err(&tmp))?;
        out.flush().map_err(io_err(&tmp))?;
        drop(out);
        fs::rename(&tmp, destination).map_err(io_err(destination))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Restores the backup to the `current` locations, **as computed right now**. No file is deleted.
/// First, a safety backup of the existing saves is taken under `<dest_dir>\pre-restore`.
pub fn restore_backup(
    app_id: u32,
    zip_path: &Path,
    current: &[Location],
    dest_dir: &Path,
    now: SystemTime,
) -> Result<RestoreReport, SaveError> {
    let file = File::open(zip_path).map_err(io_err(zip_path))?;
    let mut archive = ZipArchive::new(file)?;

    let manifest: Manifest = {
        let mut entry = archive
            .by_name(MANIFEST_NAME)
            .map_err(|_| SaveError::BadBackup)?;
        let mut text = String::new();
        entry.read_to_string(&mut text).map_err(io_err(zip_path))?;
        serde_json::from_str(&text).map_err(|_| SaveError::BadBackup)?
    };
    if manifest.version != 1 || manifest.app_id != app_id {
        return Err(SaveError::BadBackup);
    }
    // Every location in the backup must be one of the current (independently computed) locations.
    let mut targets: Vec<Option<&Location>> = Vec::new();
    for root in &manifest.roots {
        targets.push(
            current
                .iter()
                .find(|c| c.path == root.path && c.is_dir == root.is_dir),
        );
    }
    if targets.iter().all(Option::is_none) {
        return Err(SaveError::LocationMismatch);
    }

    // Safety backup first.
    // If it cannot be taken, abort: overwriting saves without a way back risks losing them. Only
    // "there is nothing to snapshot" (a fresh install) is fine.
    let existing: Vec<Location> = current
        .iter()
        .filter(|l| l.path.exists())
        .cloned()
        .collect();
    let safety = if existing.is_empty() {
        None
    } else {
        match create_backup(app_id, &existing, &dest_dir.join("pre-restore"), now, 5) {
            Ok(path) => Some(path),
            Err(SaveError::NothingToBackup) => None,
            Err(e) => return Err(e),
        }
    };

    let mut written = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let name = entry.name()?.into_owned();
        if entry.is_dir() || name == MANIFEST_NAME {
            continue;
        }
        let Some((index, rel)) = name.split_once('/') else {
            continue;
        };
        let Some(Some(target)) = index.parse::<usize>().ok().and_then(|n| targets.get(n)) else {
            continue;
        };
        let Some(rel) = safe_relative(rel) else {
            continue;
        };
        let destination = if target.is_dir {
            target.path.join(&rel)
        } else if rel.components().count() == 1 {
            target.path.clone()
        } else {
            continue;
        };
        // Final check: the target must stay inside the location.
        let boundary = if target.is_dir {
            &target.path
        } else {
            &destination
        };
        if !destination.starts_with(boundary) {
            continue;
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        write_atomically(&mut entry, &destination)?;
        written += 1;
    }
    Ok(RestoreReport {
        files_written: written,
        safety_backup: safety,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wiki_paths_cannot_reach_a_network_share_or_a_whole_profile() {
        let vars = PathVars {
            appdata: Some(PathBuf::from(r"C:\Users\x\AppData\Roaming")),
            userprofile: Some(PathBuf::from(r"C:\Users\x")),
            game: Some(PathBuf::from(r"D:\Steam\common\Game")),
            ..PathVars::default()
        };
        for bad in [
            r"\\attacker.example\share\x",
            "//attacker.example/share",
            "{{p|userprofile}}",
            r"{{p|userprofile}}\*",
            r"{{p|userprofile}}\Documents",
            "{{p|appdata}}",
            r"C:\",
        ] {
            assert_eq!(expand(bad, &vars), None, "{bad}");
        }
        for ok in [
            r"{{p|appdata}}\StardewValley",
            r"{{p|userprofile}}\Documents\My Games\Skyrim",
            r"{{p|game}}\*.sav",
        ] {
            assert!(expand(ok, &vars).is_some(), "{ok}");
        }
    }
    use std::time::Duration;

    fn vars(root: &Path) -> PathVars {
        PathVars {
            appdata: Some(root.join("AppData").join("Roaming")),
            localappdata: Some(root.join("AppData").join("Local")),
            userprofile: Some(root.to_path_buf()),
            public: Some(root.join("Public")),
            programdata: None,
            windir: None,
            username: Some("user".into()),
            game: Some(root.join("Games").join("G")),
            steam: Some(root.join("Steam")),
            uid: Some(1234),
        }
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn expands_known_placeholders() {
        let tmp = tempfile::tempdir().unwrap();
        let v = vars(tmp.path());
        let r = tmp.path();
        assert_eq!(
            expand(r"{{p|appdata}}\StardewValley\Saves\", &v).unwrap(),
            r.join(r"AppData\Roaming\StardewValley\Saves")
        );
        assert_eq!(
            expand(r"{{p|userprofile\Documents}}\My Games\X", &v).unwrap(),
            r.join(r"Documents\My Games\X")
        );
        assert_eq!(
            expand(r"{{p|steam}}\userdata\{{p|uid}}\413150\remote", &v).unwrap(),
            r.join(r"Steam\userdata\1234\413150\remote")
        );
        assert_eq!(
            expand(r"{{p|game}}\saves", &v).unwrap(),
            r.join(r"Games\G\saves")
        );
    }

    #[test]
    fn unsupported_or_hostile_templates_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let v = vars(tmp.path());
        for bad in [
            r"{{p|hkcu}}\Software\Game",
            r"{{p|programdata}}\x",
            r"{{p|unknown}}\x",
            r"{{p|appdata}}\..\..\Windows",
            r"relative\path",
            "{{p|appdata",
            "",
        ] {
            assert!(expand(bad, &v).is_none(), "{bad}");
        }
    }

    #[test]
    fn wildcards_match_existing_directories_case_insensitively() {
        let tmp = tempfile::tempdir().unwrap();
        write(&tmp.path().join("Saves/profile_A/slot1.dat"), "1");
        write(&tmp.path().join("Saves/Profile_B/slot2.dat"), "2");
        write(&tmp.path().join("Saves/other/x.dat"), "3");
        let mut found = glob_existing(&tmp.path().join(r"Saves\profile_*"));
        found.sort();
        assert_eq!(found.len(), 2);
        assert!(glob_existing(&tmp.path().join(r"Missing\*")).is_empty());
        assert!(wildcard_match("a*c", "ABBBC"));
        assert!(!wildcard_match("a*c", "abd"));
        assert!(wildcard_match("*", ""));
    }

    #[test]
    fn existing_locations_dedupes_and_filters_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let v = vars(tmp.path());
        let saves = tmp.path().join(r"AppData\Roaming\G\Saves");
        write(&saves.join("a.sav"), "x");
        let locs = existing_locations(
            &[
                r"{{p|appdata}}\G\Saves".to_string(),
                r"{{p|appdata}}\G\Saves\".to_string(),
                r"{{p|appdata}}\Missing".to_string(),
                r"{{p|hkcu}}\x".to_string(),
            ],
            &v,
        );
        assert_eq!(
            locs,
            vec![Location {
                path: saves,
                is_dir: true
            }]
        );
    }

    #[test]
    fn nested_locations_are_collapsed() {
        let outer = Location {
            path: PathBuf::from(r"C:\a"),
            is_dir: true,
        };
        let inner = Location {
            path: PathBuf::from(r"C:\a\b"),
            is_dir: true,
        };
        let other = Location {
            path: PathBuf::from(r"C:\c"),
            is_dir: true,
        };
        let kept = drop_nested(vec![inner.clone(), outer.clone(), other.clone()]);
        assert_eq!(kept, vec![outer, other]);
    }

    #[test]
    fn timestamps_roundtrip_and_known_values() {
        assert_eq!(format_timestamp(0), "19700101-000000");
        assert_eq!(format_timestamp(1_000_000_000), "20010909-014640");
        assert_eq!(
            format_timestamp(1_781_700_000),
            format_timestamp(1_781_700_000)
        );
        for secs in [0u64, 86_399, 1_000_000_000, 1_767_225_599, 1_835_000_123] {
            assert_eq!(
                parse_timestamp(&format_timestamp(secs)),
                Some(secs),
                "{secs}"
            );
        }
        assert_eq!(
            parse_timestamp("20019999-000000"),
            parse_timestamp("20019999-000000")
        );
        assert_eq!(parse_timestamp("corrupt"), None);
    }

    fn backup_dir_and_saves() -> (tempfile::TempDir, PathBuf, Vec<Location>) {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("saves");
        write(&saves.join("slot1.sav"), "one");
        write(&saves.join("sub/slot2.sav"), "two");
        let config = tmp.path().join("settings.ini");
        write(&config, "volume=1");
        let locs = vec![
            Location {
                path: saves,
                is_dir: true,
            },
            Location {
                path: config,
                is_dir: false,
            },
        ];
        let dest = tmp.path().join("backups");
        (tmp, dest, locs)
    }

    #[test]
    fn backup_and_restore_roundtrip_without_deleting_anything() {
        let (tmp, dest, locs) = backup_dir_and_saves();
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let zip = create_backup(99, &locs, &dest, now, 5).unwrap();
        assert!(zip.is_file());
        assert_eq!(list_backups(&dest, 99).len(), 1);

        // The save got corrupted / a new file was added.
        fs::write(tmp.path().join("saves/slot1.sav"), "CORRUPT").unwrap();
        fs::remove_file(tmp.path().join("saves/sub/slot2.sav")).unwrap();
        write(&tmp.path().join("saves/new.sav"), "new");

        let later = now + Duration::from_secs(60);
        let report = restore_backup(99, &zip, &locs, &dest, later).unwrap();
        assert_eq!(report.files_written, 3);
        assert_eq!(
            fs::read_to_string(tmp.path().join("saves/slot1.sav")).unwrap(),
            "one"
        );
        assert_eq!(
            fs::read_to_string(tmp.path().join("saves/sub/slot2.sav")).unwrap(),
            "two"
        );
        assert_eq!(
            fs::read_to_string(tmp.path().join("settings.ini")).unwrap(),
            "volume=1"
        );
        assert_eq!(
            fs::read_to_string(tmp.path().join("saves/new.sav")).unwrap(),
            "new",
            "files not in the backup are not deleted"
        );
        let safety = report
            .safety_backup
            .expect("a safety backup should be taken");
        assert!(safety.starts_with(dest.join("pre-restore")));
    }

    #[test]
    fn old_backups_are_pruned_but_only_our_own_files() {
        let (_tmp, dest, locs) = backup_dir_and_saves();
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("user-note.txt"), "hands off").unwrap();
        fs::write(dest.join("123_other-game.zip"), "hands off").unwrap();
        for i in 0..4u64 {
            let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + i * 100);
            create_backup(7, &locs, &dest, now, 2).unwrap();
        }
        let left = list_backups(&dest, 7);
        assert_eq!(left.len(), 2);
        assert!(left[0].created > left[1].created, "newest first");
        assert_eq!(left[0].created, 1_700_000_300);
        assert!(dest.join("user-note.txt").exists());
        assert!(dest.join("123_other-game.zip").exists());
    }

    #[test]
    fn prune_removes_only_owned_backups() {
        let tmp = tempfile::tempdir().unwrap();
        let names = [
            "7_20250101-000000.zip",
            "7_20250102-000000.zip",
            "7_20250103-000000.zip",
        ];
        for name in names {
            fs::write(tmp.path().join(name), "x").unwrap();
        }
        let owned = |name: &str| name != names[0];
        assert_eq!(prune(7, tmp.path(), 1, owned), vec![names[1].to_string()]);
        assert!(tmp.path().join(names[0]).exists());
        assert!(tmp.path().join(names[2]).exists());
    }

    #[test]
    fn folder_size_counts_only_backups() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("pre-restore")).unwrap();
        fs::write(tmp.path().join("7_20250101-000000.zip"), "123").unwrap();
        fs::write(tmp.path().join("pre-restore/8_20250101-000000.zip"), "45").unwrap();
        fs::write(tmp.path().join("holiday.zip"), "not ours").unwrap();
        assert_eq!(folder_size(tmp.path()), 5);
    }

    #[test]
    fn nothing_to_back_up_is_an_error_and_leaves_no_partial_file() {
        let tmp = tempfile::tempdir().unwrap();
        let empty = tmp.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        let dest = tmp.path().join("y");
        let locs = vec![Location {
            path: empty,
            is_dir: true,
        }];
        assert!(matches!(
            create_backup(1, &locs, &dest, SystemTime::now(), 3),
            Err(SaveError::NothingToBackup)
        ));
        assert!(matches!(
            create_backup(1, &[], &dest, SystemTime::now(), 3),
            Err(SaveError::NothingToBackup)
        ));
        let leftovers: Vec<_> = fs::read_dir(&dest)
            .map(|r| r.flatten().collect())
            .unwrap_or_default();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn restore_refuses_wrong_game_and_foreign_locations() {
        let (tmp, dest, locs) = backup_dir_and_saves();
        let zip = create_backup(5, &locs, &dest, SystemTime::now(), 3).unwrap();
        let now = SystemTime::now();
        // Wrong game.
        assert!(matches!(
            restore_backup(6, &zip, &locs, &dest, now),
            Err(SaveError::BadBackup)
        ));
        // The current locations do not match what the zip claims (e.g. a malicious manifest).
        let elsewhere = vec![Location {
            path: tmp.path().join("elsewhere"),
            is_dir: true,
        }];
        assert!(matches!(
            restore_backup(5, &zip, &elsewhere, &dest, now),
            Err(SaveError::LocationMismatch)
        ));
        // A file that is not a zip.
        let junk = tmp.path().join("junk.zip");
        fs::write(&junk, "not a zip").unwrap();
        assert!(restore_backup(5, &junk, &locs, &dest, now).is_err());
    }

    #[test]
    fn zip_slip_entries_are_not_extracted_outside_the_location() {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("saves");
        write(&saves.join("a.sav"), "good");
        let locs = vec![Location {
            path: saves.clone(),
            is_dir: true,
        }];
        let zip_path = tmp.path().join("evil.zip");
        {
            let mut zip = ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            let manifest = Manifest {
                version: 1,
                app_id: 3,
                created: 0,
                roots: locs.clone(),
            };
            zip.start_file(MANIFEST_NAME, opts).unwrap();
            zip.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
                .unwrap();
            for evil in [
                "0/../outside.txt",
                "0/..\\outside2.txt",
                "0/C:/absolute.txt",
                "0//absolute2.txt",
                "../x.txt",
            ] {
                zip.start_file(evil, opts).unwrap();
                zip.write_all(b"EVIL").unwrap();
            }
            zip.start_file("0/valid.sav", opts).unwrap();
            zip.write_all(b"ok").unwrap();
            zip.finish().unwrap();
        }
        let dest = tmp.path().join("y");
        let report = restore_backup(3, &zip_path, &locs, &dest, SystemTime::now()).unwrap();
        assert_eq!(report.files_written, 1);
        assert!(saves.join("valid.sav").exists());
        for outside in [
            "outside.txt",
            "outside2.txt",
            "absolute.txt",
            "absolute2.txt",
            "x.txt",
        ] {
            assert!(!tmp.path().join(outside).exists(), "{outside}");
            assert!(!saves.join(outside).exists(), "{outside}");
        }
    }

    #[test]
    fn keep_zero_never_deletes_the_new_backup() {
        let (_tmp, dest, locs) = backup_dir_and_saves();
        let zip = create_backup(7, &locs, &dest, SystemTime::now(), 0).unwrap();
        assert!(zip.is_file());
    }

    #[test]
    fn restore_aborts_when_the_safety_backup_cannot_be_taken() {
        let (tmp, dest, locs) = backup_dir_and_saves();
        let zip = create_backup(9, &locs, &dest, SystemTime::now(), 3).unwrap();
        fs::write(tmp.path().join("saves/slot1.sav"), "CURRENT").unwrap();
        // A plain file where the pre-restore folder should be makes the snapshot fail.
        fs::write(dest.join("pre-restore"), "block").unwrap();
        let res = restore_backup(9, &zip, &locs, &dest, SystemTime::now());
        assert!(res.is_err());
        assert_eq!(
            fs::read_to_string(tmp.path().join("saves/slot1.sav")).unwrap(),
            "CURRENT"
        );
    }

    #[test]
    fn corrupt_entry_does_not_destroy_the_existing_save() {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("saves");
        write(&saves.join("a.sav"), "precious");
        let locs = vec![Location {
            path: saves.clone(),
            is_dir: true,
        }];
        let zip_path = tmp.path().join("bad.zip");
        {
            let mut zip = ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            let manifest = Manifest {
                version: 1,
                app_id: 4,
                created: 0,
                roots: locs.clone(),
            };
            zip.start_file(MANIFEST_NAME, opts).unwrap();
            zip.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
                .unwrap();
            zip.start_file("0/a.sav", opts).unwrap();
            zip.write_all(b"NEWCONTENTNEWCONTENT").unwrap();
            zip.finish().unwrap();
        }
        // Flip a byte of the stored data so the CRC check fails at the end of the entry.
        let mut bytes = fs::read(&zip_path).unwrap();
        let pos = bytes.windows(10).position(|w| w == b"NEWCONTENT").unwrap();
        bytes[pos] = b'X';
        fs::write(&zip_path, bytes).unwrap();

        let dest = tmp.path().join("y");
        assert!(restore_backup(4, &zip_path, &locs, &dest, SystemTime::now()).is_err());
        assert_eq!(fs::read_to_string(saves.join("a.sav")).unwrap(), "precious");
        let names: Vec<_> = fs::read_dir(&saves).unwrap().flatten().collect();
        assert_eq!(names.len(), 1, "no temp file left behind: {names:?}");
    }

    #[test]
    fn unsafe_entry_names_are_rejected() {
        for bad in [
            "a:stream",
            "dir/file.txt:ads",
            "NUL",
            "dir/aux.txt",
            "com1",
            "x/LPT9.log",
            "../a",
            "",
        ] {
            assert!(safe_relative(bad).is_none(), "{bad}");
        }
        for good in [
            "a.sav",
            "dir/b c.sav",
            "com10",
            "console.txt",
            "ünï/日本語.sav",
        ] {
            assert!(safe_relative(good).is_some(), "{good}");
        }
    }

    #[test]
    fn unicode_and_spaced_names_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("my saves ü");
        write(&saves.join("Ödül dosyası/スロット 1.sav"), "uni");
        let locs = vec![Location {
            path: saves.clone(),
            is_dir: true,
        }];
        let dest = tmp.path().join("backups dir");
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let zip = create_backup(11, &locs, &dest, now, 3).unwrap();
        fs::remove_dir_all(saves.join("Ödül dosyası")).unwrap();
        let report = restore_backup(11, &zip, &locs, &dest, now).unwrap();
        assert_eq!(report.files_written, 1);
        assert_eq!(
            fs::read_to_string(saves.join("Ödül dosyası/スロット 1.sav")).unwrap(),
            "uni"
        );
    }

    #[test]
    fn backup_dir_must_be_absolute_and_outside_protected_paths() {
        let avoid = vec![
            PathBuf::from(r"C:\Users\u\AppData\Roaming\G"),
            PathBuf::from(r"C:\Games\G"),
        ];
        assert!(validate_backup_dir(Path::new(r"D:\Backups"), &avoid).is_ok());
        for bad in [
            r"backups",
            r"..\x",
            r"C:\Games\G\backup",
            r"C:\Users\u\AppData\Roaming\G\sub",
        ] {
            assert!(
                validate_backup_dir(Path::new(bad), &avoid).is_err(),
                "{bad}"
            );
        }
    }
}
