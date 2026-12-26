import '../core/core_client.dart';
import 'fake_chats.dart';

/// Медіа вигаданого ядра.
class FakeStudio implements StudioClient {
  FakeStudio(this._tell, this._record);

  final void Function(CoreEvent event) _tell;
  final void Function() _record;

  LoadRules loads = const LoadRules();

  @override
  void setLoads(LoadRules rules) {
    loads = rules;
    _tell(StudioChanged(LoadsChanged(rules)));
  }

  @override
  void showOrigin(int place) =>
      _tell(OriginShown(place, FakeChats.pixels(place + 1, 600)));

  /// Рамки й намальованого фейк не складає: видно лише, що фото стало іншим.
  @override
  void editPicked(int place, PhotoChange? change) => _tell(
    PickedPicture(
      FakeChats.pixels(place + (change == null ? 1 : 7), 200),
      place: place,
    ),
  );

  /// Камери фейк не має: лише час і гучність.
  @override
  void recordRound() => _record();

  SongNow? _now;
  final Stopwatch _since = Stopwatch();

  /// Три пісні, і та, яку просили, — середня.
  List<Song> _songs(int id) => <Song>[
    for (int i = 0; i < 3; i++)
      (id: id + i - 1, seconds: 180 + i, title: 'Гурт — Пісня ${i + 1}'),
  ];

  void _play(SongStage stage, {int? id, int? at}) {
    if (_now case final SongNow now) {
      final int played = now.stage == SongStage.playing
          ? _since.elapsedMilliseconds
          : 0;
      _since
        ..reset()
        ..start();
      _now = SongNow(
        chat: now.chat,
        id: id ?? now.id,
        stage: stage,
        at: at ?? now.at + played,
      );
      _tell(StudioChanged(MusicChanged(_now)));
    }
  }

  @override
  void playSong(int chat, int id, {required int from}) {
    _now = SongNow(chat: chat, id: id, stage: SongStage.loading, at: from);
    _play(SongStage.playing, at: from);
    _tell(StudioChanged(SongsChanged(chat, _songs(id))));
  }

  @override
  void pauseMusic() => _play(SongStage.paused);

  @override
  void resumeMusic() => _play(SongStage.playing);

  @override
  void nextSong() => _play(SongStage.playing, id: (_now?.id ?? 0) + 1, at: 0);

  @override
  void previousSong() =>
      _play(SongStage.playing, id: (_now?.id ?? 0) - 1, at: 0);

  @override
  void seekMusic(int at) => _play(_now?.stage ?? SongStage.paused, at: at);

  @override
  void closeMusic() {
    _now = null;
    _tell(const StudioChanged(MusicChanged(null)));
  }

  @override
  void trimPicked(int place, {required int from, int? to}) {
    final int end = to ?? 65000;
    // Як справжнє: початок — з опорного кадру, а він щосекунди.
    final int start = from - from % 1000;
    _tell(
      StudioChanged(
        PickedTrimmed(place, (
          from: start,
          to: end,
          size: (end - start) * 500,
          whole: from == 0 && end >= 65000,
        )),
      ),
    );
    _tell(PickedPicture(FakeChats.pixels(place + 3, 200), place: place));
  }
}
