// The macOS-style window chrome the app draws itself: the traffic-light
// buttons (close / minimize / zoom) and the draggable title surfaces.
//
// The Windows runner removes the native title bar (WM_NCCALCSIZE in
// runner/win32_window.cpp) and hands drag, zoom and minimize back to the
// system through the sharee/window channel, so Aero snap, drag-to-top
// maximize, keyboard shortcuts and the taskbar keep working exactly like a
// native window.

import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show Tooltip;

import '../native_window.dart';
import '../platform.dart';

/// Whether the window is currently maximized ("zoomed"), kept fresh from the
/// runner. Widget tests keep it false.
final ValueNotifier<bool> windowZoomed = ValueNotifier<bool>(false);

/// Wraps [child] so pressing and dragging moves the window, like a macOS
/// title bar; a double-click zooms. Interactive children (buttons, text
/// fields, scrollables) keep their events — the drag only claims pans that
/// nothing else wants.
class WindowDragArea extends StatelessWidget {
  const WindowDragArea({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    if (onAndroid) {
      return child;
    }
    return GestureDetector(
      behavior: HitTestBehavior.translucent,
      onPanStart: (DragStartDetails _) => NativeWindow.startDrag(),
      onDoubleTap: NativeWindow.toggleZoom,
      child: child,
    );
  }
}

/// The three macOS window buttons: close (red), minimize (yellow) and
/// zoom (green). The glyphs appear when the group is hovered, like macOS.
class MacTrafficLights extends StatefulWidget {
  const MacTrafficLights({super.key});

  @override
  State<MacTrafficLights> createState() => _MacTrafficLightsState();
}

class _MacTrafficLightsState extends State<MacTrafficLights> {
  bool _hover = false;

  // macOS geometry: 12 px dots on a 20 px pitch.
  static const double _dot = 12;
  static const double _pitch = 20;

  static const Color _close = Color(0xFFFF5F57);
  static const Color _minimize = Color(0xFFFEBC2E);
  static const Color _zoom = Color(0xFF28C840);

  @override
  Widget build(BuildContext context) {
    if (onAndroid) {
      return const SizedBox.shrink();
    }
    return MouseRegion(
      cursor: SystemMouseCursors.basic,
      onEnter: (_) => setState(() => _hover = true),
      onExit: (_) => setState(() => _hover = false),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          _TrafficLight(
            color: _close,
            hovered: _hover,
            kind: _GlyphKind.close,
            tooltip: 'Close',
            onTap: NativeWindow.closeWindow,
          ),
          _TrafficLight(
            color: _minimize,
            hovered: _hover,
            kind: _GlyphKind.minimize,
            tooltip: 'Minimize',
            onTap: NativeWindow.minimize,
          ),
          _TrafficLight(
            color: _zoom,
            hovered: _hover,
            kind: _GlyphKind.zoom,
            tooltip: 'Zoom',
            onTap: NativeWindow.toggleZoom,
          ),
        ],
      ),
    );
  }
}

enum _GlyphKind { close, minimize, zoom }

class _TrafficLight extends StatelessWidget {
  const _TrafficLight({
    required this.color,
    required this.hovered,
    required this.kind,
    required this.tooltip,
    required this.onTap,
  });

  final Color color;
  final bool hovered;
  final _GlyphKind kind;
  final String tooltip;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: tooltip,
      waitDuration: const Duration(milliseconds: 600),
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          onTap: onTap,
          child: SizedBox(
            width: _MacTrafficLightsState._pitch,
            height: _MacTrafficLightsState._pitch,
            child: Center(
              child: Container(
                width: _MacTrafficLightsState._dot,
                height: _MacTrafficLightsState._dot,
                decoration:
                    BoxDecoration(shape: BoxShape.circle, color: color),
                child: hovered
                    ? CustomPaint(
                        painter: _GlyphPainter(kind, const Color(0x73000000)))
                    : null,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Draws the glyphs macOS puts inside the dots: a slim ×, a dash, and the
/// pair of corner triangles that means "zoom".
class _GlyphPainter extends CustomPainter {
  const _GlyphPainter(this.kind, this.color);

  final _GlyphKind kind;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final Paint paint = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.2
      ..strokeCap = StrokeCap.round;
    final double w = size.width;

    if (kind == _GlyphKind.close) {
      final double inset = w * 0.28;
      canvas.drawLine(Offset(inset, inset), Offset(w - inset, w - inset), paint);
      canvas.drawLine(Offset(w - inset, inset), Offset(inset, w - inset), paint);
    } else if (kind == _GlyphKind.minimize) {
      final double inset = w * 0.24;
      canvas.drawLine(Offset(inset, w / 2), Offset(w - inset, w / 2), paint);
    } else {
      // Zoom: two triangles hugging the top-left and bottom-right corners.
      paint.style = PaintingStyle.fill;
      final Path topLeft = Path()
        ..moveTo(w * 0.20, w * 0.20)
        ..lineTo(w * 0.20, w * 0.52)
        ..lineTo(w * 0.52, w * 0.20)
        ..close();
      final Path bottomRight = Path()
        ..moveTo(w * 0.80, w * 0.80)
        ..lineTo(w * 0.80, w * 0.48)
        ..lineTo(w * 0.48, w * 0.80)
        ..close();
      canvas.drawPath(topLeft, paint);
      canvas.drawPath(bottomRight, paint);
    }
  }

  @override
  bool shouldRepaint(_GlyphPainter oldDelegate) =>
      oldDelegate.kind != kind || oldDelegate.color != color;
}
