// Sharee entry point.
//
// The UI is a consumer of the headless Rust engine daemon, connected through
// the loopback bridge (see docs/ENGINE_BRIDGE_PROTOCOL.md). The window opens
// right away with a "starting" screen while the engine is found or started.

import 'dart:async';
import 'dart:io' show File, FileMode, Platform;
import 'dart:ui' show AppExitResponse, PlatformDispatcher;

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

  // Debug hook: SHAREE_UI_LOG=<file> appends every uncaught UI error (build
  // failures, layout overflows, unhandled async errors) to that file, so a
  // broken frame can be diagnosed without a debugger attached.
  final String? uiLog = Platform.environment['SHAREE_UI_LOG'];
  if (uiLog != null && uiLog.isNotEmpty) {
    FlutterError.onError = (FlutterErrorDetails details) {
      FlutterError.presentError(details);
      logUiError(uiLog, details.toString());
    };
    PlatformDispatcher.instance.onError = (Object error, StackTrace stack) {
      logUiError(uiLog, 'Uncaught: $error\n$stack');
      return true;
    };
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

/// Appends [text] to the debug UI log; never throws.
void logUiError(String path, String text) {
  try {
    File(path).writeAsStringSync(
        '--- ${DateTime.now().toIso8601String()}\n$text\n\n',
        mode: FileMode.append, flush: true);
  } catch (_) {
    // Logging must never take the app down.
  }
}
