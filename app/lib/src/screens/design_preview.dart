import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import 'chats_view.dart';
import 'main_menu.dart';

/// Як виглядатимуть чати з цим дизайном: ті самі екрани на вигаданих розмовах. Справжніх даних тут
/// немає, і натиснути нічого не можна.
class DesignPreview extends StatefulWidget {
  const DesignPreview({required this.look, required this.label, super.key});

  final Look look;

  /// Для зчитувача екрана: самих вигаданих розмов він не читає.
  final String label;

  @override
  State<DesignPreview> createState() => _DesignPreviewState();
}

class _DesignPreviewState extends State<DesignPreview> {
  /// Вміщає і список, і чат за будь-якої ширини, яку дозволяє формат.
  static const Size _window = Size(1040, 620);

  static const _DemoCore _core = _DemoCore();
  final Chats _chats = Chats(_core);
  final CallShow _calls = CallShow(_core);
  final Safety _safety = Safety(_core);
  AppLocalizations? _l10n;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final AppLocalizations l10n = AppLocalizations.of(context);
    if (_l10n != l10n) {
      _l10n = l10n;
      _fill(l10n);
    }
  }

  void _fill(AppLocalizations l10n) {
    final DateTime now = DateTime.now();
    int ago(int minutes) =>
        now.subtract(Duration(minutes: minutes)).millisecondsSinceEpoch ~/
        Duration.millisecondsPerSecond;
    final List<ChatRow> rows = <ChatRow>[
      ChatRow(
        chat: -1,
        kind: ChatKind.group,
        title: l10n.demoGroup,
        text: l10n.demoLast,
        out: true,
        read: true,
        date: ago(2),
        pinned: true,
      ),
      ChatRow(
        chat: 2,
        kind: ChatKind.person,
        title: l10n.demoFriend,
        text: l10n.demoFriendText,
        date: ago(14),
        unread: 3,
      ),
      ChatRow(
        chat: -3,
        kind: ChatKind.channel,
        title: l10n.demoChannel,
        text: l10n.demoChannelText,
        date: ago(95),
        unread: 128,
      ),
      ChatRow(
        chat: 4,
        kind: ChatKind.saved,
        title: '',
        text: l10n.demoSavedText,
        date: ago(60 * 26),
      ),
    ];
    _chats
      ..apply(
        ChatsChanged(ChatList(total: rows.length, loading: false, rows: rows)),
      )
      ..openChat(rows.first)
      ..apply(
        ChatChanged(
          ChatInfo(
            chat: rows.first.chat,
            kind: ChatKind.group,
            title: l10n.demoGroup,
            readIn: 5,
            readOut: 5,
          ),
        ),
      )
      ..apply(
        HistoryLoaded(
          History(
            chat: rows.first.chat,
            part: HistoryPart.opened,
            start: true,
            end: true,
            messages: <Message>[
              Message(
                id: 1,
                date: ago(40),
                author: l10n.demoFriend,
                authorId: 2,
                text: l10n.demoFirst,
              ),
              Message(id: 2, date: ago(36), out: true, text: l10n.demoAnswer),
              Message(
                id: 3,
                date: ago(30),
                author: l10n.demoOther,
                authorId: 5,
                content: Content.file,
                detail: l10n.demoFile,
                media: const Media(size: 2400000, save: true),
              ),
              Message(
                id: 4,
                date: ago(29),
                author: l10n.demoOther,
                authorId: 5,
                text: l10n.demoLong,
                edited: true,
              ),
              Message(
                id: 5,
                date: ago(2),
                out: true,
                text: l10n.demoLast,
                reply: Reply(
                  id: 4,
                  author: l10n.demoOther,
                  text: l10n.demoLong,
                ),
              ),
            ],
          ),
        ),
      );
  }

  @override
  void dispose() {
    _chats.dispose();
    _calls.dispose();
    _safety.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Semantics(
    container: true,
    image: true,
    label: widget.label,
    child: ExcludeSemantics(
      child: ExcludeFocus(
        child: IgnorePointer(
          child: AspectRatio(
            aspectRatio: _window.aspectRatio,
            child: FittedBox(
              child: SizedBox.fromSize(
                size: _window,
                child: LookScope(
                  look: widget.look,
                  child: ChatsView(
                    chats: _chats,
                    safety: _safety,
                    link: LinkState.online,
                    failedAttempts: 0,
                    warnings: 0,
                    softErase: false,
                    secretsLost: false,
                    onActive: _nothing,
                    onLock: _nothing,
                    onSecurity: _nothing,
                    onFolders: _nothing,
                    account: '',
                    menu: const <MainMenuEntry>[],
                    calls: _calls,
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    ),
  );

  static void _nothing() {}
}

/// Ядро прикладу: нічого не робить і нічого не відповідає. Прохання показаних віджетів сюди й
/// доходять — справжньому ядру вигадані чати не потрібні.
@immutable
class _DemoCore implements CoreClient {
  const _DemoCore();

  @override
  TalkClient get talk => const _DemoTalk();

  @override
  DutyClient get duty => const _DemoDuty();

  @override
  ActClient get acts => const _DemoAct();

  @override
  ReachClient get reach => const _DemoReach();

  @override
  PanelClient get panel => const _DemoPanel();

  @override
  SceneClient get scene => const _DemoScene();

  @override
  StudioClient get studio => const _DemoStudio();

  @override
  Object? noSuchMethod(Invocation invocation) => false;
}

@immutable
class _DemoDuty implements DutyClient {
  const _DemoDuty();

  @override
  Object? noSuchMethod(Invocation invocation) => false;
}

@immutable
class _DemoReach implements ReachClient {
  const _DemoReach();

  @override
  Spot? readSpot(String text) => null;

  @override
  Object? noSuchMethod(Invocation invocation) => false;
}

@immutable
class _DemoAct implements ActClient {
  const _DemoAct();

  @override
  Object? noSuchMethod(Invocation invocation) => false;
}

@immutable
class _DemoPanel implements PanelClient {
  const _DemoPanel();

  @override
  Object? noSuchMethod(Invocation invocation) => false;
}

@immutable
class _DemoStudio implements StudioClient {
  const _DemoStudio();

  @override
  void noSuchMethod(Invocation invocation) {}
}

class _DemoScene implements SceneClient {
  const _DemoScene();

  @override
  List<int> dressColors(List<int> colors, {Coat? paint, Wall? wall}) => colors;

  @override
  Object? noSuchMethod(Invocation invocation) => false;
}

@immutable
class _DemoTalk implements TalkClient {
  const _DemoTalk();

  @override
  Object? noSuchMethod(Invocation invocation) => false;
}
