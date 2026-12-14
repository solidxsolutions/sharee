// One history row inside the History page's glass list.
//
// Port of `HistoryRow` from the old Slint transfers.slint: a direction icon
// disc tinted by success/failure, the title, the
// "From/To <peer> · <size> · <status>" meta line (danger coloured on failure),
// the relative time on the right and the open / reveal / resend buttons driven
// by the can_open / can_resend flags. Hovering highlights the row with a
// custom 120 ms AnimatedContainer wash (no Material InkWell).

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/widgets.dart';

import '../../core/models.dart';
import '../../core/platform.dart';
import '../../core/theme.dart';
import '../../core/visual/controls.dart';

/// A single history entry.
class HistoryRow extends StatefulWidget {
  /// Creates a history row.
  const HistoryRow({super.key, required this.item, this.onOpen, this.onShow, this.onResend});

  /// The history entry to render.
  final HistoryItem item;

  /// Opens the received file ("open" button).
  final VoidCallback? onOpen;

  /// Reveals the received file in Explorer ("folder" button).
  final VoidCallback? onShow;

  /// Re-sends the entry to another device ("send" button).
  final VoidCallback? onResend;

  @override
  State<HistoryRow> createState() => _HistoryRowState();
}

class _HistoryRowState extends State<HistoryRow> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final HistoryItem item = widget.item;
    final Color metaColor = item.ok ? palette.textSecondary : palette.danger;

    return MouseRegion(
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 120),
        curve: Curves.easeOut,
        margin: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 9),
        decoration: BoxDecoration(
          color: _hovered ? palette.track : const Color(0x00000000),
          borderRadius: BorderRadius.circular(AppRadius.s),
        ),
        child: Row(
          children: <Widget>[
            Container(
              width: 28,
              height: 28,
              alignment: Alignment.center,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: item.ok ? palette.track : palette.dangerSoft,
              ),
              child: Icon(
                item.incoming ? CupertinoIcons.arrow_down_to_line : CupertinoIcons.arrow_up_to_line,
                size: 13,
                color: item.ok ? palette.textSecondary : palette.danger,
              ),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    item.title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: AppText.body(context).copyWith(
                      fontSize: 13,
                      fontWeight: FontWeight.w500,
                      color: palette.textPrimary,
                    ),
                  ),
                  const SizedBox(height: 1),
                  Text(
                    _meta(item),
                    maxLines: 3,
                    overflow: TextOverflow.ellipsis,
                    style: AppText.caption(context).copyWith(fontSize: 12, color: metaColor),
                  ),
                  if (isNarrow(context)) Text(item.when, style: AppText.caption(context)),
                ],
              ),
            ),
            if (!isNarrow(context)) ...<Widget>[
              const SizedBox(width: 8),
              Text(
                item.when,
                maxLines: 1,
                style: AppText.caption(context)
                    .copyWith(fontSize: 12, color: palette.textTertiary),
              ),
            ],
            const SizedBox(width: 8),
            Row(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                if (item.canOpen && widget.onOpen != null)
                  IconCircleButton(
                    icon: CupertinoIcons.arrow_up_right_square,
                    tooltip: 'Open',
                    size: 28,
                    onPressed: widget.onOpen,
                  ),
                if (item.canOpen && widget.onShow != null && !onAndroid) ...<Widget>[
                  const SizedBox(width: 2),
                  IconCircleButton(
                    icon: CupertinoIcons.folder,
                    tooltip: 'Show in folder',
                    size: 28,
                    onPressed: widget.onShow,
                  ),
                ],
                if (item.canResend && widget.onResend != null) ...<Widget>[
                  const SizedBox(width: 2),
                  IconCircleButton(
                    icon: CupertinoIcons.paperplane,
                    tooltip: 'Send again',
                    size: 28,
                    onPressed: widget.onResend,
                  ),
                ],
              ],
            ),
          ],
        ),
      ),
    );
  }

  /// `From/To <peer> · <size> · <status>` (same as the Slint UI).
  static String _meta(HistoryItem item) {
    return '${item.incoming ? 'From ' : 'To '}${item.peer}'
        ' · ${item.size}'
        ' · ${item.status}';
  }
}
