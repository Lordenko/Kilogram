import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Акаунти відкритого профілю: список і те, що сталось із ними. Чати й решту екрана веде той
/// акаунт, що показаний; про інші UI знає лише рядок тут.
class Accounts extends ChangeNotifier {
  Accounts(this._core);

  final CoreClient _core;

  AccountsChanged _all = const AccountsChanged(<AccountRow>[], shown: 0);
  AccountNotice? _notice;

  /// Скільки разів просили інший акаунт, а ядро ще не відповіло.
  int _asked = 0;

  List<AccountRow> get rows => _all.rows;
  int get shown => _all.shown;
  Entering get entering => _all.entering;

  /// Більше не додати.
  bool get isFull => _all.full;

  /// Доки відповіді немає, усе, що каже ядро про чати, — ще про попередній.
  bool get isSwitching => _asked > 0;

  /// `null` — нічого не сталось або вже прочитано.
  AccountNotice? get notice => _notice;

  Iterable<AccountRow> get _others =>
      rows.where((AccountRow row) => row.slot != shown);

  /// Чатів із непрочитаним у тих, кого не видно.
  int get unreadElsewhere =>
      _others.fold(0, (int sum, AccountRow row) => sum + row.unread);

  /// Чи є в когось із них новий вхід, якого ніхто не підтвердив.
  bool get alertElsewhere => _others.any((AccountRow row) => row.alert);

  void apply(AccountsEvent event) {
    switch (event) {
      case AccountsChanged():
        _all = event;
      case AccountSwitched():
        _asked = isSwitching ? _asked - 1 : 0;
      case AccountNotice():
        _notice = event;
    }
    notifyListeners();
  }

  void switchTo(AccountRow row) {
    _asked++;
    _notice = null;
    notifyListeners();
    _core.switchAccount(row.slot);
  }

  void add() {
    closeNotice();
    _core.addAccount();
  }

  void closeNotice() {
    _notice = null;
    notifyListeners();
  }
}
