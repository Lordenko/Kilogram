import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'attachment.dart';
import 'chat_rows.dart';
import 'chat_window.dart';
import 'file_cache.dart';
import 'films.dart';
import 'once_show.dart';
import 'pictures.dart';
import 'recorder.dart';
import 'stickers.dart';
import 'voices.dart';

/// Чати відкритого профілю: вікно списку й відкритий чат. Без віджетів: екрани фази 3 матимуть
/// інший вигляд, а не іншу поведінку.
class Chats extends ChangeNotifier {
  Chats(this._core);

  /// Під час гортання частіше ядро не питаємо.
  static const Duration _rowsPause = Duration(milliseconds: 100);

  final CoreClient _core;

  ChatList list = const ChatList();
  OpenChat? open;

  /// Не частина чату: кадр мусить дотліти й тоді, коли чат уже закрито.
  late final OnceShow once = OnceShow(
    _core,
    (int chat, FileTrouble trouble) {
      if (open?.chat == chat) {
        open?.say(trouble);
      }
    },
    films: films,
    voices: voices,
  );

  /// Теж не частина чату: голосове дослуховують і поза ним.
  late final VoiceShow voices = VoiceShow(_core, _sayPlay);
  late final Films films = Films(_core, _sayPlay);
  late final FileCache cache = FileCache(_core);

  RowRange? _asked;
  RowRange? _visible;
  Timer? _pause;

  void _sayPlay(int chat, PlayTrouble trouble) {
    if (open?.chat == chat) {
      open?.sayPlay(trouble);
    }
  }

  void apply(ChatEvent event) {
    switch (event) {
      case ChatsChanged():
        list = event.list;
        notifyListeners();
      case OneChatEvent():
        if (event is MessagesGone) {
          once.gone(event.chat, event.ids);
          films.gone(event.chat, event.ids);
          voices.gone(event.chat, event.ids);
        }
        open?.apply(event);
        if (open?.isLeft ?? false) {
          closeChat();
        }
      case SecretReady():
        // Поки сервер відповідав, людина могла піти в інший чат: звідти її не забираємо.
        if (open case final OpenChat from when from.chat == event.from) {
          openChat(
            ChatRow(chat: event.chat, kind: ChatKind.secret, title: from.title),
          );
        }
      case NoteOpened():
        openChat(_rowOf(event.chat));
      case OnceEvent():
        once.apply(event);
      case VoiceEvent():
        voices.apply(event);
      case FilmEvent():
        films.apply(event);
      case RecordChanged():
        if (open case final OpenChat open) {
          open.recorder.apply(event);
        } else if (event.on) {
          _core.dropVoice();
        }
      case CacheChanged():
        cache.apply(event);
      case PickEvent():
        if (open case final OpenChat open) {
          open.pick(event);
        } else if (event is FilePicked) {
          _core.unpickFiles();
        }
    }
  }

  /// Рядок чату, якого може не бути в показаному вікні списку: справжні назву й вид одразу скаже
  /// шапка.
  ChatRow _rowOf(int chat) => list.rows.firstWhere(
    (ChatRow row) => row.chat == chat,
    orElse: () => ChatRow(
      chat: chat,
      kind: chat < 0 ? ChatKind.group : ChatKind.person,
      title: '',
    ),
  );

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
    _leave();
    open = OpenChat(_core, row, once: once, voices: voices, films: films);
    _core.openChat(row.chat);
    notifyListeners();
  }

  /// Голосове грає далі: спинити його можна рядком над чатами (`VoiceBar`).
  void _leave() {
    once.close();
    films.leave();
    if (open case final OpenChat open) {
      voices.leave(open.chat, open.title);
    }
    open?.dispose();
  }

  void closeChat() {
    _leave();
    open = null;
    _core.closeChat();
    notifyListeners();
  }

  @override
  void dispose() {
    _pause?.cancel();
    once.dispose();
    films.dispose();
    voices.dispose();
    cache.dispose();
    open?.dispose();
    super.dispose();
  }
}

/// Відкритий чат: шапка, вікно історії й те, що ядру кажуть не щоразу, а з паузами.
class OpenChat extends ChangeNotifier {
  OpenChat(
    this._core,
    this._row, {
    required this.once,
    required this.voices,
    required this.films,
  });

  /// Довша сторона кружечка в чаті й відео на все вікно.
  static const double roundSide = 240;
  static const double _filmSide = 1280;

  static const Duration _readPause = Duration(milliseconds: 300);
  static const Duration _typingPause = Duration(seconds: 5);

  /// Через скільки після відмови просити історію знову, якщо сервер не назвав більшого.
  static const Duration _askPause = Duration(seconds: 3);

  /// Скільки видно звістку, на яку нема чого відповідати.
  static const Duration _savedTime = Duration(seconds: 4);

  final CoreClient _core;

  /// Рядок, з якого чат відкрили: доки шапки немає, назва звідси.
  final ChatRow _row;
  final ChatWindow window = ChatWindow();
  final OnceShow once;
  final VoiceShow voices;
  final Films films;
  late final Recorder recorder = Recorder(
    _core,
    sayPlay,
    onTurn: notifyListeners,
  );
  late final Stickers stickers = Stickers(_core, chat);
  late final Pictures pictures = Pictures(
    (int id, {required bool full}) => _core.showPicture(chat, id, full: full),
  );
  late final Attachment attachment = Attachment(_core);
  ChatInfo? info;

  /// Остання відмова, доки її не закрили.
  ChatRefused? refusal;

  /// Чому з файлом не вийшло, доки цього не закрили.
  FileTrouble? trouble;

  /// Чому не вийшло послухати чи записати, доки цього не закрили.
  PlayTrouble? playTrouble;

  /// На що відповідає те, що зараз пишуть.
  Message? reply;

  /// Файл щойно збережено.
  bool saved = false;

  /// Фото, розгорнуте на все вікно.
  Message? viewed;

  /// Просили почати секретний чат, відповіді ще немає.
  bool starting = false;

  /// Запрошення прийнято тут, а ядро ще не відповіло.
  bool accepting = false;

  /// Просили закрити так, що чату може не стати.
  bool _leaving = false;

  /// Чату, з якого людина йшла сама, вже немає: лишатись у ньому нема чого.
  bool isLeft = false;
  bool _showsKey = false;

  /// Файли повідомлень у дорозі.
  final Map<int, FileMoving> _moving = <int, FileMoving>{};

  /// Вибраний файл став повідомленням (`null`) чи не став.
  void Function(FileTrouble? trouble)? onSent;

  /// Екран ставить тут опору на те, що читають, поки повідомлення ще на старих місцях.
  VoidCallback? beforeChange;

  /// Зміни, на які ядро ще не відповіло: відмовить — набране вернеться людині.
  final Map<int, (Message, String)> _edits = <int, (Message, String)>{};

  /// Куди просили перейти, доки історії звідти немає.
  int _at = 0;
  int _read = 0;
  int _seen = 0;
  Timer? _readTimer;
  Timer? _typingTimer;
  Timer? _askTimer;
  Timer? _savedTimer;

  int get chat => _row.chat;
  ChatKind get kind => info?.kind ?? _row.kind;
  String get title => info?.title ?? _row.title;
  SecretInfo? get secret => info?.secret;
  bool get canWrite =>
      (info?.canWrite ?? false) &&
      (secret == null || secret!.stage == SecretStage.open);

  /// Ключ шифрування розгорнуто на все вікно.
  bool get showsKey => _showsKey && (secret?.hasPrint ?? false);

  /// Поверх чату — шар на все вікно.
  bool get isCovered => viewed != null || once.isOpen || showsKey;

  void apply(OneChatEvent event) {
    // Попередній чат ще може договорювати.
    if (event.chat != chat) {
      return;
    }
    switch (event) {
      case ChatChanged():
        info = event.info;
        accepting = false;
        if (secret?.stage == SecretStage.closed) {
          _leaving = false;
        }
      case HistoryLoaded(:final History history):
        if (history.part != HistoryPart.opened) {
          beforeChange?.call();
        } else {
          pictures.forgetAsked();
        }
        window.add(history);
        if (!window.isBlank) {
          _at = 0;
        }
        if (history.messages.isEmpty && !window.isBlank) {
          _askLater(_askPause);
        }
      case MessagesChanged():
        beforeChange?.call();
        event.messages.forEach(_follow);
        window.put(event.messages);
        for (final Message message in event.messages) {
          _edits.remove(message.id);
        }
      case MessagesGone():
        beforeChange?.call();
        window.remove(event.ids);
        event.ids.forEach(_moving.remove);
        event.ids.forEach(pictures.forget);
        stickers.forget(event.ids);
        if (event.ids.contains(viewed?.id)) {
          closePhoto();
        }
        if (window.messages.isEmpty && !(window.start && window.end)) {
          _core.openChat(chat);
        }
      case ChatRefused():
        starting = false;
        accepting = false;
        if (_leaving && event.reason == ChatRefusal.gone) {
          isLeft = true;
          return;
        }
        _leaving = false;
        forgetRefusal();
        refusal = event;
        _askLater(event.wait > _askPause ? event.wait : _askPause);
      case PictureArrived():
        // Про картинки каже свій слухач: перебудовувати заради них усе вікно нема чого.
        pictures.arrived(event);
        return;
      case StickerMoving():
        stickers.moving(event);
        return;
      case StickerStill():
        // Далі — наново оглянути видиме: йому тепер треба нерухома картинка, а місце вільне.
        stickers.still(event);
      case PictureFailed():
        pictures.failed(event);
        if (event.trouble != FileTrouble.gone || event.id != viewed?.id) {
          return;
        }
        closePhoto();
        say(event.trouble);
      case FileMoving():
        if (event.id == 0) {
          attachment.moved(event);
          return;
        }
        // Запізніле, про вже надіслане: число лишилось би на екрані назавжди.
        if (event.id > 0 || window[event.id] != null) {
          _moving[event.id] = event;
        }
      case FileMoved():
        _finish(event);
    }
    notifyListeners();
  }

  /// Повідомлення змінилось: те саме мусить статися з його картинкою і файлом.
  void _follow(Message message) {
    final Message? old = window[message.id];
    if (message.was != 0) {
      pictures.rename(message.was, message.id);
      voices.rename(chat, message.was, message.id);
      films.rename(chat, message.was, message.id);
      _moving.remove(message.was);
    } else if (old != null && !_samePicture(old.file, message.file)) {
      pictures.forget(message.id);
      films.gone(chat, <int>[message.id]);
    }
    final bool left = message.id < 0 || (old?.isLeaving ?? false);
    if (left && message.delivery != Delivery.pending) {
      _moving.remove(message.id);
    }
    final int? id = viewed?.id;
    if (id != null && (id == message.id || id == message.was)) {
      if (message.file?.opens ?? false) {
        viewed = message;
      } else {
        closePhoto();
      }
    }
  }

  static bool _samePicture(Media? a, Media? b) =>
      a?.size == b?.size && a?.width == b?.width && a?.height == b?.height;

  void _finish(FileMoved event) {
    final FileTrouble? trouble = event.trouble;
    if (event.id == 0) {
      if (attachment.finish()) {
        onSent?.call(trouble);
      }
    } else {
      _moving.remove(event.id);
      if (trouble == null) {
        forgetRefusal();
        saved = true;
        _savedTimer = Timer(_savedTime, forgetRefusal);
      }
    }
    if (trouble != null) {
      say(trouble);
    }
  }

  /// Файл повідомлення [id] у дорозі; `null` — нікуди не йде.
  FileMoving? movingOf(int id) => _moving[id];

  /// Каже людині, чому з файлом не вийшло; те, що вона скасувала сама, — мовчки.
  void say(FileTrouble trouble) {
    if (trouble != FileTrouble.cancelled) {
      forgetRefusal();
      this.trouble = trouble;
      notifyListeners();
    }
  }

  void sayPlay(PlayTrouble trouble) {
    forgetRefusal();
    playTrouble = trouble;
    notifyListeners();
  }

  /// На екрані зараз [messages]; [scale] і [calm] — як у [Stickers.show].
  void show(
    List<Message> messages, {
    required double scale,
    required bool calm,
  }) {
    stickers.show(messages, scale: scale, calm: calm);
    films.show(chat, messages, scale: scale, calm: calm);
    // Рухомому нерухома картинка ні до чого: ядро читало б той самий файл двічі.
    pictures.show(
      messages.where((Message message) => !stickers.moves(message.id)),
    );
  }

  void startRecording() {
    forgetRefusal();
    // Динаміки поруч із мікрофоном записались би теж.
    voices.stop();
    films.hush();
    recorder.start();
  }

  void sendRecording() {
    _beforeSend();
    recorder.send(chat, reply: reply?.id ?? 0);
    reply = null;
    notifyListeners();
  }

  void pick(PickEvent event) {
    attachment.apply(event);
    if (event is FileNotPicked) {
      say(event.trouble);
    }
  }

  /// Розгорнути фото чи відео на все вікно.
  void openPhoto(Message message) {
    viewed = message;
    if (message.file?.kind.isFilm ?? false) {
      // Чому не вийшло минулого разу, після нового натиску вже не новина.
      forgetRefusal();
      films.play(
        chat,
        message.id,
        FilmUse.viewer,
        side: _filmSide,
        loops: message.file?.kind == MediaKind.gif,
      );
    } else {
      pictures.open(message.id);
    }
    notifyListeners();
  }

  void playRound(int id) {
    if (films.of(chat, id) case final Film film) {
      films.toggle(film);
    } else {
      films.play(chat, id, FilmUse.round, side: roundSide);
    }
  }

  void closePhoto() {
    if (viewed case final Message message) {
      viewed = null;
      pictures.close();
      if (films.of(chat, message.id) case final Film film) {
        unawaited(films.stop(film));
      }
      notifyListeners();
    }
  }

  /// Запросити цю людину в секретний чат.
  void startSecret() {
    forgetRefusal();
    starting = true;
    _core.startSecret(chat);
    notifyListeners();
  }

  void acceptSecret() {
    forgetRefusal();
    accepting = true;
    _core.acceptSecret(chat);
    notifyListeners();
  }

  /// Закрити секретний чат, відхилити запрошення чи прибрати історію вже закритого.
  void closeSecret({bool forget = false, bool forAll = false}) {
    forgetRefusal();
    // Чату, який ще не почався, після цього немає і без [forget].
    _leaving =
        forget ||
        secret?.stage == SecretStage.waiting ||
        secret?.stage == SecretStage.invited;
    _core.closeSecret(chat, forget: forget, forAll: forAll);
  }

  void setSecretTimer(int seconds) {
    forgetRefusal();
    if (seconds != secret?.timer) {
      _core.setSecretTimer(chat, seconds);
    }
  }

  void showKey() {
    _showsKey = true;
    notifyListeners();
  }

  void closeKey() {
    _showsKey = false;
    notifyListeners();
  }

  /// Що робить натиск на медіа [message].
  ({
    void Function() open,
    void Function() retry,
    void Function() save,
    void Function() stop,
  })
  commandsFor(Message message) => (
    open: () => switch (message) {
      _ when message.canOpen => once.open(chat, message.id),
      Message(file: Media(kind: MediaKind.round)) => playRound(message.id),
      _ => openPhoto(message),
    },
    retry: () => pictures.retry(message.id),
    save: () => saveFile(message.id),
    stop: () => stopFile(message.id),
  );

  void saveFile(int id) {
    forgetRefusal();
    _core.saveFile(chat, id);
  }

  void stopFile(int id) => _core.stopFile(chat, id);

  void _askLater(Duration pause) {
    _askTimer?.cancel();
    _askTimer = Timer(pause, () {
      window.forgetAsked();
      // Не прийшла й перша частина: від порожнього вікна сторінок не просять.
      if (window.isBlank) {
        openAt(_at);
      }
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
  void openAt(int id) {
    _at = id;
    _core.openChat(chat, at: id);
  }

  /// `false` — задовге: ядро його не отримало.
  bool send(String text, {int reply = 0}) {
    _beforeSend();
    return _core.sendText(chat, text, reply: reply);
  }

  /// Надіслати вибраний файл із підписом [text]. `false` — задовгий. Прийняте ще не надіслане:
  /// чим скінчилось, каже [onSent].
  bool sendAttachment(String text, {int reply = 0}) {
    _beforeSend();
    return attachment.send(chat, text, reply: reply);
  }

  void _beforeSend() {
    forgetRefusal();
    if (!window.end) {
      // Своє повідомлення стане в кінець, а його тут не видно.
      openAt(0);
    }
  }

  bool edit(Message message, String text) {
    forgetRefusal();
    final bool taken = _core.editText(chat, message.id, text);
    if (taken) {
      _edits[message.id] = (message, text);
    }
    return taken;
  }

  /// Зміна повідомлення [id], якої сервер ще не прийняв або не прийняв узагалі.
  (Message, String)? takeEdit(int id) => _edits.remove(id);

  void delete(int id, {required bool forAll}) {
    forgetRefusal();
    _core.deleteMessage(chat, id, forAll: forAll);
  }

  void retry(int id) {
    forgetRefusal();
    _core.retryMessage(chat, id);
  }

  void forgetRefusal() {
    _savedTimer?.cancel();
    if (refusal != null || trouble != null || playTrouble != null || saved) {
      refusal = null;
      trouble = null;
      playTrouble = null;
      saved = false;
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
    _savedTimer?.cancel();
    pictures.dispose();
    stickers.dispose();
    recorder.dispose();
    attachment.dispose();
    super.dispose();
  }
}
