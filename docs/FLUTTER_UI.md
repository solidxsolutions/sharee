# Sharee Flutter UI

The Sharee desktop UI is implemented in **Flutter + Dart** (Windows desktop), with a
premium "Liquid Glass" design: an animated aurora backdrop, real backdrop-blur glass
panels, `CustomPainter` radar/sparkline/noise effects, and **Rive** state-machine
animations.

The transfer engine stays in Rust. The UI talks to it over a small JSON bridge.

```
┌────────────────────────────┐        loopback TCP, JSON lines
│  Flutter UI (sharee_ui)    │ ◄───────────────────────────────┐
│  lib/…                     │      docs/ENGINE_BRIDGE_PROTOCOL.md
└────────────────────────────┘                                 │
                                                               ▼
┌─────────────────────────────────────────────────────────────────────────┐
│  sharee-engine.exe  (crates/engine-daemon)                              │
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
crates/
  engine-daemon/        sharee-engine.exe — headless engine + UI bridge
  core/                 engine (unchanged)
  platform-win/         Windows integration (unchanged)
flutter_app/            the new UI
  lib/
    main.dart           bootstrap + debug start-page hook (SHAREE_START_PAGE)
    app.dart            MaterialApp / themes
    shell.dart          aurora shell, floating glass sidebar, page switch,
                        dialogs host, toast, UiActions
    core/
      theme.dart        AppPalette (light/dark), AppText, spacing, radii
      models.dart       bridge models (tolerant fromJson)
      bridge.dart       BridgeClient (discovery, auth, request/reply, events)
      state.dart        AppState (ChangeNotifier) + demo mode
      visual/           aurora, glass, controls, radar, sparkline, rive_hero, noise
    pages/              nearby_page, transfers_page, history_page, settings_page
    dialogs/            incoming, text, compose, manual, invite, frame
  assets/rive/          Rive animations (rocket, liquid_download, icon packs…)
  tool/
    build.ps1           pub get + plugin links + flutter build windows
    fix_plugin_links.ps1 junction workaround for machines without Developer Mode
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
cd flutter_app
powershell -ExecutionPolicy Bypass -File tool\build.ps1
#    -> build\windows\x64\runner\Debug\sharee_ui.exe

# 3. Run (two processes)
start ..\target\debug\sharee-engine.exe        # headless engine + bridge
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
machines this repo uses directory **junctions** instead: `tool/fix_plugin_links.ps1`
reads `.flutter-plugins-dependencies` and creates junctions for every Windows plugin
under `windows/flutter/ephemeral/.plugin_symlinks`. `tool/build.ps1` runs it
automatically. Flutter's `pub get` itself still prints a symlink warning on such
machines — dependencies are resolved anyway; use `--no-pub` builds after that.

The Rive native runtime needs `dart` on PATH during the CMake configure step
(`rive_native`'s CMake runs `dart run rive_native:setup` to fetch prebuilt libraries);
`tool/build.ps1` prepends the Flutter SDK `bin` directory.

## Design system

* **Background**: one still, soft gradient. Nothing on screen animates forever; an idle
  window uses no CPU.
* **Surfaces** (`visual/glass.dart`): translucent fill, hairline rim, soft outer shadow.
  `GlassCard` adds hover and a focus ring. Only floating surfaces are opaque.
* **Custom painters**: `RadarVisual` (pulsing rings), `SpeedSparkline`, `GrainPainter`.
* **Rive**: `RiveHero` / `RiveIcon` wrappers (`visual/rive_hero.dart`) with graceful
  painted fallbacks — a page never breaks if an asset or the native runtime is missing.
  The wrappers auto-select a looping animation or state machine; `RiveAssets` constants
  name the shipped files.
* **Palette** (`core/theme.dart`): Apple system colours; light = soft first-light aurora,
  dark = deep navy aurora. All widgets read `AppPalette.of(context)`.
* Typography: Segoe UI Variable (system font stack).
* **Window chrome**: a tiny platform channel (`sharee/window`, handled in
  `windows/runner/flutter_window.cpp`) keeps the native Windows title bar light/dark in
  sync with the app appearance (`DWMWA_USE_IMMERSIVE_DARK_MODE`), so the frame never
  clashes with the body.

## Rive

`RiveHero` / `RiveIcon` (`visual/rive_hero.dart`) are production-ready wrappers around
the rive 0.14 native runtime: they decode the file (native → Flutter renderer
fallback), auto-pick a looping timeline or state machine, drive the animation every
frame, support `paused`, and **never break a page** — any failure renders a painted,
palette-driven breathing-orb fallback instead.

The five bundled sample files (from the official Rive runtime repository, MIT) all have
**opaque artboard backgrounds**, which read as flat boxes over the aurora, so they are
intentionally routed to the painted fallback (`_usePaintedHeroFor` documents the audit
of each file: white rocket button, saturated liquid disc, grey icon tiles, black
bubble composite). The empty-state heroes therefore show the painted orb today.

To light up real Rive heroes:

1. Author/export a `.riv` in the Rive editor with a **transparent** artboard
   background and a looping idle timeline (or state machine).
2. Drop it into `assets/rive/` and add a constant in `RiveAssets`.
3. Point a page's `PageEmptyState(heroAsset: …)` at it and remove it from
   `_usePaintedHeroFor`.

Inventory hook: `SHAREE_RIVE_PROBE=all` (debug builds) prints every artboard with its
animations and state machines on stdout.

## Development hooks

* `SHAREE_START_PAGE=0..3` — open Nearby/Transfers/History/Settings on startup
  (debug builds, used for screenshots).
* Window size 1240×780, minimum 980×640 (C++ runner).
* `tool/build.ps1` / `target/run-flutter.ps1` (from the repo root) automate
  build + launch + DPI-correct screenshots used during development.

## How files get sent

Files are *staged* in the engine, then sent to the device the user picks on Nearby.
They arrive from **Choose files**, from dropping them on the window, from Explorer's
**Send with Sharee**, from the tray menu, or from **Send again** in History.

## Reviewing the UI

`flutter test tool/screenshots_test.dart` renders every page, dialog and theme to
`build/screenshots`, without the engine and without opening a window.

## Known gaps

* The bundled `.riv` files have opaque artboards, so no page uses Rive today.
