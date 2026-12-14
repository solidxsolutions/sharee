// The small platform channel to the Windows runner: the macOS-style window
// controls (drag, zoom, minimize, close), the frame hairline colour, bringing
// the window to the front, and files dropped onto the window.

import 'package:flutter/services.dart';

class NativeWindow {
  const NativeWindow._();

  static const MethodChannel _channel = MethodChannel('sharee/window');

  static Future<void> setDarkTitleBar(bool dark) => _call('setDarkTitleBar', dark);

  /// Starts a native window drag from the custom title area (see
  /// [WindowDragArea]). Aero snap and drag-to-top maximize keep working.
  static Future<void> startDrag() => _call('startDrag');

  /// Zooms (maximizes) the window, or restores it when it already is zoomed —
  /// what the green traffic light and a title double-click do on macOS.
  static Future<void> toggleZoom() => _call('toggleZoom');

  /// Minimizes the window — the yellow traffic light.
  static Future<void> minimize() => _call('minimize');

  /// Closes the window the same way the removed native close button did.
  static Future<void> closeWindow() => _call('close');

  /// Whether the window is currently maximized ("zoomed"). False in tests.
  static Future<bool> isZoomed() async {
    try {
      return await _channel.invokeMethod<bool>('isZoomed') ?? false;
    } on MissingPluginException {
      // Widget tests.
      return false;
    } on PlatformException {
      // Cosmetic only.
      return false;
    }
  }

  /// Restores and focuses the window.
  static Future<void> bringToFront() => _call('bringToFront');

  /// Calls [onDrop] with the paths of files dropped from Explorer, and
  /// [onZoomed] when the window is maximized or restored.
  static void listenForDrops(void Function(List<String> paths) onDrop,
      {void Function(bool zoomed)? onZoomed}) {
    _channel.setMethodCallHandler((MethodCall call) async {
      if (call.method == 'filesDropped' && call.arguments is List) {
        onDrop((call.arguments as List<Object?>).whereType<String>().toList());
      } else if (call.method == 'windowZoomed' && call.arguments is bool) {
        onZoomed?.call(call.arguments as bool);
      }
      return null;
    });
  }

  /// The channel only exists in the Windows runner; elsewhere this does nothing.
  static Future<void> _call(String method, [Object? args]) async {
    try {
      await _channel.invokeMethod<void>(method, args);
    } on MissingPluginException {
      // Widget tests.
    } on PlatformException {
      // Cosmetic only.
    }
  }
}
