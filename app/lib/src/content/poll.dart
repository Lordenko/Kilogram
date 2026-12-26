import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/sparks.dart';
import '../screens/chat_texts.dart';
import 'forwarded.dart' show ChatLinks;
import 'plain.dart';
import 'scene.dart';

/// Опитування; без подробиць від ядра — лише назва вмісту.
BubbleContent pollContent(BuildContext context, MessageScene scene) =>
    switch (scene.message.more.poll) {
      null => namedContent(context, scene),
      final Poll poll => BubbleContent(
        block: PollView(
          key: ValueKey<(String, int)>(('poll', scene.message.id)),
          poll: poll,
          tone: scene.tone,
          onVote: switch (ChatLinks.of(context)) {
            final ChatLinks links when poll.canVote => (
              List<int> answers,
            ) => links.chat.duties.vote(scene.message.id, answers),
            _ => null,
          },
        ),
      ),
    };

/// Що це за опитування: чи видно, хто голосує, людина мусить знати до голосування.
String pollKind(AppLocalizations l10n, Poll poll) => <String>[
  switch (poll) {
    Poll(quiz: true, publicVotes: true) => l10n.dutyQuizPublic,
    Poll(quiz: true) => l10n.dutyQuiz,
    Poll(publicVotes: true) => l10n.dutyPollPublic,
    _ => l10n.dutyPollSecret,
  },
  if (poll.closed) l10n.dutyPollClosed,
  if (poll.subscribers) l10n.dutyPollSubscribers,
  if (poll.countries) l10n.dutyPollCountries,
  if (poll.closes != 0 && !poll.closed)
    l10n.dutyPollUntil('${dateText(poll.closes)} ${clockText(poll.closes)}'),
].join(' · ');

/// Скільки з усіх, у відсотках; `null` — ще не видно.
int? pollShare(Poll poll, PollAnswer answer) => switch (answer.voters) {
  final int voters when poll.total > 0 => (voters * 100 / poll.total).round(),
  final int _ => 0,
  null => null,
};

/// Опитування словами, для зчитувача екрана.
String pollText(AppLocalizations l10n, Poll poll) => <String>[
  '${l10n.contentPoll}: ${poll.question}',
  pollKind(l10n, poll),
  for (final PollAnswer answer in poll.answers)
    <String>[
      answer.text,
      if (pollShare(poll, answer) case final int share)
        l10n.dutyPollShare(share),
      if (answer.chosen) l10n.dutyPollMine,
      if (answer.correct) l10n.dutyPollCorrect,
    ].join(' '),
  l10n.dutyPollVotes(poll.total),
  if (poll.solution.isNotEmpty) poll.solution,
].join(', ');

class PollView extends StatefulWidget {
  const PollView({
    required this.poll,
    required this.tone,
    required this.onVote,
    super.key,
  });

  final Poll poll;
  final Tone tone;

  /// `null` — голосувати не можна.
  final ValueChanged<List<int>>? onVote;

  @override
  State<PollView> createState() => _PollViewState();
}

class _PollViewState extends State<PollView> {
  /// Вибране, поки голос не пішов: відповідей може бути кілька.
  final Set<int> _picked = <int>{};

  Poll get _poll => widget.poll;

  void _tap(int index) {
    if (!_poll.multiple) {
      widget.onVote!(<int>[index]);
      return;
    }
    setState(() {
      if (!_picked.remove(index)) {
        _picked.add(index);
      }
    });
  }

  @override
  void didUpdateWidget(PollView old) {
    super.didUpdateWidget(old);
    bool isRight(Poll poll) => poll.answers.any(
      (PollAnswer answer) => answer.chosen && answer.correct,
    );
    // Вгадала щойно: відповідь, яку вже бачили, вдруге не святкуємо.
    if (isRight(_poll) &&
        !old.poll.answers.any((PollAnswer answer) => answer.chosen)) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final RenderObject? box = mounted ? context.findRenderObject() : null;
        if (box is RenderBox) {
          Sparks.of(context)
              ?.celebrate(box.localToGlobal(box.size.center(Offset.zero)));
        }
      });
    }
    if (widget.onVote == null) {
      _picked.clear();
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final TextStyle small = look.text(
      TextRole.messageDate,
      ColorRole.bubbleDate,
      widget.tone,
    );
    final ValueChanged<List<int>>? onVote = widget.onVote;
    return ConstrainedBox(
      constraints: const BoxConstraints(minWidth: 220),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        spacing: 4,
        children: <Widget>[
          ExcludeSemantics(
            child: Text(
              _poll.question,
              style: look
                  .text(TextRole.message, ColorRole.bubbleText, widget.tone)
                  .copyWith(fontWeight: FontWeight.w600),
            ),
          ),
          ExcludeSemantics(child: Text(pollKind(l10n, _poll), style: small)),
          for (final (int index, PollAnswer answer) in _poll.answers.indexed)
            _Answer(
              poll: _poll,
              answer: answer,
              tone: widget.tone,
              picked: _picked.contains(index),
              onTap: onVote == null ? null : () => _tap(index),
            ),
          if (onVote != null && _poll.multiple)
            TextButton(
              onPressed: _picked.isEmpty
                  ? null
                  : () => onVote(_picked.toList()..sort()),
              child: Text(l10n.dutyPollVote),
            ),
          if (_poll.solution.isNotEmpty)
            ExcludeSemantics(
              child: Text(
                _poll.solution,
                style: look.text(
                  TextRole.message,
                  ColorRole.bubbleService,
                  widget.tone,
                ),
              ),
            ),
          ExcludeSemantics(
            child: Text(
              _poll.hidden && !_poll.closed
                  ? l10n.dutyPollHidden(_poll.total)
                  : l10n.dutyPollVotes(_poll.total),
              style: small,
            ),
          ),
        ],
      ),
    );
  }
}

/// Одна відповідь: доки не голосували — кружок чи галочка, потім — частка.
class _Answer extends StatelessWidget {
  const _Answer({
    required this.poll,
    required this.answer,
    required this.tone,
    required this.picked,
    required this.onTap,
  });

  final Poll poll;
  final PollAnswer answer;
  final Tone tone;
  final bool picked;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final int? share = pollShare(poll, answer);
    final Color accent = look.color(ColorRole.bubbleService, tone);
    final TextStyle text = look.text(
      TextRole.message,
      ColorRole.bubbleText,
      tone,
    );
    final Widget row = Padding(
      padding: const EdgeInsets.symmetric(vertical: 5),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        spacing: 8,
        children: <Widget>[
          SizedBox(
            width: 36,
            child: share != null
                ? Text(l10n.dutyPollShare(share), style: text)
                : Padding(
                    padding: const EdgeInsets.only(left: 2, top: 1),
                    child: Container(
                      width: 18,
                      height: 18,
                      alignment: Alignment.centerLeft,
                      decoration: BoxDecoration(
                        shape: poll.multiple
                            ? BoxShape.rectangle
                            : BoxShape.circle,
                        borderRadius: poll.multiple
                            ? BorderRadius.circular(4)
                            : null,
                        border: Border.all(
                          color: accent,
                          width: picked || answer.chosen ? 6 : 2,
                        ),
                      ),
                    ),
                  ),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              spacing: 3,
              children: <Widget>[
                Text(
                  <String>[
                    answer.text,
                    if (answer.chosen) l10n.dutyPollMine,
                    if (answer.correct) l10n.dutyPollCorrect,
                  ].join(' · '),
                  style: text,
                ),
                if (share != null)
                  FractionallySizedBox(
                    widthFactor: (share / 100).clamp(0.02, 1),
                    child: SizedBox(
                      height: 3,
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          color: accent,
                          borderRadius: BorderRadius.circular(2),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
    return Semantics(
      container: onTap != null,
      button: onTap != null && !poll.multiple,
      checked: onTap != null && poll.multiple ? picked : null,
      label: onTap == null ? null : answer.text,
      excludeSemantics: true,
      onTap: onTap,
      child: onTap == null
          ? row
          : InkWell(canRequestFocus: false, onTap: onTap, child: row),
    );
  }
}
