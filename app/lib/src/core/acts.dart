/// Дії з чатами й повідомленнями: кілька одразу, звук, автовидалення, переходи, хто прочитав,
/// скарга, спільні папки й теги. Те саме, що `kg_ipc::actions`; лише показуване (інваріант 17).
library;

import 'package:flutter/foundation.dart';

import 'chats.dart';
import 'duty.dart' show ReactionMark;
import 'media.dart' show PickedLook;
import 'talk.dart';

/// Скільки чатів чи місць бере одне прохання.
const int pickedMax = 100;

/// Скільки повідомлень вибирають одразу.
const int pickedMessagesMax = 100;

/// Одиниць UTF-16 у цитаті: довшої сервер не бере (`quote_length_max`).
const int quoteMax = 1024;

/// Знаків у поясненні скарги.
const int reportCommentMax = 512;

/// Скільки кольорів у тегів папок.
const int tagColors = 7;

/// «Назавжди» для вимкненого звуку.
const int muteForever = 0x7fffffff;

/// На що відповідають: повідомлення й, якщо є, його фрагмент. Самого тексту фрагмента ядру не
/// кажемо: воно бере його зі своєї бази.
@immutable
final class ReplySpot {
  const ReplySpot(this.id, {this.start = 0, this.len = 0});

  static const ReplySpot none = ReplySpot(0);

  /// 0 — ні на що.
  final int id;

  /// Одиниць UTF-16, як у `String`.
  final int start;

  /// 0 — відповідь на все повідомлення.
  final int len;

  bool get isNone => id == 0;

  @override
  bool operator ==(Object other) =>
      other is ReplySpot &&
      other.id == id &&
      other.start == start &&
      other.len == len;

  @override
  int get hashCode => Object.hash(id, start, len);

  @override
  String toString() => len == 0 ? '$id' : '$id:$start+$len';
}

/// Що ядро дозволяє з чатом; решти в меню немає.
@immutable
final class ChatActs {
  const ChatActs({
    this.clear = false,
    this.clearBoth = false,
    this.delete = false,
    this.deleteBoth = false,
    this.leave = false,
    this.destroy = false,
    this.lives = false,
    this.mute = false,
    this.report = false,
    this.link = false,
    this.mark = false,
  });

  /// Стерти історію — в себе.
  final bool clear;

  /// І в співрозмовника.
  final bool clearBoth;

  /// Прибрати чат зі списку: з групи — вийшовши.
  final bool delete;
  final bool deleteBoth;
  final bool leave;

  /// Видалити групу чи канал для всіх.
  final bool destroy;

  /// Міняти строк автовидалення.
  final bool lives;
  final bool mute;
  final bool report;

  /// Копіювати посилання на повідомлення.
  final bool link;

  /// Позначити прочитаним чи ні.
  final bool mark;
}

/// Дія над вибраними чатами.
enum RowAct {
  read,
  unread,
  archive,
  unarchive,
  clear,
  clearBoth,
  delete,
  deleteBoth,

  /// Видалити групу чи канал для всіх.
  destroy,
}

/// Куди перейти в чаті.
enum SeekTo {
  /// До найстарішої непрочитаної згадки.
  mention,
  reaction,

  /// На початок.
  start,

  /// Нікуди: усі згадки прочитано.
  mentionsSeen,
  reactionsSeen,
}

/// Розмова: чат і, якщо є, його тема.
@immutable
final class Room {
  const Room(this.chat, {this.topic = 0});

  final int chat;
  final int topic;

  @override
  bool operator ==(Object other) =>
      other is Room && other.chat == chat && other.topic == topic;

  @override
  int get hashCode => Object.hash(chat, topic);
}

/// Команди дій. Відмову ядро каже подією `ChatRefused`. `false` — вибрано забагато: ядру нічого
/// не надіслано.
abstract interface class ActClient {
  bool onChats(RowAct act, List<int> chats);

  /// Вимкнути звук до [until], секунд від епохи; 0 — увімкнути, [muteForever] — назавжди.
  bool mute(List<int> chats, {required int until});

  bool pin(ChatPlace place, List<int> chats, {required bool on});

  /// Прочитати все в списку [place].
  void readAll(ChatPlace place);

  /// Скільки секунд житимуть нові повідомлення; 0 — завжди.
  void setLives(int chat, int seconds);

  bool deleteMessages(int chat, List<int> ids, {required bool forAll});

  /// Переслати [ids] у всі місця [to]; чат 0 — «Збережене».
  bool spread(
    List<int> ids, {
    required int from,
    required List<Room> to,
    ForwardLook look = ForwardLook.whole,
  });

  /// Відповідь — [PlaceFound].
  void seek(Room room, SeekTo to);

  /// До першого повідомлення від [date], секунд від епохи. Відповідь — [PlaceFound].
  void seekDate(Room room, int date);

  /// Відповідь — [WhoChanged].
  void askWho(int chat, int id);

  /// Почати скаргу на повідомлення. Відповідь — [ReportChanged].
  bool report(int chat, List<int> ids);

  /// Далі: варіант за його номером чи пояснення. `false` — пояснення задовге.
  bool goOnReport(int chat, {int option = 0, String comment = ''});

  /// Відповідь — [LinkFound].
  void askLink(int chat, int id);

  /// Відкрити розмову, не кажучи «прочитано», доки в неї не напишуть.
  void peek(Room room, {int at = 0});

  /// Запрошення в папку. Відповідь — [InvitesChanged].
  void showInvites(int folder);

  bool createInvite(int folder, List<int> chats);

  /// Прибрати запрошення за його номером, [Invite.at].
  void dropInvite(int folder, int at);

  /// Прийняти запрошення, про яке ядро сказало [InvitedFound].
  bool acceptInvite(List<int> chats);

  /// Показувати теги папок у списку чатів. Відповідь — [TagsChanged].
  void showTags({required bool on});

  /// `null` — без кольору.
  void colorTag(int folder, int? color);

  /// Замінити вибраним файлом той, що в повідомленні [id]; [hd] — як у `CoreClient.sendPicked`.
  bool replaceFile(
    int chat,
    int id,
    String text, {
    List<Mark> marks = const <Mark>[],
    required PickedLook look,
    bool hd = false,
  });
}

/// Новина про дії.
sealed class ActNews {
  const ActNews();
}

/// Місце, куди просили перейти.
final class PlaceFound extends ActNews {
  const PlaceFound(this.room, this.id);

  final Room room;

  /// 0 — нема куди.
  final int id;
}

/// Хтось, хто прочитав чи поставив реакцію.
final class Someone {
  const Someone({
    required this.peer,
    this.name = '',
    this.photo = 0,
    this.date = 0,
    this.mark,
  });

  final int peer;
  final String name;
  final int photo;

  /// 0 — невідомо коли.
  final int date;
  final ReactionMark? mark;
}

/// Хто прочитав і хто поставив реакцію.
final class WhoChanged extends ActNews {
  const WhoChanged({
    required this.chat,
    required this.id,
    this.loading = false,
    this.known = true,
    this.all = const <Someone>[],
  });

  final int chat;
  final int id;
  final bool loading;

  /// `false` — сервер цього не каже: минув строк чи людина ховає час.
  final bool known;
  final List<Someone> all;
}

enum ReportStep {
  choose,

  /// Пояснення не обов'язкове.
  explain,
  mustExplain,
  done,
  failed,
}

final class ReportChanged extends ActNews {
  const ReportChanged({
    required this.chat,
    required this.step,
    this.title = '',
    this.options = const <String>[],
  });

  final int chat;
  final ReportStep step;
  final String title;
  final List<String> options;
}

/// Посилання на повідомлення.
final class LinkFound extends ActNews {
  const LinkFound({required this.chat, required this.id, required this.url});

  final int chat;
  final int id;
  final String url;
}

/// Чат папки, якою діляться.
final class InviteChat {
  const InviteChat(this.chat, {this.title = '', this.on = false});

  final int chat;
  final String title;

  /// Уже в запрошенні чи вже наш.
  final bool on;
}

final class Invite {
  const Invite(this.url, {this.at = 0, this.chats = 0});

  /// Яким номером його прибрати.
  final int at;
  final String url;
  final int chats;
}

/// Запрошення в папку й чати, якими можна поділитись.
final class InvitesChanged extends ActNews {
  const InvitesChanged({
    required this.folder,
    this.loading = false,
    this.trouble,
    this.invites = const <Invite>[],
    this.chats = const <InviteChat>[],
  });

  final int folder;
  final bool loading;
  final ChatRefusal? trouble;
  final List<Invite> invites;
  final List<InviteChat> chats;
}

/// Чуже запрошення, відкрите за посиланням.
final class InvitedFound extends ActNews {
  const InvitedFound({
    this.found = true,
    this.title = '',
    this.joined = false,
    this.chats = const <InviteChat>[],
  });

  /// `false` — такого запрошення вже немає.
  final bool found;
  final String title;

  /// Папка вже наша.
  final bool joined;
  final List<InviteChat> chats;
}

final class FolderTag {
  const FolderTag(this.folder, this.color);

  final int folder;
  final int color;
}

/// Теги папок у списку чатів.
final class TagsChanged extends ActNews {
  const TagsChanged({
    this.on = false,
    this.allowed = false,
    this.tags = const <FolderTag>[],
  });

  final bool on;

  /// Лише з Telegram Premium.
  final bool allowed;
  final List<FolderTag> tags;
}
