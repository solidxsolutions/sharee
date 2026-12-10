// Grain / film-noise texture for the Sharee Liquid Glass look.
//
// A single `drawRawPoints` call paints ~900 one-pixel dots over the surface.
// The dot field is deterministic (fixed seed) and is regenerated only when the
// available size changes, so [GrainPainter] can sit in a repaint boundary and
// cost effectively nothing per frame.
//
// Usage:
//   AuroraBackdrop(grain: true, child: ...)          // subtle global grain
//   GrainOverlay(child: ...)                         // or wrap any subtree
//   GlassPanel(grain: true, child: ...)              // grain on a single panel

import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../theme.dart';

/// Deterministic, very subtle paper grain.
///
/// The painter is cheap: dot positions are generated once per size and painted
/// with a single [Canvas.drawRawPoints] call. It never animates.
class GrainPainter extends CustomPainter {
  /// Creates a grain painter.
  ///
  /// - [color] is the tint of the dots (use a low-alpha white for dark themes
  ///   and a low-alpha black for light themes).
  /// - [opacity] is a 0..1 multiplier over the already-subtle base alpha.
  /// - [density] scales the number of dots (1.0 ≈ 900 dots at 1240×780).
  GrainPainter({
    this.color = const Color(0xFFFFFFFF),
    this.opacity = 1.0,
    this.density = 1.0,
    this.seed = 0x5EED,
  })  : assert(opacity >= 0 && opacity <= 1),
        assert(density > 0);

  /// Tint of the grain dots.
  final Color color;

  /// Global alpha multiplier (0..1).
  final double opacity;

  /// Number of dots multiplier.
  final double density;

  /// Random seed; change it for a different pattern.
  final int seed;

  /// Baseline dot count for a 1240×780 window.
  static const int _baseDots = 900;

  Size? _cachedSize;
  Float32List? _points;
  double _cachedDensity = double.nan;
  ui.Paint? _paint;
  Color? _cachedColor;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || size.width.isNaN || size.height.isNaN) {
      return;
    }
    if (_points == null ||
        _cachedSize != size ||
        _cachedDensity != density ||
        _cachedColor != color) {
      _buildPoints(size);
    }
    final Float32List? positions = _points;
    final ui.Paint? paint = _paint;
    if (positions == null || positions.isEmpty || paint == null) {
      return;
    }
    canvas.drawRawPoints(ui.PointMode.points, positions, paint);
  }

  void _buildPoints(Size size) {
    _cachedSize = size;
    _cachedDensity = density;
    _cachedColor = color;

    final int dotCount = (_baseDots * density).round().clamp(16, 6000);
    final Float32List points = Float32List(dotCount * 2);
    // Small LCG: deterministic across runs/rebuilds.
    int state = seed == 0 ? 0x9E3779B9 : seed;
    for (int i = 0; i < dotCount; i++) {
      state = (state * 1664525 + 1013904223) & 0x7FFFFFFF;
      final double x = (state % 100000) / 100000.0;
      state = (state * 1664525 + 1013904223) & 0x7FFFFFFF;
      final double y = (state % 100000) / 100000.0;
      points[i * 2] = x * size.width;
      points[i * 2 + 1] = y * size.height;
    }
    _points = points;

    // 0.028 peak alpha reads as texture without ever muddying text.
    final double alpha = (color.a * 0.028 * opacity).clamp(0.0, 1.0);
    _paint = ui.Paint()
      ..color = color.withValues(alpha: alpha)
      ..strokeWidth = 1.0
      ..strokeCap = ui.StrokeCap.round
      ..isAntiAlias = false;
  }

  @override
  bool shouldRepaint(covariant GrainPainter oldDelegate) {
    return oldDelegate.color != color ||
        oldDelegate.opacity != opacity ||
        oldDelegate.density != density ||
        oldDelegate.seed != seed;
  }

  @override
  bool shouldRebuildSemantics(covariant GrainPainter oldDelegate) => false;
}

/// Paints [GrainPainter] on top of [child] (non-interactive, layout-neutral).
///
/// The overlay ignores pointers and lives in its own repaint boundary; it does
/// not change layout. The tint follows the ambient [AppPalette] unless [color]
/// is given.
class GrainOverlay extends StatelessWidget {
  /// Wraps [child] with a very subtle, static grain texture.
  const GrainOverlay({
    super.key,
    required this.child,
    this.opacity = 1.0,
    this.density = 1.0,
    this.color,
    this.enabled = true,
  });

  /// The content below the grain.
  final Widget child;

  /// Alpha multiplier for the grain (0..1).
  final double opacity;

  /// Dot-count multiplier.
  final double density;

  /// Optional explicit grain tint.
  final Color? color;

  /// Set to false to skip painting entirely (still lays out [child]).
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    if (!enabled) {
      return child;
    }
    final Color tint = color ?? defaultGrainTint(AppPalette.of(context));
    return Stack(
      children: <Widget>[
        child,
        Positioned.fill(
          child: IgnorePointer(
            child: RepaintBoundary(
              child: CustomPaint(
                isComplex: false,
                willChange: false,
                painter: GrainPainter(
                  color: tint,
                  opacity: opacity,
                  density: density,
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}

/// Sensible grain tint for a palette: white dust in dark mode, graphite dust in
/// light mode. Used by [GrainOverlay] and by `AuroraBackdrop(grain: true)`.
Color defaultGrainTint(AppPalette palette) => palette.isDark
    ? const Color(0xFFFFFFFF)
    : const Color(0xFF10131A);
