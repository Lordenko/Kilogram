import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../core/core_client.dart';

/// Кадр відео, яке зараз на екрані.
typedef FilmFrame = ({int texture, int width, int height});

/// Для чого відео показують.
enum FilmUse {
  /// Саме, без звуку, по колу.
  gif,

  /// У бульбашці, зі звуком; дограло — знову обкладинка.
  round,

  /// На все вікно; дограло — лишається останній кадр.
  viewer,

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
  Film._(this.chat, this._id, this.use, this._side, FilmTake take)
    : _place = take.place,
      _take = take.take;

  final int chat;
  final FilmUse use;
  final int _side;
  final int _place;
  int _id;
  int _take;
  int _at = 0;
  int _length = 0;
  FilmState _state = FilmState.waiting;
  FilmFrame? _frame;
  Size? _size;
  bool _showing = false;

  int get id => _id;
  FilmState get state => _state;

  /// `null` — жодного кадру ще не було.
  FilmFrame? get frame => _frame;

  /// Мілісекунд; 0 — ще невідомо.
  int get length => _length;

  /// Іде чи ось-ось піде.
  bool get isOn => _state == FilmState.waiting || _state == FilmState.playing;

  bool get _loud => use != FilmUse.gif;
}

/// Усі відео на екрані. Зі звуком — одне: інше ядро спинило б однаково. Пікселів тут немає: їх
/// малює `Texture`, а час відлічує міст.
class Films extends ChangeNotifier {
  Films(this._core, this._tell);

  /// Одне з трьох місць мосту (`kg_ipc::FILMS`) — завжди для того, що зі звуком.
  static const int _gifs = 2;

  /// Більшого кадру ядро не дає (`FILM_SIDE_MAX` у `kg-ipc`).
  static const int _sideMax = 1280;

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
  final Set<(int, int)> _broken = <(int, int)>{};
  final ChangeNotifier _clock = ChangeNotifier();
  Timer? _tick;
  double _scale = 1;
  bool _disposed = false;

  /// Місце змінилось; решту каже сам [Films].
  Listenable get clock => _clock;

  Film? of(int chat, int id) => _films
      .where((Film film) => film.chat == chat && film._id == id)
      .firstOrNull;

  /// Те, що зі звуком: воно на екрані саме одне.
  Film? get loud => _films.where((Film film) => film._loud).firstOrNull;

  /// Місце, мілісекунд від початку.
  int positionOf(Film film) => film._state == FilmState.playing
      ? _core.filmAt(film._take) ?? film._at
      : film._at;

  /// Показати зі звуком, у місці з довшою стороною [side]. `null` — місця не знайшлось.
  Film? play(int chat, int id, FilmUse use, {required double side}) {
    // Те саме чи інше: одне зі звуком уже було.
    _stopAll((Film film) => film._loud || film.chat == chat && film._id == id);
    return _start(chat, id, use, side);
  }

  Film? _start(int chat, int id, FilmUse use, double side) {
    final int pixels = (side * _scale).round().clamp(1, _sideMax);
    final FilmTake? take = _core.playFilm(
      chat,
      id,
      from: 0,
      loud: use != FilmUse.gif,
      side: pixels,
    );
    if (take == null) {
      return null;
    }
    final Film film = Film._(chat, id, use, pixels, take);
    _films.add(film);
    _changed();
    return film;
  }

  void toggle(Film film) {
    if (film.isOn) {
      film._at = _core.pauseFilm(film._take) ?? film._at;
      film._state = FilmState.paused;
      _changed();
    } else {
      _again(film, film._state == FilmState.over ? 0 : film._at);
    }
  }

  void seek(Film film, int at) =>
      _again(film, at.clamp(0, film._length).toInt());

  void _again(Film film, int from) {
    final FilmTake? take = _core.playFilm(
      film.chat,
      film._id,
      from: from,
      loud: film._loud,
      side: film._side,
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
  Future<void> stop(Film film) async {
    if (!_films.remove(film)) {
      return;
    }
    final bool shown = film._showing || film._frame != null;
    // Спершу канал: місце одразу дістанеться іншому.
    final Future<void> hidden = shown ? _hide(film) : Future<void>.value();
    _core.stopFilm(film._take);
    _changed();
    await hidden;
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
    _stopAll(
      (Film film) =>
          film.use == FilmUse.gif &&
          (film.chat != chat || !wanted.containsKey(film._id)),
    );
    for (final int id in wanted.keys) {
      if (_films.where((Film film) => !film._loud).length >= _gifs) {
        return;
      }
      if (of(chat, id) == null && !_broken.contains((chat, id))) {
        _start(chat, id, FilmUse.gif, gifSide);
      }
    }
  }

  /// Довша сторона анімації в чаті.
  static const double gifSide = 360;

  /// Чат закрито чи його не видно.
  void leave() => _stopAll((Film film) => film.use != FilmUse.once);

  /// Людина записує голосове: динаміки поруч із мікрофоном записались би теж.
  void hush() => _stopAll((Film film) => film._loud);

  void _stopAll(bool Function(Film film) which) {
    for (final Film film in _films.where(which).toList()) {
      unawaited(stop(film));
    }
  }

  /// Надіслане отримало номер від сервера: на екрані те саме.
  void rename(int chat, int was, int id) => of(chat, was)?._id = id;

  void gone(int chat, Iterable<int> ids) {
    for (final int id in ids) {
      if (of(chat, id) case final Film film) {
        unawaited(stop(film));
      }
      _broken.remove((chat, id));
    }
  }

  void apply(FilmEvent event) {
    final Film? film = _films
        .where((Film film) => film._take == event.take)
        .firstOrNull;
    if (film == null) {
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
      if (film.use == FilmUse.gif) {
        // Інакше просили б знову щоразу, як посунеться стрічка.
        _broken.add((film.chat, film._id));
      }
      _tell(film.chat, trouble);
      return;
    }
    switch (film.use) {
      case FilmUse.gif:
        _again(film, 0);
      case FilmUse.round:
        unawaited(stop(film));
      case FilmUse.viewer || FilmUse.once:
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
    _tick?.cancel();
    _clock.dispose();
    super.dispose();
  }
}
