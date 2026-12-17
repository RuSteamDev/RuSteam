//! Memory usage of the Steam UI processes (`steamwebhelper`).
//!
//! The two values are reported separately because they measure different things:
//! - **private memory** (`private_mb`, "commit" on Windows): the total memory allocated by the processes;
//! - **working set** (`working_set_mb`): what currently resides in physical RAM.

use serde::Serialize;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MemoryInfo {
    pub private_mb: f64,
    pub working_set_mb: f64,
    pub processes: usize,
}

const WEBHELPER: &str = "steamwebhelper";

fn mb(bytes: u64) -> f64 {
    (bytes as f64 / (1024.0 * 1024.0) * 10.0).round() / 10.0
}

/// Total across all running `steamwebhelper` processes. Everything is zero if there are none.
pub fn steam_memory() -> MemoryInfo {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    let (mut private, mut working, mut count) = (0u64, 0u64, 0usize);
    for process in system.processes().values() {
        let name = process.name().to_string_lossy().to_ascii_lowercase();
        if name.contains(WEBHELPER) {
            private += process.virtual_memory();
            working += process.memory();
            count += 1;
        }
    }
    MemoryInfo {
        private_mb: mb(private),
        working_set_mb: mb(working),
        processes: count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_to_one_decimal_megabyte() {
        assert_eq!(mb(0), 0.0);
        assert_eq!(mb(1024 * 1024), 1.0);
        assert_eq!(mb(1536 * 1024), 1.5);
        assert_eq!(mb(1024 * 1024 * 1024), 1024.0);
    }

    #[test]
    fn reading_never_panics_and_is_consistent() {
        let info = steam_memory();
        assert!(info.private_mb >= 0.0 && info.working_set_mb >= 0.0);
        if info.processes == 0 {
            assert_eq!(info.private_mb, 0.0);
        }
    }
}
