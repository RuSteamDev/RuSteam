//! Anti-cheat detection ("AC Safe Mode").
//!
//! If EAC, BattlEye, Vanguard or VAC is detected in a game, RuSteam's additional process-level
//! interventions (sleep mode, memory limit, power settings) are disabled while that game runs.
//!
//! **Limitations (honestly):** Detection is signature-based.
//! - EAC and BattlEye are recognized from known file/folder names in the game folder.
//! - Vanguard does not live in the game folder; it is recognized only from the running process
//!   (`vgc.exe`).
//! - VAC cannot be recognized from local files; the "Valve Anti-Cheat" category in the Steam store
//!   data is checked instead (requires network, cached). Without network, VAC **cannot be ruled
//!   out**.
//! - If the game folder cannot be found, the result is `Unknown` and we stay on the safe side (no
//!   intervention).

use std::fmt;
use std::path::{Path, PathBuf};

use crate::steam::SteamInstall;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    EasyAntiCheat,
    BattlEye,
    Vanguard,
    Vac,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EasyAntiCheat => "Easy Anti-Cheat",
            Self::BattlEye => "BattlEye",
            Self::Vanguard => "Vanguard",
            Self::Vac => "VAC",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcStatus {
    /// At least one anti-cheat was detected.
    Detected(Vec<Kind>),
    /// The game folder and processes were scanned; no known signature (see the module notes for VAC).
    NoneFound,
    /// Could not decide (e.g. the game folder was not found); stay on the safe side.
    Unknown(&'static str),
}

impl AcStatus {
    /// Does it allow process-level intervention? Only `NoneFound` does.
    pub fn allows_intervention(&self) -> bool {
        matches!(self, Self::NoneFound)
    }

    pub fn kinds(&self) -> &[Kind] {
        match self {
            Self::Detected(kinds) => kinds,
            _ => &[],
        }
    }
}

const MAX_SCAN_DEPTH: usize = 3;
const MAX_SCAN_ENTRIES: usize = 50_000;

/// Lowercase name → anti-cheat (file and folder names).
fn signature(lowercase_name: &str) -> Option<Kind> {
    match lowercase_name {
        "easyanticheat"
        | "easyanticheat_eos"
        | "easyanticheat.exe"
        | "easyanticheat_launcher.exe"
        | "easyanticheat_setup.exe"
        | "easyanticheat_eos_setup.exe"
        | "easyanticheat_eos.exe"
        | "easyanticheat_eos.sys"
        | "easyanticheat_x64.dll"
        | "easyanticheat_x86.dll"
        | "eac_launcher.exe" => Some(Kind::EasyAntiCheat),
        "battleye" | "beservice.exe" | "beservice_x64.exe" | "beclient.dll"
        | "beclient_x64.dll" | "beclient_x86.dll" | "bedaisy.sys" => Some(Kind::BattlEye),
        _ => None,
    }
}

/// Running process name (lowercase) → anti-cheat.
fn process_signature(lowercase_name: &str) -> Option<Kind> {
    match lowercase_name {
        "easyanticheat.exe" | "easyanticheat_eos.exe" | "easyanticheat_launcher.exe" => {
            Some(Kind::EasyAntiCheat)
        }
        "beservice.exe" | "beservice_x64.exe" => Some(Kind::BattlEye),
        "vgc.exe" => Some(Kind::Vanguard),
        _ => None,
    }
}

/// Scans the game folder to a limited depth.
pub fn scan_install_dir(dir: &Path) -> Vec<Kind> {
    scan_complete(dir).0
}

/// Like [`scan_install_dir`], and also reports whether the scan covered everything it was meant
/// to (`false` if a folder could not be read or the entry budget ran out).
fn scan_complete(dir: &Path) -> (Vec<Kind>, bool) {
    let mut found = std::collections::BTreeSet::new();
    let mut budget = MAX_SCAN_ENTRIES;
    let mut complete = true;
    scan(dir, 0, &mut found, &mut budget, &mut complete);
    (found.into_iter().collect(), complete)
}

fn scan(
    dir: &Path,
    depth: usize,
    found: &mut std::collections::BTreeSet<Kind>,
    budget: &mut usize,
    complete: &mut bool,
) {
    let Ok(read) = std::fs::read_dir(dir) else {
        *complete = false;
        return;
    };
    for entry in read {
        let Ok(entry) = entry else {
            *complete = false;
            continue;
        };
        if *budget == 0 {
            *complete = false;
            return;
        }
        *budget -= 1;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if let Some(kind) = signature(&name) {
            found.insert(kind);
        }
        if depth < MAX_SCAN_DEPTH && entry.file_type().is_ok_and(|t| t.is_dir()) {
            scan(&entry.path(), depth + 1, found, budget, complete);
        }
    }
}

/// Running anti-cheat processes.
pub fn running_processes() -> Vec<Kind> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let mut kinds: Vec<Kind> = system
        .processes()
        .values()
        .filter_map(|p| process_signature(&p.name().to_string_lossy().to_ascii_lowercase()))
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

/// All values of the given key from `"key" "value"` lines (backslash escapes are unescaped).
pub fn vdf_values(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let mut tokens = line.split('"').skip(1).step_by(2);
            let (k, v) = (tokens.next()?, tokens.next()?);
            k.eq_ignore_ascii_case(key).then(|| v.replace("\\\\", "\\"))
        })
        .collect()
}

/// Steam library folders: the Steam directory plus those listed in `libraryfolders.vdf`.
pub fn library_roots(steam: &SteamInstall) -> Vec<PathBuf> {
    let mut roots = vec![steam.root().to_path_buf()];
    let vdf = steam.root().join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(vdf) {
        for path in vdf_values(&text, "path") {
            let path = PathBuf::from(path);
            if path.is_absolute() && !roots.contains(&path) {
                roots.push(path);
            }
        }
    }
    roots
}

/// The folder the game is installed in (`installdir` in `appmanifest_<id>.acf`).
pub fn find_install_dir(steam: &SteamInstall, app_id: u32) -> Option<PathBuf> {
    for root in library_roots(steam) {
        let steamapps = root.join("steamapps");
        let manifest = steamapps.join(format!("appmanifest_{app_id}.acf"));
        let Ok(text) = std::fs::read_to_string(manifest) else {
            continue;
        };
        let installdir = vdf_values(&text, "installdir").into_iter().next()?;
        // The install name must be a single folder name; it cannot contain `..` or a path separator.
        // Checking the parsed components also rejects drive prefixes such as `C:foo`, which
        // `Path::join` would treat as a replacement of the whole base path.
        let mut components = Path::new(&installdir).components();
        let single_name = matches!(
            (components.next(), components.next()),
            (Some(std::path::Component::Normal(_)), None)
        );
        if !single_name || installdir.contains(['/', '\\', ':']) {
            return None;
        }
        let dir = steamapps.join("common").join(installdir);
        return dir.is_dir().then_some(dir);
    }
    None
}

/// Local anti-cheat check for a game (excluding VAC).
pub fn check_local(steam: &SteamInstall, app_id: u32) -> AcStatus {
    check_local_with(steam, app_id, running_processes())
}

/// Like [`check_local`], with the running anti-cheat processes passed in. Tests use this so their
/// result does not depend on what happens to be running on the machine.
pub(crate) fn check_local_with(
    steam: &SteamInstall,
    app_id: u32,
    processes: Vec<Kind>,
) -> AcStatus {
    check_with(find_install_dir(steam, app_id), processes)
}

fn check_with(install_dir: Option<PathBuf>, processes: Vec<Kind>) -> AcStatus {
    let mut kinds = processes;
    let Some(dir) = install_dir else {
        return if kinds.is_empty() {
            AcStatus::Unknown("game folder not found")
        } else {
            kinds.sort();
            kinds.dedup();
            AcStatus::Detected(kinds)
        };
    };
    let (scanned, complete) = scan_complete(&dir);
    kinds.extend(scanned);
    kinds.sort();
    kinds.dedup();
    if kinds.is_empty() {
        // An incomplete scan proves nothing; stay on the safe side.
        if complete {
            AcStatus::NoneFound
        } else {
            AcStatus::Unknown("game folder could not be scanned completely")
        }
    } else {
        AcStatus::Detected(kinds)
    }
}

/// Adds the VAC information to the local result. If `vac` is `None` (no network), the result is unchanged.
pub fn with_vac(status: AcStatus, vac: Option<bool>) -> AcStatus {
    if vac != Some(true) {
        return status;
    }
    match status {
        AcStatus::Detected(mut kinds) => {
            kinds.push(Kind::Vac);
            kinds.sort();
            kinds.dedup();
            AcStatus::Detected(kinds)
        }
        _ => AcStatus::Detected(vec![Kind::Vac]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::testing::fake_steam;
    use std::fs;

    fn touch(dir: &Path, rel: &str) {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }

    #[test]
    fn detects_eac_and_battleye_by_file_names_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "EasyAntiCheat/EasyAntiCheat_EOS.sys");
        touch(dir.path(), "Binaries/Win64/BEService_x64.exe");
        touch(dir.path(), "Binaries/Win64/game.exe");
        assert_eq!(
            scan_install_dir(dir.path()),
            vec![Kind::EasyAntiCheat, Kind::BattlEye]
        );
    }

    #[test]
    fn clean_game_folder_has_no_signatures() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "game.exe");
        touch(dir.path(), "Data/level1.dat");
        assert!(scan_install_dir(dir.path()).is_empty());
    }

    #[test]
    fn scan_is_depth_limited() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "a/b/c/d/e/BEService.exe");
        assert!(scan_install_dir(dir.path()).is_empty());
        touch(dir.path(), "a/b/BEService.exe");
        assert_eq!(scan_install_dir(dir.path()), vec![Kind::BattlEye]);
    }

    #[test]
    fn process_signatures_cover_vanguard_too() {
        assert_eq!(process_signature("vgc.exe"), Some(Kind::Vanguard));
        assert_eq!(process_signature("beservice.exe"), Some(Kind::BattlEye));
        assert_eq!(process_signature("game.exe"), None);
        assert_eq!(
            process_signature("easyanticheat_eos.exe"),
            Some(Kind::EasyAntiCheat)
        );
    }

    #[test]
    fn vdf_values_are_unescaped() {
        let text =
            "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}\n";
        assert_eq!(
            vdf_values(text, "path"),
            vec![r"D:\SteamLibrary".to_string()]
        );
        assert!(vdf_values(text, "missing").is_empty());
    }

    #[test]
    fn finds_install_dir_from_the_app_manifest() {
        let (_dir, steam, _) = fake_steam();
        let steamapps = steam.root().join("steamapps");
        fs::create_dir_all(steamapps.join("common").join("MyGame")).unwrap();
        fs::write(
            steamapps.join("appmanifest_123.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\"123\"\n\t\"installdir\"\t\"MyGame\"\n}\n",
        )
        .unwrap();
        assert_eq!(
            find_install_dir(&steam, 123),
            Some(steamapps.join("common").join("MyGame"))
        );
        assert_eq!(find_install_dir(&steam, 999), None);
    }

    #[test]
    fn hostile_install_dir_names_are_rejected() {
        let (_dir, steam, _) = fake_steam();
        let steamapps = steam.root().join("steamapps");
        fs::create_dir_all(&steamapps).unwrap();
        for evil in ["..", "..\\\\..\\\\Windows", "a/b", "."] {
            fs::write(
                steamapps.join("appmanifest_7.acf"),
                format!("\"AppState\"\n{{\n\t\"installdir\"\t\"{evil}\"\n}}\n"),
            )
            .unwrap();
            assert_eq!(find_install_dir(&steam, 7), None, "{evil}");
        }
    }

    #[test]
    fn drive_relative_install_dir_names_are_rejected() {
        let (_dir, steam, _) = fake_steam();
        let steamapps = steam.root().join("steamapps");
        fs::create_dir_all(&steamapps).unwrap();
        for evil in ["C:foo", "C:", "D:\\\\x"] {
            fs::write(
                steamapps.join("appmanifest_8.acf"),
                format!("\"AppState\"\n{{\n\t\"installdir\"\t\"{evil}\"\n}}\n"),
            )
            .unwrap();
            assert_eq!(find_install_dir(&steam, 8), None, "{evil}");
        }
    }

    #[test]
    fn unreadable_game_folder_is_unknown_not_clean() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone");
        let (kinds, complete) = scan_complete(&missing);
        assert!(kinds.is_empty() && !complete);
        assert!(matches!(
            check_with(Some(missing), vec![]),
            AcStatus::Unknown(_)
        ));
        // A readable, clean folder is still complete.
        touch(dir.path(), "game.exe");
        assert!(scan_complete(dir.path()).1);
    }

    #[test]
    fn extra_signatures_and_mixed_case_names_are_detected() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "x/BEDaisy.sys");
        touch(dir.path(), "EasyAntiCheat_x64.DLL");
        assert_eq!(
            scan_install_dir(dir.path()),
            vec![Kind::EasyAntiCheat, Kind::BattlEye]
        );
    }

    #[test]
    fn status_combines_files_and_processes() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "game.exe");
        assert_eq!(
            check_with(Some(dir.path().to_path_buf()), vec![]),
            AcStatus::NoneFound
        );
        assert_eq!(
            check_with(Some(dir.path().to_path_buf()), vec![Kind::Vanguard]),
            AcStatus::Detected(vec![Kind::Vanguard])
        );
        touch(dir.path(), "BattlEye/x.dll");
        assert_eq!(
            check_with(Some(dir.path().to_path_buf()), vec![Kind::Vanguard]),
            AcStatus::Detected(vec![Kind::BattlEye, Kind::Vanguard])
        );
    }

    #[test]
    fn unknown_install_dir_is_not_treated_as_safe() {
        let status = check_with(None, vec![]);
        assert!(matches!(status, AcStatus::Unknown(_)));
        assert!(!status.allows_intervention());
        assert!(AcStatus::NoneFound.allows_intervention());
        assert!(!AcStatus::Detected(vec![Kind::Vac]).allows_intervention());
    }

    #[test]
    fn vac_flag_turns_a_clean_result_into_a_detection() {
        assert_eq!(
            with_vac(AcStatus::NoneFound, Some(true)),
            AcStatus::Detected(vec![Kind::Vac])
        );
        assert_eq!(
            with_vac(AcStatus::NoneFound, Some(false)),
            AcStatus::NoneFound
        );
        assert_eq!(with_vac(AcStatus::NoneFound, None), AcStatus::NoneFound);
        assert_eq!(
            with_vac(AcStatus::Detected(vec![Kind::BattlEye]), Some(true)),
            AcStatus::Detected(vec![Kind::BattlEye, Kind::Vac])
        );
    }
}
