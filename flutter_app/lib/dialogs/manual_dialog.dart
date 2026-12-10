// Manual "add a device by address" sheet, opened by the shell from Nearby.
//
// Mirrors the old Slint dialogs.slint › ManualDialog: title, the address
// hint copy, a single-line address field (placeholder 192.168.1.20) and
// Cancel / Add. [onSubmit] receives the trimmed address; the shell adds it and
// closes the dialog. A backdrop click or Escape cancels.

import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show InputBorder, InputDecoration, TextField;

import '../core/theme.dart';
import '../core/visual/controls.dart';
import 'dialog_frame.dart';

/// Dialog for adding a peer by IP address (or `ip:port`).
class ManualDialog extends StatefulWidget {
  /// Creates the dialog.
  const ManualDialog({
    super.key,
    required this.onSubmit,
    required this.onCancel,
  });

  /// Called with the trimmed address when the user presses Add (or Enter).
  final ValueChanged<String> onSubmit;

  /// Called when the user cancels (Cancel button, Escape or backdrop click).
  final VoidCallback onCancel;

  @override
  State<ManualDialog> createState() => _ManualDialogState();
}

class _ManualDialogState extends State<ManualDialog> {
  late final TextEditingController _controller = TextEditingController();
  late final FocusNode _focusNode = FocusNode();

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

  bool get _canAdd => _controller.text.trim().isNotEmpty;

  void _submit() {
    final String address = _controller.text.trim();
    if (address.isEmpty) {
      return;
    }
    widget.onSubmit(address);
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);

    return DialogFrame(
      onDismiss: widget.onCancel,
      autofocus: false,
      padding: const EdgeInsets.all(20),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 12,
        children: <Widget>[
          const DialogTitle(title: 'Add a device by address'),
          Text(
            "Enter the other PC's IP address (Settings › General on that PC), "
            'e.g. 192.168.1.20 or 192.168.1.20:47800.',
            style: AppText.caption(context).copyWith(
              fontSize: 11,
              color: palette.textSecondary,
              height: 1.4,
            ),
          ),
          DialogWell(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 9),
            focused: _focusNode.hasFocus,
            child: TextField(
              controller: _controller,
              focusNode: _focusNode,
              autofocus: true,
              maxLines: 1,
              cursorColor: palette.accent,
              style: AppText.body(context).copyWith(
                fontSize: 13,
                color: palette.textPrimary,
              ),
              decoration: InputDecoration(
                isDense: true,
                border: InputBorder.none,
                contentPadding: EdgeInsets.zero,
                hintText: '192.168.1.20',
                hintStyle: AppText.body(context).copyWith(
                  fontSize: 13,
                  color: palette.textTertiary,
                ),
              ),
              onChanged: (String value) => setState(() {}),
              onSubmitted: (String value) => _submit(),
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
                label: 'Add',
                kind: PushButtonKind.primary,
                onPressed: _canAdd ? _submit : null,
              ),
            ],
          ),
        ],
      ),
    );
  }
}
