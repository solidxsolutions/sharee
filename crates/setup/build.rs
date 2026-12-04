//! Packs the release binaries into the installer. Build them first:
//!   cargo build --release -p sharee -p sharee-cli
//! (scriptsuild-installer.ps1 does everything). Without them the installer still builds but
//! refuses to run, so `cargo build --workspace` keeps working.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dir = std::env::var("SHAREE_PAYLOAD_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| manifest.join("../../target/release"));
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=SHAREE_PAYLOAD_DIR");
    for name in ["sharee.exe", "sharee-cli.exe"] {
        let src = dir.join(name);
        println!("cargo:rerun-if-changed={}", src.display());
        let packed = match std::fs::read(&src) {
            Ok(b) => lz4_flex::compress_prepend_size(&b),
            Err(_) => {
                println!("cargo:warning=installer: {} not found, building an empty installer", src.display());
                Vec::new()
            }
        };
        std::fs::write(out.join(format!("{name}.lz4")), packed).unwrap();
    }

    #[cfg(windows)]
    {
        let ico = manifest.join("../../assets/sharee.ico");
        let mut res = winresource::WindowsResource::new();
        if ico.exists() {
            res.set_icon(ico.to_str().unwrap());
        }
        res.set("FileDescription", "Sharee Setup");
        res.set("ProductName", "Sharee");
        res.set("CompanyName", "Sharee");
        res.set("LegalCopyright", "MIT License");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the installer icon: {e}");
        }
    }
}
