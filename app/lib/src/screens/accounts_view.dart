import 'package:material_ui/material_ui.dart';

import '../accounts/accounts.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/closable_note.dart';
import '../widgets/screen_body.dart';

/// Акаунти профілю: показати інший чи додати ще один.
class AccountsList extends StatelessWidget {
  const AccountsList({
    required this.accounts,
    required this.onSwitch,
    super.key,
  });

  final Accounts accounts;
  final ValueChanged<AccountRow> onSwitch;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: accounts,
    builder: (BuildContext context, Widget? child) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      final bool entering = accounts.entering != Entering.nobody;
      final bool busy = accounts.isSwitching;
      // Сам себе в списку — зайвий рядок. Під час входу це дорога назад.
      final bool lists =
          accounts.rows.length > 1 || entering && accounts.rows.isNotEmpty;
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          if (lists)
            for (final AccountRow row in accounts.rows)
              _row(l10n, row, busy: busy),
          if (!entering && accounts.rows.isNotEmpty) ...<Widget>[
            TextButton.icon(
              onPressed: busy || accounts.isFull ? null : accounts.add,
              icon: const AppIconView(AppIcon.addAccount),
              label: Text(l10n.accountAdd),
            ),
            if (accounts.isFull)
              Text(
                l10n.accountFull,
                style: Theme.of(context).textTheme.bodySmall,
                textAlign: TextAlign.center,
              ),
          ],
        ],
      );
    },
  );

  Widget _row(AppLocalizations l10n, AccountRow row, {required bool busy}) {
    final bool shown = row.slot == accounts.shown;
    return ListTile(
      selected: shown,
      enabled: !busy,
      leading: AppIconView(shown ? AppIcon.select : AppIcon.contacts),
      title: Text(row.name, maxLines: 1, overflow: TextOverflow.ellipsis),
      subtitle: row.alert ? ErrorNote(l10n.accountAlert) : null,
      trailing: row.unread == 0
          ? null
          : Semantics(
              label: l10n.accountUnread(row.unread),
              excludeSemantics: true,
              child: Badge.count(count: row.unread),
            ),
      onTap: shown || busy ? null : () => onSwitch(row),
    );
  }
}

/// Що сталось з акаунтом. Стоїть над будь-яким екраном: той міг змінитись саме через це.
class AccountNoticeBar extends StatelessWidget {
  const AccountNoticeBar({required this.accounts, super.key});

  final Accounts accounts;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: accounts,
    builder: (BuildContext context, Widget? child) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      final String? text = switch (accounts.notice) {
        null => null,
        AccountNotice(what: AccountTrouble.full) => l10n.accountFull,
        AccountNotice(what: AccountTrouble.same) => l10n.accountSame,
        AccountNotice(what: AccountTrouble.lost, :final String name) =>
          l10n.accountLost(name),
      };
      return text == null
          ? const SizedBox.shrink()
          : Material(
              child: SafeArea(
                bottom: false,
                // Не більше за третину: довге ім'я у малому вікні витіснило б сам екран.
                child: ConstrainedBox(
                  constraints: BoxConstraints(
                    maxHeight: MediaQuery.sizeOf(context).height / 3,
                  ),
                  child: SingleChildScrollView(
                    padding: const EdgeInsets.all(screenGap / 2),
                    child: ClosableNote(text, onClose: accounts.closeNotice),
                  ),
                ),
              ),
            );
    },
  );
}
