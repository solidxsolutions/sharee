// Run from the workspace root with rustc -O scripts/render-icons.rs -o target/render-icons.exe
// followed by target/render-icons.exe. The tray and daemon use the same renderer.
include!("../backend/engine-daemon/src/icon_render.rs");

fn main() -> std::io::Result<()> {
    use std::fs::write;
    let png = |size| encode_png(size, size, &render_icon(size));
    let ico = encode_ico(&[16, 24, 32, 48, 64, 128, 256]);
    write("assets/sharee.ico", &ico)?;
    write("assets/sharee-256.png", png(256))?;
    write("frontend/windows/runner/resources/app_icon.ico", ico)?;
    write("frontend/assets/sharee.png", png(128))?;
    for (density, size) in [("mdpi",48), ("hdpi",72), ("xhdpi",96), ("xxhdpi",144), ("xxxhdpi",192)] {
        write(format!("frontend/android/app/src/main/res/mipmap-{density}/ic_launcher.png"), png(size))?;
    }
    Ok(())
}
