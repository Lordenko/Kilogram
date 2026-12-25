import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../chats/chats.dart';
import '../core/core_client.dart';
import 'look.dart';

/// Повідомлення чату в його темі й шпалерах. Вдягнене — лише те, що лежить на тлі чату: шапка, поле
/// й список лишаються такими, як у дизайні.
class DressedChat extends StatefulWidget {
  const DressedChat({
    required this.chats,
    required this.chat,
    required this.child,
    super.key,
  });

  final Chats chats;
  final OpenChat chat;
  final Widget child;

  @override
  State<DressedChat> createState() => _DressedChatState();
}

class _DressedChatState extends State<DressedChat> {
  /// Який вигляд уже вдягали й що вийшло: зведення кольорів до читних коштує.
  (Look, DressChanged)? _from;
  Look? _look;

  Look _wear(Look look, DressChanged dress, Coat? coat, Wall? wall) {
    if (_from != (look, dress)) {
      _from = (look, dress);
      _look = look.wearing(
        (List<int> colors) =>
            widget.chats.dressColors(colors, coat: coat, wall: wall),
      );
    }
    return _look!;
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[
      widget.chat,
      widget.chats.wardrobe,
    ]),
    builder: (BuildContext context, Widget? child) {
      final Look look = Look.of(context);
      final DressChanged? dress = widget.chat.dress;
      final ChatTheme? theme = dress?.theme;
      final Coat? coat = look.brightness == Brightness.dark
          ? theme?.dark
          : theme?.light;
      final Wall? wall = dress?.wall ?? coat?.wall;
      if (wall != null) {
        final Size size = MediaQuery.sizeOf(context);
        widget.chats.wardrobe.want(
          wall,
          side: (size.longestSide * MediaQuery.devicePixelRatioOf(context))
              .ceil(),
        );
      }
      return LookScope(
        look: dress == null || dress.isPlain
            ? look
            : _wear(look, dress, coat, wall),
        child: WallScope(
          wall: wall,
          picture: wall == null ? null : widget.chats.wardrobe.pictureOf(wall),
          child: child!,
        ),
      );
    },
    child: widget.child,
  );
}

/// Шпалери для тла чату. `null` — тло дизайну.
class WallScope extends InheritedWidget {
  const WallScope({
    required this.wall,
    required this.picture,
    required super.child,
    super.key,
  });

  final Wall? wall;

  /// Фото чи його мініатюра; звільняє той, хто дав.
  final ui.Image? picture;

  static WallScope? of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<WallScope>();

  @override
  bool updateShouldNotify(WallScope old) =>
      !identical(wall, old.wall) || !identical(picture, old.picture);
}
