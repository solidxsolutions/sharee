# Sharee UI (Flutter)

Flutter/Dart front-end for [Sharee](../../README.md) — the offline file-sharing app for
Windows. It renders the premium "Liquid Glass" UI (animated aurora, real backdrop-blur
glass, Rive animations, CustomPainter effects) and talks to the Rust engine daemon over
a loopback JSON bridge.

* Architecture, design system and build instructions: [docs/FLUTTER_UI.md](../../docs/FLUTTER_UI.md)
* Wire protocol: [docs/ENGINE_BRIDGE_PROTOCOL.md](../../docs/ENGINE_BRIDGE_PROTOCOL.md)
* Component/API contract between the UI layers: [UI_CONTRACT.md](UI_CONTRACT.md)

## Quick start

```powershell
# Rust engine daemon (from the repo root)
cargo build -p sharee-daemon
start ..\..\target\debug\sharee-engine.exe

# UI
powershell -ExecutionPolicy Bypass -File ..\..\scripts\build-ui.ps1
start build\windows\x64\runner\Debug\sharee_ui.exe
```

Without the daemon the app starts in **demo mode** (sample devices/transfers, "Demo"
chip in the sidebar).

## Developer notes

* This Flutter version (3.50) provides Material widgets through the `material_ui`
  package — import `package:material_ui/material_ui.dart`.
* Native plugin symlinks are replaced by junctions (no Developer Mode needed):
  `scripts\fix-plugin-links.ps1`, run automatically by `scripts\build-ui.ps1`. Build with
  `--no-pub` after the first `flutter pub get`.
* `SHAREE_START_PAGE=0..3` opens a page on startup (debug only).
* Run `flutter analyze` before committing; the project is kept warning-free.
