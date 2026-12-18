//! "Start with Windows": a value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! No administrator rights are needed and only the current user is affected. No entry other
//! than RuSteam's own value (`RuSteam`) is touched.

use std::io;
use std::path::Path;

pub const VALUE_NAME: &str = "RuSteam";

/// Command line to write to the registry: the path is wrapped in double quotes (for paths with spaces).
pub fn command_line(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
pub fn is_enabled() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>(VALUE_NAME))
        .is_ok()
}

#[cfg(windows)]
pub fn set(enabled: bool, exe: &Path) -> io::Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?;
    if enabled {
        key.set_value(VALUE_NAME, &command_line(exe))
    } else {
        match key.delete_value(VALUE_NAME) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

#[cfg(not(windows))]
pub fn is_enabled() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set(_enabled: bool, _exe: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "autostart is only supported on Windows",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_paths_with_spaces() {
        let line = command_line(Path::new(r"C:\Program Files\RuSteam\rusteam.exe"));
        assert_eq!(line, r#""C:\Program Files\RuSteam\rusteam.exe""#);
    }

    #[test]
    fn command_line_keeps_unicode_paths() {
        let line = command_line(Path::new(r"C:\Users\Müşteri Ağa\RuSteam\rusteam.exe"));
        assert_eq!(line, "\"C:\\Users\\Müşteri Ağa\\RuSteam\\rusteam.exe\"");
    }
}
