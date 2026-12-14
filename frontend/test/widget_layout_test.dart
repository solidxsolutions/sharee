// Layout regression suite: renders the whole app with filled demo data at
// several window sizes in both appearances and across all pages. Any RenderFlex
// overflow, missing asset, or render exception fails the test — this is the
// automated companion to the manual visual audit (frontend/AUDIT.md).
//
// NOTE: the app runs continuous animations (aurora, radar, orb heroes), so these
// tests pump fixed durations instead of pumpAndSettle.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:provider/provider.dart';
import 'package:sharee_ui/app.dart';
import 'package:sharee_ui/core/platform.dart';
import 'package:sharee_ui/core/state.dart';
import 'package:sharee_ui/core/visual/controls.dart';
import 'package:sharee_ui/core/visual/glass.dart';

const List<Size> _sizes = <Size>[
  Size(1600, 900),
  Size(1240, 780),
  Size(1000, 640),
];

Future<void> _pumpApp(WidgetTester tester, AppState state) async {
  await tester.pumpWidget(
    MultiProvider(
      providers: [
        ChangeNotifierProvider<AppState>.value(value: state),
      ],
      child: const ShareeApp(),
    ),
  );
  // Give the shell/dialog fade-ins and page switch animations time to finish.
  await tester.pump(const Duration(milliseconds: 500));
}

/// Pumps, advances any in-flight animations, and asserts no render exception.
Future<void> _visitPages(WidgetTester tester, AppState state) async {
  for (final int page in <int>[0, 1, 2, 3]) {
    state.setPage(page);
    await tester.pump(const Duration(milliseconds: 100)); // switch begins
    await tester.pump(const Duration(milliseconds: 500)); // switch completes
    expect(tester.takeException(), isNull,
        reason: 'render exception on page $page');
  }
}

/// Installs demo data and sets the theme. In demo mode the first
/// `setSetting` also shows a "changes are local" toast; pump past its
/// auto-dismiss timer so no timer is pending when the test ends.
Future<AppState> _demoState(WidgetTester tester, int theme) async {
  final AppState state = AppState();
  state.debugInstallDemoData();
  await state.setSetting('theme', theme);
  await tester.pump(const Duration(seconds: 4));
  return state;
}

void main() {
  testWidgets('reduced motion stops shimmer and skips entrance animations', (
    WidgetTester tester,
  ) async {
    Widget sample(bool reduce) => MediaQuery(
      data: MediaQueryData(disableAnimations: reduce),
      child: const Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: GlassEntrance(child: AppProgressBar(indeterminate: true)),
        ),
      ),
    );

    await tester.pumpWidget(sample(false));
    await tester.pump(const Duration(milliseconds: 400));
    expect(tester.hasRunningAnimations, isTrue);
    await tester.pumpWidget(sample(true));
    await tester.pump();
    expect(tester.hasRunningAnimations, isFalse);
  });

  testWidgets('every page renders with demo data at 3 sizes (light)', (
    WidgetTester tester,
  ) async {
    for (final Size size in _sizes) {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final AppState state = AppState();
      state.debugInstallDemoData();
      await state.setSetting('theme', 1); // light
      await _demoState(tester, 1);
      await _pumpApp(tester, state);
      await _visitPages(tester, state);
    }
  });

  testWidgets('every page renders with demo data at 3 sizes (dark)', (
    WidgetTester tester,
  ) async {
    for (final Size size in _sizes) {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final AppState state = AppState();
      state.debugInstallDemoData();
      await state.setSetting('theme', 2); // dark
      await _demoState(tester, 2);
      await _pumpApp(tester, state);
      await _visitPages(tester, state);
    }
  });

  testWidgets('pages render with empty data (live engine shape)', (
    WidgetTester tester,
  ) async {
    tester.view.physicalSize = const Size(1240, 780);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final AppState state = AppState();
    state.debugInstallDemoData();
    await state.clearFinished();
    await state.clearHistory();
    // Also burns the demo toast timer (setSetting shows it once).
    await _demoState(tester, 1);
    await _pumpApp(tester, state);
    await _visitPages(tester, state);
  });

  for (final double textSize in <double>[1.0, 1.3]) {
    testWidgets('every page and dialog fits a phone (text $textSize)', (
      WidgetTester tester,
    ) async {
      onAndroid = true;
      addTearDown(() => onAndroid = false);
      tester.view.physicalSize = const Size(360, 720);
      tester.view.devicePixelRatio = 1.0;
      tester.platformDispatcher.textScaleFactorTestValue = textSize;
      addTearDown(tester.view.reset);
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      final AppState state = await _demoState(tester, 1);
      await _pumpApp(tester, state);
      expect(find.text('Nearby'), findsWidgets);
      await _visitPages(tester, state);
      for (final String tab in <String>['General', 'Receiving', 'Security']) {
        await tester.ensureVisible(find.text(tab).first);
        await tester.tap(find.text(tab).first);
        await tester.pump(const Duration(milliseconds: 400));
        expect(tester.takeException(), isNull, reason: 'settings tab $tab');
        expect(find.text('Parallel streams'), findsNothing);
        expect(find.text('Chunk size'), findsNothing);
        if (tab == 'General') {
          final Finder more = find.text('More options').first;
          await tester.ensureVisible(more);
          await tester.tap(more);
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 300));
          expect(find.text('Device ID'), findsOneWidget);
        }
      }
      state.setPage(0);
      await state.pickAndStage();
      await tester.pump(const Duration(milliseconds: 400));
      expect(tester.takeException(), isNull, reason: 'staged files');
      state.debugApplySnapshot(<String, dynamic>{
        'incoming': <String, dynamic>{
          'peer': 'Laptop',
          'initials': 'L',
          'title': 'Holiday photos (214 files)',
          'detail': '1.8 GB  ·  214 files  ·  via LAN',
          'names': 'IMG_0001.jpg, IMG_0002.jpg, IMG_0003.jpg',
          'code': '123 456',
          'need_code': true,
        },
      });
      await tester.pump(const Duration(milliseconds: 400));
      expect(tester.takeException(), isNull, reason: 'incoming dialog');
      state.debugApplySnapshot(<String, dynamic>{
        'invite': <String, dynamic>{'peer': 'Laptop'},
      });
      await tester.pump(const Duration(milliseconds: 400));
      expect(tester.takeException(), isNull, reason: 'invite dialog');
    });
  }

  testWidgets('the back button returns to Nearby', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(360, 720);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final AppState state = await _demoState(tester, 1);
    await _pumpApp(tester, state);
    state.setPage(2);
    await tester.pump(const Duration(milliseconds: 400));
    await tester.binding.handlePopRoute();
    await tester.pump(const Duration(milliseconds: 400));
    expect(state.page, 0);
  });

  testWidgets('toast pill shows and auto-dismisses', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1240, 780);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final AppState state = AppState();
    state.debugInstallDemoData();
    await _pumpApp(tester, state);
    state.showToast('Copied to clipboard');
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.text('Copied to clipboard'), findsOneWidget);
    // Auto-dismiss is 3.5 s.
    await tester.pump(const Duration(seconds: 4));
    await tester.pump(const Duration(milliseconds: 200));
    expect(find.text('Copied to clipboard'), findsNothing);
  });

  testWidgets('nav switches pages (transfers list and settings render)', (
    WidgetTester tester,
  ) async {
    tester.view.physicalSize = const Size(1240, 780);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final AppState state = AppState();
    state.debugInstallDemoData();
    await _pumpApp(tester, state);
    state.setPage(1);
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Clear finished'), findsOneWidget);
    state.setPage(3);
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Changes apply immediately.'), findsOneWidget);
  });
}
