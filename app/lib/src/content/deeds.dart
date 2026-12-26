import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import '../widgets/countdown.dart' show durationText;

/// Що сталось у чаті, словами. [who] — хто це зробив, [out] — чи ми самі.
String deedText(
  AppLocalizations l10n,
  Deed deed, {
  required String who,
  required bool out,
}) {
  final int count = deed.number;
  final String text = deed.text;
  final String name = who.isEmpty ? l10n.chatSomeone : who;
  final String others = deed.names.isEmpty
      ? l10n.chatSomeone
      : deed.names.join(', ');
  return switch (deed.kind) {
    DeedKind.added => l10n.deedAdded(name, others),
    DeedKind.removed => l10n.deedRemoved(name, others),
    DeedKind.byLink => l10n.deedByLink(name),
    DeedKind.byRequest => l10n.deedByRequest(name),
    DeedKind.grown => l10n.deedGrown,
    DeedKind.photoGone => l10n.deedPhotoGone,
    DeedKind.cleared => l10n.contentCleared,
    DeedKind.score => l10n.deedScore(name, count),
    DeedKind.paid => l10n.deedPaid(text),
    DeedKind.refunded =>
      text.isEmpty ? l10n.deedRefundedPlain : l10n.deedRefunded(text),
    DeedKind.botAllowed =>
      text.isEmpty ? l10n.deedBotAllowedPlain : l10n.deedBotAllowed(text),
    DeedKind.signedUp => l10n.deedSignedUp(name),
    DeedKind.near => l10n.deedNear(
      deed.names.firstOrNull ?? name,
      deed.names.length > 1 ? deed.names[1] : l10n.chatYou,
      count,
    ),
    DeedKind.talkBegan => l10n.deedTalkBegan,
    DeedKind.talkEnded => l10n.deedTalkEnded(durationText(count)),
    DeedKind.talkInvite => l10n.deedTalkInvite(name, others),
    DeedKind.talkPlanned => l10n.deedTalkPlanned(momentText(count)),
    DeedKind.theme => l10n.deedTheme(name, text),
    DeedKind.themeGone => l10n.deedThemeGone(name),
    DeedKind.wall => l10n.deedWall(name),
    DeedKind.appData => l10n.deedAppData(text),
    DeedKind.premium => l10n.deedPremium(name, l10n.durationDays(count)),
    DeedKind.topicMade => l10n.deedTopicMade(text),
    DeedKind.topicNamed => l10n.deedTopicNamed(text),
    DeedKind.topicIcon => l10n.deedTopicIcon,
    DeedKind.topicClosed => l10n.deedTopicClosed,
    DeedKind.topicOpened => l10n.deedTopicOpened,
    DeedKind.topicHidden => l10n.deedTopicHidden,
    DeedKind.topicShown => l10n.deedTopicShown,
    DeedKind.photoOffer => l10n.deedPhotoOffer(name),
    DeedKind.shared =>
      deed.names.isEmpty ? l10n.deedSharedMany(count) : l10n.deedShared(others),
    DeedKind.giveaway => l10n.deedGiveaway,
    DeedKind.winners => l10n.deedWinners(count),
    DeedKind.boost => l10n.deedBoost(name, count),
    DeedKind.stars => l10n.deedStars(name, count),
    DeedKind.gift => l10n.deedGift(name),
    DeedKind.price => count == 0 ? l10n.deedPriceNone : l10n.deedPrice(count),
    DeedKind.todoDone => l10n.deedTodoDone(name, count),
    DeedKind.todoUndone => l10n.deedTodoUndone(name, count),
    DeedKind.todoMore => l10n.deedTodoMore(name, count),
    DeedKind.postTaken => l10n.deedPostTaken,
    DeedKind.postRefused =>
      text.isEmpty ? l10n.deedPostRefused : l10n.deedPostRefusedWhy(text),
    DeedKind.birthday => l10n.deedBirthday(name),
    DeedKind.ownerSoon => l10n.deedOwnerSoon(others),
    DeedKind.owner => l10n.deedOwner(others),
    DeedKind.answerMore => l10n.deedAnswerMore(text),
    DeedKind.answerGone => l10n.deedAnswerGone(text),
    DeedKind.botMade => l10n.deedBotMade(others),
    DeedKind.botAdded => l10n.deedBotAdded(others),
    DeedKind.call =>
      count == 0 ? l10n.deedCallPlain : l10n.deedCall(durationText(count)),
    DeedKind.callMissed => out ? l10n.deedCallSilent : l10n.deedCallMissed,
    DeedKind.callRefused => l10n.deedCallRefused,
    DeedKind.timer =>
      count == 0 ? l10n.deedTimerOff : l10n.deedTimer(timerText(l10n, count)),
    DeedKind.said => text.isEmpty ? l10n.contentService : text,
    DeedKind.screenshot => l10n.deedScreenshot(name),
    DeedKind.documents => l10n.deedDocuments,
    DeedKind.wallet => l10n.deedWallet,
    DeedKind.giftOffer => l10n.deedGiftOffer,
    DeedKind.community => l10n.deedCommunity,
    DeedKind.viaCommunity => l10n.deedViaCommunity(name),
    DeedKind.free => l10n.deedFree,
  };
}
