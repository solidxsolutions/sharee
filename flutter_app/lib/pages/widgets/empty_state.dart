// Shared empty-state block for the three main pages.
//
// Every page shows the same shape when it has nothing to list: an optional
// bounded Rive hero (max 1 per page), an optional custom visual (the Nearby
// radar), a title and a short two-line explanation. The block shrinks its art
// on short windows and scrolls rather than overflowing, so it is safe at any
// window size and in both light and dark appearance.

import 'package:flutter/widgets.dart';

import '../../core/theme.dart';
import '../../core/visual/rive_hero.dart';

/// A centred, scroll-safe empty state.
///
/// ```dart
/// PageEmptyState(
///   title: 'No history',
///   message: 'Transfers you send and receive appear here.',
///   heroAsset: RiveAssets.liquidDownload,
/// )
/// ```
class PageEmptyState extends StatelessWidget {
  /// Creates an empty state.
  const PageEmptyState({
    super.key,
    required this.title,
    required this.message,
    this.icon,
    this.heroAsset,
    this.heroArtboard,
    this.heroAnimation,
    this.heroStateMachine,
    this.heroSize = 112,
    this.visual,
    this.visualSize = 190,
  });

  /// Bold headline, e.g. `No devices yet`.
  final String title;

  /// Supporting copy (may contain a newline).
  final String message;

  /// Simple icon shown in a soft disc.
  final IconData? icon;

  /// Rive asset key for the decorative hero; omitted when there is none.
  final String? heroAsset;

  /// Optional Rive artboard for the hero (defaults to the file's artboard).
  final String? heroArtboard;

  /// Optional Rive timeline/animation for the hero.
  final String? heroAnimation;

  /// Optional Rive state machine for the hero.
  final String? heroStateMachine;

  /// Requested square hero size; shrinks on short windows.
  final double heroSize;

  /// Optional custom visual below the hero (the Nearby radar).
  final Widget? visual;

  /// Requested square size for [visual]; shrinks on short windows.
  final double visualSize;

  @override
  Widget build(BuildContext context) {
    final AppPalette palette = AppPalette.of(context);
    return LayoutBuilder(
      builder: (BuildContext context, BoxConstraints constraints) {
        final double maxHeight = constraints.maxHeight;
        final double availableHeight = maxHeight.isFinite && maxHeight > 0
            ? maxHeight
            : 520;
        final bool compact = availableHeight < 400;
        final double effectiveHero = compact ? heroSize * 0.68 : heroSize;
        final double effectiveVisual = compact ? visualSize * 0.72 : visualSize;
        final String? hero = heroAsset;
        final Widget? custom = visual;

        final Widget content = Column(
          mainAxisSize: MainAxisSize.min,
          mainAxisAlignment: MainAxisAlignment.center,
          children: <Widget>[
            if (icon != null) ...<Widget>[
              Container(
                width: 72,
                height: 72,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: palette.accentSoft,
                ),
                child: Icon(icon, size: 30, color: palette.accentText),
              ),
              const SizedBox(height: AppSpace.l),
            ],
            if (hero != null)
              SizedBox(
                width: effectiveHero,
                height: effectiveHero,
                child: RiveHero(
                  asset: hero,
                  size: effectiveHero,
                  artboardName: heroArtboard,
                  animationName: heroAnimation,
                  stateMachineName: heroStateMachine,
                ),
              ),
            if (custom != null)
              SizedBox(
                width: effectiveVisual,
                height: effectiveVisual,
                child: custom,
              ),
            if (hero != null || custom != null)
              const SizedBox(height: AppSpace.m),
            Text(
              title,
              textAlign: TextAlign.center,
              style: AppText.title(context)
                  .copyWith(fontSize: 17, color: palette.textPrimary),
            ),
            const SizedBox(height: 6),
            ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 400),
              child: Text(
                message,
                textAlign: TextAlign.center,
                style: AppText.secondary(context).copyWith(
                  fontSize: 13,
                  height: 1.45,
                  color: palette.textSecondary,
                ),
              ),
            ),
          ],
        );

        return SingleChildScrollView(
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: availableHeight),
            child: Center(
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: AppSpace.l,
                  vertical: AppSpace.m,
                ),
                child: content,
              ),
            ),
          ),
        );
      },
    );
  }
}
