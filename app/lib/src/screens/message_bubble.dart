import 'package:flutter/rendering.dart' show RenderViewportBase;
import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/films.dart';
import '../chats/marks.dart';
import '../chats/music.dart';
import '../chats/pictures.dart';
import '../chats/stickers.dart';
import '../chats/voices.dart';
import '../content/contents.dart';
import '../content/forwarded.dart';
import '../content/keys.dart';
import '../content/marked.dart';
import '../content/pickable_text.dart';
import '../content/poll.dart' show pollText;
import '../content/reactions.dart' show reactedOf, reactionText;
import '../content/scene.dart';
import '../content/things.dart' show cardText, commentsText;
import '../core/core_client.dart';
import '../design/design_view.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/avatar.dart';
import '../design/parts/service_pill.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/dust.dart' show BubbleSpot;
import '../motion/motion.dart';
import '../motion/sparks.dart';
import '../widgets/bleed.dart';
import '../widgets/meta_text.dart';
import 'chat_texts.dart';
import 'delivery_icon.dart';

/// Одне повідомлення. Для зчитувача екрана — один вузол: автор, текст, час і стан, а в ньому —
/// лише кнопки медіа. Із клавіатури те саме робить меню.
class MessageBubble extends StatelessWidget {
  const MessageBubble({
    required this.message,
    required this.peer,
    required this.read,
    required this.selected,
    required this.flashed,
    required this.onMenu,
    required this.onHold,
    required this.onQuote,
    required this.pictures,
    required this.moving,
    required this.commands,
    required this.chat,
    required this.stickers,
    required this.voices,
    required this.music,
    required this.films,
    this.album = const <AlbumPart>[],
    this.onUnguard,
    this.inGroup = false,
    this.joinedUp = false,
    this.joinedDown = false,
    super.key,
  });

  final Message message;

  /// Назва чату: автор, коли сам він порожній.
  final String peer;

  /// Чи прочитала інша сторона.
  final bool read;

  /// На ньому стоїть клавіатура.
  final bool selected;

  /// До нього щойно перейшли.
  final bool flashed;

  /// Відкрити меню в точці екрана.
  final ValueChanged<Offset> onMenu;

  /// Затиснули й тримають.
  final VoidCallback onHold;

  /// `null` — перейти до цитати нема куди.
  final VoidCallback? onQuote;
  final Pictures pictures;

  /// Файл повідомлення в дорозі.
  final FileMoving? moving;
  final MediaCommands commands;
  final int chat;
  final Stickers stickers;
  final VoiceShow voices;
  final MusicShow music;
  final Films films;

  /// Як у [MessageScene.album]; [message] — перше з них.
  final List<AlbumPart> album;

  /// Відповісти на прохання зняти захист чату; `null` — ні про що не просять.
  final ValueChanged<bool>? onUnguard;

  /// У групі ліворуч від чужих — аватар.
  final bool inGroup;

  /// Одразу над цим — повідомлення того самого автора.
  final bool joinedUp;

  /// І одразу під ним.
  final bool joinedDown;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Color flash = look.color(ColorRole.select);
    return Semantics(
      container: true,
      explicitChildNodes: true,
      label: _label(l10n),
      selected: selected,
      focused: selected,
      onTap: () => onMenu(_center(context)),
      onTapHint: l10n.messageMenu,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        excludeFromSemantics: true,
        onTap: _storm(context),
        onSecondaryTapUp: (TapUpDetails tap) => onMenu(tap.globalPosition),
        onLongPress: onHold,
        child: AnimatedContainer(
          duration: Motion.of(context).chat
              ? const Duration(milliseconds: 200)
              : Duration.zero,
          padding: EdgeInsets.only(
            top: look.metric(
              joinedUp ? Metric.bubbleGapJoined : Metric.bubbleGap,
            ),
          ),
          color: flashed ? flash : flash.withAlpha(0),
          foregroundDecoration: BoxDecoration(
            border: Border.all(
              color: selected
                  ? look.color(ColorRole.focus)
                  : Colors.transparent,
              width: 2,
            ),
          ),
          child: message.content.isService
              ? _service(l10n, look)
              : _placed(context, l10n, look),
        ),
      ),
    );
  }

  /// Повідомлення з самих емодзі від натиску розсипає їх на весь чат.
  VoidCallback? _storm(BuildContext context) {
    final String? emoji = message.content == Content.text
        ? soleEmoji(message.text)
        : null;
    return emoji == null
        ? null
        : () {
            final RenderBox? area = context
                .findAncestorRenderObjectOfType<RenderViewportBase>();
            if (area != null) {
              Sparks.of(context)
                  ?.storm(emoji, area.localToGlobal(Offset.zero) & area.size);
            }
          };
  }

  Widget _service(AppLocalizations l10n, Look look) {
    final Widget pill = ExcludeSemantics(
      child: ServicePill(messageText(l10n, message, peer: peer)),
    );
    final ValueChanged<bool>? onUnguard = this.onUnguard;
    if (onUnguard == null) {
      return pill;
    }
    return Column(
      children: <Widget>[
        pill,
        Material(
          color: look.color(ColorRole.windowBg),
          borderRadius: BorderRadius.circular(
            look.metric(Metric.chatServiceRadius),
          ),
          child: Wrap(
            children: <Widget>[
              for (final bool yes in const <bool>[true, false])
                TextButton(
                  onPressed: () => onUnguard(yes),
                  child: Text(yes ? l10n.dutyGuardAllow : l10n.dutyGuardRefuse),
                ),
            ],
          ),
        ),
      ],
    );
  }

  static Offset _center(BuildContext context) {
    final RenderBox box = context.findRenderObject()! as RenderBox;
    return box.localToGlobal(box.size.center(Offset.zero));
  }

  String _label(AppLocalizations l10n) {
    final String author = message.author.isEmpty ? peer : message.author;
    final Reply? reply = message.reply;
    final Marked caption = album.isEmpty
        ? markedCaption(message)
        : albumCaption(album);
    return <String>[
      if (!message.content.isService) message.out ? l10n.chatYou : author,
      if (message.more.rank.isNotEmpty) message.more.rank,
      if (message.more.origin case final Origin origin)
        originText(l10n, origin),
      if (reply != null) '${_replyTo(l10n, reply)}: ${_quoted(l10n, reply)}',
      if (album.isNotEmpty)
        l10n.contentAlbum(album.length)
      else ...<String>[
        if (message.content == Content.text)
          covered(message.text, message.more.marks)
        else if (message.more.poll case final Poll poll)
          pollText(l10n, poll)
        else
          messageText(l10n, message, peer: peer),
        if (message.file case final Media media) ...mediaTexts(l10n, media),
      ],
      if (!caption.isEmpty) covered(caption.text, caption.marks),
      if (message.more.reach case final MessageReach reach) ...<String>[
        if (reach.via.isNotEmpty) l10n.reachVia(reach.via),
        if (reach.card case final WebCard card) cardText(card),
        if (reach.spot case Spot(
          :final String title,
          :final String address,
        )) ...<String>[
          if (title.isNotEmpty) title,
          if (address.isNotEmpty) address,
        ],
        if (reach.contact case final ContactCard contact) ...<String>[
          contact.name,
          contact.phone,
        ],
        if (reach.comments case final Comments comments)
          commentsText(l10n, comments),
        if (reach.keys.isNotEmpty)
          l10n.reachKeys(
            reach.keys.fold(0, (int all, List<BotKey> row) => all + row.length),
          ),
      ],
      if (onceText(l10n, message) case final String once when once.isNotEmpty)
        once,
      if (moving case final FileMoving moving)
        message.id > 0
            ? l10n.fileSaving(progressText(l10n, moving))
            : l10n.fileSending(progressText(l10n, moving)),
      clockText(message.date),
      if (message.edited) l10n.messageEdited,
      if (message.more.pinned) l10n.chatPinned,
      for (final Reaction reaction in reactedOf(message, album).more.reactions)
        l10n.dutyReactionCount(
          reactionText(l10n, reaction.mark),
          reaction.count,
        ),
      if (message.out && !message.content.isService)
        deliveryText(l10n, _delivery, read: read),
    ].join(', ');
  }

  /// Альбом дійшов, коли дійшли всі.
  Delivery get _delivery => album.fold(
    message.delivery,
    (Delivery worst, AlbumPart part) =>
        part.message.delivery.index > worst.index
        ? part.message.delivery
        : worst,
  );

  static String _replyTo(AppLocalizations l10n, Reply reply) => l10n
      .messageReplyTo(reply.author.isEmpty ? l10n.chatSomeone : reply.author);

  static String _quoted(AppLocalizations l10n, Reply reply) =>
      switch (reply.content) {
        null => l10n.messageReplyMissing,
        // Із власним підписом назва вмісту зайва; одноразове лише називаємо (інваріант 15).
        Content.oneTime => l10n.contentOneTime,
        final Content content when reply.text.isEmpty => contentText(
          l10n,
          content,
          name: reply.author,
          detail: '',
        ),
        _ => reply.text,
      };

  /// Бульбашка на своєму боці, з аватаром у групі.
  Widget _placed(BuildContext context, AppLocalizations l10n, Look look) {
    final double near = look.metric(Metric.bubbleMarginNear);
    final double far = look.metric(Metric.bubbleMarginFar);
    final double avatar = look.metric(Metric.bubbleAvatar);
    final bool faced = inGroup && !message.out;
    // Аватар із проміжком; крайній лівий край у нього той самий, що у хвоста бульбашки.
    final double face = faced ? avatar + 7 : 0;
    return Stack(
      children: <Widget>[
        Padding(
          padding: message.out
              ? EdgeInsets.only(left: far, right: near)
              : EdgeInsets.only(left: near + face, right: far),
          child: Align(
            alignment: message.out
                ? Alignment.centerRight
                : Alignment.centerLeft,
            child: ConstrainedBox(
              constraints: BoxConstraints(
                maxWidth: look.metric(Metric.bubbleMaxWidth),
              ),
              child: BubbleSpot(child: _bubble(context, l10n, look)),
            ),
          ),
        ),
        if (faced && !joinedDown)
          Positioned(
            left: near,
            bottom: 0,
            child: ExcludeSemantics(
              child: Avatar(
                face: AvatarFace.chat(
                  message.authorId,
                  ChatKind.person,
                  message.author.isEmpty ? peer : message.author,
                  photo: message.authorPhoto,
                  old: true,
                ),
                size: avatar,
              ),
            ),
          ),
      ],
    );
  }

  Widget _bubble(BuildContext context, AppLocalizations l10n, Look look) {
    final Tone tone = Tone(out: message.out);
    final MessageScene scene = MessageScene(
      message: message,
      peer: peer,
      pictures: pictures,
      moving: moving,
      commands: commands,
      chat: chat,
      stickers: stickers,
      voices: voices,
      music: music,
      films: films,
      album: album,
      meta: _Meta(message: message, delivery: _delivery, read: read),
    );
    final BubbleContent content = contentOf(context, scene);
    final Widget? forwarded = forwardedOf(context, scene);
    final Widget? reactions = reactionsOf(context, scene);
    final double x = look.metric(Metric.bubblePaddingX);
    final double y = look.metric(Metric.bubblePaddingY);
    final bool named =
        inGroup && !message.out && !joinedUp && message.author.isNotEmpty;
    final Reply? reply = message.reply;
    final bool headed = named || reply != null || forwarded != null;
    // Лише картинка: поля їй ні до чого.
    final bool alone =
        content.edge && !headed && reactions == null && content.text.isEmpty;
    final Widget inside = DesignView(
      screen: DesignScreen.bubble,
      pieces: _BubblePieces(
        message: message,
        inGroup: inGroup,
        author: named
            ? _Author(
                id: message.authorId,
                name: message.author,
                rank: message.more.rank,
              )
            : null,
        forwarded: forwarded,
        reactions: reactions,
        quote: reply == null
            ? null
            : _Quote(
                title: reply.author.isEmpty ? l10n.chatSomeone : reply.author,
                text: _quoted(l10n, reply),
                tone: tone,
                onTap: onQuote,
              ),
        content: _Content(
          fills:
              _widens(content) &&
              (message.more.reach?.keys.isNotEmpty ?? false),
          markOf: (int at) =>
              album.isEmpty ? (message.id, at) : albumMark(album, at),
          pickable: Pickable.of(
            ChatLinks.of(context)?.chat,
            content.text,
            message,
            album,
          ),
          content: content,
          meta: scene.meta,
          overMeta: _Meta(
            message: message,
            delivery: _delivery,
            read: read,
            over: true,
          ),
          tone: tone,
          bleed: alone
              ? EdgeInsets.zero
              : EdgeInsets.fromLTRB(
                  x,
                  headed ? 0 : y,
                  x,
                  content.text.isEmpty && reactions == null ? y : 0,
                ),
        ),
      ),
    );
    if (content.bare && !headed) {
      return withKeys(context, message, widens: false, bubble: inside);
    }
    final Widget framed = _Frame(
      tone: tone,
      joinedUp: joinedUp,
      joinedDown: joinedDown,
      clip: content.edge,
      child: Padding(
        padding: alone
            ? EdgeInsets.zero
            : EdgeInsets.symmetric(horizontal: x, vertical: y),
        // Цитата — завширшки з бульбашку, а ширину бульбашки дає найдовше з усього.
        child: reply == null ? inside : IntrinsicWidth(child: inside),
      ),
    );
    return withKeys(context, message, widens: _widens(content), bubble: framed);
  }

  /// Чи ширшає бульбашка до своїх кнопок: у картинки й програвача ширина своя.
  static bool _widens(BubbleContent content) => content.block == null;
}

class _BubblePieces extends Pieces {
  const _BubblePieces({
    required this.message,
    required this.inGroup,
    required this.author,
    required this.forwarded,
    required this.quote,
    required this.content,
    required this.reactions,
  });

  final Message message;
  final bool inGroup;
  final Widget? author;
  final Widget? forwarded;
  final Widget? quote;
  final Widget content;
  final Widget? reactions;

  @override
  Tone get tone => Tone(out: message.out);

  @override
  bool flag(DesignFlag flag) => switch (flag) {
    DesignFlag.isOut => message.out,
    DesignFlag.isGroup => inGroup,
    _ => false,
  };

  @override
  Widget? part(BuildContext context, DesignNode part) => switch (part) {
    DesignNode.author => author,
    DesignNode.forwarded => forwarded,
    DesignNode.quote => quote,
    DesignNode.content => content,
    DesignNode.reactions => reactions,
    _ => null,
  };
}

/// Фон бульбашки: малі кути там, де поруч того самого автора, і хвіст в останньої.
class _Frame extends StatelessWidget {
  const _Frame({
    required this.tone,
    required this.joinedUp,
    required this.joinedDown,
    required this.clip,
    required this.child,
  });

  final Tone tone;
  final bool joinedUp;
  final bool joinedDown;

  /// Вміст сягає країв, тож кути обрізають і його.
  final bool clip;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final Radius big = Radius.circular(look.metric(Metric.bubbleRadius));
    final Radius small = Radius.circular(
      look.metric(Metric.bubbleRadiusJoined),
    );
    final bool tail = !joinedDown && look.flag(Metric.bubbleTail);
    final Radius up = joinedUp ? small : big;
    final Radius down = joinedDown ? small : (tail ? Radius.zero : big);
    final BorderRadius corners = tone.out
        ? BorderRadius.only(
            topLeft: big,
            topRight: up,
            bottomLeft: big,
            bottomRight: down,
          )
        : BorderRadius.only(
            topLeft: up,
            topRight: big,
            bottomLeft: down,
            bottomRight: big,
          );
    final Color back = look.color(ColorRole.bubbleBg, tone);
    return Stack(
      clipBehavior: Clip.none,
      // Ширину можуть дати кнопки під бульбашкою.
      fit: StackFit.passthrough,
      children: <Widget>[
        DecoratedBox(
          decoration: BoxDecoration(
            color: back,
            borderRadius: corners,
            boxShadow: <BoxShadow>[
              BoxShadow(
                color: look.color(ColorRole.bubbleShadow, tone),
                offset: const Offset(0, 1),
              ),
            ],
          ),
          child: clip ? ClipRRect(borderRadius: corners, child: child) : child,
        ),
        if (tail)
          Positioned(
            left: tone.out ? null : -_tail,
            right: tone.out ? -_tail : null,
            bottom: 0,
            child: Transform.flip(
              flipX: tone.out,
              child: AppIconView(AppIcon.bubbleTail, color: back),
            ),
          ),
      ],
    );
  }

  /// Ширина хвоста.
  static const double _tail = 6;
}

class _Author extends StatelessWidget {
  const _Author({required this.id, required this.name, required this.rank});

  final int id;
  final String name;

  /// Звання в групі; порожнє — немає (F73).
  final String rank;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final Widget author = Text(
      name,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: look.text(TextRole.author, peerRole(id)),
    );
    return ExcludeSemantics(
      child: rank.isEmpty
          ? author
          : Row(
              mainAxisSize: MainAxisSize.min,
              spacing: 8,
              children: <Widget>[
                Flexible(child: author),
                Flexible(
                  child: Text(
                    rank,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: look.text(
                      TextRole.messageDate,
                      ColorRole.bubbleDate,
                    ),
                  ),
                ),
              ],
            ),
    );
  }
}

/// На що відповідають: смужка, автор і рядок тексту.
class _Quote extends StatelessWidget {
  const _Quote({
    required this.title,
    required this.text,
    required this.tone,
    required this.onTap,
  });

  final String title;
  final String text;
  final Tone tone;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final Color line = look.color(ColorRole.bubbleQuoteLine, tone);
    return ExcludeSemantics(
      child: GestureDetector(
        onTap: onTap,
        child: ClipRRect(
          borderRadius: BorderRadius.circular(5),
          child: Container(
            width: double.infinity,
            padding: const EdgeInsets.fromLTRB(7, 3, 8, 3),
            decoration: BoxDecoration(
              color: line.withAlpha(26),
              border: Border(left: BorderSide(color: line, width: 3)),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(
                    TextRole.author,
                    ColorRole.bubbleService,
                    tone,
                  ),
                ),
                Text(
                  // Переноси зробили б із двох рядків цитати один.
                  text.replaceAll('\n', ' '),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(
                    TextRole.message,
                    ColorRole.bubbleText,
                    tone,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Блок медіа, текст і час.
class _Content extends StatelessWidget {
  const _Content({
    required this.markOf,
    required this.pickable,
    required this.content,
    required this.meta,
    required this.overMeta,
    required this.tone,
    required this.bleed,
    this.fills = false,
  });

  /// Бульбашка ширша за свій текст: час однаково стає в її правий кут.
  final bool fills;

  /// Чия це мітка й котра вона там: за цим ядро знає, куди вона веде.
  final (int, int) Function(int at) markOf;
  final Pickable? pickable;
  final BubbleContent content;
  final Widget meta;
  final Widget overMeta;
  final Tone tone;

  /// Поля бульбашки, через які картинка сягає краю.
  final EdgeInsets bleed;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final OpenChat? chat = ChatLinks.of(context)?.chat;
    Widget? block = content.block;
    if (block != null && content.edge) {
      if (content.text.isEmpty && !content.hasMeta) {
        block = Stack(
          children: <Widget>[
            block,
            Positioned(right: 4, bottom: 4, child: _pill(look, overMeta)),
          ],
        );
      }
      block = bleed == EdgeInsets.zero ? block : Bleed(by: bleed, child: block);
    }
    if (content.text.isEmpty) {
      return block == null
          ? _line(meta)
          : content.edge || content.hasMeta
          ? block
          : Column(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: <Widget>[block, _line(meta)],
            );
    }
    final TextStyle style = look.text(
      TextRole.message,
      ColorRole.bubbleText,
      tone,
    );
    final Widget words = MarkedText(
      text: content.text,
      tone: tone,
      pickable: pickable,
      follows: chat?.follows,
      onMark: chat == null
          ? null
          : (int at) {
              final (int id, int own) = markOf(at);
              final Mark mark = content.text.marks[at];
              chat.tapMark(
                id,
                own,
                mark.kind,
                markWords(content.text.text, mark),
              );
            },
      style: content.italic
          ? style.copyWith(fontStyle: FontStyle.italic)
          : style,
    );
    if (content.under case final Widget under) {
      return IntrinsicWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: 5,
          children: <Widget>[
            ExcludeSemantics(child: words),
            under,
            Align(alignment: Alignment.centerRight, child: _line(meta)),
          ],
        ),
      );
    }
    final Widget text = ExcludeSemantics(
      child: MetaText(body: words, meta: meta),
    );
    if (block == null) {
      return fills ? SizedBox(width: double.infinity, child: text) : text;
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      spacing: 6,
      children: <Widget>[
        block,
        // Підпис не ширший за картинку: інакше праворуч від неї лишалось би порожнє.
        if (content.width case final double width)
          ConstrainedBox(
            constraints: BoxConstraints(maxWidth: width - bleed.horizontal),
            child: text,
          )
        else
          text,
      ],
    );
  }

  static Widget _line(Widget meta) => ExcludeSemantics(child: meta);

  static Widget _pill(Look look, Widget meta) => ExcludeSemantics(
    child: DecoratedBox(
      decoration: BoxDecoration(
        color: look.color(ColorRole.mediaBg),
        borderRadius: BorderRadius.circular(11),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
        child: meta,
      ),
    ),
  );
}

/// «Змінено», час і стан.
class _Meta extends StatelessWidget {
  const _Meta({
    required this.message,
    required this.delivery,
    required this.read,
    this.over = false,
  });

  final Message message;
  final Delivery delivery;
  final bool read;

  /// Поверх картинки.
  final bool over;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Tone tone = Tone(out: message.out);
    final TextStyle style = look.text(
      TextRole.messageDate,
      over ? ColorRole.mediaFg : ColorRole.bubbleDate,
      tone,
    );
    return Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 4,
      children: <Widget>[
        if (delivery == Delivery.failed)
          Flexible(
            child: Text(
              l10n.messageFailed,
              style: over
                  ? style
                  : style.copyWith(
                      color: look.seen(
                        ColorRole.dangerFg,
                        on: ColorRole.bubbleBg,
                        or: ColorRole.bubbleDate,
                        tone: tone,
                      ),
                    ),
            ),
          ),
        if (message.more.pinned)
          AppIconView(
            AppIcon.bubblePin,
            color: look.color(
              over ? ColorRole.mediaFg : ColorRole.bubbleDate,
              tone,
            ),
          ),
        if (message.edited)
          Flexible(child: Text(l10n.messageEdited, style: style)),
        Text(clockText(message.date), style: style),
        if (message.out)
          DeliveryIcon(delivery: delivery, read: read, tone: tone, over: over),
      ],
    );
  }
}
