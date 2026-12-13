// One device card on the Nearby page: who it is, how it can be reached, and the
// ways to send to it. Clicking the card sends files.

import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show Icons;

import '../../core/models.dart';
import '../../core/theme.dart';
import '../../core/visual/controls.dart';
import '../../core/visual/glass.dart';

/// A glass card representing one nearby device.
class PeerCard extends StatelessWidget {
  /// Creates a device card.
  const PeerCard({
    super.key,
    required this.peer,
    required this.onSendFiles,
    required this.onSendFolder,
    required this.onSendText,
    this.staged = false,
    this.onSendStaged,
  });

  /// The device to render.
  final Peer peer;

  /// Files are already chosen: the card sends those.
  final bool staged;

  /// Sends the chosen files to [peer].
  final VoidCallback? onSendStaged;

  /// Sends files to [peer] (card tap and the "Files" button).
  final VoidCallback onSendFiles;

  /// Sends a folder to [peer].
  final VoidCallback onSendFolder;

  /// Opens the text composer for [peer].
  final VoidCallback onSendText;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final Color statusColor = peer.receiving
        ? palette.textSecondary
        : palette.warning;

    final VoidCallback onTap =
        staged && onSendStaged != null ? onSendStaged! : onSendFiles;

    return GlassCard(
      onTap: onTap,
      semanticLabel: 'Send files to ${peer.name}',
      padding: const EdgeInsets.all(AppSpace.l),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Row(
            children: <Widget>[
              _PeerAvatar(peer: peer),
              const SizedBox(width: AppSpace.m),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    Text(
                      peer.name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: AppText.title(context),
                    ),
                    const SizedBox(height: 1),
                    Text(
                      peer.status,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: AppText.secondary(context)
                          .copyWith(color: statusColor),
                    ),
                  ],
                ),
              ),
              if (peer.signal >= 0) _SignalBars(bars: peer.signal),
            ],
          ),
          const SizedBox(height: AppSpace.m),
          SizedBox(
            height: MediaQuery.textScalerOf(context).scale(22),
            // One line; a tag that doesn't fit is left out.
            child: Wrap(
              clipBehavior: Clip.hardEdge,
              spacing: 5,
              runSpacing: 5,
              children: <Widget>[
                if (peer.lan)
                  const TagPill(label: 'Same network', icon: Icons.lan_outlined),
                if (peer.direct)
                  const TagPill(
                    label: 'Wi-Fi Direct',
                    icon: Icons.wifi_tethering,
                  ),
                if (!peer.lan && !peer.direct && (peer.bt || peer.ble))
                  const TagPill(
                    label: 'Nearby',
                    icon: Icons.bluetooth,
                    active: false,
                  ),
                if (peer.trusted)
                  const TagPill(
                    label: 'Trusted',
                    icon: Icons.verified_user_outlined,
                    active: false,
                  ),
              ],
            ),
          ),
          const SizedBox(height: AppSpace.l),
          if (staged)
            PushButton(
              label: 'Send here',
              icon: Icons.send_rounded,
              kind: PushButtonKind.primary,
              onPressed: peer.busy ? null : onSendStaged,
            )
          else
            Row(
              children: <Widget>[
                Expanded(
                  child: PushButton(
                    label: 'Send files',
                    icon: Icons.upload_rounded,
                    onPressed: peer.busy ? null : onSendFiles,
                  ),
                ),
                const SizedBox(width: 6),
                IconCircleButton(
                  icon: Icons.create_new_folder_outlined,
                  tooltip: 'Send a folder',
                  size: 34,
                  onPressed: peer.busy ? null : onSendFolder,
                ),
                IconCircleButton(
                  icon: Icons.chat_bubble_outline_rounded,
                  tooltip: 'Send text',
                  size: 34,
                  onPressed: peer.busy ? null : onSendText,
                ),
              ],
            ),
        ],
      ),
    );
  }
}

/// Accent gradient initials avatar with optional busy halo and trusted shield.
class _PeerAvatar extends StatelessWidget {
  const _PeerAvatar({required this.peer});

  final Peer peer;

  static const double _size = 44;
  static const double _ring = 50;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return SizedBox(
      width: _ring + 2,
      height: _ring,
      child: Stack(
        alignment: Alignment.center,
        children: <Widget>[
          if (peer.busy)
            Container(
              width: _ring,
              height: _ring,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                border: Border.all(
                  color: palette.accent.withValues(alpha: 0.45),
                  width: 1.5,
                ),
                boxShadow: <BoxShadow>[
                  BoxShadow(
                    color: palette.accent.withValues(alpha: 0.20),
                    blurRadius: 14,
                    spreadRadius: 2,
                  ),
                ],
              ),
            ),
          Container(
            width: _size,
            height: _size,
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
            ),
            child: Text(
              peer.initials,
              style: TextStyle(
                fontFamily: AppText.family,
                fontFamilyFallback: AppText.fallback,
                fontSize: _size * 0.36,
                fontWeight: FontWeight.w700,
                color: const Color(0xFFFFFFFF),
                height: 1,
                decoration: TextDecoration.none,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Four-bar Wi-Fi style signal meter; unknown signal is not drawn at all.
class _SignalBars extends StatelessWidget {
  const _SignalBars({required this.bars});

  final int bars;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final int active = bars.clamp(0, 4);
    return SizedBox(
      width: 16,
      height: 14,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: <Widget>[
          for (int i = 0; i < 4; i++) ...<Widget>[
            if (i > 0) const SizedBox(width: 1),
            Container(
              width: 3,
              height: 4 + i * 2.5,
              decoration: BoxDecoration(
                color: i < active ? palette.accent : palette.track,
                borderRadius: BorderRadius.circular(1),
              ),
            ),
          ],
        ],
      ),
    );
  }
}
