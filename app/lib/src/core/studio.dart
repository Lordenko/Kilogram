/// Медіа понад перегляд: автозавантаження за видом чату, обрізання відео, кружечок і музика. Те
/// саме, що `kg_ipc::studio`; лише показуване (інваріант 17).
library;

import 'dart:typed_data';
import 'dart:ui' show Rect;

/// Команди про це. Відповідь — [StudioNews].
abstract interface class StudioClient {
  /// Що забирати без натиску. Відповідь — [LoadsChanged].
  void setLoads(LoadRules rules);

  /// Вибране фото [place] без правок і великим. Відповідь — `OriginShown`.
  void showOrigin(int place);

  /// Змінити вибране фото [place]; `null` — повернути, яким було. Відповідь — `PickedPicture`, а
  /// без пікселів — не вийшло, і фото лишилось попереднім.
  void editPicked(int place, PhotoChange? change);

  /// Лишити від вибраного відео [place] мілісекунди від [from] до [to]. Відповідь —
  /// [PickedTrimmed], а за нею `PickedPicture` з новою обкладинкою.
  void trimPicked(int place, {required int from, required int to});
}

/// Правка вибраного фото. Міряється в пікселях того, що дало [StudioClient.showOrigin], уже
/// віддзеркаленого й повернутого, — саме в такому порядку.
final class PhotoChange {
  const PhotoChange({
    required this.flip,
    required this.quarters,
    required this.frame,
    this.ink,
  });

  final bool flip;

  /// Чвертей за стрілкою.
  final int quarters;

  /// Що лишити; цілі пікселі.
  final Rect frame;

  /// Намальоване: RGBA, помножене на прозорість, завбільшки з рамку.
  final Uint8List? ink;
}

/// Який файл забирати, доки людина на нього не натиснула.
enum LoadLimit {
  nothing(0),
  mib1(1 << 20),
  mib5(5 << 20),
  mib20(20 << 20),
  any(-1);

  const LoadLimit(this.bytes);

  /// Найбільший; -1 — без межі.
  final int bytes;
}

/// Чати, у кожних з яких своє правило.
enum LoadPlace { people, groups, channels }

/// Що забирати без натиску. Загальний вимикач сильніший.
final class LoadRules {
  const LoadRules({
    this.people = LoadLimit.any,
    this.groups = LoadLimit.any,
    this.channels = LoadLimit.any,
  });

  /// Люди, боти, секретні чати й «Збережене».
  final LoadLimit people;
  final LoadLimit groups;
  final LoadLimit channels;

  LoadLimit of(LoadPlace place) => switch (place) {
    LoadPlace.people => people,
    LoadPlace.groups => groups,
    LoadPlace.channels => channels,
  };

  LoadRules having(LoadPlace place, LoadLimit limit) => LoadRules(
    people: place == LoadPlace.people ? limit : people,
    groups: place == LoadPlace.groups ? limit : groups,
    channels: place == LoadPlace.channels ? limit : channels,
  );
}

/// Вибраний файл, який програвач показує перед надсиланням, має адресу `(pickedChat, котрий)`:
/// `kg_ipc::PICKED`.
const int pickedChat = -0x7fffffffffffffff;

/// Відрізок відео: мілісекунди, скільки це байтів і чи це воно все.
typedef FilmPart = ({int from, int to, int size, bool whole});

sealed class StudioNews {
  const StudioNews();
}

/// Що забирається без натиску: те, що діє.
final class LoadsChanged extends StudioNews {
  const LoadsChanged(this.rules);

  final LoadRules rules;
}

/// Відповідь на [StudioClient.trimPicked]; без [part] — не вийшло, і відео лишилось попереднім.
final class PickedTrimmed extends StudioNews {
  const PickedTrimmed(this.place, this.part);

  final int place;

  /// Починається з кадру, який розкодовується сам, тож раніше, ніж просили.
  final FilmPart? part;
}
