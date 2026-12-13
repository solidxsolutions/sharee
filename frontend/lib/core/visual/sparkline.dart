// Speed sparkline + status pulse dot.
//
// [SpeedSparkline] draws a smooth (Catmull-Rom) polyline with a gradient area
// fill and a glowing end dot; [PulseDot] is a tiny breathing status indicator.
//
// Both are empty-safe: an empty/short value list renders nothing (the widget
// still occupies its `height`), and non-finite values are ignored rather than
// throwing.

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../theme.dart';

/// A smooth sparkline of transfer speed samples.
///
/// ```dart
/// SpeedSparkline(values: const <double>[2, 8, 5, 14, 9, 18], height: 42)
/// ```
class SpeedSparkline extends StatelessWidget {
  /// Creates a sparkline. [values] newest-last; at least two are needed to draw.
  const SpeedSparkline({
    super.key,
    required this.values,
    this.height = 40,
    this.color,
    this.strokeWidth = 1.8,
    this.showEndDot = true,
  });

  /// Samples to plot (any unit; normalised to their own min/max).
  final List<double> values;

  /// Total height of the sparkline, including a small vertical inset.
  final double height;

  /// Line colour; defaults to the palette accent.
  final Color? color;

  /// Line thickness.
  final double strokeWidth;

  /// Whether to draw the glowing dot on the newest sample.
  final bool showEndDot;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final Color effectiveColor = color ?? palette.accent;
    return SizedBox(
      height: height <= 0 ? 40 : height,
      width: double.infinity,
      child: RepaintBoundary(
        child: CustomPaint(
          painter: _SparklinePainter(
            values: values,
            color: effectiveColor,
            strokeWidth: strokeWidth <= 0 ? 1.8 : strokeWidth,
            showEndDot: showEndDot,
          ),
        ),
      ),
    );
  }
}

class _SparklinePainter extends CustomPainter {
  _SparklinePainter({
    required this.values,
    required this.color,
    required this.strokeWidth,
    required this.showEndDot,
  });

  final List<double> values;
  final Color color;
  final double strokeWidth;
  final bool showEndDot;

  static const double _verticalInset = 3;

  @override
  void paint(Canvas canvas, Size size) {
    final int count = values.length;
    if (count < 2 || size.isEmpty || size.width <= 0) {
      return;
    }
    final double top = _verticalInset;
    final double bottom = size.height - _verticalInset;
    if (bottom <= top) {
      return;
    }

    // Min/max normalisation over finite samples only.
    double minValue = double.infinity;
    double maxValue = double.negativeInfinity;
    int finiteCount = 0;
    for (final double value in values) {
      if (!value.isFinite) {
        continue;
      }
      finiteCount++;
      if (value < minValue) {
        minValue = value;
      }
      if (value > maxValue) {
        maxValue = value;
      }
    }
    if (finiteCount < 2 || !minValue.isFinite || !maxValue.isFinite) {
      return;
    }
    final double range = maxValue - minValue;
    final double usableHeight = bottom - top;
    final double dx = size.width / (count - 1);

    final List<Offset> points = List<Offset>.generate(count, (int i) {
      final double value = values[i];
      final double normalised = range <= 1e-9
          ? 0.5
          : (value.isFinite ? (value - minValue) / range : 0.5);
      return Offset(i * dx, bottom - normalised.clamp(0.0, 1.0) * usableHeight);
    }, growable: false);

    final Path line = _smoothPath(points, top, bottom);

    // Area fill below the line.
    final Path area = Path.from(line)
      ..lineTo(points.last.dx, size.height)
      ..lineTo(points.first.dx, size.height)
      ..close();
    canvas.drawPath(
      area,
      ui.Paint()
        ..shader = ui.Gradient.linear(
          Offset(0, top),
          Offset(0, size.height),
          <Color>[
            color.withValues(alpha: 0.30),
            color.withValues(alpha: 0.02),
          ],
        ),
    );

    // Line.
    canvas.drawPath(
      line,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = strokeWidth
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round
        ..color = color,
    );

    // Glowing newest-sample dot.
    if (showEndDot) {
      final Offset end = points.last;
      canvas.drawCircle(end, strokeWidth * 3.2, Paint()..color = color.withValues(alpha: 0.16));
      canvas.drawCircle(end, strokeWidth * 1.7, Paint()..color = color.withValues(alpha: 0.45));
      canvas.drawCircle(end, strokeWidth * 0.9, Paint()..color = color);
    }
  }

  /// Catmull-Rom spline through [points], converted to cubic Béziers. Control
  /// points are clamped vertically so the curve cannot leave the widget.
  Path _smoothPath(List<Offset> points, double top, double bottom) {
    final Path path = Path()..moveTo(points.first.dx, points.first.dy);
    final int count = points.length;
    for (int i = 0; i < count - 1; i++) {
      final Offset p0 = i > 0 ? points[i - 1] : points[i];
      final Offset p1 = points[i];
      final Offset p2 = points[i + 1];
      final Offset p3 = i + 2 < count ? points[i + 2] : p2;
      final double c1x = p1.dx + (p2.dx - p0.dx) / 6;
      final double c1y = (p1.dy + (p2.dy - p0.dy) / 6).clamp(top, bottom);
      final double c2x = p2.dx - (p3.dx - p1.dx) / 6;
      final double c2y = (p2.dy - (p3.dy - p1.dy) / 6).clamp(top, bottom);
      path.cubicTo(c1x, c1y, c2x, c2y, p2.dx, p2.dy);
    }
    return path;
  }

  @override
  bool shouldRepaint(covariant _SparklinePainter oldDelegate) {
    return oldDelegate.color != color ||
        oldDelegate.strokeWidth != strokeWidth ||
        oldDelegate.showEndDot != showEndDot ||
        !_sameValues(oldDelegate.values, values);
  }

  static bool _sameValues(List<double> a, List<double> b) {
    if (identical(a, b)) {
      return true;
    }
    if (a.length != b.length) {
      return false;
    }
    for (int i = 0; i < a.length; i++) {
      if (a[i] != b[i]) {
        return false;
      }
    }
    return true;
  }

  @override
  bool shouldRebuildSemantics(covariant _SparklinePainter oldDelegate) => false;
}

/// A tiny status dot that gently pulses a ring when [active].
///
/// The widget's footprint is `size * 2.4` square so the pulse ring never
/// changes layout.
///
/// ```dart
/// PulseDot(color: palette.success, size: 8, active: connected)
/// ```
class PulseDot extends StatefulWidget {
  /// Creates a pulse dot.
  const PulseDot({
    super.key,
    this.color,
    this.size = 8,
    this.active = true,
  });

  /// Dot colour; defaults to the palette success colour.
  final Color? color;

  /// Core dot diameter.
  final double size;

  /// Whether the pulse ring animates. `false` renders a calm, static dot.
  final bool active;

  @override
  State<PulseDot> createState() => _PulseDotState();
}

class _PulseDotState extends State<PulseDot> with SingleTickerProviderStateMixin {
  late final AnimationController _pulse = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1800),
  );

  @override
  void initState() {
    super.initState();
    // No MediaQuery access before didChangeDependencies; start optimistically
    // and let didChangeDependencies stop it for reduce-motion.
    if (widget.active) {
      _pulse.repeat();
    }
  }

  @override
  void didUpdateWidget(PulseDot oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.active != widget.active) {
      _sync();
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _sync();
  }

  void _sync() {
    final bool reduceMotion =
        MediaQuery.maybeDisableAnimationsOf(context) ?? false;
    if (widget.active && !reduceMotion) {
      if (!_pulse.isAnimating) {
        _pulse.repeat();
      }
    } else {
      _pulse
        ..stop()
        ..value = 0;
    }
  }

  @override
  void dispose() {
    _pulse.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final double size = widget.size <= 0 ? 8.0 : widget.size;
    return SizedBox(
      width: size * 2.4,
      height: size * 2.4,
      child: RepaintBoundary(
        child: CustomPaint(
          painter: _PulseDotPainter(
            animation: _pulse,
            active: widget.active,
            color: widget.color ?? palette.success,
            dotSize: size,
          ),
        ),
      ),
    );
  }
}

class _PulseDotPainter extends CustomPainter {
  _PulseDotPainter({
    required this.animation,
    required this.active,
    required this.color,
    required this.dotSize,
  }) : super(repaint: active ? animation : null);

  final Animation<double> animation;
  final bool active;
  final Color color;
  final double dotSize;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) {
      return;
    }
    final Offset center = size.center(Offset.zero);
    final double coreRadius = math.min(dotSize / 2, size.shortestSide / 2);

    // Soft halo.
    canvas.drawCircle(
      center,
      coreRadius * 2.0,
      Paint()
        ..shader = ui.Gradient.radial(
          center,
          coreRadius * 2.0,
          <Color>[
            color.withValues(alpha: 0.22),
            color.withValues(alpha: 0.0),
          ],
        ),
    );

    if (active) {
      final double phase = animation.value;
      final double ringRadius = coreRadius + phase * coreRadius * 2.2;
      final double alpha = (1 - phase) * 0.55;
      canvas.drawCircle(
        center,
        ringRadius,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.2
          ..color = color.withValues(alpha: alpha),
      );
    }

    canvas.drawCircle(center, coreRadius, Paint()..color = color);
  }

  @override
  bool shouldRepaint(covariant _PulseDotPainter oldDelegate) {
    return oldDelegate.active != active ||
        oldDelegate.color != color ||
        oldDelegate.dotSize != dotSize ||
        oldDelegate.animation != animation;
  }

  @override
  bool shouldRebuildSemantics(covariant _PulseDotPainter oldDelegate) => false;
}
