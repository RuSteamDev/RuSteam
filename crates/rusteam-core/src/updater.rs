//! Signed, upgrade-only replacement of the RuSteam files, run by `update.exe`.
//!
//! The portable zip of the release is downloaded and accepted only if its minisign signature
//! matches the public key built into this program and the signed comment names the same version.
//! Without a key in `update_key.pub` the whole feature is off.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use minisign_verify::{PublicKey, Signature};

use crate::net;

const PUBLIC_KEY: &str = include_str!("../update_key.pub");
const RELEASES: &str = "https://github.com/RuSteamDev/RuSteam/releases/download";
const HOSTS: &[&str] = &["github.com", "githubusercontent.com"];
const MAX_ZIP: u64 = 200 * 1024 * 1024;
const MAX_SIGNATURE: u64 = 4096;
/// Tells a freshly started `rusteam.exe` to wait for the old one to exit.
pub const AFTER_UPDATE_ARG: &str = "--after-update";
const OLD_SUFFIX: &str = ".rsold";
const ROOT_FILES: &[&str] = &[
    "rusteam.exe",
    "rusteam-core.exe",
    "update.exe",
    "README.md",
    "CREDITS.md",
    "THIRD_PARTY_NOTICES.md",
    "CHANGELOG.md",
    "LICENSE",
];

fn key_line(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("untrusted comment:"))
}

/// `update.exe` next to the running program, if this build can verify updates.
pub fn updater_exe() -> Option<PathBuf> {
    key_line(PUBLIC_KEY)?;
    let exe = std::env::current_exe().ok()?.with_file_name("update.exe");
    exe.is_file().then_some(exe)
}

fn verify(key: &str, zip: &[u8], signature: &str, version: &str) -> Result<(), String> {
    let key = key_line(key).ok_or("this build has no update key")?;
    let key = PublicKey::from_base64(key).map_err(|e| e.to_string())?;
    let signature = Signature::decode(signature).map_err(|e| e.to_string())?;
    key.verify(zip, &signature, false)
        .map_err(|_| "the signature does not match".to_string())?;
    // The signed comment ties the file to its version, so an older signed zip cannot be replayed.
    if signature.trusted_comment() != format!("rusteam {version}") {
        return Err("the signature is for another version".to_string());
    }
    Ok(())
}

/// GitHub redirects release downloads; every hop must stay on the allow-list.
fn download(mut url: String, max: u64) -> Result<Vec<u8>, String> {
    let agent = ureq::AgentBuilder::new()
        .user_agent(net::USER_AGENT)
        .timeout(Duration::from_secs(300))
        .redirects(0)
        .build();
    for _ in 0..5 {
        if !net::url_allowed(&url, HOSTS) {
            return Err("download address not allowed".to_string());
        }
        let response = agent.get(&url).call().map_err(|e| e.to_string())?;
        if (300..400).contains(&response.status()) {
            url = response
                .header("Location")
                .ok_or("redirect without an address")?
                .to_string();
            continue;
        }
        let mut body = Vec::new();
        response
            .into_reader()
            .take(max + 1)
            .read_to_end(&mut body)
            .map_err(|e| e.to_string())?;
        if body.len() as u64 > max {
            return Err("the download is too large".to_string());
        }
        return Ok(body);
    }
    Err("too many redirects".to_string())
}

fn wanted(name: &str) -> bool {
    if ROOT_FILES.contains(&name) {
        return true;
    }
    let parts: Vec<&str> = name.split('/').collect();
    matches!(parts.as_slice(), ["themes", id, file]
        if crate::theme::validate_name(id).is_ok()
            && (file.ends_with(".css") || file.ends_with(".toml")))
}

fn unpack(zip: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|e| e.to_string())?;
        // Windows PowerShell 5 writes backslashes into zip names.
        let name = entry.name().map_err(|e| e.to_string())?.replace('\\', "/");
        if !wanted(&name) {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .take(MAX_ZIP)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        files.push((name, bytes));
    }
    for required in ["rusteam.exe", "rusteam-core.exe"] {
        if !files.iter().any(|(name, _)| name == required) {
            return Err(format!("{required} is missing from the release"));
        }
    }
    Ok(files)
}

fn old_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(OLD_SUFFIX);
    PathBuf::from(name)
}

/// Replaces the files in `dir`; on any failure the previous files are put back.
/// Running programs can be renamed on Windows, so nothing has to be stopped first.
fn replace(dir: &Path, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    // In a portable folder the themes are the user's own copies: only new ones are added.
    let portable = crate::config::portable_dir(dir).is_some();
    let mut done: Vec<(PathBuf, bool)> = Vec::new();
    let result = files.iter().try_for_each(|(name, bytes)| {
        let target = dir.join(name);
        let existed = target.exists();
        if existed && portable && name.starts_with("themes/") {
            return Ok(());
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        if existed {
            let _ = fs::remove_file(old_path(&target));
            fs::rename(&target, old_path(&target))?;
        }
        done.push((target.clone(), existed));
        fs::write(&target, bytes)
    });
    for (target, existed) in done.iter().rev() {
        if result.is_err() {
            let _ = fs::remove_file(target);
            if *existed {
                let _ = fs::rename(old_path(target), target);
            }
        } else if *existed {
            // A running program cannot be deleted yet; the next update removes it.
            let _ = fs::remove_file(old_path(target));
        }
    }
    result.map_err(|e: std::io::Error| e.to_string())
}

/// Downloads, verifies and installs `version` over the files in `dir`.
pub fn run(dir: &Path, version: &str) -> Result<(), String> {
    if !crate::update::is_upgrade(version, env!("CARGO_PKG_VERSION")) {
        return Err("not a newer version".to_string());
    }
    let zip_url = format!("{RELEASES}/v{version}/RuSteam-{version}-portable.zip");
    let signature = download(format!("{zip_url}.minisig"), MAX_SIGNATURE)?;
    let signature = String::from_utf8(signature).map_err(|e| e.to_string())?;
    let zip = download(zip_url, MAX_ZIP)?;
    verify(PUBLIC_KEY, &zip, &signature, version)?;
    replace(dir, &unpack(&zip)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const KEY: &str = include_str!("../testdata/test_key.pub");
    const SIGNATURE: &str = include_str!("../testdata/signed.txt.minisig");
    const SIGNED: &[u8] = include_bytes!("../testdata/signed.txt");

    #[test]
    fn only_the_signed_file_and_version_are_accepted() {
        assert_eq!(verify(KEY, SIGNED, SIGNATURE, "9.9.9"), Ok(()));
        assert!(verify(KEY, b"tampered", SIGNATURE, "9.9.9").is_err());
        assert!(verify(KEY, SIGNED, SIGNATURE, "9.9.8").is_err());
        assert!(verify("", SIGNED, SIGNATURE, "9.9.9").is_err());
    }

    #[test]
    fn the_built_in_key_is_valid() {
        let key = key_line(PUBLIC_KEY).expect("a release key");
        assert!(PublicKey::from_base64(key).is_ok());
    }

    fn zip_of(entries: &[&str]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"new").unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn unpacking_keeps_only_release_files() {
        let zip = zip_of(&[
            "rusteam.exe",
            "rusteam-core.exe",
            "portable.flag",
            "config.toml",
            "themes\\neon\\theme.toml",
            "themes/../evil.css",
        ]);
        let names: Vec<String> = unpack(&zip).unwrap().into_iter().map(|f| f.0).collect();
        assert_eq!(
            names,
            ["rusteam.exe", "rusteam-core.exe", "themes/neon/theme.toml"]
        );
        assert!(unpack(&zip_of(&["rusteam.exe"])).is_err());
    }

    #[test]
    fn a_failed_replace_restores_the_old_files() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("rusteam.exe");
        fs::write(&exe, "old").unwrap();
        fs::write(tmp.path().join("blocker"), "").unwrap();
        let new = |n: &str| (n.to_string(), b"new".to_vec());
        assert!(replace(tmp.path(), &[new("rusteam.exe"), new("blocker/x")]).is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "old");
        replace(tmp.path(), &[new("rusteam.exe")]).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "new");
        assert!(!old_path(&exe).exists());
    }
}
