import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';

import 'design.dart';
import 'generated.dart';
import 'look.dart';
import 'parts/app_icon.dart';
import 'parts/avatar.dart';
import 'parts/icon_action.dart';
import 'parts/picture_painter.dart';

/// Дія кнопки дерева: іконку й підпис знає застосунок, а не дизайн.
@immutable
class PieceAction {
  const PieceAction({
    required this.icon,
    required this.tip,
    required this.run,
    this.dot = false,
  });

  final AppIcon icon;
  final String tip;

  /// `null` — зараз не можна.
  final VoidCallback? run;

  /// Крапка: там є що подивитись.
  final bool dot;
}

/// Чим екран наповнює своє дерево.
abstract class Pieces {
  const Pieces();

  Tone get tone => const Tone();

  bool flag(DesignFlag flag) => false;

  /// `null` — показувати нічого.
  String? text(DesignField field) => null;

  /// Вбудований віджет; `null` — зараз порожній, і місця він не займає.
  Widget? part(BuildContext context, DesignNode part) => null;

  PieceAction? action(DesignAction action) => null;

  /// Чий аватар.
  AvatarFace? get face => null;

  /// Поле, яке для зчитувача екрана — заголовок.
  DesignField? get heading => null;
}

/// Наповнення таблицями: для екранів, яких у дереві один, а не сотні.
class PartPieces extends Pieces {
  const PartPieces(
    this.parts, {
    this.texts = const <DesignField, String>{},
    this.flags = const <DesignFlag>{},
    this.actions = const <DesignAction, PieceAction>{},
    this.heading,
    this.face,
  });

  final Map<DesignNode, WidgetBuilder> parts;
  final Map<DesignField, String> texts;
  final Set<DesignFlag> flags;
  final Map<DesignAction, PieceAction> actions;

  @override
  final DesignField? heading;

  @override
  final AvatarFace? face;

  @override
  bool flag(DesignFlag flag) => flags.contains(flag);

  @override
  String? text(DesignField field) => texts[field];

  @override
  Widget? part(BuildContext context, DesignNode part) =>
      parts[part]?.call(context);

  @override
  PieceAction? action(DesignAction action) => actions[action];
}

/// Малює дерево дизайну. Перевіряти тут нічого: зламаного `kg-theme` не пропускає, а обов'язкове
/// вже є в дереві рівно раз.
class DesignView extends StatelessWidget {
  const DesignView({required this.screen, required this.pieces, super.key});

  final DesignScreen screen;
  final Pieces pieces;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return _Painter(
          context,
          look,
          pieces,
        ).node(look.design.screens[screen.index]) ??
        const SizedBox.shrink();
  }
}

class _Painter {
  const _Painter(this.context, this.look, this.pieces);

  final BuildContext context;
  final Look look;
  final Pieces pieces;

  static const List<Alignment> _places = <Alignment>[
    Alignment.topLeft,
    Alignment.topCenter,
    Alignment.topRight,
    Alignment.centerLeft,
    Alignment.center,
    Alignment.centerRight,
    Alignment.bottomLeft,
    Alignment.bottomCenter,
    Alignment.bottomRight,
  ];

  Color? _color(int? role) =>
      role == null ? null : look.color(ColorRole.values[role], pieces.tone);

  bool _shows(Spec spec) =>
      (spec.showIf == null || pieces.flag(spec.showIf!)) &&
      (spec.hideIf == null || !pieces.flag(spec.hideIf!));

  /// `null` — нічого не видно: проміжку довкола такого теж немає.
  Widget? node(Spec spec, {Axis? along}) {
    if (!_shows(spec)) {
      return null;
    }
    return switch (spec.node) {
      DesignNode.row => _flex(spec, Axis.horizontal),
      DesignNode.column => _flex(spec, Axis.vertical),
      DesignNode.stack => _stack(spec),
      DesignNode.pad => _wrap(
        spec,
        (Widget child) => Padding(
          padding: EdgeInsets.fromLTRB(
            spec.pixels(0) ?? 0,
            spec.pixels(1) ?? 0,
            spec.pixels(2) ?? 0,
            spec.pixels(3) ?? 0,
          ),
          child: child,
        ),
      ),
      DesignNode.size => _wrap(
        spec,
        (Widget child) => SizedBox(
          width: spec.pixels(0),
          height: spec.pixels(1),
          child: child,
        ),
      ),
      DesignNode.place => _wrap(
        spec,
        (Widget child) => Align(alignment: _places[spec[0] ?? 4], child: child),
      ),
      DesignNode.surface => _wrap(spec, (Widget child) {
        final double radius = spec.pixels(1) ?? 0;
        final BorderRadius corners = BorderRadius.circular(radius);
        final BoxBorder? border = switch (_color(spec[2])) {
          final Color color => Border.all(color: color),
          null => null,
        };
        // Колір, над ним картинка, над нею рамка: саме так рахує контраст `kg-theme`.
        // Обрізається лише картинка: у куті могла б стояти позначка секретного чату.
        return switch (look.picture(spec[3])) {
          null => DecoratedBox(
            decoration: BoxDecoration(
              color: _color(spec[0]),
              borderRadius: corners,
              border: border,
            ),
            child: child,
          ),
          final ui.Image image => DecoratedBox(
            decoration: BoxDecoration(
              color: _color(spec[0]),
              borderRadius: corners,
            ),
            child: CustomPaint(
              painter: PicturePainter(image, radius: radius),
              child: DecoratedBox(
                decoration: BoxDecoration(
                  borderRadius: corners,
                  border: border,
                ),
                child: child,
              ),
            ),
          ),
        };
      }),
      DesignNode.gap => SizedBox(
        width: along == Axis.horizontal ? spec.pixels(0) ?? 0 : null,
        height: along == Axis.vertical ? spec.pixels(0) ?? 0 : null,
      ),
      DesignNode.line => SizedBox(
        // Упоперек — на все місце; що воно скінченне, перевірив `kg-theme`.
        width: along == Axis.horizontal ? 1 : double.infinity,
        height: along == Axis.horizontal ? double.infinity : 1,
        child: ColoredBox(color: _color(spec[0])!),
      ),
      DesignNode.text => _text(spec),
      DesignNode.icon => AppIconView(
        AppIcon.values[spec[0]!],
        color: _color(spec[1]),
        size: spec.pixels(2),
      ),
      DesignNode.image => CustomPaint(
        size: Size(spec.pixels(1)!, spec.pixels(2)!),
        painter: switch (look.picture(spec[0])) {
          final ui.Image image => PicturePainter(
            image,
            radius: spec.pixels(3) ?? 0,
          ),
          null => null,
        },
      ),
      DesignNode.avatar => switch (pieces.face) {
        final AvatarFace face => Avatar(face: face, size: spec.pixels(0)!),
        null => null,
      },
      DesignNode.button => switch (pieces.action(
        DesignAction.values[spec[0]!],
      )) {
        final PieceAction action => IconAction(
          icon: action.icon,
          tip: action.tip,
          onPressed: action.run,
          dot: action.dot,
          color: ColorRole.values[spec[1]!],
          size: Size(spec.pixels(2) ?? 40, spec.pixels(3) ?? 40),
        ),
        null => null,
      },
      final DesignNode part => pieces.part(context, part),
    };
  }

  Widget? _wrap(Spec spec, Widget Function(Widget child) wrap) {
    final Widget? child = spec.children.isEmpty
        ? null
        : node(spec.children.first);
    return child == null ? null : wrap(child);
  }

  Widget? _text(Spec spec) {
    final DesignField field = DesignField.values[spec[0]!];
    final String? text = pieces.text(field);
    if (text == null) {
      return null;
    }
    final Widget line = Text(
      text,
      maxLines: (spec[3] ?? 100) ~/ 100,
      overflow: TextOverflow.ellipsis,
      textAlign: switch (spec[4]) {
        1 => TextAlign.center,
        2 => TextAlign.end,
        _ => TextAlign.start,
      },
      style: look.text(
        TextRole.values[spec[1]!],
        ColorRole.values[spec[2]!],
        pieces.tone,
      ),
    );
    return field == pieces.heading
        ? Semantics(header: true, child: line)
        : line;
  }

  Widget? _stack(Spec spec) {
    final List<Widget> children = <Widget>[
      for (final Spec child in spec.children) ?node(child),
    ];
    return children.isEmpty
        ? null
        : Stack(alignment: _places[spec[0] ?? 4], children: children);
  }

  Widget? _flex(Spec spec, Axis axis) {
    final List<Widget> children = <Widget>[
      for (final Spec child in spec.children)
        if (node(child, along: axis) case final Widget widget)
          child.flex == 0
              ? widget
              : Flexible(
                  // Текст бере не більше за свою частку, а решта — рівно її: позначки
                  // стоять одразу після назви, а не під краєм.
                  fit: child.node == DesignNode.text && child[4] == null
                      ? FlexFit.loose
                      : FlexFit.tight,
                  flex: child.flex,
                  child: widget,
                ),
    ];
    if (children.isEmpty) {
      return null;
    }
    return Flex(
      direction: axis,
      spacing: spec.pixels(0) ?? 0,
      mainAxisSize:
          (spec[2] ?? 0) != 0 ||
              spec.children.any((Spec child) => child.flex > 0)
          ? MainAxisSize.max
          : MainAxisSize.min,
      crossAxisAlignment: switch (spec[1]) {
        0 => CrossAxisAlignment.start,
        2 => CrossAxisAlignment.end,
        3 => CrossAxisAlignment.stretch,
        _ =>
          axis == Axis.horizontal
              ? CrossAxisAlignment.center
              : CrossAxisAlignment.start,
      },
      mainAxisAlignment: switch (spec[2]) {
        1 => MainAxisAlignment.center,
        2 => MainAxisAlignment.end,
        3 => MainAxisAlignment.spaceBetween,
        _ => MainAxisAlignment.start,
      },
      children: children,
    );
  }
}
