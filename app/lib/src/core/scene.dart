/// Вигляд і рух: хто в мережі, як вдягнений чат, що може рухатись. Те саме, що `kg_ipc::scene`;
/// лише показуване (інваріант 17).
library;

import 'dart:typed_data';

import 'core_client.dart';

/// Команди про вигляд. Відповідь — [SceneChanged], а на [setMotion] — [MotionChanged].
abstract interface class SceneClient {
  /// Що не мусить рухатись.
  void setMotion(MotionOff off);

  /// Згадку чи реакцію повідомлення [id] людина побачила.
  void sawStir(int chat, int id);

  /// З чого вибирати вигляд чату.
  void askOutfits();

  /// Тема чату; порожній [emoji] — без неї.
  void wearTheme(int chat, String emoji);

  /// Шпалери чату; 0 — без них. З [both] — і співрозмовникові: це вміє лише Premium.
  void hangWall(int chat, int wall, {required bool both});

  /// Фото шпалер, не більше за [side] пікселів екрана з довшої сторони.
  void showWall(int wall, {required int side});

  /// Кольори теми [colors] (по одному на місце палітри), вдягнені в [paint] і [wall]: усе, що лежить
  /// на чужих кольорах, лишається читним.
  List<int> dressColors(List<int> colors, {Coat? paint, Wall? wall});
}

/// Рух, який людина вимкнула. Обов'язкових індикаторів це не ховає: вони лише стоять (інваріант 14).
final class MotionOff {
  const MotionOff({
    this.all = false,
    this.stickers = false,
    this.emoji = false,
    this.chat = false,
    this.calls = false,
  });

  /// Нічого не рухається, хоч би що казали решта.
  final bool all;

  /// Стікери й GIF.
  final bool stickers;

  /// Реакції, що летять, і емодзі на весь чат.
  final bool emoji;

  /// Переходи, поява й зникнення.
  final bool chat;
  final bool calls;

  MotionOff copyWith({
    bool? all,
    bool? stickers,
    bool? emoji,
    bool? chat,
    bool? calls,
  }) => MotionOff(
    all: all ?? this.all,
    stickers: stickers ?? this.stickers,
    emoji: emoji ?? this.emoji,
    chat: chat ?? this.chat,
    calls: calls ?? this.calls,
  );

  @override
  bool operator ==(Object other) =>
      other is MotionOff &&
      other.all == all &&
      other.stickers == stickers &&
      other.emoji == emoji &&
      other.chat == chat &&
      other.calls == calls;

  @override
  int get hashCode => Object.hash(all, stickers, emoji, chat, calls);
}

enum PresenceKind {
  /// Невідомо чи дуже давно.
  unknown,
  online,
  offline,

  /// Точного часу людина не показує.
  recently,
  week,
  month,
}

/// Коли людину бачили в мережі.
final class Seen {
  const Seen(this.kind, [this.at = 0]);

  final PresenceKind kind;

  /// У мережі — до якого часу, пішла — коли, Unix; решті — 0.
  final int at;
}

/// Тло чату: кольори, а поверх — візерунок чи фото.
final class Wall {
  const Wall({
    this.id = 0,
    this.colors = const <int>[],
    this.turn = 0,
    this.depth = 0,
    this.pattern = false,
    this.photo = false,
    this.dark = false,
    this.blur = false,
    this.tinyWidth = 0,
    this.tinyHeight = 0,
    this.tiny,
  });

  /// 0 — лише кольори: просити нічого.
  final int id;

  /// Без прозорості, від одного до чотирьох; порожньо — є саме фото.
  final List<int> colors;

  /// Куди йде перехід двох кольорів, градусів.
  final int turn;

  /// Сила візерунка від −100 до 100.
  final int depth;
  final bool pattern;
  final bool photo;
  final bool dark;
  final bool blur;
  final int tinyWidth;
  final int tinyHeight;

  /// Мініатюра фото, RGBA; `null` — її немає.
  final Uint8List? tiny;
}

/// Тема чату в одній із двох яскравостей.
final class Coat {
  const Coat({
    required this.accent,
    this.bubble = const <int>[],
    required this.wall,
  });

  final int accent;

  /// Своя бульбашка: від жодного кольору до чотирьох.
  final List<int> bubble;
  final Wall wall;
}

final class ChatTheme {
  const ChatTheme({
    required this.emoji,
    required this.light,
    required this.dark,
  });

  /// За ним тему впізнають усі застосунки.
  final String emoji;
  final Coat light;
  final Coat dark;
}

/// Щось про вигляд; сам акаунт тут — той, що на екрані.
sealed class SceneNews {
  const SceneNews();
}

/// Коли бачили цих людей. Ядро каже про тих, кого показує вікно, і раніше за сам список чи чат.
final class PeopleSeen extends SceneNews {
  const PeopleSeen(this.seen);

  final Map<int, Seen> seen;
}

/// Скільки учасників групи в мережі; 0 — невідомо.
final class CrowdChanged extends SceneNews {
  const CrowdChanged(this.chat, this.online);

  final int chat;
  final int online;
}

/// Вигляд чату.
final class DressChanged extends SceneNews {
  const DressChanged(this.chat, {this.theme, this.wall, this.theirs = false});

  final int chat;
  final ChatTheme? theme;

  /// Важливіші за шпалери теми.
  final Wall? wall;

  /// Поставив співрозмовник: зняти їх людина може завжди.
  final bool theirs;

  bool get isPlain => theme == null && wall == null;
}

/// З чого вибирати вигляд.
final class OutfitsChanged extends SceneNews {
  const OutfitsChanged({
    this.loading = false,
    this.failed = false,
    this.themes = const <ChatTheme>[],
    this.walls = const <Wall>[],
  });

  final bool loading;
  final bool failed;
  final List<ChatTheme> themes;
  final List<Wall> walls;
}

/// Хто ми: номер, за яким просять фото, і номер самого фото (0 — немає).
final class MeKnown extends SceneNews {
  const MeKnown(this.chat, this.photo);

  final int chat;
  final int photo;
}

/// Фото шпалер.
final class WallArrived extends SceneNews {
  const WallArrived(this.wall, this.pixels);

  final int wall;
  final Pixels pixels;
}
