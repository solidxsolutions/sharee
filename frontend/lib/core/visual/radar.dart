// Pulsing radar visual for the Nearby page's empty state.
//
// A [CustomPainter] draws a soft accent glow, a few faint static range rings,
// three expanding "ping" rings with staggered phases, and a pair of tiny
// orbiting dots around [RadarVisual.center]. The animation lives in one
// [AnimationController] (5 s loop) and repaints only the [RepaintBoundary]ed
// canvas — the caller's centre widget is laid out once and never rebuilt.
//
// Static rendering: `animated: false` (or the platform "reduce motion" switch)
// renders one settled frame, which is what screenshots/tests use.

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../theme.dart';

/// Pulsing radar rings with a caller-provided centre widget.
///
/// ```dart
/// RadarVisual(
///   size: 220,
///   center: CircleAvatar(radius: 26, child: Text('◎')),
/// )
/// ```
class RadarVisual extends StatefulWidget {
  /// Creates a radar visual.
  const RadarVisual({
    super.key,
    this.size = 220,
    this.center,
    this.color,
    this.rings = 3,
    this.animated = true,
  });

  /// Outer diameter of the radar (the painter is square).
  final double size;

  /// Widget placed in the middle (e.g. the local device avatar).
  final Widget? center;

  /// Ping colour; defaults to the palette accent.
  final Color? color;

  /// Number of staggered expanding rings (2–4 looks best).
  final int rings;

  /// Whether the pings loop. `false` renders a still frame.
  final bool animated;

  @override
  State<RadarVisual> createState() => _RadarVisualState();
}

class _RadarVisualState extends State<RadarVisual>
    with SingleTickerProviderStateMixin {
  static const Duration _cycle = Duration(milliseconds: 5000);

  /// Pings for a few seconds, then rests: an app that waits in the background
  /// all day must not keep the CPU and GPU busy.
  static const int _cycles = 3;

  AnimationController? _controller;

  @override
  void initState() {
    super.initState();
    // No MediaQuery access here (not allowed before didChangeDependencies); the
    // controller is created unconditionally and didChangeDependencies stops it
    // again when the platform asks for reduced motion.
    if (widget.animated) {
      _controller = AnimationController(vsync: this, duration: _cycle)
        ..repeat(count: _cycles);
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Restart/stop when the platform reduce-motion setting changes.
    _syncController();
  }

  @override
  void didUpdateWidget(RadarVisual oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.animated != widget.animated) {
      _syncController();
    }
  }

  void _syncController() {
    final bool reduceMotion =
        MediaQuery.maybeDisableAnimationsOf(context) ?? false;
    final bool shouldAnimate = widget.animated && !reduceMotion;
    if (shouldAnimate) {
      _controller ??= AnimationController(vsync: this, duration: _cycle);
      // Only a fresh controller: one that ran its cycles stays at rest.
      if (!_controller!.isAnimating && _controller!.isDismissed) {
        _controller!.repeat(count: _cycles);
      }
    } else {
      _controller?.dispose();
      _controller = null;
    }
  }

  @override
  void dispose() {
    _controller?.dispose();
    _controller = null;
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final double size = widget.size <= 0 ? 220.0 : widget.size;
    final int rings = widget.rings.clamp(1, 6);
    final Widget? center = widget.center;

    return SizedBox(
      width: size,
      height: size,
      child: Stack(
        alignment: Alignment.center,
        children: <Widget>[
          Positioned.fill(
            child: RepaintBoundary(
              child: CustomPaint(
                isComplex: false,
                willChange: _controller != null,
                painter: _RadarPainter(
                  animation: _controller,
                  color: widget.color ?? palette.accent,
                  halo: palette.accentSoft,
                  rings: rings,
                ),
              ),
            ),
          ),
          ?center,
        ],
      ),
    );
  }
}

class _RadarPainter extends CustomPainter {
  _RadarPainter({
    required this.animation,
    required this.color,
    required this.halo,
    required this.rings,
  }) : super(repaint: animation);

  final Animation<double>? animation;
  final Color color;
  final Color halo;
  final int rings;

  /// Settled frame for the static variant.
  static const double _staticPhase = 0.55;

  Size? _cachedSize;
  Color? _cachedColor;
  ui.Paint? _glowPaint;
  final List<ui.Paint> _staticRings = <ui.Paint>[];
  final List<double> _staticRadii = <double>[];
  ui.Paint? _orbitPaint;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) {
      return;
    }
    if (_cachedSize != size || _cachedColor != color) {
      _rebuild(size);
    }
    final Offset center = size.center(Offset.zero);
    final double radius = size.shortestSide / 2;
    final double t = animation?.value ?? _staticPhase;

    // 1. Soft centre glow so the radar sits in the aurora rather than on it.
    final ui.Paint? glow = _glowPaint;
    if (glow != null) {
      canvas.drawCircle(center, radius * 0.56, glow);
    }

    // A glass lens under the range rings, with light catching the upper edge.
    final Rect lens = Rect.fromCircle(center: center, radius: radius * 0.82);
    canvas.drawOval(lens, Paint()
      ..shader = ui.Gradient.linear(lens.topLeft, lens.bottomRight, <Color>[
        const Color(0x38FFFFFF), color.withValues(alpha: 0.06),
        const Color(0x16FFFFFF),
      ], const <double>[0, 0.52, 1]));
    canvas.drawOval(lens.deflate(0.75), Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5
      ..shader = ui.Gradient.linear(lens.topLeft, lens.bottomRight, <Color>[
        const Color(0xA8FFFFFF), color.withValues(alpha: 0.04),
        const Color(0x55FFFFFF),
      ], const <double>[0, 0.62, 1]));

    // 2. Faint static range rings.
    for (int i = 0; i < _staticRings.length; i++) {
      canvas.drawCircle(center, radius * _staticRadii[i], _staticRings[i]);
    }

    // 3. Expanding pings with staggered phases.
    for (int i = 0; i < rings; i++) {
      final double phase = (t + i / rings) % 1.0;
      final double eased = 1 - math.pow(1 - phase, 2).toDouble();
      final double ringRadius = radius * (0.16 + 0.80 * eased);
      final double alpha = math.pow(1 - phase, 1.7).toDouble() * 0.55;
      if (alpha <= 0.004) {
        continue;
      }
      canvas.drawCircle(
        center,
        ringRadius,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.1 + 0.9 * (1 - phase)
          ..color = color.withValues(alpha: alpha),
      );
    }

    // 4. Two tiny orbiting dots for a hint of motion without noise.
    final ui.Paint? orbitPaint = _orbitPaint;
    if (orbitPaint != null) {
      for (int i = 0; i < 2; i++) {
        final double angle = 2 * math.pi * (t * 0.55 + i * 0.5);
        final double orbitRadius = radius * (0.66 + 0.02 * i);
        final Offset dot = center +
            Offset(math.cos(angle) * orbitRadius, math.sin(angle) * orbitRadius);
        canvas.drawCircle(dot, 2.2, orbitPaint);
        canvas.drawCircle(
          dot,
          5.5,
          Paint()..color = color.withValues(alpha: 0.16),
        );
      }
    }

    // 5. Centre hub ring, which the caller's centre widget sits on.
    canvas.drawCircle(
      center,
      radius * 0.30,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1
        ..color = color.withValues(alpha: 0.22),
    );
  }

  void _rebuild(Size size) {
    _cachedSize = size;
    _cachedColor = color;
    final double radius = size.shortestSide / 2;

    _glowPaint = ui.Paint()
      ..shader = ui.Gradient.radial(
        size.center(Offset.zero),
        radius * 0.56,
        <Color>[
          color.withValues(alpha: 0.10),
          halo.withValues(alpha: 0.05),
          color.withValues(alpha: 0.0),
        ],
        <double>[0.0, 0.45, 1.0],
      );

    const List<double> staticRadii = <double>[0.34, 0.50, 0.66, 0.82];
    _staticRings.clear();
    _staticRadii.clear();
    for (int i = 0; i < staticRadii.length; i++) {
      _staticRings.add(
        ui.Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1
          ..color = color.withValues(alpha: i.isEven ? 0.22 : 0.12),
      );
      _staticRadii.add(staticRadii[i]);
    }

    _orbitPaint = ui.Paint()..color = color.withValues(alpha: 0.70);
  }

  @override
  bool shouldRepaint(covariant _RadarPainter oldDelegate) {
    return oldDelegate.color != color ||
        oldDelegate.halo != halo ||
        oldDelegate.rings != rings ||
        oldDelegate.animation != animation;
  }

  @override
  bool shouldRebuildSemantics(covariant _RadarPainter oldDelegate) => false;
}
