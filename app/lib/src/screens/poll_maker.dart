import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/duties.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';
import '../widgets/sheet_layer.dart';
import 'chat_texts.dart';

/// Нове опитування: питання, відповіді й чи видно, хто голосує.
class PollMaker extends StatefulWidget {
  const PollMaker({required this.chat, this.quiz, super.key});

  final OpenChat chat;

  /// Бот просить вікторину чи звичайне; `null` — вирішує людина.
  final bool? quiz;

  @override
  State<PollMaker> createState() => _PollMakerState();
}

class _PollMakerState extends State<PollMaker> {
  /// Межі сервера, у знаках (`api/poll`).
  static const int _questionMax = 255;
  static const int _answerMax = 100;
  static const int _solutionMax = 200;
  static const int _answersMin = 2;
  static const int _answersMax = 12;

  final TextEditingController _question = TextEditingController();
  final TextEditingController _solution = TextEditingController();
  final List<TextEditingController> _answers = <TextEditingController>[
    for (int i = 0; i < _answersMin; i++) TextEditingController(),
  ];

  /// У каналі голосують лише таємно.
  late bool _public = false;
  bool _multiple = false;
  late bool _quiz = widget.quiz ?? false;

  /// Правильна відповідь вікторини.
  int _correct = 0;

  /// Номер прохання, на яке ще не відповіли.
  int? _sent;

  /// Чому не вийшло. Набране лишається тут: удруге його ніхто не введе (AUDIT.md U121).
  ChatRefusal? _trouble;

  Duties get _duties => widget.chat.duties;

  @override
  void initState() {
    super.initState();
    _duties.addListener(_onAnswer);
  }

  void _onAnswer() {
    final PostAnswered? posted = _duties.posted;
    if (posted == null || posted.number != _sent) {
      return;
    }
    _sent = null;
    if (posted.reason case final ChatRefusal reason) {
      setState(() => _trouble = reason);
    } else {
      _duties.close();
    }
  }

  @override
  void dispose() {
    _duties.removeListener(_onAnswer);
    _question.dispose();
    _solution.dispose();
    for (final TextEditingController answer in _answers) {
      answer.dispose();
    }
    super.dispose();
  }

  bool get _isFull =>
      _question.text.trim().isNotEmpty &&
      _answers.every(
        (TextEditingController answer) => answer.text.trim().isNotEmpty,
      );

  void _changed() => setState(() => _trouble = null);

  void _remove(int index) {
    final TextEditingController gone = _answers.removeAt(index);
    if (_correct == index) {
      _correct = 0;
    } else if (_correct > index) {
      _correct--;
    }
    _changed();
    // Після кадру: доти поле ще тримається за нього.
    WidgetsBinding.instance.addPostFrameCallback((_) => gone.dispose());
  }

  void _send() {
    if (!_isFull || _sent != null) {
      return;
    }
    final OpenChat chat = widget.chat;
    final int? number = chat.duties.createPoll(
      NewPoll(
        chat: chat.chat,
        topic: chat.topic,
        question: _question.text.trim(),
        answers: <String>[
          for (final TextEditingController answer in _answers)
            answer.text.trim(),
        ],
        publicVotes: _public,
        // Правильна відповідь — одна.
        multiple: _multiple && !_quiz,
        correct: _quiz ? _correct : null,
        solution: _quiz ? _solution.text.trim() : '',
      ),
    );
    setState(() {
      _sent = number;
      _trouble = number == null ? ChatRefusal.tooLong : null;
    });
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        EntryField(
          controller: _question,
          label: l10n.dutyPollQuestion,
          maxLength: _questionMax,
          maxLines: 3,
          onChanged: _changed,
          onSubmitted: () {},
        ),
        for (final (int index, TextEditingController answer)
            in _answers.indexed)
          Row(
            key: ObjectKey(answer),
            spacing: 4,
            children: <Widget>[
              Expanded(
                child: EntryField(
                  controller: answer,
                  label: l10n.dutyPollAnswer(index + 1),
                  maxLength: _answerMax,
                  autofocus: false,
                  onChanged: _changed,
                  onSubmitted: _send,
                ),
              ),
              if (_answers.length > _answersMin)
                IconAction(
                  icon: AppIcon.close,
                  tip: l10n.dutyPollAnswerRemove(index + 1),
                  onPressed: () => _remove(index),
                ),
            ],
          ),
        if (_answers.length < _answersMax)
          TextButton(
            onPressed: () {
              _answers.add(TextEditingController());
              _changed();
            },
            child: Text(l10n.dutyPollAnswerAdd),
          ),
        if (widget.chat.kind != ChatKind.channel)
          SwitchListTile(
            title: Text(l10n.dutyPollPublic),
            subtitle: Text(l10n.dutyPollPublicHint),
            value: _public,
            onChanged: (bool on) => setState(() => _public = on),
          ),
        if (!_quiz)
          SwitchListTile(
            title: Text(l10n.dutyPollMultiple),
            value: _multiple,
            onChanged: (bool on) => setState(() => _multiple = on),
          ),
        SwitchListTile(
          title: Text(l10n.dutyQuiz),
          subtitle: Text(l10n.dutyQuizHint),
          value: _quiz,
          onChanged: widget.quiz == null
              ? (bool on) => setState(() => _quiz = on)
              : null,
        ),
        if (_quiz) ...<Widget>[
          SheetText(l10n.dutyQuizCorrect, quiet: true),
          RadioGroup<int>(
            groupValue: _correct,
            onChanged: (int? index) => setState(() => _correct = index!),
            child: Column(
              children: <Widget>[
                for (final (int index, TextEditingController answer)
                    in _answers.indexed)
                  RadioListTile<int>(
                    value: index,
                    title: Text(
                      answer.text.trim().isEmpty
                          ? l10n.dutyPollAnswer(index + 1)
                          : answer.text.trim(),
                    ),
                  ),
              ],
            ),
          ),
          EntryField(
            controller: _solution,
            label: l10n.dutyQuizSolution,
            maxLength: _solutionMax,
            maxLines: 3,
            autofocus: false,
            onChanged: _changed,
            onSubmitted: () {},
          ),
        ],
        if (_trouble case final ChatRefusal trouble)
          ErrorNote(refusalText(l10n, trouble)),
        FilledButton(
          onPressed: _isFull && _sent == null ? _send : null,
          child: Text(l10n.dutyPollCreate),
        ),
      ],
    );
  }
}
