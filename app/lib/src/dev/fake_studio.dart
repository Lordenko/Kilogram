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
}
