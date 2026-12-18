//! Packs the release files into `OUT_DIR/payload.zip`, which the installer embeds with `include_bytes!`.
//!
//! `RUSTEAM_PAYLOAD_DIR` points at the staged folder (rusteam.exe, rusteam-core.exe, themes, docs; see
//! `scripts/dist.ps1`). Without it the payload is empty, so a plain `cargo build/test --workspace`
//! works and the installer then reports that it has nothing to install. It also embeds `assets/icon.ico`.

use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-env-changed=RUSTEAM_PAYLOAD_DIR");
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("payload.zip");
    match std::env::var_os("RUSTEAM_PAYLOAD_DIR") {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            println!("cargo:rerun-if-changed={}", dir.display());
            for exe in ["rusteam.exe", "rusteam-core.exe"] {
                if !dir.join(exe).is_file() {
                    return Err(format!("RUSTEAM_PAYLOAD_DIR has no {exe}").into());
                }
            }
            let mut zip = ZipWriter::new(File::create(&out)?);
            add_dir(&mut zip, &dir, &dir)?;
            zip.finish()?;
        }
        None => fs::write(&out, [])?,
    }

    // The installer's own icon (needs rc.exe from the Windows SDK; without it the exe just has no icon).
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if let Err(e) = winresource::WindowsResource::new()
            .set_icon("../../assets/icon.ico")
            .compile()
        {
            println!("cargo:warning=could not embed the executable icon: {e}");
        }
    }
    Ok(())
}

fn add_dir(zip: &mut ZipWriter<File>, root: &Path, dir: &Path) -> Result<(), Box<dyn Error>> {
    let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            add_dir(zip, root, &path)?;
            continue;
        }
        // Zip entry names always use forward slashes.
        let name = path
            .strip_prefix(root)?
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file(name, options)?;
        zip.write_all(&fs::read(&path)?)?;
    }
    Ok(())
}
