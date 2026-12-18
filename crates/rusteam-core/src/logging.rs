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

/// Append-only log file that rotates itself to `<name>.log.old` once it exceeds `max_bytes`,
/// so a service that runs for weeks cannot fill the disk.
struct RotatingFile {
    path: std::path::PathBuf,
    file: std::fs::File,
    written: u64,
    max_bytes: u64,
}

impl RotatingFile {
    fn open(path: &std::path::Path, max_bytes: u64) -> std::io::Result<Self> {
        let mut this = Self {
            path: path.to_path_buf(),
            file: Self::open_append(path)?,
            written: 0,
            max_bytes,
        };
        this.written = this.file.metadata()?.len();
        if this.written > max_bytes {
            this.rotate()?;
        }
        Ok(this)
    }

    fn open_append(path: &std::path::Path) -> std::io::Result<std::fs::File> {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        // The counter is reset even if rotation fails so a locked file is retried at most once
        // per `max_bytes`, not on every write.
        self.written = 0;
        let old = self.path.with_extension("log.old");
        // Rust opens files with FILE_SHARE_DELETE, so renaming the open file works on Windows.
        std::fs::rename(&self.path, old)?;
        self.file = Self::open_append(&self.path)?;
        Ok(())
    }
}

impl std::io::Write for RotatingFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.written > self.max_bytes {
            let _ = self.rotate();
        }
        let n = self.file.write(buf)?;
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Writes the log to a file for console-less operation. The file is rotated to `.old` when it
/// grows too large, both at startup and while running.
pub fn init_file(path: &std::path::Path, default_level: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = RotatingFile::open(path, MAX_LOG_BYTES)?;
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

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn rotates_while_running() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rusteam.log");
        let mut log = RotatingFile::open(&path, 100).unwrap();
        for _ in 0..10 {
            log.write_all(&[b'x'; 40]).unwrap();
        }
        let old = std::fs::metadata(dir.path().join("rusteam.log.old")).unwrap();
        assert!(old.len() > 0);
        assert!(std::fs::metadata(&path).unwrap().len() <= 100 + 40);
    }

    #[test]
    fn rotates_oversized_file_at_startup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rusteam.log");
        std::fs::write(&path, vec![b'a'; 500]).unwrap();
        let mut log = RotatingFile::open(&path, 100).unwrap();
        log.write_all(b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(
            std::fs::read(dir.path().join("rusteam.log.old"))
                .unwrap()
                .len(),
            500
        );
    }
}
