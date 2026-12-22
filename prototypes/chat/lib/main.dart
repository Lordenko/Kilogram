import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/widgets.dart';

import 'src/bubble.dart';
import 'src/history.dart';
import 'src/lists/center_list.dart';
import 'src/lists/chat_list.dart';
import 'src/scenarios.dart';

/// Запуск: `chat-prototype [циклів S1]`. Рядок JSON на сценарій — у stdout для
/// `measure.py`; там лише числа, повідомлення туди не потрапляють.
Future<void> main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  final History history = await History.load();
  final GlobalKey<_ScreenState> screen = GlobalKey<_ScreenState>();
  runApp(_Screen(key: screen, history));
  await WidgetsBinding.instance.waitUntilFirstFrameRasterized;
  // Вікно ще розкладається композитором: перші кадри після появи — не про список.
  await Future<void>.delayed(const Duration(seconds: 2));
  await Scenarios(
    history: history,
    open: (int id) => screen.currentState!.open(id),
    cycles: int.parse(args.firstOrNull ?? '3'),
    report: (Map<String, Object?> line) => stdout.writeln(jsonEncode(line)),
  ).run();
  await stdout.flush();
  exit(0);
}

class _Screen extends StatefulWidget {
  const _Screen(this.history, {super.key});

  final History history;

  @override
  State<_Screen> createState() => _ScreenState();
}

class _ScreenState extends State<_Screen> {
  GlobalKey<ChatListState<ChatList>>? _list;
  int _openAt = 0;

  ChatListState<ChatList> Function() open(int id) {
    final GlobalKey<ChatListState<ChatList>> list =
        GlobalKey<ChatListState<ChatList>>();
    setState(() {
      _list = list;
      _openAt = id;
    });
    return () => list.currentState!;
  }

  @override
  Widget build(BuildContext context) => WidgetsApp(
    color: const Color(0xff0d1117),
    debugShowCheckedModeBanner: false,
    textStyle: bubbleTextStyle,
    builder: (_, _) => ColoredBox(
      color: const Color(0xff0d1117),
      child: switch (_list) {
        final GlobalKey<ChatListState<ChatList>> list => CenterChatList(
          key: list,
          history: widget.history,
          openAt: _openAt,
        ),
        null => const SizedBox.expand(),
      },
    ),
  );
}
