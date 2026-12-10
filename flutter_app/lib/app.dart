// Root widget: MaterialApp wiring for the Sharee UI.
//
// The Material theme only exists to style stock widgets (tooltips, scrollbars,
// text selection); the actual look comes from [AppPalette] + the glass widgets.
// Theme mode follows Settings › Theme (0 system, 1 light, 2 dark) and animates
// smoothly between appearances. The native window title bar is kept in sync
// with the effective appearance through a small platform channel.

import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:provider/provider.dart';

import 'core/native_window.dart';
import 'core/platform.dart';
import 'core/state.dart';
import 'core/theme.dart';
import 'shell.dart';

class ShareeApp extends StatefulWidget {
  const ShareeApp({super.key});

  @override
  State<ShareeApp> createState() => _ShareeAppState();
}

class _ShareeAppState extends State<ShareeApp> with WidgetsBindingObserver {
  Brightness? _lastSyncedBrightness;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangePlatformBrightness() {
    _syncTitleBarTheme();
  }

  /// Tells the native runner whether the title bar should render dark, so the
  /// window frame never clashes with the app body. Failures are ignored: the
  /// channel only exists on the Windows runner.
  void _syncTitleBarTheme() {
    final BuildContext? context = mounted ? this.context : null;
    if (context == null) {
      return;
    }
    final AppState state = context.read<AppState>();
    final int themeSetting = state.settings?.theme ?? 0;
    final Brightness effective = switch (themeSetting) {
      1 => Brightness.light,
      2 => Brightness.dark,
      _ => WidgetsBinding.instance.platformDispatcher.platformBrightness,
    };
    if (effective == _lastSyncedBrightness) {
      return;
    }
    _lastSyncedBrightness = effective;
    unawaited(NativeWindow.setDarkTitleBar(effective == Brightness.dark));
  }

  void _syncAfterFrame() {
    WidgetsBinding.instance.addPostFrameCallback((_) => _syncTitleBarTheme());
  }

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();
    final int themeSetting = state.settings?.theme ?? 0;
    final ThemeMode themeMode = switch (themeSetting) {
      1 => ThemeMode.light,
      2 => ThemeMode.dark,
      _ => ThemeMode.system,
    };

    // Settings (and therefore the effective appearance) may have changed.
    _syncAfterFrame();

    return MaterialApp(
      title: 'Sharee',
      debugShowCheckedModeBanner: false,
      theme: appLightTheme(),
      darkTheme: appDarkTheme(),
      themeMode: themeMode,
      themeAnimationDuration: const Duration(milliseconds: 280),
      themeAnimationCurve: Curves.easeOutCubic,
      builder: (BuildContext context, Widget? child) {
        if (!onAndroid) {
          return child!;
        }
        // Desktop sizes are a little small in the hand. The user's own text size
        // still counts, up to what the rows have room for.
        final double system = MediaQuery.textScalerOf(context).scale(1);
        return MediaQuery(
          data: MediaQuery.of(context).copyWith(
            textScaler: TextScaler.linear((system * 1.1).clamp(1.0, 1.4)),
          ),
          child: child!,
        );
      },
      home: const AppShell(),
    );
  }
}
