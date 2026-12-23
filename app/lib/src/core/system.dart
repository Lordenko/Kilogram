/// Що показувати про нове повідомлення поза вікном.
enum NotifyMode {
  off,

  /// «Нове повідомлення», без імені.
  plain,

  /// Ім'я чату. Тексту не буде й тоді.
  names,
}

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
