import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'following.dart';

/// Боти відкритого чату: клавіатура замість звичайної, команди й кнопки, на які ще немає відповіді.
/// Адреси чи даних для бота тут немає: кнопку називає її номер (інваріант 17).
class Reaching extends ChangeNotifier {
  Reaching(
    this._core,
    this._following,
    this._chat, {
    this.board,
    this.commands,
  });

  final ReachClient _core;
  final Following _following;
  final int _chat;

  /// Клавіатура бота; `null` — її немає.
  BoardChanged? board;
  CommandsChanged? commands;

  /// Людина сама згорнула чи розгорнула цю клавіатуру; `null` — як просив бот.
  bool? _opened;

  /// Кнопки, на які чекаємо відповіді: повідомлення й котра.
  final Set<(int, int)> _waiting = <(int, int)>{};

  bool isWaiting(int id, int key) => _waiting.contains((id, key));

  bool get hasBoard => board?.keys.isNotEmpty ?? false;

  /// Чи видно клавіатуру. Одноразова ховається, щойно нею скористались.
  bool get isBoardOpen => switch (board) {
    final BoardChanged now when now.keys.isNotEmpty =>
      now.fixed || (_opened ?? !(now.once && now.used)),
    _ => false,
  };

  /// Постійної клавіатури не згорнути: так просив бот.
  bool get canFold => hasBoard && !board!.fixed;

  void toggleBoard() {
    _opened = !isBoardOpen;
    notifyListeners();
  }

  /// Команди чату; порожньо — ботів немає або їхніх команд ще не знаємо.
  List<BotCommand> get allCommands =>
      commands?.commands ?? const <BotCommand>[];

  /// Натиснути кнопку [key] повідомлення [id]. [waits] — відповідь дасть бот, а не ми самі.
  void press(
    int id,
    int key, {
    PressConsent how = const PressConsent(),
    bool waits = false,
  }) {
    if (_waiting.contains((id, key))) {
      // Друге натискання бот зрозумів би як ще одне.
      return;
    }
    if (waits) {
      _waiting.add((id, key));
    }
    _following.follow(
      () => _core.press(
        _chat,
        id,
        key,
        how: PressConsent(
          sure: true,
          write: how.write,
          phone: how.phone,
          plain: how.plain,
        ),
      ),
    );
    _core.press(_chat, id, key, how: how);
    notifyListeners();
  }

  /// Відкрити картку, карту, коментарі чи контакт повідомлення.
  void open(int id, ThingKind what) {
    _following.follow(() => _core.open(_chat, id, what, sure: true));
    _core.open(_chat, id, what);
  }

  void givePhone(KeyPressed to) => _core.givePhone(_chat, to.id, to.key);

  void giveSpot(KeyPressed to, Spot spot) =>
      _core.giveSpot(_chat, to.id, to.key, spot);

  void givePeer(KeyPressed to, int peer) =>
      _core.givePeer(_chat, to.id, to.key, peer);

  Spot? readSpot(String text) => _core.readSpot(text);

  /// [KeyPressed] показує екран: тут лише забуваємо, що на неї чекали.
  void apply(ReachNews news) {
    switch (news) {
      case BoardChanged():
        if (news.id != board?.id) {
          _opened = null;
        }
        board = news.isEmpty ? null : news;
      case CommandsChanged():
        commands = news;
      case KeyPressed():
        _waiting.remove((news.id, news.key));
      default:
        return;
    }
    notifyListeners();
  }

  /// Повідомлення стерто: з ним іде й клавіатура, яку воно принесло.
  void gone(List<int> ids) {
    if (ids.contains(board?.id)) {
      board = null;
      notifyListeners();
    }
  }
}
