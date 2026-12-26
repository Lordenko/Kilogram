import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/content/reactions.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/parts/trust_badge.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/ad_view.dart';
import 'package:kilogram/src/screens/bots_view.dart';
import 'package:kilogram/src/screens/chat_list_view.dart';
import 'package:kilogram/src/screens/chat_row_tile.dart';
import 'package:kilogram/src/screens/later_sheet.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/screens/search_view.dart';
import 'package:kilogram/src/widgets/entry_field.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/search_field.dart';
import 'package:kilogram/src/widgets/sheet_layer.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _ann = 11;
const int _bot = 12;
const int _group = -13;
const int _news = -14;

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  @override
  final HeardTalk talk = HeardTalk();

  @override
  final HeardDuty duty = HeardDuty();

  final List<int> opened = <int>[];

  /// Коли просили надіслати вибране.
  final List<(String, int)> postponed = <(String, int)>[];

  final List<int> retried = <int>[];

  @override
  void pickFiles() {}

  @override
  void unpickFiles() {}

  @override
  void retryMessage(int chat, int id) => retried.add(id);

  @override
  bool sendPicked(
    int chat,
    String text, {
    ReplySpot reply = ReplySpot.none,
    List<PickedLook> looks = const <PickedLook>[],
    OnceLimit? once,
    List<Mark> marks = const <Mark>[],
    bool hd = false,
    bool quiet = false,
    int later = 0,
  }) {
    postponed.add((text, later));
    return true;
  }

  @override
  void userActive() {}

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) {}

  @override
  void openChat(int chat, {int at = 0}) => opened.add(chat);

  @override
  void closeChat() {}

  @override
  void readChat(int chat, int id) {}

  @override
  void typing(int chat) {}
}

ChatRow _row(int chat, {Trust trust = Trust.none}) => ChatRow(
  chat: chat,
  kind: _kinds[chat]!,
  title: _titles[chat]!,
  date: 1,
  text: 'last',
  more: ChatRowMore(trust: trust),
);

const Map<int, ChatKind> _kinds = <int, ChatKind>{
  _ann: ChatKind.person,
  _bot: ChatKind.bot,
  _group: ChatKind.group,
  _news: ChatKind.channel,
};
const Map<int, String> _titles = <int, String>{
  _ann: 'Ann',
  _bot: 'Helper',
  _group: 'Friends',
  _news: 'News',
};

Message _message(
  int id, {
  String text = '',
  Content content = Content.text,
  MessageMore more = const MessageMore(),
  bool out = false,
  String author = '',
}) => Message(
  id: id,
  date: 1000000,
  text: text.isEmpty ? 'text $id' : text,
  content: content,
  out: out,
  author: author,
  authorId: author.isEmpty ? 0 : 77,
  canDelete: true,
  more: more,
);

const Ad _ad = Ad(
  ad: 5,
  title: 'Elephants',
  text: 'Buy an elephant',
  button: 'To the shop',
  sponsor: 'Elephant Ltd',
  more: 'Registered in 1999',
  canReport: true,
);

/// Номер, з яким востаннє надіслано відкладене чи опитування. Питати до `take`: той забуває виклики.
int _posted(_Core core) =>
    core.duty.calls
            .lastWhere(
              (Invocation call) =>
                  call.memberName == #sendLater ||
                  call.memberName == #createPoll,
            )
            .positionalArguments
            .first
        as int;

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  await tester.pump();
}

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await _settle(tester);
}

Future<void> _tell(WidgetTester tester, _Core core, DutyNews news) =>
    _emit(tester, core, DutyChanged(news));

Future<_Core> _show(
  WidgetTester tester, {
  Trust trust = Trust.none,
  Size size = const Size(1200, 900),
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = const <Locale>[Locale('en')];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const AccountChanged('Me'));
  await _emit(
    tester,
    core,
    ChatsChanged(
      ChatList(
        total: 4,
        loading: false,
        rows: <ChatRow>[
          _row(_ann, trust: trust),
          _row(_bot),
          _row(_group),
          _row(_news),
        ],
      ),
    ),
  );
  core.talk.take();
  core.duty.take();
  return core;
}

Finder _inList(int chat) => find.descendant(
  of: find.byType(ChatListView),
  matching: find.byKey(ValueKey<int>(chat)),
);

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

Future<void> _load(
  WidgetTester tester,
  _Core core,
  int chat,
  List<Message> messages, {
  bool protected = false,
  Trust trust = Trust.none,
}) async {
  await _emit(
    tester,
    core,
    ChatChanged(
      ChatInfo(
        chat: chat,
        kind: _kinds[chat]!,
        title: _titles[chat]!,
        canWrite: chat != _news,
        protected: protected,
        more: ChatMore(trust: trust),
      ),
    ),
  );
  await _emit(
    tester,
    core,
    HistoryLoaded(
      History(
        chat: chat,
        part: HistoryPart.opened,
        start: true,
        end: true,
        messages: messages,
      ),
    ),
  );
}

Future<_Core> _open(
  WidgetTester tester,
  int chat, {
  List<Message>? messages,
  bool protected = false,
  Trust trust = Trust.none,
}) async {
  final _Core core = await _show(tester, trust: trust);
  await tester.tap(_inList(chat));
  await _settle(tester);
  await _load(
    tester,
    core,
    chat,
    messages ?? <Message>[_message(1), _message(2)],
    protected: protected,
    trust: trust,
  );
  core.duty.take();
  return core;
}

Future<void> _press(WidgetTester tester, Finder target) async {
  await tester.ensureVisible(target);
  await _settle(tester);
  await tester.tap(target);
  await _settle(tester);
}

Future<void> _menuOf(WidgetTester tester, Finder row) async {
  await tester.tapAt(tester.getCenter(row), buttons: kSecondaryMouseButton);
  await _settle(tester);
}

Finder _item(String label) => find.widgetWithText(MenuItemButton, label);

Future<void> _choose(WidgetTester tester, String item) async {
  await tester.tap(_item(item));
  await _settle(tester);
}

Future<void> _chatMenu(WidgetTester tester, String item) async {
  await tester.tap(find.byTooltip(_l10n.chatActions));
  await _settle(tester);
  await _choose(tester, item);
}

Finder get _field => find.descendant(
  of: find.byType(MessageField),
  matching: find.byType(EditableText),
);

Finder _entry(String label) => find.descendant(
  of: find.widgetWithText(EntryField, label),
  matching: find.byType(EditableText),
);

String _typed(WidgetTester tester) =>
    tester.widget<EditableText>(_field).controller.text;

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed),
  );

  group('ads', () {
    testWidgets('stand under the last post and are counted when seen whole', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _news);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      await _tell(
        tester,
        core,
        const AdsChanged(chat: _news, place: AdPlace.post, ads: <Ad>[_ad]),
      );
      expect(find.byType(AdPost), findsOneWidget);
      expect(
        tester.getTopLeft(find.byType(AdPost)).dy,
        greaterThan(tester.getBottomLeft(_at(2)).dy - 1),
      );
      expect(find.text(_l10n.dutyAd), findsOneWidget);
      expect(find.text('Buy an elephant', findRichText: true), findsOneWidget);
      // Вікно не у фокусі: людина його може й не бачити.
      expect(core.duty.take(), isEmpty);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await _settle(tester);
      expect(core.duty.take(), <String>['adSeen(5)']);
      await _emit(tester, core, MessagesChanged(_news, <Message>[_message(3)]));
      expect(core.duty.take(), isEmpty);
      expect(
        tester.getTopLeft(find.byType(AdPost)).dy,
        greaterThan(tester.getBottomLeft(_at(3)).dy - 1),
      );
      await _press(tester, find.text('To the shop'));
      expect(core.duty.take(), <String>[
        'clickAd(5, full: false, media: false)',
      ]);
    });

    testWidgets('keep the distance the server named', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _news,
        messages: <Message>[for (int id = 1; id <= 6; id++) _message(id)],
      );
      Ad ad(int number) => Ad(ad: number, title: 'ad $number', text: 'x');
      await _tell(
        tester,
        core,
        AdsChanged(
          chat: _news,
          place: AdPlace.post,
          between: 3,
          ads: <Ad>[ad(1), ad(2), ad(3)],
        ),
      );
      double top(Finder what) => tester.getTopLeft(what).dy;
      final Finder second = find.text('ad 2');
      expect(top(second), greaterThan(top(_at(3))));
      expect(top(second), lessThan(top(_at(4))));
      // Для третьої дописів уже замало.
      expect(find.text('ad 3'), findsNothing);
      await _emit(tester, core, MessagesChanged(_news, <Message>[_message(7)]));
      expect(top(second), greaterThan(top(_at(3))));
      expect(top(second), lessThan(top(_at(4))));
      expect(top(find.text('ad 1')), greaterThan(top(_at(7))));
    });

    testWidgets('say who pays and take a complaint', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      await _tell(
        tester,
        core,
        const AdsChanged(chat: _bot, place: AdPlace.bar, ads: <Ad>[_ad]),
      );
      expect(core.duty.take(), <String>['adSeen(5)']);
      await _press(tester, find.byTooltip(_l10n.dutyAdMenu));
      await _choose(tester, _l10n.dutyAdSponsor);
      expect(find.text('Elephant Ltd'), findsOneWidget);
      expect(find.text('Registered in 1999'), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await _settle(tester);
      expect(find.byType(SheetLayer), findsNothing);
      await _press(tester, find.byTooltip(_l10n.dutyAdMenu));
      await _choose(tester, _l10n.dutyAdReport);
      expect(core.duty.take(), <String>['reportAd(5, option: null)']);
      await _tell(
        tester,
        core,
        const AdReported(
          ad: 5,
          step: AdReportStep.choose,
          title: 'What is wrong?',
          options: <String>['Spam', 'Hide it'],
        ),
      );
      await _press(tester, find.text('Hide it'));
      expect(core.duty.take(), <String>['reportAd(5, option: 1)']);
      await _tell(
        tester,
        core,
        const AdReported(ad: 5, step: AdReportStep.premium),
      );
      expect(find.text(_l10n.dutyAdPremium), findsOneWidget);
    });

    testWidgets('stand between own chats and others in search', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await tester.enterText(
        find.descendant(
          of: find.byType(SearchField),
          matching: find.byType(EditableText),
        ),
        'el',
      );
      await tester.pump(const Duration(milliseconds: 400));
      final int search = core.talk.calls.last.positionalArguments.first as int;
      await _emit(
        tester,
        core,
        TalkChanged(
          Found(
            search: search,
            chats: const <FoundChat>[
              FoundChat(
                chat: _ann,
                kind: ChatKind.person,
                title: 'Ann',
                known: true,
              ),
              FoundChat(
                chat: -50,
                kind: ChatKind.channel,
                title: 'Other',
                trust: Trust.scam,
              ),
            ],
          ),
        ),
      );
      await _tell(
        tester,
        core,
        const AdsChanged(
          chat: 0,
          place: AdPlace.search,
          ads: <Ad>[
            Ad(ad: 9, title: 'Paid', chat: -60, sponsor: 'Payer', more: 'x'),
          ],
        ),
      );
      double top(String title) => tester
          .getTopLeft(
            find.descendant(
              of: find.byType(SearchView),
              matching: find.widgetWithText(ChatRowTile, title),
            ),
          )
          .dy;
      expect(top('Ann'), lessThan(top('Paid')));
      expect(top('Paid'), lessThan(top('Other')));
      // Чужий канал із позначкою — позначений ще до відкриття.
      expect(
        find.descendant(
          of: find.widgetWithText(ChatRowTile, 'Other'),
          matching: find.byType(TrustBadge),
        ),
        findsOneWidget,
      );
      expect(
        find.textContaining('${_l10n.dutyAd} · Payer', findRichText: true),
        findsOneWidget,
      );
      expect(core.duty.take(), <String>['adSeen(9)']);
      await tester.tap(find.widgetWithText(ChatRowTile, 'Paid'));
      await _settle(tester);
      expect(core.duty.take(), <String>[
        'clickAd(9, full: false, media: false)',
      ]);
      await _tell(
        tester,
        core,
        const LinkFollowed(step: LinkStep.chat, ad: 9, chat: -60),
      );
      expect(core.opened, <int>[-60]);
    });

    testWidgets('of a search do not come late to another kind of results', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await tester.enterText(
        find.descendant(
          of: find.byType(SearchField),
          matching: find.byType(EditableText),
        ),
        'el',
      );
      await tester.pump(const Duration(milliseconds: 400));
      const AdsChanged paid = AdsChanged(
        chat: 0,
        place: AdPlace.search,
        ads: <Ad>[Ad(ad: 9, title: 'Paid', chat: -60)],
      );
      await _tell(tester, core, paid);
      expect(find.text('Paid'), findsOneWidget);
      // Список уже в дорозі, коли людина бере інший вид.
      final int before = core.talk.calls.length;
      await tester.tap(find.text(_l10n.talkFindMedia));
      await tester.pump(const Duration(milliseconds: 50));
      // Без початого пошуку реклами не взяли б і так.
      expect(core.talk.calls.length, greaterThan(before + 1));
      await _tell(tester, core, paid);
      expect(find.text('Paid'), findsNothing);
    });
  });

  group('links', () {
    const MessageMore marked = MessageMore(
      marks: <Mark>[
        Mark(MarkKind.bold, 0, 2),
        Mark(MarkKind.link, 3, 4, detail: 'https://example.org/x'),
      ],
    );

    testWidgets('show the address before the browser opens it', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _ann,
        messages: <Message>[_message(1, text: 'go here', more: marked)],
      );
      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.dutyLinkTo('here'));
      // Номер — серед усіх міток повідомлення: за ним ядро й знаходить адресу.
      expect(core.duty.take(), <String>['openLink($_ann, 1, 1, sure: false)']);
      const String url = 'https://example.org/x';
      await _tell(
        tester,
        core,
        const LinkFollowed(step: LinkStep.confirm, url: url),
      );
      expect(find.text(url), findsOneWidget);
      await _press(tester, find.text(_l10n.actionCancel));
      expect(core.duty.take(), isEmpty);
      await _tell(
        tester,
        core,
        const LinkFollowed(step: LinkStep.confirm, url: url),
      );
      await _press(tester, find.text(_l10n.dutyLinkOpen));
      expect(core.duty.take(), <String>['openLink($_ann, 1, 1, sure: true)']);
      await _tell(
        tester,
        core,
        const LinkFollowed(step: LinkStep.opened, url: url),
      );
      expect(find.byType(SheetLayer), findsNothing);
    });

    testWidgets('are tapped in the text, but not under a spoiler', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _ann,
        messages: <Message>[
          _message(1, text: 'go here', more: marked),
          _message(
            2,
            text: 'linklink',
            more: const MessageMore(
              marks: <Mark>[
                Mark(MarkKind.spoiler, 0, 8),
                Mark(MarkKind.link, 0, 8, detail: 'https://example.org/x'),
              ],
            ),
          ),
        ],
      );
      Finder text(String what) => find.text(what, findRichText: true);
      Future<void> tapEnd(String what) async {
        await tester.tapAt(
          tester.getBottomRight(text(what)) - const Offset(6, 6),
        );
        await _settle(tester);
      }

      await tapEnd('go here');
      expect(core.duty.take(), <String>['openLink($_ann, 1, 1, sure: false)']);
      await tapEnd('linklink');
      expect(core.duty.take(), isEmpty);
      await tapEnd('linklink');
      expect(core.duty.take(), <String>['openLink($_ann, 2, 1, sure: false)']);
      await _menuOf(tester, _at(2));
      expect(_item(_l10n.dutyLinkTo('linklink')), findsNothing);
    });

    testWidgets('give a bot its parameter only from the button', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _ann);
      await _tell(
        tester,
        core,
        const LinkFollowed(step: LinkStep.start, chat: _bot),
      );
      expect(core.opened.last, _bot);
      await _load(tester, core, _bot, <Message>[_message(1)]);
      expect(core.duty.take(), isEmpty);
      await _press(tester, find.text(_l10n.dutyBotStart));
      expect(core.duty.take(), <String>['startBot($_bot)']);
      expect(find.text(_l10n.dutyBotStart), findsNothing);
    });

    testWidgets('that lead nowhere say so', (WidgetTester tester) async {
      final _Core core = await _open(tester, _ann);
      await _tell(
        tester,
        core,
        const LinkFollowed(step: LinkStep.unsupported, url: 'https://t.me/+x'),
      );
      expect(find.text(_l10n.dutyLinkUnsupported), findsOneWidget);
      expect(find.text(_l10n.dutyLinkOpen), findsNothing);
    });
  });

  group('reactions', () {
    const MessageMore reacted = MessageMore(
      reactions: <Reaction>[
        Reaction(ReactionMark.emoji('👍'), count: 3, mine: true),
        Reaction(ReactionMark.star(), count: 9),
      ],
    );

    testWidgets('are taken back by a tap, and stars are only shown', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _group,
        messages: <Message>[_message(1, more: reacted)],
      );
      await tester.tap(find.text('3'));
      expect(core.duty.take(), <String>[
        'setReaction($_group, 1, 👍, on: false)',
      ]);
      await tester.tap(find.text('9'));
      expect(core.duty.take(), isEmpty);
    });

    testWidgets('are chosen from what the server allows', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _group,
        messages: <Message>[
          _message(1, more: reacted),
          _message(2),
        ],
      );
      await _menuOf(tester, _at(2));
      await _choose(tester, _l10n.dutyReact);
      expect(core.duty.take(), <String>['askReactions($_group, 2)']);
      ReactionChoice choice(int id, List<ReactionMark> marks) =>
          ReactionChoice(chat: _group, id: id, limit: 1, marks: marks);
      const List<ReactionMark> all = <ReactionMark>[
        ReactionMark.emoji('👍'),
        ReactionMark.emoji('🔥'),
      ];
      // Відповідь про інше повідомлення тут ні до чого.
      await _tell(tester, core, choice(1, all));
      expect(find.byType(ReactionFace), findsNWidgets(2));
      await _tell(tester, core, choice(2, all));
      await _press(tester, find.text('🔥'));
      expect(core.duty.take(), <String>[
        'setReaction($_group, 2, 🔥, on: true)',
      ]);
      expect(find.byType(SheetLayer), findsNothing);
      await _menuOf(tester, _at(2));
      await _choose(tester, _l10n.dutyReact);
      await _tell(tester, core, choice(2, const <ReactionMark>[]));
      expect(find.text(_l10n.dutyReactNone), findsOneWidget);
    });
  });

  group('polls', () {
    Message poll(Poll poll, {bool out = false}) => _message(
      1,
      content: Content.poll,
      out: out,
      more: MessageMore(poll: poll),
    );

    testWidgets('take one vote at once and several with a button', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _group,
        messages: <Message>[
          poll(
            const Poll(
              question: 'Tea?',
              publicVotes: true,
              canVote: true,
              answers: <PollAnswer>[PollAnswer('yes'), PollAnswer('no')],
            ),
          ),
        ],
      );
      // Хто як голосує, видно всім: сказано до голосування.
      expect(find.text(_l10n.dutyPollPublic), findsOneWidget);
      await tester.tap(find.text('no'));
      expect(core.duty.take(), <String>['votePoll($_group, 1, [1])']);
      await _emit(
        tester,
        core,
        MessagesChanged(_group, <Message>[
          poll(
            const Poll(
              question: 'Tea?',
              multiple: true,
              canVote: true,
              answers: <PollAnswer>[
                PollAnswer('yes'),
                PollAnswer('no'),
                PollAnswer('maybe'),
              ],
            ),
          ),
        ]),
      );
      await tester.tap(find.text('maybe'));
      await tester.tap(find.text('yes'));
      await tester.pump();
      expect(core.duty.take(), isEmpty);
      await _press(tester, find.text(_l10n.dutyPollVote));
      expect(core.duty.take(), <String>['votePoll($_group, 1, [0, 2])']);
    });

    testWidgets('show shares, and closing asks first', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _group,
        messages: <Message>[
          poll(
            const Poll(
              question: 'Tea?',
              voted: true,
              canRetract: true,
              canClose: true,
              total: 4,
              answers: <PollAnswer>[
                PollAnswer('yes', voters: 3, chosen: true),
                PollAnswer('no', voters: 1),
              ],
            ),
            out: true,
          ),
        ],
      );
      expect(find.text('75%'), findsOneWidget);
      expect(find.text('25%'), findsOneWidget);
      expect(find.text(_l10n.dutyPollVotes(4)), findsOneWidget);
      await tester.tap(find.text('no'));
      expect(core.duty.take(), isEmpty);
      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.dutyPollRetract);
      expect(core.duty.take(), <String>['votePoll($_group, 1, [])']);
      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.dutyPollClose);
      expect(find.text(_l10n.dutyPollCloseAsk), findsOneWidget);
      expect(core.duty.take(), isEmpty);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.dutyPollClose),
      );
      expect(core.duty.take(), <String>['closePoll($_group, 1)']);
    });

    testWidgets('are made with a right answer in a quiz', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _group);
      await _chatMenu(tester, _l10n.dutyPollNew);
      Future<void> create() => _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.dutyPollCreate),
      );
      await tester.enterText(_entry(_l10n.dutyPollQuestion), 'Tea?');
      await tester.enterText(_entry(_l10n.dutyPollAnswer(1)), 'yes');
      await create();
      // Порожня відповідь — ще не опитування.
      expect(core.duty.take(), isEmpty);
      await tester.enterText(_entry(_l10n.dutyPollAnswer(2)), 'no');
      await _press(tester, find.text(_l10n.dutyPollMultiple));
      await _press(tester, find.text(_l10n.dutyQuiz));
      await _press(tester, find.widgetWithText(RadioListTile<int>, 'no'));
      await create();
      final int first = _posted(core);
      expect(core.duty.take(), <String>[
        'createPoll($first, poll "Tea?" yes/no false false 1)',
      ]);
      // Доки сервер не відповів, другого не створити, а набране — на місці.
      await create();
      expect(core.duty.take(), isEmpty);
      await _tell(tester, core, PostAnswered(first - 1));
      expect(find.byType(SheetLayer), findsOneWidget);
      await _tell(
        tester,
        core,
        PostAnswered(first, reason: ChatRefusal.tooLong),
      );
      expect(find.text(_l10n.chatFailedTooLong), findsOneWidget);
      expect(find.text('Tea?'), findsOneWidget);
      await create();
      expect(_posted(core), isNot(first));
      await _tell(tester, core, PostAnswered(_posted(core)));
      expect(find.byType(SheetLayer), findsNothing);
    });
  });

  group('later', () {
    LaterChanged later(List<Message> messages) =>
        LaterChanged(chat: _ann, messages: messages);

    testWidgets('a text waits on the server, and a refusal brings it back', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _ann);
      Future<void> delay(String text) async {
        await tester.enterText(_field, text);
        await _settle(tester);
        await _chatMenu(tester, _l10n.dutyDelay);
        await _press(tester, find.text(_l10n.dutyWhenOnline));
      }

      await delay('tomorrow');
      final int tomorrow = _posted(core);
      expect(core.duty.take(), <String>[
        'sendLater($tomorrow, draft 0 0 "tomorrow", date: null)',
        'watchLater($_ann)',
      ]);
      expect(_typed(tester), '');
      await _tell(
        tester,
        core,
        later(<Message>[
          Message(id: 1, date: whenOnline, out: true, text: 'tomorrow'),
        ]),
      );
      expect(find.text('tomorrow'), findsOneWidget);
      expect(find.text(_l10n.dutyWhenOnline), findsOneWidget);
      // Відмова на щось інше в цьому ж чаті його не вертає.
      await _emit(tester, core, const ChatRefused(_ann, ChatRefusal.other));
      expect(_typed(tester), '');
      await _tell(tester, core, PostAnswered(tomorrow));
      await _emit(tester, core, const ChatRefused(_ann, ChatRefusal.other));
      expect(_typed(tester), '');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await _settle(tester);
      expect(core.duty.take(), <String>['watchLater(0)']);

      await delay('never');
      final int never = _posted(core);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await _settle(tester);
      await delay('again');
      final int again = _posted(core);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await _settle(tester);
      Future<void> refuse(int number) async {
        await _tell(
          tester,
          core,
          PostAnswered(number, reason: ChatRefusal.offline),
        );
        await _emit(tester, core, const ChatRefused(_ann, ChatRefusal.offline));
      }

      await refuse(never);
      expect(_typed(tester), 'never');
      expect(find.text(_l10n.chatFailedOffline), findsWidgets);
      // Поле зайняте — друге чекає, а не зникає.
      await refuse(again);
      expect(_typed(tester), 'never');
      await tester.enterText(_field, '');
      await _emit(tester, core, const ChatRefused(_ann, ChatRefusal.offline));
      expect(_typed(tester), 'again');
    });

    testWidgets('waiting messages are sent, moved and thrown away', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _ann);
      await _tell(
        tester,
        core,
        const CardChanged(
          ChatCard(chat: _ann, kind: ChatKind.person, later: true),
        ),
      );
      await _chatMenu(tester, _l10n.dutyLater);
      await _tell(
        tester,
        core,
        later(<Message>[
          Message(
            id: 4,
            date: dateFrom('01/02/2035', '10:30')!,
            out: true,
            text: 'wait',
          ),
        ]),
      );
      expect(find.text('01/02/2035 10:30'), findsOneWidget);
      core.duty.take();
      await _press(tester, find.byTooltip(_l10n.dutyLaterMove));
      await tester.enterText(_entry(_l10n.dutyWhenDay), '31/02/2035');
      Finder move() => find.widgetWithText(FilledButton, _l10n.dutyLaterMove);
      await _press(tester, move());
      expect(find.text(_l10n.dutyWhenWrong), findsOneWidget);
      await tester.enterText(_entry(_l10n.dutyWhenDay), '01/01/2001');
      await _press(tester, move());
      expect(find.text(_l10n.dutyWhenPast), findsOneWidget);
      expect(core.duty.take(), isEmpty);
      await tester.enterText(_entry(_l10n.dutyWhenDay), '02/02/2035');
      await _press(tester, move());
      expect(core.duty.take(), <String>[
        'moveLater($_ann, 4, ${dateFrom('02/02/2035', '10:30')})',
      ]);
      await _press(tester, find.byTooltip(_l10n.dutyLaterNow));
      await _press(tester, find.byTooltip(_l10n.messageDelete));
      expect(core.duty.take(), <String>[
        'sendLaterNow($_ann, 4)',
        'deleteLater($_ann, 4)',
      ]);
      await _tell(tester, core, later(const <Message>[]));
      expect(find.text(_l10n.dutyLaterEmpty), findsOneWidget);
    });

    testWidgets('a file waits too, and is ours until the server has it', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _ann);
      await _press(tester, find.byTooltip(_l10n.attachPick));
      await _emit(tester, core, const FilePicked(name: 'a.pdf', size: 9));
      await tester.enterText(_field, 'report');
      await _settle(tester);
      await _chatMenu(tester, _l10n.dutyDelay);
      core.duty.take();
      await _press(tester, find.text(_l10n.dutyWhenOnline));
      expect(core.postponed, <(String, int)>[('report', whenOnline)]);
      // Текст піде з файлом, а не ще й сам.
      expect(core.duty.take(), <String>['watchLater($_ann)']);
      await _emit(tester, core, const FileMoved(_ann, 0));
      expect(_typed(tester), '');
      Message own(Delivery delivery) => Message(
        id: -3,
        date: whenOnline,
        out: true,
        text: 'report',
        content: Content.file,
        delivery: delivery,
      );
      await _tell(tester, core, later(<Message>[own(Delivery.pending)]));
      expect(find.byTooltip(_l10n.dutyLaterMove), findsNothing);
      expect(find.byTooltip(_l10n.dutyLaterNow), findsNothing);
      expect(find.byTooltip(_l10n.messageRetry), findsNothing);
      await _tell(tester, core, later(<Message>[own(Delivery.failed)]));
      expect(
        find.text('${_l10n.dutyWhenOnline} · ${_l10n.messageFailed}'),
        findsOneWidget,
      );
      await _press(tester, find.byTooltip(_l10n.messageRetry));
      expect(core.retried, <int>[-3]);
      await _press(tester, find.byTooltip(_l10n.messageDelete));
      expect(core.duty.take(), <String>['deleteLater($_ann, -3)']);
    });

    test('a date is read as it is written', () {
      expect(dateFrom('1/2/2035', '9:05'), dateFrom('01.02.2035', '09:05'));
      for (final (String day, String time) in const <(String, String)>[
        ('31/02/2035', '10:00'),
        ('01/13/2035', '10:00'),
        ('01/01/2035', '24:00'),
        ('01/01/2035', '10:60'),
        ('01/01/35', '10:00'),
        ('', ''),
      ]) {
        expect(dateFrom(day, time), isNull, reason: '$day $time');
      }
    });
  });

  group('the chat', () {
    testWidgets('is marked as a scam everywhere it stands', (
      WidgetTester tester,
    ) async {
      await _open(tester, _ann, trust: Trust.scam);
      expect(
        find.descendant(of: _inList(_ann), matching: find.byType(TrustBadge)),
        findsOneWidget,
      );
      // Рядок списку й шапка чату.
      expect(find.text(_l10n.dutyScam), findsNWidgets(2));
      expect(find.text(_l10n.dutyScamHint), findsOneWidget);
    });

    testWidgets('has a card with its number and guard', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _ann);
      await _chatMenu(tester, _l10n.dutyCard);
      expect(core.duty.take(), <String>['showCard($_ann)']);
      ChatCard card(Guard guard, {bool risk = false}) => ChatCard(
        chat: _ann,
        kind: ChatKind.person,
        name: 'ann',
        about: 'about me',
        dc: 4,
        risk: risk,
        guard: guard,
        canGuard: true,
      );
      await _tell(tester, core, CardChanged(card(Guard.off, risk: true)));
      for (final String text in <String>['$_ann', '@ann', 'about me', '4']) {
        expect(
          find.descendant(
            of: find.byType(SheetLayer),
            matching: find.text(text),
          ),
          findsWidgets,
          reason: text,
        );
      }
      // У картці й смугою над чатом.
      expect(find.text(_l10n.dutyRisk), findsNWidgets(2));
      await _press(tester, find.text(_l10n.dutyGuard));
      expect(core.duty.take(), <String>['protectChat($_ann, on: true)']);
      await _emit(tester, core, const ChatRefused(_ann, ChatRefusal.forbidden));
      expect(
        find.descendant(
          of: find.byType(SheetLayer),
          matching: find.text(_l10n.chatFailedForbidden),
        ),
        findsOneWidget,
      );
      await _tell(tester, core, CardChanged(card(Guard.theirs)));
      expect(find.text(_l10n.dutyGuardTheirs), findsOneWidget);
      await _press(tester, find.text(_l10n.dutyGuardAsk));
      expect(core.duty.take(), <String>['protectChat($_ann, on: false)']);
    });

    testWidgets('answers a request to lift the guard once', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _ann,
        protected: true,
        messages: <Message>[_message(1, content: Content.guardAsked)],
      );
      await _press(tester, find.text(_l10n.dutyGuardRefuse));
      expect(core.duty.take(), <String>[
        'answerUnprotect($_ann, 1, yes: false)',
      ]);
      await _emit(
        tester,
        core,
        MessagesChanged(_ann, <Message>[
          _message(2, content: Content.guarded, out: true),
        ]),
      );
      expect(find.text(_l10n.dutyGuardRefuse), findsNothing);
    });

    testWidgets('names the bot that runs it', (WidgetTester tester) async {
      final _Core core = await _open(tester, _ann);
      Future<void> managed({required bool paused}) => _tell(
        tester,
        core,
        CardChanged(
          ChatCard(
            chat: _ann,
            kind: ChatKind.person,
            bot: BotBar(
              bot: _bot,
              name: 'Helper',
              canReply: true,
              paused: paused,
            ),
          ),
        ),
      );
      await managed(paused: false);
      expect(find.text(_l10n.dutyBotManages('Helper')), findsOneWidget);
      expect(find.text(_l10n.dutyBotReplies), findsOneWidget);
      await _press(tester, find.text(_l10n.dutyBotPause));
      expect(core.duty.take(), <String>['pauseBot($_ann, on: true)']);
      await managed(paused: true);
      await _press(tester, find.text(_l10n.dutyBotResume));
      expect(core.duty.take(), <String>['pauseBot($_ann, on: false)']);
      await _press(tester, find.byTooltip(_l10n.dutyBotMenu));
      await _choose(tester, _l10n.dutyBotManage);
      expect(core.duty.take(), <String>['manageBot($_ann, sure: false)']);
      await _tell(
        tester,
        core,
        const LinkFollowed(step: LinkStep.confirm, url: 'https://bots.example'),
      );
      await _press(tester, find.text(_l10n.dutyLinkOpen));
      expect(core.duty.take(), <String>['manageBot($_ann, sure: true)']);
      await _press(tester, find.byTooltip(_l10n.dutyBotMenu));
      await _choose(tester, _l10n.dutyBotRemove);
      expect(core.duty.take(), isEmpty);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.dutyBotRemove),
      );
      expect(core.duty.take(), <String>['removeBot($_ann)']);
    });

    testWidgets('shows the rank of an author and the facts of a message', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _group,
        messages: <Message>[
          _message(
            1,
            author: 'Bob',
            more: const MessageMore(rank: 'boss'),
          ),
        ],
      );
      expect(find.text('boss'), findsOneWidget);
      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.dutyFacts);
      expect(core.duty.take(), <String>['showFacts($_group, 1)']);
      await _tell(
        tester,
        core,
        const FactsShown(
          MessageFacts(chat: _group, id: 1, from: 77, dc: 2, mime: 'image/png'),
        ),
      );
      for (final String text in <String>['77', '2', 'image/png']) {
        expect(find.text(text), findsOneWidget, reason: text);
      }
      // Чого в повідомлення немає, про те не сказано.
      expect(find.text(_l10n.dutyFactEdited), findsNothing);
    });
  });

  group('business bots', () {
    testWidgets('are connected only with what the person allowed', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await openPage(tester, _l10n, _l10n.dutyBots);
      expect(core.duty.take(), <String>['askBots()']);
      await _tell(tester, core, const BotsChanged());
      await tester.enterText(_entry(_l10n.dutyBotName), 'helper_bot');
      await _settle(tester);
      await _press(tester, find.text(_l10n.dutyBotFind));
      expect(core.duty.take(), <String>['findBot(helper_bot)']);
      await _tell(
        tester,
        core,
        const BotsChanged(
          found: FoundBot(bot: _bot, name: 'Helper', business: true),
        ),
      );
      await _press(tester, find.text(_l10n.dutyBotConnect));
      // Усі права на очах, і жодного не дозволено наперед.
      for (final BotRight right in BotRight.values) {
        final Finder row = find.widgetWithText(
          SwitchListTile,
          rightText(_l10n, right),
        );
        expect(tester.widget<SwitchListTile>(row).value, isFalse);
      }
      Finder connect() =>
          find.widgetWithText(FilledButton, _l10n.dutyBotConnect);
      expect(tester.widget<FilledButton>(connect()).onPressed, isNull);
      await _press(tester, find.text(_l10n.dutyRightReply));
      await _press(tester, find.text(_l10n.dutyReachExcept));
      expect(find.text(_l10n.dutyReachExceptHint), findsOneWidget);
      await _press(tester, find.text(_l10n.dutyBotAdd));
      await _press(tester, find.text('Ann').last);
      await _press(tester, connect());
      expect(core.duty.take(), <String>[
        'connectBot(bot $_bot reply new false except true ($_ann)/())',
      ]);
      await _emit(tester, core, const ChatRefused(_bot, ChatRefusal.forbidden));
      expect(find.text(_l10n.chatFailedForbidden), findsOneWidget);
      await _press(tester, connect());
      await _tell(
        tester,
        core,
        const BotsChanged(
          bots: <BusinessBot>[
            BusinessBot(
              bot: _bot,
              name: 'Helper',
              rights: <BotRight>{BotRight.reply},
              reach: BotReach(fresh: true),
            ),
          ],
        ),
      );
      expect(find.byType(BotEditor), findsNothing);
      core.duty.take();
      await _press(tester, find.text(_l10n.dutyBotRights(1)));
      await _press(tester, find.text(_l10n.dutyBotDisconnect));
      expect(core.duty.take(), isEmpty);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.dutyBotDisconnect),
      );
      expect(core.duty.take(), <String>['disconnectBot($_bot)']);
    });
  });

  group('a connected bot', () {
    Future<_Core> edit(WidgetTester tester, BusinessBot bot) async {
      final _Core core = await _show(tester);
      await openPage(tester, _l10n, _l10n.dutyBots);
      await _tell(tester, core, BotsChanged(bots: <BusinessBot>[bot]));
      core.duty.take();
      await _press(tester, find.text(_l10n.dutyBotRights(bot.rights.length)));
      return core;
    }

    Finder save() => find.widgetWithText(FilledButton, _l10n.composerSave);

    testWidgets('never sees the hidden ones after a change of the mode', (
      WidgetTester tester,
    ) async {
      final _Core core = await edit(
        tester,
        const BusinessBot(
          bot: _bot,
          name: 'Helper',
          reach: BotReach(except: true),
          chosen: <NamedChat>[NamedChat(_ann, title: 'Ann')],
        ),
      );
      await _press(tester, find.text(_l10n.dutyReachExcept));
      await _press(tester, find.text(_l10n.dutyReachFresh));
      await _press(tester, save());
      expect(core.duty.take(), <String>[
        'connectBot(bot $_bot  new true except false ()/($_ann))',
      ]);
    });

    testWidgets('keeps its settings when they did not fit', (
      WidgetTester tester,
    ) async {
      final _Core core = await edit(
        tester,
        const BusinessBot(
          bot: _bot,
          name: 'Helper',
          trust: Trust.scam,
          reach: BotReach(existing: true),
          except: <NamedChat>[NamedChat(_ann, title: 'Ann')],
          whole: false,
        ),
      );
      expect(find.text(_l10n.dutyBotCut), findsOneWidget);
      expect(find.text(_l10n.dutyScamHint), findsOneWidget);
      expect(tester.widget<FilledButton>(save()).onPressed, isNull);
      await _press(tester, find.text(_l10n.dutyBotDisconnect));
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.dutyBotDisconnect),
      );
      expect(core.duty.take(), <String>['disconnectBot($_bot)']);
    });
  });

  testWidgets('link previews are off until the person asks', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester);
    await openPage(tester, _l10n, _l10n.talkTitle);
    core.talk.take();
    await _press(tester, find.text(_l10n.dutyPreviews));
    final ChatPrefs prefs =
        core.talk.calls.single.positionalArguments.single as ChatPrefs;
    expect((prefs.previews, prefs.forAll), (true, true));
  });
}
