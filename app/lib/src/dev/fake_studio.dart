import '../core/core_client.dart';
import 'fake_chats.dart';

/// Медіа вигаданого ядра.
class FakeStudio implements StudioClient {
  FakeStudio(this._tell);

  final void Function(CoreEvent event) _tell;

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

  @override
  void trimPicked(int place, {required int from, required int to}) {
    // Як справжнє: початок — з опорного кадру, а він щосекунди.
    final int start = from - from % 1000;
    _tell(
      StudioChanged(
        PickedTrimmed(place, (
          from: start,
          to: to,
          size: (to - start) * 500,
          whole: from == 0 && to >= 65000,
        )),
      ),
    );
    _tell(PickedPicture(FakeChats.pixels(place + 3, 200), place: place));
  }
}
