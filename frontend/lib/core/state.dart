// Application state for the Sharee UI.
//
// One [ChangeNotifier] holds everything the pages render: connection status,
// device identity, peers, transfers, history, trusted devices, settings and
// the transient dialog/toast state. Commands are fire-and-forget bridge
// requests; the daemon answers by pushing a fresh state snapshot.
//
// The engine is started automatically when it is not running. *Demo mode* (sample
// data, actions only change local lists) exists for tests and design work and is
// only entered explicitly: SHAREE_DEMO=1 or [AppState.debugInstallDemoData].

import 'dart:async';
import 'dart:io' show Platform, exit;
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'android.dart';
import 'bridge.dart';
import 'engine_launcher.dart';
import 'models.dart';
import 'native_window.dart';

/// Demo data shown when the Rust engine is unreachable.
class _DemoData {
  const _DemoData._();

  static const DeviceInfo device = DeviceInfo(
    name: 'Desktop-oil2f0u',
    id: '5d2a91c4e7b3a80f',
    fingerprint: '5D2A 20CD 7B14 9E66',
    port: 47798,
    version: '0.1.0',
  );

  static const List<Peer> peers = <Peer>[
    Peer(
      id: 'peer-laptop',
      name: 'Laptop',
      initials: 'L',
      status: 'On your network',
      lan: true,
      ble: true,
      receiving: true,
      trusted: true,
      signal: 3,
    ),
    Peer(
      id: 'peer-studio',
      name: 'Studio PC',
      initials: 'SP',
      status: 'Nearby · direct Wi-Fi',
      direct: true,
      receiving: true,
      signal: 2,
    ),
    Peer(
      id: 'peer-surface',
      name: 'Surface',
      initials: 'S',
      status: 'Nearby · Bluetooth',
      bt: true,
      ble: true,
      receiving: true,
      signal: 1,
    ),
  ];

  static const List<TransferItem> transfers = <TransferItem>[
    TransferItem(
      id: 'demo-transfer-1',
      incoming: false,
      title: 'photos.zip',
      peer: 'Laptop',
      link: 'LAN',
      state: 'Transferring',
      detail: '42.1 MB of 128.4 MB',
      progress: 0.33,
      active: true,
      canPause: true,
    ),
    TransferItem(
      id: 'demo-transfer-2',
      incoming: true,
      title: 'design-review.pdf',
      peer: 'Studio PC',
      link: 'Wi-Fi Direct',
      state: 'Done',
      detail: '8.4 MB  ·  avg 61.2 MB/s',
      progress: 1,
      done: true,
    ),
  ];

  static const List<HistoryItem> history = <HistoryItem>[
    HistoryItem(
      id: 'demo-history-1',
      incoming: true,
      title: 'photos.zip',
      peer: 'Laptop',
      when: '2 hours ago',
      size: '128.4 MB',
      ok: true,
      status: 'Received',
      canOpen: true,
    ),
    HistoryItem(
      id: 'demo-history-2',
      incoming: false,
      title: 'notes.txt',
      peer: 'Laptop',
      when: 'Yesterday',
      size: '4 KB',
      ok: true,
      status: 'Sent',
      canResend: true,
    ),
    HistoryItem(
      id: 'demo-history-3',
      incoming: true,
      title: 'clip.mp4',
      peer: 'Studio PC',
      when: '3 days ago',
      size: '86.2 MB',
      ok: false,
      status: 'Cancelled',
    ),
  ];

  static const List<TrustedDevice> trusted = <TrustedDevice>[
    TrustedDevice(
      id: 'peer-laptop',
      name: 'Laptop',
      fingerprint: '5D2A 20CD 7B14 9E66',
      added: '12/08',
    ),
    TrustedDevice(
      id: 'peer-studio',
      name: 'Studio PC',
      fingerprint: 'A19F 44B2 0C73 1D58',
      added: '03/11',
    ),
  ];

  static const String radioStatus = 'Bluetooth: on  ·  Wi-Fi Direct: supported';

  static SettingsModel settings() => const SettingsModel(
        deviceName: 'Desktop-oil2f0u',
        receiveMode: SettingsModel.receiveEveryone,
        receiveDetail: 'Anyone on the network can send',
        saveDir: r'D:\shared',
        autoAcceptTrusted: true,
        askSaveLocation: false,
        openFolderWhenDone: false,
        conflictPolicy: 0,
        copyTextToClipboard: true,
        lanEnabled: true,
        bleEnabled: true,
        wifiDirectEnabled: true,
        bluetoothTransferEnabled: false,
        preferredLink: 0,
        tcpPort: 47798,
        parallelStreams: 0,
        chunkSizeMib: 1,
        compression: 'auto',
        bandwidthLimitMbs: 0,
        requireCodeForNew: false,
        notifications: true,
        notificationSound: true,
        launchAtStartup: true,
        startMinimized: false,
        closeToTray: true,
        theme: 0,
        explorerMenu: true,
        logLevel: 'info',
        historyDays: 365,
        firewallStatus: 'Allowed',
        firewallOk: true,
      );
}

/// Where the app is in connecting to the engine.
enum EnginePhase {
  /// Starting the engine or connecting to it for the first time.
  starting,

  /// Connected at least once; [AppState.connected] tells whether it still is.
  ready,

  /// The engine could not be started.
  failed,
}

/// The single source of truth for the Sharee UI.
class AppState extends ChangeNotifier {
  AppState({BridgeClient? bridge}) : _bridge = bridge ?? BridgeClient() {
    _bridgeEvents = _bridge.events.listen(_onBridgeEvent);
  }

  /// How long a toast stays on screen.
  static const Duration toastDuration = Duration(milliseconds: 3500);

  final BridgeClient _bridge;
  late final StreamSubscription<BridgeEvent> _bridgeEvents;

  // Connection.
  EnginePhase _phase = EnginePhase.starting;
  bool _connected = false;
  bool _quitting = false;
  bool _demoMode = false;
  String? _connectionError;

  // Snapshot data.
  DeviceInfo? _device;
  SettingsModel? _settings;
  List<Peer> _peers = const <Peer>[];
  List<TransferItem> _transfers = const <TransferItem>[];
  List<HistoryItem> _history = const <HistoryItem>[];
  List<TrustedDevice> _trusted = const <TrustedDevice>[];
  bool _scanning = false;
  String _radioStatus = '';
  String _banner = '';
  bool _bannerFix = false;
  int _activeCount = 0;
  StagedFiles? _staged;

  // Transient dialogs.
  IncomingRequest? _incoming;
  TextRequest? _text;
  InviteRequest? _invite;

  // Toast.
  String? _toast;
  bool _toastError = false;
  Timer? _toastTimer;

  // Navigation.
  int _page = 0;

  bool _started = false;
  bool _demoSettingsHintShown = false;

  // ------------------------------------------------------------------ getters

  EnginePhase get phase => _phase;

  /// Files waiting for the user to pick a device.
  StagedFiles? get staged => _staged;

  /// True once the bridge socket is authenticated.
  bool get connected => _connected;

  /// True while the UI runs on the built-in sample data (no engine).
  bool get demoMode => _demoMode;

  /// Why the last bridge attempt failed, if it did.
  String? get connectionError => _connectionError;

  DeviceInfo? get device => _device;
  SettingsModel? get settings => _settings;
  List<Peer> get peers => _peers;
  List<TransferItem> get transfers => _transfers;
  List<HistoryItem> get history => _history;
  List<TrustedDevice> get trusted => _trusted;
  bool get scanning => _scanning;
  String get radioStatus => _radioStatus;
  String get banner => _banner;
  bool get bannerFix => _bannerFix;

  /// Number of transfers that are not finished, as reported by the engine.
  int get activeCount => _activeCount;

  IncomingRequest? get incoming => _incoming;
  TextRequest? get text => _text;
  InviteRequest? get invite => _invite;
  String? get toast => _toast;
  bool get toastError => _toastError;

  /// 0 nearby, 1 transfers, 2 history, 3 settings.
  int get page => _page;

  /// Human readable device name (falls back to the settings value).
  String get deviceName => _device?.name ?? _settings?.deviceName ?? 'This device';

  /// Engine/UI version, shown in the settings footer.
  String get version => _device?.version ?? '0.1.0';

  void setPage(int value) {
    final int next = value.clamp(0, 3);
    if (next == _page) {
      return;
    }
    _page = next;
    notifyListeners();
  }

  // --------------------------------------------------------------- lifecycle

  /// Connects to the engine, starting it first when it is not running.
  ///
  /// Never throws: problems end up in [connectionError] and [phase].
  Future<void> start() async {
    if (_started) {
      return;
    }
    _started = true;
    if (Platform.environment['SHAREE_DEMO'] == '1') {
      _enterDemoMode();
      notifyListeners();
      return;
    }
    await _connectOrLaunch();
  }

  /// Manual retry from the "couldn't start" screen or the offline chip.
  Future<void> reconnect() async {
    if (_demoMode || _connected) {
      return;
    }
    if (_phase == EnginePhase.failed) {
      _phase = EnginePhase.starting;
      notifyListeners();
    }
    await _connectOrLaunch();
  }

  Future<void> _connectOrLaunch() async {
    if (Platform.isAndroid && !await EngineLauncher.launch()) {
      _connectionError = EngineLauncher.error ?? 'The engine could not be started.';
      _phase = _phase == EnginePhase.ready ? EnginePhase.ready : EnginePhase.failed;
      notifyListeners();
      return;
    }
    BridgeConnectResult result = await _bridge.connect();
    if (!result.connected && !_bridge.isConnected) {
      final bool launched = await EngineLauncher.launch();
      // The engine needs a moment to open its ports and write bridge.json.
      for (int i = 0; i < 40 && !result.connected; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 250));
        if (_connected) {
          return; // the automatic reconnect got there first
        }
        result = await _bridge.connect();
        if (!launched && i >= 4) {
          break;
        }
      }
      if (!result.connected) {
        _connectionError = launched
            ? 'The Sharee engine started but isn\'t answering.'
            : 'sharee-engine.exe could not be found or started.';
        _phase = _phase == EnginePhase.ready ? EnginePhase.ready : EnginePhase.failed;
        notifyListeners();
        return;
      }
    }
    _connected = true;
    _phase = EnginePhase.ready;
    _connectionError = null;
    if (result.state.isNotEmpty) {
      _applySnapshot(result.state);
    } else {
      notifyListeners();
    }
    if (Platform.isAndroid && !_sharesConnected) {
      _sharesConnected = true;
      await Android.listenForShares(stagePaths);
    }
  }

  bool _sharesConnected = false;

  /// The window is closing: without "keep running in the tray", the engine stops too.
  Future<void> onWindowClose() async {
    if (_connected && !(_settings?.closeToTray ?? true)) {
      await _bridge.request('daemon.quit', timeout: const Duration(seconds: 2));
    }
  }

  @override
  void dispose() {
    _toastTimer?.cancel();
    _toastTimer = null;
    unawaited(_bridgeEvents.cancel());
    _bridge.dispose();
    super.dispose();
  }

  // ------------------------------------------------------------------- toast

  /// Shows a transient toast; it disappears after [toastDuration].
  void showToast(String message, {bool error = false}) {
    _toastTimer?.cancel();
    _toast = message;
    _toastError = error;
    notifyListeners();
    _toastTimer = Timer(toastDuration, () {
      _toastTimer = null;
      _toast = null;
      _toastError = false;
      notifyListeners();
    });
  }

  void copyToClipboard(String text) {
    unawaited(
      Clipboard.setData(ClipboardData(text: text)).catchError((Object _) {}),
    );
    showToast('Copied to the clipboard');
  }

  // -------------------------------------------------------------- bridge feed

  void _onBridgeEvent(BridgeEvent event) {
    switch (event) {
      case BridgeConnectionEvent():
        _connected = event.connected;
        _connectionError = event.connected ? null : event.error;
        notifyListeners();
        if (!event.connected && !_quitting) {
          // Usually the engine restarting; bring it back if it is really gone.
          unawaited(Future<void>.delayed(const Duration(seconds: 3), () async {
            if (!_connected && !_quitting && !_demoMode) {
              await _connectOrLaunch();
            }
          }));
        }
      case BridgeShowEvent():
        unawaited(NativeWindow.bringToFront());
      case BridgeQuitEvent():
        _quitting = true;
        if (Platform.isAndroid) {
          unawaited(SystemNavigator.pop()); // the service ends the rest
        } else {
          exit(0);
        }
      case BridgeStateEvent():
        _connected = true;
        _phase = EnginePhase.ready;
        _connectionError = null;
        _applySnapshot(event.state);
      case BridgeToastEvent():
        showToast(event.message, error: event.error);
      case BridgeLogEvent():
        if (kDebugMode) {
          debugPrint('[engine] ${event.line}');
        }
    }
  }

  void _applySnapshot(Map<String, dynamic> snapshot) {
    final Object? rawDevice = snapshot['device'];
    if (rawDevice is Map) {
      _device = DeviceInfo.fromJson(jsonObject(rawDevice));
    }
    if (snapshot.containsKey('peers')) {
      _peers = jsonObjectList<Peer>(snapshot['peers'], Peer.fromJson);
    }
    _scanning = jsonBool(snapshot['scanning'], _scanning);
    _radioStatus = jsonString(snapshot['radio_status'], _radioStatus);
    _banner = jsonString(snapshot['banner'], _banner);
    _bannerFix = jsonBool(snapshot['banner_fix'], _bannerFix);
    if (snapshot.containsKey('transfers')) {
      _transfers = jsonObjectList<TransferItem>(snapshot['transfers'], TransferItem.fromJson);
    }
    if (snapshot.containsKey('active_count')) {
      _activeCount = jsonInt(snapshot['active_count']);
    } else {
      _activeCount = _transfers.where((TransferItem t) => t.active).length;
    }
    if (snapshot.containsKey('history')) {
      _history = jsonObjectList<HistoryItem>(snapshot['history'], HistoryItem.fromJson);
    }
    if (snapshot.containsKey('trusted')) {
      _trusted = jsonObjectList<TrustedDevice>(snapshot['trusted'], TrustedDevice.fromJson);
    }
    if (snapshot['settings'] is Map) {
      _settings = SettingsModel.fromJson(jsonObject(snapshot['settings']));
    }
    final StagedFiles? staged =
        _parseOrNull<StagedFiles>(snapshot['staged'], StagedFiles.fromJson);
    if (staged != null && staged.count > (_staged?.count ?? 0)) {
      _page = 0; // files just arrived: the user needs to pick a device
    }
    _staged = staged;
    _incoming = _parseOrNull<IncomingRequest>(snapshot['incoming'], IncomingRequest.fromJson);
    _text = _parseOrNull<TextRequest>(snapshot['text'], TextRequest.fromJson);
    _invite = _parseOrNull<InviteRequest>(snapshot['invite'], InviteRequest.fromJson);
    _demoMode = false;
    notifyListeners();
  }

  // --------------------------------------------------------------- demo mode

  void _enterDemoMode() {
    _demoMode = true;
    _phase = EnginePhase.ready;
    _device = _DemoData.device;
    _settings = _DemoData.settings();
    _peers = _DemoData.peers;
    _transfers = _DemoData.transfers;
    _history = _DemoData.history;
    _trusted = _DemoData.trusted;
    _scanning = true;
    _radioStatus = _DemoData.radioStatus;
    _banner = '';
    _bannerFix = false;
    _activeCount = _DemoData.transfers.where((TransferItem t) => t.active).length;
    _incoming = null;
    _text = null;
    _invite = null;
  }

  /// Test/preview seam: installs the built-in demo data without touching the
  /// bridge, so widget tests can render the UI with filled lists.
  @visibleForTesting
  void debugInstallDemoData() {
    _started = true;
    _enterDemoMode();
    notifyListeners();
  }

  /// Test seam: applies an engine snapshot without a connection.
  @visibleForTesting
  void debugApplySnapshot(Map<String, dynamic> snapshot) {
    final bool demo = _demoMode;
    _applySnapshot(snapshot);
    _demoMode = demo;
  }

  /// Replaces one transfer in the demo list and keeps [activeCount] in sync.
  void _replaceTransfer(String id, TransferItem Function(TransferItem) update) {
    final int index = _transfers.indexWhere((TransferItem t) => t.id == id);
    if (index < 0) {
      return;
    }
    final List<TransferItem> next = List<TransferItem>.of(_transfers);
    final TransferItem updated = update(next[index]);
    next[index] = updated;
    _transfers = List<TransferItem>.unmodifiable(next);
    _activeCount = next.where((TransferItem t) => t.active).length;
    notifyListeners();
  }

  String _peerName(String peerId) {
    for (final Peer peer in _peers) {
      if (peer.id == peerId) {
        return peer.name;
      }
    }
    return 'device';
  }

  // ---------------------------------------------------------------- commands

  /// Sends a command, surfacing failures as an error toast.
  Future<BridgeReply> _command(
    String cmd, {
    Map<String, Object?>? args,
    Duration timeout = const Duration(seconds: 10),
  }) async {
    final BridgeReply reply = await _bridge.request(cmd, args: args, timeout: timeout);
    if (!reply.ok && (reply.error?.isNotEmpty ?? false)) {
      showToast(reply.error!, error: true);
    }
    return reply;
  }

  Future<void> pickAndSendFiles(String peerId) async {
    if (_demoMode) {
      showToast('Demo mode — choose files once the engine is running');
      return;
    }
    final List<String> paths = await _pick();
    await sendPaths(peerId, paths);
  }

  Future<void> pickAndSendFolder(String peerId) async {
    if (_demoMode) {
      showToast('Demo mode — choose a folder once the engine is running');
      return;
    }
    await sendPaths(peerId, await _pick(folder: true));
  }

  /// Opens the file picker and queues the choice; the user then picks a device.
  Future<void> pickAndStage({bool folder = false}) async {
    if (_demoMode) {
      _staged = const StagedFiles(
        count: 3,
        label: '3 items',
        names: 'photos.zip, notes.txt, clip.mp4',
        size: '128.4 MB',
      );
      notifyListeners();
      return;
    }
    await stagePaths(await _pick(folder: folder));
  }

  /// Asks the user for files or a folder; empty when they changed their mind.
  Future<List<String>> _pick({bool folder = false}) async {
    if (Platform.isAndroid) {
      try {
        return await Android.pick(folder: folder);
      } on PlatformException catch (e) {
        showToast(e.message ?? 'The files could not be opened.', error: true);
        return const <String>[];
      }
    }
    final BridgeReply reply = await _command(
      folder ? 'dialog.pick_folder' : 'dialog.pick_files',
      args: folder ? null : <String, Object?>{'folders': false, 'multiple': true},
      timeout: const Duration(minutes: 10),
    );
    final String single = jsonString(reply.dataMap?['path']);
    return folder
        ? <String>[if (single.isNotEmpty) single]
        : _stringList(reply.dataMap?['paths']);
  }

  /// Queues files (dropped on the window, or picked) for sending.
  Future<void> stagePaths(List<String> paths) async {
    if (paths.isEmpty) {
      return;
    }
    setPage(0);
    if (_demoMode) {
      return;
    }
    await _command('staged.add', args: <String, Object?>{'paths': paths});
  }

  Future<void> clearStaged() async {
    _staged = null;
    notifyListeners();
    if (!_demoMode) {
      await _command('staged.clear');
    }
  }

  /// Sends the queued files to [peerId].
  Future<void> sendStaged(String peerId) async {
    if (_demoMode) {
      _staged = null;
      showToast('Sending to ${_peerName(peerId)}…');
      return;
    }
    await _command('peers.send_staged', args: <String, Object?>{'peer_id': peerId});
  }

  Future<void> sendPaths(String peerId, List<String> paths) async {
    if (paths.isEmpty) {
      return;
    }
    if (_demoMode) {
      showToast('Sending to ${_peerName(peerId)}…');
      return;
    }
    await _command('peers.send_paths', args: <String, Object?>{
      'peer_id': peerId,
      'paths': paths,
    });
  }

  Future<void> addManual(String address) async {
    final String trimmed = address.trim();
    if (trimmed.isEmpty) {
      return;
    }
    if (_demoMode) {
      showToast('Added $trimmed');
      return;
    }
    await _command('peers.add_manual', args: <String, Object?>{'address': trimmed});
  }

  Future<void> sendText(String peerId, String text) async {
    final String body = text.trim();
    if (body.isEmpty) {
      return;
    }
    if (_demoMode) {
      showToast('Sending text to ${_peerName(peerId)}…');
      return;
    }
    await _command('peers.send_text', args: <String, Object?>{
      'peer_id': peerId,
      'text': body,
    });
  }

  Future<void> pauseTransfer(String id) async {
    if (_demoMode) {
      _replaceTransfer(
        id,
        (TransferItem t) => t.copyWith(
          paused: true,
          active: false,
          canPause: false,
          state: 'Paused — press ▶ to continue',
        ),
      );
      showToast('Paused');
      return;
    }
    await _command('transfers.pause', args: <String, Object?>{'id': id});
  }

  Future<void> resumeTransfer(String id) async {
    if (_demoMode) {
      _replaceTransfer(
        id,
        (TransferItem t) => t.copyWith(
          paused: false,
          active: true,
          failed: false,
          canPause: true,
          state: 'Transferring',
        ),
      );
      showToast('Resuming…');
      return;
    }
    await _command('transfers.resume', args: <String, Object?>{'id': id});
  }

  Future<void> cancelTransfer(String id) async {
    if (_demoMode) {
      _replaceTransfer(
        id,
        (TransferItem t) => t.copyWith(
          active: false,
          paused: false,
          failed: false,
          canPause: false,
          state: 'Cancelled',
        ),
      );
      showToast('Cancelled');
      return;
    }
    await _command('transfers.cancel', args: <String, Object?>{'id': id});
  }

  Future<void> dismissTransfer(String id) async {
    if (_demoMode) {
      _transfers = List<TransferItem>.unmodifiable(
        _transfers.where((TransferItem t) => t.id != id),
      );
      _activeCount = _transfers.where((TransferItem t) => t.active).length;
      notifyListeners();
      return;
    }
    await _command('transfers.dismiss', args: <String, Object?>{'id': id});
  }

  Future<void> openTransfer(String id) async {
    if (_demoMode) {
      showToast('Demo mode — opening received files is unavailable');
      return;
    }
    await _command('transfers.open', args: <String, Object?>{'id': id});
  }

  Future<void> clearFinished() async {
    if (_demoMode) {
      _transfers = List<TransferItem>.unmodifiable(
        _transfers.where((TransferItem t) => t.active),
      );
      _activeCount = _transfers.where((TransferItem t) => t.active).length;
      notifyListeners();
      return;
    }
    await _command('transfers.clear_finished');
  }

  Future<void> historyOpen(String id) async {
    if (_demoMode) {
      showToast('Demo mode — opening history items is unavailable');
      return;
    }
    await _command('history.open', args: <String, Object?>{'id': id});
  }

  Future<void> historyShow(String id) async {
    if (_demoMode) {
      showToast('Demo mode — revealing history items is unavailable');
      return;
    }
    await _command('history.show', args: <String, Object?>{'id': id});
  }

  Future<void> historyResend(String id) async {
    if (_demoMode) {
      showToast('Demo mode — resending is unavailable');
      return;
    }
    final BridgeReply reply = await _command('history.resend', args: <String, Object?>{'id': id});
    if (!reply.ok) {
      return;
    }
    final String title = jsonString(reply.dataMap?['title'], 'files');
    setPage(0);
    showToast('Pick a device to send “$title” to');
  }

  Future<void> clearHistory() async {
    if (_demoMode) {
      _history = const <HistoryItem>[];
      notifyListeners();
      showToast('History cleared');
      return;
    }
    await _command('history.clear');
  }

  Future<void> respondIncoming({required bool accept, required bool trust}) async {
    final IncomingRequest? request = _incoming;
    if (request == null) {
      return;
    }
    _incoming = null;
    if (_demoMode) {
      if (accept && trust) {
        _trusted = List<TrustedDevice>.unmodifiable(<TrustedDevice>[
          ..._trusted,
          TrustedDevice(
            id: 'demo-trusted-${_trusted.length + 1}',
            name: request.peer,
            fingerprint: 'DEMO 0000 0000 0000',
            added: 'today',
          ),
        ]);
      }
      notifyListeners();
      showToast(accept ? 'Accepted from ${request.peer}' : 'Declined');
      return;
    }
    notifyListeners();
    await _command(
      'incoming.respond',
      args: <String, Object?>{'accept': accept, 'trust': trust},
      // Accepting may open a "save to" dialog first.
      timeout: const Duration(minutes: 10),
    );
  }

  Future<void> respondInvite(bool accept) async {
    final InviteRequest? request = _invite;
    if (request == null) {
      return;
    }
    _invite = null;
    notifyListeners();
    if (_demoMode) {
      showToast(
        accept ? 'Connecting directly to ${request.peer}…' : 'Not now',
        error: !accept,
      );
      return;
    }
    await _command('invite.respond', args: <String, Object?>{'accept': accept});
  }

  Future<void> closeText() async {
    if (_text == null) {
      return;
    }
    _text = null;
    notifyListeners();
    if (_demoMode) {
      return;
    }
    await _command('text.close');
  }

  Future<void> setSetting(String key, Object? value) async {
    final SettingsModel? current = _settings;
    if (current != null) {
      final SettingsModel updated = current.applySetting(key, value);
      if (updated != current) {
        _settings = updated;
        notifyListeners();
      }
    }
    if (_demoMode) {
      if (!_demoSettingsHintShown) {
        _demoSettingsHintShown = true;
        showToast('Demo mode — changes are local and are not saved');
      }
      return;
    }
    final BridgeReply reply = await _command('settings.set', args: <String, Object?>{
      'key': key,
      'value': value,
    });
    if (!reply.ok) {
      return;
    }
    final Map<String, dynamic>? data = reply.dataMap;
    if (data != null) {
      if (data['settings'] is Map) {
        _settings = SettingsModel.fromJson(jsonObject(data['settings']));
        notifyListeners();
      }
      final String warning = jsonString(data['warning']);
      if (warning.isNotEmpty) {
        showToast(warning);
      }
    }
  }

  Future<void> removeTrusted(String id) async {
    if (_demoMode) {
      _trusted = List<TrustedDevice>.unmodifiable(
        _trusted.where((TrustedDevice d) => d.id != id),
      );
      notifyListeners();
      showToast('Device removed');
      return;
    }
    await _command('trusted.remove', args: <String, Object?>{'id': id});
  }

  Future<void> regenerateIdentity() async {
    if (_demoMode) {
      _device = DeviceInfo(
        name: deviceName,
        id: _randomHex(16),
        fingerprint: _randomFingerprint(),
        port: _settings?.tcpPort ?? 47798,
        version: version,
      );
      notifyListeners();
      showToast('New identity created');
      return;
    }
    await _command('identity.regenerate');
  }

  Future<void> resetSettings() async {
    if (_demoMode) {
      final SettingsModel previous = _settings ?? SettingsModel.defaults();
      _settings = SettingsModel.defaults().copyWith(
        deviceName: deviceName,
        saveDir: previous.saveDir,
        receiveMode: SettingsModel.receiveEveryone,
        receiveDetail: 'Anyone on the network can send',
      );
      notifyListeners();
      showToast('Settings were reset');
      return;
    }
    await _command('settings.reset');
  }

  Future<void> chooseSaveDir() async {
    if (_demoMode) {
      _settings = (_settings ?? SettingsModel.defaults()).copyWith(saveDir: r'D:\Sharee');
      notifyListeners();
      showToast('Save folder changed');
      return;
    }
    final BridgeReply reply = await _command(
      'settings.choose_save_dir',
      timeout: const Duration(minutes: 10),
    );
    if (!reply.ok) {
      return;
    }
    final String dir = jsonString(reply.dataMap?['path'], jsonString(reply.dataMap?['save_dir']));
    if (dir.isNotEmpty && _settings != null) {
      _settings = _settings!.copyWith(saveDir: dir);
      notifyListeners();
    }
  }

  Future<void> openSaveDir() async {
    if (_demoMode) {
      showToast('Demo mode — opening folders is unavailable');
      return;
    }
    await _command('settings.open_save_dir');
  }

  Future<void> openLogs() async {
    if (_demoMode) {
      showToast('Demo mode — opening the log folder is unavailable');
      return;
    }
    await _command('settings.open_logs');
  }

  Future<void> fixFirewall() async {
    if (_demoMode) {
      _settings = (_settings ?? SettingsModel.defaults()).copyWith(
        firewallStatus: 'Allowed',
        firewallOk: true,
      );
      _banner = '';
      _bannerFix = false;
      notifyListeners();
      showToast('Firewall updated');
      return;
    }
    final BridgeReply reply = await _command('firewall.fix', timeout: const Duration(minutes: 2));
    if (!reply.ok) {
      return;
    }
    final Map<String, dynamic>? data = reply.dataMap;
    if (data != null && _settings != null) {
      _settings = _settings!.copyWith(
        firewallStatus: jsonString(data['firewall_status'], _settings!.firewallStatus),
        firewallOk: jsonBool(data['firewall_ok'], _settings!.firewallOk),
      );
      notifyListeners();
    }
  }

  Future<void> refreshRadio() async {
    if (_demoMode) {
      _radioStatus = _DemoData.radioStatus;
      notifyListeners();
      showToast('Radio settings applied');
      return;
    }
    await _command('radio.refresh');
  }

  // ------------------------------------------------------------------ helpers

  static T? _parseOrNull<T>(Object? value, T Function(Map<String, dynamic>) parse) {
    return value is Map ? parse(jsonObject(value)) : null;
  }

  static List<String> _stringList(Object? value) {
    if (value is! List) {
      return const <String>[];
    }
    return List<String>.unmodifiable(value.whereType<String>());
  }

  static String _randomHex(int length) {
    final Random random = Random();
    const String alphabet = '0123456789abcdef';
    final StringBuffer buffer = StringBuffer();
    for (int i = 0; i < length; i++) {
      buffer.write(alphabet[random.nextInt(alphabet.length)]);
    }
    return buffer.toString();
  }

  static String _randomFingerprint() {
    final Random random = Random();
    final List<String> groups = <String>[];
    for (int g = 0; g < 4; g++) {
      final StringBuffer group = StringBuffer();
      for (int i = 0; i < 4; i++) {
        group.write(random.nextInt(16).toRadixString(16).toUpperCase());
      }
      groups.add(group.toString());
    }
    return groups.join(' ');
  }
}
