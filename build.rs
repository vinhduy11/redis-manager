// Embeds the app icon into the Windows .exe (no-op on other hosts).
fn main() {
    #[cfg(windows)]
    {
        winresource::WindowsResource::new()
            .set_icon("packaging/icon/icon.ico")
            .compile()
            .expect("embed the Windows icon");
    }
    println!("cargo:rerun-if-changed=packaging/icon/icon.ico");
}
