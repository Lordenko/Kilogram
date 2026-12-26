import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api.dart' as rust show ChatRefusedWhy, PickedLook;
import '../rust/api/act.dart' as rust;
import '../rust/api/duty.dart' as rust show ReactionMarkInfo;
import '../rust/api/talk.dart' as rust show ForwardLook;
import 'acts.dart';
import 'bridge_core_client.dart';
import 'bridge_duty.dart';
import 'bridge_talk.dart';
import 'media.dart';
import 'talk.dart';

/// Команди дій справжньому ядру.
class BridgeAct implements ActClient {
  const BridgeAct();

  @override
  bool onChats(RowAct act, List<int> chats) => rust.actOnChats(
    act: switch (act) {
      RowAct.read => rust.RowAct.read,
      RowAct.unread => rust.RowAct.unread,
      RowAct.archive => rust.RowAct.archive,
      RowAct.unarchive => rust.RowAct.unarchive,
      RowAct.clear => rust.RowAct.clear,
      RowAct.clearBoth => rust.RowAct.clearBoth,
      RowAct.delete => rust.RowAct.delete,
      RowAct.deleteBoth => rust.RowAct.deleteBoth,
      RowAct.destroy => rust.RowAct.destroy,
    },
    chats: Int64List.fromList(chats),
  );

  @override
  bool mute(List<int> chats, {required int until}) =>
      rust.muteChats(until: until, chats: Int64List.fromList(chats));

  @override
  bool pin(ChatPlace place, List<int> chats, {required bool on}) =>
      rust.pinChats(
        place: placeTo(place),
        on_: on,
        chats: Int64List.fromList(chats),
      );

  @override
  void readAll(ChatPlace place) => rust.readAllChats(place: placeTo(place));

  @override
  void setLives(int chat, int seconds) =>
      rust.setChatLives(chat: chat, seconds: seconds);

  @override
  bool deleteMessages(int chat, List<int> ids, {required bool forAll}) => rust
      .deleteMessages(chat: chat, forAll: forAll, ids: Int64List.fromList(ids));

  @override
  bool spread(
    List<int> ids, {
    required int from,
    required List<Room> to,
    ForwardLook look = ForwardLook.whole,
  }) => rust.spreadMessages(
    from: from,
    to: <rust.PlaceInfo>[
      for (final Room room in to)
        rust.PlaceInfo(chat: room.chat, topic: room.topic, id: 0),
    ],
    ids: Int64List.fromList(ids),
    look: lookTo(look),
  );

  @override
  void seek(Room room, SeekTo to) => rust.seekInChat(
    chat: room.chat,
    topic: room.topic,
    to: switch (to) {
      SeekTo.mention => rust.SeekTo.mention,
      SeekTo.reaction => rust.SeekTo.reaction,
      SeekTo.start => rust.SeekTo.start,
      SeekTo.mentionsSeen => rust.SeekTo.mentionsSeen,
      SeekTo.reactionsSeen => rust.SeekTo.reactionsSeen,
    },
  );

  @override
  void seekDate(Room room, int date) =>
      rust.seekDate(chat: room.chat, topic: room.topic, date: date);

  @override
  void askWho(int chat, int id) => rust.askWho(chat: chat, id: id);

  @override
  bool report(int chat, List<int> ids) =>
      rust.reportMessages(chat: chat, ids: Int64List.fromList(ids));

  @override
  bool goOnReport(int chat, {int option = 0, String comment = ''}) =>
      rust.goOnReport(chat: chat, option: option, comment: comment);

  @override
  void askLink(int chat, int id) => rust.askMessageLink(chat: chat, id: id);

  @override
  void peek(Room room, {int at = 0}) =>
      rust.peekChat(chat: room.chat, topic: room.topic, at: at);

  @override
  void showInvites(int folder) => rust.showInvites(folder: folder);

  @override
  bool createInvite(int folder, List<int> chats) =>
      rust.createInvite(folder: folder, chats: Int64List.fromList(chats));

  @override
  void dropInvite(int folder, int at) =>
      rust.dropInvite(folder: folder, at: at);

  @override
  bool acceptInvite(List<int> chats) =>
      rust.acceptInvite(chats: Int64List.fromList(chats));

  @override
  void showTags({required bool on}) => rust.showTags(on_: on);

  @override
  void colorTag(int folder, int? color) =>
      rust.colorTag(folder: folder, color: color);

  @override
  bool replaceFile(
    int chat,
    int id,
    String text, {
    List<Mark> marks = const <Mark>[],
    required PickedLook look,
    bool hd = false,
  }) => rust.replaceFile(
    chat: chat,
    id: id,
    text: text,
    marks: marksTo(marks),
    look: pickedLook(look),
    hd: hd,
  );
}

rust.PickedLook pickedLook(PickedLook look) => rust.PickedLook(
  place: look.place,
  photo: look.photo,
  spoiler: look.spoiler,
  text: look.text,
  marks: marksTo(look.marks),
);

rust.ReplySpot replyTo(ReplySpot reply) =>
    rust.ReplySpot(id: reply.id, start: reply.start, len: reply.len);

ReplySpot replyFrom(rust.ReplySpot reply) =>
    ReplySpot(reply.id, start: reply.start, len: reply.len);

rust.ForwardLook lookTo(ForwardLook look) => switch (look) {
  ForwardLook.whole => rust.ForwardLook.whole,
  ForwardLook.noAuthor => rust.ForwardLook.noAuthor,
  ForwardLook.noCaption => rust.ForwardLook.noCaption,
};

ChatActs chatActsFrom(rust.ChatActs acts) => ChatActs(
  clear: acts.clear,
  clearBoth: acts.clearBoth,
  delete: acts.delete,
  deleteBoth: acts.deleteBoth,
  leave: acts.leave,
  destroy: acts.destroy,
  lives: acts.lives,
  mute: acts.mute,
  report: acts.report,
  link: acts.link,
  mark: acts.mark,
);

/// Новина мосту для екранів; `null` — міст не сказав нічого.
ActNews? actNews(rust.ActInfo info) {
  if (info.place case final rust.PlaceInfo place) {
    return PlaceFound(Room(place.chat, topic: place.topic), place.id);
  }
  if (info.who case final rust.WhoInfo who) {
    return WhoChanged(
      chat: who.chat,
      id: who.id,
      loading: who.loading,
      known: who.known,
      all: <Someone>[
        for (final rust.SomeoneInfo one in who.all)
          Someone(
            peer: one.peer,
            name: one.name,
            photo: one.photo,
            date: one.date,
            mark: switch (one.mark) {
              final rust.ReactionMarkInfo mark => reactionMarkFrom(mark),
              null => null,
            },
          ),
      ],
    );
  }
  if (info.reported case final rust.ReportInfo report) {
    return ReportChanged(
      chat: report.chat,
      step: switch (report.step) {
        rust.ReportStep.choose => ReportStep.choose,
        rust.ReportStep.explain => ReportStep.explain,
        rust.ReportStep.mustExplain => ReportStep.mustExplain,
        rust.ReportStep.done => ReportStep.done,
        rust.ReportStep.failed => ReportStep.failed,
      },
      title: report.title,
      options: report.options,
    );
  }
  if (info.link case final rust.MessageLinkInfo link) {
    return LinkFound(chat: link.chat, id: link.id, url: link.url);
  }
  if (info.invites case final rust.InviteListInfo list) {
    return InvitesChanged(
      folder: list.folder,
      loading: list.loading,
      trouble: switch (list.why) {
        final rust.ChatRefusedWhy why => refusalFrom(why),
        null => null,
      },
      invites: <Invite>[
        for (final rust.InviteInfo invite in list.invites)
          Invite(invite.url, at: invite.at, chats: invite.chats),
      ],
      chats: _chats(list.chats),
    );
  }
  if (info.invited case final rust.InvitedInfo invited) {
    return InvitedFound(
      found: invited.found,
      title: invited.title,
      joined: invited.joined,
      chats: _chats(invited.chats),
    );
  }
  if (info.tags case final rust.TagListInfo list) {
    return TagsChanged(
      on: list.on_,
      allowed: list.allowed,
      tags: <FolderTag>[
        for (final rust.TagInfo tag in list.tags)
          FolderTag(tag.folder, tag.color),
      ],
    );
  }
  return null;
}

List<InviteChat> _chats(List<rust.InviteChatInfo> chats) => <InviteChat>[
  for (final rust.InviteChatInfo chat in chats)
    InviteChat(chat.chat, title: chat.title, on: chat.on_),
];
