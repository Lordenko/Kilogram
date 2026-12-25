import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../core/core_client.dart';

/// Хто зараз у мережі: люди за номером чату з ними (у секретного чату він свій), групи — числом.
/// Лише в пам'яті: інший акаунт чи блокування забувають це разом із `Chats`.
class People extends ChangeNotifier {
  /// «5 хвилин тому» саме собою старіє.
  static const Duration _minute = Duration(minutes: 1);

  final Map<int, Seen> _seen = <int, Seen>{};
  final Map<int, int> _crowds = <int, int>{};
  MeKnown? _me;
  Timer? _turn;

  /// Хто ми; `null` — ядро ще не сказало.
  MeKnown? get me => _me;

  /// Чи взяло новину.
  bool apply(SceneNews news) {
    switch (news) {
      case PeopleSeen(:final Map<int, Seen> seen):
        _seen.addAll(seen);
        _wait();
      case CrowdChanged():
        _crowds[news.chat] = news.online;
      case MeKnown():
        _me = news;
      default:
        return false;
    }
    notifyListeners();
    return true;
  }

  /// `null` — нічого не відомо.
  Seen? of(int chat) => switch (_seen[chat]) {
    // Нового слова сервер може й не сказати: до названої хвилини людина була, далі — ні.
    Seen(kind: PresenceKind.online, :final int at) when at <= _now => Seen(
      PresenceKind.offline,
      at,
    ),
    final Seen? seen => seen,
  };

  bool isOnline(int chat) => of(chat)?.kind == PresenceKind.online;

  /// Скільки учасників групи в мережі; 0 — невідомо.
  int crowdOf(int chat) => _crowds[chat] ?? 0;

  static int get _now => DateTime.now().millisecondsSinceEpoch ~/ 1000;

  /// Наступна мить, коли сказане стане неправдою.
  void _wait() {
    _turn?.cancel();
    final Iterable<int> ends = _seen.values
        .where((Seen seen) => seen.kind == PresenceKind.online)
        .map((Seen seen) => seen.at - _now)
        .where((int left) => left > 0);
    final int next = ends.fold(_minute.inSeconds, math.min);
    _turn = Timer(Duration(seconds: math.max(1, next)), () {
      notifyListeners();
      _wait();
    });
  }

  @override
  void dispose() {
    _turn?.cancel();
    super.dispose();
  }
}

/// Дає аватарам крапку «у мережі». Без нього крапок немає.
class PeopleScope extends InheritedWidget {
  const PeopleScope({required this.people, required super.child, super.key});

  final People people;

  static People? of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<PeopleScope>()?.people;

  @override
  bool updateShouldNotify(PeopleScope old) => !identical(people, old.people);
}
