import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

import 'photo.dart';
import 'rust/api.dart' as rust;

const Color _text = Color(0xffe6edf3);
const Color _dim = Color(0xff8b949e);
const Color _link = Color(0xff58a6ff);

/// Бульбашка із зашитою розкладкою: формату дизайну ще немає, а замірам потрібна лише її вага.
class Bubble extends StatelessWidget {
  const Bubble(this.message, {super.key});

  final rust.Message message;

  @override
  Widget build(BuildContext context) {
    final rust.PhotoSize? photo = message.photo;
    return Align(
      alignment: message.mine ? Alignment.centerRight : Alignment.centerLeft,
      child: Container(
        constraints: const BoxConstraints(maxWidth: 480),
        margin: const EdgeInsets.symmetric(horizontal: 12, vertical: 3),
        padding: const EdgeInsets.fromLTRB(12, 8, 12, 6),
        decoration: BoxDecoration(
          color: message.mine
              ? const Color(0xff1f3a5f)
              : const Color(0xff21262d),
          borderRadius: BorderRadius.circular(14),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            if (message.quote case final String quote) _Quote(quote),
            if (photo != null)
              ClipRRect(
                borderRadius: BorderRadius.circular(8),
                child: PhotoView(id: message.id, size: photo),
              ),
            if (message.animated) const _Animated(),
            if (message.text.isNotEmpty) _RichText(message),
            if (message.code case final String code) _Code(code),
            Text(
              '${message.minute ~/ 60}:'
              '${(message.minute % 60).toString().padLeft(2, '0')}',
              style: const TextStyle(color: _dim, fontSize: 11),
            ),
          ],
        ),
      ),
    );
  }
}

class _RichText extends StatefulWidget {
  const _RichText(this.message);

  final rust.Message message;

  @override
  State<_RichText> createState() => _RichTextState();
}

class _RichTextState extends State<_RichText> {
  final List<TapGestureRecognizer> _links = <TapGestureRecognizer>[];
  late final TextSpan _span = _build();

  @override
  void dispose() {
    for (final TapGestureRecognizer link in _links) {
      link.dispose();
    }
    super.dispose();
  }

  TextSpan _build() {
    final String text = widget.message.text;
    final List<TextSpan> spans = <TextSpan>[];
    int at = 0;
    for (final rust.Entity entity in widget.message.entities) {
      spans
        ..add(TextSpan(text: text.substring(at, entity.start)))
        ..add(_entity(text.substring(entity.start, entity.end), entity.kind));
      at = entity.end;
    }
    spans.add(TextSpan(text: text.substring(at)));
    return TextSpan(children: spans);
  }

  TextSpan _entity(String text, rust.EntityKind kind) {
    switch (kind) {
      case rust.EntityKind.bold:
        return TextSpan(
          text: text,
          style: const TextStyle(fontWeight: FontWeight.bold),
        );
      case rust.EntityKind.link:
        final TapGestureRecognizer link = TapGestureRecognizer()..onTap = () {};
        _links.add(link);
        return TextSpan(
          text: text,
          recognizer: link,
          mouseCursor: SystemMouseCursors.click,
          style: const TextStyle(color: _link),
        );
      case rust.EntityKind.spoiler:
        return TextSpan(
          text: text,
          style: const TextStyle(color: _dim, backgroundColor: _dim),
        );
    }
  }

  @override
  Widget build(BuildContext context) => Text.rich(_span);
}

class _Quote extends StatelessWidget {
  const _Quote(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Container(
    margin: const EdgeInsets.only(bottom: 6),
    padding: const EdgeInsets.only(left: 8),
    decoration: const BoxDecoration(
      border: Border(left: BorderSide(color: _link, width: 3)),
    ),
    child: Text(text, style: const TextStyle(color: _dim, fontSize: 13)),
  );
}

class _Code extends StatelessWidget {
  const _Code(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Container(
    margin: const EdgeInsets.only(top: 6),
    padding: const EdgeInsets.all(8),
    decoration: BoxDecoration(
      color: const Color(0xff0d1117),
      borderRadius: BorderRadius.circular(6),
    ),
    child: Text(
      text,
      style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
    ),
  );
}

/// Замість стікера TGS: щокадрове перемальовування такої самої площі.
class _Animated extends StatefulWidget {
  const _Animated();

  @override
  State<_Animated> createState() => _AnimatedState();
}

class _AnimatedState extends State<_Animated>
    with SingleTickerProviderStateMixin {
  late final AnimationController _turn = AnimationController(
    vsync: this,
    duration: const Duration(seconds: 2),
  )..repeat();

  @override
  void dispose() {
    _turn.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => RepaintBoundary(
    child: CustomPaint(
      size: const Size.square(160),
      painter: _AnimatedPainter(_turn),
    ),
  );
}

class _AnimatedPainter extends CustomPainter {
  _AnimatedPainter(this._turn) : super(repaint: _turn);

  final Animation<double> _turn;

  @override
  void paint(Canvas canvas, Size size) {
    final Paint paint = Paint()..color = const Color(0xfff0883e);
    canvas.translate(size.width / 2, size.height / 2);
    for (int petal = 0; petal < 8; petal++) {
      canvas
        ..save()
        ..rotate((_turn.value + petal / 8) * 2 * math.pi)
        ..drawOval(const Rect.fromLTWH(20, -8, 50, 16), paint)
        ..restore();
    }
  }

  @override
  bool shouldRepaint(_AnimatedPainter old) => old._turn != _turn;
}

/// Стиль тексту бульбашок.
const TextStyle bubbleTextStyle = TextStyle(
  color: _text,
  fontSize: 15,
  height: 1.35,
);
