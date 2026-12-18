//! Embeds the RuSteam icon (`assets/icon.ico`) into the Windows executables.
//! Needs `rc.exe` from the Windows SDK; without it the build goes on and the executables just have no icon.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if let Err(e) = winresource::WindowsResource::new()
            .set_icon("../../assets/icon.ico")
            .compile()
        {
            println!("cargo:warning=could not embed the executable icon: {e}");
        }
    }
}
