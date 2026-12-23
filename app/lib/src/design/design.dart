/// Дизайн, яким його віддає `kg-theme`: уже перевірений список чисел. Порядок —
/// `crates/kg-theme/src/encode.rs`; назви — `generated.dart` тієї самої збірки.
library;

import 'dart:ui' show Color, FontWeight;

import 'generated.dart';

/// Властивість не задано.
const int notSet = -0x80000000;

/// Вузол дерева екрана.
final class Spec {
  const Spec(
    this.node, {
    required this.flex,
    required this.showIf,
    required this.hideIf,
    required this.cells,
    required this.children,
  });

  final DesignNode node;

  /// Частка вільного місця; 0 — скільки треба вмісту.
  final int flex;
  final DesignFlag? showIf;
  final DesignFlag? hideIf;
  final List<int> cells;
  final List<Spec> children;

  int? operator [](int at) => cells[at] == notSet ? null : cells[at];

  /// Розмір у пікселях.
  double? pixels(int at) => cells[at] == notSet ? null : cells[at] / 100;
}

/// Увесь вигляд: дві палітри, тексти, розміри, розкладка.
final class Design {
  const Design._({
    required this.light,
    required this.dark,
    required this.font,
    required this.sizes,
    required this.weights,
    required this.metrics,
    required this.screens,
  });

  factory Design.decode(List<int> cells) {
    final _Reader reader = _Reader(cells);
    final List<Color> light = reader.colors();
    final List<Color> dark = reader.colors();
    final String font = fontFamilies[reader.next()];
    final List<double> sizes = <double>[];
    final List<FontWeight> weights = <FontWeight>[];
    for (final TextRole _ in TextRole.values) {
      sizes.add(reader.next() / 100);
      weights.add(FontWeight(reader.next()));
    }
    final Design design = Design._(
      light: light,
      dark: dark,
      font: font,
      sizes: sizes,
      weights: weights,
      metrics: <int>[for (final Metric _ in Metric.values) reader.next()],
      screens: <Spec>[
        for (final DesignScreen _ in DesignScreen.values) reader.spec(),
      ],
    );
    if (!reader.isDone) {
      // Rust і Dart різних збірок: показати що-небудь було б гірше.
      throw const FormatException();
    }
    return design;
  }

  /// Вбудований: з нього починається застосунок і до нього вертається. Не `static final`: гаряче
  /// перезавантаження міняє константу, а обчисленого вже не чіпає (F202).
  static Design get standard => _standard.of(standardDesign);

  /// Вигляд екрана блокування: від дизайну людини й від теми системи не залежить.
  static Design get lock => _lock.of(lockDesign);

  static final _BuiltIn _standard = _BuiltIn();
  static final _BuiltIn _lock = _BuiltIn();

  final List<Color> light;
  final List<Color> dark;
  final String font;
  final List<double> sizes;
  final List<FontWeight> weights;

  /// Числа, помножені на 100, прапорці й номери.
  final List<int> metrics;
  final List<Spec> screens;
}

/// Обчислене з константи — доти, доки константа та сама.
class _BuiltIn {
  List<int>? _from;
  late Design _design;

  Design of(List<int> cells) {
    if (!identical(_from, cells)) {
      _from = cells;
      _design = Design.decode(cells);
    }
    return _design;
  }
}

class _Reader {
  _Reader(this._cells);

  final List<int> _cells;
  int _at = 0;

  bool get isDone => _at == _cells.length;

  int next() => _cells[_at++];

  List<Color> colors() => <Color>[
    for (int i = 0; i < colorSlots; i++) Color(next() & 0xFFFFFFFF),
  ];

  Spec spec() {
    final DesignNode node = DesignNode.values[next()];
    final int flex = next();
    final DesignFlag? showIf = _flag();
    final DesignFlag? hideIf = _flag();
    final int children = next();
    return Spec(
      node,
      flex: flex,
      showIf: showIf,
      hideIf: hideIf,
      cells: <int>[for (int i = 0; i < node.cells; i++) next()],
      children: <Spec>[for (int i = 0; i < children; i++) spec()],
    );
  }

  DesignFlag? _flag() {
    final int flag = next();
    return flag == notSet ? null : DesignFlag.values[flag];
  }
}
