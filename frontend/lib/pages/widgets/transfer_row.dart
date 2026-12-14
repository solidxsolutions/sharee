// One transfer row on the Transfers page.
//
// File and peer information sits beside the actions. Progress and verification
// details use the full width so they stay readable on phones.

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/widgets.dart';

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
    final bool stopped = !item.active && !item.done && !item.failed && !item.paused;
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
        ? CupertinoIcons.exclamationmark_triangle
        : item.done
        ? CupertinoIcons.checkmark
        : stopped
        ? CupertinoIcons.nosign
        : item.paused
        ? CupertinoIcons.pause_fill
        : item.incoming
        ? CupertinoIcons.arrow_down_to_line
        : CupertinoIcons.arrow_up_to_line;
    final Color progressColor = item.failed
        ? palette.danger
        : item.done
        ? palette.success
        : item.paused
        ? palette.warning
        : palette.accent;

    final List<Widget> actions = <Widget>[
      if (item.active && item.canPause && onPause != null)
        IconCircleButton(icon: CupertinoIcons.pause_fill, tooltip: 'Pause', onPressed: onPause),
      if (item.paused && onResume != null)
        IconCircleButton(
          icon: CupertinoIcons.play_fill,
          tooltip: 'Resume',
          tint: palette.accent,
          onPressed: onResume,
        ),
      if (item.failed && !item.incoming && onResume != null)
        IconCircleButton(
          icon: CupertinoIcons.arrow_clockwise,
          tooltip: 'Try again',
          tint: palette.accent,
          onPressed: onResume,
        ),
      if (item.done && item.incoming && onOpen != null)
        IconCircleButton(
          icon: onAndroid ? CupertinoIcons.arrow_up_right_square : CupertinoIcons.folder,
          tooltip: onAndroid ? 'Open' : 'Show in folder',
          tint: palette.accent,
          onPressed: onOpen,
        ),
      if (item.active && onCancel != null)
        IconCircleButton(
          icon: CupertinoIcons.xmark,
          tooltip: 'Cancel',
          tint: palette.danger,
          onPressed: onCancel,
        ),
      if (!item.active && onDismiss != null)
        IconCircleButton(icon: CupertinoIcons.xmark, tooltip: 'Dismiss', onPressed: onDismiss),
    ];

    // Only running and paused transfers show a progress bar.
    final bool bar = item.active || item.paused;
    return GlassCard(
      padding: const EdgeInsets.all(14),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Row(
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
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    Text(
                      item.title,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: AppText.body(context).copyWith(fontWeight: FontWeight.w600),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      '${item.incoming ? 'From' : 'To'} ${item.peer}'
                      '${item.link.isEmpty ? '' : ' · ${item.link}'}',
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: AppText.secondary(context),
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
          if (item.code.isNotEmpty) ...<Widget>[
            const SizedBox(height: 8),
            Text(
              'Verification code  ${item.code}',
              style: AppText.body(context)
                  .copyWith(color: palette.accentText, fontWeight: FontWeight.w600),
            ),
          ],
          if (bar) ...<Widget>[
            const SizedBox(height: 12),
            AppProgressBar(
              value: item.progress,
              indeterminate: item.indeterminate,
              color: progressColor,
              height: 5,
            ),
          ],
          const SizedBox(height: 9),
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            spacing: 12,
            runSpacing: 4,
            children: <Widget>[
              Text(
                item.state,
                style: AppText.secondary(context).copyWith(
                  color: item.active ? palette.accentText : tone,
                  fontWeight: FontWeight.w600,
                ),
              ),
              if (item.detail.isNotEmpty) Text(item.detail, style: AppText.secondary(context)),
            ],
          ),
        ],
      ),
    );
  }
}
