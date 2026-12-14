// Custom controls for the Sharee Liquid Glass UI.
//
// Nothing here is a stock Material widget: every control is painted from the
// palette in `lib/core/theme.dart` and animated with explicit
// AnimationControllers (120 ms hover / 90 ms press, ease-out — "nothing
// bounces"). All interactive controls are focusable, respond to Enter/Space and
// show a focus tint, so the app is usable from the keyboard as well as the
// mouse.
//
// Sections:
//   * Pressable         – shared hover/press/focus state machine
//   * PageHeader        – page title + subtitle + trailing actions
//   * PushButton        – primary / secondary / danger / ghost buttons
//   * IconCircleButton  – circular ghost icon button with tooltip
//   * TagPill           – small glass capability tag
//   * AppProgressBar    – thin gradient progress bar (+ indeterminate shimmer)
//   * AppToggle         – custom animated switch
//   * AppDropdown       – custom glass combo box
//   * SectionLabel      – small letter-spaced group heading

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show Tooltip;

import '../platform.dart';
import '../theme.dart';
import 'glass.dart';
import 'window_chrome.dart';

// ---------------------------------------------------------------------------
// Shared interaction state machine
// ---------------------------------------------------------------------------

/// Snapshot of a control's interaction state handed to builders.
class InteractionState {
  const InteractionState({
    required this.hover,
    required this.pressed,
    required this.focused,
  });

  /// Hover amount, 0..1 (eased).
  final double hover;

  /// Press amount, 0..1 (eased).
  final double pressed;

  /// Whether the control currently shows a keyboard focus highlight.
  final bool focused;
}

/// Numbers used by the controls; one place keeps hover/press timing coherent.
class _Motion {
  const _Motion._();

  static const Duration hover = Duration(milliseconds: 120);
  static const Duration press = Duration(milliseconds: 90);
  static const Curve ease = Curves.easeOut;
}

/// Invisible wrapper adding hover/press/focus animations and keyboard
/// activation (Enter / Space) to any custom-painted control.
class Pressable extends StatefulWidget {
  const Pressable({
    super.key,
    required this.builder,
    this.onTap,
    this.enabled = true,
    this.semanticLabel,
    this.semanticButton = false,
    this.semanticToggled,
  });

  final Widget Function(BuildContext context, InteractionState state) builder;
  final VoidCallback? onTap;
  final bool enabled;

  /// Optional accessibility label; when null no wrapping Semantics node is
  /// emitted unless [semanticButton]/[semanticToggled] require one.
  final String? semanticLabel;
  final bool semanticButton;
  final bool? semanticToggled;

  @override
  State<Pressable> createState() => _PressableState();
}

class _PressableState extends State<Pressable> with TickerProviderStateMixin {
  late final AnimationController _hover = AnimationController(
    vsync: this,
    duration: _Motion.hover,
  );
  late final AnimationController _press = AnimationController(
    vsync: this,
    duration: _Motion.press,
  );
  bool _focused = false;

  bool get _enabled => widget.enabled && widget.onTap != null;

  @override
  void dispose() {
    _hover.dispose();
    _press.dispose();
    super.dispose();
  }

  void _activate() => widget.onTap?.call();

  @override
  Widget build(BuildContext context) {
    Widget content = FocusableActionDetector(
      enabled: _enabled,
      includeFocusSemantics: true,
      mouseCursor: _enabled ? SystemMouseCursors.click : MouseCursor.defer,
      onShowHoverHighlight: (bool value) {
        if (value) {
          _hover.forward();
        } else {
          _hover.reverse();
        }
      },
      onShowFocusHighlight: (bool value) {
        if (_focused != value) {
          setState(() => _focused = value);
        }
      },
      shortcuts: const <ShortcutActivator, Intent>{
        SingleActivator(LogicalKeyboardKey.enter): ActivateIntent(),
        SingleActivator(LogicalKeyboardKey.space): ActivateIntent(),
      },
      actions: <Type, Action<Intent>>{
        ActivateIntent: CallbackAction<ActivateIntent>(
          onInvoke: (ActivateIntent intent) {
            _activate();
            return null;
          },
        ),
      },
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTapDown: _enabled ? (TapDownDetails _) => _press.forward() : null,
        onTapUp: _enabled ? (TapUpDetails _) => _press.reverse() : null,
        onTapCancel: _enabled ? () => _press.reverse() : null,
        onTap: _enabled ? widget.onTap : null,
        child: AnimatedBuilder(
          animation: Listenable.merge(<Listenable>[_hover, _press]),
          builder: (BuildContext context, Widget? _) {
            return widget.builder(
              context,
              InteractionState(
                hover: _Motion.ease.transform(_hover.value),
                pressed: _Motion.ease.transform(_press.value),
                focused: _focused,
              ),
            );
          },
        ),
      ),
    );

    if (widget.semanticLabel != null ||
        widget.semanticButton ||
        widget.semanticToggled != null) {
      content = Semantics(
        label: widget.semanticLabel,
        button: widget.semanticButton ? true : null,
        toggled: widget.semanticToggled,
        enabled: _enabled,
        onTap: _enabled ? _activate : null,
        child: content,
      );
    }
    return content;
  }
}

/// Mixes [base] towards white by [amount] (0..1).
Color _lift(Color base, double amount) =>
    Color.lerp(base, const Color(0xFFFFFFFF), amount.clamp(0.0, 1.0))!;

/// Mixes [base] towards black by [amount] (0..1).
Color _sink(Color base, double amount) =>
    Color.lerp(base, const Color(0xFF000000), amount.clamp(0.0, 1.0))!;

// ---------------------------------------------------------------------------
// PageHeader
// ---------------------------------------------------------------------------

/// Page title block: a 26–28 px display title, an optional secondary subtitle
/// and an optional row of trailing actions.
///
/// ```dart
/// PageHeader(
///   title: 'Nearby',
///   subtitle: '3 devices nearby — click one to send files',
///   actions: <Widget>[
///     PushButton(label: 'Add by IP', icon: CupertinoIcons.plus, onPressed: addManual),
///     PushButton(label: 'Choose files', icon: CupertinoIcons.arrow_up_doc,
///         kind: PushButtonKind.primary, onPressed: pickFiles),
///   ],
/// )
/// ```
class PageHeader extends StatelessWidget {
  /// Creates a page header.
  const PageHeader({
    super.key,
    required this.title,
    this.subtitle,
    this.actions = const <Widget>[],
  });

  /// Big display title.
  final String title;

  /// Optional supporting line.
  final String? subtitle;

  /// Optional trailing action widgets, laid out in a row.
  final List<Widget> actions;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final String? sub = subtitle;
    final Widget titleBlock = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Text(
          title,
          style: AppText.display(context, size: 27)
              .copyWith(color: palette.textPrimary),
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
        ),
        if (sub != null && sub.isNotEmpty) ...<Widget>[
          const SizedBox(height: 3),
          Text(
            sub,
            style: AppText.secondary(context)
                .copyWith(fontSize: 13, color: palette.textSecondary),
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
          ),
        ],
      ],
    );

    if (actions.isEmpty) {
      return WindowDragArea(child: titleBlock);
    }

    return WindowDragArea(
      child: LayoutBuilder(
        builder: (BuildContext context, BoxConstraints constraints) {
          final double scale = MediaQuery.textScalerOf(context).scale(13) / 13;
          final double inlineWidth = actions.length == 1 ? 300 : 510;
          final bool stack = constraints.maxWidth < inlineWidth * scale;
          final Widget buttons = Wrap(
            spacing: AppSpace.s,
            runSpacing: AppSpace.s,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: actions,
          );
          if (stack) {
            return Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                titleBlock,
                const SizedBox(height: AppSpace.m),
                buttons,
              ],
            );
          }
          return Row(
            children: <Widget>[
              Expanded(child: titleBlock),
              const SizedBox(width: AppSpace.m),
              buttons,
            ],
          );
        },
      ),
    );
  }
}

// ---------------------------------------------------------------------------
// PushButton
// ---------------------------------------------------------------------------

/// Visual kinds of [PushButton].
enum PushButtonKind {
  /// Solid accent capsule with a soft glow — the main call to action.
  primary,

  /// Translucent glass rounded rect with a hairline rim.
  secondary,

  /// Solid red capsule for destructive actions.
  danger,

  /// Text-only button; only a hover wash appears.
  ghost,
}

/// A custom push button.
///
/// ```dart
/// PushButton(label: 'Send files', icon: CupertinoIcons.arrow_up_doc,
///     kind: PushButtonKind.primary, onPressed: send);
/// PushButton(label: 'Clear history', icon: CupertinoIcons.trash,
///     kind: PushButtonKind.ghost, compact: true, onPressed: clear);
/// ```
class PushButton extends StatelessWidget {
  /// Creates a push button. A null [onPressed] renders the disabled state.
  const PushButton({
    super.key,
    required this.label,
    this.icon,
    this.kind = PushButtonKind.secondary,
    this.compact = false,
    this.onPressed,
  });

  /// Button label.
  final String label;

  /// Optional leading icon.
  final IconData? icon;

  /// Visual kind.
  final PushButtonKind kind;

  /// Compact height (26 px vs 32 px) and tighter padding.
  final bool compact;

  /// Tap callback; null disables the button.
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final bool enabled = onPressed != null;
    return Opacity(
      opacity: enabled ? 1.0 : 0.45,
      child: Pressable(
        enabled: enabled,
        onTap: onPressed,
        semanticLabel: label,
        semanticButton: true,
        builder: (BuildContext context, InteractionState state) {
          return _PushButtonSurface(
            label: label,
            icon: icon,
            kind: kind,
            compact: compact,
            state: state,
          );
        },
      ),
    );
  }
}

class _PushButtonSurface extends StatelessWidget {
  const _PushButtonSurface({
    required this.label,
    required this.icon,
    required this.kind,
    required this.compact,
    required this.state,
  });

  final String label;
  final IconData? icon;
  final PushButtonKind kind;
  final bool compact;
  final InteractionState state;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final double hover = state.hover;
    final double press = state.pressed;

    final double height = touch(compact ? 30.0 : 38.0);
    final double horizontalPadding = compact ? 11.0 : 15.0;
    final double fontSize = compact ? 12.0 : 13.0;

    final BorderRadius radius = BorderRadius.circular(AppRadius.pill);

    late final Color foreground;
    Color? solidFill;
    Color? borderColor;
    List<BoxShadow> shadows = const <BoxShadow>[];

    switch (kind) {
      case PushButtonKind.primary:
        foreground = const Color(0xFFFFFFFF);
        solidFill = _sink(_lift(palette.accent, 0.10 * hover), 0.12 * press);
        borderColor = const Color(0x55FFFFFF);
        shadows = <BoxShadow>[
          BoxShadow(
            color: palette.accent.withValues(alpha: 0.27),
            blurRadius: 13,
            offset: const Offset(0, 4),
          ),
        ];
        break;
      case PushButtonKind.danger:
        // Outlined red: a filled red button would shout louder than the page's
        // main action.
        foreground = palette.danger;
        solidFill = palette.dangerSoft.withValues(
          alpha: palette.dangerSoft.a * (0.6 + 1.2 * hover),
        );
        borderColor = palette.danger.withValues(alpha: 0.35);
        break;
      case PushButtonKind.secondary:
        foreground = palette.textPrimary;
        solidFill = palette.isDark
            ? Color.lerp(const Color(0x14FFFFFF), const Color(0x2BFFFFFF), hover)
            : Color.lerp(const Color(0xA6FFFFFF), const Color(0xEFFFFFFF), hover);
        borderColor = palette.glassBorder;
        break;
      case PushButtonKind.ghost:
        foreground =
            Color.lerp(palette.textSecondary, palette.textPrimary, hover)!;
        solidFill = Color.lerp(
          const Color(0x00000000),
          palette.track,
          hover,
        )!;
        break;
    }

    if (state.focused) {
      shadows = <BoxShadow>[
        ...shadows,
        BoxShadow(
          color: palette.accent.withValues(alpha: 0.60),
          blurRadius: 0,
          spreadRadius: 2,
        ),
      ];
    }

    return Transform.scale(
      scale: 1.0 - 0.012 * press,
      child: Container(
        height: height,
        padding: EdgeInsets.symmetric(horizontal: horizontalPadding),
        decoration: BoxDecoration(
          color: solidFill,
          gradient: kind == PushButtonKind.primary
              ? LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  colors: <Color>[_lift(solidFill!, 0.14), _sink(solidFill, 0.10)],
                )
              : null,
          borderRadius: radius,
          border: borderColor == null
              ? null
              : Border.all(color: borderColor, width: 1),
          boxShadow: shadows,
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          mainAxisAlignment: MainAxisAlignment.center,
          children: <Widget>[
            if (icon != null) ...<Widget>[
              Icon(icon, size: compact ? 13 : 14, color: foreground),
              SizedBox(width: compact ? 5 : 6),
            ],
            Flexible(
              child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: AppText.body(context).copyWith(
                fontSize: fontSize,
                height: 1.0,
                fontWeight: FontWeight.w600,
                letterSpacing: 0.1,
                color: foreground,
              ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

// ---------------------------------------------------------------------------
// IconCircleButton
// ---------------------------------------------------------------------------

/// A circular, glassy icon button (hover wash + focus ring + tooltip), used for
/// row actions such as pause / cancel / reveal.
///
/// ```dart
/// IconCircleButton(icon: CupertinoIcons.pause_fill, tooltip: 'Pause', onPressed: pause)
/// ```
class IconCircleButton extends StatelessWidget {
  /// Creates a circular icon button.
  const IconCircleButton({
    super.key,
    required this.icon,
    this.tooltip = '',
    this.tint,
    this.onPressed,
    this.size = 30,
  });

  /// Icon glyph.
  final IconData icon;

  /// Tooltip text; empty disables the tooltip.
  final String tooltip;

  /// Icon colour override (defaults to the secondary text colour).
  final Color? tint;

  /// Tap callback; null disables the button.
  final VoidCallback? onPressed;

  /// Diameter of the circle.
  final double size;

  @override
  Widget build(BuildContext context) {
    final bool enabled = onPressed != null;
    final Widget button = Opacity(
      opacity: enabled ? 1.0 : 0.4,
      child: Pressable(
        enabled: enabled,
        onTap: onPressed,
        semanticLabel: tooltip.isEmpty ? null : tooltip,
        semanticButton: true,
        builder: (BuildContext context, InteractionState state) {
          final AppPalette palette = AppPalette.of(context);
          final double hover = state.hover;
          final Color baseTint = tint ?? palette.textSecondary;
          final Color fill = Color.lerp(
            palette.isDark ? const Color(0x10FFFFFF) : const Color(0x65FFFFFF),
            palette.accentSoft,
            hover,
          )!;
          final Color border = state.focused
              ? palette.accent.withValues(alpha: 0.7)
              : palette.glassBorder;
          return Transform.scale(
            scale: 1.0 - 0.03 * state.pressed,
            child: Container(
              width: touch(size),
              height: touch(size),
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: fill,
                border: Border.all(color: border, width: 1),
              ),
              alignment: Alignment.center,
              child: Icon(
                icon,
                size: size * 0.56,
                color: Color.lerp(baseTint, palette.textPrimary, hover),
              ),
            ),
          );
        },
      ),
    );

    if (tooltip.isEmpty) {
      return button;
    }
    return Tooltip(
      message: tooltip,
      waitDuration: const Duration(milliseconds: 450),
      child: button,
    );
  }
}

// ---------------------------------------------------------------------------
// TagPill
// ---------------------------------------------------------------------------

/// A small glass capability tag, e.g. `LAN`, `Direct`, `BT`.
///
/// ```dart
/// TagPill(label: 'LAN', icon: CupertinoIcons.wifi)
/// TagPill(label: 'Off', active: false)
/// ```
class TagPill extends StatelessWidget {
  /// Creates a tag pill.
  const TagPill({
    super.key,
    required this.label,
    this.icon,
    this.active = true,
  });

  /// Tag label.
  final String label;

  /// Optional leading icon.
  final IconData? icon;

  /// Whether the tag is highlighted (accent) or neutral glass.
  final bool active;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final Color tone = active ? palette.accentText : palette.textSecondary;
    final Color fill = active ? palette.accentSoft : palette.glassFill;
    final Color border = active
        ? palette.accent.withValues(alpha: 0.30)
        : palette.glassBorder;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: fill,
        borderRadius: BorderRadius.circular(AppRadius.pill),
        border: Border.all(color: border, width: 1),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          if (icon != null) ...<Widget>[
            Icon(icon, size: 11, color: tone),
            const SizedBox(width: 4),
          ],
          Text(
            label,
            maxLines: 1,
            style: AppText.caption(context).copyWith(
              fontSize: 10.5,
              height: 1.0,
              fontWeight: FontWeight.w600,
              letterSpacing: 0.2,
              color: tone,
            ),
          ),
        ],
      ),
    );
  }
}

// ---------------------------------------------------------------------------
// AppProgressBar
// ---------------------------------------------------------------------------

/// A thin rounded progress bar with a gradient fill, or a looping shimmer
/// segment when `indeterminate`.
///
/// ```dart
/// AppProgressBar(value: 0.42)
/// AppProgressBar(indeterminate: true, color: palette.warning)
/// ```
class AppProgressBar extends StatefulWidget {
  /// Creates a progress bar.
  const AppProgressBar({
    super.key,
    this.value = 0,
    this.indeterminate = false,
    this.color,
    this.height = 5,
  });

  /// Progress in the 0..1 range (clamped). Ignored when [indeterminate].
  final double value;

  /// Shows a looping shimmer segment instead of a value.
  final bool indeterminate;

  /// Fill colour override (defaults to the palette accent).
  final Color? color;

  /// Bar thickness.
  final double height;

  @override
  State<AppProgressBar> createState() => _AppProgressBarState();
}

class _AppProgressBarState extends State<AppProgressBar>
    with SingleTickerProviderStateMixin {
  late final AnimationController _shimmer = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1600),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _reduceMotion = MediaQuery.maybeDisableAnimationsOf(context) ?? false;
    _syncShimmer();
  }

  @override
  void didUpdateWidget(AppProgressBar oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.indeterminate != widget.indeterminate) {
      _syncShimmer();
    }
  }

  bool _reduceMotion = false;

  void _syncShimmer() {
    if (widget.indeterminate && !_reduceMotion) {
      if (!_shimmer.isAnimating) _shimmer.repeat();
    } else {
      _shimmer
        ..stop()
        ..value = widget.indeterminate ? 0.5 : 0;
    }
  }

  @override
  void dispose() {
    _shimmer.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final double height = widget.height <= 0 ? 5.0 : widget.height;
    final double value =
        widget.value.isFinite ? widget.value.clamp(0.0, 1.0) : 0.0;
    return SizedBox(
      height: height,
      width: double.infinity,
      child: RepaintBoundary(
        child: TweenAnimationBuilder<double>(
          tween: Tween<double>(end: value),
          duration: motionDuration(context, 160),
          curve: Curves.easeOutCubic,
          builder: (BuildContext context, double progress, Widget? child) =>
              CustomPaint(
            painter: _ProgressPainter(
              value: progress,
              indeterminate: widget.indeterminate,
              color: widget.color ?? palette.accent,
              track: palette.track,
              height: height,
              phase: _shimmer,
            ),
          ),
        ),
      ),
    );
  }
}

class _ProgressPainter extends CustomPainter {
  _ProgressPainter({
    required this.value,
    required this.indeterminate,
    required this.color,
    required this.track,
    required this.height,
    required this.phase,
  }) : super(repaint: indeterminate ? phase : null);

  final double value;
  final bool indeterminate;
  final Color color;
  final Color track;
  final double height;
  final Animation<double> phase;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || size.width <= 0) {
      return;
    }
    final double h = math.min(height, size.height);
    final double r = h / 2;
    final RRect trackRRect = RRect.fromRectAndRadius(
      Rect.fromLTWH(0, (size.height - h) / 2, size.width, h),
      Radius.circular(r),
    );
    canvas.drawRRect(trackRRect, Paint()..color = track);

    if (indeterminate) {
      final Color bright = _lift(color, 0.28);
      final double span = math.max(size.width * 0.34, h * 2);
      final double travel = (size.width + span) * phase.value;
      final double left = travel - span;
      canvas.save();
      canvas.clipRRect(trackRRect);
      final Rect segment =
          Rect.fromLTWH(left, trackRRect.top, span, trackRRect.height);
      canvas.drawRRect(
        RRect.fromRectAndRadius(segment, Radius.circular(r)),
        ui.Paint()
          ..shader = ui.Gradient.linear(
            segment.centerLeft,
            segment.centerRight,
            <Color>[
              color.withValues(alpha: 0.0),
              color.withValues(alpha: 0.95),
              bright.withValues(alpha: 1.0),
              color.withValues(alpha: 0.0),
            ],
            <double>[0.0, 0.25, 0.75, 1.0],
          ),
      );
      // Soft leading glow after the bright core.
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(left + span * 0.55, segment.top, span * 0.45, h),
          Radius.circular(r),
        ),
        Paint()..color = color.withValues(alpha: 0.28),
      );
      canvas.restore();
      return;
    }

    if (value <= 0) {
      return;
    }
    final double fillWidth = math.max(size.width * value, h);
    canvas.drawRRect(
      RRect.fromRectAndRadius(
        Rect.fromLTWH(0, trackRRect.top, fillWidth, h),
        Radius.circular(r),
      ),
      ui.Paint()
        ..shader = ui.Gradient.linear(
          Offset(0, trackRRect.top),
          Offset(0, trackRRect.bottom),
          <Color>[_lift(color, 0.28), color],
        ),
    );
  }

  @override
  bool shouldRepaint(covariant _ProgressPainter oldDelegate) {
    return oldDelegate.value != value ||
        oldDelegate.indeterminate != indeterminate ||
        oldDelegate.color != color ||
        oldDelegate.track != track ||
        oldDelegate.height != height;
  }

  @override
  bool shouldRebuildSemantics(covariant _ProgressPainter oldDelegate) => false;
}

// ---------------------------------------------------------------------------
// AppToggle
// ---------------------------------------------------------------------------

/// A custom animated switch (not a Material `Switch`).
///
/// ```dart
/// AppToggle(
///   value: autoAccept,
///   onChanged: (bool v) => setSetting('trusted_auto_accept', v),
/// )
/// ```
class AppToggle extends StatefulWidget {
  /// Creates a toggle.
  const AppToggle({
    super.key,
    required this.value,
    required this.onChanged,
  });

  /// Current on/off state.
  final bool value;

  /// Called with the new value when the user toggles the switch.
  final ValueChanged<bool>? onChanged;

  @override
  State<AppToggle> createState() => _AppToggleState();
}

class _AppToggleState extends State<AppToggle>
    with SingleTickerProviderStateMixin {
  static const double _width = 42;
  static const double _height = 24;
  static const double _knob = 18;
  static const double _gap = 3;

  late final AnimationController _controller = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 170),
    value: widget.value ? 1.0 : 0.0,
  );

  @override
  void didUpdateWidget(AppToggle oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.value != widget.value) {
      if (widget.value) {
        _controller.forward();
      } else {
        _controller.reverse();
      }
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _toggle() {
    final ValueChanged<bool>? onChanged = widget.onChanged;
    if (onChanged != null) {
      onChanged(!widget.value);
    }
  }

  @override
  Widget build(BuildContext context) {
    final bool enabled = widget.onChanged != null;
    return Opacity(
      opacity: enabled ? 1.0 : 0.5,
      child: Pressable(
        enabled: enabled,
        onTap: _toggle,
        semanticToggled: widget.value,
        semanticLabel: 'Toggle',
        builder: (BuildContext context, InteractionState state) {
          final AppPalette palette = AppPalette.of(context);
          final Color offTrack = Color.lerp(
            palette.textTertiary.withValues(alpha: 0.42),
            palette.textTertiary.withValues(alpha: 0.60),
            state.hover,
          )!;
          final Color borderColor = state.focused
              ? palette.accent.withValues(alpha: 0.75)
              : const Color(0x00000000);
          return AnimatedBuilder(
            animation: _controller,
            builder: (BuildContext context, Widget? _) {
              final double t =
                  Curves.easeOutCubic.transform(_controller.value);
              final Color trackColor =
                  Color.lerp(offTrack, palette.accent, t)!;
              return Transform.scale(
                scale: 1.0 - 0.02 * state.pressed,
                child: Container(
                  width: _width,
                  height: _height,
                  decoration: BoxDecoration(
                    color: trackColor,
                    borderRadius: BorderRadius.circular(_height / 2),
                  ),
                  foregroundDecoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(_height / 2),
                    border: Border.all(color: borderColor, width: 1.5),
                  ),
                  child: Stack(
                    children: <Widget>[
                      Positioned(
                        left: _gap + t * (_width - _knob - _gap * 2),
                        top: (_height - _knob) / 2,
                        child: Container(
                          width: _knob,
                          height: _knob,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: const Color(0xFFFFFFFF),
                            boxShadow: <BoxShadow>[
                              BoxShadow(
                                color: palette.shadow.withValues(alpha: 0.30),
                                blurRadius: 4,
                                offset: const Offset(0, 1),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              );
            },
          );
        },
      ),
    );
  }
}

// ---------------------------------------------------------------------------
// AppDropdown
// ---------------------------------------------------------------------------

/// A custom combo box styled as a macOS-ish glass popup.
///
/// [items] is a plain `List<T>`; the visible label comes from [labelOf] (or
/// `T.toString()` when omitted), so enums, ints and records all work. The menu
/// itself is a glass panel rendered in the app `Overlay`; it closes on select,
/// outside click or Escape.
///
/// ```dart
/// AppDropdown<int>(
///   value: mode,
///   items: const <int>[0, 1, 2, 3],
///   labelOf: (int v) => const <String>[
///     'Receiving off',
///     'Trusted devices only',
///     'Everyone for 10 minutes',
///     'Everyone',
///   ][v],
///   onChanged: (int v) => setSetting('receive_mode', v),
///   width: 190,
/// )
/// ```
class AppDropdown<T> extends StatefulWidget {
  /// Creates a dropdown.
  const AppDropdown({
    super.key,
    required this.value,
    required this.items,
    required this.onChanged,
    this.width,
    this.labelOf,
    this.height = 30,
  });

  /// Currently selected value.
  final T value;

  /// All selectable values (rendered in order).
  final List<T> items;

  /// Called when the user picks a value. Null disables the control.
  final ValueChanged<T>? onChanged;

  /// Width of the closed control. Null sizes to its content with a 130 px min.
  final double? width;

  /// Maps a value to its visible label. Defaults to `value.toString()`.
  final String Function(T value)? labelOf;

  /// Height of the closed control.
  final double height;

  @override
  State<AppDropdown<T>> createState() => _AppDropdownState<T>();
}

class _AppDropdownState<T> extends State<AppDropdown<T>> {
  final OverlayPortalController _overlay = OverlayPortalController();
  final LayerLink _link = LayerLink();
  final GlobalKey _triggerKey = GlobalKey();
  double _triggerWidth = 160;
  bool _openUp = false;

  /// Menu height cap; longer item lists scroll inside the glass popup.
  static const double _maxMenuHeight = 320;

  @override
  void didUpdateWidget(AppDropdown<T> oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (_overlay.isShowing && oldWidget.value != widget.value) {
      _close();
    }
  }

  @override
  void dispose() {
    if (_overlay.isShowing) {
      _overlay.hide();
    }
    super.dispose();
  }

  String _labelOf(T value) => widget.labelOf?.call(value) ?? value.toString();

  bool get _enabled => widget.onChanged != null && widget.items.isNotEmpty;

  void _toggle() {
    if (!_enabled) {
      return;
    }
    if (_overlay.isShowing) {
      _close();
      return;
    }
    // Event handlers may read layout size; remember the closed control's width
    // so the glass menu matches it. (Reading size during build is illegal.)
    final Size? triggerSize = _triggerKey.currentContext?.size;
    if (triggerSize != null && triggerSize.width > 0) {
      _triggerWidth = triggerSize.width;
    }
    // Near the bottom of the window the menu opens upwards.
    final RenderBox? box =
        _triggerKey.currentContext?.findRenderObject() as RenderBox?;
    if (box != null) {
      final double bottom = box.localToGlobal(Offset(0, box.size.height)).dy;
      final double menu =
          math.min(widget.items.length * 32.0 + 12, _maxMenuHeight) + 12;
      _openUp = bottom + menu > MediaQuery.sizeOf(context).height;
    }
    _overlay.show();
  }

  void _close() {
    if (_overlay.isShowing) {
      _overlay.hide();
    }
  }

  void _select(T value) {
    _close();
    final ValueChanged<T>? onChanged = widget.onChanged;
    if (onChanged != null && value != widget.value) {
      onChanged(value);
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final double height = widget.height <= 0 ? 30 : widget.height;

    final Widget trigger = Pressable(
      key: _triggerKey,
      enabled: _enabled,
      onTap: _toggle,
      semanticLabel: 'Dropdown: ${_labelOf(widget.value)}',
      semanticButton: true,
      builder: (BuildContext context, InteractionState state) {
        final Color fill = palette.isDark
            ? Color.lerp(const Color(0x14FFFFFF), const Color(0x24FFFFFF), state.hover)!
            : Color.lerp(const Color(0xFFFFFFFF), const Color(0xFFF1F4FA), state.hover)!;
        final Color border =
            state.focused ? palette.accent : palette.glassBorder;
        return Opacity(
          opacity: _enabled ? 1.0 : 0.5,
          child: Builder(
            builder: (BuildContext context) {
              return Transform.scale(
                scale: 1.0 - 0.01 * state.pressed,
                child: Container(
                  height: height,
                  width: widget.width ?? double.infinity,
                  padding: const EdgeInsets.only(left: 10, right: 7),
                  decoration: BoxDecoration(
                    color: fill,
                    borderRadius: BorderRadius.circular(AppRadius.s),
                    border: Border.all(color: border, width: 1),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: <Widget>[
                      Expanded(
                        child: Text(
                          _labelOf(widget.value),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: AppText.body(context).copyWith(
                            fontSize: 12.5,
                            height: 1.0,
                            color: palette.textPrimary,
                          ),
                        ),
                      ),
                      const SizedBox(width: 5),
                      Icon(
                        CupertinoIcons.chevron_down,
                        size: 17,
                        color: Color.lerp(
                          palette.textTertiary,
                          palette.textPrimary,
                          state.hover,
                        ),
                      ),
                    ],
                  ),
                ),
              );
            },
          ),
        );
      },
    );

    return CompositedTransformTarget(
      link: _link,
      child: OverlayPortal(
        controller: _overlay,
        overlayChildBuilder: (BuildContext context) {
          final double menuWidth = math.max(widget.width ?? _triggerWidth, 160);
          // The overlay hands down the window's size as a tight constraint; Align
          // lets the menu take its own.
          return Align(
            alignment: Alignment.topLeft,
            child: CompositedTransformFollower(
            link: _link,
            showWhenUnlinked: false,
            targetAnchor: _openUp ? Alignment.topRight : Alignment.bottomRight,
            followerAnchor: _openUp ? Alignment.bottomRight : Alignment.topRight,
            offset: Offset(0, _openUp ? -6 : 6),
            child: TapRegion(
              groupId: _link,
              onTapOutside: (PointerDownEvent _) => _close(),
              child: Focus(
                autofocus: true,
                onKeyEvent: (FocusNode node, KeyEvent event) {
                  if (event is KeyDownEvent &&
                      event.logicalKey == LogicalKeyboardKey.escape) {
                    _close();
                    return KeyEventResult.handled;
                  }
                  return KeyEventResult.ignored;
                },
                child: SizedBox(
                  width: menuWidth,
                  child: GlassPanel(
                    strong: true,
                    radius: AppRadius.m,
                    blur: 20,
                    padding: const EdgeInsets.symmetric(vertical: 5),
                    child: ConstrainedBox(
                      constraints:
                          const BoxConstraints(maxHeight: _maxMenuHeight),
                      child: SingleChildScrollView(
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: <Widget>[
                            for (final T item in widget.items)
                              _DropdownOption(
                                label: _labelOf(item),
                                selected: item == widget.value,
                                onTap: () => _select(item),
                              ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
            ),
          );
        },
        child: TapRegion(groupId: _link, child: trigger),
      ),
    );
  }
}

class _DropdownOption extends StatelessWidget {
  const _DropdownOption({
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 5),
      child: Pressable(
        onTap: onTap,
        builder: (BuildContext context, InteractionState state) {
          return Container(
            height: 30,
            padding: const EdgeInsets.symmetric(horizontal: 9),
            decoration: BoxDecoration(
              color: Color.lerp(
                const Color(0x00000000),
                palette.accentSoft,
                state.hover * (selected ? 0.9 : 0.7),
              ),
              borderRadius: BorderRadius.circular(AppRadius.s - 2),
            ),
            child: Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: AppText.body(context).copyWith(
                      fontSize: 12.5,
                      height: 1.0,
                      fontWeight:
                          selected ? FontWeight.w600 : FontWeight.w400,
                      color: selected ? palette.accentText : palette.textPrimary,
                    ),
                  ),
                ),
                if (selected) ...<Widget>[
                  const SizedBox(width: 8),
                  Icon(CupertinoIcons.checkmark, size: 14, color: palette.accentText),
                ],
              ],
            ),
          );
        },
      ),
    );
  }
}

// ---------------------------------------------------------------------------
// SectionLabel
// ---------------------------------------------------------------------------

/// A small, letter-spaced, uppercase group heading.
///
/// ```dart
/// SectionLabel(label: 'Receiving')
/// ```
class SectionLabel extends StatelessWidget {
  /// Creates a section label.
  const SectionLabel({super.key, required this.label});

  /// The label text; rendered uppercase.
  final String label;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return Padding(
      padding: const EdgeInsets.only(left: 6, bottom: AppSpace.s),
      child: Text(
        label.toUpperCase(),
        style: AppText.caption(context).copyWith(
          fontSize: 11,
          height: 1.0,
          fontWeight: FontWeight.w600,
          letterSpacing: 0.9,
          color: palette.textSecondary,
        ),
      ),
    );
  }
}
