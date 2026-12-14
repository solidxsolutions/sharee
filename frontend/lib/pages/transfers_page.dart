// Transfers page — everything in flight or just finished.
//
// Mirrors the old Slint transfers.slint label for label: the "Transfers"
// header with the in-progress count, the "Clear finished" action, the liquid
// download empty state and the list of transfer cards with their state-driven
// progress colour and action buttons.

import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../core/models.dart';
import '../core/platform.dart';
import '../core/state.dart';
import '../core/theme.dart';
import '../core/visual/controls.dart';
import 'widgets/empty_state.dart';
import 'widgets/transfer_row.dart';

/// The Transfers page.
class TransfersPage extends StatelessWidget {
  /// Pages receive no constructor arguments; state comes from the provider.
  const TransfersPage({super.key});

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();
    final List<TransferItem> transfers = state.transfers;
    final int active = state.activeCount;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Padding(
          padding: EdgeInsets.fromLTRB(
            pageInset(context),
            AppSpace.l,
            pageInset(context),
            0,
          ),
          child: PageHeader(
            title: 'Transfers',
            subtitle: active > 0
                ? '$active in progress'
                : 'Nothing in progress',
            actions: <Widget>[
              PushButton(
                label: 'Clear finished',
                onPressed: transfers.any((TransferItem t) => !t.active)
                    ? () => context.read<AppState>().clearFinished()
                    : null,
              ),
            ],
          ),
        ),
        Expanded(
          child: Padding(
            padding: EdgeInsets.fromLTRB(
            pageInset(context),
            AppSpace.m,
            pageInset(context),
            AppSpace.xl,
          ),
            child: AnimatedSwitcher(
              duration: motionDuration(context, 240),
              switchInCurve: Curves.easeOutCubic,
              switchOutCurve: Curves.easeInCubic,
              child: transfers.isEmpty
                  ? const SizedBox.expand(
                      key: ValueKey<String>('transfers-empty'),
                      child: PageEmptyState(
                        title: 'No transfers yet',
                        message: 'Files you send or receive show up here.',
                        icon: CupertinoIcons.arrow_right_arrow_left,
                      ),
                    )
                  : SizedBox.expand(
                      key: const ValueKey<String>('transfers-list'),
                      child: _TransferList(transfers: transfers),
                    ),
            ),
          ),
        ),
      ],
    );
  }
}

/// Scrollable list of [TransferRow]s; every action is bound to [AppState].
class _TransferList extends StatelessWidget {
  const _TransferList({required this.transfers});

  final List<TransferItem> transfers;

  @override
  Widget build(BuildContext context) {
    final AppState state = context.read<AppState>();
    return ListView.separated(
      padding: EdgeInsets.zero,
      itemCount: transfers.length,
      separatorBuilder: (BuildContext context, int index) =>
          const SizedBox(height: AppSpace.s),
      itemBuilder: (BuildContext context, int index) {
        final TransferItem item = transfers[index];
        return TransferRow(
          key: ValueKey<String>(item.id),
          item: item,
          onPause: () => unawaited(state.pauseTransfer(item.id)),
          onResume: () => unawaited(state.resumeTransfer(item.id)),
          onOpen: () => unawaited(state.openTransfer(item.id)),
          onCancel: () => unawaited(state.cancelTransfer(item.id)),
          onDismiss: () => unawaited(state.dismissTransfer(item.id)),
        );
      },
    );
  }
}
