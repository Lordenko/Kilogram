import 'dart:async';

import 'package:flutter/foundation.dart';

import '../content/emoji_names.dart';
import '../core/core_client.dart';

/// Що дописати замість слова, яке набирають.
@immutable
sealed class Tip {
  const Tip();

  /// Текст, що стане в полі.
  String get text;
}

/// Згадати людину чи покликати бота.
final class PersonTip extends Tip {
  const PersonTip(this.hint);

  final Hint hint;

  /// Чи несе згадка номер: @імені в людини немає.
  bool get isByNumber => hint.name.isEmpty;

  @override
  String get text => isByNumber ? hint.title : '@${hint.name}';
}

final class TagTip extends Tip {
  const TagTip(this.tag);

  final String tag;

  @override
  String get text => '#$tag';
}

final class CommandTip extends Tip {
  const CommandTip(this.command, {this.named = false});

  final BotCommand command;

  /// Ботів кілька: сказати, якому з них.
  final bool named;

  @override
  String get text => named && command.bot.isNotEmpty
      ? '/${command.command}@${command.bot}'
      : '/${command.command}';
}

final class EmojiTip extends Tip {
  const EmojiTip(this.emoji, this.name);

  final String emoji;
  final String name;

  @override
  String get text => emoji;
}

/// Слово під курсором, яке починається зі знака.
typedef Token = ({String sign, int start, int end, String word});

/// Підказки під час набору (`@`, `#`, `/`, `:`) і знайдене inline-ботом. Людей і хештеги каже ядро,
/// команди й емодзі знаємо самі.
class Hinting extends ChangeNotifier {
  Hinting(this._core, this._room, this._commands);

  final ReachClient _core;
  final Room Function() _room;
  final List<BotCommand> Function() _commands;

  /// Скільки чекати після останньої літери: і людей, і знайдене ботом питають у сервера.
  static const Duration _askPause = Duration(milliseconds: 200);
  static const Duration _inlinePause = Duration(milliseconds: 400);

  /// Слово довше за це — вже не про підказки.
  static const int _wordMax = 64;
  static const int _most = 50;

  /// Номери не повторюються: відповідь на минуле не стане поруч із новим.
  static int _number = 0;

  /// Номер для [ReachClient.askHints]: людей питає й пошук.
  static int nextNumber() => ++_number;

  static final RegExp _token = RegExp(
    r'(?:^|[\s("«„\[{])([@#:/])([\p{L}\p{N}\p{M}_+-]*)$',
    unicode: true,
  );
  static final RegExp _inline = RegExp(r'^@[A-Za-z0-9_]{3,32}\s');

  List<Tip> tips = const <Tip>[];

  /// Котра вибрана: її візьме Enter; `null` — жодної.
  int? chosen;
  Token? token;

  /// Де починається слово, підказки до якого людина закрила.
  int? _closedAt;
  Timer? _timer;

  /// Питання, на які ще чекаємо: номер і про що.
  final Map<int, HintKind> _asks = <int, HintKind>{};
  final Map<HintKind, List<Hint>> _told = <HintKind, List<Hint>>{};

  /// Що сказав бот; `null` — не питали.
  InlineFound? inline;
  List<InlineItem> found = const <InlineItem>[];

  /// Знайдене — ще про попередній запит.
  bool isStale = false;
  String _asked = '';
  int _inlineNumber = 0;
  Timer? _inlineTimer;

  bool get isInline => inline != null;

  /// У полі [text], курсор — на [caret]; −1 — вибрано кілька літер. [isOwn] — пишуть нове
  /// повідомлення, а не міняють старе: бота кличуть лише з нього.
  void type(
    String text,
    int caret, {
    required String language,
    bool isOwn = true,
  }) {
    _askBot(isOwn && _inline.hasMatch(text) ? text : '');
    final Token? now = isInline || caret < 0 || caret > text.length
        ? null
        : tokenAt(text, caret);
    if (now == token) {
      return;
    }
    if (now == null || now.start != _closedAt) {
      _closedAt = null;
    }
    token = now;
    _timer?.cancel();
    _asks.clear();
    if (now == null || _closedAt != null) {
      _show(const <Tip>[]);
      return;
    }
    switch (now.sign) {
      case '/':
        _show(_commandsFor(now));
      case ':':
        _show(_emojiFor(now, language));
      case '#':
        _ask(HintKind.tags, now.word);
      default:
        // Старе, яке ще підходить, лишається, доки не прийде нове: перелік не блимає з кожною
        // літерою, а Enter не вставить того, чого вже не шукають.
        _show(<Tip>[
          for (final Tip tip in tips)
            if (tip is PersonTip && _fits(tip.hint, now.word)) tip,
        ]);
        _timer = Timer(_askPause, () {
          _ask(HintKind.people, now.word);
          if (now.start == 0 && isOwn) {
            _ask(HintKind.bots, now.word);
          } else {
            _told.remove(HintKind.bots);
          }
        });
    }
  }

  /// Слово зі знаком перед курсором; `null` — підказувати нема чого.
  static Token? tokenAt(String text, int caret) {
    final int from = caret > _wordMax ? caret - _wordMax : 0;
    final RegExpMatch? match = _token.firstMatch(text.substring(from, caret));
    if (match == null) {
      return null;
    }
    final String sign = match[1]!;
    final String word = match[2]!;
    final int start = caret - word.length - 1;
    // Команда — лише початком повідомлення; обрізане вікном слово теж не від початку.
    return sign == '/' && start != 0 || start == from && from != 0
        ? null
        : (sign: sign, start: start, end: caret, word: word);
  }

  void _ask(HintKind what, String word) {
    final int number = ++_number;
    _asks[number] = what;
    if (!_core.askHints(number, _room(), what, word)) {
      _asks.remove(number);
      _show(const <Tip>[]);
    }
  }

  List<Tip> _commandsFor(Token now) {
    final List<BotCommand> all = _commands();
    final bool named = all.map((BotCommand one) => one.bot).toSet().length > 1;
    final String begins = now.word.toLowerCase();
    return <Tip>[
      for (final BotCommand one in all)
        if (one.command.startsWith(begins)) CommandTip(one, named: named),
    ];
  }

  /// Чи знайшлось би це й за словом [word]: за початком @імені чи слова в назві.
  static bool _fits(Hint hint, String word) {
    final String begins = word.toLowerCase();
    return hint.name.toLowerCase().startsWith(begins) ||
        hint.title.toLowerCase().split(' ').any((String part) {
          return part.startsWith(begins);
        });
  }

  static List<Tip> _emojiFor(Token now, String language) => now.word.length < 2
      ? const <Tip>[]
      : <Tip>[
          for (final String emoji in findEmoji(
            now.word.replaceAll('_', ' '),
            language,
          ).take(_most))
            EmojiTip(emoji, emojiName(emoji, language)),
        ];

  void _show(List<Tip> next) {
    if (next.isEmpty && tips.isEmpty) {
      return;
    }
    tips = next;
    // Хештег людина пише й новий: Enter мусить лишити його таким, як є. Так само й команду,
    // набрану вже цілою, хоч би котрою в переліку вона була.
    final bool takes =
        next.isNotEmpty &&
        next.first is! TagTip &&
        !next.any(
          (Tip tip) => tip is CommandTip && tip.command.command == token?.word,
        );
    chosen = takes ? 0 : null;
    notifyListeners();
  }

  void move(int by) {
    if (tips.isNotEmpty) {
      final int from = chosen ?? (by > 0 ? -1 : 0);
      chosen = (from + by) % tips.length;
      notifyListeners();
    }
  }

  /// Підказки закрито: до цього слова вони не вернуться.
  void close() {
    _timer?.cancel();
    _asks.clear();
    _closedAt = token?.start;
    _show(const <Tip>[]);
  }

  void _askBot(String text) {
    if (text == _asked) {
      return;
    }
    _asked = text;
    _inlineTimer?.cancel();
    if (text.isEmpty) {
      final bool was = isInline || _inlineNumber != 0;
      _inlineNumber = 0;
      _forgetFound();
      if (was) {
        _core.askInline(++_number, _room().chat, '');
        notifyListeners();
      }
      return;
    }
    isStale = found.isNotEmpty;
    _inlineTimer = Timer(_inlinePause, () {
      final int number = ++_number;
      _inlineNumber = number;
      if (!_core.askInline(number, _room().chat, text)) {
        _inlineNumber = 0;
        _forgetFound();
        notifyListeners();
      }
    });
  }

  void _forgetFound() {
    inline = null;
    found = const <InlineItem>[];
    isStale = false;
  }

  /// Погодитись, що написане отримає бот; показати ще; натиснути кнопку над знайденим.
  void act(InlineAct act) {
    if (inline case final InlineFound now) {
      _core.actInline(now.number, act);
    }
  }

  /// Надіслати знайдене [index].
  void pick(int index, {required ReplySpot reply, bool quiet = false}) {
    if (inline case final InlineFound now when !isStale) {
      _core.pickInline(now.number, index, _room(), reply: reply, quiet: quiet);
    }
  }

  void apply(ReachNews news) {
    switch (news) {
      case InlineFound() when news.number == _inlineNumber:
        _found(news);
      case HintsFound() when _asks.containsKey(news.number):
        _hinted(_asks.remove(news.number)!, news.hints);
      default:
    }
  }

  void _found(InlineFound news) {
    if (news.step == InlineStep.none) {
      _forgetFound();
    } else {
      if (news.step == InlineStep.ready || news.step == InlineStep.ask) {
        found = news.start ? news.items : <InlineItem>[...found, ...news.items];
        isStale = false;
      }
      inline = news;
      token = null;
      _show(const <Tip>[]);
    }
    notifyListeners();
  }

  void _hinted(HintKind what, List<Hint> hints) {
    if (what == HintKind.tags) {
      _show(<Tip>[for (final Hint one in hints) TagTip(one.title)]);
      return;
    }
    _told[what] = hints;
    final Set<int> known = <int>{};
    _show(<Tip>[
      for (final HintKind kind in <HintKind>[HintKind.people, HintKind.bots])
        for (final Hint one in _told[kind] ?? const <Hint>[])
          if (known.add(one.chat)) PersonTip(one),
    ]);
  }

  @override
  void dispose() {
    _timer?.cancel();
    _inlineTimer?.cancel();
    super.dispose();
  }
}
