/// Куди триває вхід.
enum Entering {
  nobody,

  /// Ще один свій акаунт.
  own,

  /// Той, який відкриє пароль-примус.
  reserve,
}

/// Що сталось з акаунтом.
enum AccountTrouble {
  /// Більше акаунтів не додати.
  full,

  /// Цей акаунт уже є.
  same,

  /// Сеанс завершили не тут.
  lost,
}

/// Акаунт у списку.
final class AccountRow {
  const AccountRow({
    required this.slot,
    required this.name,
    this.unread = 0,
    this.alert = false,
  });

  /// Номер, яким його просять показати. Живе до блокування.
  final int slot;
  final String name;

  /// Скільки чатів із непрочитаним.
  final int unread;

  /// Є новий вхід, якого ніхто не підтвердив.
  final bool alert;
}
