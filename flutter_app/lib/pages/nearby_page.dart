// Nearby page: pick files, pick a device.
//
// Files can be queued first ("Choose files", dropped on the window, or sent from
// Explorer's right-click menu); the bar at the top then asks for a device and a
// click on a card sends them. Without queued files a card opens the picker.

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show Icon, Icons;
import 'package:provider/provider.dart';

import '../core/models.dart';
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
          padding: const EdgeInsets.fromLTRB(
            AppSpace.xl,
            AppSpace.l,
            AppSpace.xl,
            0,
          ),
          child: PageHeader(
            title: 'Nearby',
            subtitle: _subtitleFor(peers.length, state.staged != null),
            actions: <Widget>[
              PushButton(
                label: 'Add by IP',
                icon: Icons.add,
                onPressed: () => UiActions.of(context).openManual(),
              ),
              PushButton(
                label: 'Choose files',
                icon: Icons.upload,
                kind: PushButtonKind.primary,
                onPressed: () => unawaited(state.pickAndStage()),
              ),
            ],
          ),
        ),
        if (state.banner.isNotEmpty)
          Padding(
            padding: const EdgeInsets.fromLTRB(
              AppSpace.xl,
              AppSpace.m,
              AppSpace.xl,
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
            padding: const EdgeInsets.fromLTRB(
              AppSpace.xl,
              AppSpace.l,
              AppSpace.xl,
              0,
            ),
            child: _StagedBar(staged: staged),
          ),
        Expanded(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(
              AppSpace.xl,
              AppSpace.l,
              AppSpace.xl,
              AppSpace.s,
            ),
            child: AnimatedSwitcher(
              duration: const Duration(milliseconds: 200),
              switchInCurve: Curves.easeOutCubic,
              switchOutCurve: Curves.easeInCubic,
              child: peers.isEmpty
                  ? SizedBox.expand(
                      key: const ValueKey<String>('nearby-empty'),
                      child: PageEmptyState(
                        title: 'No devices yet',
                        message:
                            'Open Sharee on your other PC. It shows up here if '
                            'it’s on the same Wi-Fi or cable, or close by with '
                            'Bluetooth on.',
                        visualSize: 180,
                        visual: RadarVisual(
                          size: 180,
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
        _RadioFooter(status: state.radioStatus),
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
      return 'Looking for PCs running Sharee…';
    }
    if (staged) {
      return 'Choose which device to send to';
    }
    return peers == 1
        ? '1 device nearby. Click it, or drop files here, to send.'
        : '$peers devices nearby. Click one, or drop files here, to send.';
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
        final int columns = math.max(1, (width / 250).floor());
        const double gap = AppSpace.m;
        final double cardWidth = columns <= 1
            ? width
            : math.min(
                320,
                math.max(0, (width - gap * (columns - 1)) / columns),
              );

        return SingleChildScrollView(
          padding: const EdgeInsets.only(top: 2, bottom: AppSpace.m),
          child: Align(
            alignment: Alignment.topLeft,
            child: Wrap(
              spacing: gap,
              runSpacing: gap,
              children: <Widget>[
                for (final Peer peer in peers)
                  SizedBox(
                    width: cardWidth,
                    child: PeerCard(
                      key: ValueKey<String>(peer.id),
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
    return Container(
      padding: const EdgeInsets.fromLTRB(AppSpace.l, 10, 10, 10),
      decoration: BoxDecoration(
        color: palette.accentSoft,
        borderRadius: BorderRadius.circular(AppRadius.m),
        border: Border.all(color: palette.accent.withValues(alpha: 0.35)),
      ),
      child: Row(
        children: <Widget>[
          Icon(Icons.attach_file_rounded, size: 18, color: palette.accentText),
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
                      : 'Ready to send. Click a device below.',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: AppText.secondary(context),
                ),
              ],
            ),
          ),
          const SizedBox(width: AppSpace.m),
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
          const SizedBox(width: 2),
          IconCircleButton(
            icon: Icons.close_rounded,
            tooltip: 'Don’t send',
            onPressed: () => unawaited(state.clearStaged()),
          ),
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
            width: 58,
            height: 58,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              gradient: LinearGradient(
                begin: Alignment.topLeft,
                end: Alignment.bottomRight,
                colors: <Color>[
                  Color.lerp(palette.accent, const Color(0xFFFFFFFF), 0.22)!,
                  palette.accent,
                ],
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
                Icons.wifi_tethering,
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
          Icon(Icons.warning_amber_rounded, size: 15, color: palette.warning),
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
      padding: const EdgeInsets.fromLTRB(
        AppSpace.xl,
        AppSpace.s,
        AppSpace.xl,
        AppSpace.l,
      ),
      child: Row(
        children: <Widget>[
          Icon(
            Icons.info_outline_rounded,
            size: 12,
            color: palette.textTertiary,
          ),
          const SizedBox(width: 6),
          Expanded(
            child: Text(
              status,
              maxLines: 1,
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
