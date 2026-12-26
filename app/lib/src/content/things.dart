import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/marks.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/avatar.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import '../widgets/countdown.dart' show durationText;
import 'forwarded.dart' show ChatLinks;
import 'photo.dart';
import 'plain.dart';
import 'scene.dart';

/// Картка посилання, місце, контакт, коментарі й «через бота»: усе прийшло в самому повідомленні, на
/// сайти звідси ніхто не ходить (інваріант 9). Адреси тут немає: відкриває ядро за номером.
BubbleContent linkedContent(BuildContext context, MessageScene scene) {
  final BubbleContent plain = textContent(context, scene);
  final WebCard? card = scene.message.more.reach?.card;
  return card == null
      ? plain
      : BubbleContent(
          text: plain.text,
          under: _CardView(card: card, scene: scene),
        );
}

/// Натиснути на щось у повідомленні; `null` — нема через що.
VoidCallback? _opens(BuildContext context, MessageScene scene, ThingKind what) {
  final ChatLinks? links = ChatLinks.of(context);
  return links == null
      ? null
      : () => links.chat.reach.open(scene.message.id, what);
}

/// Картинка повідомлення на все дане місце; мініатюра, доки її ще немає.
class _Picture extends StatelessWidget {
  const _Picture(this.scene);

  final MessageScene scene;

  @override
  Widget build(BuildContext context) => ColoredBox(
    color: Look.of(context).color(ColorRole.windowBgOver),
    child: ListenableBuilder(
      listenable: scene.pictures,
      builder: (_, _) => SizedBox.expand(
        child: MessagePicture(
          pictures: scene.pictures,
          id: scene.message.id,
          fit: BoxFit.cover,
        ),
      ),
    ),
  );
}

class _CardView extends StatelessWidget {
  const _CardView({required this.card, required this.scene});

  static const double _small = 60;
  static const int _lines = 6;

  final WebCard card;
  final MessageScene scene;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Tone tone = scene.tone;
    final Color line = look.color(ColorRole.bubbleQuoteLine, tone);
    final Media? file = scene.message.file;
    final VoidCallback? open = _opens(context, scene, ThingKind.card);
    final TextStyle body = look.text(
      TextRole.message,
      ColorRole.bubbleText,
      tone,
    );
    final Widget words = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      spacing: 1,
      children: <Widget>[
        if (card.site.isNotEmpty)
          Text(
            card.site,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: look.text(TextRole.author, ColorRole.bubbleService, tone),
          ),
        if (card.title.isNotEmpty)
          Text(
            card.title,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: body.copyWith(fontWeight: FontWeight.w600),
          ),
        if (card.text.isNotEmpty)
          Text(
            card.text,
            maxLines: _lines,
            overflow: TextOverflow.ellipsis,
            style: body,
          ),
      ],
    );
    final bool large = file != null && (card.large || card.seconds > 0);
    return Semantics(
      button: open != null,
      label: l10n.reachCard(cardText(card)),
      excludeSemantics: true,
      onTap: open,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          onTap: open,
          child: ClipRRect(
            borderRadius: BorderRadius.circular(5),
            child: Container(
              padding: const EdgeInsets.fromLTRB(7, 4, 7, 6),
              decoration: BoxDecoration(
                color: line.withAlpha(26),
                border: Border(left: BorderSide(color: line, width: 3)),
              ),
              child: file == null
                  ? words
                  : large
                  ? Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      spacing: 6,
                      children: <Widget>[words, _wide(look, file)],
                    )
                  : Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      spacing: 8,
                      children: <Widget>[
                        Expanded(child: words),
                        ClipRRect(
                          borderRadius: BorderRadius.circular(4),
                          child: SizedBox.square(
                            dimension: _small,
                            child: _Picture(scene),
                          ),
                        ),
                      ],
                    ),
            ),
          ),
        ),
      ),
    );
  }

  /// Ширина — зі слів повідомлення: картинка, прийшовши, нічого не зсуне.
  Widget _wide(Look look, Media file) {
    final ({double width, double ratio}) place = photoPlace(file);
    return SizedBox(
      width: place.width,
      child: AspectRatio(
        aspectRatio: math.max(place.ratio, 1),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(4),
          child: Stack(
            fit: StackFit.expand,
            children: <Widget>[
              _Picture(scene),
              if (card.seconds > 0) ...<Widget>[
                Center(
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: look.color(ColorRole.mediaBg),
                      shape: BoxShape.circle,
                    ),
                    child: SizedBox.square(
                      dimension: 44,
                      child: Center(
                        child: AppIconView(
                          AppIcon.play,
                          color: look.color(ColorRole.mediaFg),
                        ),
                      ),
                    ),
                  ),
                ),
                Positioned(
                  left: 6,
                  top: 6,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: look.color(ColorRole.mediaBg),
                      borderRadius: BorderRadius.circular(9),
                    ),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 6,
                        vertical: 1,
                      ),
                      child: Text(
                        durationText(card.seconds),
                        style: look.text(
                          TextRole.messageDate,
                          ColorRole.mediaFg,
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

/// Картка словами: для зчитувача екрана.
String cardText(WebCard card) => <String>[
  if (card.site.isNotEmpty) card.site,
  if (card.title.isNotEmpty) card.title,
  if (card.text.isNotEmpty) card.text,
].join('. ');

/// Місце: карту намалював сервер Telegram, позначка посередині — наша.
BubbleContent placeContent(BuildContext context, MessageScene scene) {
  final Spot? spot = scene.message.more.reach?.spot;
  if (spot == null) {
    return namedContent(context, scene);
  }
  final AppLocalizations l10n = AppLocalizations.of(context);
  final Media? file = scene.message.file;
  final VoidCallback? open = _opens(context, scene, ThingKind.place);
  final double width = file == null
      ? _mapWidth
      : math.max(photoPlace(file).width, captionMin);
  final bool moves = spot.until * 1000 > DateTime.now().millisecondsSinceEpoch;
  final String words = <String>[
    if (spot.title.isNotEmpty) spot.title,
    if (spot.address.isNotEmpty) spot.address,
    if (moves) l10n.reachSpotMoves(clockText(spot.until)),
  ].join('\n');
  return BubbleContent(
    edge: true,
    width: width,
    text: Marked(words, <Mark>[
      if (spot.title.isNotEmpty) Mark(MarkKind.bold, 0, spot.title.length),
    ]),
    block: ExcludeFocus(
      child: Semantics(
        button: open != null,
        label: l10n.reachSpotOpen,
        excludeSemantics: true,
        onTap: open,
        child: MouseRegion(
          cursor: SystemMouseCursors.click,
          child: GestureDetector(
            onTap: open,
            child: SizedBox(
              width: width,
              height: width / 2,
              child: Stack(
                alignment: Alignment.center,
                children: <Widget>[
                  Positioned.fill(
                    child: file == null
                        ? ColoredBox(
                            color: Look.of(context)
                                .color(ColorRole.windowBgOver),
                          )
                        : _Picture(scene),
                  ),
                  const _Pin(),
                ],
              ),
            ),
          ),
        ),
      ),
    ),
  );
}

const double _mapWidth = 300;

/// Позначка місця: вістря — посередині карти.
class _Pin extends StatelessWidget {
  const _Pin();

  static const Size _size = Size(24, 32);

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Padding(
      padding: EdgeInsets.only(bottom: _size.height),
      child: CustomPaint(
        size: _size,
        painter: _PinPainter(
          back: look.color(ColorRole.dangerFg),
          hole: look.color(ColorRole.windowBg),
        ),
      ),
    );
  }
}

class _PinPainter extends CustomPainter {
  const _PinPainter({required this.back, required this.hole});

  final Color back;
  final Color hole;

  @override
  void paint(Canvas canvas, Size size) {
    final double r = size.width / 2;
    canvas
      ..drawPath(
        Path()
          ..moveTo(r, size.height)
          ..quadraticBezierTo(0, r * 1.7, 0, r)
          ..arcToPoint(Offset(size.width, r), radius: Radius.circular(r))
          ..quadraticBezierTo(size.width, r * 1.7, r, size.height)
          ..close(),
        Paint()..color = back,
      )
      ..drawCircle(Offset(r, r), r * 0.38, Paint()..color = hole);
  }

  @override
  bool shouldRepaint(_PinPainter old) => old.back != back || old.hole != hole;
}

/// Контакт: хто це, номер і що з ним можна.
BubbleContent contactContent(BuildContext context, MessageScene scene) {
  final ContactCard? contact = scene.message.more.reach?.contact;
  return contact == null
      ? namedContent(context, scene)
      : BubbleContent(
          block: _ContactView(contact: contact, scene: scene),
        );
}

class _ContactView extends StatelessWidget {
  const _ContactView({required this.contact, required this.scene});

  final ContactCard contact;
  final MessageScene scene;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Tone tone = scene.tone;
    final ChatLinks? links = ChatLinks.of(context);
    final VoidCallback? add = _opens(context, scene, ThingKind.contact);
    final String name = contact.name.isEmpty ? l10n.chatSomeone : contact.name;
    return ConstrainedBox(
      constraints: const BoxConstraints(minWidth: 220),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          ExcludeSemantics(
            child: Row(
              mainAxisSize: MainAxisSize.min,
              spacing: 10,
              children: <Widget>[
                Avatar(
                  face: AvatarFace.chat(contact.user, ChatKind.person, name),
                  size: 42,
                ),
                Flexible(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Text(
                        name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: look.text(
                          TextRole.author,
                          ColorRole.bubbleService,
                          tone,
                        ),
                      ),
                      if (contact.phone.isNotEmpty)
                        Text(
                          contact.phone,
                          style: look.text(
                            TextRole.message,
                            ColorRole.bubbleText,
                            tone,
                          ),
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
          Wrap(
            children: <Widget>[
              if (contact.user != 0 && links != null)
                _Act(
                  l10n.reachContactOpen,
                  tone: tone,
                  onTap: () => links.onChat(contact.user, name),
                ),
              if (contact.user != 0 && !contact.known && add != null)
                _Act(l10n.reachContactAdd, tone: tone, onTap: add),
              if (contact.phone.isNotEmpty)
                _Act(
                  l10n.reachPhoneCopy,
                  tone: tone,
                  onTap: () =>
                      Clipboard.setData(ClipboardData(text: contact.phone)),
                ),
            ],
          ),
        ],
      ),
    );
  }
}

/// Дія словами в бульбашці. Клавіатура бере її з меню повідомлення.
class _Act extends StatelessWidget {
  const _Act(this.text, {required this.tone, required this.onTap});

  final String text;
  final Tone tone;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    child: InkWell(
      canRequestFocus: false,
      borderRadius: BorderRadius.circular(4),
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 7),
        child: Text(
          text,
          style: Look.of(context)
              .text(TextRole.button, ColorRole.bubbleService, tone),
        ),
      ),
    ),
  );
}

/// Коментарі під дописом; `null` — їх тут немає.
Widget? commentsRow(BuildContext context, MessageScene scene) {
  final Message message = scene.album.isEmpty
      ? scene.message
      : scene.album
            .map((AlbumPart part) => part.message)
            .firstWhere(
              (Message one) => one.more.reach?.comments != null,
              orElse: () => scene.message,
            );
  final Comments? comments = message.more.reach?.comments;
  final ChatLinks? links = ChatLinks.of(context);
  if (comments == null || links == null) {
    return null;
  }
  final Look look = Look.of(context);
  final Color color = look.color(ColorRole.bubbleService, scene.tone);
  return Padding(
    padding: const EdgeInsets.only(top: 6),
    child: Semantics(
      button: true,
      child: InkWell(
        canRequestFocus: false,
        borderRadius: BorderRadius.circular(6),
        onTap: () => links.chat.reach.open(message.id, ThingKind.comments),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 2, vertical: 5),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            spacing: 8,
            children: <Widget>[
              AppIconView(AppIcon.discussion, color: color, size: 18),
              Flexible(
                child: Text(
                  commentsText(AppLocalizations.of(context), comments),
                  style: look.text(
                    TextRole.button,
                    ColorRole.bubbleService,
                    scene.tone,
                  ),
                ),
              ),
              if (comments.fresh)
                SizedBox.square(
                  dimension: 7,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: color,
                      shape: BoxShape.circle,
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    ),
  );
}

String commentsText(AppLocalizations l10n, Comments comments) => <String>[
  if (comments.count == 0)
    l10n.reachCommentsNone
  else
    l10n.reachComments(comments.count),
  if (comments.fresh) l10n.reachCommentsFresh,
].join(' · ');

/// «Через @бота»: натиск кличе його знову; `null` — писала сама людина.
Widget? viaRow(BuildContext context, MessageScene scene) {
  final String via = scene.message.more.reach?.via ?? '';
  final ChatLinks? links = ChatLinks.of(context);
  if (via.isEmpty) {
    return null;
  }
  return ExcludeSemantics(
    child: MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        onTap: links == null ? null : () => links.chat.onFill?.call('@$via '),
        child: Text(
          AppLocalizations.of(context).reachVia(via),
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: Look.of(context)
              .text(TextRole.author, ColorRole.bubbleService, scene.tone),
        ),
      ),
    ),
  );
}
