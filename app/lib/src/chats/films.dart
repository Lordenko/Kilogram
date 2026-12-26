import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../core/core_client.dart';
import 'presence.dart';

/// Кадр відео, яке зараз на екрані.
typedef FilmFrame = ({int texture, int width, int height});

/// Для чого відео показують.
enum FilmUse {
  /// Саме, без звуку, по колу.
  gif,

  /// Так само, але в панелі: лише та GIF, на яку вказують.
  peek,

  /// У бульбашці, зі звуком; дограло — знову обкладинка.
  round,

  /// На все вікно; дограло — лишається останній кадр.
  viewer,

  /// Маленьким поверх чатів: грає далі, коли людина пішла в інший чат.
  small,

  /// Вибране, яке ще не надіслано: людина обирає, що від нього лишити.
  trim,

  /// Одноразове: останній кадр треба ще й замалювати (інваріант 15).
  once,
}

enum FilmState {
  /// Просили, а кадрів ще немає.
  waiting,
  playing,
  paused,

  /// Дограло до кінця.
  over,
}

/// Одне відео на екрані: від прохання до зникнення, хоч би скільки разів його спиняли й мотали.
class Film {
  Film._(
    this.chat,
    this._id,
    this._use,
    this._side,
    FilmTake take, {
    required this._loops,
  }) : _place = take.place,
       _take = take.take;

  final int chat;
  FilmUse _use;
  final int _side;
  final int _place;

  /// Анімація: дограла — знову спочатку.
  final bool _loops;
  int _id;
  int _take;
  int _at = 0;
  int _length = 0;
  FilmState _state = FilmState.waiting;
  FilmFrame? _frame;
  Size? _size;
  bool _showing = false;

  /// Куди просили перемотати, доки між проханнями минає пауза.
  int? _goal;
  Timer? _rest;

  /// Уже прибрали: кадр зникне разом із цим.
  Future<void>? _hidden;

  /// Звідки воно: лише в маленького, щоб було що розгорнути знову.
  Message? _source;

  int get id => _id;
  FilmUse get use => _use;
  Message? get source => _source;

  /// Його вже немає, з якої б причини не було.
  bool get isGone => _hidden != null;
  FilmState get state => _state;

  /// `null` — жодного кадру ще не було.
  FilmFrame? get frame => _frame;

  /// Мілісекунд; 0 — ще невідомо.
  int get length => _length;

  /// Іде чи ось-ось піде.
  bool get isOn => _state == FilmState.waiting || _state == FilmState.playing;

  bool get _loud => use != FilmUse.gif && use != FilmUse.peek;

  /// Людина має де змінити гучність і швидкість.
  bool get _isTuned => use == FilmUse.viewer || use == FilmUse.small;
}

/// Усі відео на екрані. Зі звуком — одне: інше ядро спинило б однаково. Пікселів тут немає: їх
/// малює `Texture`, а час відлічує міст.
class Films extends ChangeNotifier {
  Films(this._core, this._tell);

  /// Одне з трьох місць мосту (`kg_ipc::FILMS`) — завжди для того, що зі звуком.
  static const int _gifs = 2;

  /// Більшого кадру ядро не дає (`FILM_SIDE_MAX` у `kg-ipc`).
  static const int _sideMax = 1280;

  /// Перемотка з клавіатури — по проханню на кожен повтор клавіші, а відео ядро починає не частіше
  /// за п'ятнадцять разів на секунду (`FILM_STARTS`).
  static const Duration _seekGap = Duration(milliseconds: 200);

  /// Як часто посувати позначку.
  static const Duration _step = Duration(milliseconds: 100);

  /// Відповідає runner: `linux/runner/bridge_texture.cc`.
  @visibleForTesting
  static MethodChannel channelOf(int place) =>
      MethodChannel('kilogram/film/$place');

  final CoreClient _core;

  /// Куди сказати, чому не грає.
  final void Function(int chat, PlayTrouble trouble) _tell;

  final List<Film> _films = <Film>[];

  /// Анімації, які не пішли; коли просити знову — як у `Stickers`.
  final Map<(int, int), PlayTrouble> _troubles = <(int, int), PlayTrouble>{};
  final ChangeNotifier _clock = ChangeNotifier();
  late final Presence _presence = Presence(_core);
  Timer? _tick;
  double _scale = 1;
  bool _disposed = false;

  /// Гучність, у відсотках, і швидкість: одні на всі відео, які людина відкриває.
  int _volume = 100;

  /// До якої вернеться вимкнений звук.
  int _loudness = 100;
  VoiceSpeed _speed = VoiceSpeed.usual;

  int get volume => _volume;
  VoiceSpeed get speed => _speed;

  /// Місце змінилось; решту каже сам [Films].
  Listenable get clock => _clock;

  Film? of(int chat, int id) => _films
      .where((Film film) => film.chat == chat && film._id == id)
      .firstOrNull;

  /// Те, що зі звуком: воно на екрані саме одне.
  Film? get loud => _films.where((Film film) => film._loud).firstOrNull;

  /// Маленьке поверх чатів.
  Film? get small =>
      _films.where((Film film) => film.use == FilmUse.small).firstOrNull;

  /// Місце, мілісекунд від початку.
  int positionOf(Film film) =>
      film._goal ??
      (film._state == FilmState.playing
          ? _core.filmAt(film._take) ?? film._at
          : film._at);

  /// Показати зі звуком від [from], у місці з довшою стороною [side]; [loops] — це анімація. `null` —
  /// місця не знайшлось.
  Film? play(
    int chat,
    int id,
    FilmUse use, {
    required double side,
    bool loops = false,
    int from = 0,
  }) {
    // Те саме чи інше: одне зі звуком уже було.
    _stopAll(
      (Film film) =>
          film._loud ||
          film.use == FilmUse.peek ||
          film.chat == chat && film._id == id,
    );
    if (_troubles[(chat, id)] == PlayTrouble.off) {
      // Чекала на натиск, і ось він: у чаті її далі гратимуть із забраного.
      _troubles.remove((chat, id));
    }
    return _start(chat, id, use, side, loops: loops, from: from);
  }

  Film? _start(
    int chat,
    int id,
    FilmUse use,
    double side, {
    required bool loops,
    int from = 0,
  }) {
    final int pixels = (side * _scale).round().clamp(1, _sideMax);
    final FilmTake? take = _core.playFilm(
      chat,
      id,
      from: from,
      loud: use != FilmUse.gif && use != FilmUse.peek,
      side: pixels,
      speed: use == FilmUse.viewer && !loops ? _speed : VoiceSpeed.usual,
      volume: use == FilmUse.viewer ? _volume : 100,
    );
    if (take == null) {
      return null;
    }
    final Film film = Film._(chat, id, use, pixels, take, loops: loops)
      .._at = from;
    _films.add(film);
    _changed();
    return film;
  }

  /// GIF панелі, на яку вказують; `null` — ні на яку. Місце для неї — те, що лишає звук.
  void peek(int? id) {
    _stopAll((Film film) => film.use == FilmUse.peek && film._id != id);
    if (id != null &&
        loud == null &&
        of(libraryChat, id) == null &&
        !_troubles.containsKey((libraryChat, id))) {
      _start(libraryChat, id, FilmUse.peek, gifSide, loops: true);
    }
  }

  /// Згорнути відео з усього вікна в маленьке: воно грає далі, хоч би який чат відкрили.
  void shrink(Film film, Message source) {
    film
      .._use = FilmUse.small
      .._source = source;
    _changed();
  }

  /// Назад на все вікно.
  void enlarge(Film film) {
    film
      .._use = FilmUse.viewer
      .._source = null;
    _changed();
  }

  /// Змінити гучність: ядро починає з того самого місця, тож тягнуть повзунок — лише коли відпустили.
  void setVolume(int volume) {
    if (volume > 0) {
      _loudness = volume;
    }
    _volume = volume;
    _retune();
  }

  /// Вимкнути звук чи вернути таким, яким він був.
  void toggleSound() => setVolume(_volume == 0 ? _loudness : 0);

  /// Наступна швидкість по колу.
  void speedUp() {
    _speed = VoiceSpeed.values[(_speed.index + 1) % VoiceSpeed.values.length];
    _retune();
  }

  void _retune() {
    for (final Film film in _films.toList()) {
      if (film._isTuned && film.isOn) {
        _again(film, positionOf(film));
      }
    }
    notifyListeners();
  }

  void toggle(Film film) {
    if (film.isOn) {
      final int? at = _core.pauseFilm(film._take);
      film
        .._at = film._goal ?? at ?? film._at
        .._goal = null
        .._state = FilmState.paused;
      _changed();
    } else {
      _again(film, film._state == FilmState.over ? 0 : film._at);
    }
  }

  /// Перше прохання — одразу, а з тих, що за ним, — лише останнє.
  void seek(Film film, int at) {
    film._goal = at.clamp(0, film._length).toInt();
    if (film._rest == null) {
      _jump(film);
    } else {
      _clock.notifyListeners();
    }
  }

  void _jump(Film film) {
    film._rest = null;
    if (film._goal case final int at) {
      film
        .._goal = null
        .._rest = Timer(_seekGap, () => _jump(film));
      _again(film, at);
    }
  }

  void _again(Film film, int from) {
    final FilmTake? take = _core.playFilm(
      film.chat,
      film._id,
      from: from,
      loud: film._loud,
      side: film._side,
      speed: film._isTuned && !film._loops ? _speed : VoiceSpeed.usual,
      volume: film._isTuned ? _volume : 100,
      instead: film._take,
    );
    if (take == null || take.place != film._place) {
      // Міст уже закрив його сам.
      if (take != null) {
        _core.stopFilm(take.take);
      }
      unawaited(stop(film));
      return;
    }
    film
      .._take = take.take
      .._at = from
      .._state = FilmState.waiting;
    _changed();
  }

  /// Прибрати з екрана. Одноразове: `Texture` мусить лишатись у дереві, доки це не скінчиться.
  Future<void> stop(Film film) {
    if (film._hidden case final Future<void> hidden) {
      return hidden;
    }
    _films.remove(film);
    film._rest?.cancel();
    final bool shown = film._showing || film._frame != null;
    // Спершу канал: місце одразу дістанеться іншому.
    final Future<void> hidden = shown ? _hide(film) : Future<void>.value();
    film._hidden = hidden;
    _core.stopFilm(film._take);
    _changed();
    return hidden;
  }

  static Future<void> _hide(Film film) async {
    try {
      await channelOf(film._place)
          .invokeMethod<void>(film.use == FilmUse.once ? 'blacken' : 'hide');
    } on PlatformException {
      // Прибирати вже нема чого.
    } on MissingPluginException {
      // Те саме.
    }
  }

  /// На екрані зараз [messages] чату [chat]; [scale] і [calm] — як у `Stickers.show`.
  void show(
    int chat,
    Iterable<Message> messages, {
    required double scale,
    required bool calm,
  }) {
    _scale = scale;
    final Map<int, Media> wanted = <int, Media>{
      if (!calm)
        for (final Message message in messages)
          if (message.file case final Media media
              when media.kind == MediaKind.gif)
            message.id: media,
    };
    final Set<int> seen = <int>{
      for (final Message message in messages) message.id,
    };
    _stopAll(
      (Film film) => switch (film.use) {
        FilmUse.gif => film.chat != chat || !wanted.containsKey(film._id),
        // Спинити його можна лише там, де він є.
        FilmUse.round => film.chat != chat || !seen.contains(film._id),
        FilmUse.peek ||
        FilmUse.viewer ||
        FilmUse.small ||
        FilmUse.trim ||
        FilmUse.once => false,
      },
    );
    _troubles.removeWhere(
      ((int, int) film, PlayTrouble why) =>
          !why.isFinal && (film.$1 != chat || !wanted.containsKey(film.$2)),
    );
    for (final int id in wanted.keys) {
      if (_films.where((Film film) => film.use == FilmUse.gif).length >=
          _gifs) {
        return;
      }
      if (of(chat, id) == null && !_troubles.containsKey((chat, id))) {
        _start(chat, id, FilmUse.gif, gifSide, loops: true);
      }
    }
  }

  /// Довша сторона анімації в чаті.
  static const double gifSide = 360;

  /// Чат закрито чи його не видно. З [keepsSmall] маленьке лишається: його видно й над іншим чатом.
  void leave({bool keepsSmall = false}) => _stopAll(
    (Film film) => switch (film.use) {
      FilmUse.once => false,
      FilmUse.small => !keepsSmall,
      _ => true,
    },
  );

  /// Маленьке з чату [chat] показувати далі не можна: його стерто або чат секретний.
  void forget(int chat) =>
      _stopAll((Film film) => film.use == FilmUse.small && film.chat == chat);

  /// Людина записує голосове: динаміки поруч із мікрофоном записались би теж.
  void hush() => _stopAll((Film film) => film._loud);

  void _stopAll(bool Function(Film film) which) {
    for (final Film film in _films.where(which).toList()) {
      unawaited(stop(film));
    }
  }

  /// Надіслане отримало номер від сервера: на екрані те саме.
  void rename(int chat, int was, int id) => of(chat, was)?._id = id;

  /// Автозавантаження ввімкнули: те, що чекало на натиск, — знову саме.
  void loadAgain() => _troubles.removeWhere(
    ((int, int) _, PlayTrouble why) => why == PlayTrouble.off,
  );

  void gone(int chat, Iterable<int> ids) {
    for (final int id in ids) {
      if (of(chat, id) case final Film film) {
        unawaited(stop(film));
      }
      _troubles.remove((chat, id));
    }
  }

  void apply(FilmEvent event) {
    final Film? film = _films
        .where((Film film) => film._take == event.take)
        .firstOrNull;
    if (film == null) {
      return;
    }
    // Людина спинила, поки звістка була в дорозі.
    if (film._state == FilmState.paused &&
        (event is FilmShown || event is FilmStalled)) {
      return;
    }
    switch (event) {
      case FilmShown():
        film
          .._length = event.length
          .._state = FilmState.playing
          .._size = Size(event.width.toDouble(), event.height.toDouble());
        _resize(film);
        if (film._frame == null && !film._showing) {
          unawaited(_show(film));
        }
      case FilmMuted():
        _tell(film.chat, PlayTrouble.noDevice);
      case FilmStalled(:final int at):
        _again(film, at);
        return;
      case FilmStopped():
        film
          .._at = _core.filmAt(film._take) ?? film._at
          .._state = FilmState.paused;
        if (film.use == FilmUse.round) {
          unawaited(stop(film));
          return;
        }
      case FilmOver(:final PlayTrouble? trouble):
        _over(film, trouble);
        return;
    }
    _changed();
  }

  void _over(Film film, PlayTrouble? trouble) {
    if (trouble != null) {
      unawaited(stop(film));
      if (!film._loud) {
        // Її ніхто не просив: обкладинка з «грати» каже досить, а чому — скаже шар на все вікно. З
        // вимкненим автозавантаженням так само: натиск забере й обкладинку, й саму анімацію.
        _troubles[(film.chat, film._id)] = trouble;
      } else {
        _tell(film.chat, trouble);
      }
      return;
    }
    if (film._loops) {
      _again(film, 0);
      return;
    }
    switch (film.use) {
      case FilmUse.round:
        unawaited(stop(film));
      case FilmUse.gif ||
          FilmUse.peek ||
          FilmUse.viewer ||
          FilmUse.small ||
          FilmUse.trim ||
          FilmUse.once:
        film
          .._at = film._length
          .._state = FilmState.over;
        _changed();
    }
  }

  /// Розмір кадру каже кожен показ: з іншого місця він той самий, але покладатись на це не варто.
  void _resize(Film film) {
    if ((film._frame, film._size) case (
      final FilmFrame frame,
      final Size size,
    )) {
      film._frame = (
        texture: frame.texture,
        width: size.width.toInt(),
        height: size.height.toInt(),
      );
    }
  }

  Future<void> _show(Film film) async {
    film._showing = true;
    int? texture;
    try {
      texture = await channelOf(film._place).invokeMethod<int>('show');
    } on PlatformException {
      // Нижче: показати нема на чому.
    } on MissingPluginException {
      // Те саме.
    }
    if (_disposed || !_films.contains(film)) {
      // Зникло, поки чекали: «сховати» runner уже отримав.
      return;
    }
    film._showing = false;
    if (texture == null) {
      _over(film, PlayTrouble.other);
      return;
    }
    film._frame = (texture: texture, width: 0, height: 0);
    _resize(film);
    _changed();
  }

  void _changed() {
    if (_disposed) {
      return;
    }
    final bool moves = loud?._state == FilmState.playing;
    _presence.go(on: moves);
    if (!moves) {
      _tick?.cancel();
      _tick = null;
    } else {
      _tick ??= Timer.periodic(_step, (_) => _clock.notifyListeners());
    }
    notifyListeners();
  }

  @override
  void dispose() {
    _stopAll((_) => true);
    _disposed = true;
    _presence.go(on: false);
    _tick?.cancel();
    _clock.dispose();
    super.dispose();
  }
}
