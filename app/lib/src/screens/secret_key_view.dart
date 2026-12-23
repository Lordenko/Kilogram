import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import '../widgets/window_layer.dart';
import 'chat_texts.dart';

/// Ключ шифрування секретного чату на все вікно; поки його не просили — нічого.
class SecretKeyView extends StatelessWidget {
  const SecretKeyView({required this.chat, super.key});

  static const double _maxWidth = 420;

  final OpenChat chat;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: chat,
    builder: (BuildContext context, _) => switch (chat.secret) {
      // Звіряють його очима, тож дизайн тут не діє (інваріант 14).
      final SecretInfo secret when chat.showsKey => LookScope(
        look: Look.safe.of(Theme.of(context).brightness),
        child: Builder(
          builder: (BuildContext context) => _layer(context, secret.keyPrint),
        ),
      ),
      _ => const SizedBox.shrink(),
    },
  );

  Widget _layer(BuildContext context, List<int> keyPrint) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final String name = chatTitle(l10n, chat.kind, chat.title);
    return WindowLayer(
      label: l10n.secretKey,
      closeLabel: l10n.actionClose,
      onClose: chat.closeKey,
      child: Center(
        child: SingleChildScrollView(
          // Згори — місце кнопки «Закрити».
          padding: const EdgeInsets.fromLTRB(screenGap, 64, screenGap, 16),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: _maxWidth),
            child: Column(
              spacing: screenGap,
              children: <Widget>[
                ScreenTitle(l10n.secretKey),
                KeyPicture(keyPrint: keyPrint, label: l10n.secretKeyPicture),
                // Не переноситься: рядки мусять збігатися з тими, що в співрозмовника.
                FittedBox(
                  fit: BoxFit.scaleDown,
                  child: Text(
                    keyText(keyPrint),
                    softWrap: false,
                    style: const TextStyle(
                      fontSize: 16,
                      fontFeatures: <FontFeature>[FontFeature.tabularFigures()],
                    ),
                  ),
                ),
                Text(l10n.secretKeyNote(name), textAlign: TextAlign.center),
                Text(l10n.secretKeyNotHere, textAlign: TextAlign.center),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Перші 32 байти [keyPrint] шістнадцятковими парами: 4 рядки по 8, як в інших застосунках.
String keyText(List<int> keyPrint) {
  const int row = 8;
  return <String>[
    for (int at = 0; at < 4 * row; at += row)
      keyPrint
          .sublist(at, at + row)
          .map((int byte) => byte.toRadixString(16).padLeft(2, '0'))
          .join(' '),
  ].join('\n');
}

/// Кольори точок картинки, рядок за рядком: по два біти на точку, від молодших у кожному байті.
/// Правило й кольори — спільні для всіх застосунків (`secretChat.key_hash` у TDLib): інакше
/// звіряти не було б із чим.
List<Color> keyColors(List<int> keyPrint) => <Color>[
  for (final int byte in keyPrint)
    for (int shift = 0; shift < 8; shift += 2) _palette[byte >> shift & 3],
];

/// Не з теми: дизайн не змінює того, за чим перевіряють безпеку (інваріант 14).
const List<Color> _palette = <Color>[
  Color(0xFFFFFFFF),
  Color(0xFFD5E6F3),
  Color(0xFF2D5775),
  Color(0xFF2F99C9),
];

/// Картинка ключа, 12×12 точок.
class KeyPicture extends StatelessWidget {
  const KeyPicture({required this.keyPrint, required this.label, super.key});

  static const int side = 12;
  static const double _size = 240;

  final List<int> keyPrint;

  /// Для зчитувача екрана: самої картинки він не прочитає, для цього є текст.
  final String label;

  @override
  Widget build(BuildContext context) => Semantics(
    label: label,
    image: true,
    child: CustomPaint(
      size: const Size.square(_size),
      painter: _KeyPainter(keyPrint),
    ),
  );
}

class _KeyPainter extends CustomPainter {
  const _KeyPainter(this.keyPrint);

  final List<int> keyPrint;

  @override
  void paint(Canvas canvas, Size size) {
    final double dot = size.width / KeyPicture.side;
    for (final (int index, Color color) in keyColors(keyPrint).indexed) {
      canvas.drawRect(
        Offset(index % KeyPicture.side * dot, index ~/ KeyPicture.side * dot) &
            Size.square(dot),
        // Без згладжування: інакше між сусідніми точками видно шви.
        Paint()
          ..color = color
          ..isAntiAlias = false,
      );
    }
  }

  @override
  bool shouldRepaint(_KeyPainter old) => !listEquals(old.keyPrint, keyPrint);
}
