import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../../chats/faces.dart';
import '../../content/emoji.dart';
import '../../core/chats.dart';
import '../generated.dart';
import '../look.dart';
import 'app_icon.dart';
import 'online_dot.dart';
import 'picture_painter.dart';

/// Що на аватарі: фото, а доки його немає — літери.
@immutable
class AvatarFace {
  const AvatarFace({
    required this.letters,
    required this.colour,
    this.chat = 0,
    this.photo = 0,
    this.tapped = false,
    this.old = false,
    this.dot,
    this.emoji = 0,
  }) : icon = null;

  const AvatarFace.saved()
    : letters = '',
      colour = -1,
      chat = 0,
      photo = 0,
      tapped = false,
      old = false,
      dot = null,
      emoji = 0,
      icon = AppIcon.savedAvatar;

  /// Чат: у збереженого свій значок.
  factory AvatarFace.chat(
    int chat,
    ChatKind kind,
    String title, {
    int photo = 0,
    bool tapped = false,
    bool old = false,
    Tone? dot,
  }) => kind == ChatKind.saved
      ? const AvatarFace.saved()
      : AvatarFace(
          letters: initials(title),
          colour: peerColour(chat),
          chat: chat,
          photo: photo,
          tapped: tapped,
          old: old,
          dot: kind == ChatKind.person || kind == ChatKind.secret ? dot : null,
        );

  final String letters;

  /// Від 0 до 6.
  final int colour;
  final AppIcon? icon;

  /// Чиє фото і яке; 0 — немає.
  final int chat;
  final int photo;

  /// Людина прийшла саме до цього чату: фото — і з вимкненим автозавантаженням.
  final bool tapped;

  /// Номер — з минулого: фото відтоді могли змінити.
  final bool old;

  /// Емодзі замість кола: так позначають тему; 0 — немає.
  final int emoji;

  /// На якому тлі показувати крапку «у мережі»; `null` — не показувати.
  final Tone? dot;
}

/// Перші літери першого й останнього слова.
String initials(String title) {
  final List<String> words = title.trim().split(RegExp(r'\s+'));
  final String first = words.first.characters.take(1).toString();
  final String last = words.length > 1
      ? words.last.characters.take(1).toString()
      : '';
  return '$first$last'.toUpperCase();
}

/// Кольорів людей.
const int _colours = 7;

/// Колір людини, групи чи каналу — той самий, що в інших застосунках: остача їхнього власного
/// номера. Номер групи в ядрі від'ємний, номер каналу — ще й зі зсувом (Bot API).
int peerColour(int id) {
  const int channels = 1000000000000;
  final int bare = id >= 0
      ? id
      : id <= -channels
      ? -id - channels
      : -id;
  return bare % _colours;
}

/// Колір імені людини в групі.
ColorRole peerRole(int id) =>
    ColorRole.values[ColorRole.peer1.index + peerColour(id)];

/// Аватар: форму дає дизайн. Літера росте разом із колом, а не зі шрифтом системи.
class Avatar extends StatefulWidget {
  const Avatar({required this.face, required this.size, super.key});

  final AvatarFace face;
  final double size;

  @override
  State<Avatar> createState() => _AvatarState();
}

class _AvatarState extends State<Avatar> {
  Face? _photo;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _watch();
  }

  @override
  void didUpdateWidget(Avatar old) {
    super.didUpdateWidget(old);
    final AvatarFace face = widget.face;
    if (face.chat != old.face.chat ||
        face.photo != old.face.photo ||
        face.tapped != old.face.tapped) {
      _watch();
    }
  }

  void _watch() {
    final Faces? faces = FaceScope.of(context);
    final AvatarFace(:int chat, :int photo, :bool tapped, :bool old) =
        widget.face;
    final Face? now = faces == null || photo == 0
        ? null
        : faces.want(
            chat,
            photo,
            scale: MediaQuery.devicePixelRatioOf(context),
            tapped: tapped,
            old: old,
          );
    if (!identical(now, _photo)) {
      _photo?.removeListener(_turn);
      _photo = now?..addListener(_turn);
    }
  }

  void _turn() => setState(() {});

  @override
  void dispose() {
    _photo?.removeListener(_turn);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final AvatarFace(:int photo, :int chat, :Tone? dot, :int emoji) =
        widget.face;
    if (emoji != 0) {
      return SizedBox.square(
        dimension: widget.size,
        child: Center(
          child: EmojiFace(
            emoji,
            text: '',
            style: look.text(TextRole.title),
            side: widget.size * 0.8,
          ),
        ),
      );
    }
    final Widget face = switch (_photo?.of(photo)) {
      final ui.Image image => CustomPaint(
        size: Size.square(widget.size),
        painter: PicturePainter(image, radius: avatarRadius(look, widget.size)),
      ),
      null => _Letters(face: widget.face, size: widget.size),
    };
    return dot == null
        ? face
        : OnlineDot(chat: chat, size: widget.size, tone: dot, child: face);
  }
}

class _Letters extends StatelessWidget {
  const _Letters({required this.face, required this.size});

  final AvatarFace face;
  final double size;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final bool saved = face.icon != null;
    final Color fg = look.color(ColorRole.avatarFg);
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: <Color>[
            look.color(
              saved
                  ? ColorRole.avatarSaved
                  : ColorRole.values[ColorRole.avatar1.index + face.colour],
            ),
            look.color(
              saved
                  ? ColorRole.avatarSavedEnd
                  : ColorRole.values[ColorRole.avatar1End.index + face.colour],
            ),
          ],
        ),
        borderRadius: BorderRadius.circular(avatarRadius(look, size)),
      ),
      child: switch (face.icon) {
        final AppIcon icon => AppIconView(icon, color: fg, size: size * 0.55),
        null => Text(
          face.letters,
          textScaler: TextScaler.noScaling,
          style: look
              .text(TextRole.section, ColorRole.avatarFg)
              .copyWith(fontSize: size * 13 / 33),
        ),
      },
    );
  }
}

/// Радіус кутів аватара з боком [size].
double avatarRadius(Look look, double size) =>
    switch (look.choice(Metric.avatarShape)) {
      1 => size / 4,
      2 => 0,
      _ => size / 2,
    };
