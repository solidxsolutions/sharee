// Received-text sheet.
//
// Mirrors the old Slint dialogs.slint › TextDialog: the text arrives in a
// read-only, selectable well with Close / Copy actions. State driven: reads
// `AppState.text`, closes through `AppState.closeText`, copies through
// `AppState.copyToClipboard`.

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show SelectableText;
import 'package:provider/provider.dart';

import '../core/models.dart';
import '../core/state.dart';
import '../core/theme.dart';
import '../core/visual/controls.dart';
import 'dialog_frame.dart';

/// Read-only sheet showing a text message received from a peer.
class TextDialog extends StatelessWidget {
  /// Creates the dialog; it renders nothing when there is no received text.
  const TextDialog({super.key});

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();
    final TextRequest? request = state.text;
    if (request == null) {
      // Defensive: the shell only shows this dialog while `text != null`.
      return const SizedBox.shrink();
    }

    final AppPalette palette = AppPalette.of(context);

    return DialogFrame(
      padding: const EdgeInsets.all(20),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 12,
        children: <Widget>[
          DialogTitle(title: 'Text from ${request.from}'),
          DialogWell(
            padding: const EdgeInsets.all(10),
            child: SizedBox(
              height: 150,
              child: SingleChildScrollView(
                child: SelectableText(
                  request.body,
                  style: AppText.body(context).copyWith(
                    fontSize: 13,
                    color: palette.textPrimary,
                    height: 1.45,
                  ),
                ),
              ),
            ),
          ),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: <Widget>[
              PushButton(
                label: 'Close',
                onPressed: () => context.read<AppState>().closeText(),
              ),
              const SizedBox(width: AppSpace.s),
              PushButton(
                label: 'Copy',
                icon: CupertinoIcons.doc_on_doc,
                kind: PushButtonKind.primary,
                onPressed: () =>
                    context.read<AppState>().copyToClipboard(request.body),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
