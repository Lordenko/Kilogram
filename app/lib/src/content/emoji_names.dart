import 'emoji_list.dart';

/// Одне звичайне емодзі: як зветься й за чим шукати, з малої.
typedef _Named = ({String emoji, String name, List<String> words});

final Map<String, List<_Named>> _parsed = <String, List<_Named>>{};

final Map<String, Map<String, String>> _names = <String, Map<String, String>>{};

/// Перелік великий, тож розбираємо його, лише коли панель справді відкрили.
List<_Named> _all(String language) => _parsed.putIfAbsent(language, () {
  final Iterator<String> emoji = <String>[
    for (final EmojiGroup group in EmojiGroup.values) ...emojiIn(group),
  ].iterator;
  return <_Named>[
    for (final String line in (emojiWords[language] ?? emojiWords['en']!).split(
      '\n',
    ))
      if (emoji.moveNext())
        (
          emoji: emoji.current,
          name: line.split('|').first,
          words: line.toLowerCase().split(RegExp('[| :,-]+')),
        ),
  ];
});

/// Емодзі розділу.
List<String> emojiIn(EmojiGroup group) => emojiOfGroup[group]!.split(' ');

/// Як [emoji] зветься; якого в переліку немає, те називає себе саме.
String emojiName(String emoji, String language) =>
    _names.putIfAbsent(
      language,
      () => <String, String>{
        for (final _Named one in _all(language)) one.emoji: one.name,
      },
    )[emoji] ??
    emoji;

/// Ті, у яких на кожне слово [query] є своє з таким початком: мовою застосунку чи англійською.
List<String> findEmoji(String query, String language) {
  final List<String> asked = <String>[
    for (final String word in query.toLowerCase().split(RegExp('[ :]+')))
      if (word.isNotEmpty) word,
  ];
  if (asked.isEmpty) {
    return const <String>[];
  }
  bool fits(_Named one) => asked.every(
    (String word) => one.words.any((String known) => known.startsWith(word)),
  );
  return <String>{
    for (final String of in <String>{language, 'en'})
      for (final _Named one in _all(of))
        if (fits(one)) one.emoji,
  }.toList();
}
