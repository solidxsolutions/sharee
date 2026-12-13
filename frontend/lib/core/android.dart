// The channel to the Android side of the app (android/app/src/main/kotlin).

import 'package:flutter/services.dart';

class Android {
  const Android._();

  static const MethodChannel _channel = MethodChannel('sharee/android');

  /// Starts the engine (in the app's background service) and returns the folder that
  /// holds its bridge.json. Throws a [PlatformException] when it can't start.
  static Future<String> start() async =>
      await _channel.invokeMethod<String>('start') ?? '';

  /// Shows the file picker, or the folder picker.
  static Future<List<String>> pick({required bool folder}) async =>
      await _channel.invokeListMethod<String>(folder ? 'pickFolder' : 'pickFiles') ??
      const <String>[];

  /// Files other apps shared with Sharee: those waiting now, and later ones.
  static Future<void> listenForShares(void Function(List<String> paths) onShared) async {
    _channel.setMethodCallHandler((MethodCall call) async {
      if (call.method == 'shared') {
        onShared((call.arguments as List<Object?>).whereType<String>().toList());
      }
      return null;
    });
    final List<String>? waiting =
        await _channel.invokeListMethod<String>('takeShared');
    if (waiting != null && waiting.isNotEmpty) {
      onShared(waiting);
    }
  }
}
