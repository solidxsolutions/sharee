// "Are you sure?" sheet for actions that can't be undone.

import 'package:flutter/widgets.dart';

import '../core/theme.dart';
import '../core/visual/controls.dart';
import 'dialog_frame.dart';

class ConfirmRequest {
  const ConfirmRequest({
    required this.title,
    required this.message,
    required this.action,
    required this.onConfirm,
  });

  final String title;
  final String message;

  /// Label of the button that goes ahead.
  final String action;
  final VoidCallback onConfirm;
}

class ConfirmDialog extends StatelessWidget {
  const ConfirmDialog({super.key, required this.request, required this.onClose});

  final ConfirmRequest request;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    return DialogFrame(
      onDismiss: onClose,
      maxWidth: 400,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          DialogTitle(title: request.title),
          const SizedBox(height: AppSpace.s),
          Text(
            request.message,
            style: AppText.secondary(context).copyWith(fontSize: 13),
          ),
          const SizedBox(height: 20),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: <Widget>[
              PushButton(label: 'Cancel', onPressed: onClose),
              const SizedBox(width: AppSpace.s),
              PushButton(
                label: request.action,
                kind: PushButtonKind.danger,
                onPressed: () {
                  onClose();
                  request.onConfirm();
                },
              ),
            ],
          ),
        ],
      ),
    );
  }
}
