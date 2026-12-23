import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Бізнес-боти акаунта: підключені й знайдений за @ім'ям.
class Business extends ChangeNotifier {
  Business(this._core);

  final DutyClient _core;
  bool loading = false;
  List<BusinessBot> bots = const <BusinessBot>[];
  FoundBot? found;

  /// Чого не вдалося; чат відмови — сам бот або 0.
  ChatRefusal? trouble;

  /// Підключають чи міняють: сервер ще не відповів.
  bool saving = false;

  /// Бот, про якого питали востаннє; 0 — не про одного.
  int _bot = 0;

  void ask() {
    trouble = null;
    found = null;
    loading = true;
    _bot = 0;
    _core.askBots();
    notifyListeners();
  }

  void find(String name) {
    trouble = null;
    found = null;
    loading = true;
    _bot = 0;
    if (!_core.findBot(name)) {
      loading = false;
      trouble = ChatRefusal.tooLong;
    }
    notifyListeners();
  }

  void connect(BusinessBot bot) {
    trouble = null;
    _bot = bot.bot;
    saving = _core.connectBot(bot);
    if (!saving) {
      trouble = ChatRefusal.tooLong;
    }
    notifyListeners();
  }

  void disconnect(int bot) {
    trouble = null;
    saving = true;
    _bot = bot;
    _core.disconnectBot(bot);
    notifyListeners();
  }

  void apply(BotsChanged news) {
    loading = news.loading;
    bots = news.bots;
    found = news.found ?? found;
    saving = false;
    notifyListeners();
  }

  /// Чи відмова — на те, про що питав екран ботів.
  bool refused(ChatRefused refusal) {
    final bool ours = refusal.chat == 0 || refusal.chat == _bot;
    if (!ours || (!saving && !loading)) {
      return false;
    }
    saving = false;
    loading = false;
    trouble = refusal.reason;
    notifyListeners();
    return true;
  }
}
