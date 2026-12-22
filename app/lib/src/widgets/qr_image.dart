import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

/// QR-код, модулі якого порахувало ядро. Завжди чорний на білому: світлий на темному частина
/// камер не читає.
class QrImage extends StatelessWidget {
  const QrImage({
    required this.side,
    required this.modules,
    required this.label,
    super.key,
  });

  static const double _size = 240;

  final int side;

  /// Рядками, від старшого біта; 1 — темний.
  final Uint8List modules;

  /// Для зчитувача екрана.
  final String label;

  @override
  Widget build(BuildContext context) => Semantics(
    label: label,
    image: true,
    child: Center(
      child: CustomPaint(
        size: const Size.square(_size),
        painter: _QrPainter(side, modules),
      ),
    ),
  );
}

class _QrPainter extends CustomPainter {
  const _QrPainter(this.side, this.modules);

  /// Біле поле довкола, модулів: стільки вимагає стандарт.
  static const int _quiet = 4;

  final int side;
  final Uint8List modules;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = Colors.white);
    final double module = size.width / (side + 2 * _quiet);
    // Без згладжування: інакше між сусідніми модулями видно світлі шви.
    final Paint dark = Paint()
      ..color = Colors.black
      ..isAntiAlias = false;
    for (int i = 0; i < side * side && i ~/ 8 < modules.length; i++) {
      if (modules[i ~/ 8] >> (7 - i % 8) & 1 == 1) {
        final Offset corner = Offset(
          (_quiet + i % side) * module,
          (_quiet + i ~/ side) * module,
        );
        canvas.drawRect(corner & Size.square(module), dark);
      }
    }
  }

  @override
  bool shouldRepaint(_QrPainter old) => !identical(old.modules, modules);
}
