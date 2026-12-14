// Shared frame for every Sharee dialog.
//
// A dialog is a full-screen dimming scrim with a centred Liquid-Glass sheet.
// The sheet fades in, stays within a comfortable reading width and scrolls when
// the window is too short.
//
// Two flavours:
//  * *form* dialogs (`ComposeDialog`, `ManualDialog`) pass [onDismiss], so a
//    click on the scrim and the Escape key cancel them — this mirrors the
//    shell's `onCancel` callbacks.
//  * *state driven* dialogs (`IncomingDialog`, `TextDialog`, `InviteDialog`)
//    pass no [onDismiss]: clicking outside must not decline a request or close
//    a message, only the explicit buttons do that.
//
// The file also holds the small building blocks shared by the sheets:
// [DialogTitle], [DialogWell] and [DialogAvatar].

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show Colors;

import '../core/platform.dart';
import '../core/theme.dart';
import '../core/visual/glass.dart';

/// Default maximum width of a dialog sheet.
const double kDialogMaxWidth = 460;

/// Dimming scrim + centred glass sheet.
///
/// ```dart
/// DialogFrame(
///   onDismiss: onCancel,
///   child: Column(
///     mainAxisSize: MainAxisSize.min,
///     crossAxisAlignment: CrossAxisAlignment.stretch,
///     children: <Widget>[DialogTitle(title: 'Send text'), ...],
///   ),
/// )
/// ```
class DialogFrame extends StatelessWidget {
  /// Creates a dialog frame around [child].
  const DialogFrame({
    super.key,
    required this.child,
    this.onDismiss,
    this.maxWidth = kDialogMaxWidth,
    this.padding = const EdgeInsets.all(22),
    this.autofocus = true,
  });

  /// Sheet content. Typically a [Column] with `crossAxisAlignment.stretch`.
  final Widget child;

  /// Called when the user clicks the backdrop or presses Escape.
  ///
  /// Leave null for state-driven dialogs: the user must answer with a button.
  final VoidCallback? onDismiss;

  /// Maximum sheet width; the sheet shrinks on smaller windows.
  final double maxWidth;

  /// Inner padding of the glass sheet.
  final EdgeInsets padding;

  /// Whether the frame grabs keyboard focus when it appears.
  ///
  /// Set to false for sheets that contain an autofocusing text field, so the
  /// field (not the frame) receives focus.
  final bool autofocus;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final Color scrim = const Color(0xFF0B1220).withValues(
      alpha: palette.isDark ? 0.62 : 0.34,
    );

    final VoidCallback? dismiss = onDismiss;

    final Widget sheet = TweenAnimationBuilder<double>(
      tween: Tween<double>(begin: 0.0, end: 1.0),
      duration: const Duration(milliseconds: 160),
      curve: Curves.easeOutCubic,
      builder: (BuildContext context, double t, Widget? child) {
        return Opacity(opacity: t.clamp(0.0, 1.0), child: child);
      },
      child: GlassPanel(
        radius: AppRadius.l,
        blur: 22,
        strong: true,
        padding: padding,
        child: child,
      ),
    );

    Widget result = Stack(
      fit: StackFit.expand,
      children: <Widget>[
        // Barrier: always absorbs pointer events (opaque behaviour), and only
        // cancels the dialog when the caller allows it.
        GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: dismiss,
          child: ColoredBox(color: scrim),
        ),
        Center(
          child: Padding(
            padding: EdgeInsets.all(pageInset(context)),
            child: SingleChildScrollView(
              child: ConstrainedBox(
                constraints: BoxConstraints(maxWidth: maxWidth),
                child: sheet,
              ),
            ),
          ),
        ),
      ],
    );

    if (autofocus) {
      // Keep keyboard focus inside the dialog (Enter/Space activate the first
      // focusable control instead of whatever page sits behind the scrim).
      result = FocusScope(autofocus: true, child: result);
    }

    if (dismiss != null) {
      result = CallbackShortcuts(
        bindings: <ShortcutActivator, VoidCallback>{
          const SingleActivator(LogicalKeyboardKey.escape): dismiss,
        },
        child: result,
      );
    }

    return result;
  }
}

/// A dialog heading: 15 px semibold title with an optional trailing widget.
class DialogTitle extends StatelessWidget {
  /// Creates a dialog title.
  const DialogTitle({super.key, required this.title, this.trailing});

  /// Heading text.
  final String title;

  /// Optional widget pinned to the end of the title row.
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final Widget text = Text(
      title,
      maxLines: 2,
      overflow: TextOverflow.ellipsis,
      style: AppText.title(context).copyWith(
        fontSize: 15,
        fontWeight: FontWeight.w600,
        color: palette.textPrimary,
      ),
    );
    final Widget? trail = trailing;
    if (trail == null) {
      return text;
    }
    return Row(
      children: <Widget>[
        Expanded(child: text),
        const SizedBox(width: AppSpace.s),
        trail,
      ],
    );
  }
}

/// A recessed glass "well" for selectable text, file lists and text fields.
class DialogWell extends StatelessWidget {
  /// Creates a well around [child].
  const DialogWell({
    super.key,
    required this.child,
    this.padding = const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
    this.focused = false,
  });

  /// Well content.
  final Widget child;

  /// Inner padding.
  final EdgeInsets padding;

  /// Highlights the hairline rim with the accent colour (text field focus).
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Container(
      width: double.infinity,
      padding: padding,
      decoration: BoxDecoration(
        color: palette.track,
        borderRadius: BorderRadius.circular(AppRadius.s),
        border: Border.all(
          color: focused
              ? palette.accent.withValues(alpha: 0.65)
              : palette.cardBorder,
        ),
      ),
      child: child,
    );
  }
}

/// Round gradient avatar used at the top of the incoming-request sheet.
class DialogAvatar extends StatelessWidget {
  /// Creates an avatar showing [initials].
  const DialogAvatar({super.key, required this.initials, this.size = 64});

  /// One or two letters derived from the peer name.
  final String initials;

  /// Diameter in logical pixels.
  final double size;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[
            Color.lerp(palette.accent, Colors.white, 0.18)!,
            palette.accent,
          ],
        ),
        boxShadow: <BoxShadow>[
          BoxShadow(
            color: palette.accent.withValues(alpha: 0.32),
            blurRadius: 18,
            spreadRadius: -2,
            offset: const Offset(0, 6),
          ),
        ],
      ),
      child: Text(
        initials,
        style: TextStyle(
          fontFamily: AppText.displayFamily,
          fontFamilyFallback: AppText.fallback,
          fontSize: size * 0.34,
          fontWeight: FontWeight.w600,
          height: 1,
          color: Colors.white,
          decoration: TextDecoration.none,
        ),
      ),
    );
  }
}
