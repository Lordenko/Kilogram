import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';

import '../chats/chat_window.dart' show compareIds;
import '../core/core_client.dart';

/// Чати фейкового ядра: у пам'яті, з відповіддю не одразу. Кожен показує щось своє, а решта —
/// щоб було що гортати.
class FakeChats {
  FakeChats(this._emit, this._delay) {
    _add(_Chat(1, ChatKind.person, 'Оля', pinned: true), 40);
    _add(_Chat(2, ChatKind.saved, ''), 5);
    _add(_Chat(-3, ChatKind.group, 'Велика група'), longChat);
    _add(_Chat(-4, ChatKind.channel, 'Новини', writable: false), 120);
    _add(_Chat(-5, ChatKind.group, 'Без копіювання', protected: true), 30);
    _add(_Chat(6, ChatKind.bot, 'Бот'), 0);
    _add(_Chat(7, ChatKind.person, ''), 3);
    for (int n = 0; n < 60; n++) {
      _add(_Chat(100 + n, ChatKind.person, 'Знайомий $n', archived: n > 40), 2);
    }
    _invite(_Chat(_secrets--, ChatKind.secret, 'Петро'), out: false);
    _chats.values.elementAt(2).readIn -= 25;
    _addKinds(_chats[1]!);
  }

  /// Повідомлень у найдовшому чаті.
  static const int longChat = 2500;

  /// Текст, у якому «сервер» відмовить.
  static const String refused = 'fail';
  static const int _page = 50;

  /// Номер наступного секретного чату.
  int _secrets = -9001;

  final void Function(CoreEvent) _emit;
  final Duration _delay;
  final Map<int, _Chat> _chats = <int, _Chat>{};
  int _unsent = 0;
  int _open = 0;
  (int, int)? _shown;

  void _add(_Chat chat, int count) {
    _chats[chat.id] = chat;
    final int now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
    for (int id = 1; id <= count; id++) {
      final bool out = chat.canWrite && id % 3 == 0;
      chat.messages.add(
        Message(
          id: id,
          date: now - (count - id) * 1800 - chat.id.abs() * 60,
          out: out,
          author: chat.kind == ChatKind.group && !out
              ? 'Учасник ${id % 5}'
              : '',
          authorId: out ? 0 : id % 5 + 1,
          authorPhoto: _photoOf(out ? 0 : id % 5 + 1),
          text: 'Повідомлення $id. ${'Ще трохи тексту. ' * (id * 7 % 11)}'
              .trimRight(),
          reply: id % 10 == 0
              ? Reply(id: id - 9, author: 'Хтось', text: 'Повідомлення')
              : null,
          edited: id % 17 == 0,
          canEdit: out,
          canRevoke: out,
          canDelete: chat.kind != ChatKind.channel,
        ),
      );
    }
    chat
      ..readIn = count
      ..readOut = count;
  }

  static const int _photoWidth = 1280;
  static const int _photoHeight = 960;

  static Media _photo(int id) => Media(
    width: _photoWidth,
    height: _photoHeight,
    size: 345678,
    picture: true,
    save: true,
    tiny: pixels(id, 64),
    kind: MediaKind.picture,
  );

  static Media _voice(int seconds, {bool unheard = true}) => Media(
    size: seconds * 4000,
    save: true,
    kind: MediaKind.voice,
    voice: Voice(
      seconds: seconds,
      wave: List<int>.generate(100, (int i) => i * i * 7 % 32),
      unheard: unheard,
    ),
  );

  /// Кольоровий перехід завширшки [width]: у кожного повідомлення — свій.
  static Pixels pixels(int id, int width) {
    final int height = width * _photoHeight ~/ _photoWidth;
    final Uint8List rgba = Uint8List(width * height * 4);
    int at = 0;
    for (int y = 0; y < height; y++) {
      for (int x = 0; x < width; x++) {
        rgba[at++] = 255 * x ~/ width;
        rgba[at++] = 255 * y ~/ height;
        rgba[at++] = id * 53 & 0xFF;
        rgba[at++] = 255;
      }
    }
    return Pixels(width: width, height: height, rgba: rgba);
  }

  /// По одному повідомленню кожного виду.
  static void _addKinds(_Chat chat) {
    for (final Content content
        in Content.values
            .skip(1)
            .where(
              (Content content) =>
                  content != Content.secretInvite &&
                  content != Content.screenshot,
            )) {
      final Message last = chat.messages.last;
      chat.messages.add(
        Message(
          id: last.id + 1,
          date: last.date + 1,
          content: content,
          author: content.isService ? 'Оля' : '',
          detail: switch (content) {
            Content.file => 'звіт.pdf',
            Content.audio => 'Гурт — Пісня 2',
            _ => '',
          },
          text: content == Content.photo ? 'Підпис до фото' : '',
          media: switch (content) {
            Content.photo => _photo(last.id + 1),
            Content.voice => _voice(12),
            Content.audio => const Media(
              size: 3456789,
              save: true,
              kind: MediaKind.music,
              song: 181,
            ),
            Content.sticker => Media(
              width: 512,
              height: 512,
              save: true,
              kind: MediaKind.sticker,
              tiny: pixels(last.id + 1, 64),
            ),
            Content.file ||
            Content.video => const Media(size: 34567890, save: true),
            _ => null,
          },
          once: content == Content.oneTime ? OnceStage.fresh : OnceStage.no,
        ),
      );
    }
    for (int i = 0; i < 5; i++) {
      final Message last = chat.messages.last;
      chat.messages.add(
        Message(
          id: last.id + 1,
          date: last.date + 1,
          content: Content.photo,
          text: i == 0 ? 'Підпис до альбому' : '',
          media: _photo(last.id + 1),
          album: 1,
          canDelete: true,
        ),
      );
    }
    chat.readIn = chat.messages.last.id;
  }

  void _later(void Function() action) =>
      unawaited(Future<void>.delayed(_delay, action));

  void show({required int first, required int count}) {
    _shown = (first, count);
    _later(_tellRows);
  }

  void _tellRows() {
    if (_shown case (final int first, final int count)) {
      final List<_Chat> all = _chats.values.toList()
        ..sort((_Chat a, _Chat b) => a.place(b));
      _emit(
        ChatsChanged(
          ChatList(
            first: first,
            total: all.length,
            loading: false,
            rows: <ChatRow>[
              for (final _Chat chat in all.skip(first).take(count)) chat.row,
            ],
          ),
        ),
      );
    }
  }

  void open(int id, int at) {
    final _Chat? chat = _chats[id];
    if (chat == null) {
      return;
    }
    _open = id;
    _later(() {
      _emit(ChatChanged(chat.info));
      final int count = chat.messages.length;
      final int from = at == 0
          ? math.max(0, count - _page)
          : math.max(0, chat.indexOf(at) - _page ~/ 2);
      _tell(chat, HistoryPart.opened, from, from + _page, at: at);
    });
  }

  void close() => _open = 0;

  void load(int id, {required int from, required bool newer}) => _later(() {
    final _Chat? chat = _chats[id];
    if (chat == null || _open != id) {
      return;
    }
    final int at = chat.indexOf(from);
    newer
        ? _tell(chat, HistoryPart.newer, at + 1, at + 1 + _page)
        : _tell(chat, HistoryPart.older, at - _page, at);
  });

  void _tell(_Chat chat, HistoryPart part, int from, int to, {int at = 0}) {
    final int count = chat.messages.length;
    final int first = from.clamp(0, count);
    final int last = to.clamp(first, count);
    _emit(
      HistoryLoaded(
        History(
          chat: chat.id,
          part: part,
          start: first == 0,
          end: last == count,
          at: at,
          messages: chat.messages.sublist(first, last),
        ),
      ),
    );
  }

  void _put(_Chat chat, Message message) {
    chat.messages
      ..removeWhere((Message m) => m.id == message.id || m.id == message.was)
      ..insert(chat.indexOf(message.id), message);
    if (_open == chat.id) {
      _emit(MessagesChanged(chat.id, <Message>[message]));
      _emit(ChatChanged(chat.info));
    }
    _tellRows();
  }

  void send(
    int id,
    String text,
    int reply, {
    Content content = Content.text,
    FilePicked? file,
    Media? media,
    int album = 0,
  }) {
    final _Chat? chat = _chats[id];
    if (chat == null || !chat.canWrite) {
      _emit(ChatRefused(id, ChatRefusal.gone));
      return;
    }
    final Message? to = chat.find(reply);
    final Message waiting = Message(
      id: --_unsent,
      date: DateTime.now().millisecondsSinceEpoch ~/ 1000,
      out: true,
      delivery: Delivery.pending,
      content: content,
      text: text,
      detail: content == Content.file ? file?.name ?? '' : '',
      media:
          media ??
          switch (content) {
            Content.photo => _photo(_unsent),
            Content.file => Media(size: file?.size ?? 0),
            _ => null,
          },
      album: album,
      once: content == Content.oneTime ? OnceStage.waiting : OnceStage.no,
      reply: to == null
          ? null
          : Reply(
              id: to.id,
              author: to.out
                  ? 'Я'
                  : to.author.isEmpty
                  ? chat.title
                  : to.author,
              text: to.text,
            ),
    );
    _put(chat, waiting);
    _deliver(chat, waiting);
  }

  /// Одразу, без паузи: фото просить кожен екран із чатами, а не лише той, що перевіряють.
  void showFace(int id, {required bool loads}) => scheduleMicrotask(
    () => _emit(
      loads
          ? FaceArrived(id, _photoOf(id), pixels(id, 100))
          : FaceFailed(id, FileTrouble.off),
    ),
  );

  void showPicture(
    int id,
    int message, {
    required bool full,
    required bool loads,
  }) => _later(() {
    final bool known = _chats[id]?.find(message)?.file?.still ?? false;
    _emit(
      !loads
          ? PictureFailed(id, message, FileTrouble.off)
          : known
          ? PictureArrived(
              id,
              message,
              pixels(message, full ? _photoWidth : _photoWidth ~/ 2),
              full: full,
            )
          : PictureFailed(id, message, FileTrouble.gone),
    );
  });

  (int, int)? _once;

  /// Самого кадру фейк не має: його дає лише міст, тож runner відмовить, і людина побачить, що
  /// не вийшло.
  void openOnce(int id, int message) {
    _once = (id, message);
    _later(() {
      if (_once != (id, message)) {
        return;
      }
      if (_chats[id]?.find(message) case final Message once) {
        _put(_chats[id]!, once.copyWith(once: OnceStage.viewed));
      }
      _emit(
        OnceOpened(
          id,
          message,
          width: _photoWidth,
          height: _photoHeight,
          left: const Duration(seconds: 10),
        ),
      );
    });
  }

  void closeOnce() {
    if (_once case (final int id, final int message)) {
      _once = null;
      _later(() => _emit(OnceClosed(id, message)));
    }
  }

  final Set<(int, int)> _saving = <(int, int)>{};

  void save(int id, int message) {
    if (_saving.add((id, message))) {
      unawaited(
        _carry(
          id,
          message,
          34567890,
          () => _saving.contains((id, message)),
        ).then((bool whole) {
          _saving.remove((id, message));
          _emit(FileMoved(id, message, whole ? null : FileTrouble.cancelled));
        }),
      );
    }
  }

  void stop(int id, int message) => _saving.remove((id, message));

  /// Файл у дорозі; `false` — її перервали.
  Future<bool> _carry(
    int id,
    int message,
    int total,
    bool Function() goes,
  ) async {
    const int steps = 8;
    for (int step = 0; step < steps; step++) {
      _emit(FileMoving(id, message, done: total * step ~/ steps, total: total));
      await Future<void>.delayed(_delay);
      if (!goes()) {
        return false;
      }
    }
    return true;
  }

  List<FilePicked> _picked = const <FilePicked>[];
  int _picks = 0;

  /// Діалогу фейк не має: вибирає по черзі фото, файл, усе разом і відео.
  void pick() {
    const FilePicked photo = FilePicked(
      name: 'фото.jpg',
      size: 2345678,
      picture: true,
    );
    const FilePicked file = FilePicked(name: 'архів.zip', size: 234567890);
    const FilePicked video = FilePicked(
      name: 'відео.mp4',
      size: 34567890,
      picture: true,
      length: 65,
    );
    final List<FilePicked> files = switch (_picks++ % 4) {
      0 => const <FilePicked>[photo],
      1 => const <FilePicked>[file],
      2 => const <FilePicked>[photo, photo, photo, file],
      _ => const <FilePicked>[video],
    };
    _later(() {
      _picked = <FilePicked>[
        for (final (int place, FilePicked file) in files.indexed)
          FilePicked(
            name: file.name,
            size: file.size,
            picture: file.picture,
            length: file.length,
            place: place,
            count: files.length,
          ),
      ]..forEach(_emit);
      for (final FilePicked file in _picked) {
        if (file.picture) {
          _later(
            () => _emit(
              PickedPicture(
                pixels(file.place + 1, _photoWidth ~/ 2),
                place: file.place,
              ),
            ),
          );
        }
      }
    });
  }

  void unpick() => _picked = const <FilePicked>[];

  int _albums = 1;

  bool sendPicked(
    int id,
    String text,
    int reply, {
    required List<int> photos,
    required bool once,
    bool postponed = false,
  }) {
    final List<FilePicked> files = _picked;
    if (files.isEmpty) {
      _emit(FileMoved(id, 0, FileTrouble.gone));
      return true;
    }
    final int size = files.fold(0, (int sum, FilePicked f) => sum + f.size);
    unawaited(
      _carry(id, 0, size, () => identical(_picked, files)).then((bool whole) {
        unpick();
        _emit(FileMoved(id, 0, whole ? null : FileTrouble.cancelled));
        if (!whole || postponed) {
          return;
        }
        // Фото й файли разом Telegram не показує: це два альбоми.
        for (final bool asPhotos in <bool>[true, false]) {
          final Iterable<FilePicked> part = files.where(
            (FilePicked file) => photos.contains(file.place) == asPhotos,
          );
          final int album = part.length > 1 ? ++_albums : 0;
          for (final FilePicked file in part) {
            send(
              id,
              file.place == 0 ? text : '',
              reply,
              content: once
                  ? Content.oneTime
                  : !asPhotos
                  ? Content.file
                  : file.length > 0
                  ? Content.video
                  : Content.photo,
              file: file,
              album: album,
            );
          }
        }
      }),
    );
    return true;
  }

  int secondsOf(int id, int message) =>
      _chats[id]?.find(message)?.file?.voice?.seconds ?? 0;

  void sendVoice(int id, int seconds, int reply, {bool once = false}) => once
      ? send(id, '', reply, content: Content.oneTime)
      : send(id, '', reply, content: Content.voice, media: _voice(seconds));

  void _deliver(_Chat chat, Message waiting) => _later(() {
    if (chat.find(waiting.id) == null) {
      return;
    }
    if (waiting.text == refused) {
      _put(chat, waiting.copyWith(delivery: Delivery.failed));
      return;
    }
    final bool secret = chat.kind == ChatKind.secret;
    final Message sent = waiting.copyWith(
      id: chat.lastId + 1,
      was: waiting.id,
      delivery: Delivery.sent,
      canEdit: !secret,
      canRevoke: true,
      canDelete: !secret,
    );
    _put(chat, sent);
    if (chat.kind == ChatKind.person || secret) {
      _later(() => _answer(chat, sent));
    }
  });

  void _answer(_Chat chat, Message to) {
    if (!chat.canWrite) {
      return;
    }
    chat.readOut = to.id;
    _put(
      chat,
      Message(
        id: chat.lastId + 1,
        date: to.date + 1,
        text: 'Відповідь на «${to.text}»',
        canRevoke: chat.kind == ChatKind.secret,
        canDelete: chat.kind != ChatKind.secret,
        reply: Reply(id: to.id, author: 'Я', text: to.text),
      ),
    );
  }

  void edit(int id, int message, String text) => _later(() {
    final _Chat chat = _chats[id]!;
    final Message? old = chat.find(message);
    if (old == null) {
      _emit(ChatRefused(id, ChatRefusal.gone, edit: message));
    } else {
      _put(chat, old.copyWith(text: text, edited: true));
    }
  });

  void delete(int id, int message) => _later(() {
    _chats[id]?.messages.removeWhere((Message m) => m.id == message);
    _emit(MessagesGone(id, <int>[message]));
    _tellRows();
  });

  void retry(int id, int message) {
    final _Chat chat = _chats[id]!;
    if (chat.find(message) case final Message failed) {
      final Message waiting = failed.copyWith(delivery: Delivery.pending);
      _put(chat, waiting);
      _deliver(chat, waiting);
    }
  }

  void _invite(_Chat chat, {required bool out}) {
    chat
      ..secret = SecretInfo(
        stage: out ? SecretStage.waiting : SecretStage.invited,
      )
      ..messages.add(_note(chat, Content.secretInvite, out: out));
    _chats[chat.id] = chat;
  }

  static Message _note(
    _Chat chat,
    Content content, {
    String detail = '',
    bool out = true,
  }) => Message(
    id: chat.lastId + 1,
    date: DateTime.now().millisecondsSinceEpoch ~/ 1000,
    out: out,
    content: content,
    detail: detail,
    canDelete: true,
  );

  void startSecret(int id) => _later(() {
    final _Chat? person = _chats[id];
    if (person?.kind != ChatKind.person) {
      _emit(ChatRefused(id, ChatRefusal.forbidden));
      return;
    }
    final _Chat chat = _Chat(_secrets--, ChatKind.secret, person!.title);
    _invite(chat, out: true);
    _emit(SecretReady(from: id, chat: chat.id));
    _tellRows();
    // Відкрити новий чат треба встигнути: доти співрозмовник не відповідає.
    _later(() => _later(() => _step(chat, SecretStage.open)));
  });

  void acceptSecret(int id) => _later(() {
    final _Chat? chat = _chats[id];
    if (chat?.secret?.stage != SecretStage.invited) {
      _emit(ChatRefused(id, ChatRefusal.gone));
      return;
    }
    _step(chat!, SecretStage.joining);
    _later(() => _step(chat, SecretStage.open));
  });

  void closeSecret(int id, {required bool forget}) => _later(() {
    final _Chat? chat = _chats[id];
    final SecretStage? stage = chat?.secret?.stage;
    if (chat == null ||
        forget ||
        stage == SecretStage.waiting ||
        stage == SecretStage.invited) {
      _chats.remove(id);
      _emit(ChatRefused(id, ChatRefusal.gone));
      _tellRows();
    } else {
      _step(chat, SecretStage.closed);
    }
  });

  void setSecretTimer(int id, int seconds) => _later(() {
    final _Chat? chat = _chats[id];
    if (chat == null || !chat.canWrite) {
      _emit(ChatRefused(id, ChatRefusal.gone));
      return;
    }
    chat.secret = SecretInfo(
      stage: SecretStage.open,
      timer: seconds,
      keyPrint: chat.secret!.keyPrint,
    );
    _put(chat, _note(chat, Content.timerChanged, detail: '$seconds'));
  });

  /// Чат, якого вже немає чи який закрили, далі не йде.
  void _step(_Chat chat, SecretStage stage) {
    if (_chats[chat.id] != chat || chat.secret!.stage == SecretStage.closed) {
      return;
    }
    chat.secret = SecretInfo(
      stage: stage,
      timer: chat.secret!.timer,
      keyPrint: <int>[
        for (int n = 0; n < SecretInfo.printLength; n++)
          (n * 73 + chat.id) & 0xFF,
      ],
    );
    if (_open == chat.id) {
      _emit(ChatChanged(chat.info));
    }
    _tellRows();
  }

  void read(int id, int message) {
    final _Chat? chat = _chats[id];
    if (chat == null) {
      return;
    }
    chat.readIn = math.max(chat.readIn, message);
    _emit(ChatChanged(chat.info));
    _tellRows();
  }
}

class _Chat {
  _Chat(
    this.id,
    this.kind,
    this.title, {
    this.writable = true,
    this.protected = false,
    this.pinned = false,
    this.archived = false,
  });

  final int id;
  final ChatKind kind;
  final String title;
  final bool writable;
  final bool protected;
  final bool pinned;
  final bool archived;
  final List<Message> messages = <Message>[];
  int readIn = 0;
  int readOut = 0;

  /// Лише в секретного чату.
  SecretInfo? secret;

  bool get canWrite =>
      writable && (secret == null || secret!.stage == SecretStage.open);

  int get unread =>
      messages.where((Message m) => !m.out && m.id > readIn).length;

  int get lastId => messages.fold(0, (int id, Message m) => math.max(id, m.id));

  /// Де повідомлення є чи мало б бути.
  int indexOf(int message) {
    final int at = messages.indexWhere(
      (Message m) => compareIds(m.id, message) >= 0,
    );
    return at < 0 ? messages.length : at;
  }

  Message? find(int message) =>
      messages.where((Message m) => m.id == message).firstOrNull;

  /// Порядок списку: закріплені, решта, архів; у кожному — нові спершу.
  int place(_Chat other) {
    int rank(_Chat chat) => chat.pinned
        ? 0
        : chat.archived
        ? 2
        : 1;
    int date(_Chat chat) => chat.messages.lastOrNull?.date ?? 0;
    return rank(this) != rank(other)
        ? rank(this) - rank(other)
        : date(other) - date(this);
  }

  ChatInfo get info => ChatInfo(
    chat: id,
    kind: kind,
    title: title,
    canWrite: canWrite,
    protected: protected,
    readOut: readOut,
    readIn: readIn,
    unread: unread,
    secret: secret,
  );

  ChatRow get row {
    final Message? last = messages.lastOrNull;
    return ChatRow(
      chat: id,
      kind: kind,
      title: title,
      author: last?.author ?? '',
      out: last?.out ?? false,
      read: (last?.id ?? 0) <= readOut,
      delivery: last?.delivery ?? Delivery.sent,
      content: last?.content ?? Content.text,
      text: switch (last) {
        null => '',
        final Message m when m.text.isEmpty => m.detail,
        final Message m => m.text.split('\n').join(' '),
      },
      date: last?.date ?? 0,
      unread: unread,
      pinned: pinned,
      archived: archived,
      more: ChatRowMore(photo: _photoOf(id)),
    );
  }
}

/// Фото є в кожного другого.
int _photoOf(int id) => id.isEven ? id : 0;

extension on Message {
  Message copyWith({
    int? id,
    int? was,
    Delivery? delivery,
    String? text,
    bool? edited,
    bool? canEdit,
    bool? canRevoke,
    bool? canDelete,
    OnceStage? once,
  }) => Message(
    id: id ?? this.id,
    was: was ?? this.was,
    date: date,
    edited: edited ?? this.edited,
    out: out,
    delivery: delivery ?? this.delivery,
    author: author,
    authorId: authorId,
    authorPhoto: authorPhoto,
    content: content,
    text: text ?? this.text,
    detail: detail,
    reply: reply,
    canEdit: canEdit ?? this.canEdit,
    canRevoke: canRevoke ?? this.canRevoke,
    canDelete: canDelete ?? this.canDelete,
    protected: protected,
    media: media,
    once: once ?? this.once,
    album: album,
    more: more,
  );
}
