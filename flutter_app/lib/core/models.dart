// Data models mirroring the JSON payloads of the engine bridge.
//
// Everything here is immutable. `fromJson` factories never throw: they accept
// the snake_case keys documented in docs/ENGINE_BRIDGE_PROTOCOL.md, tolerate
// missing keys, ignore unknown ones, and coerce loosely typed values (the
// daemon may send `1` for a bool or `"47821"` for a port).

import 'package:flutter/foundation.dart';

/// Reads a JSON object, returning an empty map for anything else.
Map<String, dynamic> jsonObject(Object? value) {
  if (value is Map<String, dynamic>) {
    return value;
  }
  if (value is Map) {
    return value.map<String, dynamic>(
      (Object? key, Object? val) => MapEntry<String, dynamic>(key.toString(), val),
    );
  }
  return const <String, dynamic>{};
}

/// Reads a JSON array of objects, skipping entries that are not objects.
List<T> jsonObjectList<T>(Object? value, T Function(Map<String, dynamic>) parse) {
  if (value is! List) {
    return <T>[];
  }
  final List<T> out = <T>[];
  for (final Object? entry in value) {
    if (entry is Map) {
      out.add(parse(jsonObject(entry)));
    }
  }
  return List<T>.unmodifiable(out);
}

/// Reads a string, falling back when the value is null or not a string.
String jsonString(Object? value, [String fallback = '']) {
  if (value is String) {
    return value;
  }
  if (value == null) {
    return fallback;
  }
  return value.toString();
}

/// Reads an integer (accepting doubles and numeric strings).
int jsonInt(Object? value, [int fallback = 0]) {
  if (value is int) {
    return value;
  }
  if (value is num) {
    return value.toInt();
  }
  if (value is String) {
    return int.tryParse(value.trim()) ?? double.tryParse(value.trim())?.toInt() ?? fallback;
  }
  return fallback;
}

/// Reads a double (accepting ints and numeric strings).
double jsonDouble(Object? value, [double fallback = 0]) {
  if (value is double) {
    return value;
  }
  if (value is num) {
    return value.toDouble();
  }
  if (value is String) {
    return double.tryParse(value.trim()) ?? fallback;
  }
  return fallback;
}

/// Reads a bool (accepting 0/1 and "true"/"false").
bool jsonBool(Object? value, [bool fallback = false]) {
  if (value is bool) {
    return value;
  }
  if (value is num) {
    return value != 0;
  }
  if (value is String) {
    final String v = value.trim().toLowerCase();
    if (v == 'true' || v == '1' || v == 'yes') {
      return true;
    }
    if (v == 'false' || v == '0' || v == 'no') {
      return false;
    }
  }
  return fallback;
}

/// Two-letter avatar text for a device name, matching `sharee_core::util::initials`.
String initialsFor(String name) {
  final List<String> words = name
      .split(RegExp(r'[\s\-_]+'))
      .where((String word) => word.isNotEmpty)
      .take(2)
      .toList(growable: false);
  if (words.isEmpty) {
    return '?';
  }
  final StringBuffer out = StringBuffer();
  for (final String word in words) {
    out.write(word.substring(0, 1).toUpperCase());
  }
  return out.toString();
}

/// This PC's identity, as reported by the engine.
@immutable
class DeviceInfo {
  const DeviceInfo({
    required this.name,
    required this.id,
    required this.fingerprint,
    required this.port,
    required this.version,
    this.address = '',
  });

  factory DeviceInfo.fromJson(Map<String, dynamic> json) {
    return DeviceInfo(
      name: jsonString(json['name'], 'This device'),
      id: jsonString(json['id']),
      fingerprint: jsonString(json['fingerprint']),
      port: jsonInt(json['port'], 47798),
      version: jsonString(json['version'], '0.1.0'),
      address: jsonString(json['address']),
    );
  }

  final String name;
  final String id;
  final String fingerprint;
  final int port;
  final String version;

  /// `ip:port` on the local network; empty when offline.
  final String address;

  /// Avatar text for this device ("DO" for "Desktop-oil2f0u").
  String get initials => initialsFor(name);
}

/// A device discovered on the network (or added manually by address).
@immutable
class Peer {
  const Peer({
    required this.id,
    required this.name,
    required this.initials,
    required this.status,
    this.lan = false,
    this.ble = false,
    this.direct = false,
    this.bt = false,
    this.receiving = true,
    this.trusted = false,
    this.busy = false,
    this.signal = -1,
  });

  factory Peer.fromJson(Map<String, dynamic> json) {
    return Peer(
      id: jsonString(json['id']),
      name: jsonString(json['name'], 'Unknown device'),
      initials: jsonString(json['initials']) != ''
          ? jsonString(json['initials'])
          : initialsFor(jsonString(json['name'], '?')),
      status: jsonString(json['status']),
      lan: jsonBool(json['lan']),
      ble: jsonBool(json['ble']),
      direct: jsonBool(json['direct']),
      bt: jsonBool(json['bt']),
      receiving: jsonBool(json['receiving'], true),
      trusted: jsonBool(json['trusted']),
      busy: jsonBool(json['busy']),
      signal: jsonInt(json['signal'], -1),
    );
  }

  final String id;
  final String name;
  final String initials;
  final String status;
  final bool lan;
  final bool ble;
  final bool direct;
  final bool bt;
  final bool receiving;
  final bool trusted;
  final bool busy;

  /// 0..4 signal bars, -1 when unknown.
  final int signal;
}

/// One row in the Transfers page.
@immutable
class TransferItem {
  const TransferItem({
    required this.id,
    required this.incoming,
    required this.title,
    required this.peer,
    required this.link,
    required this.state,
    required this.detail,
    this.progress = 0,
    this.indeterminate = false,
    this.active = false,
    this.done = false,
    this.failed = false,
    this.paused = false,
    this.canPause = false,
    this.code = '',
  });

  factory TransferItem.fromJson(Map<String, dynamic> json) {
    return TransferItem(
      id: jsonString(json['id']),
      incoming: jsonBool(json['incoming']),
      title: jsonString(json['title'], 'Transfer'),
      peer: jsonString(json['peer']),
      link: jsonString(json['link']),
      state: jsonString(json['state']),
      detail: jsonString(json['detail']),
      progress: jsonDouble(json['progress']).clamp(0.0, 1.0),
      indeterminate: jsonBool(json['indeterminate']),
      active: jsonBool(json['active']),
      done: jsonBool(json['done']),
      failed: jsonBool(json['failed']),
      paused: jsonBool(json['paused']),
      canPause: jsonBool(json['can_pause']),
      code: jsonString(json['code']),
    );
  }

  final String id;
  final bool incoming;
  final String title;
  final String peer;
  final String link;
  final String state;
  final String detail;

  /// 0..1 completion fraction.
  final double progress;
  final bool indeterminate;
  final bool active;
  final bool done;
  final bool failed;
  final bool paused;
  final bool canPause;

  /// Verification code shown for the transfer, if any.
  final String code;

  TransferItem copyWith({
    String? state,
    String? detail,
    double? progress,
    bool? indeterminate,
    bool? active,
    bool? done,
    bool? failed,
    bool? paused,
    bool? canPause,
    String? code,
  }) {
    return TransferItem(
      id: id,
      incoming: incoming,
      title: title,
      peer: peer,
      link: link,
      state: state ?? this.state,
      detail: detail ?? this.detail,
      progress: progress ?? this.progress,
      indeterminate: indeterminate ?? this.indeterminate,
      active: active ?? this.active,
      done: done ?? this.done,
      failed: failed ?? this.failed,
      paused: paused ?? this.paused,
      canPause: canPause ?? this.canPause,
      code: code ?? this.code,
    );
  }
}

/// One row in the History page (also used for the settings retention copy).
@immutable
class HistoryItem {
  const HistoryItem({
    required this.id,
    required this.incoming,
    required this.title,
    required this.peer,
    required this.when,
    required this.size,
    required this.ok,
    required this.status,
    this.canOpen = false,
    this.canResend = false,
  });

  factory HistoryItem.fromJson(Map<String, dynamic> json) {
    return HistoryItem(
      id: jsonString(json['id']),
      incoming: jsonBool(json['incoming']),
      title: jsonString(json['title'], 'Transfer'),
      peer: jsonString(json['peer']),
      when: jsonString(json['when']),
      size: jsonString(json['size']),
      ok: jsonBool(json['ok'], true),
      status: jsonString(json['status']),
      canOpen: jsonBool(json['can_open']),
      canResend: jsonBool(json['can_resend']),
    );
  }

  final String id;
  final bool incoming;
  final String title;
  final String peer;
  final String when;
  final String size;
  final bool ok;
  final String status;
  final bool canOpen;
  final bool canResend;
}

/// A device that always auto-accepts transfers from this PC.
@immutable
class TrustedDevice {
  const TrustedDevice({
    required this.id,
    required this.name,
    required this.fingerprint,
    required this.added,
  });

  factory TrustedDevice.fromJson(Map<String, dynamic> json) {
    return TrustedDevice(
      id: jsonString(json['id']),
      name: jsonString(json['name'], 'Unknown device'),
      fingerprint: jsonString(json['fingerprint']),
      added: jsonString(json['added']),
    );
  }

  final String id;
  final String name;
  final String fingerprint;
  final String added;
}

/// A pending incoming transfer that needs an accept/decline answer.
@immutable
class IncomingRequest {
  const IncomingRequest({
    required this.peer,
    required this.initials,
    required this.title,
    required this.detail,
    this.names = '',
    this.text = '',
    this.code = '',
    this.trusted = false,
    this.needCode = false,
    this.queue = '',
  });

  factory IncomingRequest.fromJson(Map<String, dynamic> json) {
    return IncomingRequest(
      peer: jsonString(json['peer']),
      initials: jsonString(json['initials']) != ''
          ? jsonString(json['initials'])
          : initialsFor(jsonString(json['peer'], '?')),
      title: jsonString(json['title'], 'Files'),
      detail: jsonString(json['detail']),
      names: jsonString(json['names']),
      text: jsonString(json['text']),
      code: jsonString(json['code']),
      trusted: jsonBool(json['trusted']),
      needCode: jsonBool(json['need_code']),
      queue: jsonString(json['queue']),
    );
  }

  final String peer;
  final String initials;
  final String title;
  final String detail;

  /// Comma separated list of incoming file names.
  final String names;

  /// Optional text message attached to the request.
  final String text;

  /// Six-digit verification code.
  final String code;
  final bool trusted;
  final bool needCode;

  /// e.g. "+2 more waiting".
  final String queue;
}

/// A text message received from a peer.
@immutable
class TextRequest {
  const TextRequest({required this.from, required this.body});

  factory TextRequest.fromJson(Map<String, dynamic> json) {
    return TextRequest(
      from: jsonString(json['from'], 'Unknown device'),
      body: jsonString(json['body']),
    );
  }

  final String from;
  final String body;
}

/// A Wi-Fi Direct invitation that needs an accept/decline answer.
@immutable
class InviteRequest {
  const InviteRequest({required this.peer});

  factory InviteRequest.fromJson(Map<String, dynamic> json) {
    return InviteRequest(peer: jsonString(json['peer'], 'A nearby device'));
  }

  final String peer;
}

/// The full settings snapshot (mirrors `sharee_core::settings::Settings`).
@immutable
class SettingsModel {
  const SettingsModel({
    required this.deviceName,
    required this.receiveMode,
    this.receiveDetail = '',
    this.saveDir = '',
    this.autoAcceptTrusted = true,
    this.askSaveLocation = false,
    this.openFolderWhenDone = false,
    this.conflictPolicy = 0,
    this.copyTextToClipboard = true,
    this.lanEnabled = true,
    this.bleEnabled = true,
    this.wifiDirectEnabled = true,
    this.bluetoothTransferEnabled = false,
    this.preferredLink = 0,
    this.tcpPort = 47798,
    this.parallelStreams = 0,
    this.chunkSizeMib = 1,
    this.compression = 'auto',
    this.bandwidthLimitMbs = 0,
    this.requireCodeForNew = false,
    this.notifications = true,
    this.notificationSound = true,
    this.launchAtStartup = true,
    this.startMinimized = false,
    this.closeToTray = true,
    this.theme = 0,
    this.explorerMenu = true,
    this.logLevel = 'info',
    this.historyDays = 365,
    this.firewallStatus = 'Allowed',
    this.firewallOk = true,
  });

  factory SettingsModel.fromJson(Map<String, dynamic> json) {
    return SettingsModel(
      deviceName: jsonString(json['device_name'], 'This device'),
      receiveMode: jsonInt(json['receive_mode'], receiveEveryone)
          .clamp(0, receiveModeLabels.length - 1),
      receiveDetail: jsonString(json['receive_detail']),
      saveDir: jsonString(json['save_dir']),
      autoAcceptTrusted: jsonBool(json['auto_accept_trusted'], true),
      askSaveLocation: jsonBool(json['ask_save_location']),
      openFolderWhenDone: jsonBool(json['open_folder_when_done']),
      conflictPolicy: jsonInt(json['conflict_policy']).clamp(0, 2),
      copyTextToClipboard: jsonBool(json['copy_text_to_clipboard'], true),
      lanEnabled: jsonBool(json['lan_enabled'], true),
      bleEnabled: jsonBool(json['ble_enabled'], true),
      wifiDirectEnabled: jsonBool(json['wifi_direct_enabled'], true),
      bluetoothTransferEnabled: jsonBool(json['bluetooth_transfer_enabled']),
      preferredLink: jsonInt(json['preferred_link']).clamp(0, 2),
      tcpPort: jsonInt(json['tcp_port'], 47798),
      parallelStreams: jsonInt(json['parallel_streams']),
      chunkSizeMib: jsonInt(json['chunk_size_mib'], 1),
      compression: _normaliseCompression(json['compression']),
      bandwidthLimitMbs: jsonInt(json['bandwidth_limit_mbs']),
      requireCodeForNew: jsonBool(json['require_code_for_new']),
      notifications: jsonBool(json['notifications'], true),
      notificationSound: jsonBool(json['notification_sound'], true),
      launchAtStartup: jsonBool(json['launch_at_startup'], true),
      startMinimized: jsonBool(json['start_minimized']),
      closeToTray: jsonBool(json['close_to_tray'], true),
      theme: jsonInt(json['theme']).clamp(0, 2),
      explorerMenu: jsonBool(json['explorer_menu'], true),
      logLevel: _normaliseLogLevel(json['log_level']),
      historyDays: jsonInt(json['history_days'], 365),
      firewallStatus: jsonString(json['firewall_status'], 'Allowed'),
      firewallOk: jsonBool(json['firewall_ok'], true),
    );
  }

  /// Sensible factory defaults; used by demo mode and "Reset all settings".
  factory SettingsModel.defaults() => const SettingsModel(
        deviceName: 'This device',
        receiveMode: receiveEveryone,
        receiveDetail: 'Anyone on the network can send',
        saveDir: '',
      );

  /// "Receiving off", "Trusted devices only", "Everyone for 10 minutes", "Everyone"
  static const List<String> receiveModeLabels = <String>[
    'Receiving off',
    'Trusted devices only',
    'Everyone for 10 minutes',
    'Everyone',
  ];

  static const int receiveOff = 0;
  static const int receiveTrusted = 1;
  static const int receiveTenMinutes = 2;
  static const int receiveEveryone = 3;

  /// Who can send to this PC: 0 off, 1 trusted, 2 everyone 10 min, 3 everyone.
  final int receiveMode;
  final String deviceName;
  final String receiveDetail;
  final String saveDir;
  final bool autoAcceptTrusted;
  final bool askSaveLocation;
  final bool openFolderWhenDone;

  /// 0 keep both, 1 replace, 2 skip.
  final int conflictPolicy;
  final bool copyTextToClipboard;
  final bool lanEnabled;
  final bool bleEnabled;
  final bool wifiDirectEnabled;
  final bool bluetoothTransferEnabled;

  /// 0 auto, 1 LAN only, 2 Wi-Fi Direct only.
  final int preferredLink;
  final int tcpPort;
  final int parallelStreams;
  final int chunkSizeMib;

  /// "auto", "off" or "on".
  final String compression;
  final int bandwidthLimitMbs;
  final bool requireCodeForNew;
  final bool notifications;
  final bool notificationSound;
  final bool launchAtStartup;
  final bool startMinimized;
  final bool closeToTray;

  /// 0 system, 1 light, 2 dark.
  final int theme;
  final bool explorerMenu;

  /// "error", "warn", "info" or "debug".
  final String logLevel;
  final int historyDays;
  final String firewallStatus;
  final bool firewallOk;

  /// Human readable version of [receiveMode].
  String get receiveModeLabel =>
      receiveModeLabels[receiveMode.clamp(0, receiveModeLabels.length - 1)];

  /// Applies one `settings.set` key locally (demo mode and optimistic updates).
  ///
  /// Unknown keys return the receiver unchanged; values are coerced so the
  /// daemon's loosely typed JSON never breaks the UI.
  SettingsModel applySetting(String key, Object? value) {
    switch (key) {
      case 'device_name':
        return copyWith(deviceName: jsonString(value, deviceName));
      case 'receive_mode':
        return copyWith(
          receiveMode: jsonInt(value, receiveMode).clamp(0, receiveModeLabels.length - 1),
        );
      case 'save_dir':
        return copyWith(saveDir: jsonString(value, saveDir));
      case 'auto_accept_trusted':
        return copyWith(autoAcceptTrusted: jsonBool(value, autoAcceptTrusted));
      case 'ask_save_location':
        return copyWith(askSaveLocation: jsonBool(value, askSaveLocation));
      case 'open_folder_when_done':
        return copyWith(openFolderWhenDone: jsonBool(value, openFolderWhenDone));
      case 'conflict_policy':
        return copyWith(conflictPolicy: jsonInt(value, conflictPolicy).clamp(0, 2));
      case 'copy_text_to_clipboard':
        return copyWith(copyTextToClipboard: jsonBool(value, copyTextToClipboard));
      case 'lan_enabled':
        return copyWith(lanEnabled: jsonBool(value, lanEnabled));
      case 'ble_enabled':
        return copyWith(bleEnabled: jsonBool(value, bleEnabled));
      case 'wifi_direct_enabled':
        return copyWith(wifiDirectEnabled: jsonBool(value, wifiDirectEnabled));
      case 'bluetooth_transfer_enabled':
        return copyWith(
          bluetoothTransferEnabled: jsonBool(value, bluetoothTransferEnabled),
        );
      case 'preferred_link':
        return copyWith(preferredLink: jsonInt(value, preferredLink).clamp(0, 2));
      case 'tcp_port':
        return copyWith(tcpPort: jsonInt(value, tcpPort).clamp(1024, 65000));
      case 'parallel_streams':
        return copyWith(parallelStreams: jsonInt(value, parallelStreams).clamp(0, 8));
      case 'chunk_size_mib':
        return copyWith(chunkSizeMib: jsonInt(value, chunkSizeMib).clamp(1, 16));
      case 'compression':
        return copyWith(compression: _normaliseCompression(value));
      case 'bandwidth_limit_mbs':
        return copyWith(
          bandwidthLimitMbs: jsonInt(value, bandwidthLimitMbs).clamp(0, 10000),
        );
      case 'require_code_for_new':
        return copyWith(requireCodeForNew: jsonBool(value, requireCodeForNew));
      case 'notifications':
        return copyWith(notifications: jsonBool(value, notifications));
      case 'notification_sound':
        return copyWith(notificationSound: jsonBool(value, notificationSound));
      case 'launch_at_startup':
        return copyWith(launchAtStartup: jsonBool(value, launchAtStartup));
      case 'start_minimized':
        return copyWith(startMinimized: jsonBool(value, startMinimized));
      case 'close_to_tray':
        return copyWith(closeToTray: jsonBool(value, closeToTray));
      case 'theme':
        return copyWith(theme: jsonInt(value, theme).clamp(0, 2));
      case 'explorer_menu':
        return copyWith(explorerMenu: jsonBool(value, explorerMenu));
      case 'log_level':
        return copyWith(logLevel: _normaliseLogLevel(value));
      case 'history_days':
        return copyWith(historyDays: jsonInt(value, historyDays));
      default:
        return this;
    }
  }

  SettingsModel copyWith({
    String? deviceName,
    int? receiveMode,
    String? receiveDetail,
    String? saveDir,
    bool? autoAcceptTrusted,
    bool? askSaveLocation,
    bool? openFolderWhenDone,
    int? conflictPolicy,
    bool? copyTextToClipboard,
    bool? lanEnabled,
    bool? bleEnabled,
    bool? wifiDirectEnabled,
    bool? bluetoothTransferEnabled,
    int? preferredLink,
    int? tcpPort,
    int? parallelStreams,
    int? chunkSizeMib,
    String? compression,
    int? bandwidthLimitMbs,
    bool? requireCodeForNew,
    bool? notifications,
    bool? notificationSound,
    bool? launchAtStartup,
    bool? startMinimized,
    bool? closeToTray,
    int? theme,
    bool? explorerMenu,
    String? logLevel,
    int? historyDays,
    String? firewallStatus,
    bool? firewallOk,
  }) {
    return SettingsModel(
      deviceName: deviceName ?? this.deviceName,
      receiveMode: receiveMode ?? this.receiveMode,
      receiveDetail: receiveDetail ?? this.receiveDetail,
      saveDir: saveDir ?? this.saveDir,
      autoAcceptTrusted: autoAcceptTrusted ?? this.autoAcceptTrusted,
      askSaveLocation: askSaveLocation ?? this.askSaveLocation,
      openFolderWhenDone: openFolderWhenDone ?? this.openFolderWhenDone,
      conflictPolicy: conflictPolicy ?? this.conflictPolicy,
      copyTextToClipboard: copyTextToClipboard ?? this.copyTextToClipboard,
      lanEnabled: lanEnabled ?? this.lanEnabled,
      bleEnabled: bleEnabled ?? this.bleEnabled,
      wifiDirectEnabled: wifiDirectEnabled ?? this.wifiDirectEnabled,
      bluetoothTransferEnabled: bluetoothTransferEnabled ?? this.bluetoothTransferEnabled,
      preferredLink: preferredLink ?? this.preferredLink,
      tcpPort: tcpPort ?? this.tcpPort,
      parallelStreams: parallelStreams ?? this.parallelStreams,
      chunkSizeMib: chunkSizeMib ?? this.chunkSizeMib,
      compression: compression ?? this.compression,
      bandwidthLimitMbs: bandwidthLimitMbs ?? this.bandwidthLimitMbs,
      requireCodeForNew: requireCodeForNew ?? this.requireCodeForNew,
      notifications: notifications ?? this.notifications,
      notificationSound: notificationSound ?? this.notificationSound,
      launchAtStartup: launchAtStartup ?? this.launchAtStartup,
      startMinimized: startMinimized ?? this.startMinimized,
      closeToTray: closeToTray ?? this.closeToTray,
      theme: theme ?? this.theme,
      explorerMenu: explorerMenu ?? this.explorerMenu,
      logLevel: logLevel ?? this.logLevel,
      historyDays: historyDays ?? this.historyDays,
      firewallStatus: firewallStatus ?? this.firewallStatus,
      firewallOk: firewallOk ?? this.firewallOk,
    );
  }
}

/// Accepts `"auto"`/`"off"`/`"on"` as well as the Slint combo indices 0/1/2.
String _normaliseCompression(Object? value) {
  if (value is num) {
    return switch (value.toInt()) {
      1 => 'off',
      2 => 'on',
      _ => 'auto',
    };
  }
  final String text = jsonString(value, 'auto').trim().toLowerCase();
  return switch (text) {
    'off' || 'none' || 'disabled' => 'off',
    'on' || 'always' || 'enabled' => 'on',
    _ => 'auto',
  };
}

/// Accepts `"info"`-style names as well as the Slint combo indices 0..3.
String _normaliseLogLevel(Object? value) {
  const List<String> levels = <String>['error', 'warn', 'info', 'debug'];
  if (value is num) {
    return levels[jsonInt(value).clamp(0, levels.length - 1)];
  }
  final String text = jsonString(value, 'info').trim().toLowerCase();
  return switch (text) {
    'errors' || 'error' => 'error',
    'warnings' || 'warn' || 'warning' => 'warn',
    'debug' || 'trace' => 'debug',
    _ => 'info',
  };
}

/// Files waiting for the user to pick a device.
@immutable
class StagedFiles {
  const StagedFiles({
    required this.count,
    required this.label,
    this.names = '',
    this.size = '',
  });

  factory StagedFiles.fromJson(Map<String, dynamic> json) => StagedFiles(
        count: jsonInt(json['count']),
        label: jsonString(json['label']),
        names: jsonString(json['names']),
        size: jsonString(json['size']),
      );

  final int count;

  /// The file name, or "3 items".
  final String label;

  /// The first few names, for a tooltip.
  final String names;

  /// Total size; empty while it is still being added up.
  final String size;
}
