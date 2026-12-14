// Sharee design tokens.
//
// The whole UI is custom-painted over a living aurora backdrop, so the design
// system lives here rather than in `ThemeData`: [AppPalette] carries every
// colour used by the shell, the pages and the glass widgets, and is exposed to
// the tree both as a [ThemeExtension] and through [AppPalette.of].
//
// The Material theme built by [buildAppTheme] only exists to configure the few
// stock widgets that are still useful (text selection, scrollbars, tooltips,
// text fields, focus colours) so they do not stick out of the glass look.

import 'package:material_ui/material_ui.dart';

/// Respect the system motion preference for UI transitions.
Duration motionDuration(BuildContext context, int milliseconds) =>
    (MediaQuery.maybeDisableAnimationsOf(context) ?? false)
        ? Duration.zero
        : Duration(milliseconds: milliseconds);

/// Spaces used for padding/gaps. Matches the macOS-ish rhythm of the Slint UI.
class AppSpace {
  const AppSpace._();

  static const double xs = 4;
  static const double s = 8;
  static const double m = 12;
  static const double l = 16;
  static const double xl = 24;
  static const double xxl = 32;
}

/// Corner radii. Panels are large and soft, controls are macOS-ish.
class AppRadius {
  const AppRadius._();

  static const double s = 18;
  static const double m = 25;
  static const double l = 32;
  static const double xl = 38;
  static const double pill = 999;
}

/// All colours of one appearance (light or dark).
///
/// Instances are immutable and exposed through the Material [ThemeData] as a
/// [ThemeExtension]; [AppPalette.of] is the normal way to read them.
@immutable
class AppPalette extends ThemeExtension<AppPalette> {
  const AppPalette({
    required this.isDark,
    required this.bgTop,
    required this.bgMid,
    required this.bgBottom,
    required this.auroraBlobs,
    required this.glassFill,
    required this.glassFillStrong,
    required this.glassBorder,
    required this.glassHighlight,
    required this.textPrimary,
    required this.textSecondary,
    required this.textTertiary,
    required this.accent,
    required this.accentSoft,
    required this.accentText,
    required this.danger,
    required this.dangerSoft,
    required this.success,
    required this.successSoft,
    required this.warning,
    required this.warningSoft,
    required this.cardFill,
    required this.cardBorder,
    required this.separator,
    required this.shadow,
    required this.track,
  });

  /// True for the dark appearance.
  final bool isDark;

  // ---- Aurora backdrop ----
  /// Top, middle and bottom stops of the full-window background gradient.
  final Color bgTop;
  final Color bgMid;
  final Color bgBottom;

  /// Four soft glow colours painted as drifting radial blobs.
  final List<Color> auroraBlobs;

  // ---- Glass materials ----
  /// Translucent fill of a frosted panel (sidebar, dialogs).
  final Color glassFill;

  /// Slightly stronger fill for panels that need more separation (toasts,
  /// selected rows, floating menus).
  final Color glassFillStrong;

  /// Bright 1 px rim around a glass panel.
  final Color glassBorder;

  /// Top specular sheen colour, painted as a vertical gradient.
  final Color glassHighlight;

  // ---- Labels ----
  final Color textPrimary;
  final Color textSecondary;
  final Color textTertiary;

  // ---- Accent + status ----
  final Color accent;
  final Color accentSoft;
  final Color accentText;
  final Color danger;
  final Color dangerSoft;
  final Color success;
  final Color successSoft;
  final Color warning;
  final Color warningSoft;

  // ---- Cards, list rows, hairlines ----
  final Color cardFill;
  final Color cardBorder;
  final Color separator;

  /// Soft neutral shadow colour for floating surfaces.
  final Color shadow;

  /// Progress/signal tracks.
  final Color track;

  /// The palette of the current [Theme], falling back to the platform
  /// brightness when the extension was not injected (e.g. isolated tests).
  static AppPalette of(BuildContext context) {
    final theme = Theme.of(context);
    return theme.extension<AppPalette>() ??
        (theme.brightness == Brightness.dark ? AppPalette.dark() : AppPalette.light());
  }

  /// Light appearance: airy blue/lilac/peach aurora, white frosted glass.
  static AppPalette light() => const AppPalette(
        isDark: false,
        bgTop: Color(0xFFE4EEFF),
        bgMid: Color(0xFFF1F3FF),
        bgBottom: Color(0xFFDBF3FF),
        auroraBlobs: [
          Color(0xFF83C3FF), // blue
          Color(0xFFC2AEFF), // lilac
          Color(0xFFFFBFCF), // peach
          Color(0xFFA8E6D8), // mint
        ],
        glassFill: Color(0x84FFFFFF),
        glassFillStrong: Color(0xDBFFFFFF),
        glassBorder: Color(0x33FFFFFF),
        glassHighlight: Color(0xF2FFFFFF),
        textPrimary: Color(0xFF1D1D1F),
        textSecondary: Color(0xFF46516A),
        textTertiary: Color(0xFF4E5B72),
        accent: Color(0xFF0765E3),
        accentSoft: Color(0x1A0B6BF2),
        accentText: Color(0xFF0A5BD0),
        danger: Color(0xFFD92D20),
        dangerSoft: Color(0x17D92D20),
        success: Color(0xFF15803D),
        successSoft: Color(0x1A15803D),
        warning: Color(0xFFB45309),
        warningSoft: Color(0x1FF59E0B),
        cardFill: Color(0xD9FFFFFF),
        cardBorder: Color(0x141B2A4A),
        separator: Color(0x141B2A4A),
        shadow: Color(0x24213468),
        track: Color(0x141B2A4A),
      );

  /// Dark appearance: deep navy/indigo/teal aurora, smoke-coloured glass.
  static AppPalette dark() => const AppPalette(
        isDark: true,
        bgTop: Color(0xFF10172C),
        bgMid: Color(0xFF091326),
        bgBottom: Color(0xFF09152B),
        auroraBlobs: [
          Color(0xFF2D5BFF), // electric blue
          Color(0xFF6B4DFF), // indigo
          Color(0xFF00A3A3), // teal
          Color(0xFF27407A), // dusk blue
        ],
        glassFill: Color(0x16FFFFFF),
        glassFillStrong: Color(0xDB162338),
        glassBorder: Color(0x2DFFFFFF),
        glassHighlight: Color(0x80FFFFFF),
        textPrimary: Color(0xFFF5F5F7),
        textSecondary: Color(0xFFCCD8EA),
        textTertiary: Color(0xFFBCCBE2),
        accent: Color(0xFF2F7DF6),
        accentSoft: Color(0x2E2F7DF6),
        accentText: Color(0xFFA1D3FF),
        danger: Color(0xFFFF6961),
        dangerSoft: Color(0x24FF6961),
        success: Color(0xFF4ADE80),
        successSoft: Color(0x244ADE80),
        warning: Color(0xFFFBBF24),
        warningSoft: Color(0x24FBBF24),
        cardFill: Color(0x12FFFFFF),
        cardBorder: Color(0x1AFFFFFF),
        separator: Color(0x14FFFFFF),
        shadow: Color(0x47000A23),
        track: Color(0x1FFFFFFF),
      );

  @override
  AppPalette copyWith({
    bool? isDark,
    Color? bgTop,
    Color? bgMid,
    Color? bgBottom,
    List<Color>? auroraBlobs,
    Color? glassFill,
    Color? glassFillStrong,
    Color? glassBorder,
    Color? glassHighlight,
    Color? textPrimary,
    Color? textSecondary,
    Color? textTertiary,
    Color? accent,
    Color? accentSoft,
    Color? accentText,
    Color? danger,
    Color? dangerSoft,
    Color? success,
    Color? successSoft,
    Color? warning,
    Color? warningSoft,
    Color? cardFill,
    Color? cardBorder,
    Color? separator,
    Color? shadow,
    Color? track,
  }) {
    return AppPalette(
      isDark: isDark ?? this.isDark,
      bgTop: bgTop ?? this.bgTop,
      bgMid: bgMid ?? this.bgMid,
      bgBottom: bgBottom ?? this.bgBottom,
      auroraBlobs: auroraBlobs ?? this.auroraBlobs,
      glassFill: glassFill ?? this.glassFill,
      glassFillStrong: glassFillStrong ?? this.glassFillStrong,
      glassBorder: glassBorder ?? this.glassBorder,
      glassHighlight: glassHighlight ?? this.glassHighlight,
      textPrimary: textPrimary ?? this.textPrimary,
      textSecondary: textSecondary ?? this.textSecondary,
      textTertiary: textTertiary ?? this.textTertiary,
      accent: accent ?? this.accent,
      accentSoft: accentSoft ?? this.accentSoft,
      accentText: accentText ?? this.accentText,
      danger: danger ?? this.danger,
      dangerSoft: dangerSoft ?? this.dangerSoft,
      success: success ?? this.success,
      successSoft: successSoft ?? this.successSoft,
      warning: warning ?? this.warning,
      warningSoft: warningSoft ?? this.warningSoft,
      cardFill: cardFill ?? this.cardFill,
      cardBorder: cardBorder ?? this.cardBorder,
      separator: separator ?? this.separator,
      shadow: shadow ?? this.shadow,
      track: track ?? this.track,
    );
  }

  @override
  AppPalette lerp(covariant AppPalette? other, double t) {
    if (other == null) {
      return this;
    }
    final blobs = List<Color>.generate(
      auroraBlobs.length,
      (i) => Color.lerp(auroraBlobs[i], other.auroraBlobs[i % other.auroraBlobs.length], t)!,
      growable: false,
    );
    return AppPalette(
      isDark: t < 0.5 ? isDark : other.isDark,
      bgTop: Color.lerp(bgTop, other.bgTop, t)!,
      bgMid: Color.lerp(bgMid, other.bgMid, t)!,
      bgBottom: Color.lerp(bgBottom, other.bgBottom, t)!,
      auroraBlobs: blobs,
      glassFill: Color.lerp(glassFill, other.glassFill, t)!,
      glassFillStrong: Color.lerp(glassFillStrong, other.glassFillStrong, t)!,
      glassBorder: Color.lerp(glassBorder, other.glassBorder, t)!,
      glassHighlight: Color.lerp(glassHighlight, other.glassHighlight, t)!,
      textPrimary: Color.lerp(textPrimary, other.textPrimary, t)!,
      textSecondary: Color.lerp(textSecondary, other.textSecondary, t)!,
      textTertiary: Color.lerp(textTertiary, other.textTertiary, t)!,
      accent: Color.lerp(accent, other.accent, t)!,
      accentSoft: Color.lerp(accentSoft, other.accentSoft, t)!,
      accentText: Color.lerp(accentText, other.accentText, t)!,
      danger: Color.lerp(danger, other.danger, t)!,
      dangerSoft: Color.lerp(dangerSoft, other.dangerSoft, t)!,
      success: Color.lerp(success, other.success, t)!,
      successSoft: Color.lerp(successSoft, other.successSoft, t)!,
      warning: Color.lerp(warning, other.warning, t)!,
      warningSoft: Color.lerp(warningSoft, other.warningSoft, t)!,
      cardFill: Color.lerp(cardFill, other.cardFill, t)!,
      cardBorder: Color.lerp(cardBorder, other.cardBorder, t)!,
      separator: Color.lerp(separator, other.separator, t)!,
      shadow: Color.lerp(shadow, other.shadow, t)!,
      track: Color.lerp(track, other.track, t)!,
    );
  }
}

/// Typography. Inter is bundled with the app (see assets/fonts): it is the
/// metric-compatible stand-in for Apple's SF Pro, which is licensed for use on
/// Apple platforms only. "Inter Display" covers the large optical sizes, the
/// way SF Pro Display does on the Mac. The system fallbacks keep things sane
/// on machines or test runners without the bundled faces.
class AppText {
  const AppText._();

  /// Body family (bundled).
  static const String family = 'Inter';

  /// Display family (titles, bundled).
  static const String displayFamily = 'Inter Display';

  /// Fallbacks tried in order when a named family is missing.
  static const List<String> fallback = <String>[
    'Segoe UI Variable Text',
    'Segoe UI Variable',
    'Segoe UI',
    'Roboto',
    'Arial',
    'sans-serif',
  ];

  /// Display title. 26-30 px, tight tracking.
  static TextStyle display(
    BuildContext c, {
    double size = 28,
    FontWeight weight = FontWeight.w700,
  }) {
    return TextStyle(
      fontFamily: displayFamily,
      fontFamilyFallback: fallback,
      fontSize: size,
      fontWeight: weight,
      height: 1.15,
      letterSpacing: -0.5,
      color: AppPalette.of(c).textPrimary,
      decoration: TextDecoration.none,
    );
  }

  /// Dialog/card title. 15 px semibold.
  static TextStyle title(BuildContext c) {
    return TextStyle(
      fontFamily: family,
      fontFamilyFallback: fallback,
      fontSize: 15,
      fontWeight: FontWeight.w600,
      height: 1.3,
      color: AppPalette.of(c).textPrimary,
      decoration: TextDecoration.none,
    );
  }

  /// Standard body text. 13 px.
  static TextStyle body(BuildContext c) {
    return TextStyle(
      fontFamily: family,
      fontFamilyFallback: fallback,
      fontSize: 13,
      fontWeight: FontWeight.w400,
      height: 1.4,
      color: AppPalette.of(c).textPrimary,
      decoration: TextDecoration.none,
    );
  }

  /// Secondary label. 12 px, muted.
  static TextStyle secondary(BuildContext c) {
    return TextStyle(
      fontFamily: family,
      fontFamilyFallback: fallback,
      fontSize: 12,
      fontWeight: FontWeight.w400,
      height: 1.35,
      color: AppPalette.of(c).textSecondary,
      decoration: TextDecoration.none,
    );
  }

  /// Caption. 11 px, tertiary.
  static TextStyle caption(BuildContext c) {
    return TextStyle(
      fontFamily: family,
      fontFamilyFallback: fallback,
      fontSize: 11,
      fontWeight: FontWeight.w400,
      height: 1.3,
      color: AppPalette.of(c).textTertiary,
      decoration: TextDecoration.none,
    );
  }

  /// Tabular figures for sizes, speeds, ports and codes.
  static TextStyle mono(BuildContext c) {
    return TextStyle(
      fontFamily: 'Cascadia Mono',
      fontFamilyFallback: const <String>['Consolas', 'Courier New', 'monospace'],
      fontSize: 12,
      fontWeight: FontWeight.w400,
      height: 1.3,
      fontFeatures: const <FontFeature>[FontFeature.tabularFigures()],
      color: AppPalette.of(c).textPrimary,
      decoration: TextDecoration.none,
    );
  }
}

/// Builds the Material theme for [palette].
///
/// Only stock Material widgets (tooltips, scrollbars, text selection, text
/// fields, focus rings) consume this; every visible surface is custom painted.
ThemeData buildAppTheme(AppPalette palette) {
  final Brightness brightness = palette.isDark ? Brightness.dark : Brightness.light;
  final ColorScheme scheme = ColorScheme.fromSeed(
    seedColor: palette.accent,
    brightness: brightness,
  ).copyWith(
    primary: palette.accent,
    onPrimary: Colors.white,
    secondary: palette.accent,
    onSecondary: Colors.white,
    error: palette.danger,
    onError: Colors.white,
    surface: palette.bgMid,
    onSurface: palette.textPrimary,
    surfaceContainerHighest: palette.cardFill,
    outline: palette.cardBorder,
    outlineVariant: palette.separator,
  );

  return ThemeData(
    brightness: brightness,
    colorScheme: scheme,
    useMaterial3: true,
    fontFamily: AppText.family,
    fontFamilyFallback: AppText.fallback,
    scaffoldBackgroundColor: palette.bgMid,
    canvasColor: palette.bgMid,
    cardColor: palette.cardFill,
    dividerColor: palette.separator,
    shadowColor: palette.shadow,
    disabledColor: palette.textTertiary,
    // The custom controls draw their own press/hover states.
    splashFactory: NoSplash.splashFactory,
    splashColor: Colors.transparent,
    highlightColor: Colors.transparent,
    hoverColor: Colors.transparent,
    materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
    visualDensity: VisualDensity.standard,
    iconTheme: IconThemeData(color: palette.textSecondary, size: 18),
    tooltipTheme: TooltipThemeData(
      waitDuration: const Duration(milliseconds: 450),
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
      decoration: BoxDecoration(
        color: palette.glassFillStrong,
        borderRadius: BorderRadius.circular(AppRadius.s),
        border: Border.all(color: palette.glassBorder),
        boxShadow: <BoxShadow>[
          BoxShadow(color: palette.shadow, blurRadius: 18, offset: const Offset(0, 6)),
        ],
      ),
      textStyle: TextStyle(
        fontFamily: AppText.family,
        fontFamilyFallback: AppText.fallback,
        fontSize: 11,
        color: palette.textPrimary,
      ),
    ),
    textSelectionTheme: TextSelectionThemeData(
      cursorColor: palette.accent,
      selectionColor: palette.accentSoft,
      selectionHandleColor: palette.accent,
    ),
    scrollbarTheme: ScrollbarThemeData(
      thickness: const WidgetStatePropertyAll<double>(6),
      radius: const Radius.circular(3),
      thumbColor: WidgetStateProperty.resolveWith<Color?>(
        (Set<WidgetState> states) => states.contains(WidgetState.hovered)
            ? palette.textTertiary.withValues(alpha: 0.8)
            : palette.textTertiary.withValues(alpha: 0.45),
      ),
      crossAxisMargin: 2,
    ),
    extensions: <ThemeExtension<dynamic>>[palette],
  );
}

/// Convenience theme builder for the light appearance.
ThemeData appLightTheme() => buildAppTheme(AppPalette.light());

/// Convenience theme builder for the dark appearance.
ThemeData appDarkTheme() => buildAppTheme(AppPalette.dark());
