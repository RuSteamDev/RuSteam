//! Install / repair / uninstall steps. The same steps back the three buttons of the wizard.
//!
//! Everything is per user (no administrator rights). Uninstalling only deletes files that came from
//! the embedded package, so anything the user added next to them (for example their own themes) stays.

use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rusteam_core::{autostart, steam::SteamInstall, Config};
use zip::ZipArchive;

use crate::win;

pub const APP_EXE: &str = "rusteam.exe";
pub const CORE_EXE: &str = "rusteam-core.exe";
pub const UNINSTALLER: &str = "uninstall.exe";

/// Progress callback: a fraction between 0 and 1 and a log line.
pub type Log<'a> = &'a mut dyn FnMut(f32, &str);

#[derive(Clone)]
pub struct Options {
    pub dir: PathBuf,
    pub autostart: bool,
    pub desktop_shortcut: bool,
    /// Set only when the user picked a Steam folder by hand; written to `config.toml`.
    pub steam_path: Option<PathBuf>,
    pub launch: bool,
}

fn open(zip: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>> {
    if zip.is_empty() {
        bail!("this installer was built without program files (build it with scripts\\dist.ps1)");
    }
    Ok(ZipArchive::new(Cursor::new(zip))?)
}

/// Relative paths of every file in the package.
pub fn payload_files(zip: &[u8]) -> Result<Vec<PathBuf>> {
    let mut archive = open(zip)?;
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        if !file.is_dir() {
            if let Some(name) = file.enclosed_name() {
                names.push(name);
            }
        }
    }
    Ok(names)
}

fn write_retry(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut last = None;
    // Antivirus software sometimes holds a freshly written executable for a moment.
    for _ in 0..5 {
        match fs::write(path, data) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                thread::sleep(Duration::from_millis(300));
            }
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("write failed")))
}

/// Writes the package into `dir`. Progress runs from 0.1 to 0.7.
pub fn extract(zip: &[u8], dir: &Path, log: Log) -> Result<()> {
    let mut archive = open(zip)?;
    let total = archive.len().max(1) as f32;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let Some(rel) = file.enclosed_name() else {
            bail!("unsafe path in the installer package: {:?}", file.name());
        };
        let target = dir.join(&rel);
        if file.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        write_retry(&target, &data)
            .with_context(|| format!("could not write {}", target.display()))?;
        log(
            0.1 + 0.6 * (i + 1) as f32 / total,
            &format!("Copied {}", rel.display()),
        );
    }
    Ok(())
}

/// Deletes the files of the package from `dir`, then the folders that became empty.
pub fn remove_payload(zip: &[u8], dir: &Path, log: Log) -> Result<()> {
    let names = payload_files(zip)?;
    for name in &names {
        match fs::remove_file(dir.join(name)) {
            Ok(()) => log(0.6, &format!("Removed {}", name.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => log(0.6, &format!("Could not remove {}: {e}", name.display())),
        }
    }
    let mut folders: Vec<PathBuf> = names
        .iter()
        .filter_map(|n| n.parent().map(|p| dir.join(p)))
        .filter(|p| p != dir)
        .collect();
    folders.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    folders.dedup();
    for folder in folders {
        // Fails (and is ignored) when the user keeps their own files in it.
        let _ = fs::remove_dir(folder);
    }
    Ok(())
}

fn check_dir(dir: &Path) -> Result<()> {
    if !dir.is_absolute() || dir.parent().is_none() {
        bail!(
            "choose a folder inside a drive, not a drive root: {}",
            dir.display()
        );
    }
    Ok(())
}

pub fn install(opts: &Options, repair: bool, zip: &[u8], log: Log) -> Result<()> {
    let dir = &opts.dir;
    check_dir(dir)?;
    open(zip)?;
    log(0.02, "Stopping running RuSteam processes");
    win::kill_apps();
    if repair {
        reset_broken_config(log);
    }
    log(0.05, &format!("Installing to {}", dir.display()));
    fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    extract(zip, dir, log)?;

    let me = std::env::current_exe().context("could not find the installer itself")?;
    let uninstaller = dir.join(UNINSTALLER);
    if me != uninstaller {
        let data = fs::read(&me).context("could not read the installer")?;
        write_retry(&uninstaller, &data).context("could not write the uninstaller")?;
        log(0.72, "Wrote uninstall.exe");
    }

    let app = dir.join(APP_EXE);
    autostart::set(opts.autostart, &app)
        .context("could not update the Start with Windows entry")?;
    log(
        0.78,
        if opts.autostart {
            "Enabled Start with Windows"
        } else {
            "Start with Windows is off"
        },
    );
    win::create_shortcuts(&app, opts.desktop_shortcut)?;
    log(0.84, "Created shortcuts");
    win::register(dir, &uninstaller, dir_size_kb(dir))?;
    log(0.88, "Registered in Settings > Apps");
    if win::migrate_inno(dir) {
        log(0.92, "Replaced the old Inno Setup uninstaller");
    }
    if let Some(steam) = &opts.steam_path {
        match save_steam_path(steam) {
            Ok(()) => log(0.95, &format!("Saved Steam folder {}", steam.display())),
            Err(e) => log(0.95, &format!("Steam folder not saved: {e:#}")),
        }
    }
    if opts.launch {
        win::spawn_detached(&app)?;
        log(0.98, "Started RuSteam");
    }
    log(1.0, "Done");
    Ok(())
}

pub fn uninstall(dir: &Path, wipe_data: bool, zip: &[u8], log: Log) -> Result<()> {
    check_dir(dir)?;
    log(0.05, "Stopping running RuSteam processes");
    win::kill_apps();
    let core = dir.join(CORE_EXE);
    if core.is_file() {
        // Reverts what RuSteam changed in Steam; it needs state.toml, so it runs before any data is deleted.
        log(
            0.15,
            "Reverting changes made to Steam (rusteam-core cleanup)",
        );
        match win::run_hidden(&core, &["cleanup"]) {
            Ok(true) => log(0.4, "Cleanup finished"),
            Ok(false) => log(0.4, "Cleanup reported a problem; see rusteam.log"),
            Err(e) => log(0.4, &format!("Could not run cleanup: {e}")),
        }
    }
    autostart::set(false, &dir.join(APP_EXE))?;
    win::remove_shortcuts();
    win::unregister();
    log(0.5, "Removed shortcuts and the Settings > Apps entry");
    remove_payload(zip, dir, log)?;
    win::remove_uninstaller(dir)?;
    log(0.85, "Removed the uninstaller");
    if wipe_data {
        for path in win::data_dirs() {
            if path.is_dir() {
                fs::remove_dir_all(&path)
                    .with_context(|| format!("could not delete {}", path.display()))?;
                log(0.95, &format!("Deleted {}", path.display()));
            }
        }
    }
    log(1.0, "Done");
    Ok(())
}

fn reset_broken_config(log: Log) {
    let Ok(path) = Config::default_path() else {
        return;
    };
    if path.is_file() && Config::load_or_create(&path).is_err() {
        let backup = path.with_extension("toml.bak");
        match fs::rename(&path, &backup) {
            Ok(()) => log(
                0.03,
                &format!(
                    "Settings file was unreadable; kept as {} and starting fresh",
                    backup.display()
                ),
            ),
            Err(e) => log(0.03, &format!("Could not reset the settings file: {e}")),
        }
    }
}

fn save_steam_path(steam: &Path) -> Result<()> {
    SteamInstall::from_root(steam)?;
    let path = Config::default_path()?;
    let mut config = Config::load_or_create(&path)?;
    config.general.steam_path = Some(steam.to_path_buf());
    config.save(&path)?;
    Ok(())
}

fn dir_size_kb(dir: &Path) -> u32 {
    fn walk(dir: &Path) -> u64 {
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        entries
            .flatten()
            .map(|e| match e.metadata() {
                Ok(m) if m.is_dir() => walk(&e.path()),
                Ok(m) => m.len(),
                Err(_) => 0,
            })
            .sum()
    }
    u32::try_from(walk(dir) / 1024).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn package(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn quiet() -> impl FnMut(f32, &str) {
        |_, _| {}
    }

    #[test]
    fn empty_package_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let err = extract(&[], dir.path(), &mut quiet()).unwrap_err();
        assert!(err.to_string().contains("without program files"));
    }

    #[test]
    fn extract_writes_nested_files() {
        let zip = package(&[("rusteam.exe", "exe"), ("themes/neon/theme.toml", "t")]);
        let dir = tempfile::tempdir().unwrap();
        extract(&zip, dir.path(), &mut quiet()).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("rusteam.exe")).unwrap(),
            "exe"
        );
        assert!(dir.path().join("themes/neon/theme.toml").is_file());
    }

    #[test]
    fn extract_rejects_paths_that_escape_the_folder() {
        let zip = package(&[("../evil.txt", "x")]);
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("app");
        assert!(extract(&zip, &target, &mut quiet()).is_err());
        assert!(!dir.path().join("evil.txt").exists());
    }

    #[test]
    fn remove_payload_keeps_files_the_user_added() {
        let zip = package(&[("rusteam.exe", "exe"), ("themes/neon/theme.toml", "t")]);
        let dir = tempfile::tempdir().unwrap();
        extract(&zip, dir.path(), &mut quiet()).unwrap();
        fs::create_dir_all(dir.path().join("themes/mine")).unwrap();
        fs::write(dir.path().join("themes/mine/theme.toml"), "mine").unwrap();
        remove_payload(&zip, dir.path(), &mut quiet()).unwrap();
        assert!(!dir.path().join("rusteam.exe").exists());
        assert!(!dir.path().join("themes/neon").exists());
        assert!(dir.path().join("themes/mine/theme.toml").is_file());
    }

    #[test]
    fn drive_roots_and_relative_paths_are_refused() {
        assert!(check_dir(Path::new(r"C:\")).is_err());
        assert!(check_dir(Path::new("relative")).is_err());
        assert!(check_dir(Path::new(r"C:\Apps\RuSteam")).is_ok());
    }
}
