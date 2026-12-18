//! Windows specifics: registry, shortcuts, processes.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use directories::{BaseDirs, UserDirs};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

use crate::install::{APP_EXE, CORE_EXE, UNINSTALLER};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RuSteam";
/// The key the old Inno Setup installer wrote (its AppId, plus Inno's `_is1` suffix).
const INNO_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{6F0D1E52-4B6B-4C3E-9B52-7A0E5D1C2A11}_is1";
const SHORTCUT: &str = "RuSteam.lnk";

pub struct Installed {
    pub dir: PathBuf,
    pub version: String,
}

pub fn installed() -> Option<Installed> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(UNINSTALL_KEY)
        .ok()?;
    let dir: String = key.get_value("InstallLocation").ok()?;
    Some(Installed {
        dir: PathBuf::from(dir),
        version: key.get_value("DisplayVersion").unwrap_or_default(),
    })
}

fn inno_location() -> Option<PathBuf> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(INNO_KEY)
        .ok()?;
    let dir: String = key.get_value("InstallLocation").ok()?;
    Some(PathBuf::from(dir))
}

/// Where to install by default: the current install, an old Inno Setup install, or a per-user folder.
pub fn default_dir() -> PathBuf {
    installed()
        .map(|i| i.dir)
        .or_else(inno_location)
        .or_else(|| BaseDirs::new().map(|d| d.data_local_dir().join("Programs").join("RuSteam")))
        .unwrap_or_default()
}

pub fn detect_steam() -> Option<PathBuf> {
    rusteam_core::steam::detect(None)
        .ok()
        .map(|s| s.root().to_path_buf())
}

/// Windows UI language as a primary language id (0x09 English, 0x1f Turkish, ...).
pub fn ui_language() -> u16 {
    // SAFETY: plain query with no arguments.
    unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff }
}

pub fn kill_apps() {
    for name in [APP_EXE, CORE_EXE] {
        let _ = Command::new("taskkill")
            .args(["/IM", name, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    // Give Windows a moment to release the executables.
    thread::sleep(Duration::from_millis(500));
}

/// Runs a program without a window and waits. `Ok(true)` when it exited successfully.
pub fn run_hidden(exe: &Path, args: &[&str]) -> io::Result<bool> {
    Ok(Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()?
        .success())
}

pub fn spawn_detached(exe: &Path) -> Result<()> {
    Command::new(exe)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .with_context(|| format!("could not start {}", exe.display()))?;
    Ok(())
}

pub fn register(dir: &Path, uninstaller: &Path, size_kb: u32) -> Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(UNINSTALL_KEY)
        .context("could not write the Settings > Apps entry")?;
    let text = |name: &str, value: &str| key.set_value(name, &value);
    text("DisplayName", "RuSteam")?;
    text("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    text("Publisher", "RuSteam contributors")?;
    text("InstallLocation", &dir.display().to_string())?;
    text("DisplayIcon", &dir.join(APP_EXE).display().to_string())?;
    text(
        "UninstallString",
        &format!("\"{}\" --uninstall", uninstaller.display()),
    )?;
    text("URLInfoAbout", "https://github.com/RuSteamDev/RuSteam")?;
    text("HelpLink", "https://github.com/RuSteamDev/RuSteam/issues")?;
    text("Contact", "rusteam45@gmail.com")?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)?;
    key.set_value("EstimatedSize", &size_kb)?;
    Ok(())
}

pub fn unregister() {
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(UNINSTALL_KEY);
}

fn start_menu_dir() -> Option<PathBuf> {
    BaseDirs::new().map(|d| {
        d.config_dir()
            .join(r"Microsoft\Windows\Start Menu\Programs")
    })
}

fn desktop_dir() -> Option<PathBuf> {
    UserDirs::new().and_then(|d| d.desktop_dir().map(Path::to_path_buf))
}

pub fn create_shortcuts(app: &Path, desktop: bool) -> Result<()> {
    if let Some(dir) = start_menu_dir() {
        create_shortcut(&dir.join(SHORTCUT), app)?;
    }
    if desktop {
        if let Some(dir) = desktop_dir() {
            create_shortcut(&dir.join(SHORTCUT), app)?;
        }
    }
    Ok(())
}

pub fn remove_shortcuts() {
    for dir in [start_menu_dir(), desktop_dir()].into_iter().flatten() {
        let _ = fs::remove_file(dir.join(SHORTCUT));
    }
}

fn create_shortcut(lnk: &Path, target: &Path) -> Result<()> {
    // SAFETY: standard IShellLink usage; every interface is owned and released by the `windows` crate.
    unsafe {
        // May report that COM is already initialised on this thread; that is fine.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(dir) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        link.SetDescription(&HSTRING::from("RuSteam"))?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(lnk.as_os_str()), true)?;
    }
    Ok(())
}

/// Replaces an old Inno Setup install in place. The old uninstaller is deliberately not run: its cleanup
/// would revert settings the user still wants. Returns whether an Inno install was found.
pub fn migrate_inno(dir: &Path) -> bool {
    let Some(old) = inno_location() else {
        return false;
    };
    for folder in [old.as_path(), dir] {
        if let Ok(entries) = fs::read_dir(folder) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                let is_inno = name.starts_with("unins")
                    && [".exe", ".dat", ".msg"].iter().any(|e| name.ends_with(e));
                if is_inno {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(INNO_KEY);
    // Inno's start menu group held only shortcuts; remove it when that is still true.
    if let Some(group) = start_menu_dir().map(|d| d.join("RuSteam")) {
        let only_links = fs::read_dir(&group).is_ok_and(|entries| {
            entries
                .flatten()
                .all(|e| e.path().extension().is_some_and(|x| x == "lnk"))
        });
        if only_links {
            let _ = fs::remove_dir_all(group);
        }
    }
    true
}

/// Deletes `uninstall.exe`. When it is the running program, a detached `cmd` deletes it a moment later.
pub fn remove_uninstaller(dir: &Path) -> Result<()> {
    let path = dir.join(UNINSTALLER);
    if std::env::current_exe().ok().as_deref() == Some(path.as_path()) {
        Command::new("cmd")
            .raw_arg(format!(
                "/C ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"",
                path.display(),
                dir.display()
            ))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("could not schedule the removal of uninstall.exe")?;
        return Ok(());
    }
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).context("could not remove uninstall.exe"),
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}

/// Per-user settings, themes and cache folders created by RuSteam.
pub fn data_dirs() -> Vec<PathBuf> {
    BaseDirs::new()
        .map(|d| {
            vec![
                d.config_dir().join("rusteam"),
                d.data_local_dir().join("rusteam"),
            ]
        })
        .unwrap_or_default()
}
