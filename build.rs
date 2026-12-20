fn main() {
    // Embed the app icon in the Windows .exe.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/rushrome.ico");
        res.set("ProductName", "Rushrome");
        res.set("FileDescription", "Rushrome web browser");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed icon: {e}");
        }
    }
    println!("cargo:rerun-if-changed=assets/icons/rushrome.ico");
}
