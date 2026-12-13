// Loopback TCP client for the Rust engine daemon.
//
// See docs/ENGINE_BRIDGE_PROTOCOL.md: the daemon writes
// `%APPDATA%\Sharee\bridge.json` ({port, token, pid, version}), listens on
// 127.0.0.1:<port> and speaks newline-delimited JSON. Requests are multiplexed
// by a numeric id; after an `auth` handshake the daemon pushes `state`
// snapshots plus `toast`/`log` events.
//
// The client never throws into caller code: connection problems become failed
// [BridgeReply]s or connection events, and it retries with exponential backoff
// so the UI recovers by itself when the engine is started later.

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import 'models.dart';

/// The answer to one bridge command.
@immutable
class BridgeReply {
  const BridgeReply({required this.ok, this.data, this.error});

  const BridgeReply.failure(String this.error)
      : ok = false,
        data = null;

  final bool ok;

  /// Decoded `data` field of the reply, usually a JSON object.
  final Object? data;

  /// Human readable error when [ok] is false.
  final String? error;

  /// [data] as a map, or null when it is not an object.
  Map<String, dynamic>? get dataMap => data is Map ? jsonObject(data) : null;
}

/// Something pushed by the daemon (or by the transport itself).
sealed class BridgeEvent {
  const BridgeEvent();
}

/// A full state snapshot. The UI replaces its state wholesale.
class BridgeStateEvent extends BridgeEvent {
  const BridgeStateEvent(this.state);

  final Map<String, dynamic> state;
}

/// A one-line toast message from the engine.
class BridgeToastEvent extends BridgeEvent {
  const BridgeToastEvent(this.message, {this.error = false});

  final String message;
  final bool error;
}

/// The engine asks the window to come to the front (tray icon, Explorer menu).
class BridgeShowEvent extends BridgeEvent {
  const BridgeShowEvent();
}

/// The engine is quitting for good ("Quit Sharee" in the tray).
class BridgeQuitEvent extends BridgeEvent {
  const BridgeQuitEvent();
}

/// A dev log line from the engine (optional, debug builds only).
class BridgeLogEvent extends BridgeEvent {
  const BridgeLogEvent(this.line);

  final String line;
}

/// Transport connection changed. Emitted on drops and on automatic reconnects
/// (the initial connect result is returned by [BridgeClient.connect] instead).
class BridgeConnectionEvent extends BridgeEvent {
  const BridgeConnectionEvent({required this.connected, this.error});

  final bool connected;
  final String? error;
}

/// One connect attempt, successful or not.
@immutable
class BridgeConnectResult {
  const BridgeConnectResult._({
    required this.connected,
    this.version,
    this.state = const <String, dynamic>{},
  }) : error = null;

  const BridgeConnectResult.failure(String this.error)
      : connected = false,
        version = null,
        state = const <String, dynamic>{};

  final bool connected;

  /// Engine version from the auth reply, when connected.
  final String? version;

  /// Full state snapshot from the auth reply, when connected.
  final Map<String, dynamic> state;

  /// Human readable failure reason, when not connected.
  final String? error;
}

/// Client for the Sharee engine bridge.
class BridgeClient {
  BridgeClient();

  // Reconnect backoff: 1s, 2s, then 4s forever (it is a local connection).
  static const Duration _maxBackoff = Duration(seconds: 4);

  /// Where the engine keeps bridge.json, when it is not the usual place (Android).
  static String configDir = '';

  /// Stream of daemon events plus connection changes.
  Stream<BridgeEvent> get events => _events.stream;

  /// True once the auth handshake succeeded and the socket is open.
  bool get isConnected => _connected;

  /// Why the last attempt failed, when it did.
  String? get lastError => _lastError;

  final StreamController<BridgeEvent> _events = StreamController<BridgeEvent>.broadcast();
  final Map<int, Completer<BridgeReply>> _pending = <int, Completer<BridgeReply>>{};

  Socket? _socket;
  StreamSubscription<String>? _lineSubscription;
  Future<BridgeConnectResult>? _connectFuture;
  Timer? _reconnectTimer;

  int _nextId = 1;
  int _reconnectAttempt = 0;
  bool _connected = false;
  bool _closed = false;
  String? _lastError;

  /// Tries to discover the daemon and authenticate.
  ///
  /// On failure a retry is scheduled automatically (unless [dispose] was
  /// called); on success the retry timer is cleared. The returned snapshot is
  /// not emitted on [events] — the caller applies the initial state itself.
  Future<BridgeConnectResult> connect({Duration timeout = const Duration(seconds: 5)}) {
    final Future<BridgeConnectResult>? inFlight = _connectFuture;
    if (inFlight != null) {
      return inFlight;
    }
    final Future<BridgeConnectResult> future = _doConnect(timeout);
    _connectFuture = future;
    unawaited(
      future.whenComplete(() {
        if (identical(_connectFuture, future)) {
          _connectFuture = null;
        }
      }),
    );
    return future;
  }

  /// Sends one command and awaits its reply. Never throws; failures are
  /// returned as `ok == false` replies.
  Future<BridgeReply> request(
    String cmd, {
    Map<String, Object?>? args,
    Duration timeout = const Duration(seconds: 8),
  }) async {
    final Socket? socket = _socket;
    if (!_connected || socket == null) {
      return const BridgeReply.failure('Not connected to the Sharee engine');
    }
    final int id = _nextId++;
    final Map<String, Object?> payload = <String, Object?>{'id': id, 'cmd': cmd};
    if (args != null && args.isNotEmpty) {
      payload['args'] = args;
    }
    final Completer<BridgeReply> completer = Completer<BridgeReply>();
    _pending[id] = completer;
    try {
      socket.add(utf8.encode('${jsonEncode(payload)}\n'));
    } catch (error) {
      _pending.remove(id);
      return BridgeReply.failure('Could not reach the Sharee engine: $error');
    }
    return completer.future.timeout(
      timeout,
      onTimeout: () {
        _pending.remove(id);
        return const BridgeReply.failure('The Sharee engine did not respond');
      },
    );
  }

  /// Forgets the engine, cancels retries and closes the socket/event stream.
  void dispose() {
    _closed = true;
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    _dropSocket();
    _connected = false;
    _failPending('The Sharee engine connection was closed');
    _events.close();
  }

  // ---------------------------------------------------------------- connecting

  Future<BridgeConnectResult> _doConnect(Duration timeout) async {
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    _dropSocket();
    _connected = false;

    try {
      final File? file = _bridgeFile();
      if (file == null) {
        return _connectFailed('Could not locate %APPDATA%');
      }
      if (!await file.exists()) {
        return _connectFailed('The Sharee engine is not running');
      }
      final String raw = await file.readAsString();
      final Map<String, dynamic> info = jsonObject(jsonDecode(raw));
      final int port = jsonInt(info['port']);
      final String token = jsonString(info['token']);
      final String version = jsonString(info['version'], '0.1.0');
      if (port <= 0 || token.isEmpty) {
        return _connectFailed('bridge.json is invalid');
      }

      final Socket socket = await Socket.connect(
        InternetAddress.loopbackIPv4,
        port,
        timeout: timeout,
      );
      try {
        socket.setOption(SocketOption.tcpNoDelay, true);
      } catch (_) {
        // Not fatal; the default option only adds a little latency.
      }
      _socket = socket;
      _lineSubscription = socket
          .cast<List<int>>()
          .transform(utf8.decoder)
          .transform(const LineSplitter())
          .listen(
            _handleLine,
            onError: (Object error) => _handleDisconnect('Connection error: $error'),
            onDone: () => _handleDisconnect('The Sharee engine closed the connection'),
            cancelOnError: true,
          );

      // Handshake: {"id":0,"cmd":"auth","token":"…"}.
      final Completer<BridgeReply> completer = Completer<BridgeReply>();
      _pending[0] = completer;
      socket.add(utf8.encode('${jsonEncode(<String, Object?>{'id': 0, 'cmd': 'auth', 'token': token})}\n'));
      final BridgeReply reply = await completer.future.timeout(
        timeout,
        onTimeout: () {
          _pending.remove(0);
          return const BridgeReply.failure('Authentication timed out');
        },
      );
      if (!reply.ok) {
        _dropSocket();
        return _connectFailed(reply.error ?? 'Authentication failed');
      }

      final Map<String, dynamic> data = reply.dataMap ?? const <String, dynamic>{};
      final Map<String, dynamic> state = jsonObject(data['state']);
      _connected = true;
      _lastError = null;
      _reconnectAttempt = 0;
      return BridgeConnectResult._(
        connected: true,
        version: jsonString(data['version'], version),
        state: state,
      );
    } catch (error) {
      _dropSocket();
      return _connectFailed(_describeError(error));
    }
  }

  BridgeConnectResult _connectFailed(String message) {
    _connected = false;
    _lastError = message;
    _scheduleReconnect();
    return BridgeConnectResult.failure(message);
  }

  /// Exponential backoff, capped at [_maxBackoff].
  void _scheduleReconnect() {
    if (_closed || _reconnectTimer != null) {
      return;
    }
    final int seconds = 1 << _reconnectAttempt.clamp(0, 4);
    final Duration delay = Duration(
      milliseconds: seconds * 1000 > _maxBackoff.inMilliseconds
          ? _maxBackoff.inMilliseconds
          : seconds * 1000,
    );
    _reconnectAttempt = (_reconnectAttempt + 1).clamp(0, 8);
    _reconnectTimer = Timer(delay, () {
      _reconnectTimer = null;
      unawaited(_retry());
    });
  }

  Future<void> _retry() async {
    if (_closed) {
      return;
    }
    final BridgeConnectResult result = await connect();
    if (!result.connected) {
      return; // connect() scheduled the next attempt.
    }
    _emit(BridgeConnectionEvent(connected: true));
    if (result.state.isNotEmpty) {
      _emit(BridgeStateEvent(result.state));
    }
  }

  // ------------------------------------------------------------------ traffic

  void _handleLine(String line) {
    final String trimmed = line.trim();
    if (trimmed.isEmpty) {
      return;
    }
    Object? decoded;
    try {
      decoded = jsonDecode(trimmed);
    } catch (_) {
      _emit(const BridgeLogEvent('Ignoring a malformed bridge line'));
      return;
    }
    if (decoded is! Map) {
      return;
    }
    final Map<String, dynamic> json = jsonObject(decoded);

    final Object? rawId = json['id'];
    if (rawId is num) {
      final Completer<BridgeReply>? pending = _pending.remove(rawId.toInt());
      if (pending != null && !pending.isCompleted) {
        pending.complete(_replyFromJson(json));
      }
      return;
    }

    switch (jsonString(json['event'])) {
      case 'state':
        _emit(BridgeStateEvent(jsonObject(json['data'])));
      case 'toast':
        final Map<String, dynamic> data = jsonObject(json['data']);
        _emit(BridgeToastEvent(
          jsonString(data['message']),
          error: jsonBool(data['error']),
        ));
      case 'show':
        _emit(const BridgeShowEvent());
      case 'quit':
        _emit(const BridgeQuitEvent());
      case 'log':
        _emit(BridgeLogEvent(jsonString(jsonObject(json['data'])['line'])));
    }
  }

  BridgeReply _replyFromJson(Map<String, dynamic> json) {
    if (jsonBool(json['ok'])) {
      return BridgeReply(ok: true, data: json['data']);
    }
    return BridgeReply.failure(
      jsonString(json['error'], 'The Sharee engine rejected the request'),
    );
  }

  void _handleDisconnect(String reason) {
    final bool wasConnected = _connected;
    _connected = false;
    _lastError = reason;
    _dropSocket();
    _failPending(reason);
    if (wasConnected) {
      _emit(BridgeConnectionEvent(connected: false, error: reason));
    }
    _scheduleReconnect();
  }

  void _failPending(String reason) {
    if (_pending.isEmpty) {
      return;
    }
    final List<Completer<BridgeReply>> waiters = _pending.values.toList(growable: false);
    _pending.clear();
    for (final Completer<BridgeReply> waiter in waiters) {
      if (!waiter.isCompleted) {
        waiter.complete(BridgeReply.failure(reason));
      }
    }
  }

  void _dropSocket() {
    final StreamSubscription<String>? subscription = _lineSubscription;
    _lineSubscription = null;
    unawaited(subscription?.cancel() ?? Future<void>.value());
    final Socket? socket = _socket;
    _socket = null;
    try {
      socket?.destroy();
    } catch (_) {
      // Already gone.
    }
  }

  void _emit(BridgeEvent event) {
    if (!_events.isClosed) {
      _events.add(event);
    }
  }

  File? _bridgeFile() {
    final Map<String, String> env = Platform.environment;
    final String custom =
        configDir.isNotEmpty ? configDir : env['SHAREE_CONFIG_DIR'] ?? '';
    if (custom.isNotEmpty) {
      return File('$custom${Platform.pathSeparator}bridge.json');
    }
    final String appData = env['APPDATA'] ?? '';
    final String profile = env['USERPROFILE'] ?? '';
    final String separator = Platform.pathSeparator;
    final String? dir = appData.isNotEmpty
        ? appData
        : profile.isNotEmpty
            ? '$profile${separator}AppData${separator}Roaming'
            : null;
    if (dir == null) {
      return null;
    }
    return File('$dir${separator}Sharee${separator}bridge.json');
  }

  String _describeError(Object error) {
    if (error is SocketException) {
      return 'The Sharee engine is not reachable';
    }
    if (error is TimeoutException) {
      return 'Connecting to the Sharee engine timed out';
    }
    if (error is FileSystemException) {
      return 'Could not read bridge.json';
    }
    if (error is FormatException) {
      return 'bridge.json is invalid';
    }
    return 'Could not connect to the Sharee engine';
  }
}
