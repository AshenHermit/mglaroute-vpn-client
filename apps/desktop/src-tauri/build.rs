fn main() {
    // The anti-DPI engine (winws2 + WinDivert driver) is a Windows-only payload.
    // `tauri.conf.json` is a single file shared by every target, so the glob for
    // its resources has to exist on non-Windows builds too: `tauri-build` fails
    // outright on a pattern that matches nothing. A committed empty marker keeps
    // the glob valid on Linux; it is never read at runtime because every
    // `anti_dpi_*` command reports `unsupported` off Windows.
    #[cfg(not(windows))]
    {
        let marker = std::path::Path::new("binaries/antiddpi/.keep");
        if let Some(parent) = marker.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if !marker.exists() {
            let _ = std::fs::write(marker, "");
        }
        println!("cargo:rerun-if-changed=binaries/antiddpi/.keep");
    }

    tauri_build::build()
}
