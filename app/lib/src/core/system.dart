/// Що показувати про нове повідомлення поза вікном.
enum NotifyMode {
  off,

  /// «Нове повідомлення», без імені.
  plain,

  /// Ім'я чату. Тексту не буде й тоді.
  names,
}

/// Хто бачить, коли людина востаннє була в мережі.
enum LastSeen { everybody, contacts, nobody }

/// Приватність акаунта: так, як її знає сервер Telegram.
final class AccountPrivacy {
  const AccountPrivacy({
    required this.lastSeen,
    this.hasExceptions = false,
    this.hidesRead = false,
  });

  final LastSeen lastSeen;

  /// Чи є винятки, задані в іншому застосунку.
  final bool hasExceptions;

  /// Чи сховано час прочитання.
  final bool hidesRead;
}

/// Чому приватності не показано чи не змінено.
enum PrivacyFailure { offline, tooMany, other }

/// Чому проксі не записано.
enum ProxyFailure {
  /// Це не посилання на MTProxy.
  link,
  other,
}

/// Записаний проксі. Секрету ядро не каже: показувати його нема де.
final class ProxyServer {
  const ProxyServer({required this.host, required this.port, required this.on});

  final String host;
  final int port;

  /// Чи з'єднуємось через нього зараз.
  final bool on;
}
