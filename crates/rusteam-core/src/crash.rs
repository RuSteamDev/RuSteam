//! After a panic the background app would just vanish: say so and offer the log. This covers
//! RuSteam's own panics only, not a killed process or a Steam crash.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::{platform, setup};

pub fn question(language: &str) -> &'static str {
    match language {
        "tr" => "RuSteam çöktü ve kapanacak.\n\nGünlük dosyasını açmak ister misiniz?",
        "ru" => "В RuSteam произошёл сбой, и программа закроется.\n\nОткрыть файл журнала?",
        "fr" => "RuSteam a planté et va se fermer.\n\nVoulez-vous ouvrir le journal ?",
        "es" => "RuSteam ha fallado y se cerrará.\n\n¿Quieres abrir el registro?",
        "pt" => "O RuSteam travou e será fechado.\n\nDeseja abrir o registro?",
        _ => "RuSteam crashed and will close.\n\nDo you want to open the log file?",
    }
}

/// Writes the panic as one `ERROR` line, so "Copy diagnostics" picks it up.
pub fn append(log: &Path, details: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)?;
    writeln!(file, " ERROR panic: {}", details.replace(['\r', '\n'], " "))
}

/// Writes to the file directly: `tracing` may be the thing that panicked, or hold its lock.
pub fn install(log: PathBuf, language: String) {
    static SHOWN: std::sync::Once = std::sync::Once::new();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        // Later panics wait here: with `panic = "abort"` they would take the dialog down.
        SHOWN.call_once(|| {
            let _ = append(&log, &info.to_string());
            if platform::ask_yes_no(setup::TITLE, question(&language)) {
                let _ = std::process::Command::new("notepad.exe").arg(&log).spawn();
            }
        });
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SUPPORTED_LANGUAGES;

    #[test]
    fn every_language_has_its_own_question() {
        let texts: std::collections::HashSet<_> =
            SUPPORTED_LANGUAGES.iter().map(|l| question(l)).collect();
        assert_eq!(texts.len(), SUPPORTED_LANGUAGES.len());
        assert_eq!(question("xx"), question("en"));
    }

    #[test]
    fn a_crash_is_logged_as_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("rusteam.log");
        append(&log, "boom\nat x.rs:1").unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        let problems = crate::diagnostics::recent_problems(&text, 5);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("boom") && problems[0].contains("x.rs:1"));
    }
}
