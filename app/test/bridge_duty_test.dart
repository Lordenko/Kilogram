import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/bridge_core_client.dart';
import 'package:kilogram/src/core/bridge_duty.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations_en.dart';
import 'package:kilogram/src/rust/api.dart' as api;
import 'package:kilogram/src/rust/api/duty.dart' as rust;
import 'package:kilogram/src/rust/api/talk.dart' as talk;
import 'package:kilogram/src/screens/chat_texts.dart';

T _news<T extends DutyNews>(rust.DutyInfo info) =>
    (coreEvent(api.FromCore(duty: info), setup: false) as DutyChanged).news
        as T;

List<String> _names(List<Enum> values) => <String>[
  for (final Enum value in values) value.name,
];

rust.AdInfo _ad({bool recommended = false}) => rust.AdInfo(
  ad: 7,
  recommended: recommended,
  canReport: true,
  title: 'title',
  text: 'text',
  marks: const <talk.MarkInfo>[
    talk.MarkInfo(
      kind: talk.MarkKind.bold,
      start: 1,
      len: 2,
      detail: '',
      number: 0,
    ),
  ],
  button: 'button',
  sponsor: 'sponsor',
  more: 'more',
  color: 5,
  chat: 9,
  trust: rust.TrustKind.scam,
);

rust.ChatCardInfo _card(rust.GuardKind guard, {rust.BotBarInfo? bot}) =>
    rust.ChatCardInfo(
      chat: 1,
      kind: api.ChatKind.person,
      loading: true,
      name: 'name',
      about: 'about',
      members: 2,
      dc: 4,
      trust: rust.TrustKind.fake,
      risk: true,
      guard: guard,
      canGuard: false,
      later: true,
      bot: bot,
    );

void main() {
  test('both sides name the same things', () {
    expect(_names(BotRight.values), _names(rust.BotRight.values));
    for (final rust.TrustKind trust in rust.TrustKind.values) {
      expect(trustFrom(trust).name, trust.name);
    }
    for (final rust.AdPlace place in rust.AdPlace.values) {
      final AdsChanged ads = _news(
        rust.DutyInfo(
          ads: rust.AdListInfo(
            chat: 1,
            place: place,
            between: 3,
            ads: const <rust.AdInfo>[],
          ),
        ),
      );
      expect((ads.place.name, ads.chat, ads.between), (place.name, 1, 3));
    }
    for (final rust.AdReportStep step in rust.AdReportStep.values) {
      final AdReported report = _news(
        rust.DutyInfo(
          report: rust.AdReportInfo(
            ad: 1,
            step: step,
            title: 'title',
            options: const <String>['a', 'b'],
          ),
        ),
      );
      expect(
        (report.step.name, report.ad, report.title),
        (step.name, 1, 'title'),
      );
      expect(report.options, <String>['a', 'b']);
    }
    for (final rust.LinkStep step in rust.LinkStep.values) {
      final LinkFollowed link = _news(
        rust.DutyInfo(
          link: rust.LinkInfo(
            step: step,
            ad: 1,
            url: 'url',
            chat: 2,
            topic: 3,
            at: 4,
          ),
        ),
      );
      expect((link.step.name, link.ad, link.url), (step.name, 1, 'url'));
      expect((link.chat, link.topic, link.at), (2, 3, 4));
    }
    for (final rust.GuardKind guard in rust.GuardKind.values) {
      final CardChanged card = _news(rust.DutyInfo(card: _card(guard)));
      expect(card.card.guard.name, guard.name);
    }
  });

  test('an advert is shown with everything the server said', () {
    final AdsChanged ads = _news(
      rust.DutyInfo(
        ads: rust.AdListInfo(
          chat: 1,
          place: rust.AdPlace.post,
          between: 0,
          ads: <rust.AdInfo>[_ad(), _ad(recommended: true)],
        ),
      ),
    );
    final Ad ad = ads.ads.first;
    expect((ad.ad, ad.recommended, ad.canReport), (7, false, true));
    expect((ad.title, ad.text, ad.button), ('title', 'text', 'button'));
    expect((ad.sponsor, ad.more, ad.color, ad.chat), ('sponsor', 'more', 5, 9));
    expect((ad.marks.single.kind, ad.marks.single.end), (MarkKind.bold, 3));
    expect(ads.ads.last.recommended, isTrue);
  });

  test('a poll keeps its fields', () {
    final Poll poll = pollFrom(
      const rust.PollInfo(
        question: 'question',
        closed: true,
        publicVotes: false,
        multiple: true,
        quiz: false,
        hidden: true,
        subscribers: false,
        countries: true,
        voted: false,
        canVote: true,
        canRetract: false,
        canClose: true,
        closes: 6,
        total: 5,
        solution: 'solution',
        answers: <rust.AnswerInfo>[
          rust.AnswerInfo(text: 'a', chosen: false, correct: true),
          rust.AnswerInfo(text: 'b', voters: 4, chosen: true, correct: false),
        ],
      ),
    )!;
    expect((poll.question, poll.solution), ('question', 'solution'));
    expect((poll.closes, poll.total), (6, 5));
    expect(
      <bool>[
        poll.closed,
        poll.publicVotes,
        poll.multiple,
        poll.quiz,
        poll.hidden,
        poll.subscribers,
        poll.countries,
        poll.voted,
        poll.canVote,
        poll.canRetract,
        poll.canClose,
      ],
      <bool>[for (int n = 0; n < 11; n++) n.isEven],
    );
    expect(
      <(String, int?, bool, bool)>[
        for (final PollAnswer answer in poll.answers)
          (answer.text, answer.voters, answer.chosen, answer.correct),
      ],
      <(String, int?, bool, bool)>[
        ('a', null, false, true),
        ('b', 4, true, false),
      ],
    );
  });

  test('a card keeps its fields', () {
    final ChatCard card = _news<CardChanged>(
      rust.DutyInfo(
        card: _card(
          rust.GuardKind.mine,
          bot: const rust.BotBarInfo(
            bot: 8,
            name: 'bot',
            canReply: true,
            paused: false,
          ),
        ),
      ),
    ).card;
    expect((card.chat, card.kind, card.loading), (1, ChatKind.person, true));
    expect((card.name, card.about, card.members), ('name', 'about', 2));
    expect((card.dc, card.trust, card.risk), (4, Trust.fake, true));
    expect((card.canGuard, card.later), (false, true));
    final BotBar bar = card.bot!;
    expect((bar.bot, bar.name, bar.canReply), (8, 'bot', true));
    expect(bar.paused, isFalse);
  });

  test('the rest keeps its fields', () {
    final ReactionChoice choice = _news(
      const rust.DutyInfo(
        choice: rust.ReactionChoiceInfo(
          chat: 1,
          id: 2,
          limit: 3,
          marks: <rust.ReactionMarkInfo>[
            rust.ReactionMarkInfo(emoji: 'x', custom: 0, paid: false),
          ],
        ),
      ),
    );
    expect((choice.chat, choice.id, choice.limit), (1, 2, 3));
    expect(choice.marks, const <ReactionMark>[ReactionMark.emoji('x')]);
    final LaterChanged later = _news(
      const rust.DutyInfo(
        later: rust.LaterListInfo(
          chat: 1,
          loading: true,
          messages: <api.MessageInfo>[],
        ),
      ),
    );
    expect((later.chat, later.loading, later.messages.length), (1, true, 0));
    final MessageFacts facts = _news<FactsShown>(
      const rust.DutyInfo(
        facts: rust.MessageFactsInfo(
          chat: 1,
          id: 2,
          from: 3,
          date: 4,
          edited: 5,
          via: 6,
          views: 7,
          forwards: 8,
          origin: 9,
          originDate: 10,
          album: 11,
          dc: 12,
          file: 13,
          size: 14,
          mime: 'mime',
        ),
      ),
    ).facts;
    expect(
      <int>[
        facts.chat,
        facts.id,
        facts.from,
        facts.date,
        facts.edited,
        facts.via,
        facts.views,
        facts.forwards,
        facts.origin,
        facts.originDate,
        facts.album,
        facts.dc,
        facts.file,
        facts.size,
      ],
      <int>[for (int n = 1; n < 15; n++) n],
    );
    expect(facts.mime, 'mime');
    final BotsChanged bots = _news(
      rust.DutyInfo(
        bots: rust.BotListInfo(
          loading: false,
          bots: <rust.BusinessBotInfo>[
            const rust.BusinessBotInfo(
              bot: 1,
              name: 'name',
              trust: rust.TrustKind.verified,
              rights: rust.BotRight.values,
              reach: rust.BotReach(
                existing: true,
                fresh: false,
                contacts: true,
                strangers: false,
                except: true,
              ),
              chosen: <rust.NamedChatInfo>[
                rust.NamedChatInfo(chat: 2, title: 'two'),
              ],
              except: <rust.NamedChatInfo>[
                rust.NamedChatInfo(chat: 3, title: 'three'),
              ],
              whole: false,
              date: 4,
              device: 'device',
              location: 'location',
            ),
          ],
          found: const rust.FoundBotInfo(
            bot: 5,
            name: 'found',
            trust: rust.TrustKind.fake,
            business: true,
          ),
        ),
      ),
    );
    final BusinessBot bot = bots.bots.single;
    expect((bots.loading, bot.bot, bot.name), (false, 1, 'name'));
    expect(bot.rights, BotRight.values.toSet());
    expect(
      (
        bot.reach.existing,
        bot.reach.fresh,
        bot.reach.contacts,
        bot.reach.strangers,
        bot.reach.except,
      ),
      (true, false, true, false, true),
    );
    expect((bot.chosen.single.chat, bot.chosen.single.title), (2, 'two'));
    expect((bot.except.single.chat, bot.except.single.title), (3, 'three'));
    expect((bot.trust, bot.whole), (Trust.verified, false));
    expect((bot.date, bot.device, bot.location), (4, 'device', 'location'));
    expect(
      (bots.found!.bot, bots.found!.name, bots.found!.business),
      (5, 'found', true),
    );
    expect(bots.found!.trust, Trust.fake);
    final PostAnswered taken = _news(
      const rust.DutyInfo(posted: rust.PostedInfo(number: 6)),
    );
    expect((taken.number, taken.reason), (6, null));
    final PostAnswered refused = _news(
      const rust.DutyInfo(
        posted: rust.PostedInfo(number: 7, why: api.ChatRefusedWhy.offline),
      ),
    );
    expect((refused.number, refused.reason), (7, ChatRefusal.offline));
  });

  test('a changed protection is told without its flag', () {
    final AppLocalizationsEn l10n = AppLocalizationsEn();
    String text(Content content, String detail, {bool out = false}) =>
        contentText(l10n, content, name: 'Ann', detail: detail, out: out);
    expect(text(Content.guarded, '1'), l10n.dutyGuardOn('Ann'));
    expect(
      text(Content.guarded, '0', out: true),
      l10n.dutyGuardOff(l10n.chatYou),
    );
    expect(text(Content.guardAsked, '1'), l10n.dutyGuardAsked('Ann'));
  });
}
