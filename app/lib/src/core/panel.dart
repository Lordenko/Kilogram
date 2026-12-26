/// Панель емодзі, стікерів і GIF, перетягнуте й вставлене. Те саме, що `kg_ipc::panel`.
library;

import 'acts.dart';
import 'chats.dart';

/// Чат, якого немає: його «повідомлення» — документи панелі й власні емодзі (`kg_ipc::LIBRARY`).
/// Їхні картинки, рух і GIF просять тими самими командами, що й у звичайному чаті.
const int libraryChat = -0x8000000000000000;

/// Стільки власних емодзі ядро назве за раз (`DOCS_MAX` у `kg-ipc`).
const int docsMax = 200;

/// Стільки останніх емодзі ядро пам'ятає (`USED_MAX` у `kg-ipc`).
const int usedMax = 60;

/// Команди панелі. Відповідь — [PanelNews].
abstract interface class PanelClient {
  /// Відкрито сторінку. Відповідь — [SetsShown] і [DocsShown].
  void show(PanelTab tab);

  /// Показати набір. Відповідь — [DocsShown].
  void showSet(int id);

  /// Показати набір, із якого стікер повідомлення; чат 0 і повідомлення 0 — значки для тем.
  /// Відповідь — [SetMet].
  void showSetOf(int chat, int id);

  /// Шукати; порожнє — більше не шукати, [more] — наступну частину. `false` — задовге.
  bool find(PanelTab tab, String text, {bool more = false});

  /// Лишити собі чи забрати; [chat] — чат повідомлення або [libraryChat].
  void keep(KeepWhat what, int chat, int id, {required bool on});

  /// Надіслати документ.
  void post(
    int chat,
    int doc, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    bool quiet = false,
  });

  /// Дізнатись про власні емодзі, до [docsMax] разом. Відповідь — [DocsShown] чи [PanelFailed] з
  /// [PlaceKind.emoji].
  void askEmoji(List<int> ids);

  /// Узяти картинку з буфера. Відповідь — `FilePicked`, як після вибору в діалозі, чи
  /// `FileNotPicked`.
  void pastePicture();

  /// Якими емодзі людина користувалась, від останнього: раз, коли панель закрито.
  void used(List<Glyph> glyphs);
}

/// Сторінка панелі.
enum PanelTab { emoji, stickers, gifs }

/// Звідки документи.
enum PlaceKind {
  recent,
  faved,

  /// Збережені GIF.
  gifs,

  /// Знайдене на сторінці.
  found,

  /// Набір.
  set,

  /// Власні емодзі, про які питали.
  emoji,
}

/// `tab` має сенс для знайденого, `set` — для набору.
typedef PanelPlace = ({PlaceKind kind, PanelTab tab, int set});

const PanelPlace recentStickers = (
  kind: PlaceKind.recent,
  tab: PanelTab.stickers,
  set: 0,
);
const PanelPlace favedStickers = (
  kind: PlaceKind.faved,
  tab: PanelTab.stickers,
  set: 0,
);
const PanelPlace savedGifs = (kind: PlaceKind.gifs, tab: PanelTab.gifs, set: 0);

PanelPlace foundIn(PanelTab tab) => (kind: PlaceKind.found, tab: tab, set: 0);

/// Чий він, набір каже сам: сторінка тут завжди та сама.
PanelPlace placeOfSet(int id) =>
    (kind: PlaceKind.set, tab: PanelTab.stickers, set: id);

/// Що лишити собі.
enum KeepWhat {
  /// Стікер — в улюблені.
  sticker,

  /// Анімацію — у збережені GIF.
  gif,

  /// Набір — у свої.
  set,
}

/// Набір.
final class StickerSet {
  const StickerSet({
    required this.id,
    this.title = '',
    this.count = 0,
    this.added = false,
    this.emoji = false,
    this.cover = 0,
  });

  final int id;
  final String title;
  final int count;

  /// Уже серед своїх.
  final bool added;

  /// Набір власних емодзі.
  final bool emoji;

  /// Документ, яким його позначити; 0 — ще невідомо.
  final int cover;
}

/// Стікер, GIF чи власне емодзі.
final class StockDoc {
  const StockDoc({
    required this.id,
    required this.media,
    this.emoji = '',
    this.tint = false,
    this.premium = false,
    this.kept = false,
  });

  final int id;
  final Media media;

  /// Звичайне емодзі, якому відповідає.
  final String emoji;

  /// Одноколірне: його фарбують у колір тексту.
  final bool tint;

  /// Надіслати його може лише Premium.
  final bool premium;

  /// Серед улюблених чи збережених.
  final bool kept;

  /// Очима того, хто показує медіа повідомлень: чат у нього — [libraryChat].
  Message get asMessage =>
      Message(id: id, date: 0, detail: emoji, media: media);
}

/// Емодзі, яким людина користувалась.
sealed class Glyph {
  const Glyph();
}

final class TextGlyph extends Glyph {
  const TextGlyph(this.text);

  final String text;

  @override
  bool operator ==(Object other) => other is TextGlyph && other.text == text;

  @override
  int get hashCode => text.hashCode;
}

/// Власне: номер документа.
final class CustomGlyph extends Glyph {
  const CustomGlyph(this.id);

  final int id;

  @override
  bool operator ==(Object other) => other is CustomGlyph && other.id == id;

  @override
  int get hashCode => id.hashCode;
}

/// Що ядро каже про панель.
sealed class PanelNews {
  const PanelNews();
}

/// Набори сторінки: свої чи знайдені, усі нараз.
final class SetsShown extends PanelNews {
  const SetsShown(this.tab, this.sets, {this.found = false});

  final PanelTab tab;
  final bool found;
  final List<StickerSet> sets;
}

/// Документи.
final class DocsShown extends PanelNews {
  const DocsShown(this.place, this.docs, {this.start = true, this.end = true});

  final PanelPlace place;

  /// Перша частина: що було, забути.
  final bool start;

  /// Остання частина; для пошуку — чи більше немає взагалі.
  final bool end;
  final List<StockDoc> docs;
}

final class PanelFailed extends PanelNews {
  const PanelFailed(this.place, this.reason, {this.wait = Duration.zero});

  final PanelPlace place;
  final ChatRefusal reason;

  /// Скільки просить зачекати сервер.
  final Duration wait;
}

/// Що тримають над вікном.
enum DragStep {
  /// Файли: їх можна кинути сюди.
  over,

  /// Уже нічого.
  away,

  /// Кинули: далі — як після вибору в діалозі.
  dropped,
}

final class DragMoved extends PanelNews {
  const DragMoved(this.step);

  final DragStep step;
}

/// Емодзі, якими людина користувалась, від останнього.
final class UsedShown extends PanelNews {
  const UsedShown(this.glyphs, {this.premium = false});

  /// Без Premium чужих власних емодзі не надіслати.
  final bool premium;
  final List<Glyph> glyphs;
}

/// Набір, про який питали з повідомлення.
final class SetMet extends PanelNews {
  const SetMet(this.set);

  final StickerSet set;
}
