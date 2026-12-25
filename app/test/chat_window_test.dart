import 'dart:math' as math;

import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/chats/chat_rows.dart';
import 'package:kilogram/src/chats/chat_window.dart';
import 'package:kilogram/src/core/core_client.dart';

Message _message(int id, {int was = 0, String text = ''}) =>
    Message(id: id, was: was, date: 0, text: text);

List<Message> _range(int first, int last) => <Message>[
  for (int id = first; id <= last; id++) _message(id),
];

History _part(
  HistoryPart part,
  List<Message> messages, {
  bool start = false,
  bool end = false,
  int at = 0,
}) => History(
  chat: 1,
  part: part,
  start: start,
  end: end,
  at: at,
  messages: messages,
);

ChatWindow _opened(
  int first,
  int last, {
  bool start = false,
  bool end = true,
  int at = 0,
}) => ChatWindow()
  ..add(
    _part(
      HistoryPart.opened,
      _range(first, last),
      start: start,
      end: end,
      at: at,
    ),
  );

List<int> _ids(ChatWindow window) => <int>[
  for (final Message m in window.messages) m.id,
];

void main() {
  test('unsent messages follow the sent ones, a smaller id is newer', () {
    final List<int> ids = <int>[-2, 5, -10, 1, -1]..sort(compareIds);
    expect(ids, <int>[1, 5, -1, -2, -10]);
  });

  group('what is held from the last time', () {
    ChatWindow held(int first, int last, {bool end = true}) =>
        _opened(first, last, end: end)
          ..pivot = 5
          ..held = true;

    test('asks for nothing and takes only its own', () {
      final ChatWindow window = held(1, 9, end: false);
      expect(window.askOlder(), isNull);
      expect(window.askNewer(), isNull);
      final ChatWindow whole = held(1, 9)
        ..put(<Message>[
          _message(12),
          _message(-1),
          _message(3, text: 'edited'),
        ]);
      expect(_ids(whole), <int>[1, 2, 3, 4, 5, 6, 7, 8, 9, -1]);
      expect(whole[3]?.text, 'edited');
    });

    test('is renewed around the same message', () {
      final ChatWindow window = held(1, 9);
      final int epoch = window.epoch;
      window.renew(_part(HistoryPart.opened, _range(4, 20)));
      expect(window.epoch, epoch);
      expect(window.pivot, 5);
      expect(window.held, isFalse);
      expect(_ids(window).first, 4);
      expect(window.askOlder(), 4);
      expect(window.askNewer(), 20);

      // Опору видалили: далі нею стає наступне.
      final ChatWindow other = held(1, 9)
        ..renew(_part(HistoryPart.opened, <Message>[_message(4), _message(7)]));
      expect(other.pivot, 7);
    });

    test('an answer about another place does not cover it', () {
      final ChatWindow window = held(1, 9);
      bool covers(
        int first,
        int last, {
        bool start = false,
        bool end = false,
      }) => window.isCoveredBy(
        _part(HistoryPart.opened, _range(first, last), start: start, end: end),
      );
      expect(covers(3, 8), isTrue);
      expect(covers(6, 8), isFalse);
      expect(covers(1, 4), isFalse);
      // Самого повідомлення вже немає, але край — ось він.
      expect(covers(6, 8, start: true), isTrue);
      expect(covers(1, 4, end: true), isTrue);
    });

    test('is empty at once when all of it is erased', () {
      final ChatWindow window = held(1, 3)..remove(<int>[1, 2, 3]);
      expect(window.held, isFalse);
      expect(window.isBlank, isTrue);
      expect(window.isLoading, isTrue);
    });
  });

  group('history', () {
    test('newer messages come before the unsent ones', () {
      final ChatWindow window = _opened(1, 5)..put(<Message>[_message(-1)]);
      window.add(
        _part(HistoryPart.newer, <Message>[
          ..._range(6, 8),
          _message(-1),
        ], end: true),
      );
      expect(_ids(window), <int>[1, 2, 3, 4, 5, 6, 7, 8, -1]);
      window.add(_part(HistoryPart.newer, _range(9, 10)));
      expect(_ids(window), <int>[for (int id = 1; id <= 10; id++) id]);
      expect(window.end, isFalse);
    });

    test('opened forgets the previous window', () {
      final ChatWindow window = _opened(1, 5);
      final int epoch = window.epoch;
      window.add(
        _part(HistoryPart.opened, _range(50, 60), start: true, at: 55),
      );
      expect(_ids(window), <int>[for (int id = 50; id <= 60; id++) id]);
      expect((window.start, window.end), (true, false));
      expect(window.pivot, 55);
      expect(window.epoch, greaterThan(epoch));
    });

    test('opened at the end or at a message that is gone', () {
      expect(_opened(1, 5).pivot, 5);
      final ChatWindow window = ChatWindow()
        ..add(
          _part(HistoryPart.opened, <Message>[_message(1), _message(9)], at: 4),
        );
      expect(window.pivot, 9);
      expect(_opened(1, 5, at: 100).pivot, 5);
    });

    test('an empty chat is not the same as one still loading', () {
      final ChatWindow empty = ChatWindow()
        ..add(_part(HistoryPart.opened, <Message>[], start: true, end: true));
      expect(empty.isLoading, isFalse);
      final ChatWindow loading = ChatWindow()
        ..add(_part(HistoryPart.opened, <Message>[], end: true));
      expect(loading.isLoading, isTrue);
      expect(loading.askOlder(), isNull, reason: 'the core is already loading');
      final int epoch = loading.epoch;
      loading.add(_part(HistoryPart.older, _range(1, 9), start: true));
      expect(loading.isLoading, isFalse);
      expect(loading.pivot, 9);
      expect(loading.epoch, greaterThan(epoch));
    });

    test('older and newer extend their own edge only', () {
      final ChatWindow window = _opened(10, 12, end: false)
        ..add(_part(HistoryPart.older, _range(7, 10), start: true));
      expect(_ids(window), <int>[7, 8, 9, 10, 11, 12]);
      expect((window.start, window.end), (true, false));
      window.add(_part(HistoryPart.newer, _range(12, 14), end: true));
      expect(_ids(window), <int>[7, 8, 9, 10, 11, 12, 13, 14]);
      expect((window.start, window.end), (true, true));
    });

    test('one request a side at a time', () {
      final ChatWindow window = _opened(10, 12, end: false);
      expect((window.askOlder(), window.askNewer()), (10, 12));
      expect((window.askOlder(), window.askNewer()), (null, null));
      window.add(_part(HistoryPart.older, _range(7, 9)));
      expect((window.askOlder(), window.askNewer()), (7, null));
      // Ядро ще шукає: просити те саме знову — нескінченне коло.
      window.add(_part(HistoryPart.older, <Message>[]));
      expect(window.askOlder(), isNull);
      window.forgetAsked();
      expect(window.askOlder(), 7);
      window.add(_part(HistoryPart.older, _range(1, 6), start: true));
      expect(window.askOlder(), isNull, reason: 'nothing is older');
    });
  });

  group('messages', () {
    test('a known one is replaced', () {
      final ChatWindow window = _opened(1, 3)
        ..put(<Message>[_message(2, text: 'new')]);
      expect(_ids(window), <int>[1, 2, 3]);
      expect(window[2]!.text, 'new');
    });

    test('a delivered one replaces the one that waited', () {
      final ChatWindow window = _opened(1, 3)
        ..put(<Message>[_message(-1), _message(-2)]);
      expect(_ids(window), <int>[1, 2, 3, -1, -2]);
      window.pivot = -2;
      window.put(<Message>[_message(4, was: -2)]);
      // Дійшло раніше за старше: стає перед тим, що ще чекає.
      expect(_ids(window), <int>[1, 2, 3, 4, -1]);
      expect(window.pivot, 4);
      window.put(<Message>[_message(5, was: -1)]);
      expect(_ids(window), <int>[1, 2, 3, 4, 5]);
    });

    test('a newer one is added only at the end of the chat', () {
      expect(_ids(_opened(1, 3)..put(_range(4, 5))), <int>[1, 2, 3, 4, 5]);
      expect(
        _ids(_opened(1, 3, end: false)..put(<Message>[_message(9)])),
        <int>[1, 2, 3],
      );
    });

    test('one inside the range takes its place, one outside is skipped', () {
      final ChatWindow window = ChatWindow()
        ..add(
          _part(HistoryPart.opened, <Message>[
            _message(5),
            _message(9),
          ], end: true),
        )
        ..put(<Message>[_message(7), _message(2)]);
      expect(_ids(window), <int>[5, 7, 9]);
      expect(window.pivot, 9);
    });

    test('unsent ones are hidden while newer messages are unknown', () {
      final ChatWindow window = _opened(1, 3, end: false)
        ..put(<Message>[_message(-1)]);
      expect(_ids(window), <int>[1, 2, 3]);
      window.add(
        _part(HistoryPart.newer, <Message>[
          _message(4),
          _message(-1),
        ], end: true),
      );
      expect(_ids(window), <int>[1, 2, 3, 4, -1]);
      window.add(
        _part(HistoryPart.opened, <Message>[_message(1), _message(-1)]),
      );
      expect(_ids(window), <int>[1]);
      expect(window.pivot, 1);
    });

    test('the first message of an empty chat', () {
      final ChatWindow window = ChatWindow()
        ..add(_part(HistoryPart.opened, <Message>[], start: true, end: true))
        ..put(<Message>[_message(-1)]);
      expect(_ids(window), <int>[-1]);
      expect(window.pivot, -1);
    });

    test('gone ones leave, the pivot moves to a neighbour', () {
      final ChatWindow window = _opened(1, 5)..pivot = 3;
      window.remove(<int>[1, 3, 77]);
      expect(_ids(window), <int>[2, 4, 5]);
      expect(window.pivot, 4);
      window.remove(<int>[4, 5]);
      expect(window.pivot, 2);
    });
  });

  group('the limit around the pivot', () {
    test('cuts the far edge and forgets that it was the edge', () {
      final ChatWindow window = _opened(1000, 1010, at: 1005)
        ..add(_part(HistoryPart.older, _range(100, 999), start: true));
      expect(_ids(window).first, 1005 - ChatWindow.side);
      expect((window.start, window.end), (false, true));
      expect(window.askOlder(), 1005 - ChatWindow.side);

      window
        ..pivot = 710
        ..put(<Message>[_message(1005, text: 'x')]);
      expect(_ids(window).last, 710 + ChatWindow.side);
      expect(window.end, isTrue, reason: 'nothing was cut yet');
      window
        ..pivot = 705
        ..put(<Message>[_message(1005, text: 'y')]);
      expect(_ids(window).last, 705 + ChatWindow.side);
      expect(window.end, isFalse);
      expect(window.askNewer(), 705 + ChatWindow.side);
    });

    test('unsent ones go together with the end', () {
      final ChatWindow window = _opened(1, 200, start: true)
        ..put(<Message>[_message(-1)])
        ..pivot = 1;
      expect(_ids(window).last, -1);
      window.put(_range(201, 400));
      expect(_ids(window).last, 1 + ChatWindow.side);
      expect(window.end, isFalse);
    });

    // Хоч би як гортали, вікно — шматок історії без пропусків і не довше за межу (AUDIT.md U13).
    test('holds under any sequence of events', () {
      final math.Random random = math.Random(1);
      final List<int> server = <int>[for (int id = 1; id <= 3000; id++) id];
      final ChatWindow window = _opened(1400, 1450, end: false, at: 1420);
      for (int step = 0; step < 2000; step++) {
        final List<int> ids = _ids(window);
        switch (random.nextInt(4)) {
          case 0:
            final int to = server.indexOf(ids.first);
            final int from = math.max(0, to - 50);
            window.add(
              _part(
                HistoryPart.older,
                server.sublist(from, to).map(_message).toList(),
                start: from == 0,
              ),
            );
          case 1:
            final int from = server.indexOf(ids.last) + 1;
            final int to = math.min(server.length, from + 50);
            window.add(
              _part(
                HistoryPart.newer,
                server.sublist(from, to).map(_message).toList(),
                end: to == server.length,
              ),
            );
          case 2:
            server.add(server.last + 1);
            window.put(<Message>[_message(server.last)]);
          case 3:
            window.pivot = ids[random.nextInt(ids.length)];
            continue;
        }
        final List<int> now = _ids(window);
        final int first = server.indexOf(now.first);
        expect(now, server.sublist(first, first + now.length));
        expect(window.start, first == 0);
        expect(window.end, now.last == server.last);
        expect(window.pivotIndex, lessThanOrEqualTo(ChatWindow.side));
        expect(
          now.length - 1 - window.pivotIndex,
          lessThanOrEqualTo(ChatWindow.side),
        );
      }
    });
  });

  group('chat rows', () {
    test('are asked with a spare, and again only when it runs out', () {
      final RowRange first = rowsToAsk(null, 0, 9)!;
      expect(first, (first: 0, count: 20));
      expect(rowsToAsk(first, 0, 9), isNull);
      expect(rowsToAsk(first, 4, 13), isNull);
      final RowRange next = rowsToAsk(first, 16, 25)!;
      expect(next, (first: 6, count: 30));
      expect(rowsToAsk(next, 16, 25), isNull);
      expect(rowsToAsk(next, 9, 18), isNotNull);
    });

    test('are never more than the core gives, however big the window', () {
      final RowRange huge = rowsToAsk(null, 500, 700)!;
      expect(huge.count, chatRowsMax);
      expect(rowsToAsk(huge, 500, 700), isNull, reason: 'no endless asking');
    });

    ChatList list(int first, int normal, int archived) => ChatList(
      first: first,
      total: 1000,
      rows: <ChatRow>[
        for (int n = 0; n < normal + archived; n++)
          ChatRow(
            chat: n,
            kind: ChatKind.person,
            title: '',
            archived: n >= normal,
          ),
      ],
    );

    test('know where the archive starts', () {
      expect(archiveStart(list(0, 5, 5), null), 5);
      expect(archiveStart(list(0, 0, 5), null), 0);
      expect(archiveStart(list(0, 5, 0), null), isNull);
      // Уся частина в архіві: межа десь вище, де саме — невідомо або вже бачили.
      expect(archiveStart(list(50, 0, 5), null), isNull);
      expect(archiveStart(list(50, 0, 5), 20), 20);
      expect(archiveStart(list(50, 5, 0), 60), 60);
      expect(archiveStart(list(50, 5, 0), 52), isNull, reason: 'it moved');
    });
  });
}
