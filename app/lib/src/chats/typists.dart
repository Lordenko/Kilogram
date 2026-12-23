import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/talk.dart';

/// Хто де набирає. Кінця сервер може й не сказати, тож кожен зникає сам.
class Typists extends ChangeNotifier {
  final Map<(int, int), Map<int, _Typist>> _rooms =
      <(int, int), Map<int, _Typist>>{};

  void apply(TypingChanged event) {
    final (int, int) room = (event.chat, event.topic);
    _drop(room, event.who);
    if (event.act != TypingAct.nothing) {
      _rooms.putIfAbsent(room, () => <int, _Typist>{})[event.who] = _Typist(
        event,
        Timer(TypingChanged.lasts, () {
          _drop(room, event.who);
          notifyListeners();
        }),
      );
    }
    notifyListeners();
  }

  /// Хто набирає в темі [topic] чату [chat]; у списку чатів група з темами каже про всі одразу.
  List<TypingChanged> of(int chat, {int? topic}) => <TypingChanged>[
    for (final MapEntry<(int, int), Map<int, _Typist>> room in _rooms.entries)
      if (room.key.$1 == chat && (topic == null || room.key.$2 == topic))
        for (final _Typist typist in room.value.values) typist.event,
  ];

  /// Людина [who] вже написала; 0 — той єдиний, хто в чаті є.
  void wrote(int chat, int who) {
    bool changed = false;
    for (final (int, int) room in _rooms.keys.toList()) {
      if (room.$1 == chat) {
        for (final int typist in _rooms[room]!.keys.toList()) {
          if (who == 0 || typist == who) {
            _drop(room, typist);
            changed = true;
          }
        }
      }
    }
    if (changed) {
      notifyListeners();
    }
  }

  void _drop((int, int) room, int who) {
    final Map<int, _Typist>? typists = _rooms[room];
    typists?.remove(who)?.timer.cancel();
    if (typists?.isEmpty ?? false) {
      _rooms.remove(room);
    }
  }

  @override
  void dispose() {
    for (final Map<int, _Typist> room in _rooms.values) {
      for (final _Typist typist in room.values) {
        typist.timer.cancel();
      }
    }
    super.dispose();
  }
}

class _Typist {
  const _Typist(this.event, this.timer);

  final TypingChanged event;
  final Timer timer;
}
