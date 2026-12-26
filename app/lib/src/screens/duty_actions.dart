import 'package:material_ui/material_ui.dart';

import '../chats/albums.dart';
import '../chats/chats.dart';
import '../chats/duties.dart';
import '../content/marked.dart' show leads, markWords;
import '../content/things.dart' show commentsText;
import '../core/core_client.dart';
import '../design/generated.dart';
import '../l10n/generated/app_localizations.dart';
import 'chat_slots.dart';

/// Довший напис посилання меню розтягнув би на все вікно.
const int _linkMax = 40;

/// Реакції, посилання, опитування, прохання про захист і подробиці — у меню повідомлення: там до них
/// дістається й клавіатура.
Iterable<MessageAction> dutyActions(
  BuildContext context,
  OpenChat chat,
  Message message,
) sync* {
  if (message.id <= 0 || chat.kind == ChatKind.secret) {
    // Ненадіслане сервер ще не знає, а про секретний чат його нічого не питають.
    return;
  }
  final AppLocalizations l10n = AppLocalizations.of(context);
  final Duties duties = chat.duties;
  if (asksUnguard(chat, message)) {
    for (final bool yes in const <bool>[true, false]) {
      yield (
        icon: yes ? AppIcon.unlock : AppIcon.lock,
        label: yes ? l10n.dutyGuardAllow : l10n.dutyGuardRefuse,
        run: () => duties.answerUnprotect(message.id, yes: yes),
        danger: false,
      );
    }
  }
  final int? reacts = reactsTo(chat, message);
  if (reacts == null) {
    return;
  }
  yield (
    icon: AppIcon.reaction,
    label: l10n.dutyReact,
    run: () => chat.openSheet(ReactSheet(reacts)),
    danger: false,
  );
  for (final (int at, Mark mark) in message.more.marks.indexed) {
    // Сховане під спойлером меню назвало б раніше, ніж людина його відкрила.
    if (leads(mark) && chat.follows(mark.kind) && !_isHidden(message, mark)) {
      final String text = markWords(message.text, mark);
      yield (
        icon: AppIcon.link,
        label: l10n.dutyLinkTo(_cut(text)),
        run: () => chat.tapMark(message.id, at, mark.kind, text),
        danger: false,
      );
    }
  }
  if (message.more.reach case final MessageReach reach) {
    yield* _reachActions(l10n, chat, message, reach);
  }
  if (message.more.poll case final Poll poll) {
    if (poll.canRetract) {
      yield (
        icon: AppIcon.restart,
        label: l10n.dutyPollRetract,
        run: () => duties.vote(message.id, const <int>[]),
        danger: false,
      );
    }
    if (poll.canClose) {
      yield (
        icon: AppIcon.poll,
        label: l10n.dutyPollClose,
        run: () => chat.openSheet(PollCloseSheet(message.id)),
        danger: false,
      );
    }
  }
  yield (
    icon: AppIcon.info,
    label: l10n.dutyFacts,
    run: () => chat.openSheet(FactsSheet(message.id)),
    danger: false,
  );
}

/// Кнопки бота, картка, місце, контакт і коментарі.
Iterable<MessageAction> _reachActions(
  AppLocalizations l10n,
  OpenChat chat,
  Message message,
  MessageReach reach,
) sync* {
  MessageAction opens(AppIcon icon, String label, ThingKind what) => (
    icon: icon,
    label: label,
    run: () => chat.reach.open(message.id, what),
    danger: false,
  );
  if (reach.keys.isNotEmpty) {
    yield (
      icon: AppIcon.bot,
      label: l10n.reachKeysTitle,
      run: () => chat.openSheet(KeysSheet(message.id)),
      danger: false,
    );
  }
  if (reach.card case WebCard(:final String url) when url.isNotEmpty) {
    yield opens(AppIcon.link, l10n.dutyLinkTo(_cut(url)), ThingKind.card);
  }
  if (reach.spot != null) {
    yield opens(AppIcon.folderTravel, l10n.reachSpotOpen, ThingKind.place);
  }
  if (reach.contact case final ContactCard contact) {
    if (contact.user != 0) {
      yield (
        icon: AppIcon.contacts,
        label: l10n.reachContactOpen,
        run: () => chat.onChat?.call(contact.user, contact.name),
        danger: false,
      );
      if (!contact.known) {
        yield opens(AppIcon.add, l10n.reachContactAdd, ThingKind.contact);
      }
    }
    if (contact.phone.isNotEmpty) {
      yield (
        icon: AppIcon.copy,
        label: l10n.reachPhoneCopy,
        run: () => chat.onCopy?.call(contact.phone),
        danger: false,
      );
    }
  }
  if (reach.comments case final Comments comments) {
    yield opens(
      AppIcon.discussion,
      commentsText(l10n, comments),
      ThingKind.comments,
    );
  }
}

String _cut(String text) =>
    text.length > _linkMax ? '${text.substring(0, _linkMax)}…' : text;

/// На що ставити реакцію: на альбом вона одна, і стоїть на першому з його повідомлень, як в
/// офіційних клієнтів.
///
/// `null` — тут не реагують: ненадісланого сервер ще не знає, а секретний чат реакцій не має.
int? reactsTo(OpenChat chat, Message message) {
  if (message.id <= 0 ||
      chat.kind == ChatKind.secret ||
      message.content.isService) {
    return null;
  }
  final List<Message> messages = chat.window.messages;
  final int at = messages.indexOf(message);
  return at < 0 ? message.id : messages[albumStart(messages, at)].id;
}

bool _isHidden(Message message, Mark mark) => message.more.marks.any(
  (Mark other) =>
      other.kind == MarkKind.spoiler &&
      other.start < mark.end &&
      mark.start < other.end,
);

/// Прохання зняти захист, на яке ще не відповіли: нове рішення про захист стоїть після нього.
bool asksUnguard(OpenChat chat, Message message) =>
    message.content == Content.guardAsked &&
    !message.out &&
    (chat.info?.protected ?? false) &&
    !chat.window.messages.any(
      (Message other) =>
          other.id > message.id && other.content == Content.guarded,
    );
