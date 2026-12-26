import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Музика: одна на вікно, і грає вона далі, хоч де людина. Що й де грає, вирішує ядро; екран між
/// його звістками лише рахує час.
///
/// На відміну від голосового (`VoiceShow`), про присутність людини вона не каже: музика, забута
/// ввімкненою, не мусить лишати профіль відкритим (`ARCHITECTURE.md` §1.19).
class MusicShow extends ChangeNotifier {
  MusicShow(this._core);

  static const Duration _step = Duration(milliseconds: 200);

  final StudioClient _core;

  SongNow? _now;
  int _chat = 0;
  List<Song> _songs = const <Song>[];
  final Stopwatch _since = Stopwatch();
  Timer? _tick;

  /// Пісня, яка грає чи стоїть на паузі.
  SongNow? get now => _now;

  /// Черга довкола неї, від давнішої; порожня — ядро її ще не сказало.
  List<Song> get songs =>
      _chat == _now?.chat ? List<Song>.unmodifiable(_songs) : const <Song>[];

  Song? get song {
    for (final Song song in songs) {
      if (song.id == _now?.id) {
        return song;
      }
    }
    return null;
  }

  bool get hasNext {
    final int? id = _now?.id;
    return id != null && songs.any((Song song) => song.id > id);
  }

  /// Грає чи ось-ось заграє.
  bool get isOn => _now != null && _now!.stage != SongStage.paused;

  bool _isNow(int chat, int id) => _now?.chat == chat && _now?.id == id;

  bool isPlaying(int chat, int id) => isOn && _isNow(chat, id);

  /// Просили, а звуку ще немає.
  bool isWaiting(int chat, int id) =>
      _isNow(chat, id) && _now!.stage == SongStage.loading;

  /// Місце пісні, мілісекунд від початку; `null` — вона не та, що зараз.
  int? positionOf(int chat, int id) => _isNow(chat, id) ? position : null;

  int get position => switch (_now) {
    null => 0,
    SongNow(stage: SongStage.playing, :final int at) =>
      at + _since.elapsedMilliseconds,
    SongNow(:final int at) => at,
  };

  void toggle(int chat, int id) {
    if (!_isNow(chat, id)) {
      _core.playSong(chat, id, from: 0);
    } else if (isOn) {
      _core.pauseMusic();
    } else {
      _core.resumeMusic();
    }
  }

  void next() => _core.nextSong();
  void previous() => _core.previousSong();
  void seek(int at) => _core.seekMusic(at);

  void close() {
    if (_now != null) {
      _core.closeMusic();
      _forget();
      notifyListeners();
    }
  }

  /// Повідомлень більше немає: видалене не грає, а в черзі його не видно.
  void gone(int chat, Iterable<int> ids) {
    if (_chat == chat) {
      _songs = _songs.where((Song song) => !ids.contains(song.id)).toList();
      notifyListeners();
    }
    if (ids.any((int id) => _isNow(chat, id))) {
      close();
    }
  }

  /// Чату [chat] більше немає, або він секретний і його закрито: назви пісні лишатись не мусить.
  void forget(int chat) {
    if (_now?.chat == chat) {
      close();
    }
  }

  void apply(StudioNews news) {
    switch (news) {
      case MusicChanged(:final SongNow? now):
        if (now == null) {
          _forget();
        } else {
          _now = now;
          _run(on: now.stage == SongStage.playing);
        }
        notifyListeners();
      case SongsChanged(:final int chat, :final List<Song> songs):
        _chat = chat;
        _songs = songs;
        notifyListeners();
      default:
    }
  }

  void _run({required bool on}) {
    _tick?.cancel();
    _since
      ..stop()
      ..reset();
    if (on) {
      _since.start();
      _tick = Timer.periodic(_step, (_) => notifyListeners());
    }
  }

  void _forget() {
    _now = null;
    _chat = 0;
    _songs = const <Song>[];
    _run(on: false);
  }

  @override
  void dispose() {
    if (_now != null) {
      _core.closeMusic();
    }
    _tick?.cancel();
    super.dispose();
  }
}
