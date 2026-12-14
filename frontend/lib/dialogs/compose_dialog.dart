// Compose-text sheet, opened by the shell for a specific peer.
//
// Mirrors the old Slint dialogs.slint › ComposeDialog: title
// "Send text to <peer>", the encrypted-delivery hint, a multiline editor and
// Cancel / Send. The shell owns visibility: [onSubmit] sends and closes,
// [onCancel] discards. A backdrop click or Escape cancels.

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show InputBorder, InputDecoration, TextField;

import '../core/theme.dart';
import '../core/visual/controls.dart';
import 'dialog_frame.dart';

/// Composer for sending a text message to one device.
class ComposeDialog extends StatefulWidget {
  /// Creates the composer.
  const ComposeDialog({
    super.key,
    required this.peerId,
    required this.peerName,
    required this.onSubmit,
    required this.onCancel,
  });

  /// Engine id of the target peer (used by the shell when sending).
  final String peerId;

  /// Display name of the target peer, used in the title.
  final String peerName;

  /// Called with the trimmed message when the user presses Send.
  final ValueChanged<String> onSubmit;

  /// Called when the user cancels (Cancel button, Escape or backdrop click).
  final VoidCallback onCancel;

  @override
  State<ComposeDialog> createState() => _ComposeDialogState();
}

class _ComposeDialogState extends State<ComposeDialog> {
  late final TextEditingController _controller = TextEditingController();
  late final FocusNode _focusNode = FocusNode();
  String _text = '';

  @override
  void initState() {
    super.initState();
    _focusNode.addListener(_onFocusChanged);
  }

  @override
  void dispose() {
    _focusNode.removeListener(_onFocusChanged);
    _controller.dispose();
    _focusNode.dispose();
    super.dispose();
  }

  void _onFocusChanged() {
    if (mounted) {
      setState(() {});
    }
  }

  void _submit() {
    final String text = _controller.text.trim();
    if (text.isEmpty) {
      return;
    }
    widget.onSubmit(text);
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final bool canSend = _text.trim().isNotEmpty;

    return DialogFrame(
      onDismiss: widget.onCancel,
      autofocus: false,
      padding: const EdgeInsets.all(20),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 12,
        children: <Widget>[
          DialogTitle(title: 'Send text to ${widget.peerName}'),
          Text(
            'Links, notes, passwords… it arrives encrypted.',
            style: AppText.caption(context).copyWith(
              fontSize: 11,
              color: palette.textSecondary,
              height: 1.35,
            ),
          ),
          DialogWell(
            padding: const EdgeInsets.all(10),
            focused: _focusNode.hasFocus,
            child: SizedBox(
              height: 150,
              child: TextField(
                controller: _controller,
                focusNode: _focusNode,
                autofocus: true,
                expands: true,
                minLines: null,
                maxLines: null,
                textAlignVertical: TextAlignVertical.top,
                cursorColor: palette.accent,
                style: AppText.body(context).copyWith(
                  fontSize: 13,
                  color: palette.textPrimary,
                  height: 1.4,
                ),
                decoration: const InputDecoration(
                  isDense: true,
                  border: InputBorder.none,
                  contentPadding: EdgeInsets.zero,
                ),
                onChanged: (String value) => setState(() => _text = value),
              ),
            ),
          ),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: <Widget>[
              PushButton(
                label: 'Cancel',
                onPressed: widget.onCancel,
              ),
              const SizedBox(width: AppSpace.s),
              PushButton(
                label: 'Send',
                icon: CupertinoIcons.paperplane,
                kind: PushButtonKind.primary,
                onPressed: canSend ? _submit : null,
              ),
            ],
          ),
        ],
      ),
    );
  }
}
