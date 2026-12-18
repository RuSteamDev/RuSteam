//! Memory and power settings for Steam's UI processes (`steamwebhelper.exe`).
//!
//! **Only Steam's own UI processes are touched**: `steamwebhelper.exe` processes whose path is
//! inside the Steam directory. Game processes are never touched under any circumstances. No
//! process is terminated; every change is undone by [`Tuner::restore`].
//!
//! Why not a Job Object: most of Steam's UI processes are already in a job object because of the
//! Chromium sandbox (assignment is rejected with `ERROR_ACCESS_DENIED`), and for the others the
//! assignment fails with `ERROR_NOT_ENOUGH_QUOTA` if they exceed the working-set limit (see
//! `docs/findings.md`). So a **hard per-process working-set limit**
//! (`SetProcessWorkingSetSizeEx`) is used instead.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Result of a single operation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TuneReport {
    pub processed: usize,
    pub failed: usize,
}

/// Interface that applies/reverts memory settings (mocked in tests).
pub trait Tune {
    /// Sets a hard working-set limit (MB per process). New processes are picked up on each call.
    fn apply_hard_cap(&mut self, cap_mb: u32) -> TuneReport;
    /// Empties the working set once (pages go to the standby list; not a permanent limit).
    fn trim(&mut self) -> TuneReport;
    /// Windows efficiency mode (EcoQoS): throttles the CPU to save power/heat.
    fn set_eco_qos(&mut self, enabled: bool) -> TuneReport;
    /// Restores everything to its original state.
    fn restore(&mut self) -> TuneReport;
}

/// Is `path` a `steamwebhelper` executable located inside the Steam directory?
pub fn is_steam_webhelper(path: &Path, steam_root: &Path) -> bool {
    let name_ok = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("steamwebhelper.exe") || n == "steamwebhelper");
    name_ok && starts_with_ignore_case(path, steam_root)
}

fn starts_with_ignore_case(path: &Path, prefix: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    let (path, prefix) = (norm(path), norm(prefix));
    let prefix = prefix.trim_end_matches('\\');
    path == prefix || path.starts_with(&format!("{prefix}\\"))
}

/// PIDs of the running `steamwebhelper` processes in the Steam directory.
pub fn webhelper_pids(steam_root: &Path) -> Vec<u32> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    system
        .processes()
        .iter()
        .filter(|(_, p)| {
            p.exe()
                .is_some_and(|exe| is_steam_webhelper(exe, steam_root))
        })
        .map(|(pid, _)| pid.as_u32())
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct Original {
    min: usize,
    max: usize,
}

/// The real (Windows) implementation.
pub struct Tuner {
    steam_root: PathBuf,
    originals: HashMap<u32, Original>,
    eco: std::collections::HashSet<u32>,
}

impl Tuner {
    pub fn new(steam_root: PathBuf) -> Self {
        Self {
            steam_root,
            originals: HashMap::new(),
            eco: Default::default(),
        }
    }
}

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER};
    use windows_sys::Win32::System::Memory::{
        GetProcessWorkingSetSizeEx, SetProcessWorkingSetSizeEx,
    };
    use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, ProcessPowerThrottling, QueryFullProcessImageNameW, SetProcessInformation,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_INFORMATION, PROCESS_SET_INFORMATION,
        PROCESS_SET_QUOTA,
    };

    pub const HARDWS_MAX_ENABLE: u32 = 0x4;
    pub const HARDWS_MAX_DISABLE: u32 = 0x8;
    pub const HARDWS_MIN_DISABLE: u32 = 0x2;
    const ACCESS: u32 = PROCESS_SET_QUOTA | PROCESS_QUERY_INFORMATION | PROCESS_SET_INFORMATION;

    pub struct Handle(HANDLE);

    impl Handle {
        pub fn open(pid: u32) -> Option<Self> {
            // SAFETY: A plain system call; the returned handle is closed in `Drop`.
            let handle = unsafe { OpenProcess(ACCESS, 0, pid) };
            (!handle.is_null()).then_some(Self(handle))
        }

        /// Full image path of the process behind this handle. While the handle is open the PID
        /// cannot be reused, so this is the identity of the process we are about to modify.
        pub fn image_path(&self) -> Option<std::path::PathBuf> {
            use std::os::windows::ffi::OsStringExt;
            // Start at MAX_PATH and grow for long paths (the limit of NT paths is 32 767 chars).
            let mut capacity: u32 = 260;
            loop {
                let mut buf = vec![0u16; capacity as usize];
                let mut len = capacity;
                // SAFETY: `buf` holds `len` UTF-16 units; the API writes at most `len` units and
                // updates `len` to the number written (without the NUL) on success.
                let ok =
                    unsafe { QueryFullProcessImageNameW(self.0, 0, buf.as_mut_ptr(), &mut len) };
                if ok != 0 {
                    buf.truncate(len as usize);
                    return Some(std::ffi::OsString::from_wide(&buf).into());
                }
                // SAFETY: Reads the error code of the immediately preceding call.
                let insufficient = unsafe { GetLastError() } == ERROR_INSUFFICIENT_BUFFER;
                if !insufficient || capacity >= 65_536 {
                    return None;
                }
                capacity *= 2;
            }
        }

        pub fn limits(&self) -> Option<(usize, usize, u32)> {
            let (mut min, mut max, mut flags) = (0usize, 0usize, 0u32);
            // SAFETY: All three output pointers point to valid local variables.
            let ok = unsafe { GetProcessWorkingSetSizeEx(self.0, &mut min, &mut max, &mut flags) };
            (ok != 0).then_some((min, max, flags))
        }

        pub fn set_limits(&self, min: usize, max: usize, flags: u32) -> bool {
            // SAFETY: The handle is valid; the values are plain numbers.
            unsafe { SetProcessWorkingSetSizeEx(self.0, min, max, flags) != 0 }
        }

        pub fn empty_working_set(&self) -> bool {
            // SAFETY: The handle is valid.
            unsafe { K32EmptyWorkingSet(self.0) != 0 }
        }

        /// `true`: turn EcoQoS on, `false`: turn it off (leave it to system management).
        pub fn set_eco_qos(&self, enabled: bool) -> bool {
            let state = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: if enabled {
                    PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                } else {
                    0
                },
                StateMask: if enabled {
                    PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                } else {
                    0
                },
            };
            // SAFETY: `state` lives for the duration of the call; the size is passed correctly.
            unsafe {
                SetProcessInformation(
                    self.0,
                    ProcessPowerThrottling,
                    std::ptr::from_ref(&state).cast(),
                    std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
                ) != 0
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: The handle came from `OpenProcess` and is closed only once, here.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
impl Tuner {
    /// Opens `pid` and checks that the process behind the handle really is a `steamwebhelper`
    /// inside the Steam directory. The PID list can be stale: if the process exited and the PID
    /// was reused (for example by a game), nothing must be changed on it.
    fn open_verified(&self, pid: u32) -> Verified {
        let Some(handle) = sys::Handle::open(pid) else {
            return Verified::Unavailable;
        };
        match handle.image_path() {
            Some(path) if is_steam_webhelper(&path, &self.steam_root) => Verified::Ok(handle),
            Some(_) => Verified::Foreign,
            None => Verified::Unavailable,
        }
    }
}

#[cfg(windows)]
enum Verified {
    Ok(sys::Handle),
    /// The PID now belongs to some other process: skip it silently.
    Foreign,
    /// The process could not be opened or inspected.
    Unavailable,
}

#[cfg(windows)]
impl Tune for Tuner {
    fn apply_hard_cap(&mut self, cap_mb: u32) -> TuneReport {
        let mut report = TuneReport::default();
        let cap = cap_mb as usize * 1024 * 1024;
        for pid in webhelper_pids(&self.steam_root) {
            let handle = match self.open_verified(pid) {
                Verified::Ok(handle) => handle,
                Verified::Foreign => continue,
                Verified::Unavailable => {
                    report.failed += 1;
                    continue;
                }
            };
            if let std::collections::hash_map::Entry::Vacant(entry) = self.originals.entry(pid) {
                // Without the original limits the cap could never be undone, so do not set it.
                let Some((min, max, _flags)) = handle.limits() else {
                    report.failed += 1;
                    continue;
                };
                entry.insert(Original { min, max });
            }
            if handle.set_limits(1024 * 1024, cap, sys::HARDWS_MAX_ENABLE) {
                report.processed += 1;
            } else {
                report.failed += 1;
            }
        }
        report
    }

    fn trim(&mut self) -> TuneReport {
        let mut report = TuneReport::default();
        for pid in webhelper_pids(&self.steam_root) {
            match self.open_verified(pid) {
                Verified::Ok(handle) if handle.empty_working_set() => report.processed += 1,
                Verified::Foreign => {}
                _ => report.failed += 1,
            }
        }
        report
    }

    fn set_eco_qos(&mut self, enabled: bool) -> TuneReport {
        let mut report = TuneReport::default();
        for pid in webhelper_pids(&self.steam_root) {
            match self.open_verified(pid) {
                Verified::Ok(handle) if handle.set_eco_qos(enabled) => {
                    report.processed += 1;
                    if enabled {
                        self.eco.insert(pid);
                    } else {
                        self.eco.remove(&pid);
                    }
                }
                Verified::Foreign => {}
                _ => report.failed += 1,
            }
        }
        report
    }

    fn restore(&mut self) -> TuneReport {
        let mut report = TuneReport::default();
        let live: std::collections::HashSet<u32> =
            webhelper_pids(&self.steam_root).into_iter().collect();
        for (pid, original) in std::mem::take(&mut self.originals) {
            if !live.contains(&pid) {
                continue;
            }
            match self.open_verified(pid) {
                // Write the original limits back, clearing the hard-limit flags.
                Verified::Ok(handle)
                    if handle.set_limits(
                        original.min,
                        original.max,
                        sys::HARDWS_MAX_DISABLE | sys::HARDWS_MIN_DISABLE,
                    ) =>
                {
                    report.processed += 1;
                }
                Verified::Foreign => {}
                _ => {
                    // Keep the record: the next `restore` retries it, and a new cap must not
                    // mistake the capped values for the original ones.
                    self.originals.insert(pid, original);
                    report.failed += 1;
                }
            }
        }
        for pid in std::mem::take(&mut self.eco) {
            if !live.contains(&pid) {
                continue;
            }
            match self.open_verified(pid) {
                Verified::Ok(handle) if handle.set_eco_qos(false) => {}
                Verified::Foreign => {}
                _ => {
                    self.eco.insert(pid);
                }
            }
        }
        report
    }
}

#[cfg(not(windows))]
impl Tune for Tuner {
    fn apply_hard_cap(&mut self, _cap_mb: u32) -> TuneReport {
        TuneReport::default()
    }
    fn trim(&mut self) -> TuneReport {
        TuneReport::default()
    }
    fn set_eco_qos(&mut self, _enabled: bool) -> TuneReport {
        TuneReport::default()
    }
    fn restore(&mut self) -> TuneReport {
        let _ = (&self.originals, &self.eco);
        TuneReport::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_webhelpers_inside_the_steam_directory_qualify() {
        let steam = Path::new(r"C:\Program Files (x86)\Steam");
        let yes = [
            r"C:\Program Files (x86)\Steam\bin\cef\cef.win64\steamwebhelper.exe",
            r"c:\program files (x86)\steam\bin\cef\cef.win64\SteamWebHelper.exe",
            "C:/Program Files (x86)/Steam/bin/steamwebhelper.exe",
        ];
        for p in yes {
            assert!(is_steam_webhelper(Path::new(p), steam), "{p}");
        }
        let no = [
            r"C:\Games\Other\steamwebhelper.exe",
            r"C:\Program Files (x86)\Steam2\bin\steamwebhelper.exe",
            r"C:\Program Files (x86)\Steam\steam.exe",
            r"C:\Program Files (x86)\Steam\steamapps\common\Game\game.exe",
            r"D:\steamwebhelper.exe",
        ];
        for p in no {
            assert!(!is_steam_webhelper(Path::new(p), steam), "{p}");
        }
    }

    #[test]
    fn trailing_separator_in_root_is_fine() {
        assert!(is_steam_webhelper(
            Path::new(r"C:\Steam\bin\steamwebhelper.exe"),
            Path::new(r"C:\Steam\")
        ));
    }

    #[test]
    fn listing_processes_never_panics() {
        let pids = webhelper_pids(Path::new(r"C:\this\folder\does-not-exist"));
        assert!(pids.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn image_path_of_own_process_matches_current_exe() {
        // Read-only: opens our own process and queries its image path.
        let handle = sys::Handle::open(std::process::id()).expect("open own process");
        let path = handle.image_path().expect("image path");
        let exe = std::env::current_exe().unwrap();
        assert_eq!(
            path.to_string_lossy().to_lowercase().replace("\\?\\", ""),
            exe.to_string_lossy().to_lowercase().replace("\\?\\", "")
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_process_outside_the_steam_directory_is_rejected() {
        // Our own test executable is not a steamwebhelper, so it must be classified as foreign.
        let tuner = Tuner::new(PathBuf::from(r"C:\this\folder\does-not-exist"));
        assert!(matches!(
            tuner.open_verified(std::process::id()),
            Verified::Foreign
        ));
    }

    #[cfg(windows)]
    #[test]
    fn tuner_is_a_no_op_when_no_steam_processes_match() {
        let mut tuner = Tuner::new(PathBuf::from(r"C:\this\folder\does-not-exist"));
        assert_eq!(tuner.apply_hard_cap(100), TuneReport::default());
        assert_eq!(tuner.trim(), TuneReport::default());
        assert_eq!(tuner.set_eco_qos(true), TuneReport::default());
        assert_eq!(tuner.restore(), TuneReport::default());
    }
}
