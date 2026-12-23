/// Голосові, стікери й вибрані файли, якими їх віддає ядро. Те саме, що `kg_ipc::play` і
/// `kg_ipc::files`; лише показуване (інваріант 17).
library;

/// Чим медіа є для екрана.
enum MediaKind {
  /// Лише файл.
  file,

  /// Фото чи картинка.
  picture,

  /// Нерухомий стікер.
  sticker,

  /// Векторний стікер: у русі або одним кадром.
  vector,

  /// Відеостікер: лише в русі.
  clip,

  voice,
}

/// Голосове: те, що відомо й без файла.
final class Voice {
  const Voice({
    this.seconds = 0,
    this.wave = const <int>[],
    this.unheard = false,
  });

  /// Найвищий стовпчик хвилі (`LEVEL_MAX` у `kg-ipc`).
  static const int levelMax = 31;

  final int seconds;

  /// Стовпчики від 0 до [levelMax]; порожнє — відправник хвилі не дав.
  final List<int> wave;

  /// Ще не прослухано: чуже — нами, своє — співрозмовником.
  final bool unheard;
}

enum VoiceSpeed {
  usual(1),
  fast(1.5),
  twice(2);

  const VoiceSpeed(this.times);

  final double times;
}

/// Чому не грає чи не записується (`kg_ipc::PlayTrouble`).
enum PlayTrouble {
  /// Бракує пакета FFmpeg.
  noDecoder,

  /// Немає ні динаміків, ні мікрофона.
  noDevice,

  /// Записано замало.
  tooShort,
  gone,
  unreadable,
  noSpace,
  tooLarge,
  other,
}

/// Скільки показувати одноразове фото.
enum OnceLimit {
  /// Доки не закриють.
  view(0),
  three(3),
  ten(10),
  thirty(30);

  const OnceLimit(this.seconds);

  /// 0 — доки не закриють.
  final int seconds;
}

/// Скільки місця можна забраним фото й файлам.
enum CacheLimit {
  mib256(256 << 20),
  gib1(1 << 30),
  gib4(4 << 30),

  /// Скільки є в сховищі.
  whole(0);

  const CacheLimit(this.bytes);

  final int bytes;
}
