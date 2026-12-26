import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/hinting.dart';
import '../chats/library.dart';
import '../content/stock_face.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/screen_body.dart';
import 'stock_grid.dart';

/// Що знайшов inline-бот — над полем. Перед першим запитом до нового бота кажемо, що написане
/// отримає він (інваріант 9).
class InlinePanel extends StatelessWidget {
  const InlinePanel({
    required this.hinting,
    required this.library,
    required this.onPick,
    super.key,
  });

  static const double _most = 260;
  static const double _cell = 96;
  static const double _row = 60;

  final Hinting hinting;
  final Library library;

  /// Надіслати знайдене: котре.
  final ValueChanged<int> onPick;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: hinting,
    builder: (BuildContext context, _) => switch (hinting.inline) {
      null => const SizedBox.shrink(),
      // Погодився чи глянув на знайдене — і набирає далі (`AUDIT.md` U222).
      final InlineFound now => TextFieldTapRegion(child: _view(context, now)),
    },
  );

  Widget _view(BuildContext context, InlineFound now) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final List<InlineItem> found = hinting.found;
    final bool loads = now.step == InlineStep.loading || hinting.isStale;
    final TextStyle quiet = look.text(TextRole.small, ColorRole.windowSubFg);
    return Material(
      color: look.color(ColorRole.composerBg),
      child: Container(
        constraints: const BoxConstraints(maxHeight: _most),
        decoration: BoxDecoration(
          border: Border(top: BorderSide(color: look.color(ColorRole.line))),
        ),
        child: now.step == InlineStep.ask
            ? SingleChildScrollView(
                primary: false,
                padding: const EdgeInsets.all(12),
                child: _ask(l10n, look, now),
              )
            : Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  Padding(
                    padding: const EdgeInsets.fromLTRB(14, 6, 14, 4),
                    child: Text(
                      now.hint.isEmpty
                          ? l10n.reachInline(now.bot)
                          : l10n.reachInlineHint(now.bot, now.hint),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: quiet,
                    ),
                  ),
                  if (loads) const LinearProgressIndicator(minHeight: 2),
                  if (now.button.isNotEmpty)
                    TextButton(
                      onPressed: () => hinting.act(InlineAct.button),
                      child: Text(now.button),
                    ),
                  if (now.step == InlineStep.failed)
                    Padding(
                      padding: const EdgeInsets.all(12),
                      child: ErrorNote(l10n.reachInlineFailed),
                    )
                  else if (found.isEmpty && !loads)
                    Padding(
                      padding: const EdgeInsets.all(12),
                      child: Text(
                        l10n.talkFoundNothing,
                        textAlign: TextAlign.center,
                        style: quiet,
                      ),
                    )
                  else if (found.isNotEmpty)
                    Flexible(child: _found(context, l10n, now, found)),
                ],
              ),
      ),
    );
  }

  Widget _ask(AppLocalizations l10n, Look look, InlineFound now) => Column(
    spacing: 8,
    children: <Widget>[
      Text(
        l10n.reachInlineAsk(now.bot),
        textAlign: TextAlign.center,
        style: look.text(TextRole.body, ColorRole.windowFg),
      ),
      FilledButton(
        onPressed: () => hinting.act(InlineAct.trust),
        child: Text(l10n.reachInlineTrust),
      ),
    ],
  );

  Widget _found(
    BuildContext context,
    AppLocalizations l10n,
    InlineFound now,
    List<InlineItem> found,
  ) => NotificationListener<ScrollUpdateNotification>(
    onNotification: (ScrollUpdateNotification at) {
      if (at.metrics.extentAfter < _cell && now.more) {
        hinting.act(InlineAct.more);
      }
      return false;
    },
    child: now.gallery
        ? GridView.builder(
            shrinkWrap: true,
            primary: false,
            padding: const EdgeInsets.all(4),
            gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
              maxCrossAxisExtent: _cell,
              mainAxisExtent: _cell,
              mainAxisSpacing: 2,
              crossAxisSpacing: 2,
            ),
            itemCount: found.length,
            itemBuilder: (BuildContext context, int index) =>
                _cellOf(context, l10n, found[index], index),
          )
        : ListView.builder(
            shrinkWrap: true,
            primary: false,
            itemExtent: math.max(
              _row,
              MediaQuery.textScalerOf(context).scale(_row),
            ),
            itemCount: found.length,
            itemBuilder: (BuildContext context, int index) =>
                _rowOf(context, l10n, found[index], index),
          ),
  );

  VoidCallback? _take(int index) =>
      hinting.isStale ? null : () => onPick(index);

  Widget _cellOf(
    BuildContext context,
    AppLocalizations l10n,
    InlineItem item,
    int index,
  ) {
    final StockDoc? doc = item.doc;
    final String title = item.title.isEmpty
        ? l10n.reachInlineItem(index + 1)
        : item.title;
    return StockCell(
      key: ValueKey<int>(index),
      label: title,
      onTap: _take(index),
      onPoint: doc == null ? null : (bool on) => library.point(doc.id, on: on),
      child: doc == null
          ? Text(title, maxLines: 3, overflow: TextOverflow.ellipsis)
          : StockFace(library: library, doc: doc, side: _cell - 2),
    );
  }

  Widget _rowOf(
    BuildContext context,
    AppLocalizations l10n,
    InlineItem item,
    int index,
  ) {
    final Look look = Look.of(context);
    final StockDoc? doc = item.doc;
    final String about = <String>[
      if (item.seconds > 0) durationText(item.seconds),
      if (item.about.isNotEmpty) item.about.replaceAll('\n', ' '),
    ].join(' · ');
    return Semantics(
      container: true,
      button: true,
      child: InkWell(
        key: ValueKey<int>(index),
        onTap: _take(index),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 5),
          child: Row(
            spacing: 12,
            children: <Widget>[
              ClipRRect(
                borderRadius: BorderRadius.circular(5),
                child: doc == null
                    ? ColoredBox(
                        color: look.color(ColorRole.windowBgOver),
                        child: SizedBox.square(
                          dimension: 46,
                          child: Center(
                            child: AppIconView(
                              item.seconds > 0 ? AppIcon.play : AppIcon.link,
                              color: look.color(ColorRole.iconFg),
                            ),
                          ),
                        ),
                      )
                    : StockFace(library: library, doc: doc, side: 46),
              ),
              Expanded(
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    Text(
                      item.title.isEmpty
                          ? l10n.reachInlineItem(index + 1)
                          : item.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: look.text(TextRole.author, ColorRole.windowBoldFg),
                    ),
                    if (about.isNotEmpty)
                      Text(
                        about,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: look.text(TextRole.body, ColorRole.windowSubFg),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
