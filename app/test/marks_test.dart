import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/chats/acts.dart';
import 'package:kilogram/src/chats/chats.dart';
import 'package:kilogram/src/chats/films.dart';
import 'package:kilogram/src/chats/following.dart';
import 'package:kilogram/src/chats/marks.dart';
import 'package:kilogram/src/chats/music.dart';
import 'package:kilogram/src/chats/once_show.dart';
import 'package:kilogram/src/chats/pictures.dart';
import 'package:kilogram/src/chats/voices.dart';
import 'package:kilogram/src/chats/wardrobe.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';

import 'support.dart' show HeardStudio;

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  List<Mark> marks = const <Mark>[];
  int topic = 0;

  @override
  bool editText(
    int chat,
    int id,
    String text, {
    List<Mark> marks = const <Mark>[],
  }) {
    this.marks = marks;
    return true;
  }

  @override
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  }) {
    this.topic = topic;
    return true;
  }
}

/// Позначене після виправлення: самі шматки тексту.
List<String> _kept(
  String was,
  String now,
  int start,
  int len, {
  MarkKind kind = MarkKind.bold,
}) => <String>[
  for (final Mark mark in marksAfterEdit(was, now, <Mark>[
    Mark(kind, start, len),
  ]))
    now.substring(mark.start, mark.end),
];

void main() {
  test('formatting stays where it was when the text around it changes', () {
    expect(_kept('one two six', 'one two six', 4, 3), <String>['two']);
    expect(_kept('one two six', 'once two six', 4, 3), <String>['two']);
    expect(_kept('one two six', 'one two seven', 4, 3), <String>['two']);
    expect(_kept('one two six', 'two six', 4, 3), <String>['two']);
    // Дописане впритул — не позначене.
    expect(_kept('one two', 'one two!', 4, 3), <String>['two']);
    expect(_kept('two one', '«two one', 0, 3), <String>['two']);
  });

  test('formatting follows a change inside of it', () {
    expect(_kept('one two six', 'one tooo six', 4, 3), <String>['tooo']);
    expect(_kept('one two six', 'one TWO six', 4, 3), <String>['TWO']);
    expect(_kept('one two six', 'one  six', 4, 3), <String>[]);
    expect(_kept('one two six', '', 4, 3), <String>[]);
    // Заміна накрила лише край.
    expect(_kept('one two six', 'one tw++ix', 4, 3), <String>['tw']);
    expect(_kept('one two six', 'on--wo six', 4, 3), <String>['wo']);
  });

  test('a picture is dropped with the character it replaces', () {
    const String was = 'a 😀 b';
    List<String> kept(String now) =>
        _kept(was, now, 2, 2, kind: MarkKind.emoji);
    expect(kept('ab 😀 b'), <String>['😀']);
    // Половина символу в них спільна.
    expect(kept('a 😁 b'), <String>[]);
    expect(kept('a  b'), <String>[]);
  });

  test('what a mark says goes along with it', () {
    final Mark moved = marksAfterEdit('a b', 'aa b', const <Mark>[
      Mark(MarkKind.link, 2, 1, detail: 'https://example.org', number: 7),
    ]).single;
    expect(
      (moved.kind, moved.start, moved.len, moved.detail, moved.number),
      (MarkKind.link, 3, 1, 'https://example.org', 7),
    );
  });

  test('an edit keeps the formatting, and a message goes to its topic', () {
    final _Core core = _Core();
    final VoiceShow voices = VoiceShow(core, (int chat, PlayTrouble why) {});
    final Films films = Films(core, (int chat, PlayTrouble why) {});
    final Acts acts = Acts(
      core.acts,
      onPlace: (PlaceFound place) {},
      onLink: (LinkFound link) {},
    );
    final OpenChat chat = OpenChat(
      core,
      const ChatRow(chat: 1, kind: ChatKind.group, title: 'title'),
      room: PictureRoom(),
      once: OnceShow(
        core,
        (int chat, FileTrouble trouble) {},
        voices: voices,
        films: films,
      ),
      voices: voices,
      music: MusicShow(HeardStudio()),
      films: films,
      confirms: () => false,
      following: Following(
        core.duty,
        core.reach,
        (LinkFollowed link, {required bool starts}) {},
      ),
      acts: acts,
      wardrobe: Wardrobe(core),
    );
    addTearDown(chat.dispose);
    addTearDown(acts.dispose);
    addTearDown(chat.once.dispose);
    addTearDown(voices.dispose);
    addTearDown(films.dispose);
    const Message message = Message(
      id: 5,
      date: 1,
      text: 'one two',
      more: MessageMore(marks: <Mark>[Mark(MarkKind.spoiler, 4, 3)]),
    );
    expect(
      chat.edit(
        message,
        Marked(
          'once two',
          marksAfterEdit(message.text, 'once two', message.more.marks),
        ),
      ),
      isTrue,
    );
    expect(
      <(MarkKind, int, int)>[
        for (final Mark mark in core.marks) (mark.kind, mark.start, mark.len),
      ],
      <(MarkKind, int, int)>[(MarkKind.spoiler, 5, 3)],
    );
    chat.apply(
      const ChatChanged(
        ChatInfo(
          chat: 1,
          kind: ChatKind.group,
          title: 'title',
          more: ChatMore(forum: true, topic: Topic(topic: 7, title: 'topic')),
        ),
      ),
    );
    chat.window.end = true;
    expect(chat.send('text'), isTrue);
    expect(core.topic, 7);
  });
}
