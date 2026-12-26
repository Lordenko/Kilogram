import '../core/core_client.dart';
import 'chats.dart';

/// Гортання фото й відео чату на все вікно.
extension Viewing on OpenChat {
  /// Сусіднє з [viewed]: [step] 1 — новіше, -1 — старіше. `null` — серед завантажених такого немає.
  /// Сховане під спойлером минаємо: показують його лише з натиску.
  Message? beside(int step) {
    final List<Message> all = window.messages;
    final int id = viewed?.id ?? 0;
    int at = all.indexWhere((Message message) => message.id == id);
    if (at < 0) {
      return null;
    }
    for (at += step; at >= 0 && at < all.length; at += step) {
      final Message message = all[at];
      final Media? file = message.sentFile;
      if (file != null &&
          file.opens &&
          file.kind != MediaKind.gif &&
          !pictures.isVeiled(message)) {
        return message;
      }
    }
    return null;
  }

  /// Чи варто просити ще: у той бік історія не скінчилась.
  bool hasMore(int step) => step < 0 ? !window.start : !window.end;

  void askBeside(int step) => step < 0 ? askOlder() : askNewer();

  /// Чи можна скопіювати показане. Одноразове сюди не відкривається взагалі (інваріант 15).
  bool canCopy(Message message) =>
      (message.sentFile?.picture ?? false) &&
      !message.protected &&
      // Без шапки не знаємо, чи можна звідси копіювати.
      !(info?.protected ?? true);
}
