// ignore_for_file: invalid_use_of_visible_for_testing_member
// Renders the real app off-screen to PNG files, for reviewing the UI without
// running the engine:
//
//   flutter test tool/screenshots_test.dart
//
// Files land in build/screenshots (override with SHAREE_SHOTS).

import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:provider/provider.dart';
import 'package:sharee_ui/app.dart';
import 'package:sharee_ui/core/platform.dart';
import 'package:sharee_ui/core/state.dart';

Future<void> _font(String family, List<String> files) async {
  final FontLoader loader = FontLoader(family);
  for (final String f in files) {
    if (File(f).existsSync()) {
      loader.addFont(
        Future<ByteData>.value(ByteData.sublistView(File(f).readAsBytesSync())),
      );
    }
  }
  await loader.load();
}

Future<void> _loadFonts() async {
  await _font('Inter', <String>[
    'assets/fonts/Inter-Regular.ttf',
    'assets/fonts/Inter-Medium.ttf',
    'assets/fonts/Inter-SemiBold.ttf',
    'assets/fonts/Inter-Bold.ttf',
  ]);
  await _font('Inter Display', <String>[
    'assets/fonts/InterDisplay-SemiBold.ttf',
    'assets/fonts/InterDisplay-Bold.ttf',
  ]);
  final FontLoader icons = FontLoader('packages/cupertino_icons/CupertinoIcons')
    ..addFont(rootBundle.load('packages/cupertino_icons/assets/CupertinoIcons.ttf'));
  await icons.load();
  const String win = 'C:/Windows/Fonts';
  for (final String family in <String>[
    'Segoe UI Variable Text',
    'Segoe UI Variable Display',
    'Segoe UI Variable',
  ]) {
    await _font(family, <String>['$win/SegUIVar.ttf']);
  }
  await _font('Segoe UI', <String>['$win/segoeui.ttf', '$win/seguisb.ttf']);
  await _font('Cascadia Mono', <String>['$win/CascadiaMono.ttf', '$win/consola.ttf']);
  final String sdk = Platform.environment['FLUTTER_ROOT'] ??
      '${Platform.environment['LOCALAPPDATA']}/flutter';
  await _font('MaterialIcons', <String>[
    '$sdk/bin/cache/artifacts/material_fonts/materialicons-regular.otf',
  ]);
}

void main() {
  final String outDir = Platform.environment['SHAREE_SHOTS'] ?? 'build/screenshots';
  final GlobalKey boundary = GlobalKey();

  setUpAll(() async {
    TestWidgetsFlutterBinding.ensureInitialized();
    await _loadFonts();
  });

  Future<void> shot(WidgetTester tester, String name) async {
    debugDisableShadows = false;
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump(const Duration(milliseconds: 600));
    await tester.runAsync(() async {
      final RenderRepaintBoundary ro =
          boundary.currentContext!.findRenderObject()! as RenderRepaintBoundary;
      final ui.Image image = await ro.toImage();
      final ByteData? png = await image.toByteData(format: ui.ImageByteFormat.png);
      File('$outDir/$name.png')
        ..createSync(recursive: true)
        ..writeAsBytesSync(png!.buffer.asUint8List());
      image.dispose();
    });
    debugDisableShadows = true;
    expect(tester.takeException(), isNull, reason: 'Render error in $name');
  }

  Future<AppState> open(WidgetTester tester, Size size, int theme) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final AppState state = AppState();
    state.debugInstallDemoData();
    await state.setSetting('theme', theme);
    await tester.pump(const Duration(seconds: 4));
    // Decode the logo on the real event loop before the first captured frame.
    await tester.pumpWidget(const SizedBox());
    await tester.runAsync(() => precacheImage(
          const AssetImage('assets/sharee.png'),
          tester.element(find.byType(SizedBox)),
        ));
    await tester.pumpWidget(RepaintBoundary(
      key: boundary,
      child: ChangeNotifierProvider<AppState>.value(
        value: state,
        child: const ShareeApp(),
      ),
    ));
    return state;
  }

  for (final int theme in <int>[1, 2]) {
    final String t = theme == 1 ? 'light' : 'dark';
    testWidgets('pages $t', (WidgetTester tester) async {
      final AppState state = await open(tester, const Size(1240, 780), theme);
      for (final (int, String) p in <(int, String)>[
        (0, 'nearby'),
        (1, 'transfers'),
        (2, 'history'),
        (3, 'settings'),
      ]) {
        state.setPage(p.$1);
        await shot(tester, '$t-${p.$2}');
      }
    });
  }

  testWidgets('small window', (WidgetTester tester) async {
    final AppState state = await open(tester, const Size(980, 640), 1);
    await shot(tester, 'small-nearby');
    state.setPage(3);
    await shot(tester, 'small-settings');
    state.setPage(0);
    await tester.pump(const Duration(milliseconds: 400));
    await tester.tap(find.text('Everyone').first);
    await shot(tester, 'small-dropdown');
  });

  testWidgets('phone', (WidgetTester tester) async {
    onAndroid = true;
    addTearDown(() => onAndroid = false);
    final AppState state = await open(tester, const Size(393, 800), 1);
    for (final (int, String) p in <(int, String)>[
      (0, 'nearby'),
      (1, 'transfers'),
      (2, 'history'),
      (3, 'settings'),
    ]) {
      state.setPage(p.$1);
      await shot(tester, 'phone-${p.$2}');
    }
    state.setPage(0);
    await state.pickAndStage();
    await shot(tester, 'phone-staged');
  });

  testWidgets('empty', (WidgetTester tester) async {
    final AppState state = await open(tester, const Size(1240, 780), 1);
    await state.clearFinished();
    await state.clearHistory();
    await tester.pump(const Duration(seconds: 4));
    state.setPage(2);
    await shot(tester, 'empty-history');
  });

  for (final int theme in <int>[1, 2]) {
    final String t = theme == 1 ? 'light' : 'dark';
    testWidgets('states $t', (WidgetTester tester) async {
      final AppState state = await open(tester, const Size(1120, 740), theme);
      await state.pickAndStage();
      await shot(tester, '$t-staged');
      await state.clearStaged();
      for (final String tab in <String>['Receiving', 'Security']) {
        state.setPage(3);
        await tester.pump(const Duration(milliseconds: 400));
        await tester.tap(find.text(tab));
        await shot(tester, '$t-settings-${tab.toLowerCase()}');
      }
      await tester.ensureVisible(find.text('Reset settings…'));
      await tester.pump();
      await tester.tap(find.text('Reset settings…'));
      await shot(tester, '$t-confirm');
      await tester.tap(find.text('Cancel'));
      await tester.pump(const Duration(milliseconds: 400));
      await tester.tap(find.text('1 year'));
      await shot(tester, '$t-menu');
      await tester.tapAt(const Offset(500, 30));
      await tester.pump(const Duration(milliseconds: 400));
      state.debugApplySnapshot(<String, dynamic>{
        'incoming': <String, dynamic>{
          'peer': 'Laptop',
          'initials': 'L',
          'title': 'Holiday photos (214 files)',
          'detail': '1.8 GB  ·  214 files  ·  via LAN',
          'names': 'IMG_0001.jpg, IMG_0002.jpg, IMG_0003.jpg',
          'text': '',
          'code': '123 456',
          'trusted': false,
          'need_code': true,
          'queue': '',
        },
      });
      await shot(tester, '$t-incoming');
      state.debugApplySnapshot(<String, dynamic>{
        'invite': <String, dynamic>{'peer': 'Laptop'},
      });
      await shot(tester, '$t-invite');
      state.debugApplySnapshot(<String, dynamic>{
        'text': <String, dynamic>{'from': 'Laptop', 'body': 'https://example.com/some/long/link'},
      });
      await shot(tester, '$t-text');
      state.debugApplySnapshot(<String, dynamic>{'peers': <Object>[]});
      state.setPage(0);
      await shot(tester, '$t-nearby-empty');
      await tester.tap(find.text('Add by IP'));
      await shot(tester, '$t-manual');
    });
  }

  testWidgets('starting', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1120, 740);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(RepaintBoundary(
      key: boundary,
      child: ChangeNotifierProvider<AppState>.value(
        value: AppState(),
        child: const ShareeApp(),
      ),
    ));
    await shot(tester, 'starting');
  });

  testWidgets('toggle', (WidgetTester tester) async {
    final AppState state = await open(tester, const Size(1240, 780), 1);
    state.setPage(3);
    await shot(tester, 'toggle-before');
    await state.setSetting('auto_accept_trusted', false);
    await state.setSetting('ask_save_location', true);
    await shot(tester, 'toggle-after');
  });
}
