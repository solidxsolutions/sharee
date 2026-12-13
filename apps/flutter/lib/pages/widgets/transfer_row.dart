// One transfer row on the Transfers page.
//
// Port of `TransferRow` from the old Slint transfers.slint: a tinted
// direction/status disc, the file title with the detail on the right, the
// "From/To <peer> · <link> · <state> · code <code>" meta line, a progress bar
// coloured by state and the state-dependent action buttons.

import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show Icon, Icons;

import '../../core/models.dart';
import '../../core/platform.dart';
import '../../core/theme.dart';
import '../../core/visual/controls.dart';
import '../../core/visual/glass.dart';

/// A single transfer card in the Transfers list.
class TransferRow extends StatelessWidget {
  /// Creates a transfer row.
  const TransferRow({
    super.key,
    required this.item,
    this.onPause,
    this.onResume,
    this.onOpen,
    this.onCancel,
    this.onDismiss,
  });

  /// The transfer to render.
  final TransferItem item;

  /// Pauses an active transfer ("pause" button).
  final VoidCallback? onPause;

  /// Resumes a paused transfer or retries a failed outgoing one.
  final VoidCallback? onResume;

  /// Opens/reveals a finished incoming transfer.
  final VoidCallback? onOpen;

  /// Cancels an active transfer.
  final VoidCallback? onCancel;

  /// Dismisses a finished/inactive transfer.
  final VoidCallback? onDismiss;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    // Neither running, finished, failed nor paused: cancelled.
    final bool stopped =
        !item.active && !item.done && !item.failed && !item.paused;
    final Color tone = item.failed
        ? palette.danger
        : item.done
        ? palette.success
        : stopped
        ? palette.textSecondary
        : item.paused
        ? palette.warning
        : palette.accent;
    final Color fill = item.failed
        ? palette.dangerSoft
        : item.done
        ? palette.successSoft
        : stopped
        ? palette.track
        : item.paused
        ? palette.warningSoft
        : palette.accentSoft;
    final IconData glyph = item.failed
        ? Icons.warning_amber_rounded
        : item.done
        ? Icons.check_rounded
        : stopped
        ? Icons.block_rounded
        : item.paused
        ? Icons.pause_rounded
        : item.incoming
        ? Icons.download_rounded
        : Icons.upload_rounded;
    final Color progressColor = item.failed
        ? palette.danger
        : item.done
        ? palette.success
        : item.paused
        ? palette.warning
        : palette.accent;

    final List<Widget> actions = <Widget>[
      if (item.active && item.canPause && onPause != null)
        IconCircleButton(
          icon: Icons.pause_rounded,
          tooltip: 'Pause',
          onPressed: onPause,
        ),
      if (item.paused && onResume != null)
        IconCircleButton(
          icon: Icons.play_arrow_rounded,
          tooltip: 'Resume',
          tint: palette.accent,
          onPressed: onResume,
        ),
      if (item.failed && !item.incoming && onResume != null)
        IconCircleButton(
          icon: Icons.refresh_rounded,
          tooltip: 'Try again',
          tint: palette.accent,
          onPressed: onResume,
        ),
      if (item.done && item.incoming && onOpen != null)
        IconCircleButton(
          icon: onAndroid ? Icons.open_in_new_rounded : Icons.folder_open_rounded,
          tooltip: onAndroid ? 'Open' : 'Show in folder',
          tint: palette.accent,
          onPressed: onOpen,
        ),
      if (item.active && onCancel != null)
        IconCircleButton(
          icon: Icons.close_rounded,
          tooltip: 'Cancel',
          tint: palette.danger,
          onPressed: onCancel,
        ),
      if (!item.active && onDismiss != null)
        IconCircleButton(
          icon: Icons.close_rounded,
          tooltip: 'Dismiss',
          onPressed: onDismiss,
        ),
    ];

    // Only running and paused transfers show a progress bar.
    final bool bar = item.active || item.paused;
    return SizedBox(
      height: MediaQuery.textScalerOf(context).scale(
        (bar ? 88 : 68) + (isNarrow(context) && item.detail.isNotEmpty ? 18 : 0),
      ),
      child: GlassCard(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
        child: Row(
          children: <Widget>[
            Container(
              width: 36,
              height: 36,
              alignment: Alignment.center,
              decoration: BoxDecoration(shape: BoxShape.circle, color: fill),
              child: Icon(glyph, size: 16, color: tone),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  Row(
                    children: <Widget>[
                      Expanded(
                        child: Text(
                          item.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: AppText.body(context).copyWith(
                            fontSize: 13,
                            fontWeight: FontWeight.w600,
                            color: palette.textPrimary,
                          ),
                        ),
                      ),
                      if (item.detail.isNotEmpty && !isNarrow(context)) ...<Widget>[
                        const SizedBox(width: 8),
                        Text(
                          item.detail,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          textAlign: TextAlign.right,
                          style: AppText.secondary(context).copyWith(
                            fontSize: 12,
                            color: palette.textSecondary,
                          ),
                        ),
                      ],
                    ],
                  ),
                  const SizedBox(height: 3),
                  Text(
                    _meta(item),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: AppText.secondary(context).copyWith(
                      fontSize: 12,
                      color: item.failed
                          ? palette.danger
                          : palette.textSecondary,
                    ),
                  ),
                  if (item.detail.isNotEmpty && isNarrow(context))
                    Text(
                      item.detail,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: AppText.secondary(context).copyWith(fontSize: 12),
                    ),
                  if (bar) const SizedBox(height: 8),
                  if (bar) AppProgressBar(
                    value: item.progress,
                    indeterminate: item.indeterminate,
                    color: progressColor,
                    height: 5,
                  ),
                ],
              ),
            ),
            if (actions.isNotEmpty) ...<Widget>[
              const SizedBox(width: 10),
              Row(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  for (int i = 0; i < actions.length; i++) ...<Widget>[
                    if (i > 0) const SizedBox(width: 2),
                    actions[i],
                  ],
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }

  /// `From/To <peer> · <link> · <state> · code <code>` (same as the Slint UI).
  static String _meta(TransferItem item) {
    final StringBuffer buffer = StringBuffer(item.incoming ? 'From ' : 'To ')
      ..write(item.peer);
    if (item.link.isNotEmpty) {
      buffer.write('  ·  ');
      buffer.write(item.link);
    }
    buffer.write('  ·  ');
    buffer.write(item.state);
    if (item.code.isNotEmpty) {
      buffer.write('  ·  code ');
      buffer.write(item.code);
    }
    return buffer.toString();
  }
}
