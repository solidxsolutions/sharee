// Surfaces: [GlassPanel] (a translucent panel with a hairline rim and a soft
// outer shadow) and [GlassCard] (the same, clickable: hover, focus ring and
// keyboard activation).
//
// The window background is a smooth gradient, so blurring it behind every panel
// would cost a GPU pass each and change nothing visible. Only surfaces that
// float over other content (dialogs, menus, toasts) pass a `blur`.

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../theme.dart';
import 'noise.dart';

/// A short lift and fade when a surface first appears.
class GlassEntrance extends StatelessWidget {
  const GlassEntrance({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final Duration duration = motionDuration(context, 300);
    if (duration == Duration.zero) return child;
    return TweenAnimationBuilder<double>(
      tween: Tween<double>(begin: 0, end: 1),
      duration: duration,
      curve: Curves.easeOutCubic,
      child: child,
      builder: (BuildContext context, double t, Widget? child) => Opacity(
        opacity: t,
        child: Transform.translate(
          offset: Offset(0, 10 * (1 - t)),
          child: Transform.scale(scale: 0.965 + 0.035 * t, child: child),
        ),
      ),
    );
  }
}

/// A frosted glass panel.
///
/// ```dart
/// GlassPanel(
///   padding: const EdgeInsets.all(AppSpace.l),
///   radius: AppRadius.l,
///   child: Text('Frosted content', style: AppText.body(context)),
/// )
/// ```
class GlassPanel extends StatelessWidget {
  /// Creates a frosted glass panel around [child].
  const GlassPanel({
    super.key,
    required this.child,
    this.padding = EdgeInsets.zero,
    this.radius = AppRadius.l,
    this.blur = 0,
    this.strong = false,
    this.fill,
    this.border,
    this.shadow = true,
    this.grain = false,
  });

  /// Panel content, painted above the glass material.
  final Widget child;

  /// Inner padding between the glass edge and [child].
  final EdgeInsetsGeometry padding;

  /// Corner radius. Use [AppRadius.l] for panels, [AppRadius.m] for cards.
  final double radius;

  /// Backdrop blur sigma. `0` disables the [BackdropFilter] (cheap variant).
  final double blur;

  /// Use the stronger fill (menus, toasts, selected rows).
  final bool strong;

  /// Override the translucent fill colour.
  final Color? fill;

  /// Override the 1 px rim colour.
  final Color? border;

  /// Whether to paint the soft neutral drop shadow.
  final bool shadow;

  /// Adds a very subtle static grain inside the panel (Liquid Glass texture).
  final bool grain;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final Color effectiveFill = fill ??
        (strong ? palette.glassFillStrong : palette.glassFill);
    final Color effectiveBorder = border ?? palette.glassBorder;
    final bool wantsBlur = blur > 0.01;

    Widget surface = CustomPaint(
      painter: _GlassSurfacePainter(
        fill: effectiveFill,
        rim: effectiveBorder,
        highlight: palette.glassHighlight,
        radius: radius,
        strong: strong,
        grain: grain,
      ),
      child: Padding(padding: padding, child: child),
    );

    if (wantsBlur) {
      surface = BackdropFilter(
        filter: ui.ImageFilter.blur(sigmaX: blur, sigmaY: blur),
        child: surface,
      );
    }

    surface = ClipRRect(
      borderRadius: BorderRadius.circular(radius),
      child: surface,
    );

    if (shadow) {
      surface = CustomPaint(
        painter: _OuterShadowPainter(
          color: palette.shadow,
          radius: radius,
          sigma: strong ? 18 : 10,
        ),
        child: surface,
      );
    }

    return surface;
  }
}

/// A soft shadow drawn only outside the panel, or it would show through the
/// translucent fill.
class _OuterShadowPainter extends CustomPainter {
  const _OuterShadowPainter({
    required this.color,
    required this.radius,
    required this.sigma,
  });

  final Color color;
  final double radius;
  final double sigma;

  @override
  void paint(Canvas canvas, Size size) {
    final RRect panel = RRect.fromRectAndRadius(
      Offset.zero & size,
      Radius.circular(radius),
    );
    canvas
      ..save()
      ..clipPath(
        Path()
          ..fillType = PathFillType.evenOdd
          ..addRect((Offset.zero & size).inflate(sigma * 4))
          ..addRRect(panel),
      )
      ..drawRRect(
        panel.shift(Offset(0, sigma * 0.35)),
        Paint()
          ..color = color
          ..maskFilter = MaskFilter.blur(BlurStyle.normal, sigma),
      )
      ..restore();
  }

  @override
  bool shouldRepaint(_OuterShadowPainter old) =>
      old.color != color || old.radius != radius || old.sigma != sigma;
}

/// An interactive glass card with hover lift, brighten and keyboard activation.
///
/// ```dart
/// GlassCard(
///   onTap: () => openDevice(peer),
///   padding: const EdgeInsets.all(AppSpace.l),
///   child: DeviceCardContent(peer),
/// )
/// ```
///
/// The constructor mirrors the UI contract (`child`, `padding`, `radius`,
/// `onTap`); hover/focus behaviour is internal.
class GlassCard extends StatefulWidget {
  /// Creates an interactive glass card.
  const GlassCard({
    super.key,
    required this.child,
    this.padding,
    this.radius,
    this.onTap,
    this.blur = 0,
    this.strong = false,
    this.semanticLabel,
  });

  /// Card content.
  final Widget child;

  /// Inner padding; defaults to `EdgeInsets.all(AppSpace.l)`.
  final EdgeInsetsGeometry? padding;

  /// Corner radius; defaults to [AppRadius.m].
  final double? radius;

  /// Tap callback. When null the card is still glass but not interactive
  /// (no hover lift, no focus).
  final VoidCallback? onTap;

  /// Backdrop blur sigma.
  final double blur;

  /// Use the stronger glass fill.
  final bool strong;

  /// Optional accessibility label for the card action.
  final String? semanticLabel;

  @override
  State<GlassCard> createState() => _GlassCardState();
}

class _GlassCardState extends State<GlassCard>
    with SingleTickerProviderStateMixin {
  late final AnimationController _hover = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 120),
  );

  bool _focused = false;

  @override
  void dispose() {
    _hover.dispose();
    super.dispose();
  }

  void _handleActivate() {
    final VoidCallback? onTap = widget.onTap;
    if (onTap == null) {
      return;
    }
    onTap();
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final bool interactive = widget.onTap != null;
    final double radius = widget.radius ?? AppRadius.m;

    final Widget card = AnimatedBuilder(
      animation: _hover,
      builder: (BuildContext context, Widget? child) {
        final double t = Curves.easeOut.transform(_hover.value);
        final Color fill = Color.lerp(
          widget.strong ? palette.glassFillStrong : palette.glassFill,
          palette.isDark ? const Color(0x1CFFFFFF) : const Color(0xF5FFFFFF),
          t,
        )!;
        final Color border = _focused
            ? palette.accent
            : Color.lerp(
                palette.glassBorder,
                palette.accent.withValues(alpha: 0.45),
                t,
              )!;
        return Transform.translate(
          offset: Offset(0, interactive ? -1 * t : 0),
          child: GlassPanel(
            padding: widget.padding ?? const EdgeInsets.all(AppSpace.l),
            radius: radius,
            fill: fill,
            border: border,
            blur: widget.blur,
            strong: widget.strong,
            child: child!,
          ),
        );
      },
      child: widget.child,
    );

    if (!interactive) {
      return card;
    }

    return FocusableActionDetector(
      enabled: true,
      includeFocusSemantics: true,
      mouseCursor: SystemMouseCursors.click,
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
            _handleActivate();
            return null;
          },
        ),
      },
      child: Semantics(
        button: true,
        label: widget.semanticLabel,
        onTap: _handleActivate,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: _handleActivate,
          child: card,
        ),
      ),
    );
  }
}

// ---------------------------------------------------------------------------
// Glass surface painter: translucent fill + rim + specular sheen (+ grain)
// ---------------------------------------------------------------------------

class _GlassSurfacePainter extends CustomPainter {
  _GlassSurfacePainter({
    required this.fill,
    required this.rim,
    required this.highlight,
    required this.radius,
    required this.strong,
    required this.grain,
  });

  final Color fill;
  final Color rim;
  final Color highlight;
  final double radius;
  final bool strong;
  final bool grain;

  /// Lazily built grain painter (per painter instance, so a theme change gets a
  /// fresh tint through a fresh painter instance).
  GrainPainter? _grainPainter;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) {
      return;
    }
    final Rect rect = Offset.zero & size;
    final double r = math.min(radius, math.min(size.width, size.height) / 2);
    final RRect rrect = RRect.fromRectAndRadius(rect, Radius.circular(r));

    canvas.drawRRect(rrect, Paint()..color = fill);

    // A broad upper reflection and a narrow return along the lower edge.
    final Offset start = rect.topLeft;
    final Offset end = rect.bottomRight;
    final Color clear = highlight.withValues(alpha: 0);
    canvas.drawRRect(
      rrect,
      Paint()
        ..shader = ui.Gradient.linear(start, end, <Color>[
          highlight.withValues(alpha: highlight.a * (strong ? 0.16 : 0.32)),
          clear,
          highlight.withValues(alpha: highlight.a * 0.09),
        ], const <double>[0, 0.58, 1]),
    );
    canvas.drawRRect(
      rrect.deflate(0.65),
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.3
        ..shader = ui.Gradient.linear(start, end, <Color>[
          highlight, rim, rim.withValues(alpha: rim.a * 0.45), highlight,
        ], const <double>[0, 0.34, 0.68, 1]),
    );

    // 3. Grain (optional): the same deterministic painter as the backdrop, but
    //    clipped to the rounded surface and at lower density.
    if (grain) {
      canvas.save();
      canvas.clipRRect(rrect);
      final GrainPainter grainPainter = _grainPainter ??= GrainPainter(
        color: highlight,
        opacity: 0.9,
        density: 0.7,
      );
      grainPainter.paint(canvas, size);
      canvas.restore();
    }
  }

  @override
  bool shouldRepaint(covariant _GlassSurfacePainter oldDelegate) {
    return oldDelegate.fill != fill ||
        oldDelegate.rim != rim ||
        oldDelegate.highlight != highlight ||
        oldDelegate.radius != radius ||
        oldDelegate.strong != strong ||
        oldDelegate.grain != grain;
  }

  @override
  bool shouldRebuildSemantics(covariant _GlassSurfacePainter oldDelegate) =>
      false;
}
