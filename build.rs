use std::env;
use std::path::Path;

fn main() {
    // Embed the Windows application icon (Explorer, taskbar, EXE properties)
    // as a resource on Windows targets only. winresource is a build-time-only
    // dependency and compiles nothing into the binary beyond the resource.
    if env::var("CARGO_CFG_WINDOWS").as_deref() == Ok("1") {
        println!("cargo:rerun-if-changed=packaging/windows/icon.ico");
        let icon = Path::new("packaging").join("windows").join("icon.ico");
        if let Err(error) = winresource::WindowsResource::new()
            .set_icon(icon.to_str().expect("icon path is valid UTF-8"))
            .compile()
        {
            // Keep builds working where rc.exe/llvm-rc is unavailable (e.g.
            // mingw cross-compile hosts without llvm-rc); the exe just keeps
            // the default icon.
            eprintln!("cargo:warning=windows icon embed failed: {error}");
        }
    }
}
