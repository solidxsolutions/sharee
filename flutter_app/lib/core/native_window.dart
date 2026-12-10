// The small platform channel to the Windows runner: title bar colour, bringing
// the window to the front, and files dropped onto the window.

import 'package:flutter/services.dart';

class NativeWindow {
  const NativeWindow._();

  static const MethodChannel _channel = MethodChannel('sharee/window');

  static Future<void> setDarkTitleBar(bool dark) => _call('setDarkTitleBar', dark);

  /// Restores and focuses the window.
  static Future<void> bringToFront() => _call('bringToFront');

  /// Calls [onDrop] with the paths of files dropped from Explorer.
  static void listenForDrops(void Function(List<String> paths) onDrop) {
    _channel.setMethodCallHandler((MethodCall call) async {
      if (call.method == 'filesDropped' && call.arguments is List) {
        onDrop((call.arguments as List<Object?>).whereType<String>().toList());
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
