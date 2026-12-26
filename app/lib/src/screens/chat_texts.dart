import '../chats/chats.dart';
import '../chats/marks.dart';
import '../content/deeds.dart';
import '../content/scene.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart' show durationText;

/// Назва чату: у збереженого й видаленого акаунта своєї немає.
String chatTitle(AppLocalizations l10n, ChatKind kind, String title) =>
    switch (kind) {
      ChatKind.saved => l10n.chatSaved,
      _ when title.isEmpty => l10n.chatDeleted,
      _ => title,
    };

/// Що показати замість вмісту, якого ще не показуємо, і служебне повідомлення. [name] — хто це
/// зробив, [detail] — подробиця чи підпис. У секретному чаті ядро автора не називає: це або ми
/// ([out]), або [peer].
String contentText(
  AppLocalizations l10n,
  Content content, {
  required String name,
  required String detail,
  bool out = false,
  String peer = '',
}) {
  if (content == Content.timerChanged) {
    // Число є лише в секретного чату.
    if (int.tryParse(detail) case final int seconds) {
      return seconds > 0
          ? l10n.contentTimerSet(timerText(l10n, seconds))
          : l10n.contentTimerOff;
    }
  }
  final String who = name.isEmpty ? l10n.chatSomeone : name;
  final String other = peer.isEmpty ? l10n.chatSomeone : peer;
  // Подробиця тут — лише прапорець, а не слова для людини.
  if (content == Content.guarded || content == Content.guardAsked) {
    final String name = out ? l10n.chatYou : who;
    return switch (content) {
      Content.guardAsked => l10n.dutyGuardAsked(name),
      _ when detail == '1' => l10n.dutyGuardOn(name),
      _ => l10n.dutyGuardOff(name),
    };
  }
  final String what = switch (content) {
    Content.text => '',
    Content.photo => l10n.contentPhoto,
    Content.video => l10n.contentVideo,
    Content.videoNote => l10n.contentVideoNote,
    Content.voice => l10n.contentVoice,
    Content.audio => l10n.contentAudio,
    Content.animation => l10n.contentAnimation,
    Content.sticker => l10n.contentSticker,
    Content.file => l10n.contentFile,
    Content.contact => l10n.contentContact,
    Content.location => l10n.contentLocation,
    Content.poll => l10n.contentPoll,
    Content.story => l10n.contentStory,
    Content.oneTime => l10n.contentOneTime,
    Content.unsupported => l10n.contentUnsupported,
    Content.joined => l10n.contentJoined(who),
    Content.left => l10n.contentLeft(who),
    Content.created => l10n.contentCreated,
    Content.renamed => l10n.contentRenamed,
    Content.photoChanged => l10n.contentPhotoChanged,
    Content.pinned => l10n.contentPinned,
    Content.call => l10n.contentCall,
    Content.timerChanged => l10n.contentTimerChanged,
    Content.service => l10n.contentService,
    Content.secretInvite =>
      out ? l10n.contentSecretInviteOut : l10n.contentSecretInvite(other),
    Content.screenshot => l10n.contentScreenshot(out ? l10n.chatYou : other),
    Content.guarded || Content.guardAsked => '',
    Content.cleared => l10n.contentCleared,
  };
  // Одноразове — без будь-якої подробиці, навіть якби ядро її дало (інваріант 15).
  if (detail.isEmpty || content == Content.oneTime) {
    return what;
  }
  return what.isEmpty ? detail : '$what: $detail';
}

/// Повідомлення словами: текст або назва вмісту з подробицею.
String messageText(
  AppLocalizations l10n,
  Message message, {
  required String peer,
}) => switch (message.content) {
  Content.text => message.text,
  Content.oneTime => l10n.contentOneTime,
  // Ядро знає про подію більше, ніж каже її вид.
  _ when message.more.reach?.deed != null => deedText(
    l10n,
    message.more.reach!.deed!,
    who: message.out ? l10n.chatYou : message.author,
    out: message.out,
  ),
  final Content content => contentText(
    l10n,
    content,
    name: message.out ? l10n.chatYou : message.author,
    detail: message.detail,
    out: message.out,
    peer: peer,
  ),
};

/// Що ще сказати про медіа вголос: розмір файла чи тривалість голосового.
List<String> mediaTexts(AppLocalizations l10n, Media media) =>
    switch (media.voice) {
      _ when media.film != null => <String>[
        durationText(media.film!.seconds),
        if (media.film!.unseen) l10n.filmUnseen,
      ],
      _ when media.song != null => <String>[
        // Тривалість відправник міг і не назвати.
        if (media.song! > 0) durationText(media.song!),
      ],
      final Voice voice => <String>[
        durationText(voice.seconds),
        if (voice.unheard) l10n.voiceUnheard,
      ],
      null when media.picture || media.isSticker => const <String>[],
      null => <String>[sizeText(l10n, media.size)],
    };

String playTroubleText(AppLocalizations l10n, PlayTrouble trouble) =>
    switch (trouble) {
      PlayTrouble.noDecoder => l10n.playFailedNoDecoder,
      PlayTrouble.noDevice => l10n.playFailedNoDevice,
      PlayTrouble.noCamera => l10n.playFailedNoCamera,
      PlayTrouble.tooShort => l10n.playFailedTooShort,
      PlayTrouble.gone => l10n.fileFailedGone,
      PlayTrouble.unreadable => l10n.fileFailedUnreadable,
      PlayTrouble.noSpace => l10n.fileFailedNoSpace,
      PlayTrouble.tooLarge => l10n.fileFailedTooLarge,
      PlayTrouble.off => l10n.fileNotLoaded,
      PlayTrouble.other => l10n.playFailedOther,
    };

/// Підписи альбому: зазвичай один, а решта порожні. Позначки їдуть за своїм текстом, інакше сховане
/// стало б видним.
Marked albumCaption(List<AlbumPart> album) {
  final StringBuffer text = StringBuffer();
  final List<Mark> marks = <Mark>[];
  for (final AlbumPart part in album) {
    final Marked caption = markedCaption(part.message);
    if (caption.isEmpty) {
      continue;
    }
    if (text.isNotEmpty) {
      text.write('\n');
    }
    marks.addAll(shifted(caption.marks, text.length));
    text.write(caption.text);
  }
  return Marked('$text', marks);
}

/// Мітка [at] спільного підпису: у якому вона повідомленні й котра там.
(int, int) albumMark(List<AlbumPart> album, int at) {
  int left = at;
  for (final AlbumPart part in album) {
    final int own = markedCaption(part.message).marks.length;
    if (left < own) {
      return (part.message.id, left);
    }
    left -= own;
  }
  return (album.first.message.id, at);
}

/// Назва теми: головну в кожній групі звуть однаково, і назви її сервер може не дати.
String topicTitle(AppLocalizations l10n, int topic, String title) =>
    title.isNotEmpty
    ? title
    : topic == 1
    ? l10n.talkGeneral
    : l10n.talkTopic;

/// Де ми: тема, а без тем — чат.
String placeTitle(AppLocalizations l10n, OpenChat chat) => chat.topic == 0
    ? chatTitle(l10n, chat.kind, chat.title)
    : chat.hasComments
    ? l10n.reachToComments
    : chat.kind == ChatKind.saved
    ? l10n.reachToSaved(chat.topicTitle)
    : topicTitle(l10n, chat.topic, chat.topicTitle);

/// Коли людину бачили в мережі; порожнє — невідомо.
String presenceText(AppLocalizations l10n, Seen? seen) {
  if (seen == null) {
    return '';
  }
  switch (seen.kind) {
    case PresenceKind.unknown:
      return l10n.presenceLong;
    case PresenceKind.online:
      return l10n.presenceOnline;
    case PresenceKind.recently:
      return l10n.presenceRecently;
    case PresenceKind.week:
      return l10n.presenceWeek;
    case PresenceKind.month:
      return l10n.presenceMonth;
    case PresenceKind.offline:
  }
  final DateTime now = DateTime.now();
  final DateTime then = timeOf(seen.at);
  final int minutes = now.difference(then).inMinutes;
  final int days = daysBetween(then, now);
  return switch (null) {
    _ when minutes < 1 => l10n.presenceNow,
    _ when minutes < 60 => l10n.presenceMinutes(minutes),
    _ when days == 0 => l10n.presenceToday(clockText(seen.at)),
    _ when days == 1 => l10n.presenceYesterday(clockText(seen.at)),
    _ => l10n.presenceDate(dateText(seen.at)),
  };
}

/// Хто зараз набирає; порожнє — ніхто.
String typingText(AppLocalizations l10n, List<TypingChanged> typists) {
  if (typists.isEmpty) {
    return '';
  }
  if (typists.length > 1) {
    return l10n.talkTypingMany(typists.length);
  }
  final TypingChanged one = typists.single;
  final String act = switch (one.act) {
    TypingAct.nothing => '',
    TypingAct.text => l10n.talkTyping,
    TypingAct.voice => l10n.talkTypingVoice,
    TypingAct.video => l10n.talkTypingVideo,
    TypingAct.round => l10n.talkTypingRound,
    TypingAct.photo => l10n.talkTypingPhoto,
    TypingAct.file => l10n.talkTypingFile,
    TypingAct.sticker => l10n.talkTypingSticker,
    TypingAct.game => l10n.talkTypingGame,
  };
  return one.name.isEmpty ? act : l10n.talkTypingWho(one.name, act);
}

/// Підпис до медіа: одноразове не показує й його (інваріант 15).
String captionOf(Message message) =>
    message.content == Content.text || message.content == Content.oneTime
    ? ''
    : message.text;

/// Те саме з оформленням.
Marked markedCaption(Message message) {
  final String caption = captionOf(message);
  return caption.isEmpty ? Marked.empty : Marked(caption, message.more.marks);
}

/// `5 хвилин`: найбільшою одиницею, яка вкладається без остачі. Округлене число збрехало б про те,
/// коли повідомлення зникне.
String timerText(AppLocalizations l10n, int seconds) {
  const int minute = 60;
  const int hour = 60 * minute;
  const int day = 24 * hour;
  const int week = 7 * day;
  return switch (seconds) {
    _ when seconds % week == 0 => l10n.durationWeeks(seconds ~/ week),
    _ when seconds % day == 0 => l10n.durationDays(seconds ~/ day),
    _ when seconds % hour == 0 => l10n.durationHours(seconds ~/ hour),
    _ when seconds % minute == 0 => l10n.durationMinutes(seconds ~/ minute),
    _ => l10n.durationSeconds(seconds),
  };
}

/// День і година.
String momentText(int date) => '${dateText(date)} ${clockText(date)}';

/// Що сказати про зроблене.
String noteText(AppLocalizations l10n, ChatNote note) => switch (note) {
  ChatNote.kept => l10n.talkKept,
  ChatNote.linkCopied => l10n.actLinkCopied,
  ChatNote.linkFailed => l10n.actLinkFailed,
  ChatNote.nothingThere => l10n.actNothingThere,
  ChatNote.pictureCopied => l10n.actPictureCopied,
  ChatNote.pictureFailed => l10n.actPictureFailed,
  ChatNote.textCopied => l10n.reachCopied,
  ChatNote.botSilent => l10n.reachBotSilent,
};

/// Стан свого повідомлення.
String deliveryText(
  AppLocalizations l10n,
  Delivery delivery, {
  required bool read,
}) => switch (delivery) {
  Delivery.pending => l10n.messagePending,
  Delivery.failed => l10n.messageFailed,
  Delivery.sent => read ? l10n.messageRead : l10n.messageSent,
};

String refusalText(AppLocalizations l10n, ChatRefusal reason) =>
    switch (reason) {
      ChatRefusal.offline => l10n.chatFailedOffline,
      ChatRefusal.forbidden => l10n.chatFailedForbidden,
      ChatRefusal.tooLong => l10n.chatFailedTooLong,
      ChatRefusal.gone => l10n.chatFailedGone,
      ChatRefusal.tooMany => l10n.chatFailedTooMany,
      ChatRefusal.attach => l10n.chatFailedAttach,
      ChatRefusal.requested => l10n.talkJoinRequested,
      ChatRefusal.other => l10n.chatFailedOther,
    };

String troubleText(AppLocalizations l10n, FileTrouble trouble) =>
    switch (trouble) {
      FileTrouble.gone => l10n.fileFailedGone,
      FileTrouble.forbidden => l10n.fileFailedForbidden,
      FileTrouble.noSpace => l10n.fileFailedNoSpace,
      FileTrouble.tooLarge => l10n.fileFailedTooLarge,
      FileTrouble.empty => l10n.fileFailedEmpty,
      FileTrouble.unreadable => l10n.fileFailedUnreadable,
      FileTrouble.changed => l10n.fileFailedChanged,
      FileTrouble.busy => l10n.fileFailedBusy,
      FileTrouble.tooMany => l10n.fileFailedTooMany,
      FileTrouble.noDialog => l10n.fileFailedNoDialog,
      FileTrouble.off => l10n.fileNotLoaded,
      FileTrouble.cancelled || FileTrouble.other => l10n.fileFailedOther,
    };

/// `3,4 МБ`.
String sizeText(AppLocalizations l10n, int bytes) {
  const int step = 1024;
  double size = bytes.toDouble();
  int power = 0;
  // Не `step`: «1 024 КБ» після округлення — це вже «1 МБ».
  while (size >= step - 0.05 && power < 3) {
    size /= step;
    power++;
  }
  final double rounded = (size * 10).round() / 10;
  return switch (power) {
    0 => l10n.fileSizeBytes(rounded),
    1 => l10n.fileSizeKb(rounded),
    2 => l10n.fileSizeMb(rounded),
    _ => l10n.fileSizeGb(rounded),
  };
}

/// `3 МБ із 12 МБ`.
String progressText(AppLocalizations l10n, FileMoving moving) => l10n
    .fileProgress(sizeText(l10n, moving.done), sizeText(l10n, moving.total));

/// Місцевий час за Unix.
DateTime timeOf(int unix) =>
    DateTime.fromMillisecondsSinceEpoch(unix * Duration.millisecondsPerSecond);

bool sameDay(int a, int b) {
  final DateTime first = timeOf(a);
  final DateTime second = timeOf(b);
  return first.year == second.year &&
      first.month == second.month &&
      first.day == second.day;
}

/// Скільки днів календаря між датами. У UTC: за місцевим часом доба, коли переводять годинник, має
/// 23 години, і вчорашнє стало б сьогоднішнім.
int daysBetween(DateTime from, DateTime to) => DateTime.utc(
  to.year,
  to.month,
  to.day,
).difference(DateTime.utc(from.year, from.month, from.day)).inDays;

/// Чи відкривали одноразове; порожнє — казати нічого. «Ще не відкрито» — лише про те, що дійшло.
String onceText(AppLocalizations l10n, Message message) {
  final int at = message.seenAt;
  return switch (message.once) {
    OnceStage.no || OnceStage.fresh => '',
    OnceStage.viewed => l10n.onceViewed,
    OnceStage.foreign => l10n.onceForeign,
    OnceStage.waiting =>
      message.delivery == Delivery.sent ? l10n.onceWaiting : '',
    OnceStage.seen when at == 0 => l10n.onceSeen,
    OnceStage.seen => l10n.onceSeenAt(
      sameDay(at, message.date)
          ? clockText(at)
          : '${dateText(at)} ${clockText(at)}',
    ),
  };
}

/// `09:05`.
String clockText(int unix) {
  final DateTime time = timeOf(unix);
  return '${_two(time.hour)}:${_two(time.minute)}';
}

/// `DD/MM/YYYY`.
String dateText(int unix) {
  final DateTime time = timeOf(unix);
  return '${_two(time.day)}/${_two(time.month)}/${time.year}';
}

String _two(int number) => number.toString().padLeft(2, '0');
