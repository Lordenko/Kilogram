import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Чат, із яким щось роблять: рядок списку чи відкритий.
@immutable
final class ChatTarget {
  const ChatTarget({
    required this.chat,
    required this.kind,
    required this.title,
    this.acts = const ChatActs(),
    this.muted = false,
    this.pinned = false,
    this.archived = false,
    this.unread = false,
    this.lives = 0,
  });

  ChatTarget.row(ChatRow row)
    : this(
        chat: row.chat,
        kind: row.kind,
        title: row.title,
        acts: row.more.acts,
        muted: row.more.muted,
        pinned: row.pinned,
        archived: row.archived,
        unread: row.unread > 0 || row.marked,
      );

  final int chat;
  final ChatKind kind;
  final String title;
  final ChatActs acts;
  final bool muted;
  final bool pinned;
  final bool archived;

  /// Є непрочитане чи позначено, що є.
  final bool unread;

  /// Скільки секунд живуть нові повідомлення; 0 — завжди.
  final int lives;

  /// У чаті, що живе в сервера, інша сторона — одна людина.
  bool get isPerson => kind == ChatKind.person || kind == ChatKind.bot;
}

/// Що розгорнуто поверх чатів: водночас — одне.
@immutable
sealed class ActSheet {
  const ActSheet();
}

/// Надовго вимкнути звук.
final class MuteSheet extends ActSheet {
  const MuteSheet(this.chats);

  final List<ChatTarget> chats;
}

/// Стерти історію, прибрати чати чи видалити їх для всіх: назад не вернути.
final class EraseSheet extends ActSheet {
  const EraseSheet(this.act, this.chats);

  /// [RowAct.clear], [RowAct.delete] чи [RowAct.destroy].
  final RowAct act;
  final List<ChatTarget> chats;

  /// Чи можна разом стерти й у співрозмовника: коли це можна з кожним із вибраних.
  bool get canBoth => switch (act) {
    RowAct.clear => chats.every((ChatTarget one) => one.acts.clearBoth),
    RowAct.delete => chats.every((ChatTarget one) => one.acts.deleteBoth),
    _ => false,
  };

  RowAct when({required bool both}) => switch (act) {
    RowAct.clear when both => RowAct.clearBoth,
    RowAct.delete when both => RowAct.deleteBoth,
    _ => act,
  };
}

/// Прочитати все в списку: скільки там, видно, а назад позначок не вернути.
final class ReadAllSheet extends ActSheet {
  const ReadAllSheet(this.place, this.title);

  final ChatPlace place;

  /// Порожня — усі чати.
  final String title;
}

/// Строк автовидалення.
final class LivesSheet extends ActSheet {
  const LivesSheet(this.chat);

  final ChatTarget chat;
}

/// До якої дати перейти.
final class DateSheet extends ActSheet {
  const DateSheet(this.room);

  final Room room;
}

/// Хто прочитав і хто відреагував.
final class WhoSheet extends ActSheet {
  const WhoSheet(this.chat, this.id);

  final int chat;
  final int id;
}

final class ReportSheet extends ActSheet {
  const ReportSheet(this.chat, this.count);

  final int chat;
  final int count;
}

/// Запрошення в папку.
final class InvitesSheet extends ActSheet {
  const InvitesSheet(this.folder, this.title);

  final int folder;
  final String title;
}

/// Чуже запрошення в папку.
final class InvitedSheet extends ActSheet {
  const InvitedSheet(this.invited);

  final InvitedFound invited;
}

/// Дії, на які відповідає ядро, і те, що про них питають людину. Без віджетів.
class Acts extends ChangeNotifier {
  Acts(this._core, {required this.onPlace, required this.onLink});

  final ActClient _core;

  /// Місце знайдено чи (0) його немає.
  final void Function(PlaceFound place) onPlace;
  final void Function(LinkFound link) onLink;

  ActSheet? _sheet;
  ActSheet? get sheet => _sheet;

  /// Відповіді на те, що відкрито; `null` — ще немає.
  WhoChanged? who;
  ReportChanged? report;
  InvitesChanged? invites;

  TagsChanged tags = const TagsChanged();

  bool get isOpen => _sheet != null;

  void apply(ActNews news) {
    switch (news) {
      case PlaceFound():
        onPlace(news);
        return;
      case LinkFound():
        onLink(news);
        return;
      case WhoChanged():
        if (_sheet case WhoSheet(:final int chat, :final int id)
            when chat == news.chat && id == news.id) {
          who = news;
        }
      case ReportChanged():
        if (_sheet case ReportSheet(:final int chat) when chat == news.chat) {
          report = news;
        }
      case InvitesChanged():
        if (_sheet case InvitesSheet(:final int folder)
            when folder == news.folder) {
          invites = news;
        }
      case InvitedFound():
        // Людина натиснула посилання: відповідь на нього й відкриває запрошення.
        _forget();
        _sheet = InvitedSheet(news);
      case TagsChanged():
        tags = news;
    }
    notifyListeners();
  }

  void _forget() {
    who = null;
    report = null;
    invites = null;
  }

  void open(ActSheet next) {
    _forget();
    _sheet = next;
    switch (next) {
      case WhoSheet(:final int chat, :final int id):
        _core.askWho(chat, id);
      case InvitesSheet(:final int folder):
        _core.showInvites(folder);
      default:
    }
    notifyListeners();
  }

  void close() {
    if (_sheet != null) {
      _forget();
      _sheet = null;
      notifyListeners();
    }
  }

  void mute(List<ChatTarget> chats, {required int until}) {
    _core.mute(_ids(chats), until: until);
    close();
  }

  void askReport(int chat, List<int> ids) {
    if (_core.report(chat, ids)) {
      open(ReportSheet(chat, ids.length));
    }
  }

  /// `false` — пояснення задовге.
  bool goOnReport({int option = 0, String comment = ''}) {
    if (_sheet case ReportSheet(:final int chat)) {
      if (!_core.goOnReport(chat, option: option, comment: comment)) {
        return false;
      }
      report = null;
      notifyListeners();
    }
    return true;
  }

  void setLives(ChatTarget chat, int seconds) {
    _core.setLives(chat.chat, seconds);
    close();
  }

  void seek(Room room, SeekTo to) => _core.seek(room, to);

  void seekDate(Room room, int date) {
    _core.seekDate(room, date);
    close();
  }

  void askLink(int chat, int id) => _core.askLink(chat, id);

  /// `false` — чатів забагато.
  bool createInvite(int folder, List<int> chats) =>
      _core.createInvite(folder, chats);

  void dropInvite(int folder, int at) => _core.dropInvite(folder, at);

  void acceptInvite(List<int> chats) {
    _core.acceptInvite(chats);
    close();
  }

  void showTags({required bool on}) => _core.showTags(on: on);

  void colorTag(int folder, int? color) => _core.colorTag(folder, color);

  /// Колір тегу папки; `null` — без нього.
  int? colorOf(int folder) {
    for (final FolderTag tag in tags.tags) {
      if (tag.folder == folder) {
        return tag.color;
      }
    }
    return null;
  }

  static List<int> _ids(List<ChatTarget> chats) => <int>[
    for (final ChatTarget one in chats) one.chat,
  ];
}
