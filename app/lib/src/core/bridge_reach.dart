import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api.dart' as rust show MediaKind;
import '../rust/api/reach.dart' as rust;
import 'acts.dart';
import 'bridge_act.dart' show replyTo;
import 'bridge_core_client.dart';
import 'bridge_duty.dart';
import 'bridge_talk.dart';
import 'chats.dart';
import 'duty.dart';
import 'panel.dart';
import 'reach.dart';

/// Команди цієї частини справжньому ядру.
class BridgeReach implements ReachClient {
  const BridgeReach();

  @override
  void press(
    int chat,
    int id,
    int key, {
    PressConsent how = const PressConsent(),
  }) => rust.pressKey(
    chat: chat,
    id: id,
    key: key,
    consent: rust.PressConsent(
      sure: how.sure,
      write: how.write,
      phone: how.phone,
      plain: how.plain,
    ),
  );

  @override
  void givePhone(int chat, int id, int key) =>
      rust.givePhone(chat: chat, id: id, key: key);

  @override
  void giveSpot(int chat, int id, int key, Spot spot) => rust.giveSpot(
    chat: chat,
    id: id,
    key: key,
    lat: spot.lat,
    long: spot.long,
  );

  @override
  void givePeer(int chat, int id, int key, int peer) =>
      rust.givePeer(chat: chat, id: id, key: key, peer: peer);

  @override
  void open(int chat, int id, ThingKind what, {bool sure = false}) =>
      rust.openThing(
        chat: chat,
        id: id,
        what: rust.ThingKind.values.byName(what.name),
        sure: sure,
      );

  @override
  bool askInline(int number, int chat, String text) =>
      rust.askInline(number: number, chat: chat, text: text);

  @override
  void actInline(int number, InlineAct act) => rust.actInline(
    number: number,
    act: rust.InlineAct.values.byName(act.name),
  );

  @override
  void pickInline(
    int number,
    int item,
    Room room, {
    ReplySpot reply = ReplySpot.none,
    bool quiet = false,
  }) => rust.pickInline(
    number: number,
    item: item,
    chat: room.chat,
    topic: room.topic,
    reply: replyTo(reply),
    quiet: quiet,
  );

  @override
  bool askHints(int number, Room room, HintKind what, String text) =>
      rust.askHints(
        number: number,
        chat: room.chat,
        topic: room.topic,
        what: rust.HintKind.values.byName(what.name),
        text: text,
      );

  @override
  void sendSpot(
    int number,
    Room room,
    Spot spot, {
    ReplySpot reply = ReplySpot.none,
  }) => rust.sendSpot(
    number: number,
    chat: room.chat,
    topic: room.topic,
    reply: replyTo(reply),
    lat: spot.lat,
    long: spot.long,
  );

  @override
  void sendContact(
    int number,
    Room room,
    int user, {
    ReplySpot reply = ReplySpot.none,
  }) => rust.sendContact(
    number: number,
    chat: room.chat,
    topic: room.topic,
    reply: replyTo(reply),
    user: user,
  );

  @override
  void showFlat(int chat, {required bool on}) =>
      rust.showForumFlat(chat: chat, on_: on);

  @override
  bool orderTopics(int chat, List<int> topics) =>
      rust.orderTopics(chat: chat, topics: Int32List.fromList(topics));

  @override
  void showSaved({required bool on}) => rust.showSaved(on_: on);

  @override
  void answerJoin(int number, {required bool yes}) =>
      rust.answerJoin(number: number, yes: yes);

  @override
  bool find(int number, Quest quest, String query) => rust.findMessages(
    number: number,
    quest: rust.QuestInfo(
      chat: quest.room.chat,
      topic: quest.room.topic,
      filter: filterTo(quest.filter),
      from: quest.from,
      since: quest.since,
      until: quest.until,
      public: quest.public,
      tag: switch (quest.tag) {
        final ReactionMark mark => reactionMarkTo(mark),
        null => null,
      },
    ),
    query: query,
  );

  @override
  Spot? readSpot(String text) => switch (rust.readSpot(text: text)) {
    final rust.GeoInfo spot => _spot(spot),
    null => null,
  };
}

Spot _spot(rust.GeoInfo spot) => Spot(
  spot.lat,
  spot.long,
  title: spot.title,
  address: spot.address,
  until: spot.until,
);

BotKeys _keys(List<rust.KeyRow> rows) => <List<BotKey>>[
  for (final rust.KeyRow row in rows)
    <BotKey>[
      for (final rust.KeyInfo key in row.keys)
        BotKey(
          key.text,
          kind: KeyKind.values.byName(key.kind.name),
          look: KeyLook.values.byName(key.look.name),
        ),
    ],
];

MessageReach messageReachFrom(rust.MessageReach reach) => MessageReach(
  keys: _keys(reach.keys),
  card: switch (reach.card) {
    final rust.WebCardInfo card => WebCard(
      site: card.site,
      title: card.title,
      text: card.text,
      url: card.url,
      large: card.large,
      seconds: card.seconds,
    ),
    null => null,
  },
  spot: switch (reach.spot) {
    final rust.GeoInfo spot => _spot(spot),
    null => null,
  },
  contact: switch (reach.contact) {
    final rust.ContactInfo contact => ContactCard(
      name: contact.name,
      phone: contact.phone,
      user: contact.user,
      known: contact.known,
    ),
    null => null,
  },
  comments: switch (reach.comments) {
    final rust.CommentsInfo comments => Comments(
      comments.count,
      fresh: comments.fresh,
    ),
    null => null,
  },
  deed: deedFrom(reach.deed),
  via: reach.via,
);

/// Новина мосту для екранів; `null` — міст не сказав нічого.
ReachNews? reachNews(rust.ReachInfo info) {
  if (info.board case final rust.BoardInfo board) {
    return BoardChanged(
      chat: board.chat,
      topic: board.topic,
      id: board.id,
      once: board.once,
      fixed: board.fixed,
      small: board.small,
      reply: board.reply,
      used: board.used,
      hint: board.hint,
      keys: _keys(board.keys),
    );
  }
  if (info.commands case final rust.CommandListInfo list) {
    return CommandsChanged(
      chat: list.chat,
      menu: MenuKind.values.byName(list.menu.name),
      commands: <BotCommand>[
        for (final rust.CommandInfo one in list.commands)
          BotCommand(one.command, about: one.about, bot: one.bot),
      ],
    );
  }
  if (info.pressed case final rust.PressedInfo one) {
    return KeyPressed(
      chat: one.chat,
      id: one.id,
      key: one.key,
      step: PressStep.values.byName(one.step.name),
      text: one.text,
      bot: one.bot,
      later: switch (one.later) {
        final rust.KeyKind kind => KeyKind.values.byName(kind.name),
        null => null,
      },
      whom: switch (one.whom) {
        final rust.PeerWanted whom => PeerWanted.values.byName(whom.name),
        null => null,
      },
      choose: one.choose,
      write: one.write,
      phone: one.phone,
      quiz: one.quiz,
    );
  }
  if (info.inline case final rust.InlineListInfo list) {
    return InlineFound(
      number: list.number,
      step: InlineStep.values.byName(list.step.name),
      bot: list.bot,
      hint: list.hint,
      gallery: list.gallery,
      start: list.start,
      more: list.more,
      button: list.button,
      items: <InlineItem>[
        for (final rust.InlineItemInfo one in list.items)
          InlineItem(
            title: one.title,
            about: one.about,
            seconds: one.seconds,
            doc: one.doc == 0
                ? null
                : StockDoc(
                    id: one.doc,
                    media: Media(
                      width: one.width,
                      height: one.height,
                      picture: one.kind == rust.MediaKind.picture,
                      kind: mediaKindFrom(one.kind),
                      tiny: one.tinyWidth == 0
                          ? null
                          : Pixels(
                              width: one.tinyWidth,
                              height: one.tinyHeight,
                              rgba: one.tiny,
                            ),
                    ),
                  ),
          ),
      ],
    );
  }
  if (info.hints case final rust.HintListInfo list) {
    return HintsFound(list.number, <Hint>[
      for (final rust.HintInfo one in list.hints)
        Hint(one.title, chat: one.chat, name: one.name, photo: one.photo),
    ]);
  }
  if (info.join case final rust.JoinInfo one) {
    return JoinAsked(
      number: one.number,
      step: JoinStep.values.byName(one.step.name),
      title: one.title,
      about: one.about,
      channel: one.channel,
      members: one.members,
      names: one.names,
      request: one.request,
      trust: trustFrom(one.trust),
    );
  }
  if (info.saved case final rust.SavedListInfo list) {
    return SavedChanged(
      chat: list.chat,
      loading: list.loading,
      premium: list.premium,
      tags: <SavedTag>[
        for (final rust.SavedTagInfo tag in list.tags)
          SavedTag(
            reactionMarkFrom(tag.mark),
            title: tag.title,
            count: tag.count,
          ),
      ],
      chats: <SavedChat>[
        for (final rust.SavedChatInfo one in list.chats)
          SavedChat(
            topic: one.topic,
            from: one.from,
            kind: chatKindFrom(one.kind),
            title: one.title,
            photo: one.photo,
            pinned: one.pinned,
            date: one.date,
            text: one.text,
          ),
      ],
    );
  }
  return null;
}

Deed? deedFrom(rust.DeedInfo? deed) => switch (deed) {
  final rust.DeedInfo deed => Deed(
    DeedKind.values.byName(deed.kind.name),
    number: deed.number,
    text: deed.text,
    names: deed.names,
  ),
  null => null,
};
