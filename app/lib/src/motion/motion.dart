import 'package:flutter/widgets.dart';

import '../core/scene.dart';

/// Скільки триває рух. Довше — людина чекає на вікно, а не дивиться на нього.
abstract final class Times {
  /// Чат, тема, папка.
  static const Duration slide = Duration(milliseconds: 240);

  /// Рядок стає на місце, повідомлення виростає.
  static const Duration row = Duration(milliseconds: 220);

  /// Кнопка, меню, дата, позначка.
  static const Duration pop = Duration(milliseconds: 160);

  /// Видалене розсипається.
  static const Duration dust = Duration(milliseconds: 600);

  /// Реакція летить.
  static const Duration flight = Duration(milliseconds: 420);

  /// Фото розгортається.
  static const Duration zoom = Duration(milliseconds: 200);

  /// Повідомлення піднімається з чату, а решта вікна розмивається.
  static const Duration lift = Duration(milliseconds: 200);
}

/// Що зараз може рухатись: вибір людини разом із проханням системи. Рух — оздоба: усе, що він
/// показує, видно й без нього (інваріант 14).
@immutable
class Motion {
  const Motion({this.off = const MotionOff(), this.calm = false});

  /// Без [MotionScope] — усе, якщо цього не забороняє система.
  factory Motion.of(BuildContext context) {
    final Motion motion = chosen(context);
    return MediaQuery.disableAnimationsOf(context) ? still : motion;
  }

  /// Те саме, але саме вибране: для екрана, де вибирають.
  static Motion chosen(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<MotionScope>()?.motion ??
      const Motion();

  static const Motion still = Motion(calm: true);

  final MotionOff off;

  /// Система просить менше руху.
  final bool calm;

  bool get none => calm || off.all;
  bool get stickers => !none && !off.stickers;
  bool get emoji => !none && !off.emoji;
  bool get chat => !none && !off.chat;
  bool get calls => !none && !off.calls;

  @override
  bool operator ==(Object other) =>
      other is Motion && other.off == off && other.calm == calm;

  @override
  int get hashCode => Object.hash(off, calm);
}

/// Каже всім під ним, що може рухатись, а готовим віджетам Flutter — тією мовою, яку вони знають.
class MotionScope extends InheritedWidget {
  const MotionScope._({required this.motion, required super.child});

  static Widget over(
    BuildContext context, {
    required Motion motion,
    required Widget child,
  }) {
    final MediaQueryData media = MediaQuery.of(context);
    return MotionScope._(
      motion: motion,
      child: MediaQuery(
        data: media.copyWith(
          disableAnimations: media.disableAnimations || motion.none,
        ),
        child: child,
      ),
    );
  }

  final Motion motion;

  @override
  bool updateShouldNotify(MotionScope old) => motion != old.motion;
}

/// Чи є кому дивитись: у згорнутому вікні кадрів немає, і рух скінчився б аж після повернення.
bool get isWatched => WidgetsBinding.instance.framesEnabled;
