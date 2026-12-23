import 'package:flutter/foundation.dart';

import 'chats.dart';

/// Чий це дизайн.
enum DesignKind { standard, contrast, own }

/// Чому діє саме цей дизайн.
enum DesignState {
  /// Його лишила людина.
  kept,

  /// Він на пробі: без згоди людини ядро поверне попередній.
  trial,

  /// З ним упало вікно: діє стандартний, доки людина не вирішить.
  paused,
}

/// Що не так у файлі дизайну. Слова — англійською, з `kg-theme`: їх читає й нейронка.
@immutable
class DesignProblem {
  const DesignProblem({
    required this.pointer,
    required this.line,
    required this.expected,
    required this.got,
  });

  /// JSON Pointer; порожній — увесь файл.
  final String pointer;

  /// 0 — не про місце у файлі.
  final int line;
  final String expected;
  final String got;
}

/// Файл дизайну після перевірки в `kg-theme`.
@immutable
class DesignFile {
  const DesignFile({
    this.kind = DesignKind.own,
    this.name = '',
    this.text = '',
    this.cells = const <int>[],
    this.pictures = const <Pixels>[],
    this.problems = const <DesignProblem>[],
    this.retry = '',
  });

  static const DesignFile standard = DesignFile(kind: DesignKind.standard);

  final DesignKind kind;

  /// Назва від автора дизайну.
  final String name;

  /// Сам файл.
  final String text;

  /// Перевірений дизайн числами; порожньо — не прийнято або стандартний.
  final List<int> cells;
  final List<Pixels> pictures;

  /// Помилки, а в прийнятого — попередження.
  final List<DesignProblem> problems;

  /// Що сказати нейронці про помилки.
  final String retry;

  bool get isAccepted => cells.isNotEmpty;
}
