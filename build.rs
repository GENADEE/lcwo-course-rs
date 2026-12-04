fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Needs windres (mingw). Under cargo-zigbuild there is no windres in
        // PATH -> the exe is built without icon/version info, non-fatal.
        if let Err(e) = winresource::WindowsResource::new()
            .set_icon("icons/icon.ico")
            .set("FileDescription", "LCWO Course RS - Koch method CW course (40 lessons)")
            .set("ProductName", "LCWO Course RS")
            .set("LegalCopyright", "Unlicense. Port of lcwo.net courselesson / jscwlib by DJ5CW")
            .compile()
        {
            eprintln!("winresource skipped (no windres?): {e}");
        }
    }
}
