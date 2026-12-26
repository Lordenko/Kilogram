import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/sparks.dart';
import 'emoji.dart';
import 'forwarded.dart' show ChatLinks;
import 'scene.dart';

/// Реакція словами: для зчитувача екрана.
String reactionText(AppLocalizations l10n, ReactionMark mark) => mark.paid
    ? l10n.dutyReactionStar
    : mark.emoji.isEmpty
    ? l10n.dutyReactionCustom
    : mark.emoji;

/// Самі позначки: емодзі чи картинка свого.
class ReactionFace extends StatelessWidget {
  const ReactionFace(this.mark, {required this.style, super.key});

  final ReactionMark mark;
  final TextStyle style;

  @override
  Widget build(BuildContext context) => mark.custom != 0
      ? EmojiFace(mark.custom, text: '', style: style)
      : mark.emoji.isEmpty
      ? AppIconView(
          mark.paid ? AppIcon.verifiedStar : AppIcon.reaction,
          color: style.color,
          size: 16,
        )
      : Text(mark.emoji, style: style);
}

/// На якому повідомленні стоять реакції: альбом на екрані один, а в сервера їх має лише котресь із
/// його повідомлень.
Message reactedOf(Message message, List<AlbumPart> album) => album
    .map((AlbumPart part) => part.message)
    .firstWhere(
      (Message part) => part.more.reactions.isNotEmpty,
      orElse: () => message,
    );

/// Реакції під вмістом: натиск ставить таку саму свою чи забирає її.
Widget? reactionRow(BuildContext context, MessageScene scene) {
  final Message message = reactedOf(scene.message, scene.album);
  final List<Reaction> reactions = message.more.reactions;
  if (reactions.isEmpty) {
    return null;
  }
  final ChatLinks? links = ChatLinks.of(context);
  final Look look = Look.of(context);
  return ExcludeSemantics(
    child: Padding(
      padding: const EdgeInsets.only(top: 4),
      child: Wrap(
        spacing: 4,
        runSpacing: 4,
        children: <Widget>[
          for (final Reaction reaction in reactions)
            _Chip(
              key: ValueKey<ReactionMark>(reaction.mark),
              message: message.id,
              reaction: reaction,
              look: look,
              tone: scene.tone,
              // Зіркою не відповідаємо: це гроші.
              onTap: links == null || reaction.mark.paid
                  ? null
                  : () => links.chat.duties.react(
                      message.id,
                      reaction.mark,
                      on: !reaction.mine,
                    ),
            ),
        ],
      ),
    ),
  );
}

class _Chip extends StatefulWidget {
  const _Chip({
    required this.message,
    required this.reaction,
    required this.look,
    required this.tone,
    required this.onTap,
    super.key,
  });

  /// На якому повідомленні.
  final int message;
  final Reaction reaction;
  final Look look;
  final Tone tone;
  final VoidCallback? onTap;

  @override
  State<_Chip> createState() => _ChipState();
}

class _ChipState extends State<_Chip> {
  @override
  void initState() {
    super.initState();
    // Щойно з'явилась; давня своя теж тут, але її ніхто не пускав.
    if (widget.reaction.mine) {
      _land(launched: true);
    }
  }

  @override
  void didUpdateWidget(_Chip old) {
    super.didUpdateWidget(old);
    if (widget.reaction.mine &&
        !old.reaction.mine &&
        widget.message == old.message) {
      _land(launched: false);
    }
  }

  /// Після кадру: доти свого місця ще немає.
  void _land({required bool launched}) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final RenderObject? box = mounted ? context.findRenderObject() : null;
      if (box is RenderBox) {
        Sparks.of(context)?.land(
          widget.message,
          widget.reaction.mark.emoji,
          box.localToGlobal(Offset(16, box.size.height / 2)),
          launched: launched,
        );
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final _Chip(:Reaction reaction, :Look look, :Tone tone, :onTap) = widget;
    final bool mine = reaction.mine;
    final TextStyle style = look.text(
      TextRole.messageDate,
      mine ? ColorRole.bubbleReactionMineFg : ColorRole.bubbleReactionFg,
      tone,
    );
    return Material(
      color: look.color(
        mine ? ColorRole.bubbleReactionMineBg : ColorRole.bubbleReactionBg,
        tone,
      ),
      borderRadius: BorderRadius.circular(13),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        // Клавіатура робить це з меню повідомлення.
        canRequestFocus: false,
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 4),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            spacing: 5,
            children: <Widget>[
              ReactionFace(reaction.mark, style: style),
              Text(reaction.count.toString(), style: style),
            ],
          ),
        ),
      ),
    );
  }
}
