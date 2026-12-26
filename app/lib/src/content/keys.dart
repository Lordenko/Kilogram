import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/reaching.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import 'forwarded.dart' show ChatLinks;

/// Знак у кутку кнопки: що вона зробить, крім слова боту. `null` — нічого.
AppIcon? keyIcon(KeyKind kind) => switch (kind) {
  KeyKind.url || KeyKind.login => AppIcon.link,
  KeyKind.inline || KeyKind.peer => AppIcon.reply,
  KeyKind.copy => AppIcon.copy,
  KeyKind.phone => AppIcon.phone,
  KeyKind.place => AppIcon.folderTravel,
  KeyKind.poll => AppIcon.poll,
  KeyKind.person => AppIcon.contacts,
  KeyKind.app => AppIcon.fullscreen,
  KeyKind.pay => AppIcon.verifiedStar,
  KeyKind.game => AppIcon.folderGame,
  KeyKind.text || KeyKind.data || KeyKind.off => null,
};

/// Те саме словами: знака зчитувач екрана не бачить.
String keyLabel(AppLocalizations l10n, BotKey key) => switch (key.kind) {
  KeyKind.url => l10n.reachKeyUrl(key.text),
  KeyKind.login => l10n.reachKeyLogin(key.text),
  KeyKind.copy => l10n.reachKeyCopy(key.text),
  KeyKind.phone => l10n.reachKeyPhone(key.text),
  KeyKind.place => l10n.reachKeyPlace(key.text),
  _ => key.text,
};

/// Натиснути кнопку [at] повідомлення [id] чи клавіатури, яку воно принесло.
void pressKey(Reaching reach, int id, int at, BotKey key) => reach.press(
  id,
  at,
  // Решту вирішує ядро одразу: чекати нема на кого.
  waits: key.kind == KeyKind.data || key.kind == KeyKind.login,
);

/// Рядки кнопок бота однакової ширини: під повідомленням і замість клавіатури.
class KeyRows extends StatelessWidget {
  const KeyRows({
    required this.keys,
    required this.id,
    required this.reach,
    this.board = false,
    this.small = false,
    this.onPressed,
    super.key,
  });

  final BotKeys keys;

  /// Повідомлення, яке їх принесло.
  final int id;
  final Reaching reach;

  /// Клавіатура під полем, а не кнопки в розмові: інше тло й обхід клавішею Tab.
  final bool board;

  /// Не вищі, ніж треба для напису.
  final bool small;

  /// Кнопку натиснуто: відповідь покаже вже сам чат.
  final VoidCallback? onPressed;

  @override
  // Поле лишається в роботі: клац поза ним зняв би фокус, і набране далі пішло б у нікуди
  // (`AUDIT.md` U222).
  Widget build(BuildContext context) => TextFieldTapRegion(
    child: Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: board ? 6 : 4,
      children: <Widget>[
        for (final (int row, List<BotKey> keys) in this.keys.indexed)
          // Довгий напис робить вищим увесь ряд.
          IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: board ? 6 : 4,
              children: <Widget>[
                for (final (int column, BotKey key) in keys.indexed)
                  Expanded(child: _key(key, keyAt(this.keys, row, column))),
              ],
            ),
          ),
      ],
    ),
  );

  Widget _key(BotKey key, int at) => _KeyFace(
    face: key,
    waits: reach.isWaiting(id, at),
    board: board,
    small: small,
    onTap: key.kind == KeyKind.off
        ? null
        : () {
            onPressed?.call();
            pressKey(reach, id, at, key);
          },
  );
}

class _KeyFace extends StatelessWidget {
  const _KeyFace({
    required this.face,
    required this.waits,
    required this.board,
    required this.small,
    required this.onTap,
  });

  final BotKey face;
  final bool waits;
  final bool board;
  final bool small;
  final VoidCallback? onTap;

  static const double _height = 36;

  /// Наскільки кнопка під вказівником світліша чи темніша.
  static const double _lit = 0.12;

  /// Скільки місця з боків під знак у кутку.
  static const double _side = 16;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    // Пари кольорів, які перевірка дизайну вже звела.
    final (ColorRole back, ColorRole fore) = switch (face.look) {
      KeyLook.primary => (ColorRole.accentBg, ColorRole.accentFg),
      KeyLook.danger => (ColorRole.dangerFg, ColorRole.windowBg),
      KeyLook.success => (ColorRole.goodFg, ColorRole.windowBg),
      KeyLook.plain =>
        board
            ? (ColorRole.windowBgOver, ColorRole.windowFg)
            : (ColorRole.serviceBg, ColorRole.serviceFg),
    };
    final Color color = look.color(fore);
    final AppIcon? icon = keyIcon(face.kind);
    return Semantics(
      button: true,
      enabled: onTap != null,
      label: <String>[
        keyLabel(AppLocalizations.of(context), face),
        if (waits) AppLocalizations.of(context).chatLoading,
      ].join(', '),
      excludeSemantics: true,
      onTap: onTap,
      child: Material(
        color: look.color(back),
        borderRadius: BorderRadius.circular(
          look.metric(Metric.bubbleRadiusJoined),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          // У розмові клавіатура робить це з меню повідомлення.
          canRequestFocus: board,
          onTap: onTap,
          // Звичайна підсвітка — непрозоре світле тло, а напис тут буває білий.
          overlayColor: WidgetStatePropertyAll<Color>(
            color.withValues(alpha: _lit),
          ),
          child: ConstrainedBox(
            constraints: BoxConstraints(
              minHeight: small || !board ? _height : _height + 8,
            ),
            child: Stack(
              alignment: Alignment.center,
              children: <Widget>[
                Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: _side,
                    vertical: 6,
                  ),
                  child: Text(
                    face.text,
                    maxLines: board ? 2 : 1,
                    overflow: TextOverflow.ellipsis,
                    textAlign: TextAlign.center,
                    style: look.text(TextRole.button, fore),
                  ),
                ),
                if (waits)
                  Positioned(
                    right: 4,
                    top: 4,
                    child: SizedBox.square(
                      dimension: 10,
                      child: CircularProgressIndicator(
                        strokeWidth: 1.5,
                        color: color,
                      ),
                    ),
                  )
                else if (icon != null)
                  Positioned(
                    right: 4,
                    top: 4,
                    child: AppIconView(icon, color: color, size: 9),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Кнопки під бульбашкою [bubble]; без них — сама бульбашка.
Widget withKeys(
  BuildContext context,
  Message message, {
  required bool widens,
  required Widget bubble,
}) {
  final BotKeys keys = message.more.reach?.keys ?? const <List<BotKey>>[];
  final Reaching? reach = ChatLinks.of(context)?.chat.reach;
  return keys.isEmpty || reach == null
      ? bubble
      : _Under(
          widens: widens,
          children: <Widget>[
            bubble,
            ListenableBuilder(
              listenable: reach,
              builder: (BuildContext context, _) =>
                  KeyRows(keys: keys, id: message.id, reach: reach),
            ),
          ],
        );
}

/// Кнопки завширшки з бульбашку. Текстова ширшає до них сама, а картинка — ні: її ширину задають
/// слова повідомлення.
class _Under extends MultiChildRenderObjectWidget {
  const _Under({required this.widens, required super.children});

  final bool widens;

  @override
  _RenderUnder createRenderObject(BuildContext context) =>
      _RenderUnder(widens: widens);

  @override
  void updateRenderObject(BuildContext context, _RenderUnder object) =>
      object.widens = widens;
}

class _UnderData extends ContainerBoxParentData<RenderBox> {}

class _RenderUnder extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _UnderData>,
        RenderBoxContainerDefaultsMixin<RenderBox, _UnderData> {
  _RenderUnder({required this._widens});

  static const double _gap = 4;

  bool _widens;

  set widens(bool widens) {
    if (widens != _widens) {
      _widens = widens;
      markNeedsLayout();
    }
  }

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _UnderData) {
      child.parentData = _UnderData();
    }
  }

  @override
  void performLayout() {
    final RenderBox bubble = firstChild!;
    final RenderBox keys = lastChild!;
    final double most = constraints.maxWidth;
    BoxConstraints own = constraints.loosen();
    if (_widens) {
      final double wide = math.max(
        bubble.getMaxIntrinsicWidth(double.infinity),
        keys.getMaxIntrinsicWidth(double.infinity),
      );
      own = own.tighten(width: math.min(wide, most));
    }
    bubble.layout(own, parentUsesSize: true);
    final double width = bubble.size.width;
    keys.layout(BoxConstraints.tightFor(width: width), parentUsesSize: true);
    (bubble.parentData! as _UnderData).offset = Offset.zero;
    (keys.parentData! as _UnderData).offset = Offset(
      0,
      bubble.size.height + _gap,
    );
    size = constraints.constrain(
      Size(width, bubble.size.height + _gap + keys.size.height),
    );
  }

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);
}
