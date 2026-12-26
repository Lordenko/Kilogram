import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

import '../chats/marks.dart';
import '../core/talk.dart';
import '../design/generated.dart';
import '../design/look.dart';
import 'emoji.dart';

/// Кольори, яких оформлення не бере зі стилю тексту: у бульбашці й у полі вони різні.
typedef MarkColors = ({Color link, Color mono, Color quote});

MarkColors bubbleMarks(Look look, Tone tone) => (
  link: look.color(ColorRole.bubbleLink, tone),
  mono: look.color(ColorRole.bubbleMono, tone),
  quote: look.color(ColorRole.bubbleQuoteLine, tone),
);

/// Текст із позначками, порізаний на шматки однакового вигляду. [tap] каже, що робить натиск на
/// шматок; [composing] — слово, яке ще складає метод вводу. [pictures] — власні емодзі картинками: у
/// полі вводу їх немає, бо там картинка замість кількох символів збила б місце курсора.
List<InlineSpan> markedSpans(
  Marked text, {
  required TextStyle style,
  required MarkColors colors,
  required String monospace,
  bool hides = false,
  bool pictures = false,
  ui.TextRange composing = ui.TextRange.empty,
  GestureRecognizer? Function(Mark mark)? tap,
}) {
  final int length = text.text.length;
  final bool composes = composing.isValid && !composing.isCollapsed;
  if (text.marks.isEmpty && !composes) {
    return <InlineSpan>[TextSpan(text: text.text, style: style)];
  }
  final List<int> edges = <int>{
    0,
    length,
    for (final Mark mark in text.marks) ...<int>[
      mark.start.clamp(0, length),
      mark.end.clamp(0, length),
    ],
    if (composes) ...<int>[
      composing.start.clamp(0, length),
      composing.end.clamp(0, length),
    ],
  }.toList()..sort();
  return <InlineSpan>[
    for (int i = 0; i + 1 < edges.length; i++)
      _piece(
        text,
        edges[i],
        edges[i + 1],
        style: style,
        colors: colors,
        monospace: monospace,
        hides: hides,
        pictures: pictures,
        underlined:
            composes && composing.start <= edges[i] && edges[i] < composing.end,
        tap: tap,
      ),
  ];
}

InlineSpan _piece(
  Marked text,
  int from,
  int to, {
  required TextStyle style,
  required MarkColors colors,
  required String monospace,
  required bool hides,
  required bool pictures,
  required bool underlined,
  required GestureRecognizer? Function(Mark mark)? tap,
}) {
  final Color plain = style.color!;
  TextStyle look = style;
  final List<TextDecoration> lines = <TextDecoration>[
    if (underlined) TextDecoration.underline,
  ];
  GestureRecognizer? touch;
  GestureRecognizer? cover;
  bool hidden = false;
  int emoji = 0;
  for (final Mark mark in text.marks) {
    if (mark.start > from || mark.end < to) {
      continue;
    }
    switch (mark.kind) {
      case MarkKind.bold:
        look = look.copyWith(fontWeight: FontWeight.w700);
      case MarkKind.italic:
        look = look.copyWith(fontStyle: FontStyle.italic);
      case MarkKind.underline:
        lines.add(TextDecoration.underline);
      case MarkKind.strike:
        lines.add(TextDecoration.lineThrough);
      case MarkKind.code || MarkKind.pre:
        look = look.copyWith(fontFamily: monospace, color: colors.mono);
      case MarkKind.quote || MarkKind.foldedQuote:
        look = look.copyWith(backgroundColor: colors.quote.withAlpha(38));
      case MarkKind.spoiler:
        hidden = hides;
        look = look.copyWith(backgroundColor: plain.withAlpha(38));
      case MarkKind.emoji:
        // Порізане іншою позначкою лишається звичайним: пів картинки не буває.
        if (pictures && mark.start == from && mark.end == to) {
          emoji = mark.number;
        }
      case MarkKind.link ||
          MarkKind.person ||
          MarkKind.mention ||
          MarkKind.hashtag ||
          MarkKind.command ||
          MarkKind.url ||
          MarkKind.email ||
          MarkKind.phone ||
          MarkKind.cashtag ||
          MarkKind.card:
        look = look.copyWith(color: colors.link);
    }
    if (tap?.call(mark) case final GestureRecognizer own) {
      // Посилання під схованим відкрило б те, чого людина ще не бачить.
      if (mark.kind == MarkKind.spoiler) {
        cover = own;
      } else {
        touch = own;
      }
    }
  }
  if (lines.isNotEmpty) {
    look = look.copyWith(decoration: TextDecoration.combine(lines));
  }
  if (hidden) {
    // Прозорі літери лишають місця словам: відкрите не зсуває решти тексту.
    look = look.copyWith(
      color: plain.withAlpha(0),
      backgroundColor: plain.withAlpha(140),
      decoration: TextDecoration.none,
    );
  }
  touch = cover ?? touch;
  if (emoji != 0 && !hidden) {
    return WidgetSpan(
      alignment: PlaceholderAlignment.middle,
      child: EmojiFace(emoji, text: text.text.substring(from, to), style: look),
    );
  }
  return TextSpan(
    text: text.text.substring(from, to),
    style: look,
    recognizer: touch,
    mouseCursor: touch == null ? MouseCursor.defer : SystemMouseCursors.click,
  );
}

/// Чи веде мітка кудись: посилання, @ім'я, згадка.
bool leads(Mark mark) => switch (mark.kind) {
  MarkKind.link || MarkKind.url || MarkKind.mention || MarkKind.person => true,
  _ => false,
};

/// Текст повідомлення: сховане відкривається натиском, одразу все.
class MarkedText extends StatefulWidget {
  const MarkedText({
    required this.text,
    required this.style,
    required this.tone,
    this.onMark,
    super.key,
  });

  final Marked text;
  final TextStyle style;
  final Tone tone;

  /// Натиснуто мітку, що кудись веде: котра вона. `null` — вести нікуди.
  final ValueChanged<int>? onMark;

  @override
  State<MarkedText> createState() => _MarkedTextState();
}

class _MarkedTextState extends State<MarkedText> {
  late final TapGestureRecognizer _reveal = TapGestureRecognizer()
    ..onTap = () => setState(() => _open = true);
  bool _open = false;

  /// Натиски на мітки, за їхнім номером.
  final Map<int, TapGestureRecognizer> _links = <int, TapGestureRecognizer>{};

  @override
  void didUpdateWidget(MarkedText old) {
    super.didUpdateWidget(old);
    if (old.text.text != widget.text.text ||
        !sameMarks(old.text.marks, widget.text.marks)) {
      // Виправлене могло сховати вже інше, і слова для цього міняти не треба.
      _open = false;
      _forgetLinks();
    }
  }

  @override
  void dispose() {
    _reveal.dispose();
    _forgetLinks();
    super.dispose();
  }

  void _forgetLinks() {
    for (final TapGestureRecognizer link in _links.values) {
      link.dispose();
    }
    _links.clear();
  }

  GestureRecognizer? _tap(Mark mark) {
    if (mark.kind == MarkKind.spoiler) {
      return _open ? null : _reveal;
    }
    if (widget.onMark == null || !leads(mark)) {
      return null;
    }
    // Номер — у переліку самого повідомлення: за ним ядро й знаходить адресу.
    final int at = widget.text.marks.indexOf(mark);
    return _links.putIfAbsent(
      at,
      () => TapGestureRecognizer()..onTap = () => widget.onMark?.call(at),
    );
  }

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Text.rich(
      TextSpan(
        children: markedSpans(
          widget.text,
          style: widget.style,
          colors: bubbleMarks(look, widget.tone),
          monospace: look.text(TextRole.mono).fontFamily!,
          hides: !_open,
          pictures: true,
          tap: _tap,
        ),
      ),
      textWidthBasis: TextWidthBasis.longestLine,
      style: widget.style,
    );
  }
}
