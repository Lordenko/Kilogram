import 'dart:typed_data';

import '../rust/api/scene.dart' as rust;
import 'core_client.dart';

/// Команди про вигляд справжньому ядру.
class BridgeScene implements SceneClient {
  const BridgeScene();

  @override
  void setMotion(MotionOff off) => rust.setMotion(off: motionBits(off));

  @override
  void sawStir(int chat, int id) => rust.sawStir(chat: chat, id: id);

  @override
  void askOutfits() => rust.askOutfits();

  @override
  void wearTheme(int chat, String emoji) =>
      rust.wearTheme(chat: chat, emoji: emoji);

  @override
  void hangWall(int chat, int wall, {required bool both}) =>
      rust.hangWall(chat: chat, wall: wall, both: both);

  @override
  void showWall(int wall, {required int side}) =>
      rust.showWall(wall: wall, side: side);

  @override
  List<int> dressColors(List<int> colors, {Coat? paint, Wall? wall}) =>
      rust.dressColors(
        colors: colors,
        accent: paint?.accent,
        bubble: paint?.bubble ?? const <int>[],
        wall: wall == null
            ? null
            : rust.BackInfo(
                colors: Uint32List.fromList(wall.colors),
                depth: wall.pattern ? wall.depth : 0,
                photo: wall.photo,
              ),
      );
}

/// Біти `kg_ipc::motion_off`.
const int _all = 1;
const int _stickers = 1 << 1;
const int _emoji = 1 << 2;
const int _chat = 1 << 3;
const int _calls = 1 << 4;

int motionBits(MotionOff off) =>
    (off.all ? _all : 0) |
    (off.stickers ? _stickers : 0) |
    (off.emoji ? _emoji : 0) |
    (off.chat ? _chat : 0) |
    (off.calls ? _calls : 0);

MotionOff motionFrom(int bits) => MotionOff(
  all: bits & _all != 0,
  stickers: bits & _stickers != 0,
  emoji: bits & _emoji != 0,
  chat: bits & _chat != 0,
  calls: bits & _calls != 0,
);

/// Новина мосту для екранів; `null` — міст не сказав нічого.
CoreEvent? sceneEvent(rust.SceneInfo info) {
  if (info.motionOff case final int bits) {
    return MotionChanged(motionFrom(bits));
  }
  if (info.calm case final bool calm) {
    return CalmChanged(calm: calm);
  }
  final SceneNews? news = _sceneNews(info);
  return news == null ? null : SceneChanged(news);
}

SceneNews? _sceneNews(rust.SceneInfo info) {
  if (info.presence case final List<rust.PresenceInfo> people) {
    return PeopleSeen(<int, Seen>{
      for (final rust.PresenceInfo one in people)
        one.user: Seen(_kindFrom(one.kind), one.at),
    });
  }
  if (info.crowd case final rust.CrowdInfo crowd) {
    return CrowdChanged(crowd.chat, crowd.online);
  }
  if (info.dress case final rust.DressInfo dress) {
    return DressChanged(
      dress.chat,
      theme: switch (dress.theme) {
        final rust.ChatThemeInfo theme => _theme(theme),
        null => null,
      },
      wall: switch (dress.wall) {
        final rust.WallInfo wall => _wall(wall),
        null => null,
      },
      theirs: dress.theirs,
    );
  }
  if (info.outfits case final rust.OutfitsInfo outfits) {
    return OutfitsChanged(
      loading: outfits.loading,
      failed: outfits.failed,
      themes: outfits.themes.map(_theme).toList(growable: false),
      walls: outfits.walls.map(_wall).toList(growable: false),
    );
  }
  if (info.me case final rust.MeInfo me) {
    return MeKnown(me.chat, me.photo);
  }
  if (info.photo case final rust.WallPhotoInfo photo) {
    return WallArrived(
      photo.wall,
      Pixels(width: photo.width, height: photo.height, rgba: photo.rgba),
    );
  }
  return null;
}

PresenceKind _kindFrom(rust.PresenceKind kind) => switch (kind) {
  rust.PresenceKind.unknown => PresenceKind.unknown,
  rust.PresenceKind.online => PresenceKind.online,
  rust.PresenceKind.offline => PresenceKind.offline,
  rust.PresenceKind.recently => PresenceKind.recently,
  rust.PresenceKind.week => PresenceKind.week,
  rust.PresenceKind.month => PresenceKind.month,
};

ChatTheme _theme(rust.ChatThemeInfo theme) => ChatTheme(
  emoji: theme.emoji,
  light: _paint(theme.light),
  dark: _paint(theme.dark),
);

Coat _paint(rust.PaintInfo paint) =>
    Coat(accent: paint.accent, bubble: paint.bubble, wall: _wall(paint.wall));

Wall _wall(rust.WallInfo wall) => Wall(
  id: wall.id,
  colors: wall.colors,
  turn: wall.turn,
  depth: wall.depth,
  pattern: wall.pattern,
  photo: wall.photo,
  dark: wall.dark,
  blur: wall.blur,
  tinyWidth: wall.tinyWidth,
  tinyHeight: wall.tinyHeight,
  tiny: wall.tinyWidth == 0 ? null : wall.tiny,
);
