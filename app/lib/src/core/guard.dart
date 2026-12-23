/// Дія з поточним паролем, яку зробило ядро.
enum GuardDeed {
  passwordChanged,
  duressAdded,
  duressRemoved,
  hiddenCreated,

  /// Місце для резервного акаунта є: далі ядро покаже вхід у нього.
  reserveReady,

  /// Межу невдалих спроб послаблено.
  limitChanged,
}

/// Чому дії з паролем не зроблено.
enum GuardFailure {
  wrongPassword,
  tooEarly,
  tooShort,
  tooLong,
  forbidden,
  inUse,

  /// Місць немає або цей профіль так не вміє. Що саме — ядро не каже.
  unavailable,

  /// Спершу прибрати паролі-примуси.
  duressFirst,
  noSpace,

  /// Людина передумала: цей процес замінив той, у якому вона набирала пароль.
  closed,

  /// Решта — без подробиць (інваріант 8).
  other,
}

/// Чому з пристроями не вийшло.
enum DeviceFailure {
  offline,
  tooMany,

  /// Сервер дозволить це за добу після входу тут.
  tooFresh,
  other,
}

/// Пристрій, з якого ввійшли в акаунт. Рядки — від сервера, ядро їх почистило й обрізало.
final class Device {
  const Device({
    required this.id,
    this.current = false,
    this.unconfirmed = false,
    this.half = false,
    this.name = '',
    this.app = '',
    this.system = '',
    this.place = '',
    this.address = '',
    this.seen = 0,
  });

  final int id;

  /// Це він і є.
  final bool current;

  /// Нещодавній вхід, якого ніхто не підтвердив.
  final bool unconfirmed;

  /// Хмарного пароля там ще не ввели.
  final bool half;
  final String name;
  final String app;
  final String system;
  final String place;
  final String address;

  /// Коли востаннє був у мережі, Unix-час.
  final int seen;
}
