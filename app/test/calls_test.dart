import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/parts/avatar.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/call_view.dart';
import 'package:kilogram/src/screens/chat_texts.dart';
import 'package:kilogram/src/screens/chat_view.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/window_layer.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _chat = 900001;
const List<String> _emoji = <String>['🐶', '✂', '🚀', '🎲'];
final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

/// Фейк, що записує команди дзвінка: відповіді шле тест.
class _Core extends FakeCoreClient {
  _Core(CoreScreen first) : super(first: first);

  final List<String> commands = <String>[];

  List<String> take() {
    final List<String> taken = commands.toList();
    commands.clear();
    return taken;
  }

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) {}

  @override
  void openChat(int chat, {int at = 0}) {}

  @override
  void loadHistory(int chat, {required int from, required bool newer}) {}

  @override
  void dial(int chat, {required bool video}) =>
      commands.add('dial $chat $video');

  @override
  void answerCall({required bool video}) => commands.add('answer $video');

  @override
  void hangUp() => commands.add('hang up');

  @override
  void filming() => commands.add('filming');

  @override
  void setMicrophone({required bool on}) => commands.add('microphone $on');

  @override
  void setCamera({required bool on}) => commands.add('camera $on');

  @override
  void setCallDirect({required bool on}) => commands.add('direct $on');
}

Call _call(
  CallStage stage, {
  bool outgoing = true,
  bool video = false,
  CallEnd? end,
  Duration talked = Duration.zero,
  Gear microphone = Gear.on,
  Gear camera = Gear.off,
  bool speaker = true,
  bool theirMicrophone = true,
  bool theirCamera = false,
  bool direct = false,
  String name = 'Оля',
}) => Call(
  chat: _chat,
  name: name,
  stage: stage,
  outgoing: outgoing,
  video: video,
  end: end,
  talked: talked,
  emoji: stage.isTalk ? _emoji : const <String>[],
  direct: direct,
  microphone: microphone,
  camera: camera,
  speaker: speaker,
  theirMicrophone: theirMicrophone,
  theirCamera: theirCamera,
);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

Future<_Core> _start(WidgetTester tester, CoreScreen first) async {
  tester.platformDispatcher.localesTestValue = const <Locale>[Locale('en')];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core(first);
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await tester.pump();
  return core;
}

/// Відкритий чат із людиною чи кимось іще.
Future<_Core> _open(
  WidgetTester tester, {
  ChatKind kind = ChatKind.person,
  String title = 'Оля',
}) async {
  final _Core core = await _start(tester, const SessionScreen());
  await _emit(tester, core, const AccountChanged('Я'));
  await _emit(
    tester,
    core,
    ChatsChanged(
      ChatList(
        first: 0,
        total: 1,
        loading: false,
        rows: <ChatRow>[ChatRow(chat: _chat, kind: kind, title: title)],
      ),
    ),
  );
  await tester.tap(find.text(chatTitle(_l10n, kind, title)));
  await tester.pump();
  await _emit(
    tester,
    core,
    ChatChanged(
      ChatInfo(chat: _chat, kind: kind, title: title, canWrite: true),
    ),
  );
  await _emit(
    tester,
    core,
    const HistoryLoaded(
      History(
        chat: _chat,
        part: HistoryPart.opened,
        start: true,
        end: true,
        messages: <Message>[],
      ),
    ),
  );
  expect(find.byType(ChatView), findsOneWidget);
  core.take();
  return core;
}

Finder get _layer => find.byType(WindowLayer);
Finder _tip(String label) => find.byTooltip(label);

Future<void> _press(WidgetTester tester, String label) async {
  await tester.tap(_tip(label));
  await tester.pump();
}

/// Runner: які `Texture` у нього просили показати й сховати.
List<String> _runner(WidgetTester tester) {
  final List<String> asked = <String>[];
  for (final (String whose, int texture) in <(String, int)>[
    ('theirs', 5),
    ('ours', 6),
  ]) {
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      MethodChannel('kilogram/call/$whose'),
      (MethodCall call) async {
        asked.add('${call.method} $whose');
        return call.method == 'show' ? texture : null;
      },
    );
  }
  return asked;
}

void main() {
  testWidgets('a person can be called from the chat', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _press(tester, _l10n.callVoice);
    expect(core.take(), <String>['dial $_chat false']);
    await _emit(tester, core, CallChanged(_call(CallStage.dialing)));
    expect(_layer, findsOneWidget);
    expect(find.text(_l10n.callDialing), findsOneWidget);
    await _emit(tester, core, CallChanged(_call(CallStage.ringing)));
    expect(find.text(_l10n.callRinging), findsOneWidget);
    await _press(tester, _l10n.callHangUp);
    expect(core.take(), <String>['hang up']);
    await _emit(
      tester,
      core,
      CallChanged(_call(CallStage.ended, end: CallEnd.hungUp)),
    );
    expect(find.text(_l10n.callEnded), findsOneWidget);
    // Чим закінчилось, видно кілька секунд, і подзвонити знову можна одразу після.
    await tester.pump(const Duration(seconds: 5));
    await tester.pump();
    expect(_layer, findsNothing);
    await _press(tester, _l10n.callVideo);
    expect(core.take(), <String>['dial $_chat true']);
  });

  testWidgets('only a living person can be called', (
    WidgetTester tester,
  ) async {
    for (final (ChatKind kind, String title) in <(ChatKind, String)>[
      (ChatKind.group, 'Група'),
      (ChatKind.bot, 'Бот'),
      (ChatKind.saved, ''),
      (ChatKind.person, ''),
    ]) {
      await _open(tester, kind: kind, title: title);
      expect(_tip(_l10n.callVoice), findsNothing, reason: '$kind $title');
      await tester.pumpWidget(const SizedBox());
    }
  });

  testWidgets('an incoming call does not take the focus from the message', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await tester.enterText(find.byType(MessageField), 'half a mess');
    await _emit(
      tester,
      core,
      CallChanged(_call(CallStage.incoming, outgoing: false, video: true)),
    );
    expect(_layer, findsNothing);
    expect(find.textContaining(_l10n.callIncomingVideo), findsOneWidget);
    expect(find.textContaining('Оля ·'), findsOneWidget);
    final EditableText field = tester.widget(
      find.descendant(
        of: find.byType(MessageField),
        matching: find.byType(EditableText),
      ),
    );
    expect(field.focusNode.hasFocus, isTrue);
    // Поки дзвонять, другого дзвінка не почати.
    await tester.tap(_tip(_l10n.callVoice), warnIfMissed: false);
    expect(core.take(), isEmpty);
    await _press(tester, _l10n.callDecline);
    expect(core.take(), <String>['hang up']);
    await _press(tester, _l10n.callAnswerVideo);
    expect(core.take(), <String>['answer true']);
    expect(_layer, findsOneWidget);
    await _emit(
      tester,
      core,
      CallChanged(_call(CallStage.connecting, outgoing: false)),
    );
    expect(find.text(_l10n.callConnecting), findsOneWidget);
    expect(_tip(_l10n.callAnswer), findsNothing);
  });

  testWidgets('a talk shows its time, its emoji and what the core says', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _press(tester, _l10n.callVoice);
    core.take();
    await _emit(
      tester,
      core,
      CallChanged(
        _call(
          CallStage.talking,
          talked: const Duration(minutes: 1, seconds: 5),
          direct: true,
        ),
      ),
    );
    expect(find.text('1:05'), findsOneWidget);
    expect(find.text('🐶 ✂\uFE0F 🚀 🎲'), findsOneWidget);
    expect(find.text(_l10n.callEmojiHint), findsOneWidget);
    expect(find.text(_l10n.callDirectNote), findsOneWidget);
    // Кнопка сама нічого не міняє: лише відповідь ядра.
    await _press(tester, _l10n.callMicrophoneOff);
    expect(core.take(), <String>['microphone false']);
    expect(_tip(_l10n.callMicrophoneOff), findsOneWidget);
    await _emit(
      tester,
      core,
      CallChanged(
        _call(
          CallStage.talking,
          microphone: Gear.off,
          camera: Gear.broken,
          speaker: false,
          theirMicrophone: false,
        ),
      ),
    );
    expect(_tip(_l10n.callMicrophoneOn), findsOneWidget);
    expect(find.textContaining(_l10n.callCameraBroken), findsOneWidget);
    expect(find.textContaining(_l10n.callSpeakerBroken), findsOneWidget);
    expect(find.textContaining(_l10n.callTheirMicrophoneOff), findsOneWidget);
    expect(find.text(_l10n.callDirectNote), findsNothing);
    await _press(tester, _l10n.callMicrophoneOn);
    // Камера, якої немає, вимикається, а не вмикається ще раз.
    await _press(tester, _l10n.callCameraOff);
    expect(core.take(), <String>['microphone true', 'camera false']);
  });

  testWidgets('a living window says so while our own camera is on', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _press(tester, _l10n.callVoice);
    Future<List<String>> after(Call call) async {
      await _emit(tester, core, CallChanged(call));
      core.take();
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 1));
      return core.take();
    }

    expect(await after(_call(CallStage.talking, camera: Gear.on)), <String>[
      'filming',
      'filming',
    ]);
    expect(
      await after(_call(CallStage.talking, theirCamera: true)),
      isEmpty,
      reason: 'their camera is not ours',
    );
    expect(await after(_call(CallStage.talking, camera: Gear.broken)), isEmpty);
    expect(
      await after(_call(CallStage.ended, end: CallEnd.hungUp, camera: Gear.on)),
      isEmpty,
    );
  });

  testWidgets('a call shows the photo of the one who is called', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _emit(
      tester,
      core,
      const ChatChanged(
        ChatInfo(
          chat: _chat,
          kind: ChatKind.person,
          title: 'Оля',
          canWrite: true,
          more: ChatMore(photo: 7),
        ),
      ),
    );
    await _press(tester, _l10n.callVoice);
    await _emit(tester, core, CallChanged(_call(CallStage.dialing)));
    final AvatarFace face = tester
        .widget<Avatar>(
          find.descendant(of: _layer, matching: find.byType(Avatar)),
        )
        .face;
    expect((face.chat, face.photo), (_chat, 7));
  });

  testWidgets('chats stay at hand during a call', (WidgetTester tester) async {
    final _Core core = await _open(tester);
    await _press(tester, _l10n.callVoice);
    await _emit(tester, core, CallChanged(_call(CallStage.talking)));
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(_layer, findsNothing);
    expect(find.byType(CallButtons), findsOneWidget);
    expect(
      tester.getSize(find.byType(CallBar)).width,
      tester.getSize(find.byType(KilogramApp)).width,
    );
    await tester.tap(find.textContaining('Оля ·'));
    await tester.pump();
    expect(_layer, findsOneWidget);
    core.take();
  });

  testWidgets('pictures live only as long as the cameras', (
    WidgetTester tester,
  ) async {
    final List<String> runner = _runner(tester);
    final _Core core = await _open(tester);
    await _press(tester, _l10n.callVideo);
    final Call seen = _call(
      CallStage.talking,
      camera: Gear.on,
      theirCamera: true,
      direct: true,
    );
    await _emit(tester, core, CallChanged(seen));
    expect(find.byType(Texture), findsNothing);
    await _emit(
      tester,
      core,
      const CallFrameChanged(ours: false, width: 640, height: 360),
    );
    await _emit(
      tester,
      core,
      const CallFrameChanged(ours: true, width: 480, height: 640),
    );
    // Інший розмір — та сама `Texture`.
    await _emit(
      tester,
      core,
      const CallFrameChanged(ours: false, width: 320, height: 180),
    );
    await tester.pump();
    expect(runner, <String>['show theirs', 'show ours']);
    final Iterable<int> shown = tester
        .widgetList<Texture>(find.byType(Texture))
        .map((Texture texture) => texture.textureId);
    expect(shown, unorderedEquals(<int>[5, 6]));
    expect(find.text('Оля'), findsWidgets);
    // Відео не ховає того, що співрозмовник бачить адресу.
    expect(find.text(_l10n.callDirectNote), findsOneWidget);
    runner.clear();
    await _emit(
      tester,
      core,
      CallChanged(_call(CallStage.talking, camera: Gear.on)),
    );
    expect(runner, <String>['hide theirs']);
    expect(find.byType(Texture), findsOneWidget);
    await _emit(tester, core, const LockScreen());
    await tester.pump();
    expect(runner, <String>['hide theirs', 'hide ours']);
    expect(find.byType(Texture), findsNothing);
  });

  testWidgets('every ending has its words', (WidgetTester tester) async {
    final _Core core = await _open(tester);
    final Set<String> seen = <String>{};
    for (final (CallEnd end, bool outgoing) in <(CallEnd, bool)>[
      for (final CallEnd end in CallEnd.values) (end, true),
      (CallEnd.missed, false),
    ]) {
      await _emit(
        tester,
        core,
        CallChanged(_call(CallStage.ended, end: end, outgoing: outgoing)),
      );
      final Text status = tester.widget(find.textContaining('Оля ·'));
      seen.add(status.data!);
    }
    expect(seen, hasLength(CallEnd.values.length + 1));
    await _press(tester, _l10n.actionClose);
    expect(find.byType(CallButtons), findsNothing);
  });

  testWidgets('the lock screen knows only that there is a call', (
    WidgetTester tester,
  ) async {
    final _Core core = await _start(tester, const LockScreen());
    expect(find.text(_l10n.callHangUp), findsNothing);
    await _emit(tester, core, const CallCoveredChanged(CoveredCall.incoming));
    expect(find.text(_l10n.lockCallIncoming), findsOneWidget);
    expect(find.text(_l10n.callDecline), findsOneWidget);
    expect(find.text(_l10n.callAnswer), findsNothing);
    await _emit(tester, core, const CallCoveredChanged(CoveredCall.going));
    expect(find.text(_l10n.lockCallGoing), findsOneWidget);
    await tester.tap(find.text(_l10n.callHangUp));
    expect(core.take(), <String>['hang up']);
    await _emit(tester, core, const CallCoveredChanged(CoveredCall.nothing));
    expect(find.text(_l10n.callHangUp), findsNothing);
  });

  testWidgets('direct connections are changed by the core alone', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await openPage(tester, _l10n, _l10n.securityOpen(0));
    final Finder direct = find.widgetWithText(
      SwitchListTile,
      _l10n.callsDirect,
    );
    SwitchListTile tile() => tester.widget(direct);
    expect(direct, findsNothing);
    await _emit(tester, core, const CallDirectChanged(direct: true));
    await tester.ensureVisible(direct);
    await tester.pump();
    await tester.tap(direct);
    await tester.pump();
    expect(core.take(), <String>['direct false']);
    expect((tile().value, tile().onChanged), (true, null));
    await _emit(tester, core, const CallDirectChanged(direct: false));
    expect(tile().value, isFalse);
    expect(tile().onChanged, isNotNull);
  });

  testWidgets('without the network a call still says whom it is to', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _press(tester, _l10n.callVoice);
    await _emit(tester, core, CallChanged(_call(CallStage.dialing, name: '')));
    expect(find.text(_l10n.callUnknown), findsNothing);
    expect(find.byTooltip(_l10n.callHangUp), findsOneWidget);
    await _emit(
      tester,
      core,
      CallChanged(_call(CallStage.incoming, outgoing: false, name: '')),
    );
    expect(find.textContaining(_l10n.callUnknown), findsWidgets);
  });

  testWidgets('warnings stay below the text and do not cover it', (
    WidgetTester tester,
  ) async {
    tester.view.physicalSize = const Size(918, 498);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final _Core core = await _open(tester);
    await _press(tester, _l10n.callVoice);
    final Call call = _call(
      CallStage.talking,
      direct: true,
      microphone: Gear.broken,
      camera: Gear.broken,
      speaker: false,
    );
    await _emit(tester, core, CallChanged(call));
    final Finder text = find.ancestor(
      of: find.text(_l10n.callDirectNote),
      matching: find.byType(SingleChildScrollView),
    );
    expect(
      tester.getRect(text).bottom,
      lessThanOrEqualTo(
        tester.getRect(find.textContaining(_l10n.callCameraBroken)).top,
      ),
    );
    // Емодзі, за якими звіряють ключ, мусить бути видно цілими, без гортання.
    expect(
      tester.getRect(find.textContaining(call.emoji.first)).bottom,
      lessThanOrEqualTo(tester.getRect(text).bottom),
    );
  });

  testWidgets('a call fits a small window with a large font', (
    WidgetTester tester,
  ) async {
    tester.view.physicalSize = const Size(360, 480);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    final _Core core = await _open(tester);
    await _press(tester, _l10n.callVoice);
    for (final CallStage stage in <CallStage>[
      CallStage.incoming,
      CallStage.talking,
    ]) {
      await _emit(tester, core, CallChanged(_call(stage, direct: true)));
      expect(tester.takeException(), isNull);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(tester.takeException(), isNull);
    }
  });
}
