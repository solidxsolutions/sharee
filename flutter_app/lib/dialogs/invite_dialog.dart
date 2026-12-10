// Wi-Fi Direct invitation sheet.
//
// When a peer is not reachable over the local network the engine asks to set up
// a direct Wi-Fi link. Mirrors the old Slint dialogs.slint › InviteDialog:
// state driven (reads `AppState.invite`), answered through
// `AppState.respondInvite`.

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../core/models.dart';
import '../core/state.dart';
import '../core/theme.dart';
import '../core/visual/controls.dart';
import 'dialog_frame.dart';

/// Accept / decline sheet for a Wi-Fi Direct invitation.
class InviteDialog extends StatelessWidget {
  /// Creates the dialog; it renders nothing when there is no pending invite.
  const InviteDialog({super.key});

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();
    final InviteRequest? invite = state.invite;
    if (invite == null) {
      // Defensive: the shell only shows this dialog while `invite != null`.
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
          DialogTitle(title: '${invite.peer} wants to send you files'),
          Text(
            'You\'re not on the same network, so the files come over a direct '
            'Wi-Fi link. This device leaves its current Wi-Fi during the transfer '
            'and reconnects automatically afterwards. Accepting also accepts '
            'the files — there is no second question.',
            style: AppText.caption(context).copyWith(
              fontSize: 11,
              color: palette.textSecondary,
              height: 1.45,
            ),
          ),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: <Widget>[
              PushButton(
                label: 'Not now',
                onPressed: () =>
                    unawaited(context.read<AppState>().respondInvite(false)),
              ),
              const SizedBox(width: AppSpace.s),
              PushButton(
                label: 'Accept',
                kind: PushButtonKind.primary,
                onPressed: () =>
                    unawaited(context.read<AppState>().respondInvite(true)),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
