include!("src/icon_render.rs");

fn main() {
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let assets = manifest.join("../../assets");
    std::fs::create_dir_all(&assets).unwrap();

    // Generated artwork: window/tray PNG and the .exe icon.
    let png = assets.join("sharee-256.png");
    let bytes = encode_png(256, 256, &render_icon(256));
    if std::fs::read(&png).ok().as_deref() != Some(&bytes[..]) {
        std::fs::write(&png, &bytes).unwrap();
    }
    let ico = assets.join("sharee.ico");
    let ico_bytes = encode_ico(&[16, 24, 32, 48, 64, 128, 256]);
    if std::fs::read(&ico).ok().as_deref() != Some(&ico_bytes[..]) {
        std::fs::write(&ico, &ico_bytes).unwrap();
    }
    println!("cargo:rerun-if-changed=src/icon_render.rs");

    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint UI failed to compile");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico.to_str().unwrap());
        res.set("FileDescription", "Sharee");
        res.set("ProductName", "Sharee");
        res.set("CompanyName", "Sharee");
        res.set("LegalCopyright", "MIT License");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the Windows icon: {e}");
        }
    }
}
