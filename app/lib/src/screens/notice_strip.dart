import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';

/// Одне сповіщення над списком чатів.
@immutable
class Notice {
  const Notice({
    required this.text,
    this.urgent = false,
    this.must = false,
    this.onClose,
    this.closeTip,
    this.actions = const <Widget>[],
  });

  final String text;

  /// Про безпеку: кольором небезпеки.
  final bool urgent;

  /// Видно завжди й цілим: новий вхід і слова самого Telegram.
  final bool must;

  /// `null` — закрити не можна: спершу треба відповісти.
  final VoidCallback? onClose;

  /// Що зробить хрестик; `null` — просто закриє.
  final String? closeTip;
  final List<Widget> actions;
}

/// Сповіщення над списком: найважливіше — одним-двома рядками, решта — за натиском. Списку вони не
/// витісняють, але й не ховаються: скільки їх іще, видно завжди (`ARCHITECTURE.md` §1.20).
class NoticeStrip extends StatefulWidget {
  const NoticeStrip({
    required this.notices,
    required this.maxHeight,
    super.key,
  });

  /// Від найважливішого.
  final List<Notice> notices;

  /// Скільки можна зайняти розгорнутим.
  final double maxHeight;

  @override
  State<NoticeStrip> createState() => _NoticeStripState();
}

class _NoticeStripState extends State<NoticeStrip> {
  bool _open = false;

  @override
  void didUpdateWidget(NoticeStrip old) {
    super.didUpdateWidget(old);
    if (widget.notices.isEmpty) {
      _open = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final List<Notice> notices = widget.notices;
    final List<Notice> short = <Notice>[
      for (final (int index, Notice notice) in notices.indexed)
        if (index == 0 || notice.must) notice,
    ];
    final int more = notices.length - short.length;
    final bool warns = notices.any(
      (Notice notice) => notice.urgent && !short.contains(notice),
    );
    return Material(
      // Саме на цьому тлі дизайн мусить довести, що небезпеку й текст видно (інваріант 14).
      color: look.color(ColorRole.windowBg),
      child: AnimatedSize(
        duration: Motion.of(context).chat ? Times.row : Duration.zero,
        curve: Curves.easeOutCubic,
        alignment: Alignment.topCenter,
        child: ConstrainedBox(
          constraints: BoxConstraints(maxHeight: widget.maxHeight),
          child: SingleChildScrollView(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                for (final Notice notice in _open ? notices : short)
                  _NoticeRow(notice: notice, whole: _open),
                if (more > 0 || _open)
                  TextButton(
                    onPressed: () => setState(() => _open = !_open),
                    style: _open || !warns
                        ? null
                        : TextButton.styleFrom(
                            foregroundColor: look.color(ColorRole.dangerFg),
                          ),
                    child: Text(
                      _open ? l10n.noticeCollapse : l10n.noticeMore(more),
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

class _NoticeRow extends StatefulWidget {
  const _NoticeRow({required this.notice, required this.whole});

  final Notice notice;

  /// Уся смуга розгорнута.
  final bool whole;

  @override
  State<_NoticeRow> createState() => _NoticeRowState();
}

class _NoticeRowState extends State<_NoticeRow> {
  /// Людина дочитує саме це.
  bool _whole = false;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Notice(
      :String text,
      :bool urgent,
      :VoidCallback? onClose,
      :String? closeTip,
      :List<Widget> actions,
    ) = widget.notice;
    final bool must = widget.notice.must;
    final bool whole = widget.whole || must || _whole;
    return Padding(
      padding: const EdgeInsets.only(left: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Semantics(
                  liveRegion: true,
                  hint: whole ? null : l10n.noticeExpand,
                  child: GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    excludeFromSemantics: whole,
                    onTap: must ? null : () => setState(() => _whole = !_whole),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(vertical: 6),
                      child: Text(
                        text,
                        maxLines: whole ? null : 2,
                        overflow: whole ? null : TextOverflow.ellipsis,
                        // Повний текст зчитувачу екрана дає й обрізаний рядок.
                        style: look.text(
                          TextRole.small,
                          urgent ? ColorRole.dangerFg : ColorRole.windowFg,
                        ),
                      ),
                    ),
                  ),
                ),
              ),
              if (onClose != null)
                IconAction(
                  icon: AppIcon.close,
                  tip: closeTip ?? l10n.actionClose,
                  size: const Size.square(32),
                  onPressed: onClose,
                ),
            ],
          ),
          if (actions.isNotEmpty)
            Wrap(alignment: WrapAlignment.end, spacing: 4, children: actions),
        ],
      ),
    );
  }
}
