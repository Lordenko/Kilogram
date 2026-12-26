import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api.dart' as rust show ChatRefusedWhy;
import '../rust/api/duty.dart' as rust;
import 'bridge_act.dart';
import 'bridge_core_client.dart';
import 'bridge_talk.dart';
import 'duty.dart';
import 'talk.dart';

/// Команди справжньому ядру.
class BridgeDuty implements DutyClient {
  const BridgeDuty();

  @override
  void askReactions(int chat, int id) => rust.askReactions(chat: chat, id: id);

  @override
  bool setReaction(int chat, int id, ReactionMark mark, {required bool on}) =>
      rust.setReaction(chat: chat, id: id, mark: reactionMarkTo(mark), on_: on);

  @override
  bool votePoll(int chat, int id, List<int> answers) =>
      rust.votePoll(chat: chat, id: id, answers: Uint8List.fromList(answers));

  @override
  void closePoll(int chat, int id) => rust.closePoll(chat: chat, id: id);

  @override
  bool createPoll(int number, NewPoll poll) => rust.createPoll(
    new_: rust.NewPollInfo(
      number: number,
      chat: poll.chat,
      topic: poll.topic,
      question: poll.question,
      answers: poll.answers,
      publicVotes: poll.publicVotes,
      multiple: poll.multiple,
      correct: poll.correct,
      solution: poll.solution,
    ),
  );

  @override
  void watchLater(int chat) => rust.watchLater(chat: chat);

  @override
  bool sendLater(int number, Draft message, {required int? date}) =>
      rust.sendLater(
        number: number,
        chat: message.chat,
        topic: message.topic,
        reply: replyTo(message.reply),
        date: date ?? whenOnline,
        text: message.text,
        marks: marksTo(message.marks),
      );

  @override
  void moveLater(int chat, int id, int date) =>
      rust.moveLater(chat: chat, id: id, date: date);

  @override
  void sendLaterNow(int chat, int id) => rust.sendLaterNow(chat: chat, id: id);

  @override
  void deleteLater(int chat, int id) => rust.deleteLater(chat: chat, id: id);

  @override
  void adSeen(int ad) => rust.adSeen(ad: ad);

  @override
  void clickAd(int ad, {bool media = false, bool full = false}) =>
      rust.clickAd(ad: ad, media: media, full: full);

  @override
  void openAd(int ad) => rust.openAd(ad: ad);

  @override
  void reportAd(int ad, {int? option}) => rust.reportAd(ad: ad, option: option);

  @override
  void showCard(int chat) => rust.showCard(chat: chat);

  @override
  void showFacts(int chat, int id) => rust.showFacts(chat: chat, id: id);

  @override
  void protectChat(int chat, {required bool on}) =>
      rust.protectChat(chat: chat, on_: on);

  @override
  void answerUnprotect(int chat, int id, {required bool yes}) =>
      rust.answerUnprotect(chat: chat, id: id, yes: yes);

  @override
  void pauseBot(int chat, {required bool on}) =>
      rust.pauseBot(chat: chat, on_: on);

  @override
  void removeBot(int chat) => rust.removeBot(chat: chat);

  @override
  void manageBot(int chat, {bool sure = false}) =>
      rust.manageBot(chat: chat, sure: sure);

  @override
  void askBots() => rust.askBots();

  @override
  bool findBot(String name) => rust.findBot(name: name);

  @override
  bool connectBot(BusinessBot bot) => rust.connectBot(
    bot: bot.bot,
    rights: bot.rights.map(_rightTo).toList(growable: false),
    reach: rust.BotReach(
      existing: bot.reach.existing,
      fresh: bot.reach.fresh,
      contacts: bot.reach.contacts,
      strangers: bot.reach.strangers,
      except: bot.reach.except,
    ),
    chosen: _numbers(bot.chosen),
    except: _numbers(bot.except),
  );

  @override
  void disconnectBot(int bot) => rust.disconnectBot(bot: bot);

  @override
  void openLink(int chat, int id, int at, {bool sure = false}) =>
      rust.openLink(chat: chat, id: id, at: at, sure: sure);

  @override
  void startBot(int chat) => rust.startBot(chat: chat);
}

Int64List _numbers(List<NamedChat> chats) =>
    Int64List.fromList(<int>[for (final NamedChat chat in chats) chat.chat]);

/// Новина мосту для екранів; `null` — міст не сказав нічого.
DutyNews? dutyNews(rust.DutyInfo info) {
  if (info.choice case final rust.ReactionChoiceInfo choice) {
    return ReactionChoice(
      chat: choice.chat,
      id: choice.id,
      limit: choice.limit,
      marks: choice.marks.map(reactionMarkFrom).toList(growable: false),
    );
  }
  if (info.later case final rust.LaterListInfo list) {
    return LaterChanged(
      chat: list.chat,
      loading: list.loading,
      messages: list.messages.map(messageFrom).toList(growable: false),
    );
  }
  if (info.posted case final rust.PostedInfo posted) {
    return PostAnswered(
      posted.number,
      reason: switch (posted.why) {
        final rust.ChatRefusedWhy why => refusalFrom(why),
        null => null,
      },
    );
  }
  if (info.ads case final rust.AdListInfo list) {
    return AdsChanged(
      chat: list.chat,
      place: switch (list.place) {
        rust.AdPlace.post => AdPlace.post,
        rust.AdPlace.bar => AdPlace.bar,
        rust.AdPlace.search => AdPlace.search,
      },
      between: list.between,
      ads: list.ads.map(_ad).toList(growable: false),
    );
  }
  if (info.report case final rust.AdReportInfo report) {
    return AdReported(
      ad: report.ad,
      step: switch (report.step) {
        rust.AdReportStep.choose => AdReportStep.choose,
        rust.AdReportStep.done => AdReportStep.done,
        rust.AdReportStep.hidden => AdReportStep.hidden,
        rust.AdReportStep.premium => AdReportStep.premium,
        rust.AdReportStep.expired => AdReportStep.expired,
        rust.AdReportStep.failed => AdReportStep.failed,
      },
      title: report.title,
      options: report.options,
    );
  }
  if (info.card case final rust.ChatCardInfo card) {
    return CardChanged(_card(card));
  }
  if (info.facts case final rust.MessageFactsInfo facts) {
    return FactsShown(_facts(facts));
  }
  if (info.bots case final rust.BotListInfo list) {
    return BotsChanged(
      loading: list.loading,
      bots: list.bots.map(_bot).toList(growable: false),
      found: switch (list.found) {
        final rust.FoundBotInfo found => FoundBot(
          bot: found.bot,
          name: found.name,
          trust: trustFrom(found.trust),
          business: found.business,
        ),
        null => null,
      },
    );
  }
  if (info.link case final rust.LinkInfo link) {
    return LinkFollowed(
      step: switch (link.step) {
        rust.LinkStep.confirm => LinkStep.confirm,
        rust.LinkStep.opened => LinkStep.opened,
        rust.LinkStep.chat => LinkStep.chat,
        rust.LinkStep.start => LinkStep.start,
        rust.LinkStep.unsupported => LinkStep.unsupported,
        rust.LinkStep.failed => LinkStep.failed,
      },
      ad: link.ad,
      url: link.url,
      chat: link.chat,
      topic: link.topic,
      at: link.at,
    );
  }
  return null;
}

Trust trustFrom(rust.TrustKind trust) => switch (trust) {
  rust.TrustKind.none => Trust.none,
  rust.TrustKind.verified => Trust.verified,
  rust.TrustKind.scam => Trust.scam,
  rust.TrustKind.fake => Trust.fake,
};

rust.ReactionMarkInfo reactionMarkTo(ReactionMark mark) =>
    rust.ReactionMarkInfo(
      emoji: mark.emoji,
      custom: mark.custom,
      paid: mark.paid,
    );

ReactionMark reactionMarkFrom(rust.ReactionMarkInfo mark) => switch (mark) {
  _ when mark.paid => const ReactionMark.star(),
  _ when mark.custom != 0 => ReactionMark.custom(mark.custom),
  _ => ReactionMark.emoji(mark.emoji),
};

List<Reaction> reactionsFrom(List<rust.ReactionInfo> all) => <Reaction>[
  for (final rust.ReactionInfo one in all)
    Reaction(reactionMarkFrom(one.mark), count: one.count, mine: one.mine),
];

Poll? pollFrom(rust.PollInfo? poll) => switch (poll) {
  null => null,
  _ => Poll(
    question: poll.question,
    answers: <PollAnswer>[
      for (final rust.AnswerInfo answer in poll.answers)
        PollAnswer(
          answer.text,
          voters: answer.voters,
          chosen: answer.chosen,
          correct: answer.correct,
        ),
    ],
    closed: poll.closed,
    publicVotes: poll.publicVotes,
    multiple: poll.multiple,
    quiz: poll.quiz,
    hidden: poll.hidden,
    subscribers: poll.subscribers,
    countries: poll.countries,
    voted: poll.voted,
    canVote: poll.canVote,
    canRetract: poll.canRetract,
    canClose: poll.canClose,
    closes: poll.closes,
    total: poll.total,
    solution: poll.solution,
  ),
};

Ad _ad(rust.AdInfo ad) => Ad(
  ad: ad.ad,
  recommended: ad.recommended,
  canReport: ad.canReport,
  title: ad.title,
  text: ad.text,
  marks: marksFrom(ad.marks),
  button: ad.button,
  sponsor: ad.sponsor,
  more: ad.more,
  color: ad.color,
  chat: ad.chat,
  trust: trustFrom(ad.trust),
);

ChatCard _card(rust.ChatCardInfo card) => ChatCard(
  chat: card.chat,
  kind: chatKindFrom(card.kind),
  loading: card.loading,
  name: card.name,
  about: card.about,
  members: card.members,
  dc: card.dc,
  trust: trustFrom(card.trust),
  risk: card.risk,
  guard: switch (card.guard) {
    rust.GuardKind.off => Guard.off,
    rust.GuardKind.mine => Guard.mine,
    rust.GuardKind.theirs => Guard.theirs,
    rust.GuardKind.chat => Guard.chat,
  },
  canGuard: card.canGuard,
  later: card.later,
  bot: switch (card.bot) {
    final rust.BotBarInfo bar => BotBar(
      bot: bar.bot,
      name: bar.name,
      canReply: bar.canReply,
      paused: bar.paused,
    ),
    null => null,
  },
);

MessageFacts _facts(rust.MessageFactsInfo facts) => MessageFacts(
  chat: facts.chat,
  id: facts.id,
  from: facts.from,
  date: facts.date,
  edited: facts.edited,
  via: facts.via,
  views: facts.views,
  forwards: facts.forwards,
  origin: facts.origin,
  originDate: facts.originDate,
  album: facts.album,
  dc: facts.dc,
  file: facts.file,
  size: facts.size,
  mime: facts.mime,
);

List<NamedChat> _named(List<rust.NamedChatInfo> all) => <NamedChat>[
  for (final rust.NamedChatInfo one in all)
    NamedChat(one.chat, title: one.title),
];

BusinessBot _bot(rust.BusinessBotInfo bot) => BusinessBot(
  bot: bot.bot,
  name: bot.name,
  trust: trustFrom(bot.trust),
  rights: bot.rights.map(_rightFrom).toSet(),
  reach: BotReach(
    existing: bot.reach.existing,
    fresh: bot.reach.fresh,
    contacts: bot.reach.contacts,
    strangers: bot.reach.strangers,
    except: bot.reach.except,
  ),
  chosen: _named(bot.chosen),
  except: _named(bot.except),
  whole: bot.whole,
  date: bot.date,
  device: bot.device,
  location: bot.location,
);

BotRight _rightFrom(rust.BotRight right) => switch (right) {
  rust.BotRight.reply => BotRight.reply,
  rust.BotRight.read => BotRight.read,
  rust.BotRight.deleteSent => BotRight.deleteSent,
  rust.BotRight.deleteReceived => BotRight.deleteReceived,
  rust.BotRight.name => BotRight.name,
  rust.BotRight.bio => BotRight.bio,
  rust.BotRight.photo => BotRight.photo,
  rust.BotRight.username => BotRight.username,
  rust.BotRight.gifts => BotRight.gifts,
  rust.BotRight.sellGifts => BotRight.sellGifts,
  rust.BotRight.giftSettings => BotRight.giftSettings,
  rust.BotRight.moveGifts => BotRight.moveGifts,
  rust.BotRight.stars => BotRight.stars,
  rust.BotRight.stories => BotRight.stories,
};

rust.BotRight _rightTo(BotRight right) => switch (right) {
  BotRight.reply => rust.BotRight.reply,
  BotRight.read => rust.BotRight.read,
  BotRight.deleteSent => rust.BotRight.deleteSent,
  BotRight.deleteReceived => rust.BotRight.deleteReceived,
  BotRight.name => rust.BotRight.name,
  BotRight.bio => rust.BotRight.bio,
  BotRight.photo => rust.BotRight.photo,
  BotRight.username => rust.BotRight.username,
  BotRight.gifts => rust.BotRight.gifts,
  BotRight.sellGifts => rust.BotRight.sellGifts,
  BotRight.giftSettings => rust.BotRight.giftSettings,
  BotRight.moveGifts => rust.BotRight.moveGifts,
  BotRight.stars => rust.BotRight.stars,
  BotRight.stories => rust.BotRight.stories,
};
