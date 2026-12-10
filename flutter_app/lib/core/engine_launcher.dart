// Starts the Rust engine (sharee-engine.exe) when it is not running yet.

import 'dart:io';

class EngineLauncher {
  const EngineLauncher._();

  /// Starts the engine in the background. False when it is not installed.
  static Future<bool> launch() async {
    final String? exe = _find();
    if (exe == null) {
      return false;
    }
    final String config = Platform.environment['SHAREE_CONFIG_DIR'] ?? '';
    try {
      await Process.start(
        exe,
        <String>[
          '--background',
          if (config.isNotEmpty) ...<String>['--config', config],
          if (Platform.environment['SHAREE_NO_SHELL'] == '1')
            '--no-shell-integration',
        ],
        workingDirectory: File(exe).parent.path,
        mode: ProcessStartMode.detached,
      );
      return true;
    } on ProcessException {
      return false;
    }
  }

  /// Next to this program when installed; in the Cargo output folder when
  /// running from the source tree.
  static String? _find() {
    const String name = 'sharee-engine.exe';
    Directory dir = File(Platform.resolvedExecutable).parent;
    final File installed = File('${dir.path}\\$name');
    if (installed.existsSync()) {
      return installed.path;
    }
    for (int i = 0; i < 8; i++) {
      for (final String build in const <String>['release', 'debug']) {
        final File f = File('${dir.path}\\target\\$build\\$name');
        if (f.existsSync()) {
          return f.path;
        }
      }
      if (dir.parent.path == dir.path) {
        break;
      }
      dir = dir.parent;
    }
    return null;
  }
}
