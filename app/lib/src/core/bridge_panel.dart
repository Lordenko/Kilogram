import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api/panel.dart' as rust;
import 'acts.dart';
import 'bridge_act.dart';
import 'bridge_core_client.dart';
import 'chats.dart';
import 'panel.dart';

/// Команди панелі справжньому ядру.
class BridgePanel implements PanelClient {
  const BridgePanel();

  @override
  void show(PanelTab tab) => rust.showPanel(tab: _tabTo(tab));

  @override
  void showSet(int id) => rust.showSet(id: id);

  @override
  void showSetOf(int chat, int id) => rust.showSetOf(chat: chat, id: id);

  @override
  bool find(PanelTab tab, String text, {bool more = false}) =>
      rust.findDocs(tab: _tabTo(tab), more: more, text: text);

  @override
  void keep(KeepWhat what, int chat, int id, {required bool on}) =>
      rust.keepDoc(
        what: switch (what) {
          KeepWhat.sticker => rust.KeepWhat.sticker,
          KeepWhat.gif => rust.KeepWhat.gif,
          KeepWhat.set => rust.KeepWhat.set_,
        },
        chat: chat,
        id: id,
        on_: on,
      );

  @override
  void post(
    int chat,
    int doc, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    bool quiet = false,
  }) => rust.sendDoc(
    chat: chat,
    topic: topic,
    reply: replyTo(reply),
    doc: doc,
    quiet: quiet,
  );

  @override
  void askEmoji(List<int> ids) => rust.askEmoji(ids: Int64List.fromList(ids));

  @override
  void pastePicture() => rust.pastePicture();

  @override
  void used(List<Glyph> glyphs) => rust.usedEmoji(
    glyphs: <rust.GlyphInfo>[
      for (final Glyph glyph in glyphs)
        switch (glyph) {
          TextGlyph(:final String text) => rust.GlyphInfo(
            text: text,
            custom: 0,
          ),
          CustomGlyph(:final int id) => rust.GlyphInfo(text: '', custom: id),
        },
    ],
  );
}

/// Рівно одне поле заповнено: інакше ядро й міст — різних версій.
PanelNews? panelNews(rust.PanelInfo info) {
  if (info.docs case final rust.DocListInfo list) {
    return DocsShown(
      _place(list.place),
      <StockDoc>[for (final rust.DocInfo doc in list.docs) _doc(doc)],
      start: list.start,
      end: list.end,
    );
  }
  if (info.sets case final rust.SetListInfo list) {
    return SetsShown(_tab(list.tab), <StickerSet>[
      for (final rust.SetInfo set in list.sets) _set(set),
    ], found: list.found);
  }
  if (info.failed case final rust.PanelFailedInfo failed) {
    return PanelFailed(
      _place(failed.place),
      refusalFrom(failed.why),
      wait: Duration(seconds: failed.wait),
    );
  }
  if (info.drag case final rust.DragStep step) {
    return DragMoved(switch (step) {
      rust.DragStep.over => DragStep.over,
      rust.DragStep.away => DragStep.away,
      rust.DragStep.dropped => DragStep.dropped,
    });
  }
  if (info.used case final rust.UsedEmojiInfo used) {
    return UsedShown(<Glyph>[
      for (final rust.GlyphInfo glyph in used.glyphs)
        glyph.custom == 0 ? TextGlyph(glyph.text) : CustomGlyph(glyph.custom),
    ], premium: used.premium);
  }
  if (info.met case final rust.SetInfo set) {
    return SetMet(_set(set));
  }
  return null;
}

StickerSet _set(rust.SetInfo info) => StickerSet(
  id: info.id,
  title: info.title,
  count: info.count,
  added: info.added,
  emoji: info.emoji,
  cover: info.cover,
);

StockDoc _doc(rust.DocInfo info) => StockDoc(
  id: info.id,
  media: Media(
    width: info.width,
    height: info.height,
    size: info.size,
    kind: mediaKindFrom(info.kind),
    tiny: pixelsFrom(info.tinyWidth, info.tinyHeight, info.tiny),
  ),
  emoji: info.emoji,
  tint: info.tint,
  premium: info.premium,
  kept: info.kept,
);

PanelPlace _place(rust.PanelPlace place) => (
  kind: switch (place.kind) {
    rust.PanelPlaceKind.recent => PlaceKind.recent,
    rust.PanelPlaceKind.faved => PlaceKind.faved,
    rust.PanelPlaceKind.gifs => PlaceKind.gifs,
    rust.PanelPlaceKind.found => PlaceKind.found,
    rust.PanelPlaceKind.set_ => PlaceKind.set,
    rust.PanelPlaceKind.emoji => PlaceKind.emoji,
  },
  tab: _tab(place.tab),
  set: place.set_,
);

PanelTab _tab(rust.PanelTab tab) => switch (tab) {
  rust.PanelTab.emoji => PanelTab.emoji,
  rust.PanelTab.stickers => PanelTab.stickers,
  rust.PanelTab.gifs => PanelTab.gifs,
};

rust.PanelTab _tabTo(PanelTab tab) => switch (tab) {
  PanelTab.emoji => rust.PanelTab.emoji,
  PanelTab.stickers => rust.PanelTab.stickers,
  PanelTab.gifs => rust.PanelTab.gifs,
};
