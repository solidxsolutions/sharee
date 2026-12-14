// Nearby page: pick files, pick a device.
//
// Files can be queued first ("Choose files", dropped on the window, or sent from
// Explorer's right-click menu); the bar at the top then asks for a device and a
// click on a card sends them. Without queued files a card opens the picker.

import 'dart:async';
import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../core/models.dart';
import '../core/platform.dart';
import '../core/state.dart';
import '../core/theme.dart';
import '../core/visual/controls.dart';
import '../core/visual/glass.dart';
import '../core/visual/radar.dart';
import '../shell.dart' show UiActions;
import 'widgets/empty_state.dart';
import 'widgets/peer_card.dart';

/// The Nearby page.
class NearbyPage extends StatelessWidget {
  /// Pages receive no constructor arguments; state comes from the provider.
  const NearbyPage({super.key});

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();
    final List<Peer> peers = state.peers;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Padding(
          padding: EdgeInsets.fromLTRB(
            pageInset(context),
            AppSpace.l,
            pageInset(context),
            0,
          ),
          child: PageHeader(
            title: 'Nearby',
            subtitle: _subtitleFor(peers.length, state.staged != null),
            actions: <Widget>[
              PushButton(
                label: 'Add by IP',
                icon: CupertinoIcons.plus,
                onPressed: () => UiActions.of(context).openManual(),
              ),
              PushButton(
                label: 'Choose files',
                icon: CupertinoIcons.arrow_up_doc,
                kind: PushButtonKind.primary,
                onPressed: () => unawaited(state.pickAndStage()),
              ),
            ],
          ),
        ),
        if (state.banner.isNotEmpty)
          Padding(
            padding: EdgeInsets.fromLTRB(
            pageInset(context),
            AppSpace.m,
            pageInset(context),
            0,
          ),
            child: _WarningBanner(
              message: state.banner,
              showFix: state.bannerFix,
              onFix: () => context.read<AppState>().fixFirewall(),
            ),
          ),
        if (state.staged case final StagedFiles staged)
          Padding(
            padding: EdgeInsets.fromLTRB(
            pageInset(context),
            AppSpace.l,
            pageInset(context),
            0,
          ),
            child: _StagedBar(staged: staged),
          ),
        Expanded(
          child: Padding(
            padding: EdgeInsets.fromLTRB(
            pageInset(context),
            AppSpace.l,
            pageInset(context),
            AppSpace.s,
          ),
            child: AnimatedSwitcher(
              duration: motionDuration(context, 240),
              switchInCurve: Curves.easeOutCubic,
              switchOutCurve: Curves.easeInCubic,
              child: peers.isEmpty
                  ? SizedBox.expand(
                      key: const ValueKey<String>('nearby-empty'),
                      child: PageEmptyState(
                        title: 'No devices yet',
                        message:
                            'Open Sharee on the other device. Connect both devices '
                            'to the same network or turn on Wi-Fi and Bluetooth.',
                        visualSize: 224,
                        visual: RadarVisual(
                          size: 224,
                          center: _RadarCenter(initials: _initialsFor(state)),
                        ),
                      ),
                    )
                  : SizedBox.expand(
                      key: const ValueKey<String>('nearby-grid'),
                      child: _PeerGrid(
                        peers: peers,
                        staged: state.staged != null,
                      ),
                    ),
            ),
          ),
        ),
        if (state.radioStatus.isNotEmpty) _RadioFooter(status: state.radioStatus),
      ],
    );
  }

  /// This device's avatar text for the radar centre.
  static String _initialsFor(AppState state) {
    final String? initials = state.device?.initials;
    if (initials != null && initials.isNotEmpty) {
      return initials;
    }
    return initialsFor(state.deviceName);
  }

  static String _subtitleFor(int peers, bool staged) {
    if (peers == 0) {
      return 'Searching for nearby devices…';
    }
    if (staged) {
      return 'Choose which device to send to';
    }
    if (onAndroid) {
      return peers == 1 ? 'Tap the device to send files.' : 'Tap a device to send files.';
    }
    return 'Select a device or drop files here to send.';
  }
}

// ----------------------------------------------------------------- device grid

/// Responsive wrap grid of [PeerCard]s.
class _PeerGrid extends StatelessWidget {
  const _PeerGrid({required this.peers, required this.staged});

  final List<Peer> peers;

  /// Files are waiting for a device.
  final bool staged;

  @override
  Widget build(BuildContext context) {
    final AppState state = context.read<AppState>();
    final UiActions actions = UiActions.of(context);

    return LayoutBuilder(
      builder: (BuildContext context, BoxConstraints constraints) {
        final double width = constraints.maxWidth.isFinite
            ? constraints.maxWidth
            : 900;
        const double gap = AppSpace.m;
        final double minWidth = onAndroid ? 300 : 270;
        final int columns = math.max(1, ((width + gap) / (minWidth + gap)).floor());
        final double cardWidth = (width - gap * (columns - 1)) / columns;

        return SingleChildScrollView(
          padding: const EdgeInsets.only(top: 2, bottom: AppSpace.m),
          child: Align(
            alignment: Alignment.topLeft,
            child: Wrap(
              spacing: gap,
              runSpacing: gap,
              children: <Widget>[
                for (final Peer peer in peers)
                  GlassEntrance(
                    key: ValueKey<String>(peer.id),
                    child: SizedBox(
                      width: cardWidth,
                      child: PeerCard(
                        peer: peer,
                        staged: staged,
                        onSendStaged: () =>
                            unawaited(state.sendStaged(peer.id)),
                        onSendFiles: () =>
                            unawaited(state.pickAndSendFiles(peer.id)),
                        onSendFolder: () =>
                            unawaited(state.pickAndSendFolder(peer.id)),
                        onSendText: () => actions.openCompose(peer.id, peer.name),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        );
      },
    );
  }
}

// ------------------------------------------------------------------ staged files

/// "3 items, 128 MB: choose a device" with a way to add more or give up.
class _StagedBar extends StatelessWidget {
  const _StagedBar({required this.staged});

  final StagedFiles staged;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final AppState state = context.read<AppState>();
    final List<Widget> label = <Widget>[
          Icon(CupertinoIcons.paperclip, size: 18, color: palette.accentText),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  staged.size.isEmpty
                      ? staged.label
                      : '${staged.label}  ·  ${staged.size}',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: AppText.body(context)
                      .copyWith(fontWeight: FontWeight.w600),
                ),
                Text(
                  staged.count > 1
                      ? staged.names
                      : 'Ready to send. Choose a device below.',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: AppText.secondary(context),
                ),
              ],
            ),
          ),
    ];
    final List<Widget> more = <Widget>[
          PushButton(
            label: 'Add more',
            compact: true,
            onPressed: () => unawaited(state.pickAndStage()),
          ),
          const SizedBox(width: 6),
          PushButton(
            label: 'Add folder',
            compact: true,
            onPressed: () => unawaited(state.pickAndStage(folder: true)),
          ),
    ];
    final Widget close = IconCircleButton(
            icon: CupertinoIcons.xmark,
            tooltip: 'Don’t send',
            onPressed: () => unawaited(state.clearStaged()),
          );
    return Container(
      padding: const EdgeInsets.fromLTRB(AppSpace.l, 10, 10, 10),
      decoration: BoxDecoration(
        color: palette.accentSoft,
        borderRadius: BorderRadius.circular(AppRadius.m),
        border: Border.all(color: palette.accent.withValues(alpha: 0.35)),
      ),
      child: isNarrow(context)
          ? Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Row(children: <Widget>[...label, close]),
                const SizedBox(height: AppSpace.s),
                Row(children: more),
              ],
            )
          : Row(
              children: <Widget>[
                ...label,
                const SizedBox(width: AppSpace.m),
                ...more,
                const SizedBox(width: 2),
                close,
              ],
            ),
    );
  }
}

// ---------------------------------------------------------------- empty visual

/// The avatar that sits in the middle of the radar: initials plus a small
/// "broadcasting" signal glyph, matching the Slint `Avatar { initials: "◎" }`.
class _RadarCenter extends StatelessWidget {
  const _RadarCenter({required this.initials});

  final String initials;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return SizedBox(
      width: 74,
      height: 74,
      child: Stack(
        alignment: Alignment.center,
        children: <Widget>[
          Container(
            width: 68,
            height: 68,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              border: Border.all(color: const Color(0x89FFFFFF), width: 1.5),
              gradient: const RadialGradient(
                center: Alignment(-0.42, -0.68),
                radius: 0.94,
                colors: <Color>[
                  Color(0xFF9DE7FF), Color(0xFF368DFF),
                  Color(0xFF154BDB), Color(0xFF468CFF),
                ],
                stops: <double>[0, 0.32, 0.83, 1],
              ),
              boxShadow: <BoxShadow>[
                BoxShadow(
                  color: palette.accent.withValues(alpha: 0.30),
                  blurRadius: 16,
                  offset: const Offset(0, 4),
                ),
              ],
            ),
            child: Text(
              initials,
              style: TextStyle(
                fontFamily: AppText.family,
                fontFamilyFallback: AppText.fallback,
                fontSize: 21,
                fontWeight: FontWeight.w700,
                color: const Color(0xFFFFFFFF),
                height: 1,
                decoration: TextDecoration.none,
              ),
            ),
          ),
          Positioned(
            right: 2,
            bottom: 4,
            child: Container(
              width: 22,
              height: 22,
              alignment: Alignment.center,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: palette.glassFillStrong,
                border: Border.all(color: palette.glassBorder),
              ),
              child: Icon(
                CupertinoIcons.antenna_radiowaves_left_right,
                size: 12,
                color: palette.accentText,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

// ---------------------------------------------------------------------- banner

/// Warning banner shown when the engine reports a problem (e.g. firewall).
class _WarningBanner extends StatelessWidget {
  const _WarningBanner({
    required this.message,
    required this.showFix,
    required this.onFix,
  });

  final String message;
  final bool showFix;
  final VoidCallback onFix;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return GlassPanel(
      radius: AppRadius.m,
      shadow: false,
      fill: palette.warningSoft,
      border: palette.warning.withValues(alpha: 0.45),
      padding: const EdgeInsets.symmetric(horizontal: AppSpace.m, vertical: 10),
      child: Row(
        children: <Widget>[
          Icon(CupertinoIcons.exclamationmark_triangle, size: 15, color: palette.warning),
          const SizedBox(width: 9),
          Expanded(
            child: Text(
              message,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: AppText.body(context)
                  .copyWith(fontSize: 12, color: palette.textPrimary),
            ),
          ),
          if (showFix) ...<Widget>[
            const SizedBox(width: AppSpace.s),
            PushButton(label: 'Fix', compact: true, onPressed: onFix),
          ],
        ],
      ),
    );
  }
}

// ---------------------------------------------------------------------- footer

/// Radio status line pinned to the bottom of the page.
class _RadioFooter extends StatelessWidget {
  const _RadioFooter({required this.status});

  final String status;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Padding(
      padding: EdgeInsets.fromLTRB(
            pageInset(context),
            AppSpace.s,
            pageInset(context),
            AppSpace.l,
          ),
      child: Row(
        children: <Widget>[
          Icon(
            CupertinoIcons.info_circle,
            size: 12,
            color: palette.textTertiary,
          ),
          const SizedBox(width: 6),
          Expanded(
            child: Text(
              status,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: AppText.caption(context)
                  .copyWith(fontSize: 11.5, color: palette.textTertiary),
            ),
          ),
        ],
      ),
    );
  }
}
