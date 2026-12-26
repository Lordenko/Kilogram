import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

import '../chats/chat_rows.dart';
import '../core/core_client.dart';
import '../widgets/mouse_drag.dart';
import 'motion.dart';
import 'mover.dart';

/// Рядки списку чатів, що переїжджають на нове місце, і закріплені, які переставляють мишею.
///
/// Місце рядка в списку — завжди те, що сказало ядро; виняток один: переставлене рукою стоїть, де
/// його лишили, доки ядро не відповість.
class RowMoves {
  RowMoves(TickerProvider vsync, {required this._refresh, required this._order})
    : _mover = Mover(vsync);

  /// Скільки чекати на відповідь про новий порядок: сервер міг і відмовити.
  static const Duration _patience = Duration(seconds: 5);

  final Mover _mover;
  final VoidCallback _refresh;

  /// Новий порядок закріплених.
  final bool Function(List<int> chats) _order;

  double rowHeight = 0;
  bool lively = false;
  ChatList? _list;
  Map<int, int> _places = <int, int>{};

  /// Переставлені рукою: перший з них стоїть у списку на [_from].
  List<int>? _own;
  int _from = 0;
  Timer? _waits;

  /// Що зараз тримає рука, звідки взяла й на скільки посунула.
  int? _held;
  int _heldFrom = 0;
  double _by = 0;

  bool get isHolding => _held != null;

  /// Рядок на місці [index].
  ChatRow? at(ChatList list, int index) {
    final List<int>? own = _own;
    if (own == null || index < _from || index >= _from + own.length) {
      return rowAt(list, index);
    }
    return list.rows
        .where((ChatRow row) => row.chat == own[index - _from])
        .firstOrNull;
  }

  /// Де тепер рядок, який [wrap] позначив цим [key].
  int? indexOf(Key key) => switch (key) {
    ValueKey<(String, int)>(value: (_, final int chat)) => _places[chat],
    _ => null,
  };

  /// Де тепер цей чат; `null` — його не видно.
  int? placeOf(int? chat) => _places[chat];

  /// Список тепер такий: хто змінив місце, їде зі старого.
  void update(ChatList list) {
    final List<int>? own = _own;
    if (own != null && !identical(list, _list)) {
      final (int from, List<int> chats) = _pinsAround(list, own.first);
      final bool same =
          from == _from &&
          chats.toSet().containsAll(own) &&
          chats.length == own.length;
      if (!same || listEquals(chats, own) && _held == null) {
        // Закріпили чи відкріпили щось інше або ядро вже згодне: далі веде воно.
        _drop();
      }
    }
    _list = list;
    _settle(list);
  }

  void _settle(ChatList list) {
    final Map<int, int> places = <int, int>{
      for (int i = list.first; i < list.first + list.rows.length; i++)
        if (at(list, i) case final ChatRow row) row.chat: i,
    };
    if (lively && isWatched && _mover.rows.isNotEmpty) {
      for (final Object id in _mover.rows.keys.toList()) {
        final int? was = _places[id];
        final int? now = places[id];
        if (was != null && now != null && was != now && id != _held) {
          // Здалека їде лише останній екран: решти однаково не видно.
          final double by = ((was - now) * rowHeight).clamp(-600, 600);
          _mover.move(id, from: Offset(0, by));
        }
      }
    }
    _places = places;
  }

  Widget wrap(ChatRow row, Widget child) => MovingRow(
    key: ValueKey<(String, int)>(('row', row.chat)),
    mover: _mover,
    id: row.chat,
    child: row.pinned
        ? RawGestureDetector(
            excludeFromSemantics: true,
            gestures: <Type, GestureRecognizerFactory>{
              // Пальцем і тачпадом список гортають, а довгий дотик відкриває меню.
              _RowDrag: GestureRecognizerFactoryWithHandlers<_RowDrag>(
                _RowDrag.new,
                (_RowDrag drag) => drag
                  ..onStart = ((_) => _take(row.chat))
                  ..onUpdate = ((DragUpdateDetails to) => _drag(to.delta.dy))
                  ..onEnd = ((_) => _put())
                  ..onCancel = _put,
              ),
            },
            child: child,
          )
        : child,
  );

  /// Закріплені поруч із [chat], що стоять підряд, і місце першого.
  static (int, List<int>) _pinsAround(ChatList list, int chat) {
    final List<ChatRow> rows = list.rows;
    final int at = rows.indexWhere((ChatRow row) => row.chat == chat);
    if (at < 0) {
      return (0, const <int>[]);
    }
    bool isSame(ChatRow row) => row.pinned && row.archived == rows[at].archived;
    int from = at;
    while (from > 0 && isSame(rows[from - 1])) {
      from--;
    }
    return (
      list.first + from,
      <int>[
        for (final ChatRow row in rows.skip(from).takeWhile(isSame)) row.chat,
      ],
    );
  }

  void _take(int chat) {
    final ChatList? list = _list;
    if (list == null) {
      return;
    }
    if (_own?.contains(chat) != true) {
      final (int from, List<int> chats) = _pinsAround(list, chat);
      // Краю закріплених не видно: порядку всіх ми не знаємо, а не названих ядро відкріпило б.
      final int end = from + chats.length;
      final bool whole =
          (from == 0 || from > list.first) &&
          (end == list.total || end < list.first + list.rows.length);
      if (chats.length < 2 || !whole) {
        return;
      }
      _from = from;
      _own = chats;
    }
    _waits?.cancel();
    _held = chat;
    _heldFrom = _own!.indexOf(chat);
    _by = 0;
  }

  void _drag(double dy) {
    final int? held = _held;
    final List<int>? own = _own;
    if (held == null || own == null) {
      return;
    }
    _by += dy;
    final double top = (_heldFrom * rowHeight + _by).clamp(
      0,
      (own.length - 1) * rowHeight,
    );
    final int now = own.indexOf(held);
    final int next = (top / rowHeight).round().clamp(0, own.length - 1);
    if (next != now) {
      _own = own.toList()
        ..removeAt(now)
        ..insert(next, held);
      _settle(_list!);
      _refresh();
    }
    _mover.hold(held, Offset(0, top - next * rowHeight));
  }

  void _put() {
    final int? held = _held;
    final List<int>? own = _own;
    if (held == null || own == null) {
      return;
    }
    _held = null;
    _mover.release(held, glides: lively);
    if (own.indexOf(held) == _heldFrom) {
      _drop();
    } else if (_order(own)) {
      _waits = Timer(_patience, _giveUp);
    } else {
      _giveUp();
    }
  }

  /// Згоди немає: порядок знову той, що в ядра.
  void _giveUp() {
    _drop();
    if (_list case final ChatList list) {
      _settle(list);
    }
    _refresh();
  }

  void _drop() {
    _waits?.cancel();
    _waits = null;
    if (_held case final int held) {
      _mover.release(held, glides: false);
      _held = null;
    }
    _own = null;
  }

  /// Рух вимкнули: усе — на місцях.
  void still() => _mover.stop();

  void dispose() {
    _waits?.cancel();
    _mover.dispose();
  }
}

/// Клац тремкою рукою — ще не перетягування; убік той самий рядок тягнуть у папку.
class _RowDrag extends VerticalDragGestureRecognizer {
  _RowDrag()
    : super(
        supportedDevices: const <PointerDeviceKind>{PointerDeviceKind.mouse},
      );

  @override
  bool hasSufficientGlobalDistanceToAccept(
    PointerDeviceKind pointerDeviceKind,
    double? deviceTouchSlop,
  ) => globalDistanceMoved.abs() > mouseSlop;
}
