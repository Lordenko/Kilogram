import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/duties.dart';
import '../chats/library.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'chat_slots.dart';
import 'chat_texts.dart';
import 'stock_grid.dart';
import 'stock_panel.dart';

/// Стікер чи GIF із повідомлення — собі, і набір, із якого він.
Iterable<MessageAction> stockActions(
  BuildContext context,
  OpenChat chat,
  Message message,
) sync* {
  final MediaKind? kind = message.file?.kind;
  final Library? library = LibraryScope.of(context);
  final bool sticker =
      kind == MediaKind.sticker ||
      kind == MediaKind.vector ||
      kind == MediaKind.clip;
  if (library == null ||
      message.id <= 0 ||
      chat.kind == ChatKind.secret ||
      !sticker && kind != MediaKind.gif) {
    // Файла секретного чату на сервері без нас ніхто не прочитає: в улюблені йому нема як.
    return;
  }
  final AppLocalizations l10n = AppLocalizations.of(context);
  if (sticker) {
    yield (
      icon: AppIcon.stickers,
      label: l10n.stockShowSet,
      run: () {
        library.meet(chat.chat, message.id);
        chat.openSheet(const KitSheet());
      },
      danger: false,
    );
  }
  // Заборонене до збереження не лишаємо й собі: стікер без набору — теж будь-яка картинка.
  if (!message.protected && !(chat.info?.protected ?? true)) {
    yield (
      icon: AppIcon.saved,
      label: sticker ? l10n.stockFave : l10n.stockGifKeep,
      run: () => library.keepFrom(chat.chat, message),
      danger: false,
    );
  }
}

/// Набір, із якого стікер повідомлення.
class KitView extends StatelessWidget {
  const KitView({required this.chat, super.key});

  final OpenChat chat;

  @override
  Widget build(BuildContext context) {
    final Library library = LibraryScope.of(context)!;
    return ListenableBuilder(
      listenable: library,
      builder: (BuildContext context, _) {
        final AppLocalizations l10n = AppLocalizations.of(context);
        final StickerSet? set = library.met;
        final PanelFailed? trouble =
            library.metTrouble ??
            (set == null ? null : library.failureOf(placeOfSet(set.id)));
        final List<StockDoc>? docs = set == null
            ? null
            : library.docsOf(placeOfSet(set.id));
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: 8,
          children: <Widget>[
            if (set != null) SetHead(library: library, set: set),
            if (trouble != null)
              ErrorNote(refusalText(l10n, trouble.reason))
            else if (docs == null)
              LinearProgressIndicator(semanticsLabel: l10n.chatLoading)
            else
              StockGrid(
                library: library,
                docs: docs,
                chat: chat.kind,
                emoji: set?.emoji ?? false,
                shrinks: true,
                onTake: (StockDoc doc) {
                  chat.duties.close();
                  if (!chat.canWrite) {
                    return;
                  }
                  set?.emoji ?? false
                      ? chat.onEmoji?.call(doc.emoji, doc.id)
                      : chat.onPost?.call(doc.id);
                },
              ),
          ],
        );
      },
    );
  }
}
