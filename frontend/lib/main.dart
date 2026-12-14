// Sharee entry point.
//
// The UI is a consumer of the headless Rust engine daemon, connected through
// the loopback bridge (see docs/ENGINE_BRIDGE_PROTOCOL.md). The window opens
// right away with a "starting" screen while the engine is found or started.

import 'dart:async';
import 'dart:io' show Platform;
import 'dart:ui' show AppExitResponse;

import 'package:material_ui/material_ui.dart';
import 'package:provider/provider.dart';

import 'app.dart';
import 'core/native_window.dart';
import 'core/state.dart';
import 'core/visual/window_chrome.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();

  final AppState state = AppState();
  unawaited(state.start());
  NativeWindow.listenForDrops(state.stagePaths,
      onZoomed: (bool zoomed) => windowZoomed.value = zoomed);
  unawaited(NativeWindow.isZoomed()
      .then((bool zoomed) => windowZoomed.value = zoomed));
  AppLifecycleListener(
    onExitRequested: () async {
      await state.onWindowClose();
      return AppExitResponse.exit;
    },
  );

  // Debug hook (used by the lead for UI screenshots), mirroring the old Slint
  // app: SHAREE_START_PAGE=0..3 opens the given page on startup.
  final int? startPage =
      int.tryParse(Platform.environment['SHAREE_START_PAGE'] ?? '');
  if (startPage != null && startPage >= 0 && startPage <= 3) {
    state.setPage(startPage);
  }

  // Debug hook: force the appearance for screenshots WITHOUT touching the
  // user's theme setting. Only applies in demo mode (where setSetting is a
  // local mutation), so live sessions are never modified.
  final String? themeOverride = Platform.environment['SHAREE_THEME'];
  if (themeOverride != null && state.demoMode) {
    await state.setSetting(
        'theme', themeOverride.toLowerCase() == 'dark' ? 2 : 1);
  }

  runApp(
    MultiProvider(
      providers: [
        ChangeNotifierProvider<AppState>.value(value: state),
      ],
      child: const ShareeApp(),
    ),
  );
}
