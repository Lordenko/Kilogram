import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart' show BuildContext, InheritedWidget;

import '../core/core_client.dart';
import 'films.dart';
import 'pictures.dart';
import 'stickers.dart';

/// Набори, стікери, GIF і власні емодзі: і для панелі, і для тексту повідомлень. Одна на акаунт.
///
/// Документ показують так само, як медіа повідомлення, лише чат у нього — [libraryChat]. Просять
/// тільки те, що на екрані: віджет каже [hold], коли з'явився, і [release], коли зник.
class Library extends ChangeNotifier {
  Library(this._core, this.films, {PictureDecoder decode = imageOf})
    : pictures = Pictures(
        (
          int id, {
          required bool full,
          required int side,
          required PictureNeed need,
        }) => _core.showPicture(
          libraryChat,
          id,
          full: full,
          side: side,
          need: need,
        ),
        room: PictureRoom(limit: _room),
        decode: decode,
        place: side,
      ),
      stickers = Stickers(_core, libraryChat);

  /// Довша сторона стікера в панелі. Власне емодзі менше, але картинка в них спільна: набір
  /// показують і сіткою, і в тексті.
  static const double side = 72;

  /// Пам'яті на картинки документів: понад тисяча стікерів.
  static const int _room = 24 * 1024 * 1024;

  /// Скільки чекати після останньої літери пошуку: сервер бачить не кожну.
  static const Duration _searchPause = Duration(milliseconds: 500);

  /// Скільки чекати, перш ніж питати про емодзі: у вікні чату їх з'являється багато нараз.
  static const Duration _gather = Duration(milliseconds: 30);

  final CoreClient _core;

  /// У них же грає й та GIF панелі, на яку вказують.
  final Films films;
  final Pictures pictures;

  /// Рухається лише те, на що вказують.
  final Stickers stickers;

  /// Відкрита сторінка панелі; `null` — панель закрито.
  PanelTab? _tab;

  /// Де людина була востаннє: туди панель і відкриється.
  PanelTab lastTab = PanelTab.emoji;

  /// Що показано на кожній сторінці; `null` у [placeOf] — перше, що є.
  final Map<PanelTab, PanelPlace> _places = <PanelTab, PanelPlace>{};
  final Map<PanelTab, List<StickerSet>> _own = <PanelTab, List<StickerSet>>{};
  final Map<PanelTab, List<StickerSet>> _found = <PanelTab, List<StickerSet>>{};
  final Map<PanelPlace, List<StockDoc>> _docs = <PanelPlace, List<StockDoc>>{};

  /// Місця, з яких уже прийшло все.
  final Set<PanelPlace> _whole = <PanelPlace>{};
  final Map<PanelPlace, PanelFailed> _failed = <PanelPlace, PanelFailed>{};

  /// Усі, про які ядро казало.
  final Map<int, StockDoc> _known = <int, StockDoc>{};

  /// Про які ще спитати і про які вже питали.
  final Set<int> _unknown = <int>{};
  final Set<int> _asked = <int>{};
  Timer? _asking;

  /// Скільки віджетів показують документ.
  final Map<int, int> _held = <int, int>{};
  bool _telling = false;
  double _scale = 1;
  bool _calm = false;
  int? _pointed;

  List<Glyph> _used = const <Glyph>[];

  /// Узяті, відколи панель відкрито.
  final List<Glyph> _taken = <Glyph>[];

  /// Чи є Premium; `null` — ядро ще не казало.
  bool? _premium;

  String _query = '';
  Timer? _searching;
  bool _asksMore = false;

  /// Набір, про який питали з повідомлення, і чому його не показати.
  StickerSet? met;
  PanelFailed? metTrouble;
  bool _meeting = false;
  bool _disposed = false;

  PanelTab? get tab => _tab;
  String get query => _query;
  List<Glyph> get used => _used;

  /// `null` — ядро ще не сказало.
  List<StickerSet>? setsOf(PanelTab tab) => _own[tab];

  /// Знайдені набори; `null` — не шукають або відповіді ще немає.
  List<StickerSet>? foundSets(PanelTab tab) => _found[tab];

  /// `null` — ядро ще не сказало.
  List<StockDoc>? docsOf(PanelPlace place) => _docs[place];

  bool isWhole(PanelPlace place) => _whole.contains(place);

  PanelFailed? failureOf(PanelPlace place) => _failed[place];

  StockDoc? operator [](int id) => _known[id];

  /// Чи можна надіслати [doc] у [chat]: решту сервер відхилив би. Самому собі — усе.
  bool maySend(StockDoc doc, ChatKind chat) =>
      !doc.premium || chat == ChatKind.saved || (_premium ?? true);

  /// Чи чекає документ на натиск: автозавантаження вимкнено.
  bool waits(int id) =>
      pictures[(id, PictureSize.small)] == null &&
      pictures.troubleOf(id) == FileTrouble.off;

  /// Набір серед показаних.
  StickerSet? setOf(int id) => <StickerSet>[
    for (final List<StickerSet> sets in _own.values) ...sets,
    for (final List<StickerSet> sets in _found.values) ...sets,
    ?met,
  ].where((StickerSet set) => set.id == id).firstOrNull;

  /// Вибране на сторінці; `null` — нічого ще не вибирали.
  PanelPlace? placeOf(PanelTab tab) => _places[tab];

  void open(PanelTab tab) {
    if (_tab == tab) {
      return;
    }
    _forgetSearch();
    _tab = tab;
    lastTab = tab;
    _core.panel.show(tab);
    if (_places[tab] case PanelPlace(kind: PlaceKind.set, :final int set)) {
      _core.panel.showSet(set);
    }
    notifyListeners();
  }

  void close() {
    if (_tab == null || _disposed) {
      return;
    }
    _tab = null;
    _forgetSearch();
    _aim(null);
    _tellUsed();
    notifyListeners();
  }

  /// Перейти на сторінці до набору чи переліку.
  void choose(PanelTab tab, PanelPlace place) {
    _places[tab] = place;
    if (place.kind == PlaceKind.set) {
      showSet(place.set);
    }
    notifyListeners();
  }

  /// На сторінці [tab] показано не набір.
  void leaveSet(PanelTab tab) {
    if (_places.remove(tab) != null) {
      notifyListeners();
    }
  }

  void showSet(int id) {
    _failed.remove(placeOfSet(id));
    _core.panel.showSet(id);
  }

  /// Набір, із якого стікер цього повідомлення: відповідь — [met].
  void meet(int chat, int id) {
    met = null;
    metTrouble = null;
    _meeting = true;
    _core.panel.showSetOf(chat, id);
  }

  /// Значки, які можна дати темі групи: відповідь — [met].
  void meetTopicIcons() => meet(0, 0);

  /// Спитати ще раз про те, що не прийшло.
  void again(PanelPlace place) {
    _failed.remove(place);
    switch (place.kind) {
      case PlaceKind.set:
        _core.panel.showSet(place.set);
      case PlaceKind.found:
        _docs.containsKey(place) ? more() : _tellSearch();
      case PlaceKind.recent ||
          PlaceKind.faved ||
          PlaceKind.gifs ||
          PlaceKind.emoji:
        if (_tab case final PanelTab tab) {
          _core.panel.show(tab);
        }
    }
    notifyListeners();
  }

  void search(String text) {
    final String query = text.trim();
    if (query == _query) {
      return;
    }
    _query = query;
    _searching?.cancel();
    _forgetFound();
    if (query.isEmpty) {
      _tellSearch();
    } else {
      _searching = Timer(_searchPause, _tellSearch);
    }
    notifyListeners();
  }

  void _tellSearch() {
    if (_tab case final PanelTab tab) {
      _core.panel.find(tab, _query);
    }
  }

  void _forgetSearch() {
    _searching?.cancel();
    if (_query.isNotEmpty) {
      _query = '';
      _tellSearch();
    }
    _forgetFound();
  }

  void _forgetFound() {
    _asksMore = false;
    _found.clear();
    for (final PanelTab tab in PanelTab.values) {
      _docs.remove(foundIn(tab));
      _whole.remove(foundIn(tab));
      _failed.remove(foundIn(tab));
    }
  }

  /// Догортали до кінця знайденого.
  void more() {
    final PanelTab? tab = _tab;
    if (tab == null || _asksMore || _query.isEmpty) {
      return;
    }
    if (_docs.containsKey(foundIn(tab)) && !isWhole(foundIn(tab))) {
      _asksMore = true;
      _core.panel.find(tab, _query, more: true);
    }
  }

  /// Лишити собі чи забрати документ панелі.
  void keep(StockDoc doc, {required bool on}) => _core.panel.keep(
    doc.media.kind == MediaKind.gif ? KeepWhat.gif : KeepWhat.sticker,
    libraryChat,
    doc.id,
    on: on,
  );

  /// Те саме для стікера чи GIF із повідомлення.
  void keepFrom(int chat, Message message) => _core.panel.keep(
    message.file?.kind == MediaKind.gif ? KeepWhat.gif : KeepWhat.sticker,
    chat,
    message.id,
    on: true,
  );

  void keepSet(StickerSet set, {required bool on}) =>
      _core.panel.keep(KeepWhat.set, libraryChat, set.id, on: on);

  /// Людина взяла [glyph]. Серед останніх він стане, коли панель закриють: переставлене під
  /// вказівником підвело б наступний натиск.
  void use(Glyph glyph) => _taken
    ..remove(glyph)
    ..insert(0, glyph);

  /// Ядро чекає на це й тоді, коли нового немає: так воно й дізнається, що панель закрито. Кажемо
  /// лише взяте: попередніх ядро могло ще й не назвати, і наш перелік стер би їх.
  void _tellUsed() {
    _core.panel.used(_taken.take(usedMax).toList());
    _used = <Glyph>{..._taken, ..._used}.take(usedMax).toList();
    _taken.clear();
  }

  void apply(PanelNews news) {
    switch (news) {
      case SetsShown(:final PanelTab tab, :final List<StickerSet> sets):
        (news.found ? _found : _own)[tab] = sets;
        _forgetGone(tab);
        if (met case final StickerSet old) {
          final bool added = _own.values.any(
            (List<StickerSet> own) => own.any((StickerSet s) => s.id == old.id),
          );
          met = _with(old, added: added);
        }
      case DocsShown(:final PanelPlace place, :final List<StockDoc> docs):
        for (final StockDoc doc in docs) {
          _known[doc.id] = doc;
        }
        _failed.remove(place);
        if (place.kind == PlaceKind.emoji) {
          for (final StockDoc doc in docs) {
            _unknown.remove(doc.id);
          }
          _tellHeld();
          break;
        }
        _docs[place] = <StockDoc>[if (!news.start) ...?_docs[place], ...docs];
        news.end ? _whole.add(place) : _whole.remove(place);
        if (place.kind == PlaceKind.found) {
          _asksMore = false;
        }
        _renewKept();
      case PanelFailed(:final PanelPlace place):
        if (place.kind == PlaceKind.emoji) {
          // Наступна поява на екрані спитає знову.
          _asked.clear();
          return;
        }
        if (place.kind == PlaceKind.found) {
          _asksMore = false;
        }
        _failed[place] = news;
        if (_meeting && place.kind == PlaceKind.set) {
          _meeting = false;
          metTrouble = news;
        }
      case UsedShown():
        _premium = news.premium;
        _used = news.glyphs;
      case SetMet(:final StickerSet set):
        met = set;
        _meeting = false;
        _core.panel.showSet(set.id);
      case DragMoved():
        // Про це каже відкритий чат.
        return;
    }
    notifyListeners();
  }

  static StickerSet _with(StickerSet set, {required bool added}) => StickerSet(
    id: set.id,
    title: set.title,
    count: set.count,
    added: added,
    emoji: set.emoji,
    cover: set.cover,
  );

  /// Забраного набору на сторінці вже немає.
  void _forgetGone(PanelTab tab) {
    final PanelPlace? place = _places[tab];
    if (place != null &&
        place.kind == PlaceKind.set &&
        setOf(place.set) == null) {
      _places.remove(tab);
    }
  }

  /// Що серед улюблених і збережених, кажуть самі переліки: у решті місць те саме могло застаріти.
  void _renewKept() {
    final Set<int> kept = <int>{
      for (final PanelPlace place in const <PanelPlace>[
        favedStickers,
        savedGifs,
      ])
        for (final StockDoc doc in _docs[place] ?? const <StockDoc>[]) doc.id,
    };
    for (final List<StockDoc> docs in _docs.values) {
      for (final (int at, StockDoc doc) in docs.indexed) {
        if (doc.kept != kept.contains(doc.id)) {
          docs[at] = _known[doc.id] = StockDoc(
            id: doc.id,
            media: doc.media,
            emoji: doc.emoji,
            tint: doc.tint,
            premium: doc.premium,
            kept: !doc.kept,
          );
        }
      }
    }
  }

  /// Як показувати: [scale] — пікселів екрана на один логічний, [calm] — людина чи система просить
  /// без анімацій.
  void look({required double scale, required bool calm}) {
    if (scale != _scale || calm != _calm) {
      _scale = scale;
      _calm = calm;
      _tellHeld();
      // Рух могли вимкнути саме тоді, коли стікер грає. Не звідси: це кажуть посеред побудови.
      scheduleMicrotask(_move);
    }
  }

  /// Документи, які назвало не саме [Library]: знайдене inline-ботом.
  void learn(Iterable<StockDoc> docs) {
    for (final StockDoc doc in docs) {
      _known.putIfAbsent(doc.id, () => doc);
    }
  }

  /// Документ [id] з'явився на екрані. Якого ядро ще не називало, про те спитаємо.
  void hold(int id) {
    _held.update(id, (int count) => count + 1, ifAbsent: () => 1);
    if (_known.containsKey(id)) {
      _tellHeld();
    } else if (_asked.add(id)) {
      _unknown.add(id);
      _asking ??= Timer(_gather, _askUnknown);
    }
  }

  void release(int id) {
    final int left = (_held[id] ?? 1) - 1;
    if (left > 0) {
      _held[id] = left;
    } else {
      _held.remove(id);
      point(id, on: false);
    }
    _tellHeld();
  }

  void _askUnknown() {
    _asking = null;
    final List<int> ids = _unknown.take(docsMax).toList();
    _unknown.removeAll(ids);
    if (ids.isNotEmpty) {
      _core.panel.askEmoji(ids);
    }
    if (_unknown.isNotEmpty) {
      _asking = Timer(_gather, _askUnknown);
    }
  }

  /// Раз на кілька змін: сітка додає й прибирає клітинки десятками.
  void _tellHeld() {
    if (_telling) {
      return;
    }
    _telling = true;
    scheduleMicrotask(() {
      _telling = false;
      if (!_disposed) {
        pictures.show(_faces(_held.keys), scale: _scale);
      }
    });
  }

  Iterable<Message> _faces(Iterable<int> ids) => <Message>[
    for (final int id in ids)
      if (_known[id] case final StockDoc doc) faceOf(doc),
  ];

  /// Чим його показувати нерухомим. У відеостікера є мініатюра, хоч у повідомленні її й не просять.
  static Message faceOf(StockDoc doc) => doc.media.kind != MediaKind.clip
      ? doc.asMessage
      : Message(
          id: doc.id,
          date: 0,
          detail: doc.emoji,
          media: Media(
            width: doc.media.width,
            height: doc.media.height,
            size: doc.media.size,
            tiny: doc.media.tiny,
            kind: MediaKind.sticker,
          ),
        );

  /// На документ вказують мишею чи клавіатурою (`true`), і він рухається, або вже ні.
  void point(int id, {required bool on}) {
    if (on) {
      _aim(id);
    } else if (_pointed == id) {
      _aim(null);
    }
  }

  void _aim(int? id) {
    if (_pointed != id) {
      _pointed = id;
      _move();
    }
  }

  void _move() {
    if (_disposed) {
      return;
    }
    final StockDoc? doc = _known[_pointed];
    stickers.show(
      <Message>[if (doc != null && doc.media.moves) doc.asMessage],
      scale: _scale,
      calm: _calm,
      keep: true,
    );
    films.peek(
      doc != null && doc.media.kind == MediaKind.gif && !_calm ? doc.id : null,
    );
  }

  /// Відповіді про картинки й рух документів.
  void arrived(OneChatEvent event) {
    switch (event) {
      case PictureArrived():
        pictures.arrived(event);
      case PictureFailed():
        pictures.failed(event);
      case StickerMoving():
        stickers.moving(event);
      case StickerStill():
        stickers.still(event);
      default:
    }
  }

  /// Людина натиснула на те, що чекало на натиск: автозавантаження вимкнено.
  void load(int id) {
    pictures.retry(id);
    stickers.tap(id);
  }

  void loadAgain() {
    pictures.loadAgain();
    stickers.loadAgain();
    _tellHeld();
  }

  @override
  void dispose() {
    _disposed = true;
    _asking?.cancel();
    _searching?.cancel();
    stickers.dispose();
    pictures.dispose();
    super.dispose();
  }
}

/// Дає тексту й реакціям картинки власних емодзі. Без неї лишаються звичайні.
class LibraryScope extends InheritedWidget {
  const LibraryScope({required this.library, required super.child, super.key});

  final Library library;

  static Library? of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<LibraryScope>()?.library;

  @override
  bool updateShouldNotify(LibraryScope old) => !identical(library, old.library);
}
