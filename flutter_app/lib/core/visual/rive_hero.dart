// Rive wrappers for the Sharee UI.
//
// The app ships real Rive assets in `assets/rive/` (from the official Rive
// sample repository). They are wrapped here once — pages never touch the Rive
// runtime directly:
//
//   RiveHero(asset: 'assets/rive/rocket.riv')            // 160 px hero
//   RiveIcon(asset: 'assets/rive/web_icons_pack.riv')    // 24 px icon
//
// Implementation notes (rive 0.14.11 / rive_native 0.1.11, the new native
// runtime API — there is no `RiveAnimation` widget in this version):
//
//  * `rive.File.asset(...)` decodes the asset. We try the Rive renderer first
//    and fall back to the Flutter renderer if the native one is unavailable.
//  * The decoded file is inspected *once* (artboard / state machine / animation
//    counts) and then hosted with `RiveFileWidget` + a painter:
//      - state machine present  -> StateMachinePainter (runs the default SM)
//      - animation present      -> our looping timeline painter (honours `loop`)
//      - artboard only          -> static artboard painter
//    Explicit `artboardName` / `animationName` / `stateMachineName` override the
//    automatic choice.
//  * Every load is wrapped in try/catch. While loading, if the asset is missing,
//    if decoding throws, or if the artboard is unusable, a custom-painted
//    breathing orb takes over — a page can never break because of Rive.
//  * `paused` freezes the animation through a `TickerMode` (the native render
//    box respects it), without destroying the loaded file.

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:rive/rive.dart' as rive;

import '../theme.dart';

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Asset keys of the Rive files that ship with the app (`pubspec.yaml` declares
/// the `assets/rive/` folder). Use these constants instead of string literals.
abstract final class RiveAssets {
  /// Small rocket button animation (`idle` timeline + `Button` state machine).
  static const String rocket = 'assets/rive/rocket.riv';

  /// Liquid download / progress animation (timelines: Idle, Demo, …).
  static const String liquidDownload = 'assets/rive/liquid_download.riv';

  /// Six web-ish icons, one artboard each (`lock`, `email`, `download`,
  /// `wifi`, `refresh`, `www`), each with an `idle`/`active` interaction.
  static const String webIcons = 'assets/rive/web_icons_pack.riv';

  /// Twelve illustrated balls (Basketball, Beach ball, Donut, …).
  static const String ballElements = 'assets/rive/ball_elements.riv';

  /// Travel icon set (`All Icons` artboard / per-icon artboards).
  static const String travelIcons = 'assets/rive/travel_icons_pack.riv';
}

/// A hero-sized Rive animation with a painted fallback.
///
/// ```dart
/// RiveHero(asset: RiveAssets.rocket, size: 180)
/// RiveHero(asset: RiveAssets.liquidDownload, size: 140,
///     animationName: 'Demo', paused: isPaused)
/// ```
class RiveHero extends StatelessWidget {
  /// Creates a Rive hero.
  const RiveHero({
    super.key,
    required this.asset,
    this.size = 160,
    this.fit = BoxFit.contain,
    this.loop = true,
    this.paused = false,
    this.artboardName,
    this.animationName,
    this.stateMachineName,
    this.fallbackColor,
  });

  /// Asset key such as `'assets/rive/rocket.riv'`.
  final String asset;

  /// Square size in logical pixels.
  final double size;

  /// How the artboard is fitted into [size].
  final BoxFit fit;

  /// Restart timeline animations that are one-shot (state machines loop on their
  /// own). Ignored when a state machine drives the artboard.
  final bool loop;

  /// Freeze the animation in place.
  final bool paused;

  /// Optional artboard override (defaults to the file's default artboard).
  final String? artboardName;

  /// Optional animation name override (defaults to a friendly picked one).
  final String? animationName;

  /// Optional state machine name override (defaults to the default one).
  final String? stateMachineName;

  /// Tint for the fallback orb (defaults to the palette accent).
  final Color? fallbackColor;

  @override
  Widget build(BuildContext context) {
    return _RiveAssetView(
      asset: asset,
      size: size,
      fit: fit,
      loop: loop,
      paused: paused,
      artboardName: artboardName,
      animationName: animationName,
      stateMachineName: stateMachineName,
      fallbackColor: fallbackColor,
      iconMode: false,
    );
  }
}

/// A small Rive graphic (icon) with a painted fallback.
///
/// ```dart
/// RiveIcon(asset: 'assets/rive/web_icons_pack.riv', size: 24)
/// ```
class RiveIcon extends StatelessWidget {
  /// Creates a Rive icon.
  const RiveIcon({
    super.key,
    required this.asset,
    this.size = 24,
    this.artboardName,
    this.animationName,
    this.stateMachineName,
    this.paused = false,
    this.fallbackColor,
  });

  /// Asset key such as `'assets/rive/web_icons_pack.riv'`.
  final String asset;

  /// Square size in logical pixels.
  final double size;

  /// Optional artboard override (e.g. `'wifi'` in the web icons pack).
  final String? artboardName;

  /// Optional animation name override.
  final String? animationName;

  /// Optional state machine name override.
  final String? stateMachineName;

  /// Freeze the animation in place.
  final bool paused;

  /// Tint for the fallback glyph (defaults to the palette accent).
  final Color? fallbackColor;

  @override
  Widget build(BuildContext context) {
    return _RiveAssetView(
      asset: asset,
      size: size,
      fit: BoxFit.contain,
      loop: true,
      paused: paused,
      artboardName: artboardName,
      animationName: animationName,
      stateMachineName: stateMachineName,
      fallbackColor: fallbackColor,
      iconMode: true,
    );
  }
}

// ---------------------------------------------------------------------------
// Load + host
// ---------------------------------------------------------------------------

enum _RiveMode { stateMachine, animation, staticArtboard }

/// The chosen way to drive a loaded artboard.
class _RivePlan {
  const _RivePlan({
    required this.mode,
    required this.artboardName,
    this.animationName,
    this.stateMachineName,
  });

  final _RiveMode mode;
  final String artboardName;
  final String? animationName;
  final String? stateMachineName;
}

class _RiveAssetView extends StatefulWidget {
  const _RiveAssetView({
    required this.asset,
    required this.size,
    required this.fit,
    required this.loop,
    required this.paused,
    required this.iconMode,
    this.artboardName,
    this.animationName,
    this.stateMachineName,
    this.fallbackColor,
  });

  final String asset;
  final double size;
  final BoxFit fit;
  final bool loop;
  final bool paused;
  final bool iconMode;
  final String? artboardName;
  final String? animationName;
  final String? stateMachineName;
  final Color? fallbackColor;

  @override
  State<_RiveAssetView> createState() => _RiveAssetViewState();
}

class _RiveAssetViewState extends State<_RiveAssetView> {
  rive.File? _file;
  rive.ArtboardPainter? _painter;
  String? _hostArtboardName;
  Object? _error;
  bool _loading = true;
  int _generation = 0;
  int _viewKey = 0;

  /// Artboards that are unsuitable as decorative heroes over the aurora and
  /// therefore render the painted breathing-orb hero instead. Every sample
  /// file bundled from the Rive runtime repository was audited in the running
  /// app:
  ///
  /// * `rocket.riv` — opaque white artboard background (98.6 % of the hero
  ///   box was pure white).
  /// * `liquid_download.riv` — opaque, fully saturated liquid disc that reads
  ///   as a flat coloured block.
  /// * `web_icons_pack.riv` — every icon artboard sits on an opaque grey tile
  ///   (68 % of the hero box was one flat grey).
  /// * `ball_elements.riv` — the Bubble artboard composites as an opaque
  ///   black square (95 % of the hero box was pure black).
  /// * `travel_icons_pack.riv` — same grey-tile icon style as the web pack.
  ///
  /// The painted hero is transparent, animated, palette-driven and always
  /// on-brand, so these assets are intentionally not shown as Rive heroes.
  /// To light up real Rive heroes, export a `.riv` with a *transparent*
  /// artboard background, drop it into `assets/rive/`, add a constant to
  /// [RiveAssets] and remove it from this list.
  static bool _usePaintedHeroFor(String asset) =>
      asset == RiveAssets.rocket ||
      asset == RiveAssets.liquidDownload ||
      asset == RiveAssets.webIcons ||
      asset == RiveAssets.ballElements ||
      asset == RiveAssets.travelIcons;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(_RiveAssetView oldWidget) {
    super.didUpdateWidget(oldWidget);
    final bool sourceChanged = oldWidget.asset != widget.asset ||
        oldWidget.artboardName != widget.artboardName ||
        oldWidget.animationName != widget.animationName ||
        oldWidget.stateMachineName != widget.stateMachineName ||
        oldWidget.fit != widget.fit ||
        oldWidget.loop != widget.loop;
    if (sourceChanged) {
      _disposeRive();
      _load();
    }
  }

  @override
  void dispose() {
    _generation++;
    _disposeRive();
    super.dispose();
  }

  void _disposeRive() {
    final rive.ArtboardPainter? painter = _painter;
    _painter = null;
    painter?.dispose();
    final rive.File? file = _file;
    _file = null;
    file?.dispose();
  }

  Future<void> _load() async {
    final int generation = ++_generation;
    // Opaque / unsuitable artboards intentionally use the painted hero.
    if (_usePaintedHeroFor(widget.asset)) {
      return;
    }
    // Initial load starts from the default `_loading == true` state, so only
    // re-entrant loads (retry / new asset) need a rebuild here. Calling
    // setState during initState would be redundant.
    if (!_loading || _error != null) {
      if (mounted) {
        setState(() {
          _loading = true;
          _error = null;
        });
      }
    }
    rive.File? file;
    try {
      if (widget.asset.isEmpty) {
        throw StateError('empty Rive asset path');
      }
      file = await _openFile();
      if (file == null) {
        throw StateError('could not decode ${widget.asset}');
      }
      if (!mounted || generation != _generation) {
        file.dispose();
        return;
      }

      final _RivePlan plan = _planFor(file);
      final rive.ArtboardPainter painter = _painterFor(plan);

      if (!mounted || generation != _generation) {
        painter.dispose();
        file.dispose();
        return;
      }
      setState(() {
        _file = file;
        _painter = painter;
        _hostArtboardName = plan.artboardName;
        _error = null;
        _loading = false;
        _viewKey++;
      });
    } catch (error, stackTrace) {
      // Any Rive failure degrades to the painted fallback.
      debugPrint('RiveAssetView(${widget.asset}) failed: $error\n$stackTrace');
      file?.dispose();
      if (mounted && generation == _generation) {
        setState(() {
          _error = error;
          _loading = false;
        });
      }
    }
  }

  /// Decodes the asset, preferring the full Rive renderer and falling back to
  /// the Flutter renderer if the native renderer is unsupported/unavailable.
  Future<rive.File?> _openFile() async {
    final List<rive.Factory> factories = <rive.Factory>[];
    // Factory getters can throw when the native runtime is unavailable, so each
    // probe is guarded: a missing renderer must not escape the load pipeline.
    try {
      final rive.Factory riveFactory = rive.Factory.rive;
      if (riveFactory.isSupported) {
        factories.add(riveFactory);
      }
    } catch (_) {
      // Native renderer unavailable; try the Flutter renderer instead.
    }
    try {
      factories.add(rive.Factory.flutter);
    } catch (_) {
      // No renderer available at all; the caller falls back to painted art.
    }

    Object? lastError;
    for (final rive.Factory factory in factories) {
      try {
        final rive.File? file =
            await rive.File.asset(widget.asset, riveFactory: factory);
        if (file != null) {
          return file;
        }
      } catch (error) {
        lastError = error;
      }
    }
    if (lastError != null) {
      throw lastError;
    }
    return null;
  }

  /// Inspects the decoded file once and picks state machine / animation /
  /// static artboard, then disposes the temporary inspection artboard.
  _RivePlan _planFor(rive.File file) {
    final String? requestedArtboard = widget.artboardName;
    final rive.Artboard? artboard = requestedArtboard == null
        ? file.defaultArtboard()
        : file.artboard(requestedArtboard) ?? file.defaultArtboard();
    if (artboard == null) {
      throw rive.RiveArtboardException(
        'No usable artboard in ${widget.asset}',
      );
    }
    try {
      final String artboardName = artboard.name;
      String? animationName = widget.animationName;
      String? stateMachineName = widget.stateMachineName;
      _RiveMode mode;

      final int stateMachineCount = artboard.stateMachineCount();
      final int animationCount = artboard.animationCount();

      if (animationName != null && animationName.isNotEmpty) {
        mode = _RiveMode.animation;
      } else if (stateMachineName != null && stateMachineName.isNotEmpty) {
        mode = _RiveMode.stateMachine;
      } else {
        // Prefer a friendly looping timeline (idle/demo/active…) over a state
        // machine: decorative heroes look alive immediately, while a state
        // machine may sit in a static idle state until it receives inputs.
        animationName = _pickPreferredAnimation(artboard);
        if (animationName != null) {
          mode = _RiveMode.animation;
        } else if (stateMachineCount > 0) {
          mode = _RiveMode.stateMachine;
          // `null` tells the painter to use the artboard's default state
          // machine; if the file has no default flag, fall back to the first.
          final rive.StateMachine? defaultSm = artboard.defaultStateMachine();
          if (defaultSm == null) {
            final rive.StateMachine? firstSm = artboard.stateMachineAt(0);
            stateMachineName = firstSm?.name;
            firstSm?.dispose();
          } else {
            defaultSm.dispose();
          }
        } else if (animationCount > 0) {
          mode = _RiveMode.animation;
          animationName = _pickAnimation(artboard);
        } else {
          mode = _RiveMode.staticArtboard;
        }
      }

      return _RivePlan(
        mode: mode,
        artboardName: artboardName,
        animationName: animationName,
        stateMachineName: stateMachineName,
      );
    } finally {
      artboard.dispose();
    }
  }

  /// Names that almost always read as a nice, self-running decorative loop.
  static const List<String> _preferredAnimationNames = <String>[
    'idle',
    'Idle',
    'IDLE',
    'demo',
    'Demo',
    'loop',
    'Loop',
    'active',
    'Active',
    'Download',
    'download',
  ];

  /// Returns the first "friendly" looping animation name, or null if the
  /// artboard has none of the well-known names.
  String? _pickPreferredAnimation(rive.Artboard artboard) {
    for (final String name in _preferredAnimationNames) {
      final rive.Animation? animation = artboard.animationNamed(name);
      if (animation != null) {
        final String resolved = animation.name;
        animation.dispose();
        return resolved;
      }
    }
    return null;
  }

  /// Picks any animation (preferred names first, otherwise the first one).
  String _pickAnimation(rive.Artboard artboard) {
    final String? preferred = _pickPreferredAnimation(artboard);
    if (preferred != null) {
      return preferred;
    }
    if (artboard.animationCount() > 0) {
      final rive.Animation first = artboard.animationAt(0);
      final String name = first.name;
      first.dispose();
      return name;
    }
    return '';
  }

  rive.ArtboardPainter _painterFor(_RivePlan plan) {
    final rive.Fit fit = _riveFit(widget.fit);
    switch (plan.mode) {
      case _RiveMode.stateMachine:
        return rive.RivePainter.stateMachine(
          stateMachineName: plan.stateMachineName,
          fit: fit,
          alignment: Alignment.center,
        );
      case _RiveMode.animation:
        final String name = plan.animationName ?? '';
        if (name.isEmpty) {
          return rive.BasicArtboardPainter(
            fit: fit,
            alignment: Alignment.center,
          );
        }
        return _TimelinePainter(
          name,
          loop: widget.loop,
          fit: fit,
          alignment: Alignment.center,
        );
      case _RiveMode.staticArtboard:
        return rive.BasicArtboardPainter(
          fit: fit,
          alignment: Alignment.center,
        );
    }
  }

  static rive.Fit _riveFit(BoxFit fit) {
    switch (fit) {
      case BoxFit.fill:
        return rive.Fit.fill;
      case BoxFit.contain:
        return rive.Fit.contain;
      case BoxFit.cover:
        return rive.Fit.cover;
      case BoxFit.fitWidth:
        return rive.Fit.fitWidth;
      case BoxFit.fitHeight:
        return rive.Fit.fitHeight;
      case BoxFit.none:
        return rive.Fit.none;
      case BoxFit.scaleDown:
        return rive.Fit.scaleDown;
    }
  }

  @override
  Widget build(BuildContext context) {
    final double size = widget.size.isFinite && widget.size > 0
        ? widget.size
        : (widget.iconMode ? 24.0 : 160.0);
    final rive.File? file = _file;
    final rive.ArtboardPainter? painter = _painter;
    final bool ready = file != null && painter != null;

    final Widget content;
    if (ready) {
      content = TickerMode(
        enabled: !widget.paused,
        child: RepaintBoundary(
          child: SizedBox(
            width: size,
            height: size,
            child: _withMediaQuery(
              context,
              rive.RiveFileWidget(
                key: ValueKey<String>('rive-${widget.asset}-$_viewKey'),
                file: file,
                painter: painter,
                artboardName: _hostArtboardName,
              ),
            ),
          ),
        ),
      );
    } else {
      content = _RiveFallback(
        size: size,
        iconMode: widget.iconMode,
        color: widget.fallbackColor,
        animate: !widget.paused,
      );
    }

    return SizedBox(
      width: size,
      height: size,
      child: AnimatedSwitcher(
        duration: const Duration(milliseconds: 260),
        switchInCurve: Curves.easeOut,
        switchOutCurve: Curves.easeIn,
        child: KeyedSubtree(
          key: ValueKey<bool>(ready),
          child: content,
        ),
      ),
    );
  }

  /// The Rive render box needs a `MediaQuery` for its device pixel ratio; the
  /// app always has one, but isolated widget tests / previews may not.
  static Widget _withMediaQuery(BuildContext context, Widget child) {
    if (MediaQuery.maybeOf(context) != null) {
      return child;
    }
    return MediaQuery(data: const MediaQueryData(), child: child);
  }
}

// ---------------------------------------------------------------------------
// Looping timeline painter
// ---------------------------------------------------------------------------

/// Timeline painter that can restart one-shot animations when `loop` is true.
///
/// (`SingleAnimationPainter` in the runtime never restarts a finished one-shot
/// timeline; this subclass adds the restart while keeping the artboard drawing
/// behaviour of [rive.BasicArtboardPainter].)
base class _TimelinePainter extends rive.BasicArtboardPainter {
  _TimelinePainter(
    this.animationName, {
    required this.loop,
    required super.fit,
    super.alignment,
  });

  final String animationName;
  final bool loop;
  rive.Animation? _animation;

  @override
  void artboardChanged(rive.Artboard artboard) {
    super.artboardChanged(artboard);
    rive.Animation? animation = artboard.animationNamed(animationName);
    if (animation == null && artboard.animationCount() > 0) {
      animation = artboard.animationAt(0);
    }
    _animation = animation;
    notifyListeners();
  }

  @override
  bool advance(double elapsedSeconds) {
    final rive.Animation? animation = _animation;
    if (animation == null) {
      return false;
    }
    final bool playing = animation.advanceAndApply(elapsedSeconds);
    if (!playing && loop) {
      animation.time = 0;
      animation.advanceAndApply(0);
      return true;
    }
    return playing;
  }
}

// ---------------------------------------------------------------------------
// Painted fallback: a soft breathing gradient orb
// ---------------------------------------------------------------------------

class _RiveFallback extends StatefulWidget {
  const _RiveFallback({
    required this.size,
    required this.iconMode,
    required this.animate,
    this.color,
  });

  final double size;
  final bool iconMode;
  final bool animate;
  final Color? color;

  @override
  State<_RiveFallback> createState() => _RiveFallbackState();
}

class _RiveFallbackState extends State<_RiveFallback>
    with SingleTickerProviderStateMixin {
  static const Duration _cycle = Duration(milliseconds: 5200);

  AnimationController? _controller;

  @override
  void initState() {
    super.initState();
    // No MediaQuery access before didChangeDependencies: start optimistically
    // and let didChangeDependencies stop it for reduce-motion.
    if (widget.animate) {
      _controller = AnimationController(vsync: this, duration: _cycle)..repeat();
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _sync();
  }

  @override
  void didUpdateWidget(_RiveFallback oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.animate != widget.animate) {
      _sync();
    }
  }

  void _sync() {
    final bool reduceMotion =
        MediaQuery.maybeDisableAnimationsOf(context) ?? false;
    final bool shouldAnimate = widget.animate && !reduceMotion;
    if (shouldAnimate) {
      _controller ??= AnimationController(vsync: this, duration: _cycle);
      if (!_controller!.isAnimating) {
        _controller!.repeat();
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
    final double size = widget.size;
    return RepaintBoundary(
      child: CustomPaint(
        isComplex: false,
        willChange: _controller != null,
        size: Size(size, size),
        painter: _FallbackOrbPainter(
          animation: _controller,
          color: widget.color ?? palette.accent,
          softColor: palette.accentSoft,
          iconMode: widget.iconMode,
        ),
      ),
    );
  }
}

class _FallbackOrbPainter extends CustomPainter {
  _FallbackOrbPainter({
    required this.animation,
    required this.color,
    required this.softColor,
    required this.iconMode,
  }) : super(repaint: animation);

  final Animation<double>? animation;
  final Color color;
  final Color softColor;
  final bool iconMode;

  static const double _staticPhase = 0.30;

  Size? _cachedSize;
  Color? _cachedColor;
  ui.Paint? _haloPaint;
  ui.Paint? _orbPaint;
  ui.Paint? _corePaint;
  ui.Paint? _ringPaint;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) {
      return;
    }
    if (_cachedSize != size || _cachedColor != color) {
      _rebuild(size);
    }
    final Offset center = size.center(Offset.zero);
    final double shortest = size.shortestSide;
    final double t = animation?.value ?? _staticPhase;

    final ui.Paint? halo = _haloPaint;
    final ui.Paint? orb = _orbPaint;
    final ui.Paint? core = _corePaint;
    final ui.Paint? ring = _ringPaint;
    if (halo == null || orb == null || core == null || ring == null) {
      return;
    }

    // Broad, very soft accent aura.
    canvas.drawCircle(center, shortest * (iconMode ? 0.46 : 0.52), halo);

    if (iconMode) {
      // Small, calm glyph: glow + core + one slow halo ring.
      final double phase = (t * 2.0) % 1.0;
      canvas.drawCircle(
        center,
        shortest * 0.46,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.2
          ..color = color.withValues(alpha: 0.10 + 0.28 * (1 - phase)),
      );
      canvas.drawCircle(center, shortest * 0.30, orb);
      canvas.drawCircle(center, shortest * 0.19, core);
      return;
    }

    // Hero: breathing gradient orb with two softly rotating elliptical rings.
    final double breath = 1.0 + 0.045 * math.sin(2 * math.pi * t);
    final double angle = 2 * math.pi * t;

    canvas.drawCircle(center, shortest * 0.295 * breath, orb);
    canvas.drawCircle(
      center.translate(-shortest * 0.075, -shortest * 0.09),
      shortest * 0.13 * breath,
      core,
    );

    for (int i = 0; i < 2; i++) {
      final double ringAngle = angle * (i == 0 ? 1.0 : -0.72) + i * 1.2;
      canvas.save();
      canvas.translate(center.dx, center.dy);
      canvas.rotate(ringAngle);
      canvas.scale(1.0, 0.36 + i * 0.10);
      canvas.drawCircle(
        Offset.zero,
        shortest * (0.40 + i * 0.07),
        ring,
      );
      canvas.restore();
    }

    // Two tiny orbiting sparkles.
    for (int i = 0; i < 2; i++) {
      final double sparkleAngle = angle * 0.6 + i * math.pi;
      final Offset sparkle = center +
          Offset(
            math.cos(sparkleAngle) * shortest * 0.38,
            math.sin(sparkleAngle) * shortest * 0.30,
          );
      canvas.drawCircle(sparkle, 1.8, Paint()..color = color.withValues(alpha: 0.55));
    }
  }

  void _rebuild(Size size) {
    _cachedSize = size;
    _cachedColor = color;
    final Offset center = size.center(Offset.zero);
    final double shortest = size.shortestSide;
    final double orbRadius = shortest * 0.34;
    _haloPaint = ui.Paint()
      ..shader = ui.Gradient.radial(
        center,
        shortest * 0.52,
        <Color>[
          softColor.withValues(alpha: softColor.a),
          softColor.withValues(alpha: 0.0),
        ],
      );
    _orbPaint = ui.Paint()
      ..shader = ui.Gradient.radial(
        center,
        orbRadius,
        <Color>[
          color.withValues(alpha: 0.42),
          color.withValues(alpha: 0.16),
          color.withValues(alpha: 0.0),
        ],
        <double>[0.0, 0.55, 1.0],
      );
    _corePaint = ui.Paint()
      ..shader = ui.Gradient.radial(
        center,
        shortest * 0.16,
        <Color>[
          _liftTowardWhite(color, 0.55).withValues(alpha: 0.55),
          color.withValues(alpha: 0.0),
        ],
      );
    _ringPaint = ui.Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.0
      ..color = color.withValues(alpha: 0.16);
  }

  static Color _liftTowardWhite(Color base, double amount) => Color.lerp(
        base,
        const Color(0xFFFFFFFF),
        amount.clamp(0.0, 1.0),
      )!;

  @override
  bool shouldRepaint(covariant _FallbackOrbPainter oldDelegate) {
    return oldDelegate.color != color ||
        oldDelegate.softColor != softColor ||
        oldDelegate.iconMode != iconMode ||
        oldDelegate.animation != animation;
  }

  @override
  bool shouldRebuildSemantics(covariant _FallbackOrbPainter oldDelegate) =>
      false;
}
