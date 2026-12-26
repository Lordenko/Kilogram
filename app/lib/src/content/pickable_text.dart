import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../chats/chats.dart';
import '../chats/marks.dart';
import '../chats/text_pick.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../screens/chat_texts.dart' show captionOf;
import 'marked.dart' show markedEdges;
import 'scene.dart';

/// Слова повідомлення в показаному тексті: із назвою вмісту чи в альбомі вони не з самого початку.
@immutable
class TextSource {
  const TextSource(this.message, this.from);

  final Message message;

  /// Де в показаному тексті починається `message.text`.
  final int from;

  int get to => from + message.text.length;
}

/// Що в тексті бульбашки можна виділити й куди це записати.
@immutable
class Pickable {
  const Pickable._(this.pick, this.sources);

  final TextPick pick;
  final List<TextSource> sources;

  /// `null` — виділяти нема чого або копіювати звідси не можна.
  static Pickable? of(
    OpenChat? chat,
    Marked shown,
    Message message,
    List<AlbumPart> album,
  ) {
    if (chat == null || shown.isEmpty) {
      return null;
    }
    final List<TextSource> sources = <TextSource>[
      if (album.isEmpty)
        if (message.text.isNotEmpty && shown.text.endsWith(message.text))
          TextSource(message, shown.text.length - message.text.length),
    ];
    // Підписи альбому стоять так, як їх склав `albumCaption`: кожен із нового рядка.
    int from = 0;
    for (final AlbumPart part in album) {
      final String caption = captionOf(part.message);
      if (caption.isNotEmpty) {
        sources.add(TextSource(part.message, from));
        from += caption.length + 1;
      }
    }
    sources.removeWhere((TextSource one) => !chat.canCopy(one.message));
    return sources.isEmpty ? null : Pickable._(chat.texts, sources);
  }

  /// Чиї слова стоять на місці [at]; між ними — ті, що ближче.
  TextSource at(int at) => sources.lastWhere(
    (TextSource one) => one.from <= at,
    orElse: () => sources.first,
  );
}

/// Місце в абзаці ↔ місце в тексті: картинка замість емодзі займає в абзаці одну одиницю, хоч
/// яким довгим був сам емодзі.
@immutable
class TextPlaces {
  TextPlaces(Marked text, this._spans) : _edges = markedEdges(text);

  final List<InlineSpan> _spans;
  final List<int> _edges;

  int toText(int place) {
    int at = 0;
    for (int i = 0; i + 1 < _edges.length; i++) {
      final int size = _edges[i + 1] - _edges[i];
      final int shown = _spans[i] is WidgetSpan ? 1 : size;
      if (place <= at + shown) {
        return _edges[i] +
            (shown == size ? math.max(0, place - at) : (place > at ? size : 0));
      }
      at += shown;
    }
    return _edges.last;
  }

  int toPlace(int own) {
    int at = 0;
    for (int i = 0; i + 1 < _edges.length; i++) {
      final int size = _edges[i + 1] - _edges[i];
      final int shown = _spans[i] is WidgetSpan ? 1 : size;
      if (own <= _edges[i + 1]) {
        return at +
            (shown == size
                ? math.max(0, own - _edges[i])
                : (own > _edges[i] ? 1 : 0));
      }
      at += shown;
    }
    return at;
  }
}

/// Текст, який виділяють мишею: тягнути — фрагмент, двічі — слово, тричі — усе повідомлення.
///
/// Не `SelectionArea`: та виділяла б через сусідні бульбашки, копіювала б своїм меню повз правила
/// чату, а для цитати потрібне точне місце в тексті повідомлення.
class PickableText extends StatefulWidget {
  const PickableText({
    required this.pickable,
    required this.places,
    required this.child,
    super.key,
  });

  final Pickable pickable;
  final TextPlaces places;

  /// Один абзац.
  final Widget child;

  @override
  State<PickableText> createState() => _PickableTextState();
}

class _PickableTextState extends State<PickableText> {
  final GlobalKey _paint = GlobalKey();

  /// Виділене з початку жесту: слово лишається цілим, куди б далі не тягнули.
  (TextSource, int, int)? _begun;
  (int, int)? _shown;

  @override
  void initState() {
    super.initState();
    widget.pickable.pick.addListener(_onPick);
    _shown = _now;
  }

  @override
  void didUpdateWidget(PickableText old) {
    super.didUpdateWidget(old);
    if (old.pickable.pick != widget.pickable.pick) {
      old.pickable.pick.removeListener(_onPick);
      widget.pickable.pick.addListener(_onPick);
    }
    _shown = _now;
  }

  @override
  void dispose() {
    widget.pickable.pick.removeListener(_onPick);
    super.dispose();
  }

  /// Виділене в цьому тексті — місцями абзацу.
  (int, int)? get _now {
    final PickedText? picked = widget.pickable.pick.now;
    if (picked == null) {
      return null;
    }
    for (final TextSource source in widget.pickable.sources) {
      if (source.message.id == picked.message.id) {
        return (
          widget.places.toPlace(source.from + picked.start),
          widget.places.toPlace(source.from + picked.end),
        );
      }
    }
    return null;
  }

  void _onPick() {
    if (_now != _shown) {
      setState(() => _shown = _now);
    }
  }

  /// Межі тексту під точкою екрана: порожні, ціле слово чи все повідомлення — за числом клацань.
  (int, int)? _under(Offset global, int clicks) {
    final RenderParagraph? paragraph =
        (_paint.currentContext?.findRenderObject() as _RenderPicked?)
            ?.paragraph;
    if (paragraph == null) {
      return null;
    }
    final TextPosition position = paragraph.getPositionForOffset(
      paragraph.globalToLocal(global),
    );
    if (clicks == 2) {
      final TextRange word = paragraph.getWordBoundary(position);
      return (widget.places.toText(word.start), widget.places.toText(word.end));
    }
    final int at = widget.places.toText(position.offset);
    return (at, at);
  }

  void _begin(Offset global, int clicks) {
    final (int from, int to)? under = _under(global, clicks);
    if (under == null) {
      return;
    }
    final TextSource source = widget.pickable.at(under.$1);
    _begun = clicks >= 3
        ? (source, source.from, source.to)
        : (source, under.$1, under.$2);
    _extend(under);
  }

  void _drag(Offset global, int clicks) {
    if (_under(global, clicks) case final (int, int) under) {
      _extend(under);
    }
  }

  void _extend((int, int) to) {
    if (_begun case (
      final TextSource source,
      final int from,
      final int until,
    )) {
      widget.pickable.pick.select(
        source.message,
        math.max(math.min(from, to.$1), source.from) - source.from,
        math.min(math.max(until, to.$2), source.to) - source.from,
      );
    }
  }

  @override
  Widget build(BuildContext context) => MouseRegion(
    cursor: SystemMouseCursors.text,
    child: RawGestureDetector(
      excludeFromSemantics: true,
      gestures: <Type, GestureRecognizerFactory>{
        // Лише миша: дотиком текст гортають, а довгий дотик відкриває меню.
        TapAndPanGestureRecognizer:
            GestureRecognizerFactoryWithHandlers<TapAndPanGestureRecognizer>(
              () => TapAndPanGestureRecognizer(
                supportedDevices: const <PointerDeviceKind>{
                  PointerDeviceKind.mouse,
                },
              )..dragStartBehavior = DragStartBehavior.down,
              (TapAndPanGestureRecognizer drag) => drag
                ..onTapDown = (TapDragDownDetails down) {
                  _begin(down.globalPosition, down.consecutiveTapCount);
                }
                ..onDragUpdate = (TapDragUpdateDetails move) {
                  _drag(move.globalPosition, move.consecutiveTapCount);
                },
            ),
      },
      child: _Picked(
        key: _paint,
        range: _shown,
        color: Look.of(context).color(ColorRole.select),
        child: widget.child,
      ),
    ),
  );
}

/// Виділене — кольором під літерами.
class _Picked extends SingleChildRenderObjectWidget {
  const _Picked({
    required this.range,
    required this.color,
    required super.child,
    super.key,
  });

  final (int, int)? range;
  final Color color;

  @override
  _RenderPicked createRenderObject(BuildContext context) =>
      _RenderPicked(range, color);

  @override
  void updateRenderObject(BuildContext context, _RenderPicked box) => box
    ..range = range
    ..color = color;
}

class _RenderPicked extends RenderProxyBox {
  _RenderPicked(this._range, this._color);

  (int, int)? _range;
  Color _color;

  set range((int, int)? range) {
    if (range != _range) {
      _range = range;
      markNeedsPaint();
    }
  }

  set color(Color color) {
    if (color != _color) {
      _color = color;
      markNeedsPaint();
    }
  }

  RenderParagraph? get paragraph {
    RenderParagraph? found;
    void look(RenderObject at) {
      if (at is RenderParagraph) {
        found ??= at;
      } else {
        at.visitChildren(look);
      }
    }

    visitChildren(look);
    return found;
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (_range case (final int start, final int end) when start < end) {
      if (paragraph case final RenderParagraph text) {
        final Paint paint = Paint()..color = _color;
        final Offset at =
            offset + text.localToGlobal(Offset.zero, ancestor: this);
        for (final TextBox box in text.getBoxesForSelection(
          TextSelection(baseOffset: start, extentOffset: end),
          boxHeightStyle: ui.BoxHeightStyle.max,
        )) {
          context.canvas.drawRect(box.toRect().shift(at), paint);
        }
      }
    }
    super.paint(context, offset);
  }
}
