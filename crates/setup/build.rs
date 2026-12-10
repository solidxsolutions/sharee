//! Packs the release binaries and the Flutter UI into the installer. Build them first:
//!   scripts\build-installer.ps1        (cargo release builds + flutter build)
//! Without them the installer still builds but refuses to run, so `cargo build
//! --workspace` keeps working.
//!
//! Payloads (all LZ4-compressed into OUT_DIR):
//!   sharee-engine.exe, sharee-cli.exe — single exes, from SHAREE_PAYLOAD_DIR
//!                                     (default ../../target/release)
//!   ui.tree                            — the Flutter app folder, from SHAREE_UI_DIR
//!                                     (default ../../flutter_app/build/windows/x64/runner/Release)

#[path = "src/payload.rs"]
mod payload;

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("../..");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=SHAREE_PAYLOAD_DIR");
    println!("cargo:rerun-if-env-changed=SHAREE_UI_DIR");

    // Build scripts run with the crate dir as CWD: resolve relative paths against the
    // workspace root so `SHAREE_PAYLOAD_DIR=target\release` works from a plain build.
    let absolutize = |p: PathBuf| if p.is_absolute() { p } else { root.join(p) };
    let payload_dir = std::env::var("SHAREE_PAYLOAD_DIR")
        .map(|p| absolutize(PathBuf::from(&p)))
        .unwrap_or_else(|_| root.join("target/release"));
    for name in ["sharee-engine.exe", "sharee-cli.exe"] {
        let src = payload_dir.join(name);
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

    // The Flutter UI: exe + DLLs + data/, packed as one tree blob.
    let ui_dir = std::env::var("SHAREE_UI_DIR")
        .map(|p| absolutize(PathBuf::from(&p)))
        .unwrap_or_else(|_| root.join("flutter_app/build/windows/x64/runner/Release"));
    println!("cargo:rerun-if-changed={}", ui_dir.display());
    let ui = match payload::read_tree(&ui_dir) {
        Ok(Some(tree)) => {
            for e in &tree {
                // Cargo does not watch directories recursively: track every file.
                println!("cargo:rerun-if-changed={}", ui_dir.join(&e.path).display());
            }
            if tree.is_empty() {
                println!("cargo:warning=installer: {} is empty, building without the UI", ui_dir.display());
            }
            lz4_flex::compress_prepend_size(&payload::pack_tree(&tree))
        }
        Ok(None) => {
            println!(
                "cargo:warning=installer: Flutter UI not found in {} (build it with flutter_app\\tool\\build.ps1 -Release), building without the UI",
                ui_dir.display()
            );
            Vec::new()
        }
        Err(e) => {
            println!("cargo:warning=installer: could not read {}: {e}", ui_dir.display());
            Vec::new()
        }
    };
    std::fs::write(out.join("ui.tree.lz4"), ui).unwrap();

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
