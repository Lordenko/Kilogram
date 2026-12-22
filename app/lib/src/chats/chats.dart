import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'chat_rows.dart';
import 'chat_window.dart';

/// Чати відкритого профілю: вікно списку й відкритий чат. Без віджетів: екрани фази 3 матимуть
/// інший вигляд, а не іншу поведінку.
class Chats extends ChangeNotifier {
  Chats(this._core);

  /// Під час гортання частіше ядро не питаємо.
  static const Duration _rowsPause = Duration(milliseconds: 100);

  final CoreClient _core;

  ChatList list = const ChatList();
  OpenChat? open;

  RowRange? _asked;
  RowRange? _visible;
  Timer? _pause;

  void apply(ChatEvent event) {
    switch (event) {
      case ChatsChanged():
        list = event.list;
        notifyListeners();
      case OneChatEvent():
        open?.apply(event);
    }
  }

  /// Видно [count] рядків від [first].
  void showRows(int first, int count) {
    _visible = (first: first, count: count);
    if (!(_pause?.isActive ?? false)) {
      _askRows();
    }
  }

  void _askRows() {
    final RowRange visible = _visible!;
    final RowRange? next = rowsToAsk(
      _asked,
      visible.first,
      visible.first + visible.count - 1,
    );
    if (next != null) {
      _asked = next;
      _pause = Timer(_rowsPause, _askRows);
      _core.showChats(first: next.first, count: next.count);
    }
  }

  void openChat(ChatRow row) {
    if (open?.chat == row.chat) {
      return;
    }
    open?.dispose();
    open = OpenChat(_core, row);
    _core.openChat(row.chat);
    notifyListeners();
  }

  void closeChat() {
    open?.dispose();
    open = null;
    _core.closeChat();
    notifyListeners();
  }

  @override
  void dispose() {
    _pause?.cancel();
    open?.dispose();
    super.dispose();
  }
}

/// Відкритий чат: шапка, вікно історії й те, що ядру кажуть не щоразу, а з паузами.
class OpenChat extends ChangeNotifier {
  OpenChat(this._core, this._row);

  static const Duration _readPause = Duration(milliseconds: 300);
  static const Duration _typingPause = Duration(seconds: 5);

  /// Через скільки після відмови просити історію знову, якщо сервер не назвав більшого.
  static const Duration _askPause = Duration(seconds: 3);

  final CoreClient _core;

  /// Рядок, з якого чат відкрили: доки шапки немає, назва звідси.
  final ChatRow _row;
  final ChatWindow window = ChatWindow();
  ChatInfo? info;

  /// Остання відмова, доки її не закрили.
  ChatRefused? refusal;

  /// Екран ставить тут опору на те, що читають, поки повідомлення ще на старих місцях.
  VoidCallback? beforeChange;

  int _read = 0;
  int _seen = 0;
  Timer? _readTimer;
  Timer? _typingTimer;
  Timer? _askTimer;

  int get chat => _row.chat;
  ChatKind get kind => info?.kind ?? _row.kind;
  String get title => info?.title ?? _row.title;
  bool get canWrite => info?.canWrite ?? false;

  void apply(OneChatEvent event) {
    // Попередній чат ще може договорювати.
    if (event.chat != chat) {
      return;
    }
    switch (event) {
      case ChatChanged():
        info = event.info;
      case HistoryLoaded(:final History history):
        if (history.part != HistoryPart.opened) {
          beforeChange?.call();
        }
        window.add(history);
        if (history.messages.isEmpty && window.messages.isNotEmpty) {
          _askLater(_askPause);
        }
      case MessagesChanged():
        beforeChange?.call();
        window.put(event.messages);
      case MessagesGone():
        beforeChange?.call();
        window.remove(event.ids);
        if (window.messages.isEmpty && !(window.start && window.end)) {
          _core.openChat(chat);
        }
      case ChatRefused():
        refusal = event;
        _askLater(event.wait > _askPause ? event.wait : _askPause);
    }
    notifyListeners();
  }

  void _askLater(Duration pause) {
    _askTimer?.cancel();
    _askTimer = Timer(pause, () {
      window.forgetAsked();
      notifyListeners();
    });
  }

  void askOlder() => _ask(window.askOlder(), newer: false);

  void askNewer() => _ask(window.askNewer(), newer: true);

  void _ask(int? from, {required bool newer}) {
    if (from != null) {
      _core.loadHistory(chat, from: from, newer: newer);
    }
  }

  /// Перейти туди, чого у вікні немає; 0 — до кінця.
  void openAt(int id) => _core.openChat(chat, at: id);

  /// `false` — задовге: ядро його не отримало.
  bool send(String text, {int reply = 0}) {
    forgetRefusal();
    if (!window.end) {
      // Своє повідомлення стане в кінець, а його тут не видно.
      openAt(0);
    }
    return _core.sendText(chat, text, reply: reply);
  }

  bool edit(int id, String text) {
    forgetRefusal();
    return _core.editText(chat, id, text);
  }

  void delete(int id, {required bool forAll}) {
    forgetRefusal();
    _core.deleteMessage(chat, id, forAll: forAll);
  }

  void retry(int id) {
    forgetRefusal();
    _core.retryMessage(chat, id);
  }

  void forgetRefusal() {
    if (refusal != null) {
      refusal = null;
      notifyListeners();
    }
  }

  /// Вхідне повідомлення [id] справді на екрані.
  void seen(int id) {
    // Без шапки не знаємо, що вже прочитано; вона приходить разом з історією.
    if (id <= math.max(_seen, info?.readIn ?? id)) {
      return;
    }
    _seen = id;
    if (!(_readTimer?.isActive ?? false)) {
      _tellRead();
    }
  }

  void _tellRead() {
    if (_seen > _read) {
      _read = _seen;
      _core.readChat(chat, _read);
      _readTimer = Timer(_readPause, _tellRead);
    }
  }

  /// Людина набирає нове повідомлення.
  void typed() {
    if (!(_typingTimer?.isActive ?? false)) {
      _typingTimer = Timer(_typingPause, () {});
      _core.typing(chat);
    }
  }

  @override
  void dispose() {
    _readTimer?.cancel();
    // Прочитане перед самим виходом інакше лишилось би непрочитаним.
    if (_seen > _read) {
      _core.readChat(chat, _seen);
    }
    _typingTimer?.cancel();
    _askTimer?.cancel();
    super.dispose();
  }
}
