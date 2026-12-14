// History page — the finished-transfer log.
//
// Mirrors the old Slint transfers.slint (HistoryPage / HistoryRow) label for
// label: the "History" header with its transfer count, the "Clear history"
// action (disabled when empty), the empty state and a single glass panel of
// 56 px hover-highlighted rows with open / reveal / resend actions.

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show Icons;
import 'package:provider/provider.dart';

import '../core/models.dart';
import '../core/platform.dart';
import '../core/state.dart';
import '../core/theme.dart';
import '../core/visual/controls.dart';
import '../core/visual/glass.dart';
import '../shell.dart' show UiActions;
import 'widgets/empty_state.dart';
import 'widgets/history_row.dart';

/// The History page.
class HistoryPage extends StatelessWidget {
  /// Pages receive no constructor arguments; state comes from the provider.
  const HistoryPage({super.key});

  @override
  Widget build(BuildContext context) {
    final AppState state = context.watch<AppState>();
    final List<HistoryItem> history = state.history;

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
            title: 'History',
            subtitle: history.length == 1
                ? '1 transfer'
                : '${history.length} transfers',
            actions: <Widget>[
              PushButton(
                label: 'Clear history',
                icon: Icons.delete_outline_rounded,
                onPressed: history.isEmpty
                    ? null
                    : () => UiActions.of(context).confirm(
                          title: 'Clear the history?',
                          message:
                              'This removes the list. Your files are not deleted.',
                          action: 'Clear history',
                          onConfirm: () =>
                              unawaited(context.read<AppState>().clearHistory()),
                        ),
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
              duration: const Duration(milliseconds: 200),
              switchInCurve: Curves.easeOutCubic,
              switchOutCurve: Curves.easeInCubic,
              child: history.isEmpty
                  ? const SizedBox.expand(
                      key: ValueKey<String>('history-empty'),
                      child: PageEmptyState(
                        title: 'No history',
                        message: 'Transfers you send and receive appear here.',
                        icon: Icons.history_rounded,
                      ),
                    )
                  : SizedBox.expand(
                      key: const ValueKey<String>('history-list'),
                      child: _HistoryList(history: history),
                    ),
            ),
          ),
        ),
      ],
    );
  }
}

/// A single glass panel holding the whole history list.
class _HistoryList extends StatelessWidget {
  const _HistoryList({required this.history});

  final List<HistoryItem> history;

  @override
  Widget build(BuildContext context) {
    final AppState state = context.read<AppState>();
    // As tall as its rows, until it fills the page and scrolls.
    return Align(
      alignment: Alignment.topCenter,
      child: GlassPanel(
        radius: AppRadius.m,
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: ListView.builder(
          padding: EdgeInsets.zero,
          shrinkWrap: true,
          itemCount: history.length,
          itemBuilder: (BuildContext context, int index) {
            final HistoryItem item = history[index];
            return HistoryRow(
              key: ValueKey<String>(item.id),
              item: item,
              onOpen: () => unawaited(state.historyOpen(item.id)),
              onShow: () => unawaited(state.historyShow(item.id)),
              onResend: () => unawaited(state.historyResend(item.id)),
            );
          },
        ),
      ),
    );
  }
}
