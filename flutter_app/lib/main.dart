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
import 'package:rive/rive.dart' as rive;

import 'app.dart';
import 'core/native_window.dart';
import 'core/state.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();

  final AppState state = AppState();
  unawaited(state.start());
  NativeWindow.listenForDrops(state.stagePaths);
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

  // Debug hook: dump the artboard/animation inventory of the bundled Rive
  // files. Usage: SHAREE_RIVE_PROBE=all (or a comma separated asset list).
  // Prints "RIVE-PROBE ..." lines on stdout, useful when choosing which hero
  // animation to wire into a page.
  final String? probeAssets = Platform.environment['SHAREE_RIVE_PROBE'];
  if (probeAssets != null && probeAssets.isNotEmpty) {
    unawaited(_probeRiveAssets(probeAssets));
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

const List<String> _bundledRiveAssets = <String>[
  'assets/rive/rocket.riv',
  'assets/rive/liquid_download.riv',
  'assets/rive/web_icons_pack.riv',
  'assets/rive/ball_elements.riv',
  'assets/rive/travel_icons_pack.riv',
];

Future<void> _probeRiveAssets(String assetsArg) async {
  final List<String> assets = assetsArg == 'all'
      ? _bundledRiveAssets
      : assetsArg.split(',').map((String s) => s.trim()).where((String s) => s.isNotEmpty).toList();

  for (final String path in assets) {
    try {
      final rive.File? file = await rive.File.asset(path, riveFactory: rive.Factory.rive);
      if (file == null) {
        debugPrint('RIVE-PROBE $path ERROR could not decode');
        continue;
      }
      for (int i = 0; i < 32; i++) {
        final rive.Artboard? artboard = file.artboardAt(i);
        if (artboard == null) {
          break;
        }
        final List<String> animations = <String>[];
        for (int a = 0; a < artboard.animationCount(); a++) {
          final rive.Animation anim = artboard.animationAt(a);
          animations.add(anim.name);
          anim.dispose();
        }
        final List<String> machines = <String>[];
        for (int m = 0; m < artboard.stateMachineCount(); m++) {
          final rive.StateMachine? sm = artboard.stateMachineAt(m);
          if (sm != null) {
            machines.add(sm.name);
            sm.dispose();
          }
        }
        final rive.StateMachine? defaultSm = artboard.defaultStateMachine();
        final String? defaultSmName = defaultSm?.name;
        defaultSm?.dispose();
        debugPrint('RIVE-PROBE $path artboard[$i]="${artboard.name}" '
            'animations=$animations stateMachines=$machines '
            'defaultSm=${defaultSmName ?? "-"}');
        artboard.dispose();
      }
      file.dispose();
    } catch (error) {
      debugPrint('RIVE-PROBE $path ERROR $error');
    }
  }
}
