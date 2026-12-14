// Living aurora backdrop for the Sharee Liquid Glass UI.
//
// [AuroraBackdrop] paints the whole window background itself:
//
//   1. a vertical three-stop gradient (palette.bgTop → bgMid → bgBottom),
//   2. four large, very soft radial "aurora blobs" that drift slowly with
//      different phases / speeds (dark mode uses additive blending so the blobs
//      glow like a real aurora; light mode keeps them as pastel washes),
//   3. a gentle vignette to seat floating glass panels,
//   4. optionally a static film-grain layer (see noise.dart).
//
// The widget holds exactly one [AnimationController] (34 s loop, linear drive –
// the motion itself is sinusoidal and eased by construction). The painter is
// wrapped in a [RepaintBoundary] and receives the controller through
// `CustomPainter(repaint:)`, so the widget tree itself is *not* rebuilt per
// frame and the painter allocates nothing in `paint()`: the radial shaders,
// gradient paint and blob descriptors are rebuilt only when the palette or the
// size changes.
//
// Static rendering: pass `animated: false` (or have the platform accessibility
// "reduce motion" switch on) and the same painter renders one balanced frame.

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../theme.dart';
import 'noise.dart';

/// An animated aurora backdrop that sits behind the whole application.
///
/// ```dart
/// MaterialApp(
///   home: AuroraBackdrop(
///     animated: true,
///     grain: true,
///     child: AppShell(),
///   ),
/// )
/// ```
///
/// The backdrop is `StackFit.expand`-sized: give it bounded constraints (it is
/// normally the root of a full-window route).
class AuroraBackdrop extends StatefulWidget {
  /// Creates an aurora backdrop around [child].
  const AuroraBackdrop({
    super.key,
    required this.child,
    this.animated = false,
    this.grain = false,
  });

  /// The application content painted on top of the aurora.
  final Widget child;

  /// Whether the blobs drift. `false` renders a still, balanced frame.
  final bool animated;

  /// Adds a very subtle static grain layer above the aurora (below [child]).
  final bool grain;

  @override
  State<AuroraBackdrop> createState() => _AuroraBackdropState();
}

class _AuroraBackdropState extends State<AuroraBackdrop>
    with SingleTickerProviderStateMixin {
  /// One full drift cycle. Long enough to be barely perceptible.
  static const Duration _cycle = Duration(seconds: 34);

  AnimationController? _controller;
  bool _reduceMotion = false;
  // The grain tint is regenerated when the palette changes; keeping it in the
  // state avoids re-reading the palette inside CustomPaint's child builder.
  Color? _grainTint;

  @override
  void initState() {
    super.initState();
    _syncController();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final bool reduce = MediaQuery.maybeDisableAnimationsOf(context) ?? false;
    if (reduce != _reduceMotion) {
      _reduceMotion = reduce;
      _syncController();
    }
  }

  @override
  void didUpdateWidget(AuroraBackdrop oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.animated != widget.animated) {
      _syncController();
    }
  }

  @override
  void dispose() {
    _controller?.dispose();
    _controller = null;
    super.dispose();
  }

  void _syncController() {
    final bool shouldAnimate = widget.animated && !_reduceMotion;
    if (shouldAnimate) {
      _controller ??= AnimationController(vsync: this, duration: _cycle)
        ..repeat(reverse: true);
    } else {
      _controller?.dispose();
      _controller = null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    final Color grainTint = defaultGrainTint(palette);
    if (_grainTint != grainTint) {
      _grainTint = grainTint;
    }
    final Animation<double>? controller = _controller;

    return Stack(
      fit: StackFit.expand,
      children: <Widget>[
        // The aurora itself. isComplex hints the raster cache that this is
        // expensive (worth caching); willChange tells it the layer animates.
        Positioned.fill(
          child: RepaintBoundary(
            child: CustomPaint(
              isComplex: true,
              willChange: controller != null,
              painter: _AuroraPainter(palette: palette, animation: controller),
            ),
          ),
        ),
        if (widget.grain)
          Positioned.fill(
            child: IgnorePointer(
              child: RepaintBoundary(
                child: CustomPaint(
                  isComplex: false,
                  willChange: false,
                  painter: GrainPainter(
                    color: _grainTint ?? grainTint,
                    opacity: 0.7,
                    density: 1.15,
                  ),
                ),
              ),
            ),
          ),
        widget.child,
      ],
    );
  }
}

// ---------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------

/// One drifting radial glow: pre-built shader + paint, plus its motion params.
class _Glow {
  _Glow({
    required this.paint,
    required this.radius,
    required this.baseX,
    required this.baseY,
    required this.driftX,
    required this.driftY,
    required this.speed,
    required this.phase,
    required this.breath,
  });

  /// Paint with a radial shader centred on (0, 0) at [radius].
  final ui.Paint paint;

  /// Shader radius in logical pixels (centre is the origin; the canvas is
  /// translated to the blob centre before drawing).
  final double radius;

  /// Base centre as a ratio of the canvas width/height.
  final double baseX;
  final double baseY;

  /// Drift amplitude as a ratio of the canvas width/height.
  final double driftX;
  final double driftY;

  /// Drift speed in cycles per animation cycle.
  final double speed;

  /// Drift phase (0..1).
  final double phase;

  /// Radius breathing amplitude (ratio, e.g. 0.05 = ±5 %).
  final double breath;
}

class _AuroraPainter extends CustomPainter {
  _AuroraPainter({required this.palette, required this.animation})
      : super(repaint: animation);

  final AppPalette palette;
  final Animation<double>? animation;

  // ---- Caches: rebuilt only when palette or size changes. ----
  AppPalette? _cachedPalette;
  Size? _cachedSize;
  ui.Paint? _background;
  ui.Paint? _vignette;
  final List<_Glow> _glows = <_Glow>[];

  /// Static frame chosen for `animated: false`: the blobs are at a balanced
  /// position rather than all in their start corner.
  static const double _staticPhase = 0.37;

  static const List<double> _baseX = <double>[-0.05, 0.78, 0.92, 0.18];
  static const List<double> _baseY = <double>[0.02, -0.10, 0.72, 0.98];
  static const List<double> _radiusFactor = <double>[0.66, 0.58, 0.52, 0.48];
  static const List<double> _driftX = <double>[0.07, 0.05, 0.06, 0.05];
  static const List<double> _driftY = <double>[0.05, 0.07, 0.06, 0.08];
  static const List<double> _speed = <double>[0.11, -0.085, 0.065, -0.10];
  static const List<double> _phase = <double>[0.0, 0.32, 0.61, 0.85];
  static const List<double> _breath = <double>[0.055, 0.04, 0.065, 0.05];

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || size.width <= 0 || size.height <= 0) {
      return;
    }
    final double t = animation?.value ?? _staticPhase;
    if (!identical(_cachedPalette, palette) || _cachedSize != size) {
      _rebuild(size);
    }
    final ui.Paint? background = _background;
    if (background == null) {
      return;
    }

    canvas.drawRect(Offset.zero & size, background);

    final double w = size.width;
    final double h = size.height;
    for (int i = 0; i < _glows.length; i++) {
      final _Glow glow = _glows[i];
      final double angle = 2 * math.pi * (t * glow.speed + glow.phase);
      final double angleY = angle + math.pi * 0.5;
      final double cx = glow.baseX * w + math.sin(angle) * glow.driftX * w;
      final double cy = glow.baseY * h + math.cos(angleY) * glow.driftY * h;
      final double scale = 1.0 + glow.breath * math.sin(angle + math.pi * 0.45);

      canvas.save();
      canvas.translate(cx, cy);
      if (scale != 1.0) {
        canvas.scale(scale, scale);
      }
      canvas.drawCircle(Offset.zero, glow.radius, glow.paint);
      canvas.restore();
    }

    // Overlapping ribbons give the frosted surfaces a contour to refract.
    final bool dark = palette.isDark;
    final Path swell = Path()
      ..moveTo(0, h * 0.82)
      ..cubicTo(w * 0.36, h * 1.05, w * 0.62, h * 0.43, w, h * 0.52)
      ..lineTo(w, h)
      ..lineTo(0, h)
      ..close();
    final Path crest = Path()
      ..moveTo(0, h * 0.58)
      ..cubicTo(w * 0.32, h * 0.54, w * 0.55, h * 1.13, w, h * 0.71)
      ..lineTo(w, h)
      ..lineTo(0, h)
      ..close();
    for (final Path wave in <Path>[swell, crest]) {
      final Rect bounds = wave.getBounds();
      canvas.drawPath(wave, Paint()
        ..shader = ui.Gradient.linear(bounds.topCenter, bounds.bottomCenter,
          dark
              ? const <Color>[Color(0x383877FF), Color(0x041086CA)]
              : const <Color>[Color(0x55FFFFFF), Color(0x144988FF)]));
      canvas.drawPath(wave, Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1
        ..shader = ui.Gradient.linear(bounds.topCenter, bounds.bottomCenter,
          <Color>[Color(dark ? 0x377AD8FF : 0xC0FFFFFF), const Color(0x00FFFFFF)]));
    }

    final ui.Paint? vignette = _vignette;
    if (vignette != null) {
      canvas.drawRect(Offset.zero & size, vignette);
    }
  }

  void _rebuild(Size size) {
    _cachedPalette = palette;
    _cachedSize = size;
    final double w = size.width;
    final double h = size.height;
    final double longest = math.max(w, h);

    // 1. Base vertical gradient.
    _background = ui.Paint()
      ..shader = ui.Gradient.linear(
        Offset(0, 0),
        Offset(0, h),
        <Color>[palette.bgTop, palette.bgMid, palette.bgBottom],
        <double>[0.0, 0.52, 1.0],
      );

    // 2. Radial aurora blobs. Dark mode combines additively so overlapping
    //    glows read as light rather than mud.
    final List<Color> blobs = palette.auroraBlobs.isEmpty
        ? <Color>[palette.accent]
        : palette.auroraBlobs;
    final bool dark = palette.isDark;
    final double peak = dark ? 0.31 : 0.52;
    final double mid = dark ? 0.11 : 0.19;
    _glows.clear();
    for (int i = 0; i < 4; i++) {
      final Color color = blobs[i % blobs.length];
      final double radius = longest * _radiusFactor[i];
      final ui.Paint paint = ui.Paint()
        ..shader = ui.Gradient.radial(
          Offset.zero,
          radius,
          <Color>[
            color.withValues(alpha: peak),
            color.withValues(alpha: mid),
            color.withValues(alpha: 0.0),
          ],
          <double>[0.0, 0.48, 1.0],
          TileMode.clamp,
        );
      if (dark) {
        // Additive glow on near-black backgrounds.
        paint.blendMode = BlendMode.plus;
      }
      _glows.add(
        _Glow(
          paint: paint,
          radius: radius,
          baseX: _baseX[i],
          baseY: _baseY[i],
          driftX: _driftX[i],
          driftY: _driftY[i],
          speed: _speed[i],
          phase: _phase[i],
          breath: _breath[i],
        ),
      );
    }

    // 3. Vignette: clear in the middle, slightly deeper at the edges, so
    //    floating panels sit on a grounded background.
    final Color edge = Color.lerp(
      palette.bgBottom,
      dark ? const Color(0xFF000000) : const Color(0xFF6B7A99),
      dark ? 0.35 : 0.16,
    )!;
    final ui.Gradient vignetteGradient = ui.Gradient.radial(
      Offset(w * 0.5, h * 0.5),
      longest * 0.78,
      <Color>[
        edge.withValues(alpha: 0.0),
        edge.withValues(alpha: dark ? 0.20 : 0.0),
      ],
      <double>[0.52, 1.0],
    );
    _vignette = ui.Paint()..shader = vignetteGradient;
  }

  @override
  bool shouldRepaint(covariant _AuroraPainter oldDelegate) {
    return !identical(oldDelegate.palette, palette) ||
        oldDelegate.animation != animation;
  }

  @override
  bool shouldRebuildSemantics(covariant _AuroraPainter oldDelegate) => false;
}
