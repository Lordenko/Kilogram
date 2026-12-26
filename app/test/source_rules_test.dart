import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// Чого в `lib/` бути не може (`ARCHITECTURE.md` §9.1): аналізатор таких заборон не вміє.
/// Перегляд — за текстом без коментарів, тож правило не обійти й коментарем `ignore`.
class _Rule {
  const _Rule(this.pattern, this.why, {this.except = const <String>{}});

  final String pattern;
  final String why;
  final Set<String> except;
}

const List<_Rule> _rules = <_Rule>[
  _Rule(
    r'\b(TextField|TextFormField|CupertinoTextField|CupertinoTextFormFieldRow|EditableText)\b',
    'поле вводу — лише через власний віджет: голе вчить клавіатуру й дає копіювати',
    except: <String>{
      'lib/src/widgets/password_field.dart',
      'lib/src/widgets/entry_field.dart',
      'lib/src/widgets/message_field.dart',
      // Не вчить клавіатуру: запит каже, з ким і про що говорять.
      'lib/src/widgets/search_field.dart',
      'lib/src/dev/note_panel.dart',
    },
  ),
  _Rule(
    r'\bImage\.(memory|network|file)\b|\b(MemoryImage|NetworkImage|FileImage)\b',
    'недовірені зображення декодує Rust, а не Flutter (інваріант 10)',
  ),
  _Rule(
    r'\b(instantiateImageCodec\w*|decodeImageFromList|ImageDescriptor\.encoded)\b',
    'декодер Flutter на C++ — не для недовірених байтів (інваріант 10)',
  ),
  _Rule(
    r'\b(toByteData|toImage(Sync)?|toPicture)\b',
    'намальоване назад у Dart не беремо: там могло бути й одноразове (інваріант 15)',
    // Не намальоване, а саме фото з мосту, яке людина копіює: одноразове туди не приходить.
    except: <String>{
      'lib/src/core/binding.dart',
      // Лише лінії й написи людини, без самого фото: його складає Rust.
      'lib/src/content/ink.dart',
    },
  ),
  _Rule(
    r'\b(Texture|TextureLayer|TextureBox)\(',
    'пікселі поза купою Dart малюють лише одноразове фото (інваріант 15), дзвінок, камера '
        'кружечка, рухомий стікер і відео: кадрів забагато для купи',
    except: <String>{
      'lib/src/content/film.dart',
      'lib/src/content/sticker.dart',
      'lib/src/screens/once_view.dart',
      'lib/src/screens/call_view.dart',
      'lib/src/screens/round_lens.dart',
    },
  ),
  _Rule(
    r'\b(BasicMessageChannel|(Optional)?MethodChannel|EventChannel)\b',
    'свого каналу до системи не заводимо: буфер — лише через GuardedMessenger (AUDIT.md S66)',
    except: <String>{
      // Повний екран: вікном керує runner.
      'lib/src/core/full_screen.dart',
      'lib/src/chats/films.dart',
      'lib/src/chats/once_show.dart',
      'lib/src/chats/stickers.dart',
      'lib/src/calls/call_show.dart',
    },
  ),
  _Rule(
    r'\b(loadFontFromList|FontLoader)\b',
    'шрифти — лише вбудовані (інваріанти 10 і 14)',
  ),
  _Rule(
    r'\bRustLib\.init\((?!externalLibrary: ExternalLibrary\.open\()',
    'міст — лише за абсолютним шляхом поруч із програмою (інваріант 12)',
  ),
  _Rule(
    r'\b(print|debugPrint\w*|debugDumpApp|stdout|stderr)\b|dart:developer',
    'вміст не йде в журнал (інваріант 8)',
    // «print» там — слово, за яким шукають емодзі.
    except: <String>{'lib/src/content/emoji_list.dart'},
  ),
  _Rule(
    'intl_standalone.dart|file_data_reader.dart',
    'ці файли intl читають диск і середовище',
  ),
  _Rule(
    r'''\b(Text|ScreenTitle|ErrorNote)\(\s*r?['"]|\b(label|labelText|hintText|helperText|errorText|tooltip|semanticsLabel):\s*r?['"]''',
    'текст інтерфейсу — лише в lib/src/l10n/*.arb',
  ),
  _Rule(
    r'\bIcons\.|\bColors\.(?!transparent\b)|\bColor\(0x|\bfontSize:',
    'вигляд — лише з Look: інакше дизайн його не змінить (ARCHITECTURE.md §9.3)',
    except: <String>{
      'lib/src/design/look.dart',
      'lib/src/design/parts/avatar.dart',
      // Чорнило людини — вміст фото, а не вигляд застосунку.
      'lib/src/content/ink.dart',
      // QR і відбиток ключа звіряють очима й камерою: кольори в них спільні для всіх.
      'lib/src/widgets/qr_image.dart',
      'lib/src/screens/secret_key_view.dart',
      // Поверх фото й відео тло завжди чорне.
      'lib/src/widgets/window_layer.dart',
      'lib/src/screens/call_view.dart',
      // Екрани безпеки дизайн не змінює (інваріант 14).
      'lib/src/screens/security_view.dart',
      'lib/src/screens/lock_view.dart',
    },
  ),
];

/// Без коментарів: у них назви заборонених класів якраз пояснюють.
String _code(String source) => source
    .split('\n')
    .where((String line) => !line.trimLeft().startsWith('//'))
    .join('\n');

List<String> _violations(String path, String source) => <String>[
  for (final _Rule rule in _rules)
    if (!rule.except.contains(path))
      for (final RegExpMatch match in RegExp(
        rule.pattern,
      ).allMatches(_code(source)))
        '$path: ${match[0]} — ${rule.why}',
];

Map<String, Object?> _arb(String locale) =>
    jsonDecode(File('lib/src/l10n/app_$locale.arb').readAsStringSync())
        as Map<String, Object?>;

/// Дужка одразу після вибору форми — її текст, а не змінна: `=0{Security}`.
Set<String> _placeholders(String message) => <String>{
  for (final RegExpMatch match in RegExp(
    r'(?<!=\d|zero|one|two|few|many|other)\{(\w+)(?=[,}])',
  ).allMatches(message))
    match[1]!,
};

void main() {
  test('lib/ has nothing forbidden', () {
    final List<String> found = <String>[
      for (final FileSystemEntity file in Directory(
        'lib',
      ).listSync(recursive: true))
        if (file is File &&
            file.path.endsWith('.dart') &&
            !file.path.startsWith('lib/src/l10n/generated/') &&
            !file.path.startsWith('lib/src/rust/'))
          ..._violations(file.path, file.readAsStringSync()),
    ];
    expect(found, isEmpty);
  });

  test('the scanner sees each forbidden call', () {
    const List<String> samples = <String>[
      'TextField()',
      'TextFormField()',
      'Image.memory(bytes)',
      'Image.network(url)',
      'await instantiateImageCodec(bytes)',
      'await loadFontFromList(bytes)',
      'await boundary.toImage()',
      'await image.toByteData()',
      'Texture(textureId: 1)',
      "MethodChannel('x')",
      'await RustLib.init()',
      'print(x)',
      'debugPrint(x)',
      "import 'package:intl/intl_standalone.dart';",
      "import 'package:intl/file_data_reader.dart';",
      "const Text('Hello')",
      "InputDecoration(labelText: 'Password')",
      'Icon(Icons.close)',
      'Colors.black',
      'const Color(0xFF000000)',
      'TextStyle(fontSize: 12)',
    ];
    for (final String sample in samples) {
      expect(_violations('lib/x.dart', sample), isNotEmpty, reason: sample);
    }
    expect(_violations('lib/x.dart', '/// Не TextField, а своє.'), isEmpty);
  });

  test('every message exists in every language', () {
    final Map<String, Object?> template = _arb('en');
    final Set<String> keys = template.keys
        .where((String key) => !key.startsWith('@'))
        .toSet();
    for (final String locale in <String>['uk', 'ru']) {
      final Map<String, Object?> arb = _arb(locale);
      expect(
        arb.keys.where((String key) => !key.startsWith('@')).toSet(),
        keys,
        reason: locale,
      );
      for (final String key in keys) {
        final String message = arb[key]! as String;
        expect(message.trim(), isNotEmpty, reason: '$locale: $key');
        expect(
          _placeholders(message),
          _placeholders(template[key]! as String),
          reason: '$locale: $key',
        );
      }
    }
  });
}
