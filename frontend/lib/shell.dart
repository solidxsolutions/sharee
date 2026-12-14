// The application shell: aurora backdrop, floating glass sidebar, page area,
// dialog overlays and the toast pill.
//
// The sidebar is the app's navigation (Nearby / Transfers / History / Settings),
// the quick "Visible to" switch for receive mode and this device's identity
// card. Pages are swapped with a short fade+slide, and compose/manual dialogs
// are summoned by pages through the [UiActions] inherited widget.

import 'package:material_ui/material_ui.dart';
import 'package:provider/provider.dart';

import 'core/models.dart';
import 'core/platform.dart';
import 'core/state.dart';
import 'core/theme.dart';
import 'core/visual/aurora.dart';
import 'core/visual/controls.dart';
import 'core/visual/glass.dart';
import 'core/visual/window_chrome.dart';
import 'dialogs/compose_dialog.dart';
import 'dialogs/confirm_dialog.dart';
import 'dialogs/incoming_dialog.dart';
import 'dialogs/invite_dialog.dart';
import 'dialogs/manual_dialog.dart';
import 'dialogs/text_dialog.dart';
import 'pages/history_page.dart';
import 'pages/nearby_page.dart';
import 'pages/settings_page.dart';
import 'pages/transfers_page.dart';

/// Lets pages ask the shell to open its compose/manual dialogs.
class UiActions extends InheritedWidget {
  const UiActions({
    super.key,
    required this.openCompose,
    required this.openManual,
    required this.confirm,
    required super.child,
  });

  /// Opens the "send text" composer for a peer.
  final void Function(String peerId, String peerName) openCompose;

  /// Opens the "add device by address" dialog.
  final VoidCallback openManual;

  /// Asks before doing something that can't be undone.
  final void Function({
    required String title,
    required String message,
    required String action,
    required VoidCallback onConfirm,
  }) confirm;

  /// The nearest [UiActions] above [context].
  static UiActions of(BuildContext context) {
    final UiActions? actions = context.dependOnInheritedWidgetOfExactType<UiActions>();
    if (actions == null) {
      throw FlutterError(
        'UiActions.of() called with a context that does not contain a UiActions widget.',
      );
    }
    return actions;
  }

  @override
  bool updateShouldNotify(UiActions oldWidget) {
    return openCompose != oldWidget.openCompose || openManual != oldWidget.openManual;
  }
}

/// Root of the UI: backdrop + sidebar + page area + overlays.
class AppShell extends StatefulWidget {
  const AppShell({super.key});

  @override
  State<AppShell> createState() => _AppShellState();
}

class _AppShellState extends State<AppShell> {
  static const double _sidebarWidth = 232;

  bool _composeVisible = false;
  String _composePeerId = '';
  String _composePeerName = '';
  bool _manualVisible = false;
  ConfirmRequest? _confirm;

  void _askConfirm({
    required String title,
    required String message,
    required String action,
    required VoidCallback onConfirm,
  }) {
    setState(() => _confirm = ConfirmRequest(
          title: title,
          message: message,
          action: action,
          onConfirm: onConfirm,
        ));
  }

  void _openCompose(String peerId, String peerName) {
    setState(() {
      _composePeerId = peerId;
      _composePeerName = peerName;
      _composeVisible = true;
    });
  }

  void _closeCompose() {
    if (!_composeVisible) {
      return;
    }
    setState(() => _composeVisible = false);
  }

  void _openManual() {
    setState(() => _manualVisible = true);
  }

  void _closeManual() {
    if (!_manualVisible) {
      return;
    }
    setState(() => _manualVisible = false);
  }

  void _submitCompose(String text) {
    context.read<AppState>().sendText(_composePeerId, text);
    _closeCompose();
  }

  void _submitManual(String address) {
    context.read<AppState>().addManual(address);
    _closeManual();
  }

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();

    return UiActions(
      openCompose: _openCompose,
      openManual: _openManual,
      confirm: _askConfirm,
      child: PopScope(
        canPop: state.page == 0 && !_overlayOpen(state),
        onPopInvokedWithResult: (bool didPop, Object? _) {
          if (!didPop) {
            _back(state);
          }
        },
        child: Material(
          type: MaterialType.transparency,
          child: AuroraBackdrop(
            // Above the on-screen keyboard.
            child: Padding(
              padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
              child: Stack(
                fit: StackFit.expand,
                children: <Widget>[
                  isNarrow(context) ? _phoneLayout(state) : _wideLayout(state),
                  _ToastOverlay(message: state.toast, error: state.toastError),
                  for (final Widget dialog in _dialogOverlays(state)) dialog,
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _content(AppState state) => state.phase == EnginePhase.ready
      ? _PageArea(page: state.page)
      : _EngineScreen(state: state);

  /// The sidebar next to the page.
  Widget _wideLayout(AppState state) {
    return SafeArea(
      child: Column(
        children: <Widget>[
          // The macOS-style window header: traffic lights on the left, the
          // app name centred, the whole bar drags the window.
          if (!onAndroid) const _MacTitleBar(),
          Expanded(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(AppSpace.m, 0, AppSpace.m, AppSpace.m),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  SizedBox(width: _sidebarWidth, child: _Sidebar(state: state)),
                  const SizedBox(width: AppSpace.l),
                  Expanded(child: _content(state)),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  /// The page above a bar with the four pages.
  Widget _phoneLayout(AppState state) {
    final bool typing = MediaQuery.viewInsetsOf(context).bottom > 0;
    return Column(
      children: <Widget>[
        Expanded(
          child: SafeArea(
            bottom: false,
            child: Column(
              children: <Widget>[
                if (state.phase == EnginePhase.ready && state.page == 0)
                  Padding(
                    padding: EdgeInsets.fromLTRB(
                      pageInset(context), AppSpace.m, pageInset(context), 0),
                    child: Row(
                      children: <Widget>[
                        Expanded(child: _DeviceTile(state: state)),
                        _ConnectionChip(state: state),
                      ],
                    ),
                  ),
                Expanded(child: _content(state)),
              ],
            ),
          ),
        ),
        if (!typing) _BottomNav(state: state),
      ],
    );
  }

  bool _overlayOpen(AppState state) =>
      _composeVisible ||
      _manualVisible ||
      _confirm != null ||
      state.text != null ||
      state.invite != null ||
      state.incoming != null;

  /// The back button: closes what is open, then goes to Nearby. Requests stay until
  /// they are answered.
  void _back(AppState state) {
    if (state.incoming != null || state.invite != null) {
      return;
    }
    if (state.text != null) {
      state.closeText();
    } else if (_confirm != null) {
      setState(() => _confirm = null);
    } else if (_manualVisible) {
      _closeManual();
    } else if (_composeVisible) {
      _closeCompose();
    } else {
      state.setPage(0);
    }
  }

  List<Widget> _dialogOverlays(AppState state) {
    return <Widget>[
      if (_composeVisible)
        Positioned.fill(
          child: ComposeDialog(
            peerId: _composePeerId,
            peerName: _composePeerName,
            onSubmit: _submitCompose,
            onCancel: _closeCompose,
          ),
        ),
      if (_manualVisible)
        Positioned.fill(
          child: ManualDialog(
            onSubmit: _submitManual,
            onCancel: _closeManual,
          ),
        ),
      if (_confirm case final ConfirmRequest request)
        Positioned.fill(
          child: ConfirmDialog(
            request: request,
            onClose: () => setState(() => _confirm = null),
          ),
        ),
      if (state.text != null)
        Positioned.fill(child: TextDialog()),
      if (state.invite != null)
        Positioned.fill(child: InviteDialog()),
      if (state.incoming != null)
        Positioned.fill(child: IncomingDialog()),
    ];
  }
}

/// Shown until the engine answers for the first time.
class _EngineScreen extends StatelessWidget {
  const _EngineScreen({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final bool failed = state.phase == EnginePhase.failed;
    return Center(
      child: SizedBox(
        width: 300,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            Icon(
              failed ? Icons.error_outline_rounded : Icons.wifi_tethering,
              size: 36,
              color: failed ? palette.danger : palette.accent,
            ),
            const SizedBox(height: AppSpace.l),
            Text(
              failed ? 'Sharee couldn’t start' : 'Starting Sharee…',
              style: AppText.title(context).copyWith(fontSize: 17),
            ),
            const SizedBox(height: AppSpace.s),
            if (failed) ...<Widget>[
              Text(
                state.connectionError ?? '',
                textAlign: TextAlign.center,
                style: AppText.secondary(context).copyWith(fontSize: 13),
              ),
              const SizedBox(height: AppSpace.l),
              PushButton(
                label: 'Try again',
                kind: PushButtonKind.primary,
                onPressed: state.reconnect,
              ),
            ] else
              const SizedBox(
                width: 180,
                child: AppProgressBar(indeterminate: true, height: 4),
              ),
          ],
        ),
      ),
    );
  }
}

// --------------------------------------------------------------------- sidebar

/// The macOS-style window header, drawn over the aurora like a Mac title
/// bar over vibrancy: traffic lights on the left, the app name centred, and
/// the space in between (plus the title) drags the window. Double-clicking
/// zooms, like on the Mac.
class _MacTitleBar extends StatelessWidget {
  const _MacTitleBar();

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return SizedBox(
      height: 44,
      child: Row(
        children: <Widget>[
          const SizedBox(width: AppSpace.m),
          const MacTrafficLights(),
          Expanded(
            child: WindowDragArea(
              child: Center(
                child: Text(
                  'Sharee',
                  style: AppText.body(context).copyWith(
                    fontSize: 13,
                    fontWeight: FontWeight.w600,
                    color: palette.textSecondary,
                    decoration: TextDecoration.none,
                  ),
                ),
              ),
            ),
          ),
          // Balances the traffic lights so the title stays centred in the
          // window: the 12 px inset plus the 60 px wide light group.
          const SizedBox(width: 72),
        ],
      ),
    );
  }
}

class _Sidebar extends StatelessWidget {
  const _Sidebar({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final int receiveMode = state.settings?.receiveMode ?? 0;

    return GlassPanel(
      radius: AppRadius.l,
      blur: 22,
      padding: const EdgeInsets.fromLTRB(14, 20, 14, 18),
      child: CustomScrollView(
        slivers: <Widget>[
          SliverFillRemaining(
            hasScrollBody: false,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                _BrandRow(state: state),
                const SizedBox(height: AppSpace.l),
                _NavItem(
                  icon: Icons.radar,
                  label: 'Nearby',
                  selected: state.page == 0,
                  onTap: () => state.setPage(0),
                ),
                const SizedBox(height: 2),
                _NavItem(
                  icon: Icons.swap_horiz,
                  label: 'Transfers',
                  selected: state.page == 1,
                  badge: state.activeCount,
                  onTap: () => state.setPage(1),
                ),
                const SizedBox(height: 2),
                _NavItem(
                  icon: Icons.history,
                  label: 'History',
                  selected: state.page == 2,
                  onTap: () => state.setPage(2),
                ),
                const SizedBox(height: 2),
                _NavItem(
                  icon: Icons.settings,
                  label: 'Settings',
                  selected: state.page == 3,
                  onTap: () => state.setPage(3),
                ),
                const Spacer(),
                if (state.settings != null) ...<Widget>[
                Container(height: 1, color: palette.separator),
                const SizedBox(height: AppSpace.m),
                Text(
                  'Who can send to $thisDevice',
                  style: AppText.caption(context).copyWith(
                    fontWeight: FontWeight.w600,
                    letterSpacing: 0.4,
                  ),
                ),
                const SizedBox(height: AppSpace.s),
                AppDropdown<int>(
                  value: receiveMode,
                  items: const <int>[0, 1, 2, 3],
                  labelOf: (int value) =>
                      SettingsModel.receiveModeLabels[value.clamp(0, SettingsModel.receiveModeLabels.length - 1)],
                  onChanged: (int value) =>
                      context.read<AppState>().setSetting('receive_mode', value),
                ),
                const SizedBox(height: AppSpace.l),
                ],
                _DeviceTile(state: state),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _BrandRow extends StatelessWidget {
  const _BrandRow({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);

    return Row(
      children: <Widget>[
        Container(
          width: 30,
          height: 30,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            gradient: LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: <Color>[
                Color.lerp(palette.accent, Colors.white, 0.22)!,
                palette.accent,
              ],
            ),
            boxShadow: <BoxShadow>[
              BoxShadow(
                color: palette.accent.withValues(alpha: 0.35),
                blurRadius: 12,
                offset: const Offset(0, 3),
              ),
            ],
          ),
          child: const Icon(Icons.wifi_tethering, size: 17, color: Colors.white),
        ),
        const SizedBox(width: 9),
        Expanded(
          child: Column(
            mainAxisAlignment: MainAxisAlignment.center,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text(
                'Sharee',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: AppText.display(context, size: 15).copyWith(height: 1.1),
              ),
              Text(
                'Nearby sharing',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: AppText.caption(context),
              ),
            ],
          ),
        ),
        _ConnectionChip(state: state),
      ],
    );
  }
}

/// Warns when there is no engine behind the UI.
class _ConnectionChip extends StatelessWidget {
  const _ConnectionChip({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    if (state.demoMode) {
      return const _StatusChip(
        label: 'Demo',
        tooltip: 'Sample data: the engine is not running.',
      );
    }
    if (state.phase == EnginePhase.ready && !state.connected) {
      return _StatusChip(
        label: 'Offline',
        tooltip: 'Reconnecting to the Sharee engine. Click to retry now.',
        onTap: state.reconnect,
      );
    }
    return const SizedBox.shrink();
  }
}

// ------------------------------------------------------------- phone navigation

class _BottomNav extends StatelessWidget {
  const _BottomNav({required this.state});

  final AppState state;

  static const List<(IconData, String)> _items = <(IconData, String)>[
    (Icons.radar, 'Nearby'),
    (Icons.swap_horiz, 'Transfers'),
    (Icons.history, 'History'),
    (Icons.settings, 'Settings'),
  ];

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return SafeArea(
      top: false,
      minimum: const EdgeInsets.fromLTRB(10, 4, 10, 10),
      child: GlassPanel(
        radius: AppRadius.pill,
        blur: 20,
        padding: const EdgeInsets.all(5),
        child: Stack(
          children: <Widget>[
            Positioned.fill(
              child: AnimatedAlign(
                duration: motionDuration(context, 310),
                curve: Curves.easeOutCubic,
                alignment: Alignment(-1 + 2 * state.page / (_items.length - 1), 0),
                child: FractionallySizedBox(
                  widthFactor: 1 / _items.length,
                  heightFactor: 1,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: palette.accentSoft,
                      borderRadius: BorderRadius.circular(AppRadius.pill),
                      border: Border.all(color: palette.glassBorder),
                    ),
                  ),
                ),
              ),
            ),
            Row(
              children: <Widget>[
                for (int i = 0; i < _items.length; i++)
                  Expanded(
                    child: Pressable(
                      onTap: () => state.setPage(i),
                      semanticLabel: _items[i].$2,
                      semanticButton: true,
                      builder: (BuildContext context, InteractionState _) =>
                          _item(context, palette, i),
                    ),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _item(BuildContext context, AppPalette palette, int i) {
    final bool selected = state.page == i;
    final int badge = i == 1 ? state.activeCount : 0;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 7),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          Stack(
            clipBehavior: Clip.none,
            children: <Widget>[
              Icon(
                _items[i].$1,
                size: 23,
                color: selected ? palette.accentText : palette.textSecondary,
              ),
              if (badge > 0)
                Positioned(
                  left: 14,
                  top: -4,
                  child: Container(
                    constraints: const BoxConstraints(minWidth: 17),
                    padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
                    decoration: BoxDecoration(
                      color: palette.accent,
                      borderRadius: BorderRadius.circular(AppRadius.pill),
                    ),
                    child: Text(
                      '$badge',
                      textAlign: TextAlign.center,
                      style: AppText.caption(context).copyWith(
                        fontSize: 10,
                        color: Colors.white,
                        fontWeight: FontWeight.w700,
                        height: 1.3,
                      ),
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(height: 3),
          Text(
            _items[i].$2,
            maxLines: 1,
            style: AppText.caption(context).copyWith(
              color: selected ? palette.accentText : palette.textSecondary,
              fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
            ),
          ),
        ],
      ),
    );
  }
}

/// Small warning pill next to the app name.
class _StatusChip extends StatelessWidget {
  const _StatusChip({required this.label, required this.tooltip, this.onTap});

  final String label;
  final String tooltip;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);

    return Tooltip(
      message: tooltip,
      child: MouseRegion(
        cursor:
            onTap == null ? MouseCursor.defer : SystemMouseCursors.click,
        child: GestureDetector(
          onTap: onTap,
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
            decoration: BoxDecoration(
              color: palette.warningSoft,
              borderRadius: BorderRadius.circular(AppRadius.pill),
              border: Border.all(color: palette.warning.withValues(alpha: 0.35)),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                Container(
                  width: 6,
                  height: 6,
                  decoration: BoxDecoration(color: palette.warning, shape: BoxShape.circle),
                ),
                const SizedBox(width: 5),
                Text(
                  label,
                  style: AppText.caption(context).copyWith(
                    color: palette.warning,
                    fontWeight: FontWeight.w600,
                    height: 1,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _NavItem extends StatelessWidget {
  const _NavItem({
    required this.icon,
    required this.label,
    required this.selected,
    required this.onTap,
    this.badge = 0,
  });

  final IconData icon;
  final String label;
  final bool selected;
  final VoidCallback onTap;
  final int badge;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Pressable(
      onTap: onTap,
      semanticLabel: label,
      semanticButton: true,
      builder: (BuildContext context, InteractionState state) => AnimatedContainer(
        duration: motionDuration(context, 180),
        curve: Curves.easeOutCubic,
        height: 42,
        padding: const EdgeInsets.symmetric(horizontal: 13),
        decoration: BoxDecoration(
          color: selected
              ? palette.accentSoft
              : palette.track.withValues(alpha: palette.track.a * state.hover),
          gradient: selected
              ? LinearGradient(colors: <Color>[
                  palette.accent.withValues(alpha: palette.isDark ? 0.30 : 0.16),
                  palette.accent.withValues(alpha: 0.04),
                ])
              : null,
          borderRadius: BorderRadius.circular(AppRadius.pill),
          border: Border.all(
            color: state.focused
                ? palette.accent
                : selected ? palette.glassHighlight.withValues(alpha: 0.34) : Colors.transparent,
          ),
        ),
        child: Row(
          children: <Widget>[
            Icon(
              icon,
              size: 18,
              color: selected ? palette.accentText : palette.textSecondary,
            ),
            const SizedBox(width: 11),
            Expanded(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: AppText.body(context).copyWith(
                  fontSize: 13.5,
                  fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
                  color: selected ? palette.accentText : palette.textPrimary,
                ),
              ),
            ),
            if (badge > 0)
              Container(
                constraints: const BoxConstraints(minWidth: 20),
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                decoration: BoxDecoration(
                  color: palette.accent,
                  borderRadius: BorderRadius.circular(AppRadius.pill),
                ),
                child: Text(
                  '$badge',
                  textAlign: TextAlign.center,
                  style: AppText.caption(context).copyWith(
                    color: Colors.white,
                    fontWeight: FontWeight.w700,
                    height: 1.2,
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _Avatar extends StatelessWidget {
  const _Avatar({required this.initials, this.size = 28});

  final String initials;
  final double size;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);

    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[
            Color.lerp(palette.accent, Colors.white, 0.2)!,
            palette.accent,
          ],
        ),
        boxShadow: <BoxShadow>[
          BoxShadow(
            color: palette.accent.withValues(alpha: 0.28),
            blurRadius: 10,
            offset: const Offset(0, 2),
          ),
        ],
      ),
      child: Text(
        initials,
        style: TextStyle(
          fontFamily: AppText.family,
          fontFamilyFallback: AppText.fallback,
          fontSize: size * 0.36,
          fontWeight: FontWeight.w700,
          color: Colors.white,
          height: 1,
          decoration: TextDecoration.none,
        ),
      ),
    );
  }
}

class _DeviceTile extends StatelessWidget {
  const _DeviceTile({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final String name = state.deviceName;
    final String initials = state.device?.initials ?? initialsFor(name);
    final int receiveMode = state.settings?.receiveMode ?? 0;
    final bool online = state.demoMode || state.connected;
    final bool visible = online && receiveMode != 0;

    return Row(
      children: <Widget>[
        _Avatar(initials: initials, size: 28),
        const SizedBox(width: 9),
        Expanded(
          child: Column(
            mainAxisAlignment: MainAxisAlignment.center,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text(
                name,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: AppText.body(context).copyWith(
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 1),
              Text(
                !online
                    ? 'Connecting…'
                    : visible
                        ? 'Ready to receive'
                        : 'Receiving is off',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: AppText.caption(context).copyWith(
                  color: visible ? palette.success : palette.warning,
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

// ----------------------------------------------------------------- content area

class _PageArea extends StatelessWidget {
  const _PageArea({required this.page});

  final int page;

  Widget _pageFor(int index) {
    return switch (index) {
      1 => const TransfersPage(),
      2 => const HistoryPage(),
      3 => const SettingsPage(),
      _ => const NearbyPage(),
    };
  }

  @override
  Widget build(BuildContext context) {
    return ClipRect(
      child: AnimatedSwitcher(
        duration: motionDuration(context, 280),
        // The old page goes at once; two pages fading over each other ghost.
        reverseDuration: Duration.zero,
        switchInCurve: Curves.easeOutCubic,
        switchOutCurve: Curves.easeOutCubic,
        layoutBuilder: (Widget? currentChild, List<Widget> previousChildren) {
          return Stack(
            fit: StackFit.expand,
            children: <Widget>[
              ...previousChildren,
              ?currentChild,
            ],
          );
        },
        transitionBuilder: (Widget child, Animation<double> animation) {
          return FadeTransition(
            opacity: animation,
            child: SlideTransition(
              position: Tween<Offset>(
                begin: const Offset(0, 0.025),
                end: Offset.zero,
              ).animate(animation),
              child: child,
            ),
          );
        },
        child: KeyedSubtree(
          key: ValueKey<int>(page),
          child: _pageFor(page),
        ),
      ),
    );
  }
}

// ----------------------------------------------------------------------- toast

class _ToastOverlay extends StatelessWidget {
  const _ToastOverlay({required this.message, required this.error});

  final String? message;
  final bool error;

  @override
  Widget build(BuildContext context) {
    final String text = message ?? '';
    return Positioned(
      left: AppSpace.xl,
      right: AppSpace.xl,
      bottom: isNarrow(context)
          ? 76 + MediaQuery.viewPaddingOf(context).bottom
          : AppSpace.xl,
      child: IgnorePointer(
        child: AnimatedSwitcher(
          duration: motionDuration(context, 220),
          reverseDuration: motionDuration(context, 160),
          switchInCurve: Curves.easeOutCubic,
          switchOutCurve: Curves.easeInCubic,
          transitionBuilder: (Widget child, Animation<double> animation) {
            return FadeTransition(
              opacity: animation,
              child: SlideTransition(
                position: Tween<Offset>(
                  begin: const Offset(0, 0.18),
                  end: Offset.zero,
                ).animate(animation),
                child: child,
              ),
            );
          },
          child: text.isEmpty
              ? const SizedBox.shrink(key: ValueKey<String>('toast-empty'))
              : Center(
                  key: ValueKey<String>('toast-$text'),
                  child: _ToastPill(message: text, error: error),
                ),
        ),
      ),
    );
  }
}

class _ToastPill extends StatelessWidget {
  const _ToastPill({required this.message, required this.error});

  final String message;
  final bool error;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);

    return GlassPanel(
      radius: AppRadius.pill,
      blur: 18,
      strong: true,
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
      border: error ? palette.danger.withValues(alpha: 0.55) : palette.glassBorder,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 480),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            Icon(
              error ? Icons.error_outline_rounded : Icons.check_circle_outline_rounded,
              size: 15,
              color: error ? palette.danger : palette.success,
            ),
            const SizedBox(width: 8),
            Flexible(
              child: Text(
                message,
                textAlign: TextAlign.center,
                style: AppText.body(context).copyWith(
                  color: error ? palette.danger : palette.textPrimary,
                  fontWeight: FontWeight.w500,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
