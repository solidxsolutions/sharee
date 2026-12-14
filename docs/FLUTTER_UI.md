# Sharee Flutter UI

The Sharee desktop UI is implemented in **Flutter + Dart** (Windows, and [Android](ANDROID.md)), with a
premium "Liquid Glass" design: an animated aurora backdrop, real glass panels and
`CustomPainter` radar/sparkline/noise effects.

The transfer engine stays in Rust. The UI talks to it over a small JSON bridge.

```
┌────────────────────────────┐        loopback TCP, JSON lines
│  Flutter UI (sharee_ui)    │ ◄───────────────────────────────┐
│  lib/…                     │      docs/ENGINE_BRIDGE_PROTOCOL.md
└────────────────────────────┘                                 │
                                                               ▼
┌─────────────────────────────────────────────────────────────────────────┐
│  sharee-engine.exe  (backend/engine-daemon)                             │
│  • owns Engine (discovery, TLS, transfers), radios, notifications,      │
│    autostart, Explorer menu, firewall, dialogs, clipboard               │
│  • writes %APPDATA%\Sharee\bridge.json {port, token, pid, version}      │
└─────────────────────────────────────────────────────────────────────────┘
                     │
                     ▼
        sharee-core + sharee-platform-win (Rust)
```

Why a daemon: file transfers, TLS identity, BLE beacons and Wi-Fi Direct must keep
running while the window is closed or the UI is being redesigned; keeping them in Rust
also reuses the hardened, tested engine. The UI can be closed and reopened without
interrupting transfers — the daemon owns the state and streams full snapshots.

## Repository layout

```
backend/
  engine-daemon/        sharee-engine.exe — headless engine + UI bridge
  core/                 engine (unchanged)
  platform-win/         Windows integration (unchanged)
frontend/              the new UI
  lib/
    main.dart           bootstrap + debug start-page hook (SHAREE_START_PAGE)
    app.dart            MaterialApp / themes
    shell.dart          aurora shell, sidebar (bottom bar on phones), page switch,
                        dialogs host, toast, UiActions
    core/
      theme.dart        AppPalette (light/dark), AppText, spacing, radii
      models.dart       bridge models (tolerant fromJson)
      bridge.dart       BridgeClient (discovery, auth, request/reply, events)
      state.dart        AppState (ChangeNotifier) + demo mode
      visual/           aurora, glass, controls, radar, sparkline, noise
    pages/              nearby_page, transfers_page, history_page, settings_page
    dialogs/            incoming, text, compose, manual, invite, frame
scripts/
  build-ui.ps1          pub get + plugin links + flutter build windows
  fix-plugin-links.ps1  junction workaround for machines without Developer Mode
docs/
  ENGINE_BRIDGE_PROTOCOL.md   the wire protocol
```

## Building and running

Requirements: Flutter 3.50+, Visual Studio Build Tools with the C++ workload, Rust
toolchain (for the daemon).

```powershell
# 1. Rust engine daemon
cargo build -p sharee-daemon
#    -> target\debug\sharee-engine.exe

# 2. Flutter UI
cd frontend
powershell -ExecutionPolicy Bypass -File ..\scripts\build-ui.ps1
#    -> build\windows\x64\runner\Debug\sharee_ui.exe

# 3. Run (two processes)
start ..\target\debug\sharee-engine.exe     # headless engine + bridge
start build\windows\x64\runner\Debug\sharee_ui.exe
```

Starting the UI alone is enough: it starts the engine when it is not running, shows
"Starting Sharee…" meanwhile, and brings it back if it crashes. Sample data ("demo
mode") only appears when `SHAREE_DEMO=1` is set.

`SHAREE_CONFIG_DIR` points the UI (and the engine it starts) at another settings
folder, and `SHAREE_NO_SHELL=1` keeps that engine away from the tray, the Explorer menu
and start-at-sign-in: use both to try things without touching your own Sharee.

### No Developer Mode? (no admin rights)

Flutter creates symlinks for native plugins, which needs Developer Mode. On locked-down
machines this repo uses directory **junctions** instead: `scripts/fix-plugin-links.ps1`
reads `.flutter-plugins-dependencies` and creates junctions for every Windows plugin
under `windows/flutter/ephemeral/.plugin_symlinks`. `scripts/build-ui.ps1` runs it
automatically. Flutter's `pub get` itself still prints a symlink warning on such
machines — dependencies are resolved anyway; use `--no-pub` builds after that.

## Design system

* **Background**: one still, soft gradient. Nothing on screen animates forever; an idle
  window uses no CPU.
* **Surfaces** (`visual/glass.dart`): translucent fill, hairline rim, soft outer shadow.
  `GlassCard` adds hover and a focus ring. Only floating surfaces are opaque.
* **Custom painters**: `RadarVisual` (pulsing rings), `SpeedSparkline`, `GrainPainter`.
* **Palette** (`core/theme.dart`): Apple system colours; light = soft first-light aurora,
  dark = deep navy aurora. All widgets read `AppPalette.of(context)`.
* Typography: **Inter**, bundled with the app (the metric-compatible stand-in
  for Apple's SF Pro, which is licensed for Apple platforms only), with the
  **Inter Display** optical sizes for large titles — Apple's SF Pro Text /
  SF Pro Display pairing.
* **Window chrome**: macOS-style and drawn by the app itself. The native title bar is
  removed (`WM_NCCALCSIZE` in `windows/runner/win32_window.cpp`) and the shell renders a
  full-width header with the traffic lights (close / minimize / zoom) over the aurora;
  the header drags the window and a double-click zooms. A small platform channel
  (`sharee/window`, `windows/runner/flutter_window.cpp`) hands those actions back to the
  system so snap, keyboard shortcuts and the taskbar keep working, and keeps the DWM
  frame hairline and dark-mode attribute in sync with the appearance.

## Development hooks

* `SHAREE_START_PAGE=0..3` — open Nearby/Transfers/History/Settings on startup
  (debug builds, used for screenshots).
* Window size 1240×780, minimum 980×640 (C++ runner).
* `scripts/build-ui.ps1` / `scripts/run-flutter.ps1` (from the repo root) automate
  build + launch + DPI-correct screenshots used during development.

## How files get sent

Files are *staged* in the engine, then sent to the device the user picks on Nearby.
They arrive from **Choose files**, from dropping them on the window, from Explorer's
**Send with Sharee**, from the tray menu, or from **Send again** in History.

## Reviewing the UI

`flutter test tool/screenshots_test.dart` renders every page, dialog and theme to
`build/screenshots`, without the engine and without opening a window.
