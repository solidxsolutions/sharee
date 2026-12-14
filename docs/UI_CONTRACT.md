# Sharee Flutter UI contract

The new UI is a Flutter Windows app (`frontend/`) that talks to the Rust engine
through the bridge protocol in [`ENGINE_BRIDGE_PROTOCOL.md`](ENGINE_BRIDGE_PROTOCOL.md).

**Read this file and the protocol file before writing code.** Everyone works in the
same workspace: touch **only the files listed as yours**.

## Toolchain notes (important)

* Flutter SDK: `C:\Users\HP\AppData\Local\flutter\bin\flutter.bat`
  (`flutter`/`dart` are NOT on PATH).
* This Flutter (3.50) moved Material widgets into the **`material_ui`** package:
  * `import 'package:material_ui/material_ui.dart';`  ← MaterialApp, Scaffold, Colors, ThemeData…
  * `import 'package:flutter/widgets.dart';`            ← core widgets (Column, Text, AnimatedContainer…)
  * `package:flutter/material.dart` still exists but is deprecated — do not use it.
* Native plugins need symlinks; the project uses junctions instead. Before any
  Windows build, run `powershell -File scripts\fix-plugin-links.ps1` (after `pub get`,
  from the repo root).
* Build: `$env:PATH = "C:\Users\HP\AppData\Local\flutter\bin;$env:PATH"; flutter build windows --debug --no-pub`
  (must be run from `frontend/`).
* **Do not run `flutter run`** — the lead runs the app and captures screenshots.
* Check your work with `flutter analyze` (run from `frontend/`; ignore infos).

## Design language ("next level", macOS Tahoe inspired Liquid Glass)

* Living **aurora backdrop**: slow drifting colour blobs behind everything
  (`AuroraBackdrop`). Light: soft blue/lilac/peach. Dark: deep navy/indigo/teal.
* **Real glass**: frosted panels use `BackdropFilter` blur over the aurora, a translucent
  fill, a bright 1px rim, a top specular sheen and a soft neutral shadow (`GlassPanel`).
* **Floating sidebar** glass rail plus a large page area; content cards are glass.
* **Motion**: page changes fade+slide (200 ms), hover lifts (120 ms), pulsing accents.
  Nothing bounces; ease-out curves.
* **Rive**: hero/loop animations from `assets/rive/` (`liquid_download.riv`, `rocket.riv`,
  `web_icons_pack.riv`, `ball_elements.riv`, `travel_icons_pack.riv`). Wrap them once in
  `RiveHero`; never sprinkle raw `RiveAnimation` through pages.
* **CustomPainter** for: aurora, glass sheen/rims (where blur is too expensive), radar
  pulses, speed sparkline, subtle grain.
* Typography: Inter (bundled with the app; Apple's SF Pro stand-in) with Inter Display
  for large optical sizes. Display titles 26–30, section titles
  11–12 letter-spaced, body 13, captions 11.
* Controls are custom (no stock Material buttons): capsules for primary actions,
  macOS-ish rounded rects for secondary, circular icon buttons, glass toggles.
* Radii: panels 20, cards 16, controls 10–12, pills 999.
* Accent: Apple blue `#0A84FF` (dark) / `#007AFF` (light). Danger `#FF453A`, success `#30D158`,
  warning `#FF9F0A`.
* Every page must look complete in light and dark.

## File ownership

| Owner | Files |
|---|---|
| FOUNDATION | `lib/main.dart`, `lib/app.dart`, `lib/shell.dart`, `lib/core/theme.dart`, `lib/core/models.dart`, `lib/core/state.dart`, `lib/core/bridge.dart`, `windows/runner/*` (small native tweaks only) |
| VISUALS | `lib/core/visual/aurora.dart`, `glass.dart`, `controls.dart`, `radar.dart`, `sparkline.dart`, `rive_hero.dart`, `noise.dart` |
| PAGES | `lib/pages/nearby_page.dart`, `transfers_page.dart`, `history_page.dart`, `lib/pages/widgets/*.dart` |
| SETTINGS | `lib/pages/settings_page.dart`, `lib/dialogs/*.dart` |
| ENGINE | `backend/engine-daemon/**`, root `Cargo.toml` members |

`lib/main.dart` of the Flutter scaffold is replaced by FOUNDATION. Nobody else edits
`pubspec.yaml`, `analysis_options.yaml`, or `windows/`.

## Theme API — `lib/core/theme.dart` (FOUNDATION)

```dart
class AppPalette {
  final bool isDark;
  final Color bgTop, bgMid, bgBottom;      // aurora backdrop gradient
  final List<Color> auroraBlobs;           // 4 soft glow colours
  final Color glassFill, glassFillStrong, glassBorder, glassHighlight;
  final Color textPrimary, textSecondary, textTertiary;
  final Color accent, accentSoft, accentText;
  final Color danger, dangerSoft, success, successSoft, warning, warningSoft;
  final Color cardFill, cardBorder, separator;
  final Color shadow;
  final Color track;                        // progress/signal tracks
  static AppPalette of(BuildContext context);
  static AppPalette light(); static AppPalette dark();
}
class AppSpace { static const double xs = 4, s = 8, m = 12, l = 16, xl = 24, xxl = 32; }
class AppRadius { static const double s = 10, m = 14, l = 20, xl = 26, pill = 999; }
class AppText {
  static const String family = 'Inter';
  static const String displayFamily = 'Inter Display';
  static TextStyle display(BuildContext c, {double size = 28, FontWeight weight = FontWeight.w700});
  static TextStyle title(BuildContext c);    // 15 w600
  static TextStyle body(BuildContext c);     // 13 w400
  static TextStyle secondary(BuildContext c); // 12
  static TextStyle caption(BuildContext c);  // 11
  static TextStyle mono(BuildContext c);      // tabular figures
}
```

`AppPalette` is exposed as a `ThemeExtension` and selected by `MediaQuery.platformBrightness`
or an override (`AppState.themeMode`). FOUNDATION owns the MaterialApp/ThemeData wiring.

## Models — `lib/core/models.dart` (FOUNDATION)

All models are immutable with `fromJson` factories that accept the **snake_case** keys of
the bridge protocol. Fields exactly as documented in ENGINE_BRIDGE_PROTOCOL.md:

`DeviceInfo`, `Peer`, `TransferItem`, `HistoryItem`, `TrustedDevice`,
`IncomingRequest`, `TextRequest`, `InviteRequest`, `SettingsModel` (plus
`copyWith` where handy). `Peer.signal` is `int` (−1 unknown). `HistoryItem.ok` bool.

## State — `lib/core/state.dart` (FOUNDATION)

```dart
class AppState extends ChangeNotifier {
  bool get connected;
  String? get connectionError;
  DeviceInfo? get device;
  SettingsModel? get settings;
  List<Peer> get peers;
  List<TransferItem> get transfers;
  List<HistoryItem> get history;
  List<TrustedDevice> get trusted;
  bool get scanning;
  String get radioStatus;
  String get banner;
  bool get bannerFix;
  int get activeCount;
  IncomingRequest? get incoming;
  TextRequest? get text;
  InviteRequest? get invite;
  String? get toast;
  bool get toastError;
  int get page;               // 0 nearby, 1 transfers, 2 history, 3 settings
  void setPage(int value);

  Future<void> start();
  Future<void> reconnect();

  // actions (each sends a bridge command; UI must not block on them)
  Future<void> pickAndSendFiles(String peerId);   // daemon-side native picker
  Future<void> pickAndSendFolder(String peerId);
  Future<void> sendPaths(String peerId, List<String> paths);
  Future<void> addManual(String address);
  Future<void> sendText(String peerId, String text);
  Future<void> pauseTransfer(String id);  // + resumeTransfer, cancelTransfer,
  Future<void> dismissTransfer(String id); //   openTransfer, clearFinished
  Future<void> historyOpen(String id); Future<void> historyShow(String id);
  Future<void> historyResend(String id); Future<void> clearHistory();
  Future<void> respondIncoming({required bool accept, required bool trust});
  Future<void> respondInvite(bool accept); Future<void> closeText();
  Future<void> setSetting(String key, Object? value);
  Future<void> removeTrusted(String id);
  Future<void> regenerateIdentity(); Future<void> resetSettings();
  Future<void> chooseSaveDir(); Future<void> openSaveDir();
  Future<void> openLogs(); Future<void> fixFirewall(); Future<void> refreshRadio();
  void copyToClipboard(String text);
  void showToast(String message, {bool error = false});
}
```

* If the daemon is not reachable, `start()` must switch to a **demo mode** with realistic
  mock peers/transfers/history/settings so the UI can be developed and screenshotted.
  `connected == false` and a small "Demo" indicator in the sidebar.
* Bridge client (`lib/core/bridge.dart`): reads `%APPDATA%\Sharee\bridge.json`, opens the
  TCP socket, newline-delimited JSON, auth, at-least-once commands with `id` responses,
  reconnect with backoff, and a `commands` helper. All optional fields must be null-safe.

## Visual widgets — `lib/core/visual/` (VISUALS)

```dart
class AuroraBackdrop extends StatefulWidget { const AuroraBackdrop({required this.child, this.animated = true}); }
class GlassPanel extends StatelessWidget {
  const GlassPanel({required this.child, this.padding = EdgeInsets.zero, this.radius = AppRadius.l,
                    this.blur = 24, this.strong = false, this.fill, this.border, this.shadow = true});
}
class GlassCard extends StatelessWidget { const GlassCard({required this.child, this.padding, this.radius, this.onTap}); }

class PageHeader extends StatelessWidget {  // big title + subtitle + trailing actions
  const PageHeader({required this.title, this.subtitle, this.actions = const []});
}

enum PushButtonKind { primary, secondary, danger, ghost }
class PushButton extends StatelessWidget {
  const PushButton({required this.label, this.icon, this.kind = PushButtonKind.secondary,
                    this.compact = false, this.onPressed});
}
class IconCircleButton extends StatelessWidget {
  const IconCircleButton({required this.icon, this.tooltip = '', this.tint, this.onPressed, this.size = 30});
}
class TagPill extends StatelessWidget { const TagPill({required this.label, this.icon, this.active = true}); }
class AppProgressBar extends StatelessWidget {
  const AppProgressBar({this.value = 0, this.indeterminate = false, this.color});
}
class AppToggle extends StatelessWidget { const AppToggle({required this.value, required this.onChanged}); }
class AppDropdown<T> extends StatelessWidget {  // styled combo box (macOS popup look)
  const AppDropdown({required this.value, required this.items, required this.onChanged, this.width});
}
class SectionLabel extends StatelessWidget { const SectionLabel({required this.label}); }

class RadarVisual extends StatefulWidget {      // pulsing radar rings; centre is caller-provided
  const RadarVisual({this.size = 220, this.center});
}
class SpeedSparkline extends StatelessWidget { const SpeedSparkline({required this.values, this.height = 40, this.color}); }
class PulseDot extends StatefulWidget { const PulseDot({this.color, this.size = 8, this.active = true}); }

class RiveHero extends StatelessWidget {        // graceful fallback if the artboard is unusable
  const RiveHero({required this.asset, this.size = 160, this.fit = BoxFit.contain, this.loop = true});
}
class RiveIcon extends StatelessWidget { const RiveIcon({required this.asset, this.size = 24}); }
```

Every visual widget must degrade gracefully: no exceptions if an asset is missing.

## Pages (PAGES / SETTINGS)

Pages receive no constructor arguments. They use
`final s = context.watch<AppState>();` and `context.read<AppState>()` for actions.
All pages are scrollable where content can overflow.

* `NearbyPage`: header "Nearby" + subtitle ("Looking for PCs running Sharee…" / "N device(s) nearby…"),
  actions: "Add by IP" (secondary, icon add), "Choose files" (primary, icon upload).
  Banner row (warning/accent) when `s.banner`/staged text; empty state with `RadarVisual`
  + Rive hero + "No devices yet" copy; device grid (card per peer: avatar, name, status,
  capability tags, buttons Files / Folder / Text); footer `s.radioStatus`.
* `TransfersPage`: header "Transfers" + ("N in progress"/"Nothing in progress"), action
  "Clear finished"; transfer rows (icon disc, title, meta, `AppProgressBar`, action icon buttons);
  empty state ("No transfers yet" + Rive hero).
* `HistoryPage`: header "History" + "N transfers", action "Clear history"; rows in a
  `GlassCard` with hover highlight, open/ reveal / resend buttons; empty state.
* `SettingsPage`: centred column (max width ~640), header "Settings"/"Changes apply
  immediately.", groups from `s.settings`:
  "This device" (name text field + Save, who can send dropdown, device ID + copy),
  "Receiving" (save dir + change + open, trusted auto-accept toggle, ask save location,
  open folder when done, conflict policy dropdown, copy received text toggle),
  "Connections" (LAN, Bluetooth discovery, Wi-Fi Direct, preferred link, network port),
  "Performance" (parallel streams, chunk size, compression, speed limit),
  "Security" (confirm code toggle, firewall status + Fix, reset identity, trusted devices list),
  "Notifications" (show notifications, sound),
  "General" (autostart, start minimized, close to tray, Explorer menu, theme dropdown,
  history retention, log detail, open logs, reset all settings). Each row = title +
  description + control, grouped in a `GlassCard` with separators.
* Dialogs (`lib/dialogs/`): `incoming_dialog.dart` (accept/decline, large verification code,
  checkboxes), `text_dialog.dart`, `compose_dialog.dart`, `manual_dialog.dart`,
  `invite_dialog.dart`. All are glass sheets with a scrim, centred, max width 460.
  The shell shows them based on `s.incoming`, `s.text`, `s.invite` and local compose/manual state.
  Compose/manual dialog visibility is UI state owned by the shell (see below).

## Shell — `lib/shell.dart` (FOUNDATION)

`AppShell` = `AuroraBackdrop` → floating glass sidebar (brand row, nav items with icons and
active pill, transfers badge count, "Visible to" dropdown bound to `s.settings`, bottom device
tile with avatar + name + receive status) + content area (`AnimatedSwitcher` on `s.page`
using the four pages) + dialog overlays + toast pill (auto-dismiss after 3.5 s) + a
"Demo mode" chip when `!s.connected`. Sidebar exposes "compose"/"manual" dialog triggers
via `AppState`-held UI flags or local `ValueNotifier`s passed down; simplest: keep them in
`AppShell` and pass callbacks to pages through an `InheritedWidget` (`UiActions`).

## Acceptance

* `flutter analyze` reports **no errors**.
* `flutter build windows --debug --no-pub` succeeds.
* No page throws when state lists are empty and when the daemon is offline (demo mode).
* Light and dark mode both look intentional.
