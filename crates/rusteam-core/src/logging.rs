use tracing_subscriber::EnvFilter;

/// Prevents the WebSocket library from logging every handshake at `debug` level.
const QUIET_DEPS: &str = "tungstenite=warn,tokio_tungstenite=warn";

/// Initializes logging.
///
/// If the `RUST_LOG` environment variable is set it takes precedence, otherwise
/// `default_level` (e.g. `"info"`) is used. If called more than once, later calls are silently ignored.
pub fn init(default_level: &str) {
    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(format!("{default_level},{QUIET_DEPS}")))
        .unwrap_or_else(|_| EnvFilter::new(format!("info,{QUIET_DEPS}")));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

/// Once the log file grows beyond this size it is rotated to `.old`.
const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// Writes the log to a file for console-less operation. When the file grows too large it replaces the previous copy (`.old`).
pub fn init_file(path: &std::path::Path, default_level: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(path, path.with_extension("log.old"));
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(format!("{default_level},{QUIET_DEPS}")))
        .unwrap_or_else(|_| EnvFilter::new(format!("info,{QUIET_DEPS}")));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .try_init();
    Ok(())
}
