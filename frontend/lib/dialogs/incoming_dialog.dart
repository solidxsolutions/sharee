// Incoming transfer request sheet.
//
// Mirrors the old Slint dialogs.slint › IncomingDialog: avatar, peer line,
// big title, detail, the list of incoming file names, an optional text message,
// a trusted badge or the large verification code with its checkboxes, and the
// full-width Decline / Accept row.
//
// The dialog is state driven (no constructor arguments): it reads
// `AppState.incoming` and answers through `AppState.respondIncoming`.

import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show Colors;
import 'package:provider/provider.dart';

import '../core/models.dart';
import '../core/state.dart';
import '../core/theme.dart';
import '../core/visual/controls.dart';
import 'dialog_frame.dart';

/// Accept / decline sheet for a pending incoming transfer.
class IncomingDialog extends StatefulWidget {
  /// Creates the dialog; it renders nothing when there is no pending request.
  const IncomingDialog({super.key});

  @override
  State<IncomingDialog> createState() => _IncomingDialogState();
}

class _IncomingDialogState extends State<IncomingDialog> {
  /// "Always accept from this device" checkbox.
  bool _trust = false;

  /// "The same code is shown on the sending PC" checkbox.
  bool _codeOk = false;

  void _respond({required bool accept}) {
    final AppState state = context.read<AppState>();
    if (state.incoming == null) {
      return;
    }
    final bool trust = accept && _trust;
    // Reset the sheet-local choices before the state removes the dialog.
    if (mounted) {
      setState(() {
        _trust = false;
        _codeOk = false;
      });
    }
    unawaited(state.respondIncoming(accept: accept, trust: trust));
  }

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();
    final IncomingRequest? request = state.incoming;
    if (request == null) {
      // Defensive: the shell only shows this dialog while `incoming != null`.
      return const SizedBox.shrink();
    }

    final AppPalette palette = AppPalette.of(context);
    final bool canAccept =
        request.trusted || !request.needCode || _codeOk;

    return DialogFrame(
      padding: const EdgeInsets.all(22),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 12,
        children: <Widget>[
          Center(child: DialogAvatar(initials: request.initials, size: 64)),
          Text(
            '${request.peer} wants to send you',
            textAlign: TextAlign.center,
            style: AppText.secondary(context).copyWith(
              fontSize: 12,
              color: palette.textSecondary,
              height: 1.35,
            ),
          ),
          Text(
            request.title,
            textAlign: TextAlign.center,
            style: AppText.display(context, size: 18).copyWith(height: 1.25),
          ),
          if (request.detail.isNotEmpty)
            Text(
              request.detail,
              textAlign: TextAlign.center,
              style: AppText.caption(context).copyWith(
                fontSize: 11,
                color: palette.textSecondary,
                height: 1.35,
              ),
            ),
          if (request.names.isNotEmpty)
            DialogWell(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
              child: Text(
                request.names,
                style: AppText.caption(context).copyWith(
                  fontSize: 11,
                  color: palette.textPrimary,
                  height: 1.4,
                ),
              ),
            ),
          if (request.text.isNotEmpty)
            DialogWell(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 9),
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxHeight: 130),
                child: SingleChildScrollView(
                  child: Text(
                    request.text,
                    style: AppText.body(context).copyWith(
                      fontSize: 12,
                      color: palette.textPrimary,
                    ),
                  ),
                ),
              ),
            ),
          if (request.trusted)
            _TrustedBadge()
          else
            _VerificationSection(
              code: request.code,
              needCode: request.needCode,
              codeOk: _codeOk,
              trust: _trust,
              onCodeOkChanged: (bool value) => setState(() => _codeOk = value),
              onTrustChanged: (bool value) => setState(() => _trust = value),
            ),
          Row(
            children: <Widget>[
              Expanded(
                child: PushButton(
                  label: 'Decline',
                  onPressed: () => _respond(accept: false),
                ),
              ),
              const SizedBox(width: AppSpace.s),
              Expanded(
                child: PushButton(
                  label: 'Accept',
                  kind: PushButtonKind.primary,
                  onPressed: canAccept ? () => _respond(accept: true) : null,
                ),
              ),
            ],
          ),
          if (request.queue.isNotEmpty)
            Text(
              request.queue,
              textAlign: TextAlign.center,
              style: AppText.caption(context).copyWith(
                fontSize: 10,
                color: palette.textSecondary,
              ),
            ),
        ],
      ),
    );
  }
}

/// Green "Trusted device" line shown instead of the verification code.
class _TrustedBadge extends StatelessWidget {
  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Row(
      mainAxisAlignment: MainAxisAlignment.center,
      children: <Widget>[
        Icon(CupertinoIcons.shield, size: 13, color: palette.success),
        const SizedBox(width: 6),
        Text(
          'Trusted device',
          style: AppText.body(context).copyWith(
            fontSize: 12,
            fontWeight: FontWeight.w600,
            color: palette.success,
            height: 1.1,
          ),
        ),
      ],
    );
  }
}

/// Verification code block: heading, the large spaced code and the checkboxes.
class _VerificationSection extends StatelessWidget {
  const _VerificationSection({
    required this.code,
    required this.needCode,
    required this.codeOk,
    required this.trust,
    required this.onCodeOkChanged,
    required this.onTrustChanged,
  });

  final String code;
  final bool needCode;
  final bool codeOk;
  final bool trust;
  final ValueChanged<bool> onCodeOkChanged;
  final ValueChanged<bool> onTrustChanged;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 4,
      children: <Widget>[
        Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: <Widget>[
            Icon(CupertinoIcons.shield, size: 11, color: palette.textSecondary),
            const SizedBox(width: 6),
            Text(
              'Verification code',
              style: AppText.caption(context).copyWith(
                fontSize: 11,
                color: palette.textSecondary,
              ),
            ),
          ],
        ),
        Text(
          code,
          textAlign: TextAlign.center,
          style: AppText.display(context, size: 23, weight: FontWeight.w600)
              .copyWith(letterSpacing: 4),
        ),
        const SizedBox(height: 6),
        if (needCode)
          _CheckRow(
            label: 'The same code is shown on the sending device',
            value: codeOk,
            onChanged: onCodeOkChanged,
          ),
        _CheckRow(
          label: 'Always accept from this device',
          value: trust,
          onChanged: onTrustChanged,
        ),
      ],
    );
  }
}

/// A custom glass checkbox row (the visual system does not use Material ones).
class _CheckRow extends StatefulWidget {
  const _CheckRow({
    required this.label,
    required this.value,
    required this.onChanged,
  });

  final String label;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  State<_CheckRow> createState() => _CheckRowState();
}

class _CheckRowState extends State<_CheckRow> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final Color border = widget.value
        ? palette.accent
        : _hovered
            ? palette.textSecondary
            : palette.textTertiary;

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => widget.onChanged(!widget.value),
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 2),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: <Widget>[
              AnimatedContainer(
                duration: const Duration(milliseconds: 120),
                curve: Curves.easeOutCubic,
                width: 16,
                height: 16,
                decoration: BoxDecoration(
                  color: widget.value ? palette.accent : Colors.transparent,
                  borderRadius: BorderRadius.circular(4.5),
                  border: Border.all(color: border, width: 1.5),
                ),
                child: widget.value
                    ? const Icon(CupertinoIcons.checkmark, size: 11, color: Colors.white)
                    : null,
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  widget.label,
                  style: AppText.body(context).copyWith(
                    fontSize: 12,
                    color: palette.textPrimary,
                    height: 1.3,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
