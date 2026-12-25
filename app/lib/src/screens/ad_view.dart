import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/following.dart';
import '../chats/marks.dart';
import '../content/marked.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';
import '../widgets/whole_seen.dart';

/// Реклама Telegram (F300): показувати всю, з позначкою, рекламодавцем і скаргою, велять умови API
/// (п. 3.3). Дизайн міняє кольори, а не те, чи її видно.
String adLabel(AppLocalizations l10n, Ad ad) =>
    ad.recommended ? l10n.dutyAdRecommended : l10n.dutyAd;

String _spoken(AppLocalizations l10n, Ad ad) =>
    '${adLabel(l10n, ad)}: ${ad.title}. ${ad.text}';

/// Пункти меню реклами: хто рекламодавець і скарга.
List<Widget> adMenu(AppLocalizations l10n, Following following, Ad ad) =>
    <Widget>[
      if (ad.sponsor.isNotEmpty || ad.more.isNotEmpty)
        MenuEntry(
          icon: AppIcon.info,
          label: l10n.dutyAdSponsor,
          onPressed: () => following.tellAbout(ad),
        ),
      if (ad.canReport)
        MenuEntry(
          icon: AppIcon.report,
          label: l10n.dutyAdReport,
          onPressed: () => following.complain(ad),
        ),
    ];

/// Акцент реклами: свій колір або звичайний. Кольорів людей у словнику сім, як і в Telegram.
Color _accent(Look look, Ad ad) => look.color(
  ad.color >= 0 && ad.color < 7
      ? ColorRole.values[ColorRole.peer1.index + ad.color]
      : ColorRole.bubbleService,
);

/// Вміст реклами: позначка, назва, увесь текст, кнопка й меню.
class _AdBody extends StatelessWidget {
  const _AdBody({required this.ad, required this.following});

  final Ad ad;
  final Following following;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Color accent = _accent(look, ad);
    final TextStyle text = look.text(TextRole.message, ColorRole.bubbleText);
    final List<Widget> menu = adMenu(l10n, following, ad);
    void open() => following.openAd(ad);
    return Semantics(
      container: true,
      explicitChildNodes: true,
      label: _spoken(l10n, ad),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              spacing: 4,
              children: <Widget>[
                ExcludeSemantics(
                  child: Text(
                    adLabel(l10n, ad),
                    style: look.text(
                      TextRole.messageDate,
                      ColorRole.bubbleDate,
                    ),
                  ),
                ),
                ExcludeSemantics(
                  child: GestureDetector(
                    onTap: open,
                    child: Text(
                      ad.title,
                      style: look
                          .text(TextRole.author, ColorRole.bubbleService)
                          .copyWith(color: accent),
                    ),
                  ),
                ),
                if (ad.text.isNotEmpty)
                  ExcludeSemantics(
                    child: MarkedText(
                      text: Marked(ad.text, ad.marks),
                      tone: const Tone(),
                      style: text,
                      // Будь-яке посилання в рекламі — це вона сама: її адресу знає ядро.
                      onMark: (_) => open(),
                    ),
                  ),
                TextButton(
                  onPressed: open,
                  style: TextButton.styleFrom(foregroundColor: accent),
                  child: Text(ad.button.isEmpty ? l10n.dutyAdOpen : ad.button),
                ),
              ],
            ),
          ),
          if (menu.isNotEmpty)
            MenuAnchor(
              animated: Motion.of(context).chat,
              consumeOutsideTap: true,
              semanticLabel: l10n.dutyAdMenu,
              menuChildren: menu,
              builder: (_, MenuController menu, _) => IconAction(
                icon: AppIcon.more,
                tip: l10n.dutyAdMenu,
                onPressed: () => menu.isOpen ? menu.close() : menu.open(),
              ),
            ),
        ],
      ),
    );
  }
}

/// Реклама серед дописів каналу.
class AdPost extends StatelessWidget {
  const AdPost({required this.ad, required this.following, super.key});

  final Ad ad;
  final Following following;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Padding(
      padding: EdgeInsets.fromLTRB(
        look.metric(Metric.bubbleMarginNear),
        look.metric(Metric.bubbleGap),
        look.metric(Metric.bubbleMarginFar),
        0,
      ),
      child: Align(
        alignment: Alignment.centerLeft,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxWidth: look.metric(Metric.bubbleMaxWidth),
          ),
          child: WholeSeen(
            onSeen: () => following.seen(ad),
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: look.color(ColorRole.bubbleBg),
                borderRadius: BorderRadius.circular(
                  look.metric(Metric.bubbleRadius),
                ),
              ),
              child: Padding(
                padding: EdgeInsets.symmetric(
                  horizontal: look.metric(Metric.bubblePaddingX),
                  vertical: look.metric(Metric.bubblePaddingY),
                ),
                child: _AdBody(ad: ad, following: following),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Реклама панеллю над чатом із ботом.
Widget? adStrip(BuildContext context, OpenChat chat) {
  final List<Ad> ads = chat.duties.bar?.ads ?? const <Ad>[];
  if (ads.isEmpty) {
    return null;
  }
  final Look look = Look.of(context);
  return Material(
    key: ValueKey<int>(ads.first.ad),
    color: look.color(ColorRole.bubbleBg),
    child: ConstrainedBox(
      // Довгий текст у малому вікні прокручується, а не витісняє розмову.
      constraints: BoxConstraints(
        maxHeight: MediaQuery.sizeOf(context).height / 3,
      ),
      child: SingleChildScrollView(
        child: WholeSeen(
          onSeen: () => chat.following.seen(ads.first),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(17, 6, 4, 6),
            child: _AdBody(ad: ads.first, following: chat.following),
          ),
        ),
      ),
    ),
  );
}
