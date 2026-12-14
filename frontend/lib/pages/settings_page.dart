// Settings page: five tabs of grouped rows.
//
// Every value is read from `AppState.settings` and written back immediately
// through `AppState.setSetting(key, value)` with the keys of
// docs/ENGINE_BRIDGE_PROTOCOL.md. Actions that can't be undone ask first.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart'
    show Icon, Icons, InputBorder, InputDecoration, TextField;
import 'package:provider/provider.dart';

import '../core/models.dart';
import '../core/platform.dart';
import '../core/state.dart';
import '../core/theme.dart';
import '../core/visual/controls.dart';
import '../core/visual/glass.dart';
import '../shell.dart' show UiActions;

/// Vertical gap between two settings groups (matches the Slint 20 px rhythm).
const double _groupSpacing = 20;

/// Writing width of the page.
const double _pageMaxWidth = 760;

/// The Settings page.
class SettingsPage extends StatefulWidget {
  /// Pages receive no constructor arguments; state comes from the provider.
  const SettingsPage({super.key});

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  static const List<String> _tabs = <String>[
    'General',
    'Receiving',
    'Connection',
    'Security',
    'Advanced',
  ];

  /// Remembered while the app runs, so coming back opens the same tab.
  static int _tab = 0;

  final ScrollController _scroll = ScrollController();

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  void _select(int index) {
    setState(() => _tab = index);
    if (_scroll.hasClients) {
      _scroll.jumpTo(0);
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();
    final SettingsModel? settings = state.settings;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Padding(
          padding: EdgeInsets.fromLTRB(
            pageInset(context),
            AppSpace.l,
            pageInset(context),
            AppSpace.l,
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              const PageHeader(
                title: 'Settings',
                subtitle: 'Changes apply immediately.',
              ),
              const SizedBox(height: AppSpace.l),
              _TabBar(labels: _tabs, selected: _tab, onSelect: _select),
            ],
          ),
        ),
        Expanded(
          child: SingleChildScrollView(
            controller: _scroll,
            padding: EdgeInsets.fromLTRB(
            pageInset(context),
            2,
            pageInset(context),
            AppSpace.xl,
          ),
            child: Align(
              alignment: Alignment.topLeft,
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: _pageMaxWidth),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    if (settings == null)
                      const _LoadingCard()
                    else
                      for (final Widget group
                          in _groups(context, state, settings)) ...<Widget>[
                        group,
                        const SizedBox(height: _groupSpacing),
                      ],
                    _SettingsFooter(version: state.version),
                  ],
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }

  List<Widget> _groups(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    return switch (_tab) {
      1 => <Widget>[
          _receivingGroup(context, state, settings),
          _notificationsGroup(context, state, settings),
        ],
      2 => <Widget>[
          _connectionsGroup(context, state, settings),
          _performanceGroup(context, state, settings),
        ],
      3 => <Widget>[_securityGroup(context, state, settings)],
      4 => <Widget>[_historyGroup(context, state, settings)],
      _ => <Widget>[
          _thisDeviceGroup(context, state, settings),
          _generalGroup(context, state, settings),
        ],
    };
  }

  // --------------------------------------------------------------- groups

  Widget _thisDeviceGroup(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    final DeviceInfo? device = state.device;
    final String id = device?.id ?? '';
    final String fingerprint = device?.fingerprint ?? '';
    final String identity = id.isEmpty ? '' : '$id\n$fingerprint';

    return _SettingsGroup(
      title: 'This device',
      rows: <Widget>[
        _SettingsRow(
          title: 'Device name',
          description: 'How $thisDevice appears to others.',
          trailing: <Widget>[
            _DeviceNameField(
              value: settings.deviceName,
              onCommit: (String value) =>
                  _setSetting(context, 'device_name', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Who can send to me',
          description: settings.receiveDetail,
          trailing: <Widget>[
            AppDropdown<int>(
              value: settings.receiveMode,
              items: const <int>[0, 1, 2, 3],
              labelOf: (int value) => SettingsModel.receiveModeLabels[
                  value.clamp(0, SettingsModel.receiveModeLabels.length - 1)],
              width: 240,
              onChanged: (int value) =>
                  _setSetting(context, 'receive_mode', value),
            ),
          ],
        ),
        if (device != null && device.address.isNotEmpty)
          _SettingsRow(
            title: 'Address',
            description: '${device.address}  ·  for “Add by IP” on another device',
            trailing: <Widget>[
              PushButton(
                label: 'Copy',
                icon: Icons.copy,
                compact: true,
                onPressed: () => state.copyToClipboard(device.address),
              ),
            ],
          ),
        _SettingsRow(
          title: 'Device ID',
          description: identity,
          trailing: <Widget>[
            PushButton(
              label: 'Copy',
              icon: Icons.copy,
              compact: true,
              onPressed: () => state.copyToClipboard('$id $fingerprint'),
            ),
          ],
        ),
      ],
    );
  }

  Widget _receivingGroup(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    return _SettingsGroup(
      title: 'Receiving',
      rows: <Widget>[
        _SettingsRow(
          title: 'Save files to',
          description: settings.saveDir,
          trailing: <Widget>[
            if (!onAndroid)
              PushButton(
              label: 'Change…',
              compact: true,
              onPressed: () => state.chooseSaveDir(),
            ),
            IconCircleButton(
              icon: Icons.folder_open,
              tooltip: 'Open save folder',
              onPressed: () => state.openSaveDir(),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Accept automatically from trusted devices',
          description: 'No prompt for devices you marked “Always accept”.',
          trailing: <Widget>[
            AppToggle(
              value: settings.autoAcceptTrusted,
              onChanged: (bool value) =>
                  _setSetting(context, 'auto_accept_trusted', value),
            ),
          ],
        ),
        if (!onAndroid)
          _SettingsRow(
          title: 'Ask where to save each time',
          trailing: <Widget>[
            AppToggle(
              value: settings.askSaveLocation,
              onChanged: (bool value) =>
                  _setSetting(context, 'ask_save_location', value),
            ),
          ],
        ),
        if (!onAndroid)
          _SettingsRow(
          title: 'Open the folder when a transfer finishes',
          trailing: <Widget>[
            AppToggle(
              value: settings.openFolderWhenDone,
              onChanged: (bool value) =>
                  _setSetting(context, 'open_folder_when_done', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'If a file with the same name exists',
          trailing: <Widget>[
            AppDropdown<int>(
              value: settings.conflictPolicy,
              items: const <int>[0, 1, 2],
              labelOf: _conflictLabel,
              width: 200,
              onChanged: (int value) =>
                  _setSetting(context, 'conflict_policy', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Copy received text to the clipboard',
          trailing: <Widget>[
            AppToggle(
              value: settings.copyTextToClipboard,
              onChanged: (bool value) =>
                  _setSetting(context, 'copy_text_to_clipboard', value),
            ),
          ],
        ),
      ],
    );
  }

  Widget _connectionsGroup(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    return _SettingsGroup(
      title: 'Connections',
      rows: <Widget>[
        _SettingsRow(
          title: 'Wi-Fi and Ethernet (same network)',
          description: 'Fastest. Finds devices on the same router or cable.',
          trailing: <Widget>[
            AppToggle(
              value: settings.lanEnabled,
              onChanged: (bool value) =>
                  _setSetting(context, 'lan_enabled', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Bluetooth discovery',
          description:
              'Find nearby devices even without a shared network. Files themselves '
              'always go over Wi-Fi or Ethernet.',
          trailing: <Widget>[
            AppToggle(
              value: settings.bleEnabled,
              onChanged: (bool value) =>
                  _setSetting(context, 'ble_enabled', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Wi-Fi Direct (no-router mode)',
          description:
              'Creates a direct Wi-Fi link when there is no shared network. '
              'The receiving device briefly leaves its Wi-Fi.',
          trailing: <Widget>[
            AppToggle(
              value: settings.wifiDirectEnabled,
              onChanged: (bool value) =>
                  _setSetting(context, 'wifi_direct_enabled', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Preferred connection',
          trailing: <Widget>[
            AppDropdown<int>(
              value: settings.preferredLink,
              items: const <int>[0, 1, 2],
              labelOf: _preferredLinkLabel,
              width: 200,
              onChanged: (int value) =>
                  _setSetting(context, 'preferred_link', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Network port',
          description:
              'Used for transfers. Applies after Sharee restarts.',
          trailing: <Widget>[
            _NumberField(
              value: settings.tcpPort,
              min: 1024,
              max: 65000,
              width: 110,
              commitLabel: 'Save',
              invalidMessage: 'Port must be between 1024 and 65000.',
              onCommit: (int value) =>
                  _setSetting(context, 'tcp_port', value),
            ),
          ],
        ),
      ],
    );
  }

  Widget _performanceGroup(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    final List<int> streamOptions =
        _optionsWithCurrent(const <int>[0, 1, 2, 3, 4, 6, 8], settings.parallelStreams);
    final List<int> chunkOptions =
        _optionsWithCurrent(const <int>[1, 2, 4, 8, 16], settings.chunkSizeMib);

    return _SettingsGroup(
      title: 'Performance',
      rows: <Widget>[
        _SettingsRow(
          title: 'Parallel streams',
          description: 'Automatic is best for almost everyone.',
          trailing: <Widget>[
            AppDropdown<int>(
              value: settings.parallelStreams,
              items: streamOptions,
              labelOf: _streamLabel,
              width: 160,
              onChanged: (int value) =>
                  _setSetting(context, 'parallel_streams', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Chunk size',
          description: '1 MB is the fastest and uses the least memory.',
          trailing: <Widget>[
            AppDropdown<int>(
              value: settings.chunkSizeMib,
              items: chunkOptions,
              labelOf: _chunkLabel,
              width: 160,
              onChanged: (int value) =>
                  _setSetting(context, 'chunk_size_mib', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Compression',
          description: 'Not needed on fast links. Automatic leaves it off.',
          trailing: <Widget>[
            AppDropdown<String>(
              value: settings.compression,
              items: const <String>['auto', 'off', 'on'],
              labelOf: _compressionLabel,
              width: 160,
              onChanged: (String value) =>
                  _setSetting(context, 'compression', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Upload speed limit (MB/s)',
          description: '0 = unlimited.',
          trailing: <Widget>[
            _NumberField(
              value: settings.bandwidthLimitMbs,
              min: 0,
              max: 10000,
              width: 130,
              suffix: 'MB/s',
              invalidMessage:
                  'Speed limit must be between 0 and 10000 MB/s.',
              onCommit: (int value) =>
                  _setSetting(context, 'bandwidth_limit_mbs', value),
            ),
          ],
        ),
      ],
    );
  }

  Widget _securityGroup(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    final List<Widget> rows = <Widget>[
      _SettingsRow(
        title: 'Confirm the code for new devices',
        description:
            'Before accepting from an unknown device, check the 6-digit code '
            'matches on both screens.',
        trailing: <Widget>[
          AppToggle(
            value: settings.requireCodeForNew,
            onChanged: (bool value) =>
                _setSetting(context, 'require_code_for_new', value),
          ),
        ],
      ),
      if (!onAndroid)
        _SettingsRow(
        title: 'Firewall',
        description: settings.firewallStatus,
        trailing: settings.firewallOk
            ? const <Widget>[]
            : <Widget>[
                PushButton(
                  label: 'Fix',
                  compact: true,
                  kind: PushButtonKind.primary,
                  onPressed: () => state.fixFirewall(),
                ),
              ],
      ),
      _SettingsRow(
        title: "Reset this device's identity",
        description:
            'Creates a new key. Others will see this as a new device. '
            'Restarts Sharee.',
        trailing: <Widget>[
          PushButton(
            label: 'Reset…',
            compact: true,
            kind: PushButtonKind.danger,
            onPressed: () => UiActions.of(context).confirm(
              title: 'Reset this device’s identity?',
              message:
                  'Others will see this one as a new device and ask again '
                  'before accepting files. Running transfers stop.',
              action: 'Reset identity',
              onConfirm: () => unawaited(state.regenerateIdentity()),
            ),
          ),
        ],
      ),
      for (final TrustedDevice device in state.trusted)
        _SettingsRow(
          title: 'Trusted: ${device.name}',
          description: 'ID ${device.id} · added ${device.added}',
          trailing: <Widget>[
            PushButton(
              label: 'Remove',
              icon: Icons.delete_outline,
              compact: true,
              onPressed: () => state.removeTrusted(device.id),
            ),
          ],
        ),
    ];

    return _SettingsGroup(title: 'Security', rows: rows);
  }

  Widget _notificationsGroup(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    return _SettingsGroup(
      title: 'Notifications',
      rows: <Widget>[
        _SettingsRow(
          title: 'Show notifications',
          description: 'Incoming requests and finished transfers.',
          trailing: <Widget>[
            AppToggle(
              value: settings.notifications,
              onChanged: (bool value) =>
                  _setSetting(context, 'notifications', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Play a sound',
          trailing: <Widget>[
            AppToggle(
              value: settings.notificationSound,
              onChanged: (bool value) =>
                  _setSetting(context, 'notification_sound', value),
            ),
          ],
        ),
      ],
    );
  }

  Widget _generalGroup(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    return _SettingsGroup(
      title: 'General',
      rows: <Widget>[
        _SettingsRow(
          title: onAndroid
              ? 'Start Sharee when the phone starts'
              : 'Start Sharee when I sign in',
          trailing: <Widget>[
            AppToggle(
              value: settings.launchAtStartup,
              onChanged: (bool value) =>
                  _setSetting(context, 'launch_at_startup', value),
            ),
          ],
        ),
        if (!onAndroid)
          _SettingsRow(
          title: 'Start minimized to the tray',
          trailing: <Widget>[
            AppToggle(
              value: settings.startMinimized,
              onChanged: (bool value) =>
                  _setSetting(context, 'start_minimized', value),
            ),
          ],
        ),
        _SettingsRow(
          title: onAndroid
              ? 'Keep running when the app is closed'
              : 'Closing the window keeps Sharee running',
          description: onAndroid
              ? 'Nearby devices can still send to this phone.'
              : 'Stay visible to nearby devices from the system tray.',
          trailing: <Widget>[
            AppToggle(
              value: settings.closeToTray,
              onChanged: (bool value) =>
                  _setSetting(context, 'close_to_tray', value),
            ),
          ],
        ),
        if (!onAndroid)
          _SettingsRow(
          title: '“Send with Sharee” in the Explorer right-click menu',
          trailing: <Widget>[
            AppToggle(
              value: settings.explorerMenu,
              onChanged: (bool value) =>
                  _setSetting(context, 'explorer_menu', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Theme',
          trailing: <Widget>[
            AppDropdown<int>(
              value: settings.theme,
              items: const <int>[0, 1, 2],
              labelOf: (int value) =>
                  const <String>['System', 'Light', 'Dark'][
                      value.clamp(0, 2)],
              width: 160,
              onChanged: (int value) => _setSetting(context, 'theme', value),
            ),
          ],
        ),
      ],
    );
  }

  Widget _historyGroup(
    BuildContext context,
    AppState state,
    SettingsModel settings,
  ) {
    final List<int> historyOptions =
        _historyOptions(settings.historyDays);

    return _SettingsGroup(
      title: 'History & advanced',
      rows: <Widget>[
        _SettingsRow(
          title: 'Keep history for',
          trailing: <Widget>[
            AppDropdown<int>(
              value: settings.historyDays,
              items: historyOptions,
              labelOf: _historyLabel,
              width: 160,
              onChanged: (int value) =>
                  _setSetting(context, 'history_days', value),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Log detail',
          trailing: <Widget>[
            AppDropdown<String>(
              value: settings.logLevel,
              items: const <String>['error', 'warn', 'info', 'debug'],
              labelOf: _logLevelLabel,
              width: 160,
              onChanged: (String value) =>
                  _setSetting(context, 'log_level', value),
            ),
            PushButton(
              label: 'Open logs',
              compact: true,
              onPressed: () => state.openLogs(),
            ),
          ],
        ),
        _SettingsRow(
          title: 'Reset all settings',
          description: 'Keeps your identity, trusted devices and history.',
          trailing: <Widget>[
            PushButton(
              label: 'Reset…',
              compact: true,
              kind: PushButtonKind.danger,
              onPressed: () => UiActions.of(context).confirm(
                title: 'Reset all settings?',
                message:
                    'Everything goes back to how it was when Sharee was '
                    'installed. Trusted devices and history stay.',
                action: 'Reset settings',
                onConfirm: () => unawaited(state.resetSettings()),
              ),
            ),
          ],
        ),
      ],
    );
  }
}

// ------------------------------------------------------------------ helpers

/// Sends one `settings.set` command for [key].
void _setSetting(BuildContext context, String key, Object? value) {
  context.read<AppState>().setSetting(key, value);
}

/// Dropdown options that tolerate a value coming from an older engine config.
List<int> _optionsWithCurrent(List<int> options, int current) {
  if (options.contains(current)) {
    return options;
  }
  return <int>[...options, current]..sort();
}

/// History retention options (days; 0 = forever), keeping an unknown value
/// selectable.
List<int> _historyOptions(int current) {
  const List<int> base = <int>[7, 30, 90, 365, 0];
  if (base.contains(current)) {
    return base;
  }
  return <int>[7, 30, 90, 365, current, 0];
}

String _conflictLabel(int value) {
  return switch (value) {
    1 => 'Replace',
    2 => 'Skip',
    _ => 'Keep both',
  };
}

String _preferredLinkLabel(int value) {
  return switch (value) {
    1 => 'Wi-Fi / LAN only',
    2 => 'Wi-Fi Direct only',
    _ => 'Automatic (fastest)',
  };
}

String _streamLabel(int value) => value <= 0 ? 'Automatic' : '$value';

String _chunkLabel(int mib) => '$mib MB';

String _compressionLabel(String value) {
  return switch (value) {
    'off' => 'Off',
    'on' => 'On',
    _ => 'Automatic',
  };
}

String _historyLabel(int days) {
  return switch (days) {
    7 => '7 days',
    30 => '30 days',
    90 => '90 days',
    365 => '1 year',
    0 => 'Forever',
    _ => '$days days',
  };
}

String _logLevelLabel(String level) {
  return switch (level) {
    'error' => 'Errors',
    'warn' => 'Warnings',
    'debug' => 'Debug',
    _ => 'Info',
  };
}

// ------------------------------------------------------------------- widgets

/// Segmented tabs under the page title.
class _TabBar extends StatelessWidget {
  const _TabBar({
    required this.labels,
    required this.selected,
    required this.onSelect,
  });

  final List<String> labels;
  final int selected;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: palette.track,
        borderRadius: BorderRadius.circular(AppRadius.m),
      ),
      child: Wrap(
        alignment: WrapAlignment.center,
        runSpacing: 2,
        children: <Widget>[
          for (int i = 0; i < labels.length; i++)
            Pressable(
              onTap: () => onSelect(i),
              semanticLabel: labels[i],
              semanticButton: true,
              builder: (BuildContext context, InteractionState state) {
                final bool on = i == selected;
                return AnimatedContainer(
                  duration: motionDuration(context, 200),
                  curve: Curves.easeOutCubic,
                  padding: EdgeInsets.symmetric(
                    horizontal: isNarrow(context) ? 10 : 15,
                    vertical: onAndroid ? 10 : 8,
                  ),
                  decoration: BoxDecoration(
                    color: on
                        ? (palette.isDark
                            ? const Color(0x2EFFFFFF)
                            : const Color(0xFFFFFFFF))
                        : const Color(0x00000000),
                    borderRadius: BorderRadius.circular(AppRadius.pill),
                    border: Border.all(
                      color: state.focused
                          ? palette.accent
                          : const Color(0x00000000),
                    ),
                  ),
                  child: Text(
                    labels[i],
                    style: AppText.body(context).copyWith(
                      height: 1.1,
                      fontWeight: on ? FontWeight.w600 : FontWeight.w500,
                      color: on || state.hover > 0.5
                          ? palette.textPrimary
                          : palette.textSecondary,
                    ),
                  ),
                );
              },
            ),
        ],
      ),
    );
  }
}

/// Small letter-spaced heading above a glass card of rows.
class _SettingsGroup extends StatelessWidget {
  const _SettingsGroup({required this.title, required this.rows});

  final String title;
  final List<Widget> rows;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        SectionLabel(label: title),
        GlassCard(
          padding: EdgeInsets.zero,
          radius: AppRadius.m,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              for (int i = 0; i < rows.length; i++) ...<Widget>[
                rows[i],
                if (i != rows.length - 1)
                  Container(
                    height: 1,
                    margin: const EdgeInsets.symmetric(horizontal: AppSpace.l),
                    color: palette.separator,
                  ),
              ],
            ],
          ),
        ),
      ],
    );
  }
}

/// One settings row: title + description on the left, controls on the right.
///
/// On narrow windows the controls move below the labels instead of overflowing.
class _SettingsRow extends StatelessWidget {
  const _SettingsRow({
    required this.title,
    this.description,
    this.trailing = const <Widget>[],
  });

  final String title;
  final String? description;
  final List<Widget> trailing;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final String? description = this.description;

    final Widget labels = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Text(
          title,
          style: AppText.body(context).copyWith(
            fontSize: 13,
            fontWeight: FontWeight.w500,
            color: palette.textPrimary,
            height: 1.35,
          ),
        ),
        if (description != null && description.isNotEmpty) ...<Widget>[
          const SizedBox(height: 2),
          Text(
            description,
            style: AppText.secondary(context).copyWith(
              fontSize: 12,
              color: palette.textSecondary,
              height: 1.35,
            ),
          ),
        ],
      ],
    );

    if (trailing.isEmpty) {
      return Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: AppSpace.l,
          vertical: 12,
        ),
        child: labels,
      );
    }

    final Widget controls = Wrap(
      spacing: AppSpace.s,
      runSpacing: AppSpace.s,
      alignment: WrapAlignment.end,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: trailing,
    );

    return LayoutBuilder(
      builder: (BuildContext context, BoxConstraints constraints) {
        final bool narrow = constraints.maxWidth < 430 &&
            !(trailing.length == 1 && trailing.first is AppToggle);
        final EdgeInsets padding = const EdgeInsets.symmetric(
          horizontal: AppSpace.l,
          vertical: 12,
        );
        if (narrow) {
          return Padding(
            padding: padding,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                labels,
                const SizedBox(height: AppSpace.s),
                Align(alignment: Alignment.centerLeft, child: controls),
              ],
            ),
          );
        }
        return Padding(
          padding: padding,
          child: Row(
            children: <Widget>[
              Expanded(child: labels),
              const SizedBox(width: AppSpace.l),
              controls,
            ],
          ),
        );
      },
    );
  }
}

/// Recessed well behind settings text fields (the Slint `Theme.well`).
class _Well extends StatelessWidget {
  const _Well({required this.child, this.focused = false});

  final Widget child;
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10),
      alignment: Alignment.centerLeft,
      decoration: BoxDecoration(
        color: palette.track,
        borderRadius: BorderRadius.circular(AppRadius.pill),
        border: Border.all(
          color: focused
              ? palette.accent.withValues(alpha: 0.65)
              : palette.cardBorder,
        ),
      ),
      child: child,
    );
  }
}

/// Device-name editor: commits on Enter, on blur and on Save, then briefly
/// shows a "Saved" hint. Never commits an empty name.
class _DeviceNameField extends StatefulWidget {
  const _DeviceNameField({required this.value, required this.onCommit});

  final String value;
  final ValueChanged<String> onCommit;

  @override
  State<_DeviceNameField> createState() => _DeviceNameFieldState();
}

class _DeviceNameFieldState extends State<_DeviceNameField> {
  late final TextEditingController _controller =
      TextEditingController(text: widget.value);
  late final FocusNode _focusNode = FocusNode();
  Timer? _savedTimer;
  bool _saved = false;

  @override
  void initState() {
    super.initState();
    _focusNode.addListener(_onFocusChanged);
  }

  @override
  void didUpdateWidget(covariant _DeviceNameField oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.value != widget.value && !_focusNode.hasFocus) {
      _setText(widget.value);
    }
  }

  @override
  void dispose() {
    _savedTimer?.cancel();
    _focusNode.removeListener(_onFocusChanged);
    _focusNode.dispose();
    _controller.dispose();
    super.dispose();
  }

  void _setText(String value) {
    _controller.value = TextEditingValue(
      text: value,
      selection: TextSelection.collapsed(offset: value.length),
    );
  }

  void _onFocusChanged() {
    if (!mounted) {
      return;
    }
    setState(() {});
    if (!_focusNode.hasFocus) {
      _commit(showHint: false);
    }
  }

  void _showSaved() {
    _savedTimer?.cancel();
    if (mounted) {
      setState(() => _saved = true);
    }
    _savedTimer = Timer(const Duration(milliseconds: 1600), () {
      if (mounted) {
        setState(() => _saved = false);
      }
    });
  }

  void _commit({required bool showHint}) {
    final String name = _controller.text.trim();
    if (name.isEmpty) {
      _setText(widget.value);
      return;
    }
    if (name != widget.value) {
      widget.onCommit(name);
      _showSaved();
      return;
    }
    if (showHint) {
      _showSaved();
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Flexible(
          child: SizedBox(
          width: 200,
          height: touch(30),
          child: _Well(
            focused: _focusNode.hasFocus,
            child: TextField(
              controller: _controller,
              focusNode: _focusNode,
              maxLines: 1,
              cursorColor: palette.accent,
              style: AppText.body(context).copyWith(
                fontSize: 12.5,
                color: palette.textPrimary,
              ),
              decoration: const InputDecoration(
                isDense: true,
                border: InputBorder.none,
                contentPadding: EdgeInsets.zero,
              ),
              onSubmitted: (String value) => _commit(showHint: true),
            ),
          ),
        ),
        ),
        const SizedBox(width: AppSpace.s),
        PushButton(
          label: _saved ? 'Saved' : 'Save',
          icon: _saved ? Icons.check_rounded : null,
          compact: true,
          onPressed: () => _commit(showHint: true),
        ),
      ],
    );
  }
}

/// Numeric settings field (port, bandwidth limit) that validates its range and
/// commits on blur/Enter (and on the optional Save button).
class _NumberField extends StatefulWidget {
  const _NumberField({
    required this.value,
    required this.min,
    required this.max,
    required this.onCommit,
    this.width = 110,
    this.suffix = '',
    this.commitLabel,
    this.invalidMessage,
  });

  final int value;
  final int min;
  final int max;
  final ValueChanged<int> onCommit;
  final double width;
  final String suffix;
  final String? commitLabel;
  final String? invalidMessage;

  @override
  State<_NumberField> createState() => _NumberFieldState();
}

class _NumberFieldState extends State<_NumberField> {
  late final TextEditingController _controller =
      TextEditingController(text: '${widget.value}');
  late final FocusNode _focusNode = FocusNode();

  @override
  void initState() {
    super.initState();
    _focusNode.addListener(_onFocusChanged);
  }

  @override
  void didUpdateWidget(covariant _NumberField oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.value != widget.value && !_focusNode.hasFocus) {
      _setText('${widget.value}');
    }
  }

  @override
  void dispose() {
    _focusNode.removeListener(_onFocusChanged);
    _focusNode.dispose();
    _controller.dispose();
    super.dispose();
  }

  void _setText(String value) {
    _controller.value = TextEditingValue(
      text: value,
      selection: TextSelection.collapsed(offset: value.length),
    );
  }

  void _onFocusChanged() {
    if (!mounted) {
      return;
    }
    setState(() {});
    if (!_focusNode.hasFocus) {
      _commit();
    }
  }

  void _commit() {
    final String raw = _controller.text.trim();
    final int? parsed = int.tryParse(raw);
    if (parsed == null || parsed < widget.min || parsed > widget.max) {
      final String? message = widget.invalidMessage;
      if (message != null) {
        context.read<AppState>().showToast(message, error: true);
      }
      _setText('${widget.value}');
      return;
    }
    _setText('$parsed');
    if (parsed != widget.value) {
      widget.onCommit(parsed);
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        SizedBox(
          width: widget.width,
          height: touch(30),
          child: _Well(
            focused: _focusNode.hasFocus,
            child: Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    controller: _controller,
                    focusNode: _focusNode,
                    maxLines: 1,
                    textAlign: TextAlign.end,
                    keyboardType: TextInputType.number,
                    inputFormatters: <TextInputFormatter>[
                      FilteringTextInputFormatter.digitsOnly,
                    ],
                    cursorColor: palette.accent,
                    style: AppText.mono(context).copyWith(
                      fontSize: 12.5,
                      color: palette.textPrimary,
                    ),
                    decoration: const InputDecoration(
                      isDense: true,
                      border: InputBorder.none,
                      contentPadding: EdgeInsets.zero,
                    ),
                    onSubmitted: (String value) => _commit(),
                  ),
                ),
                if (widget.suffix.isNotEmpty) ...<Widget>[
                  const SizedBox(width: 6),
                  Text(
                    widget.suffix,
                    style: AppText.caption(context).copyWith(
                      fontSize: 11,
                      color: palette.textSecondary,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
        if (widget.commitLabel != null) ...<Widget>[
          const SizedBox(width: AppSpace.s),
          PushButton(
            label: widget.commitLabel!,
            compact: true,
            onPressed: _commit,
          ),
        ],
      ],
    );
  }
}

/// Shown instead of the groups while the engine snapshot has not arrived yet.
class _LoadingCard extends StatelessWidget {
  const _LoadingCard();

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return GlassCard(
      padding: const EdgeInsets.all(AppSpace.l),
      child: Row(
        children: <Widget>[
          Icon(Icons.hourglass_empty, size: 16, color: palette.textSecondary),
          const SizedBox(width: AppSpace.s),
          Text(
            'Loading settings…',
            style: AppText.body(context).copyWith(
              fontSize: 13,
              color: palette.textSecondary,
            ),
          ),
          const SizedBox(width: AppSpace.l),
          const Expanded(child: AppProgressBar(indeterminate: true)),
        ],
      ),
    );
  }
}

/// Centred, faint version footer.
class _SettingsFooter extends StatelessWidget {
  const _SettingsFooter({required this.version});

  final String version;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Text(
      'Sharee $version — fast, private, offline file sharing.',
      textAlign: TextAlign.center,
      style: AppText.caption(context).copyWith(
        fontSize: 11,
        color: palette.textTertiary,
      ),
    );
  }
}
