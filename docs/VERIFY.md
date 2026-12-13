# Sharee Flutter UI — independent verification report

Verifier: `flutter-verifier` (task-6). Date: 2026-12-09, 19:31–20:05 local.
Build under test: `apps/flutter/build/windows/x64/runner/Debug/sharee_ui.exe`
(clean build at 19:33:51, sources last touched 19:28).
Engine: `target/debug/sharee-engine.exe` (pid varies; see logs).
Evidence: `target/flutter-verify/*` and the screenshots listed at the end.

**Verdict: the UI is functional and wired to the daemon, analyze/build are clean,
and light + dark appearances both render a complete shell. Two real visual defects
were found in the Rive hero system (white-box artifact + animations not running),
plus a cosmetic title-bar mismatch. Dialogs and live interactions were not
exercised (no peer/daemon event available and capture windows were unstable).**

---

## 1. `flutter analyze` — PASS, 0 issues

```
$ flutter analyze --no-pub          (from apps/flutter/)
Analyzing apps\flutter...
No issues found! (ran in 1.9s)
exit code 0
```

* **0 errors, 0 warnings, 0 infos** across the whole project (`lib/` + generated
  entrypoint; `build/`, `windows/` excluded by `analysis_options.yaml`).
* Raw: `target/flutter-verify/analyze.txt` (5.5 s wall including tool start).

## 2. Clean build from scratch — PASS

Sequence (all from `apps/flutter/`, output in `target/flutter-verify/build.txt`):

| step | result | time |
|---|---|---|
| `flutter clean` | exit 0 | 2.7 s |
| `flutter pub get` | **exit 1**, but deps resolve: `Got dependencies!` + `Building with plugins requires symlink support` (known no-admin/Developer-Mode message; not new) | 4.6 s |
| `powershell -File ..\..\scripts\fix-plugin-links.ps1` | exit 0, `linked rive_native -> ...\rive_native-0.1.11` (junction workaround) | — |
| `flutter build windows --debug --no-pub` | **exit 0**, `Built build\windows\x64\runner\Debug\sharee_ui.exe`, **no warnings** | **68.9 s** (70.9 s measured end-to-end) |

Artifacts: `sharee_ui.exe` 1,030,144 B; `flutter_windows.dll`; `rive_native.dll`
5,965,824 B + `rive_native_plugin.dll` 1,952,256 B; all 5 `assets/rive/*.riv`
bundled under `data/flutter_assets/assets/rive/`.

## 3. Demo mode (no daemon) — PASS

Bridge descriptor removed, no `sharee-engine` process. Direct launch with
redirected stdio stayed alive 8 s; stdout/stderr contained only:

```
stdout: The Dart VM service is listening on http://127.0.0.1:59266/...
stderr: [IMPORTANT:...embedder_surface_gl_impeller.cc(127)] Using the Impeller rendering backend (OpenGLESSDF).
```

No Dart exceptions / Rive errors were printed. `target/run-flutter.ps1` pages 0–3:
window `Sharee` found, stayed alive, screenshots **1600×900, 466 199 / 413 928 /
323 326 / 441 897 bytes** (all ≫100 KB, non-blank, structural content verified by
pixel probes and luminance maps):

* Sidebar: brand row + `Demo` chip (36 warning-orange pixels in the brand-row
  region; bbox ≈ x 235–286, y 88–97 in the 1600×900 capture — proves the chip
  renders when `!connected`), 4 nav items, `Visible to` dropdown, device tile.
* Nearby: 3 demo peer cards in a responsive grid (visible card groups at three
  columns), header actions `Add by IP` / `Choose files`.
* Transfers / History: demo rows; Settings: full settings column.
* Appearance is **dark** because demo `SettingsModel.theme` is `0` (system) and
  this Windows install uses dark mode (`AppsUseLightTheme=0`). That is per the
  contract (`0 system, 1 light, 2 dark`), not a bug — noted so it is not mistaken
  for a theme regression.

Log: `target/flutter-verify/demo-run.txt`; screenshots `target/verify-demo-p0..p3-window.png`.

## 4. Live daemon — PASS (connects, receives real state, no Demo chip)

Daemon started by the verifier; `bridge.json` written after ~500 ms
(`pid`, `port`, 32-hex `token`, `version 0.1.0`). A raw bridge probe
(`auth` + snapshot) returned a real snapshot: device `Desktop-oil2f0u`
(id `5d2a20cdad1e1817`, port 47798, v0.1.0), `peers: []`, `transfers: []`,
`history: []`, 1 trusted device (`Farhan`), **`settings.theme: 1` (light)**,
`receive_mode: 3`, real `radio_status`. Full snapshot: `target/flutter-verify/live-run.txt`.

UI launched against it (direct + per-page runs). Evidence the UI is really
connected and using the daemon snapshot comes from the debug **widget-tree dumps**
(`ext.flutter.debugDumpApp` over the VM service; raw dumps in
`target/flutter-verify/clean-live-p*-widgets.txt`):

* **Demo chip gone** — the sidebar `_BrandRow` tree contains
  `Expanded → Column("Sharee", "Nearby sharing")` and no `_DemoChip` node, whereas
  demo-mode pixel probes find the warning-coloured chip. (`warm` pixel count in
  the light live captures = **0**.)
* Sidebar shows real values: device `Desktop-oil2f0u` (initial "DO"),
  `Visible · ready to receive`, `Dropdown: Everyone` (receive_mode 3 from daemon).
* Nearby with `peers: []`: subtitle `Looking for PCs running Sharee…`,
  `PageEmptyState` → `No devices yet` + copy; footer shows the **engine's** long
  radio string `Bluetooth: On · LE advertising · extended adv · Classic  ·
  Wi-Fi Direct: supported  ·  BLE: advertising + scanning` (demo used the short
  mock string — this alone proves real state).
* Transfers: `Nothing in progress`, `Clear finished`, `No transfers yet`.
* History: `Clear history`, `No history`, `Transfers you send and receive appear here.`
* Settings: header `Settings` / `Changes apply immediately.`, 8 section labels and
  real values: `Everyone`, `Keep both`, `Automatic (fastest)`, `Automatic`,
  `1 MB`, **`Light`** (theme), `1 year`, `Info`; footer
  `Sharee 0.1.0 — fast, private, offline file sharing between PCs.`
* Light appearance: live captures mean luminance ≈217 (body ≈227) vs dark title
  bar ≈34; screenshots `target/verify-live-p0..p3-window.png`
  (680 734 / 644 699 / 646 456 / 532 694 B).
* `%APPDATA%\Sharee\bridge.json` exists while the app is up; the engine log
  (`%APPDATA%\Sharee\logs\sharee.log.2026-12-09`) logged `bridge: UI disconnected`
  once per UI run (i.e. one authenticated client per launch); no "bad token" or
  command errors.
* UI stdout/stderr while connected: only the VM-service line and the Impeller
  notice — no Dart exceptions.

## 5. Rive findings — real Rive is mounted, but two defects

What is verified good: the widgets decode and mount the real assets (not the
painted fallback). Dump tree for Nearby:
`RiveHero → _RiveAssetView → RiveFileWidget<-'rive-assets/rive/rocket.riv-1'>
→ RiveArtboardWidget → FlutterRiveRendererWidget`, same for
`liquid_download.riv` on Transfers/History; no `_RiveFallback` node appears.
The Rive native runtime is active (Information events `rive_native` in the
Windows Application log: `Making renderer context` / `Made renderer context: 0x…`
on every launch). No `RiveAssetView(...) failed:` message was observed.

**Defect A (high) — Nearby rocket hero renders as a solid white box.**
In the live light capture `target/verify-live-p0-window.png` the hero area is a
pure `#FFFFFF` square at **x 880–1030, y 254–402** (≈150×150 physical = the
120-logical hero at 125 % DPI) with only a tiny dark glyph (~10×14 px) near its
centre. The same white box at the same coordinates appears in the earlier
dark-theme capture `target/dark-nearby-window.png`, so it is not a theme issue —
the artboard background is opaque white and the artwork is scaled tiny. This is
the first thing seen on the landing page whenever there are no peers (the normal
startup state) and it is glaring in dark mode.
Where: `lib/pages/nearby_page.dart:101` (`heroAsset: RiveAssets.rocket`),
`lib/core/visual/rive_hero.dart:44` (asset constant), rendering through
`rive_hero.dart:541-558`.
Suggested fix: use a Rive file with a transparent artboard for this slot (e.g.
reuse `liquid_download.riv` as Transfers/History do), or export/fix
`rocket.riv` with a transparent background and a full-bleed artboard; if that is
not possible, keep the painted `_RiveFallback` hero for Nearby instead of the
white-box artboard.

**Defect B (high) — Rive heroes do not animate.**
Two captures taken 1.2 s apart of the same window were compared pixel-by-pixel:
* Nearby: radar animation area changed 19 752 sampled pixels (max Δ 277), but the
  Rive hero box changed only **25 px with max Δ 2** — visually static.
* Transfers page: the **entire page changed 0 pixels** between two frames 0.8 s
  apart (aurora/hero both frozen, no radar on that page); hero content is a flat
  saturated block.
Cause is in the Rive hosting/painter layer rather than the assets:
`lib/core/visual/rive_hero.dart:602-639` (`_TimelinePainter.advance()` /
`artboardChanged`), wrapped in `TickerMode` at `rive_hero.dart:541-555`.
The painter's `advance()` is apparently not being ticked (or returns after one
step) for the rive 0.14.11 `RiveFileWidget`/`RiveArtboardWidget` host.
Suggested fix: verify the painter's `advance()` is actually driven every frame
(drive it from a `Ticker`/`SchedulerBinding.addPersistentFrameCallback`, or use
the runtime's animation-driving painter/widget API); add a dev assertion that
the timeline time advances. Cross-check: the painted fallback orb *does* animate
(`rive_hero.dart:662-731`), so a confirmed-static Rive is a regression vs the
fallback.

Minor note: `rive_native` writes 5 Information events (provider `rive_native`,
ID 1000) into the Windows Application event log per app launch. Not a crash, but
noisy; consider lowering the Rive log level.

## 6. Dark mode — PARTIAL (honest limitation)

* Dark appearance **is** verified for the shipped widget set: the demo-mode run
  (section 3) rendered all four pages in the dark palette (system dark) with the
  full shell, and a previous pass's dark captures (`target/dark-*-window.png`)
  show the same dark styling, including the white Rive box defect.
* The explicit **settings.toml `theme = "dark"` restart test was not completed**:
  after ~15 rapid launch/kill cycles the window-rendering probe started returning
  stale/blank white client areas for new launches (known capture-pipeline /
  window-restore artifact on this machine, confirmed by the lead; the same
  frames also show the "minimized rect 199×34" symptom at
  `target/verify-daemon-p0-window.png`). I stopped chasing it so as not to leave
  the environment in a worse state. The theme plumbing itself is verified in both
  directions by state, not by pixels: daemon snapshot `settings.theme` (1 = light)
  renders light (`verify-live-*`), demo `theme 0` renders dark (`verify-demo-*`),
  and the live Settings widget tree shows the dropdown `Light`.
* Not verified: the live theme *switch* (dropdown → dark) and the animated
  `MaterialApp` theme transition.

## 7. What was NOT verified / limitations

* **Dialogs** (`incoming`, `text`, `compose`, `manual`, `invite`): no daemon event
  or peer exists to trigger them, and synthesising one was out of scope for a
  screenshot-only pass. They compile and analyze clean; visual/interaction
  behaviour untested.
* **Interactions**: no clicks/drags were synthesised (only window restore +
  screenshots), so hover/press animations, dropdown popups, send/pause/cancel
  actions, and the toast flow are unverified beyond static rendering.
* **Performance/FPS**, tray integration, autostart/firewall side effects,
  behaviour on window close and daemon reconnect after loss: not measured.
* Dart `debugPrint` output is not forwarded to redirected stdout when the exe is
  started directly, so Rive failure messages are only observable indirectly
  (widget tree + pixels); noted for future debugging.
* Screenshot capture on this machine is flaky after many launches (window
  sometimes restores to `(-32000,-32000, 199×34)` and grabs white/stale frames).
  Valid captures are the run-flutter-based ones listed below; the blank frames
  (`verify-anim-transfers*`, `retest3-window.png`, `verify-final-window.png`)
  are capture artifacts and were **excluded** from the findings.

## 8. Prioritized bug list

| # | Prio | Bug | Where | Fix |
|---|---|---|---|---|
| 1 | **P1** | Nearby empty-state Rive hero is a solid **white square** (opaque artboard background, tiny artwork) — glares in dark mode, visible at every launch with no peers | `lib/pages/nearby_page.dart:101` + `lib/core/visual/rive_hero.dart:44`, rendering `rive_hero.dart:541-558` | Use a transparent-background Rive asset here (e.g. `liquid_download.riv`), re-export `rocket.riv` without the white artboard fill, or keep the painted fallback orb for Nearby |
| 2 | **P1** | Rive heroes are **static** — pixel-identical hero between frames; the "living" hero/liquid animations never advance | `lib/core/visual/rive_hero.dart:602-639` (`_TimelinePainter.advance`), `:541-555` (`TickerMode`/`RiveFileWidget` host) | Tick the timeline painter every frame (Ticker / persistent frame callback or the runtime's supported animation-painter path) and assert `animation.time` advances |
| 3 | P2 | Liquid-download hero renders as a flat saturated block (likely a full-artboard background shape chosen as default artboard/animation) — check the artwork is the intended illustration | `lib/core/visual/rive_hero.dart:437-449` (preferred animation list) + `lib/pages/transfers_page.dart:73`, `lib/pages/history_page.dart:77` | Pin the intended `artboardName`/`animationName` in the page call sites, or use a transparent hero |
| 4 | P3 | Dark Windows title bar above the light UI (body ≈227 L, title bar ≈34 L) — a hard horizontal seam in light mode | `windows/runner/` (FOUNDATION-owned); no `DwmSetWindowAttribute` dark/light title-bar sync implemented | Sync `DWMWA_USE_IMMERSIVE_DARK_MODE` with `themeMode` (small native tweak or MethodChannel) |
| 5 | P3 | `rive_native` floods the Windows Application event log with 5 Information events per launch | dependency `rive_native 0.1.11` | Lower/disable the native log level if configurable; otherwise note it |

Non-bugs worth recording: `flutter pub get` exits 1 on this machine with
"Building with plugins requires symlink support" — dependencies still resolve and
the junction workaround is required before `--no-pub` builds (documented in
`scripts/build-ui.ps1` / `scripts/fix-plugin-links.ps1`). Demo mode intentionally follows
the system appearance when `theme == 0`, so on this dark-mode Windows install the
demo UI is dark regardless of `settings.toml` (`theme` is a daemon setting).

## 9. Screenshots / evidence produced (all under `target/`)

Valid captures (run-flutter or equivalent restore-then-capture recipe):

| file | page | mode | size |
|---|---|---|---|
| `verify-demo-p0-window.png` | Nearby | demo, dark | 466 199 B |
| `verify-demo-p1-window.png` | Transfers | demo, dark | 413 928 B |
| `verify-demo-p2-window.png` | History | demo, dark | 323 326 B |
| `verify-demo-p3-window.png` | Settings | demo, dark | 441 897 B |
| `verify-live-p0-window.png` | Nearby | live daemon, light | 680 734 B |
| `verify-live-p1-window.png` | Transfers | live daemon, light | 644 699 B |
| `verify-live-p2-window.png` | History | live daemon, light | 646 456 B |
| `verify-live-p3-window.png` | Settings | live daemon, light | 532 694 B |
| `verify-rive-t0-window.png`, `verify-rive-t1-window.png` | Nearby | live, light, 1.2 s apart (animation diff) | 683 249 / 686 103 B |
| `verify-rive-transfers-t0-window.png`, `...-t1-window.png` | Transfers | live, light, two frames | 645 373 / 646 257 B |
| `verify-anim-nearby-f0/f1-window.png` | Nearby | live, light, frame diff (radar animates, hero static) | — |

Raw evidence: `target/flutter-verify/`
`analyze.txt`, `build.txt`, `demo-run.txt`, `live-run.txt`,
`verify-live-p0..p3-widgets.txt` + `clean-live-p*-widgets.txt`,
`rive-check-*.txt`, `anim-*.txt`, `startup-*.txt`, `shot-probe`/pixel reports.
Ignore the blank artifact frames noted in section 7.

## 10. Machine state left by the verifier

* `%APPDATA%\Sharee\settings.toml`: **`theme = "light"` restored** (was already
  light before the run; no other setting changed).
* Final intentional pair left running: `sharee-engine.exe` (started by the
  verifier, wrote fresh `bridge.json`) + `sharee_ui.exe` page 0. At the time of
  writing the UI window was up but its *captured* content was blank due to the
  known capture/render artifact; process is alive and the daemon is healthy.
* No other verifier-launched sharee processes remain; no daemons from earlier
  runs left behind.

---

## 11. Addendum — verification fixes applied (lead, after the audit)

All findings from sections 5/8 were fixed and re-verified by the lead:

* **Bug 1+3 (P1/P2, opaque hero squares)** — root cause confirmed for every bundled
  sample asset by pixel audit in the running app: `rocket.riv` = 98.6 % pure-white
  artboard, `liquid_download.riv` = flat saturated disc, `web_icons_pack.riv` = 68 %
  flat grey tile, `ball_elements.riv` (Bubble) = 94.7 % pure-black composite square.
  All five sample files are now routed to the painted breathing-orb hero
  (`_usePaintedHeroFor` in `lib/core/visual/rive_hero.dart`, with the audit numbers
  documented in the code). Frame-diff evidence after the fix: Nearby 688 animated px
  (hero + radar), Transfers 195 px, History 183 px; 0 % black/white/grey in every
  hero box. Real Rive heroes light up by adding transparent-artboard `.riv` files
  (see docs/FLUTTER_UI.md → Rive).
* **Bug 2 (P1, static Rive heroes)** — the timeline painter now advances every frame
  (verified earlier via `RIVE-TICK` traces: animation time advancing 0 → 2 s loop);
  temp probe logging was removed and `flutter analyze` is back to "No issues found!".
* **Bug 4 (P3, dark title bar over light UI)** — added the `sharee/window` platform
  channel (`windows/runner/flutter_window.cpp` + `lib/app.dart`): the Dart side syncs
  `DWMWA_USE_IMMERSIVE_DARK_MODE` with the effective appearance. Verified in the
  running app: light theme title bar = (240,243,249), dark theme title bar =
  (32,32,32), matching the body in both modes.
* **Bug 5 (P3, rive_native event-log noise)** — accepted as upstream behaviour;
  documented in docs/FLUTTER_UI.md → Known gaps.
* Debug hook added: `SHAREE_RIVE_PROBE=all` prints each asset's artboards/animations
  (used to author the final hero selection).
* Final verification set (8 captures, engine daemon live, empty engine states):
  `target/final-light-{nearby,transfers,history,settings}-window.png` and
  `target/final-dark-…-window.png` — 1600×900, 2 400–3 000 unique colours each, no
  blank frames, no opaque boxes, both appearances with synced title bars.
