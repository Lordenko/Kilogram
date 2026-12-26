import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'acts.dart';
import 'attachment.dart';
import 'business.dart';
import 'chat_rows.dart';
import 'chat_window.dart';
import 'duties.dart';
import 'faces.dart';
import 'file_cache.dart';
import 'films.dart';
import 'following.dart';
import 'forwarding.dart';
import 'hinting.dart';
import 'hoard.dart';
import 'kept.dart';
import 'library.dart';
import 'marks.dart';
import 'music.dart';
import 'once_show.dart';
import 'people.dart';
import 'picks.dart';
import 'pictures.dart';
import 'reaching.dart';
import 'recorder.dart';
import 'search.dart';
import 'stickers.dart';
import 'text_pick.dart';
import 'topics.dart';
import 'typists.dart';
import 'voices.dart';
import 'wardrobe.dart';

/// Чати відкритого профілю: вікно списку, відкритий чат і останні закриті. Без віджетів: дизайн
/// міняє вигляд, а не поведінку.
class Chats extends ChangeNotifier {
  Chats(this._core) {
    _core.talk
      ..watchFolders()
      ..askChatPrefs();
    picks.addListener(notifyListeners);
  }

  final CoreClient _core;

  /// Який список показано.
  ChatPlace place = ChatPlace.all;
  ChatList list = const ChatList();
  OpenChat? open;
  final KeptChats _kept = KeptChats();

  /// Папки: «усі чати» (0) — теж папка.
  FoldersChanged folders = const FoldersChanged();

  /// Склад папки, про яку питали востаннє.
  FolderBody? folder;

  /// Вона — лише на цьому пристрої.
  bool folderLocal = false;

  /// Папка, якої ядро ще не прийняло, і чи вона місцева.
  (FolderBody, bool)? _saved;

  /// Чат, який чекає на склад папки: додати його чи прибрати.
  ({int chat, String title, int folder, bool add})? _moves;

  /// Чому з папками не вийшло.
  ChatRefusal? folderTrouble;

  /// Чому з рядком списку не вийшло: сам чат може бути й не відкрито.
  ChatRefusal? rowTrouble;
  Set<int> _acted = const <int>{};

  /// Група, теми якої показано замість списку.
  Topics? topics;

  /// Розмови й теги «Збереженого», показані замість списку.
  Hoard? hoard;
  late final Search search = Search(_core);
  final Typists typists = Typists();

  /// Хто в мережі, і хто ми самі.
  final People people = People();
  late final Wardrobe wardrobe = Wardrobe(_core, isWorn: _isWorn);

  bool _isWorn(int wall) => <DressChanged>[?open?.dress, ..._kept.dresses].any(
    (DressChanged dress) =>
        dress.wall?.id == wall ||
        dress.theme?.light.wall.id == wall ||
        dress.theme?.dark.wall.id == wall,
  );
  late final Business business = Business(_core.duty);
  late final Following following = Following(_core.duty, _core.reach, _follow);
  late final Acts acts = Acts(
    _core.acts,
    onPlace: (PlaceFound place) => open?.found(place),
    onLink: (LinkFound link) => open?.linked(link),
  );

  /// Вибрані чати списку: щось зробити з усіма або переслати в кожен.
  final ChatPicks picks = ChatPicks();
  ChatPrefs prefs = const ChatPrefs();

  /// Що пересилають: чат для цього вибирають у звичайному списку.
  Forwarding? forwarding;

  /// Чат для пересилання вже вибрано.
  bool _aimed = false;

  /// Людина шукає у відкритому чаті: у вузькому вікні знайдене стає перед ним, доки не виберуть.
  bool looksFor = false;

  /// Чи вибирають зараз чат для пересилання.
  bool get isAiming => forwarding != null && !_aimed;

  /// Слова самого Telegram, яких ще не закрили: показувати їх — умова API.
  final List<NoticeArrived> notices = <NoticeArrived>[];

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
  late final MusicShow music = MusicShow(_core.studio);
  late final Films films = Films(_core, _sayPlay);
  final RecordMode _recordMode = RecordMode();
  late final FileCache cache = FileCache(_core);
  late final Faces faces = Faces(_core);
  late final Library library = Library(_core, films);

  late final RowsAsker _rows = RowsAsker(
    (int first, int count) =>
        _core.showChats(first: first, count: count, place: place),
  );

  void _sayPlay(int chat, PlayTrouble trouble) {
    if (open?.chat == chat) {
      open?.sayPlay(trouble);
    }
  }

  void apply(ChatEvent event) {
    switch (event) {
      case ChatsChanged():
        // Рядки списку, який уже закрили, стали б під чужою назвою.
        if (event.list.place == place) {
          list = event.list;
          picks.renew(list.rows);
          notifyListeners();
        }
      case OneChatEvent(chat: libraryChat):
        library.arrived(event);
      case OneChatEvent():
        switch (event) {
          case MessagesGone():
            once.gone(event.chat, event.ids);
            films.gone(event.chat, event.ids);
            voices.gone(event.chat, event.ids);
            music.gone(event.chat, event.ids);
            _kept.gone(event.chat, event.ids);
          case MessagesChanged():
            _kept.changed(event.chat, event.messages);
            _stopTyping(event);
          case ChatRefused() when business.refused(event):
            // Про бота каже його екран.
            return;
          case ChatRefused(chat: 0):
            // Чат 0 — папки (`TalkClient`).
            _moves = null;
            folderTrouble = event.reason;
            if (_saved case (final FolderBody body, final bool local)) {
              // Складене людиною цінніше за те, що сервер його не взяв.
              _saved = null;
              folder = body;
              folderLocal = local;
            }
            notifyListeners();
          // Відкритий чат скаже це сам.
          case ChatRefused()
              when _acted.contains(event.chat) && event.chat != open?.chat:
            _acted = const <int>{};
            rowTrouble = event.reason;
            notifyListeners();
          case ChatRefused() when event.chat == topics?.chat:
            // Чий це чат, відкрита його тема скаже й сама.
            topics?.refused(event.reason, tells: event.chat != open?.chat);
          default:
        }
        open?.apply(event);
        if (open?.isLeft ?? false) {
          closeChat();
        }
      case TalkChanged():
        _applyTalk(event.news);
      case DutyChanged():
        _applyDuty(event.news);
      case ActChanged():
        acts.apply(event.news);
      case ReachChanged():
        _applyReach(event.news);
      case PanelChanged(news: DragMoved(:final DragStep step)):
        open?.drag(step);
      case PanelChanged():
        library.apply(event.news);
      case SceneChanged():
        if (event.news case final DressChanged dress) {
          open?.wear(dress);
        } else if (!people.apply(event.news)) {
          wardrobe.apply(event.news);
        }
      case SecretReady():
        // Поки сервер відповідав, людина могла піти в інший чат: звідти її не забираємо.
        if (open case final OpenChat from when from.chat == event.from) {
          openChat(
            ChatRow(chat: event.chat, kind: ChatKind.secret, title: from.title),
          );
        }
      case NoteOpened():
        _kept.unroll(event.chat);
        openChat(_rowOf(event.chat));
      case ChatResumed():
        // Людина могла встигнути раніше за ядро.
        if (open == null) {
          openChat(_rowOf(event.chat), topic: event.topic);
        }
      case ChatStood():
        open?.stood(event);
      case ChatForgotten():
        _kept.forget(event.chat, event.topic);
        films.forget(event.chat);
        music.forget(event.chat);
        open?.forgotten(event);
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
      case FaceEvent():
        faces.apply(event);
      case PickEvent():
        if (open case final OpenChat open) {
          open.pick(event);
        } else if (event is FilePicked) {
          _core.unpickFiles();
        }
    }
    // Чату вже немає або вдягнули його інакше: чужого фото тримати нема чого.
    wardrobe.trim();
  }

  void _applyTalk(TalkNews news) {
    switch (news) {
      case TopicsChanged():
        topics?.apply(news);
      case FoldersChanged():
        folders = news;
        if (_saved case (final FolderBody body, _)
            when body.id == 0 &&
                news.folders.any((Folder f) => f.title == body.title)) {
          _saved = null;
        }
        final bool gone =
            place.kind == ChatPlaceKind.folder &&
                !news.folders.any((Folder f) => f.id == place.folder) ||
            place.kind == ChatPlaceKind.archive && news.archived == 0;
        if (gone) {
          show(ChatPlace.all);
        }
        notifyListeners();
      case FolderShown():
        _showFolder(news.folder);
      case PinsChanged() || DraftChanged():
        open?.applyTalk(news);
      case TypingChanged():
        typists.apply(news);
      case NoticeArrived():
        notices.add(news);
        notifyListeners();
      case Found():
        search.apply(news);
        _seeker?.apply(news);
      case ChatPrefsChanged():
        prefs = news.prefs;
        notifyListeners();
    }
  }

  void _applyDuty(DutyNews news) {
    switch (news) {
      case AdsChanged(chat: 0):
        search.advertise(news.ads);
      case BotsChanged():
        business.apply(news);
      case LinkFollowed() || AdReported():
        following.apply(news);
      default:
        open?.applyDuty(news);
    }
  }

  void _applyReach(ReachNews news) {
    switch (news) {
      case BoardChanged() || CommandsChanged() || KeyPressed():
        open?.applyReach(news);
      case InlineFound() || HintsFound():
        if (news is InlineFound) {
          library.learn(<StockDoc>[
            for (final InlineItem item in news.items) ?item.doc,
          ]);
        }
        open?.hinting.apply(news);
        // Кого шукають — питає й пошук.
        search.hinted(news);
      case JoinAsked():
        following.invited(news);
      case SavedChanged():
        hoard?.apply(news);
    }
  }

  void _follow(LinkFollowed link, {required bool starts}) {
    final int from = open?.chat ?? 0;
    goToChat(link.chat, topic: link.topic, at: link.at);
    if (link.topic != 0 && from != link.chat) {
      open?.cameFrom = from;
    }
    if (starts && open?.chat == link.chat) {
      open?.duties.offerStart();
    }
  }

  /// Перейти в чат, про який відомо лише номер: який він насправді, ядро скаже за мить.
  void goToChat(int chat, {String title = '', int topic = 0, int at = 0}) {
    final ChatRow row = list.rows.firstWhere(
      (ChatRow row) => row.chat == chat,
      orElse: () => ChatRow(
        chat: chat,
        kind: chat > 0 ? ChatKind.person : ChatKind.group,
        title: title,
      ),
    );
    openChat(row, topic: topic, at: at);
  }

  void _stopTyping(MessagesChanged event) {
    for (final Message message in event.messages) {
      if (!message.out && message.delivery == Delivery.sent) {
        // У чаті удвох автора можуть і не назвати.
        typists.wrote(event.chat, event.chat > 0 ? 0 : message.authorId);
      }
    }
  }

  void closeNotice(NoticeArrived notice) {
    notices.remove(notice);
    notifyListeners();
  }

  void setPrefs(ChatPrefs prefs) => _core.talk.setChatPrefs(prefs);

  /// Показати інший список. Вибране для пересилання лишається: його й збирають із різних папок.
  void show(ChatPlace place) {
    if (place != this.place && forwarding == null) {
      picks.stop();
    }
    if (place != this.place) {
      this.place = place;
      list = ChatList(place: place);
      _rows.restart();
    }
    closeTopics();
    closeHoard();
    notifyListeners();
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
  void showRows(int first, int count) => _rows.show(first, count);

  /// Рядок списку натиснуто: у групі з темами спершу вибирають тему.
  void tap(ChatRow row) {
    if (picks.isOn) {
      pick(row);
    } else if (row.more.forum) {
      openTopics(row);
    } else {
      openChat(row);
    }
  }

  /// Вибрати чат чи зняти; у секретний чужого не несуть.
  void pick(ChatRow row) {
    if (forwarding == null || row.kind != ChatKind.secret) {
      picks.toggle(row);
    }
  }

  /// Розмови й теги «Збереженого» — замість списку.
  void openHoard(ChatRow row) {
    closeTopics();
    hoard ??= Hoard(_core, row);
    notifyListeners();
  }

  /// Групу з темами [row] показувати одним чатом чи темами. Одразу й показуємо її так.
  void showFlat(ChatRow row, {required bool on}) {
    _core.reach.showFlat(row.chat, on: on);
    if (on) {
      closeTopics();
      openChat(row);
    } else {
      openTopics(row);
    }
  }

  void closeHoard() {
    if (hoard case final Hoard old) {
      hoard = null;
      old.dispose();
      notifyListeners();
    }
  }

  /// Пошук людини чи чату в картці, поруч зі звичайним: у ядра він один на всіх.
  Search? _seeker;

  Search startSeeking() => _seeker = Search(_core);

  void stopSeeking() {
    if (_seeker case final Search old) {
      _seeker = null;
      old.dispose();
      // Картка забрала чергу собі: показане в списку шукаємо знову.
      search.again();
    }
  }

  /// Перейти в чат і поставити [text] у поле. Надсилає вже людина.
  void writeTo(int chat, String text, {String title = ''}) {
    goToChat(chat, title: title);
    if (open case final OpenChat open when open.chat == chat) {
      open.keepDraft(Marked(text));
      open.onFill?.call(text);
    }
  }

  /// Усе, що збережено з одного чату.
  /// [title] — як цей чат названо в списку.
  void openSaved(SavedChat saved, {String? title}) {
    if (hoard case final Hoard hoard) {
      openChat(hoard.row, topic: saved.topic, name: title ?? saved.title);
    }
  }

  void openTopics(ChatRow row) {
    closeHoard();
    if (topics?.chat != row.chat) {
      topics?.dispose();
      topics = Topics(_core, row);
    }
    notifyListeners();
  }

  void closeTopics() {
    if (topics != null) {
      topics?.dispose();
      topics = null;
      notifyListeners();
    }
  }

  /// Відкрити чат, а в групі — тему [topic], біля повідомлення [at]; 0 — з кінця.
  ///
  /// [peeks] — переглянути, не кажучи «прочитано».
  void openChat(
    ChatRow row, {
    int topic = 0,
    String name = '',
    int at = 0,
    bool peeks = false,
  }) {
    if (isAiming) {
      if (row.kind == ChatKind.secret) {
        // У секретний чат чужого не несуть, а сервер сам цього не вміє.
        return;
      }
      _aimed = true;
    }
    looksFor = false;
    final OpenChat? now = open;
    if (now != null && now.chat == row.chat && now.topic == topic) {
      if (at != 0) {
        now.goTo(at);
      }
      if (!peeks) {
        now.stopPeeking();
      }
      notifyListeners();
      return;
    }
    _leave();
    // Просили інше місце — залишене там ні до чого.
    final KeptChat? left = _kept.take(row.chat, topic);
    if (at != 0) {
      left?.pictures.dispose();
    }
    open = OpenChat(
      _core,
      row,
      left: at == 0 ? left : null,
      room: _kept.room,
      once: once,
      voices: voices,
      music: music,
      films: films,
      confirms: () => prefs.confirm,
      recordMode: _recordMode,
      following: following,
      acts: acts,
      peeks: peeks,
      wardrobe: wardrobe,
      topic: topic,
      topicName: name,
      at: at,
    );
    open!.start();
    notifyListeners();
  }

  void openTopic(TopicRow row) {
    if (topics case final Topics topics) {
      openChat(topics.group, topic: row.info.topic, name: row.info.title);
    }
  }

  void openFoundChat(FoundChat found) {
    final ChatRow row = ChatRow(
      chat: found.chat,
      kind: found.kind,
      title: found.title,
    );
    if (picks.isOn) {
      pick(row);
    } else {
      openChat(row);
    }
  }

  void openFound(FoundMessage found) => openChat(
    ChatRow(chat: found.chat, kind: found.kind, title: found.title),
    topic: found.topic,
    at: found.id,
  );

  /// Шукати у відкритому чаті.
  void searchHere() {
    if (open case final OpenChat open) {
      looksFor = true;
      search.within(
        SearchPlace(
          open.chat,
          topic: open.topic,
          title: open.title,
          kind: open.kind,
        ),
      );
      notifyListeners();
    }
  }

  /// Натиснуто хештег: шукаємо його всюди.
  void searchTag(String tag) {
    looksFor = true;
    search.ask(tag);
    notifyListeners();
  }

  /// Збережене з цим тегом.
  void searchSavedTag(SavedTag tag) {
    if (hoard case final Hoard hoard) {
      search
        ..within(
          SearchPlace(
            hoard.row.chat,
            title: hoard.row.title,
            kind: ChatKind.saved,
          ),
        )
        ..withTag(tag);
    }
  }

  void closeSearch() {
    looksFor = false;
    search.close();
    notifyListeners();
  }

  /// Вибрати чат, куди переслати.
  void aim(Forwarding what) {
    open?.picks.stop();
    picks.stop();
    forwarding = what;
    _aimed = false;
    notifyListeners();
  }

  void stopForwarding() {
    forwarding = null;
    _aimed = false;
    picks.stop();
    notifyListeners();
  }

  /// Переслати вибране у відкритий чат.
  void forward(ForwardLook look) {
    final Forwarding? what = forwarding;
    final OpenChat? to = open;
    if (what != null && to != null && _aimed) {
      _core.talk.forward(
        what.ids,
        from: what.from,
        to: to.chat,
        topic: to.topic,
        look: look,
      );
      stopForwarding();
    }
  }

  /// Переслати в кожен із вибраних чатів одним проханням: або в усі, або нікуди.
  void spread(ForwardLook look) {
    final Forwarding? what = forwarding;
    final List<ChatTarget> to = picks.targets;
    if (what == null || to.isEmpty) {
      return;
    }
    _act(<int>[what.from]);
    final bool taken = _core.acts.spread(
      what.ids,
      from: what.from,
      to: <Room>[for (final ChatTarget one in to) Room(one.chat)],
      look: look,
    );
    if (taken) {
      stopForwarding();
    }
  }

  /// Одразу у «Збережене»: який це чат, знає ядро.
  void keep(OpenChat from, List<int> ids) {
    if (_core.talk.forward(ids, from: from.chat, to: 0)) {
      from.tell(ChatNote.kept);
    }
  }

  /// Зробити [act] з кожним із [chats].
  void run(RowAct act, List<ChatTarget> chats) {
    final List<int> ids = _idsOf(chats);
    _act(ids);
    // Чату, який прибирають, на екрані вже не місце: відмовить сервер — скаже список.
    final bool leaves = switch (act) {
      RowAct.delete || RowAct.deleteBoth || RowAct.destroy => true,
      _ => false,
    };
    if (leaves && ids.contains(open?.chat)) {
      closeChat();
    }
    if (act == RowAct.read && ids.contains(open?.chat)) {
      open?.stopPeeking();
    }
    _core.acts.onChats(act, ids);
    picks.stop();
  }

  void mute(List<ChatTarget> chats, {required int until}) {
    _act(_idsOf(chats));
    acts.mute(chats, until: until);
    picks.stop();
  }

  void readAll(ChatPlace place) => _core.acts.readAll(place);

  void pin(List<ChatTarget> chats, {required bool on}) {
    _act(_idsOf(chats));
    // У загальному списку архів — окремий, зі своїми закріпленими.
    for (final bool archived in const <bool>[false, true]) {
      final List<int> ids = _idsOf(
        chats.where((ChatTarget one) => one.archived == archived),
      );
      if (ids.isNotEmpty) {
        _core.acts.pin(_pinsOf(archived: archived), ids, on: on);
      }
    }
    picks.stop();
  }

  ChatPlace _pinsOf({required bool archived}) => place == ChatPlace.all
      ? (archived ? ChatPlace.archive : ChatPlace.main)
      : place;

  /// Закріплені того самого списку, що й [row], згори вниз. Стоять вони першими, тож видно їх
  /// усі, доки вікно починається з них.
  List<ChatRow> pinsWith(ChatRow row) => <ChatRow>[
    for (final ChatRow one in list.rows)
      if (one.pinned && one.archived == row.archived) one,
  ];

  /// Чи можна переставити закріплений чат: коли видно весь їхній ряд.
  bool canOrder(ChatRow row) {
    if (!row.pinned || pinsWith(row).length < 2) {
      return false;
    }
    final int first = list.rows.indexWhere(
      (ChatRow one) => one.pinned && one.archived == row.archived,
    );
    return list.first + first == 0 ||
        first > 0 && list.rows[first - 1].archived != row.archived;
  }

  /// Поставити закріплений [row] на місце [to].
  void movePin(ChatRow row, ChatRow to) {
    final List<int> ids = <int>[
      for (final ChatRow one in pinsWith(row)) one.chat,
    ];
    final int from = ids.indexOf(row.chat);
    final int at = ids.indexOf(to.chat);
    if (from < 0 || at < 0 || from == at) {
      return;
    }
    ids
      ..removeAt(from)
      ..insert(at, row.chat);
    _act(ids);
    _core.talk.orderPinnedChats(_pinsOf(archived: row.archived), ids);
  }

  static List<int> _idsOf(Iterable<ChatTarget> chats) => <int>[
    for (final ChatTarget one in chats) one.chat,
  ];

  void _act(List<int> chats) {
    _acted = chats.toSet();
    forgetTrouble();
  }

  void forgetTrouble() {
    folderTrouble = null;
    rowTrouble = null;
    notifyListeners();
  }

  bool _disposed = false;

  /// Почати змінювати папку; 0 — нову, і [local] — лише на цьому пристрої.
  void editFolder(int id, {bool local = false}) {
    folderTrouble = null;
    folder = null;
    folderLocal = local || id < 0;
    _saved = null;
    if (id == 0) {
      folder = const FolderBody();
    } else {
      _core.talk.showFolder(id);
    }
    notifyListeners();
  }

  void closeFolder() {
    // Сторінка папок просить це наприкінці кадру, а блокування прибирає її разом із чатами.
    if (_disposed || (folder == null && folderTrouble == null)) {
      return;
    }
    folder = null;
    folderTrouble = null;
    notifyListeners();
  }

  /// `false` — назва задовга чи чатів забагато.
  bool saveFolder(FolderBody folder, {bool local = false}) {
    folderTrouble = null;
    final bool taken = _core.talk.saveFolder(folder, local: local);
    _saved = taken ? (folder, local) : null;
    return taken;
  }

  void deleteFolder(int id) {
    _saved = null;
    _core.talk.deleteFolder(id);
  }

  void orderFolders(List<int> ids) {
    _saved = null;
    _core.talk.orderFolders(ids);
  }

  /// Поставити папку [from] на місце [to]; «усі чати» теж рухаються.
  void moveFolder(ChatPlace from, ChatPlace to) {
    final List<int> ids = <int>[
      for (final Folder folder in folders.folders) folder.id,
    ];
    // «Усі чати» мають номер 0, як і поле папки в місця, яке нею не є.
    final int at = ids.indexOf(to.folder);
    if (at >= 0 && ids.remove(from.folder)) {
      orderFolders(ids..insert(at, from.folder));
    }
  }

  /// Чи можна покласти чат у [place]: в архів або в папку, склад якої наш.
  bool canPut(ChatRow row, ChatPlace place) => switch (place.kind) {
    ChatPlaceKind.archive => !row.archived,
    ChatPlaceKind.folder =>
      place != this.place && (row.kind != ChatKind.secret || place.folder < 0),
    _ => row.archived,
  };

  void put(ChatRow row, ChatPlace place) {
    if (place.kind == ChatPlaceKind.folder) {
      moveToFolder(row, place.folder, add: true);
    } else {
      run(
        place.kind == ChatPlaceKind.archive ? RowAct.archive : RowAct.unarchive,
        <ChatTarget>[ChatTarget.row(row)],
      );
    }
  }

  /// Додати чат у папку чи прибрати з неї: склад папки каже ядро.
  void moveToFolder(ChatRow row, int folder, {required bool add}) {
    _saved = null;
    _moves = (chat: row.chat, title: row.title, folder: folder, add: add);
    folderTrouble = null;
    _core.talk.showFolder(folder);
  }

  void _showFolder(FolderBody body) {
    final ({int chat, String title, int folder, bool add})? moves = _moves;
    if (moves == null || moves.folder != body.id) {
      folder = body;
      folderLocal = body.id < 0;
      notifyListeners();
      return;
    }
    _moves = null;
    if (moves.add &&
        body.chats.any((FolderChat c) => c.chat == moves.chat && c.how >= 0)) {
      // Уже там, і може бути закріпленим: записаний наново, він втратив би місце.
      return;
    }
    _core.talk.saveFolder(
      FolderBody(
        id: body.id,
        title: body.title,
        emoticon: body.emoticon,
        rules: body.rules,
        shared: body.shared,
        chats: <FolderChat>[
          for (final FolderChat chat in body.chats)
            if (chat.chat != moves.chat) chat,
          // Прибраний прямо — вилучений: інакше правило папки вернуло б його.
          FolderChat(moves.chat, how: moves.add ? 0 : -1, title: moves.title),
        ],
      ),
    );
  }

  /// Голосове грає далі: спинити його можна рядком над чатами (`VoiceBar`).
  void _leave() {
    once.close();
    films.leave(keepsSmall: true);
    // Від секретного чату на екрані не лишається нічого, а чуже маленьке грає далі.
    if (open case OpenChat(kind: ChatKind.secret, :final int chat)) {
      films.forget(chat);
      music.forget(chat);
    }
    if (open case final OpenChat open) {
      voices.leave(open.chat, open.title);
      if (open.leave() case final KeptChat left) {
        _kept.keep(left);
      }
    }
  }

  /// Маленьке відео — знову на все вікно, у своєму чаті.
  void enlargeFilm() {
    final Film? film = films.small;
    final Message? message = film?.source;
    if (film == null || message == null) {
      return;
    }
    if (open?.chat != film.chat) {
      goToChat(film.chat, at: film.id);
    }
    films.enlarge(film);
    open?.view(message);
  }

  void closeChat() {
    _leave();
    open = null;
    _core.closeChat();
    notifyListeners();
  }

  /// Автозавантаження ввімкнули: те, що чекало на натиск, забирається саме.
  void loadAgain() {
    films.loadAgain();
    faces.loadAgain();
    library.loadAgain();
    open?.loadAgain();
  }

  /// Кольори теми [colors] у темі [coat] й на шпалерах [wall]; читність — справа ядра.
  List<int> dressColors(List<int> colors, {Coat? coat, Wall? wall}) =>
      _core.scene.dressColors(colors, paint: coat, wall: wall);

  /// Закріплені тепер стоять так; згоден сервер чи ні, покаже список. `false` — ядру не до цього.
  bool orderPins(List<int> chats) {
    // Під «усіма» стоїть і архів, а в нього закріплені свої.
    final bool archived = list.rows.any(
      (ChatRow row) => row.archived && chats.contains(row.chat),
    );
    return _core.talk.orderPinnedChats(_pinsOf(archived: archived), chats);
  }

  /// Яке фото в чату [chat], якщо він десь на очах; 0 — невідомо.
  int photoOf(int chat) {
    if (open case final OpenChat open when open.chat == chat) {
      return open.photo;
    }
    return list.rows
            .where((ChatRow row) => row.chat == chat)
            .firstOrNull
            ?.more
            .photo ??
        faces.lastOf(chat);
  }

  @override
  void dispose() {
    _disposed = true;
    _rows.dispose();
    topics?.dispose();
    hoard?.dispose();
    _seeker?.dispose();
    search.dispose();
    typists.dispose();
    people.dispose();
    wardrobe.dispose();
    business.dispose();
    following.dispose();
    once.dispose();
    films.dispose();
    voices.dispose();
    music.dispose();
    cache.dispose();
    faces.dispose();
    acts.dispose();
    picks.dispose();
    library.dispose();
    open?.dispose();
    _kept.dispose();
    super.dispose();
  }
}

/// Звістка в чаті, на яку нема чого відповідати.
enum ChatNote {
  /// Повідомлення пішло у «Збережене».
  kept,
  linkCopied,

  /// Посилання сервер не дав.
  linkFailed,

  /// Переходити нема куди.
  nothingThere,
  pictureCopied,

  /// Картинку скопіювати не вийшло.
  pictureFailed,
  textCopied,

  /// Бот на кнопку не відповів.
  botSilent,
}

/// Відкритий чат: шапка, вікно історії й те, що ядру кажуть не щоразу, а з паузами.
class OpenChat extends ChangeNotifier {
  /// [left] — те, з чим його закрили минулого разу: показуємо це, доки ядро не скаже, що тепер.
  OpenChat(
    this._core,
    this._row, {
    required PictureRoom room,
    KeptChat? left,
    required this.once,
    required this.voices,
    required this.music,
    required this.films,
    required this.confirms,
    required this.following,
    required this.acts,
    this.peeks = false,
    RecordMode? recordMode,
    required this.wardrobe,
    this.topic = 0,
    this._topicName = '',
    int at = 0,
  }) : recordMode = recordMode ?? RecordMode(),
       window = left?.window ?? ChatWindow(),
       pictures = left?.pictures ?? _picturesOf(_core, _row.chat, room),
       info = left?.info,
       pins = left?.pins,
       pinAt = left?.pinAt ?? 0,
       pinsClosed = left?.pinsClosed ?? false,
       draft = left?.draft,
       dress = left?.dress,
       _isDraftStored = left?.draft?.text.isNotEmpty ?? false,
       _spot = left?.spot,
       _at = switch (left?.spot) {
         // Залишений на кінці відкривається, як завжди: з першого непрочитаного.
         ChatSpot(follows: false, :final int middle) when middle > 0 => middle,
         _ => at,
       } {
    if (left != null) {
      window.held = true;
      pictures.enter();
      duties.card = left.card;
      reach
        ..board = left.board
        ..commands = left.commands;
    }
    duties.addListener(notifyListeners);
    reach.addListener(notifyListeners);
    picks.addListener(() {
      // Позначки вибору звужують повідомлення: читане мусить лишитись на місці.
      beforeChange?.call();
      notifyListeners();
    });
    pictures.onBare = () => _showAgain?.call();
  }

  /// Без посилання на сам чат: картинки переживають його.
  static Pictures _picturesOf(CoreClient core, int chat, PictureRoom room) =>
      Pictures(
        (
          int id, {
          required bool full,
          required int side,
          required PictureNeed need,
        }) => core.showPicture(chat, id, full: full, side: side, need: need),
        room: room,
      );

  /// Довша сторона кружечка в чаті й відео на все вікно.
  static const double roundSide = 240;
  static const double _filmSide = 1280;

  static const Duration _readPause = Duration(milliseconds: 300);
  static const Duration _typingPause = Duration(seconds: 5);

  /// Скільки список має простояти, щоб місце на ньому стало тим, де людина спинилась.
  static const Duration _placePause = Duration(milliseconds: 400);

  /// Через скільки після відмови просити історію знову, якщо сервер не назвав більшого.
  static const Duration _askPause = Duration(seconds: 3);

  /// Скільки чекати після останньої літери, перш ніж зберегти чернетку.
  static const Duration _draftPause = Duration(milliseconds: 700);

  /// Скільки видно звістку, на яку нема чого відповідати.
  static const Duration _savedTime = Duration(seconds: 4);

  final CoreClient _core;

  /// Рядок, з якого чат відкрили: доки шапки немає, назва звідси.
  final ChatRow _row;

  /// Тема групи; 0 — розмова без тем.
  int topic;

  /// Назва теми, доки шапки немає.
  final String _topicName;
  final ChatWindow window;
  final OnceShow once;
  final VoiceShow voices;
  final MusicShow music;
  final Films films;

  /// Чи перепитувати перед надсиланням.
  final bool Function() confirms;
  final RecordMode recordMode;
  late final Recorder recorder = Recorder(
    _core,
    sayPlay,
    onTurn: notifyListeners,
  );
  late final Stickers stickers = Stickers(_core, chat);
  final Following following;
  final Acts acts;

  /// Виділене мишею в тексті повідомлення.
  final TextPick texts = TextPick();

  /// Вибрані повідомлення.
  final MessagePicks picks = MessagePicks();

  /// Чат переглядають: «прочитано» й «побачено» не кажемо, доки людина не попросить чи не напише.
  bool peeks;
  late final Duties duties = Duties(_core.duty, chat);

  /// Клавіатура й кнопки ботів.
  late final Reaching reach = Reaching(_core.reach, following, chat);

  /// Підказки під час набору й знайдене inline-ботом: слухає лише панель над полем.
  late final Hinting hinting = Hinting(
    _core.reach,
    () => room,
    () => reach.allCommands,
  );
  final Pictures pictures;
  late final Attachment attachment = Attachment(_core);
  ChatInfo? info;

  /// Остання відмова, доки її не закрили.
  ChatRefused? refusal;

  /// Чому з файлом не вийшло, доки цього не закрили.
  FileTrouble? trouble;

  /// Чому не вийшло послухати чи записати, доки цього не закрили.
  PlayTrouble? playTrouble;

  /// На що відповідає те, що зараз пишуть; `null` — ні на що або повідомлення у вікні ще немає.
  Message? get reply => _reply;
  Message? _reply;

  /// Те саме для ядра, разом із фрагментом.
  ReplySpot get replySpot => _replySpot;
  ReplySpot _replySpot = ReplySpot.none;

  /// Відповісти на [message], а з [spot] — на його фрагмент. Саме [spot] — відповідь із чернетки,
  /// самого повідомлення якої у вікні немає.
  void answer(Message? message, {ReplySpot? spot}) {
    _reply = message;
    _replySpot =
        spot ?? (message == null ? ReplySpot.none : ReplySpot(message.id));
  }

  /// Слова фрагмента, на який відповідають; `null` — на все повідомлення.
  String? get replyQuote {
    final String? text = _reply?.text;
    final int end = _replySpot.start + _replySpot.len;
    if (text == null || _replySpot.len == 0 || end > text.length) {
      return null;
    }
    // Сховане спойлером над полем не відкрити: воно лишається схованим.
    return covered(
      text.substring(_replySpot.start, end),
      shifted(_reply!.more.marks, -_replySpot.start).toList(),
    );
  }

  /// Чи можна звідси копіювати, а отже й виділяти. Без шапки ще не знаємо.
  bool canCopy(Message message) =>
      !message.protected &&
      !(info?.protected ?? true) &&
      message.content != Content.oneTime;

  bool _isClosed = false;

  /// Файл щойно збережено.
  bool saved = false;

  /// Звістка, на яку нема чого відповідати.
  ChatNote? note;

  void tell(ChatNote note) {
    forgetRefusal();
    this.note = note;
    _savedTimer = Timer(_savedTime, forgetRefusal);
    notifyListeners();
  }

  /// Слова бота у відповідь на кнопку: їх сказав він, а не ми.
  String? words;

  void tellWords(String text) {
    forgetRefusal();
    words = text;
    _savedTimer = Timer(
      _savedTime + Duration(milliseconds: _letterTime * text.length),
      forgetRefusal,
    );
    notifyListeners();
  }

  /// Скільки ще читати за кожну літеру слів бота, мілісекунд.
  static const int _letterTime = 40;

  /// Скопіювати слова, які дав бот.
  void Function(String text)? onCopy;

  /// Поставити слова в поле: бота кличуть знову, вже з ними.
  void Function(String text)? onFill;

  /// Натиснуто хештег: шукати його.
  void Function(String tag)? onTag;

  /// Натиснуто команду бота: надіслати її.
  void Function(String command)? onCommand;

  /// Чи веде кудись мітка цього виду. Хештег шукає сервер, а слів секретного чату він чути не
  /// повинен (`AUDIT.md` S223).
  bool follows(MarkKind kind) =>
      this.kind != ChatKind.secret ||
      (kind != MarkKind.hashtag && kind != MarkKind.cashtag);

  /// Натиснуто мітку [at] повідомлення [id]; [words] — її слова. Куди веде посилання, знає ядро.
  void tapMark(int id, int at, MarkKind kind, String words) {
    if (!follows(kind)) {
      return;
    }
    switch (kind) {
      case MarkKind.hashtag || MarkKind.cashtag:
        onTag?.call(words);
      case MarkKind.command:
        if (canWrite) {
          onCommand?.call(words);
        }
      case MarkKind.phone:
        openSheet(PhoneSheet(id, at, words));
      case MarkKind.email || MarkKind.card:
        if (window[id] case final Message message when canCopy(message)) {
          onCopy?.call(words);
          tell(ChatNote.textCopied);
        }
      case MarkKind.link || MarkKind.url || MarkKind.mention || MarkKind.person:
        following.openMark(chat, id, at);
      case MarkKind.bold ||
          MarkKind.italic ||
          MarkKind.underline ||
          MarkKind.strike ||
          MarkKind.spoiler ||
          MarkKind.code ||
          MarkKind.pre ||
          MarkKind.quote ||
          MarkKind.foldedQuote ||
          MarkKind.emoji:
        break;
    }
  }

  void applyReach(ReachNews news) {
    switch (news) {
      case BoardChanged() when news.chat != chat || _isOther(news.topic):
      case CommandsChanged() when news.chat != chat:
      case KeyPressed() when news.chat != chat:
        return;
      default:
    }
    final int asked = reach.board?.id ?? 0;
    reach.apply(news);
    if (news is KeyPressed) {
      _pressed(news);
    } else if (news is BoardChanged &&
        news.reply &&
        !news.used &&
        news.id != asked &&
        _replySpot.isNone) {
      // Бот чекає відповіді саме на це повідомлення.
      answer(window[news.id], spot: ReplySpot(news.id));
      notifyListeners();
    }
  }

  void _pressed(KeyPressed news) {
    // Поки бот думав, людина могла взятись за інше: її картки не закриваємо.
    final bool busy = duties.sheet != null;
    switch (news.step) {
      case PressStep.done:
        break;
      case PressStep.toast:
        tellWords(news.text);
      case PressStep.failed:
        tell(ChatNote.botSilent);
      case PressStep.copy:
        onCopy?.call(news.text);
        tell(ChatNote.textCopied);
      case PressStep.alert:
        busy ? tellWords(news.text) : openSheet(PressSheet(news));
      case PressStep.fill when !news.choose:
        onFill?.call(news.text);
      case PressStep.poll:
        if (!busy) {
          openSheet(PollSheet(quiz: news.quiz));
        }
      case PressStep.later ||
          PressStep.fill ||
          PressStep.askPhone ||
          PressStep.askPlace ||
          PressStep.askLogin ||
          PressStep.askPeer:
        if (!busy) {
          openSheet(PressSheet(news));
        }
    }
  }

  /// Надіслати місце; відповідь — [Duties.posted].
  int sendSpot(Spot spot) {
    _beforeSend();
    final int number = Duties.nextNumber();
    _core.reach.sendSpot(number, room, spot, reply: replySpot);
    takeReply();
    return number;
  }

  /// Надіслати команду боту, не чіпаючи набраного в полі. `false` — задовга.
  bool sendCommand(String command) {
    final Draft? typed = typedDraft;
    _beforeSend();
    final bool taken = _core.sendText(chat, _named(command), topic: topic);
    if (taken) {
      // Чернетку ядро забуло разом із надісланим, а в полі вона ще стоїть.
      _draftSent();
      if (typed != null && typed.text.isNotEmpty) {
        keepDraft(
          Marked(typed.text, typed.marks),
          reply: typed.reply,
          waits: attachment.file != null,
        );
      }
    }
    return taken;
  }

  /// У групі команду без імені почули б усі боти нараз.
  String _named(String command) {
    if (kind != ChatKind.group || command.contains('@')) {
      return command;
    }
    final BotCommand? known = reach.allCommands
        .where((BotCommand one) => '/${one.command}' == command)
        .firstOrNull;
    return known == null || known.bot.isEmpty
        ? command
        : '$command@${known.bot}';
  }

  /// Надіслати контакт [user]; 0 — свій.
  int sendContact(int user) {
    _beforeSend();
    final int number = Duties.nextNumber();
    _core.reach.sendContact(number, room, user, reply: replySpot);
    takeReply();
    return number;
  }

  /// Надіслати котресь зі знайденого ботом: набране було запитом до нього, а не повідомленням.
  void pickInline(int index, {bool quiet = false}) {
    _beforeSend();
    hinting.pick(index, reply: replySpot, quiet: quiet);
    _draftSent();
    answer(null);
    notifyListeners();
  }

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

  /// У панелі взяли емодзі: його місце — в полі. Друге — номер власного, 0 — звичайне.
  void Function(String text, int custom)? onEmoji;

  /// У панелі взяли стікер, GIF чи власне емодзі цілим повідомленням.
  void Function(int doc, {bool quiet})? onPost;

  /// Панель емодзі, стікерів і GIF відкрито.
  bool stock = false;

  void toggleStock() {
    stock = !stock;
    notifyListeners();
  }

  /// Закріплені повідомлення розмови.
  PinsChanged? pins;

  /// Котре із закріплених стоїть у смузі: натиск веде до нього й бере наступне.
  int pinAt;

  /// Смугу закріплених закрито, доки не закріплять щось нове.
  bool pinsClosed;

  /// Чернетка, якою її знає ядро; `null` — ще не сказало.
  Draft? draft;

  /// Вигляд чату; `null` — ядро ще не сказало.
  DressChanged? dress;

  /// Звідки брати фото шпалер і що вибирати.
  final Wardrobe wardrobe;

  /// Просить тему; порожній [emoji] — без неї. Що вийшло, покаже [dress].
  void wearTheme(String emoji) => _core.scene.wearTheme(chat, emoji);

  /// Просить шпалери; 0 — без них.
  void hangWall(int wall, {required bool both}) =>
      _core.scene.hangWall(chat, wall, both: both);

  void wear(DressChanged dress) {
    if (dress.chat == chat) {
      wardrobe.forgetAsked(dress.wall?.id);
      this.dress = dress;
      notifyListeners();
    }
  }

  /// Останнє прочитане, коли чат відкрили чи відвернулись від нього: під ним — риска «непрочитані».
  /// Стоїть, доки з чату не підуть чи не напишуть своє.
  int? _line;
  bool _isLineDrawn = false;

  /// Чи людина зараз бачить чат: каже список.
  bool isWatched = true;

  /// Котре у вікні перше непрочитане; −1 — риски немає.
  int get unreadIndex {
    final int? line = _line;
    if (line == null) {
      return -1;
    }
    final int index = window.messages.indexWhere(
      (Message message) => message.id > line && !message.out,
    );
    // Історії над ним ще немає: чи воно справді перше, невідомо.
    return index == 0 && !window.start ? -1 : index;
  }

  void _drawLine() {
    final ChatInfo? info = this.info;
    if (!_isLineDrawn && info != null && _isKnown && !window.isBlank) {
      _isLineDrawn = true;
      _line = info.unread > 0 ? info.readIn : null;
    }
  }

  /// Нове прийшло, поки людина дивилась не сюди.
  void _drawLineAt(List<Message> fresh) {
    if (isWatched || !window.end || window.held) {
      return;
    }
    bool isTheirs(Message message) => message.id > 0 && !message.out;
    final int last =
        window.messages.reversed.where(isTheirs).firstOrNull?.id ?? 0;
    final bool isNew = fresh.any(
      (Message message) => isTheirs(message) && message.id > last,
    );
    // Непрочитане вище — отже, й риска вже вище.
    if (isNew && last != 0 && last <= math.max(_seen, info?.readIn ?? 0)) {
      _line = last;
    }
  }

  /// Згадки й реакції, про які ядру вже сказано, що людина їх бачила.
  final Set<int> _stirsSeen = <int>{};

  /// Під час перегляду без прочитання «баченого» немає: скажемо, коли він скінчиться.
  void sawStir(int id) {
    if (!peeks && _stirsSeen.add(id)) {
      _core.scene.sawStir(chat, id);
    }
  }

  /// Відкласти набране до дати; `null` — доки людина не з'явиться в мережі.
  void Function(int? date)? onDelay;

  /// Чернетка прийшла: її місце в полі, коли людина ще нічого не набрала.
  void Function(Draft draft)? onDraft;

  /// Перейти до повідомлення: де воно й чи є у вікні, знає список.
  void Function(int id)? onGoTo;

  /// Де зараз список; `null` — його ще не розкладено. Опорою стає перше видиме.
  ChatSpot? Function()? whereNow;

  /// Де список стояв, коли чат закрили.
  ChatSpot? _spot;

  /// Місце — один раз: далі список знає його сам.
  ChatSpot? takeSpot() {
    final ChatSpot? spot = _spot;
    _spot = null;
    return spot;
  }

  /// Тема, з якою розмову востаннє просили в ядра: під нею воно її й знає.
  late int _asked = topic;

  /// Де чат стояв до блокування чи того, як його забули. Діє для першої непорожньої історії.
  ChatStood? _stood;

  /// Де список зараз: перше видиме повідомлення (0 — на кінці) і наскільки верх екрана нижчий за
  /// його верх. `null` — невідомо.
  ({int id, int shift})? Function()? placeNow;

  /// Ядро сказало «забудь», поки показано залишене: удруге цього чату не лишаємо.
  bool _isForgotten = false;

  /// Місце, яке ядро вже знає.
  ({int id, int shift})? _told;
  Timer? _placeTimer;

  /// Просили інше місце, доки показано залишене: відповідь — уже про нього.
  bool _jumps = false;

  /// Про місце, куди людина прогорнула за час відповіді, вже перепитали.
  bool _askedAgain = false;

  /// Чату вже немає: ні вантажити, ні залишати нема чого.
  bool isGone = false;

  /// Відколи просили відкрити чат, ядро вже сказало його шапку.
  bool _isKnown = false;

  /// Картинки забрали: далі вони не наші.
  bool _handedOver = false;

  /// Видалене звідси, про що ядро ще не відповіло.
  final Set<int> _deleting = <int>{};

  /// Остання чернетка, яку сказало ядро, — не порожня.
  bool _isDraftStored;

  /// Набране, якого ядро ще не знає.
  (Marked, ReplySpot)? _unsaved;
  Timer? _draftTimer;

  /// Екран ставить тут опору на те, що читають, поки повідомлення ще на старих місцях.
  VoidCallback? beforeChange;

  /// Те саме перед самим зникненням: далі показати, як воно зникає, вже нема з чого.
  void Function(List<int> ids)? beforeGone;

  /// Зміни, на які ядро ще не відповіло: відмовить — набране вернеться людині.
  final Map<int, (Message, Marked)> _edits = <int, (Message, Marked)>{};

  /// Куди просили перейти, доки історії звідти немає.
  int _at;
  int _read = 0;
  int _seen = 0;
  Timer? _readTimer;
  Timer? _typingTimer;
  Timer? _askTimer;
  Timer? _savedTimer;

  int get chat => _row.chat;
  ChatKind get kind => info?.kind ?? _row.kind;
  String get title => info?.title ?? _row.title;

  /// Номер фото; 0 — немає.
  int get photo => info?.more.photo ?? _row.more.photo;

  /// Назва відкритої теми; порожня — розмова без тем.
  String get topicTitle => switch (info?.more.topic?.title) {
    final String title when title.isNotEmpty => title,
    _ => _topicName,
  };

  /// Чат, з допису якого прийшли сюди; 0 — нізвідки.
  int cameFrom = 0;

  /// Це коментарі до допису, а не тема: група тем не має.
  bool get hasComments =>
      topic != 0 &&
      kind == ChatKind.group &&
      !(info?.more.forum ?? true) &&
      !(info?.more.flat ?? false);
  SecretInfo? get secret => info?.secret;
  bool get canWrite =>
      (info?.canWrite ?? false) &&
      (secret == null || secret!.stage == SecretStage.open);

  /// Ключ шифрування розгорнуто на все вікно.
  bool get showsKey => _showsKey && (secret?.hasPrint ?? false);

  /// Поверх чату — шар на все вікно.
  bool get isCovered =>
      viewed != null ||
      once.isOpen ||
      showsKey ||
      duties.sheet != null ||
      attachment.editing != null ||
      acts.isOpen;

  /// Над чатом — повідомлення у фокусі: усе під ним розмито, і нового там не прочитати.
  bool get isHazed => duties.sheet is LiftSheet;

  Room get room => Room(chat, topic: topic);

  void start() => _openCore(_at);

  /// Далі — як завжди: показане прочитано. Ядро теж має відкрити чат по-справжньому, тож усе
  /// приходить ще раз, а читане лишається на місці, як і в чаті, до якого вернулись.
  void stopPeeking() {
    if (!peeks) {
      return;
    }
    peeks = false;
    if (!window.isBlank) {
      final bool follows = whereNow?.call()?.follows ?? true;
      _at = follows ? 0 : math.max(0, window.pivot);
      window.held = true;
    }
    _openCore(_at);
    _tellLate();
    notifyListeners();
  }

  /// Показане під час перегляду: ядро чат уже відкрило по-справжньому, тож тепер воно прочитане.
  void _tellLate() {
    _readTimer?.cancel();
    _tellRead();
  }

  void _openCore(int at) {
    _isKnown = false;
    if (_asked != topic) {
      _asked = topic;
      _told = null;
    }
    if (peeks) {
      _core.acts.peek(room, at: at);
    } else if (topic == 0) {
      _core.openChat(chat, at: at);
    } else {
      _core.talk.openTopic(chat, topic, at: at);
    }
  }

  /// Ядро пам'ятає, де чат стояв: історія прийде звідти, і перепитувати треба теж про це місце.
  void stood(ChatStood place) {
    if (place.chat == chat && place.topic == _asked && !_jumps) {
      _stood = place;
      _at = place.id;
    }
  }

  /// Показане ще з минулого разу, а ядро за ним уже не стежить. Лишається воно тільки до відповіді:
  /// підуть звідси раніше — ядро прохання відкрити може й не побачити.
  void forgotten(ChatForgotten news) {
    if (news.chat == chat && window.held) {
      _isForgotten = true;
    }
  }

  /// Історія прийшла: список стане туди, де стояв. Самого повідомлення вже немає — на наступне.
  void _comeBack() {
    final ChatStood? place = _stood;
    if (place == null || window.isBlank) {
      return;
    }
    _stood = null;
    if (window.at == place.id && window.pivot == place.id) {
      _spot = ChatSpot(
        pixels: place.shift.toDouble(),
        follows: false,
        middle: place.id,
      );
    }
  }

  /// Список рушив: ядру скажемо, коли він спиниться.
  void moved() {
    _placeTimer?.cancel();
    _placeTimer = Timer(_placePause, _tellPlace);
  }

  void _tellPlace() {
    _placeTimer?.cancel();
    final ({int id, int shift})? place = placeNow?.call();
    if (place != null && place != _told) {
      _told = place;
      _core.standAt(chat, topic: _asked, id: place.id, shift: place.shift);
    }
  }

  /// Чи подія про іншу тему цієї самої групи: попередня ще може договорювати.
  bool _isOther(int other) => topic != 0 && other != 0 && other != topic;

  void applyTalk(TalkNews news) {
    switch (news) {
      case PinsChanged() when news.chat == chat && !_isOther(news.topic):
        if (news.messages.firstOrNull?.id != pins?.messages.firstOrNull?.id) {
          pinsClosed = false;
          pinAt = 0;
        }
        pins = news;
        if (pinAt >= news.messages.length) {
          pinAt = 0;
        }
        notifyListeners();
      case DraftChanged(draft: final Draft draft)
          when draft.chat == chat && !_isOther(draft.topic):
        final bool erased = draft.text.isEmpty && !_isDraftStored;
        _isDraftStored = draft.text.isNotEmpty;
        if (erased) {
          // Ядро каже це щоразу, як відкриває чат. Стирати нема чого, а в полі може стояти те, чого
          // воно й не має: відповідь без тексту чи задовге.
          return;
        }
        this.draft = draft;
        if (_unsaved == null) {
          onDraft?.call(draft);
        }
      default:
    }
  }

  void applyDuty(DutyNews news) {
    if (news is AdsChanged) {
      // Реклама стає рядком історії: читане вона зсунула б.
      beforeChange?.call();
    }
    duties.apply(news);
  }

  /// Перейти до згадки, реакції чи на початок: де це, знає ядро.
  void seek(SeekTo to) {
    forgetRefusal();
    acts.seek(room, to);
  }

  void found(PlaceFound place) {
    if (place.room.chat != chat || _isOther(place.room.topic)) {
      return;
    }
    if (place.id == 0) {
      tell(ChatNote.nothingThere);
    } else {
      goTo(place.id);
    }
  }

  /// Велика картинка [message] — у буфер: [copy] кладе її туди з позначкою для менеджерів.
  void copyPicture(
    Message message,
    Future<void> Function(ui.Image image) copy,
  ) {
    forgetRefusal();
    pictures.take(message.id, (ui.Image? image) async {
      if (image != null) {
        await copy(image);
        image.dispose();
      }
      // Поки картинка йшла в буфер, чат могли й закрити.
      if (!_isClosed) {
        tell(image == null ? ChatNote.pictureFailed : ChatNote.pictureCopied);
      }
    });
  }

  /// Посилання на повідомлення прийшло: копіює його екран.
  void Function(String url)? onLink;

  /// Перейти до людини чи чату.
  void Function(int chat, String title)? onChat;

  void linked(LinkFound link) {
    if (link.chat != chat) {
      return;
    }
    if (link.url.isEmpty) {
      // Сервер не дав: те, що вже в буфері, лишається.
      tell(ChatNote.linkFailed);
      return;
    }
    onLink?.call(link.url);
    tell(ChatNote.linkCopied);
  }

  /// Розгорнути щось поверх чату; відмова на попереднє там була б чужою.
  void openSheet(ChatSheet sheet) {
    forgetRefusal();
    duties.open(sheet);
  }

  /// Що мусить стояти в полі щойно показаного чату: чернетку ядро каже раніше, ніж поле з'явиться.
  Draft? get typedDraft => switch (_unsaved) {
    (final Marked text, final ReplySpot reply) => _draftOf(text, reply),
    null => draft,
  };

  Draft _draftOf(Marked text, ReplySpot reply) => Draft(
    chat: chat,
    topic: topic,
    reply: text.isEmpty ? ReplySpot.none : reply,
    text: text.text,
    marks: text.marks,
  );

  /// Набране змінилось: [text] з відповіддю на [reply]. Одразу не кажемо — людина ще пише. З
  /// [waits] не кажемо, й доки чат відкрито: набране ще може стати підписом одноразового.
  void keepDraft(
    Marked text, {
    ReplySpot reply = ReplySpot.none,
    bool waits = false,
  }) {
    final Draft? known = draft;
    _draftTimer?.cancel();
    final bool same =
        text.text == (known?.text ?? '') &&
        // Відповідь без тексту — ще не чернетка.
        (text.isEmpty || reply == (known?.reply ?? ReplySpot.none)) &&
        sameMarks(text.marks, known?.marks ?? const <Mark>[]);
    if (same) {
      _unsaved = null;
      return;
    }
    _unsaved = (text, reply);
    if (!waits) {
      _draftTimer = Timer(_draftPause, _tellDraft);
    }
  }

  void _tellDraft() {
    if (_unsaved case (final Marked text, final ReplySpot reply)) {
      _unsaved = null;
      final Draft next = _draftOf(text, reply);
      draft = next;
      // Задовгу чернетку ядро не візьме, а в полі вона лишається.
      _core.talk.saveDraft(next);
    }
  }

  /// Набране пішло повідомленням: чернетку прибирає ядро.
  void _draftSent() {
    _draftTimer?.cancel();
    _unsaved = null;
    _isDraftStored = false;
    draft = Draft(chat: chat, topic: topic);
  }

  /// До повідомлення [id], де б воно не було.
  void goTo(int id) {
    final void Function(int id)? go = onGoTo;
    if (go == null || window.isBlank) {
      openAt(id);
    } else {
      go(id);
    }
  }

  /// Натиснуто смугу закріпленого: до нього, а в смузі — старіше.
  void nextPin() {
    final List<Message> all = pins?.messages ?? const <Message>[];
    if (all.isNotEmpty) {
      final int id = all[pinAt].id;
      pinAt = (pinAt + 1) % all.length;
      goTo(id);
      notifyListeners();
    }
  }

  void closePins() {
    pinsClosed = true;
    notifyListeners();
  }

  void pinMessage(int id, {required bool loud, required bool both}) {
    forgetRefusal();
    _core.talk.pinMessage(chat, id, loud: loud, both: both);
  }

  void unpinMessage(int id) {
    forgetRefusal();
    _core.talk.unpinMessage(chat, id);
  }

  void unpinAll() {
    forgetRefusal();
    _core.talk.unpinAll(chat);
  }

  /// Приєднатись; виходять дією чату ([RowAct.delete]).
  void join() {
    forgetRefusal();
    _core.talk.joinChat(chat, on: true);
  }

  void apply(OneChatEvent event) {
    // Попередній чат ще може договорювати.
    if (event.chat != chat) {
      return;
    }
    switch (event) {
      case ChatChanged():
        final int now = event.info.more.topic?.topic ?? 0;
        if (_isOther(now)) {
          return;
        }
        // Група завела теми, поки була відкрита: далі це «General».
        topic = topic == 0 ? now : topic;
        info = event.info;
        _isKnown = true;
        accepting = false;
        if (secret?.stage == SecretStage.closed) {
          _leaving = false;
        }
      case HistoryLoaded(:final History history):
        if (_isOther(history.topic)) {
          return;
        }
        if (window.held) {
          if (!_renew(history)) {
            return;
          }
        } else {
          if (history.part != HistoryPart.opened) {
            beforeChange?.call();
          } else {
            pictures.forgetAsked();
          }
          window.add(history);
        }
        texts.settle((int id) => window[id]);
        _comeBack();
        _drawLine();
        _isForgotten = false;
        _jumps = false;
        isGone = false;
        if (!window.isBlank) {
          _at = 0;
        }
        if (history.messages.isEmpty && !window.isBlank) {
          _askLater(_askPause);
        }
      case MessagesChanged():
        final List<Message> own = <Message>[
          for (final Message message in event.messages)
            if (!_isOther(message.more.topic)) message,
        ];
        if (own.isEmpty) {
          return;
        }
        beforeChange?.call();
        _drawLineAt(own);
        for (final Message message in own) {
          if (!message.more.stirs) {
            // Прочитане знову ворухнулось: наступного разу це вже інша реакція.
            _stirsSeen.remove(message.id);
          }
        }
        own.forEach(_follow);
        window.put(own);
        texts.settle((int id) => window[id]);
        for (final Message message in own) {
          _edits.remove(message.id);
        }
      case MessagesGone():
        beforeChange?.call();
        beforeGone?.call(event.ids);
        window.remove(event.ids);
        texts.settle((int id) => window[id]);
        picks.gone(event.ids);
        reach.gone(event.ids);
        event.ids.forEach(_moving.remove);
        event.ids.forEach(pictures.forget);
        stickers.forget(event.ids);
        if (event.ids.contains(viewed?.id)) {
          closePhoto();
        }
        if (window.messages.isEmpty && !(window.start && window.end)) {
          _openCore(0);
        }
      case ChatRefused():
        starting = false;
        accepting = false;
        if (_leaving && event.reason == ChatRefusal.gone) {
          isLeft = true;
          return;
        }
        _leaving = false;
        // Те саме слово каже й про одне повідомлення, а відкриває ядро завжди з шапки: немає її —
        // немає й чату.
        isGone =
            event.reason == ChatRefusal.gone && (!_isKnown || window.isBlank);
        if (window.held && isGone) {
          // Чату вже немає: лишити залишене — показувати стерте.
          pictures.forgetAll(window.messages.map((Message m) => m.id));
          window.clear();
          pins = null;
        }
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

  /// Ядро сказало, що тепер у чаті, до якого вернулись. `false` — показане ще лишається.
  bool _renew(History history) {
    final bool asks =
        !history.start &&
        !history.end &&
        history.messages.every((Message m) => m.id < 0);
    if (history.part != HistoryPart.opened || asks) {
      // Порожня — ядро ще питає сервер.
      return false;
    }
    bool stays = !_jumps && (_at != 0 || history.at == 0);
    if (stays) {
      final bool follows = whereNow?.call()?.follows ?? _at == 0;
      final bool isCovered = window.isCoveredBy(history);
      if (!isCovered && follows && history.end) {
        // Стояли на кінці, а нового більше, ніж одна частина: місце — новий кінець.
        stays = false;
      } else if (!isCovered && !_askedAgain && window.pivot > 0) {
        _askedAgain = true;
        _at = follows ? 0 : window.pivot;
        _openCore(_at);
        return false;
      }
    }
    final List<Message> old = window.messages;
    if (stays) {
      window.renew(history);
    } else {
      _spot = null;
      window.add(history);
    }
    // Чого у відповіді немає, того вже не перевірити: файл міг змінитись і там.
    final List<int> lost = <int>[
      for (final Message message in old)
        if (!_samePicture(message.file, window[message.id]?.file)) message.id,
    ];
    pictures.forgetAll(lost);
    films.gone(chat, lost);
    stickers.forget(lost);
    if (viewed case final Message message) {
      if (lost.contains(message.id)) {
        closePhoto();
      } else {
        viewed = window[message.id];
      }
    }
    return true;
  }

  /// Повідомлення змінилось: те саме мусить статися з його картинкою і файлом.
  void _follow(Message message) {
    final Message? old = window[message.id];
    if (message.id == _reply?.id) {
      // Фрагмент показує на місце в тексті: у зміненому там уже інше.
      answer(message, spot: message.text == _reply?.text ? _replySpot : null);
    }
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

  /// На екрані зараз [messages], а недалеко від нього — [ahead]; [scale] і [calm] — як у
  /// [Stickers.show].
  void show(
    List<Message> messages, {
    List<Message> ahead = const <Message>[],
    required double scale,
    required bool calm,
  }) {
    final ChatInfo? info = this.info;
    stickers.show(
      messages,
      scale: scale,
      calm: calm,
      // Від секретного чату в пам'яті не лишається нічого (`AUDIT.md` S261).
      keep: info != null && info.kind != ChatKind.secret,
    );
    films.show(
      chat,
      messages.where((Message message) => !pictures.isVeiled(message)),
      scale: scale,
      calm: calm,
    );
    // Рухомому нерухома картинка ні до чого: ядро читало б той самий файл двічі.
    pictures.show(
      messages.where((Message message) => !stickers.moves(message.id)),
      ahead: ahead,
      scale: scale,
    );
    List<Message> now(List<Message> old) => <Message>[
      for (final Message message in old) ?window[message.id],
    ];
    _showAgain = () =>
        show(now(messages), ahead: now(ahead), scale: scale, calm: calm);
  }

  /// Останнє [show] ще раз: просити тепер можна більше.
  VoidCallback? _showAgain;

  /// Людина натиснула на те, чого немає: не вийшло або автозавантаження вимкнено.
  void load(int id) {
    stickers.tap(id);
    // Спершу рухоме: нерухома картинка йому вже не потрібна.
    _showAgain?.call();
    pictures.retry(id);
  }

  void loadAgain() {
    stickers.loadAgain();
    pictures.loadAgain();
    _showAgain?.call();
  }

  /// Голосове чи кружечок; те саме кнопка запису робитиме й далі.
  void startRecording({required bool round}) {
    forgetRefusal();
    // Динаміки поруч із мікрофоном записались би теж.
    voices.stop();
    films.hush();
    recordMode.round = round;
    recorder.start(round: round);
  }

  /// [sure] — людину вже перепитали.
  void sendRecording({bool sure = false}) {
    if (confirms() && !sure) {
      recorder.ask(on: true);
      return;
    }
    _beforeSend();
    recorder.send(chat, reply: replySpot);
    takeReply();
  }

  /// Відповідь пішла з голосовим чи стікером, а набране лишається в полі.
  void takeReply() {
    answer(null);
    if (typedDraft case final Draft typed) {
      keepDraft(
        Marked(typed.text, typed.marks),
        waits: attachment.file != null,
      );
    }
    notifyListeners();
  }

  void pick(PickEvent event) {
    attachment.apply(event);
    if (event is FileNotPicked) {
      say(event.trouble);
    }
    // Разом їм у малому вікні затісно: вибране сховалось би під панеллю.
    if (event is FilePicked && stock) {
      toggleStock();
    }
  }

  /// Над вікном тримають файли чи їх кинули. Де писати не можна, кинуте не візьмемо: ядро тоді
  /// забуде його саме.
  void drag(DragStep step) => attachment.drag(canWrite ? step : DragStep.away);

  /// Показати на все вікно те, що вже грає.
  void view(Message message) {
    viewed = message;
    notifyListeners();
  }

  /// Наступне фото чи відео замість показаного.
  void turnTo(Message message) {
    if (viewed case final Message old) {
      pictures.close();
      if (films.of(chat, old.id) case final Film film) {
        unawaited(films.stop(film));
      }
    }
    openPhoto(message);
  }

  /// Відео — маленьким поверх чатів.
  void shrinkFilm() {
    if (viewed case final Message message) {
      if (films.of(chat, message.id) case final Film film) {
        films.shrink(film, message);
        viewed = null;
        notifyListeners();
      }
    }
  }

  /// Розгорнути фото чи відео на все вікно.
  void openPhoto(Message message) {
    viewed = message;
    if (pictures.isVeiled(message)) {
      pictures.bare(message.id);
    }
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
      if (pictures.troubleOf(message.id) == FileTrouble.off) {
        pictures.retry(message.id);
      }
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
    retry: () => load(message.id),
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
      if (window.isBlank || window.held) {
        _openCore(_at);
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
    if (window.held && _jumps && _at == id) {
      // Уже просили, а відповіді ще немає.
      return;
    }
    _jumps = true;
    _stood = null;
    _at = id;
    _openCore(id);
  }

  /// `false` — задовге: ядро його не отримало.
  bool send(
    String text, {
    List<Mark> marks = const <Mark>[],
    ReplySpot reply = ReplySpot.none,
    bool quiet = false,
  }) {
    _beforeSend();
    final bool taken = _core.sendText(
      chat,
      text,
      topic: topic,
      reply: reply,
      marks: marks,
      quiet: quiet,
    );
    if (taken) {
      _draftSent();
    }
    return taken;
  }

  /// Надіслати вибраний файл із підписом [text]. `false` — задовгий. Прийняте ще не надіслане:
  /// чим скінчилось, каже [onSent].
  bool sendAttachment(
    String text, {
    List<Mark> marks = const <Mark>[],
    ReplySpot reply = ReplySpot.none,
    bool quiet = false,
    int later = 0,
  }) {
    if (later == 0) {
      _beforeSend();
    } else {
      // У розмові відкладене не стане: і гортати її до кінця нема чого.
      forgetRefusal();
    }
    return attachment.send(
      chat,
      text,
      reply: reply,
      marks: marks,
      quiet: quiet,
      later: later,
    );
  }

  /// Надіслати стікер, GIF чи власне емодзі з панелі: відповідь забирає він.
  void post(int doc, {bool quiet = false}) {
    _beforeSend();
    _core.panel.post(chat, doc, topic: topic, reply: replySpot, quiet: quiet);
    takeReply();
  }

  void _beforeSend() {
    forgetRefusal();
    _line = null;
    if (peeks) {
      // Відповівши, людина вже не вдає, що не бачила. Ядро дізнається про це зараз, а не з
      // надісланого: файл ще довго йтиме до сховища.
      peeks = false;
      openAt(0);
      _tellLate();
      return;
    }
    if (!window.end || window.held) {
      // Своє повідомлення стане в кінець, а його тут не видно. Залишене кінця ще не знає.
      openAt(0);
    }
  }

  bool edit(Message message, Marked text) {
    forgetRefusal();
    final bool taken = _core.editText(
      chat,
      message.id,
      text.text,
      marks: text.marks,
    );
    if (taken) {
      _edits[message.id] = (message, text);
    }
    return taken;
  }

  /// Зміна повідомлення [id], якої сервер ще не прийняв або не прийняв узагалі.
  (Message, Marked)? takeEdit(int id) => _edits.remove(id);

  /// Видаляє [ids] одним проханням: або все, або нічого.
  void delete(List<int> ids, {required bool forAll}) {
    forgetRefusal();
    _deleting.addAll(ids);
    if (ids case [final int id]) {
      _core.deleteMessage(chat, id, forAll: forAll);
    } else {
      _core.acts.deleteMessages(chat, ids, forAll: forAll);
    }
  }

  /// Замінити вибраним файлом той, що в [message]. `false` — підпис задовгий.
  bool replaceFile(Message message, Marked text) {
    forgetRefusal();
    return attachment.replace(chat, message.id, text);
  }

  void retry(int id) {
    forgetRefusal();
    _core.retryMessage(chat, id);
  }

  void forgetRefusal() {
    _savedTimer?.cancel();
    if (refusal != null ||
        trouble != null ||
        playTrouble != null ||
        saved ||
        words != null ||
        note != null) {
      refusal = null;
      trouble = null;
      playTrouble = null;
      saved = false;
      note = null;
      words = null;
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
    if (!peeks && _seen > _read) {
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

  /// Закриває чат. Повертає те, з чого він наступного разу покажеться одразу; `null` — нічого.
  ///
  /// Секретного не лишаємо (інваріант 16). Про стерте в решті ядро каже й закритим: видаливши чи
  /// діждавшись строку — номерами, а змінилось інше — «забудь» (`ARCHITECTURE.md` §1.16).
  KeptChat? leave() {
    _tellPlace();
    final ChatInfo? info = this.info;
    final ChatSpot? spot = whereNow?.call();
    _tellDraft();
    // Строку ненадіслане ще не має, а поки чат закрито, дійде — і про стерте вже не почуємо.
    final List<int> lost = <int>[
      ..._deleting,
      for (final Message message in window.messages)
        if (message.delivery == Delivery.pending) message.id,
    ];
    window.remove(lost);
    final bool keeps =
        info != null &&
        info.kind != ChatKind.secret &&
        !_leaving &&
        !isGone &&
        !_isForgotten &&
        !window.isBlank;
    if (!keeps || spot == null) {
      dispose();
      return null;
    }
    pictures
      ..onBare = null
      ..forgetAll(lost)
      ..leave();
    _handedOver = true;
    final KeptChat left = KeptChat(
      chat: chat,
      topic: topic,
      asked: _asked,
      window: window,
      pictures: pictures,
      info: info,
      spot: spot,
      pins: pins,
      pinAt: pinAt,
      pinsClosed: pinsClosed,
      draft: draft,
      dress: dress,
      card: duties.card,
      board: reach.board,
      commands: reach.commands,
    );
    dispose();
    return left;
  }

  @override
  void dispose() {
    _readTimer?.cancel();
    // Прочитане перед самим виходом інакше лишилось би непрочитаним.
    if (!peeks && _seen > _read) {
      _core.readChat(chat, _seen);
    }
    _draftTimer?.cancel();
    // Набране перед самим виходом інакше загубилось би.
    _tellDraft();
    _typingTimer?.cancel();
    _askTimer?.cancel();
    _placeTimer?.cancel();
    _savedTimer?.cancel();
    if (!_handedOver) {
      pictures.dispose();
    }
    stickers.dispose();
    recorder.dispose();
    attachment.dispose();
    duties.dispose();
    reach.dispose();
    hinting.dispose();
    texts.dispose();
    picks.dispose();
    _isClosed = true;
    super.dispose();
  }
}
