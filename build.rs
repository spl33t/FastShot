fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        winresource::WindowsResource::new()
            .set_icon("assets/fastshot.ico")
            .set("ProductName", "FastShot")
            .set("FileDescription", "FastShot — screenshots by hotkey")
            .compile()
            .expect("Could not embed the FastShot icon and version information");
        println!("cargo:rerun-if-changed=assets/fastshot.ico");
        let manifest = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("app.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
