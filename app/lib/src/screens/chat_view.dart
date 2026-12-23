import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/attachment.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/cancel_button.dart';
import '../widgets/countdown.dart';
import '../widgets/message_field.dart';
import '../widgets/screen_body.dart';
import 'attach_panel.dart';
import 'chat_texts.dart';
import 'message_list.dart';
import 'message_media.dart';
import 'secret_panels.dart';

/// Відкритий чат: шапка, повідомлення, поле.
class ChatView extends StatefulWidget {
  const ChatView({
    required this.chat,
    required this.calls,
    required this.onActive,
    this.onBack,
    this.onSoftEraseClosed,
    super.key,
  });

  final OpenChat chat;
  final CallShow calls;

  /// Людина набирає: клавіш, з'їдених методом вводу, більше ніхто не побачить (AUDIT.md D45).
  final VoidCallback onActive;

  /// `null` — поруч видно список, вертатись нема куди.
  final VoidCallback? onBack;

  /// Людина прочитала, що стерте тут можна відновити; `null` — казати нема чого.
  final VoidCallback? onSoftEraseClosed;

  @override
  State<ChatView> createState() => _ChatViewState();
}

class _ChatViewState extends State<ChatView> {
  final MessageController _text = MessageController();
  final FocusNode _field = FocusNode();
  final GlobalKey<MessageListState> _list = GlobalKey<MessageListState>();
  final Countdown _flood = Countdown();
  ChatRefused? _refusal;

  Message? _reply;
  Message? _editing;

  /// Набране до того, як узялись редагувати.
  String _draft = '';

  /// Чекає на другу згоду.
  Message? _deleting;

  /// Що зараз питаємо про секретний чат.
  SecretQuestion? _question;

  /// Підпис і відповідь, з якими пішов вибраний файл.
  String _sentText = '';
  Message? _sentReply;

  /// Поверх чату розгорнуто фото.
  bool _covered = false;
  bool _hadFile = false;

  OpenChat get _chat => widget.chat;
  Attachment get _attachment => _chat.attachment;

  @override
  void initState() {
    super.initState();
    _chat
      ..addListener(_onChange)
      ..onSent = _onSent;
    _chat.once.addListener(_onCover);
    _attachment.addListener(_onAttachment);
    _text.addListener(_rebuild);
    _flood.addListener(_rebuild);
    _field.requestFocus();
  }

  @override
  void dispose() {
    _chat
      ..removeListener(_onChange)
      ..onSent = null;
    _chat.once.removeListener(_onCover);
    _attachment.removeListener(_onAttachment);
    _text.dispose();
    _field.dispose();
    _flood.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  void _onChange() {
    final ChatRefused? refusal = _chat.refusal;
    if (!identical(refusal, _refusal)) {
      _refusal = refusal;
      _flood.start(refusal?.wait ?? Duration.zero);
      _restoreEdit(refusal?.edit ?? 0);
    }
    _onCover();
    if (!_fits(_question)) {
      // Співрозмовник прийняв чи закрив чат, поки людина думала: питання вже не про те.
      _question = null;
    }
    setState(() {});
  }

  /// Чи має [question] сенс на теперішньому кроці.
  bool _fits(SecretQuestion? question) {
    final SecretStage? stage = _chat.secret?.stage;
    return switch (question) {
      null => true,
      SecretQuestion.start =>
        _chat.kind == ChatKind.person && _chat.canWrite && !_chat.starting,
      SecretQuestion.timer => stage == SecretStage.open,
      SecretQuestion.close =>
        stage == SecretStage.waiting ||
            stage == SecretStage.joining ||
            stage == SecretStage.open,
      SecretQuestion.forget => stage == SecretStage.closed,
    };
  }

  void _ask(SecretQuestion question) => setState(() => _question = question);

  /// Питання закрито; [answer] — що просити в ядра, `null` — передумали.
  void _answered([VoidCallback? answer]) {
    setState(() => _question = null);
    answer?.call();
    _focusField();
  }

  /// Шар над чатом забирав фокус: набирати далі можна одразу, як він зник.
  void _onCover() {
    final bool covered =
        _chat.viewed != null || _chat.once.isOpen || _chat.showsKey;
    if (_covered && !covered) {
      _focusField();
    }
    _covered = covered;
  }

  void _onAttachment() {
    final bool has = _attachment.file != null;
    if (has && !_hadFile) {
      _focusField();
    }
    _hadFile = has;
    setState(() {});
  }

  /// Є що надіслати з підписом. Поки редагують старе, файл чекає.
  bool get _sendsFile => _editing == null && _attachment.file != null;

  bool get _captionTooLong => _text.text.length > captionMax;

  bool get _canSend => _sendsFile
      ? _attachment.isReady && !_captionTooLong
      : _text.text.trim().isNotEmpty;

  void _send() {
    if (!_canSend) {
      return;
    }
    final Message? editing = _editing;
    if (editing != null) {
      if (_chat.edit(editing, _text.text)) {
        _stopEditing();
      } else {
        _tooLong();
      }
      return;
    }
    if (_sendsFile) {
      _sentText = _text.text;
      _sentReply = _reply;
      if (!_chat.sendAttachment(_sentText, reply: _reply?.id ?? 0)) {
        _tooLong();
      }
      return;
    }
    if (!_chat.send(_text.text, reply: _reply?.id ?? 0)) {
      _tooLong();
      return;
    }
    _text.text = '';
    setState(() => _reply = null);
    if (_chat.window.end) {
      _list.currentState?.toEnd();
    }
    _focusField();
  }

  /// Файл став повідомленням — і підпис із ним. Не став — набране лишається (AUDIT.md U15), як і
  /// те, що набрали вже потім.
  void _onSent(FileTrouble? trouble) {
    if (trouble != null) {
      return;
    }
    if (_editing != null) {
      if (_draft == _sentText) {
        _draft = '';
      }
    } else if (_text.text == _sentText) {
      _text.text = '';
    }
    setState(() {
      if (identical(_reply, _sentReply)) {
        _reply = null;
      }
    });
    if (_chat.window.end) {
      _list.currentState?.toEnd();
    }
    _focusField();
  }

  void _tooLong() => _chat.apply(ChatRefused(_chat.chat, ChatRefusal.tooLong));

  /// Після кадру: поле ще може будуватись наново.
  void _focusField() => WidgetsBinding.instance.addPostFrameCallback((_) {
    if (mounted) {
      _field.requestFocus();
    }
  });

  void _replyTo(Message message) {
    if (_editing != null) {
      _stopEditing();
    }
    setState(() => _reply = message);
    _focusField();
  }

  void _edit(Message message) {
    if (_editing == null) {
      _draft = _text.text;
    }
    // Зміна, якої не прийнято: набране цінніше за те, що було.
    _text.text = _chat.takeEdit(message.id)?.$2 ?? message.text;
    setState(() {
      _editing = message;
      _reply = null;
    });
    _focusField();
  }

  /// Вертає в поле зміну повідомлення [id], якої не прийнято. Поле вже зайняте — вона дочекається,
  /// доки людина візьметься за те саме повідомлення знову.
  void _restoreEdit(int id) {
    if (id == 0 || _editing != null || _reply != null || _text.text != '') {
      return;
    }
    if (_chat.takeEdit(id) case (final Message message, final String text)) {
      _text.text = text;
      _editing = message;
    }
  }

  void _stopEditing() {
    _text.text = _draft;
    _draft = '';
    setState(() => _editing = null);
    _focusField();
  }

  void _onText() {
    widget.onActive();
    if (_editing == null && _text.text.isNotEmpty) {
      _chat.typed();
    }
  }

  void _copy(Message message) =>
      unawaited(Clipboard.setData(ClipboardData(text: message.text)));

  /// Що можна зробити з повідомленням.
  List<MessageAction> _actions(Message message) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final bool sent = message.id > 0;
    final bool service = message.content.isService;
    final bool canWrite = _chat.canWrite;
    final bool protected =
        message.protected ||
        // Без шапки не знаємо, чи можна звідси копіювати.
        (_chat.info?.protected ?? true) ||
        message.content == Content.oneTime;
    final int quoted = message.reply?.id ?? 0;
    final Media? file = message.file;
    final bool moving = _chat.movingOf(message.id) != null;
    final MediaCommands media = _chat.commandsFor(message);
    return <MessageAction>[
      if (file?.picture ?? false) (label: l10n.photoOpen, run: media.open),
      if (message.canOpen) (label: l10n.onceOpen, run: media.open),
      if (sent && moving) (label: l10n.fileStop, run: media.stop),
      if (!moving && (file?.save ?? false))
        (label: l10n.fileSave, run: media.save),
      if (message.delivery == Delivery.failed)
        (label: l10n.messageRetry, run: () => _chat.retry(message.id)),
      if (sent && canWrite && !service)
        (label: l10n.messageReply, run: () => _replyTo(message)),
      if (quoted != 0)
        (
          label: l10n.messageGoToReply,
          run: () => _list.currentState?.goTo(quoted),
        ),
      if (!protected && !service && message.text.isNotEmpty)
        (label: l10n.messageCopy, run: () => _copy(message)),
      // Довше за межу поле обрізало б, а з ним — і саме повідомлення.
      if (sent &&
          canWrite &&
          message.canEdit &&
          message.text.length <= messageMax)
        (label: l10n.messageEdit, run: () => _edit(message)),
      if (!sent || message.canRevoke || message.canDelete)
        (
          label: sent ? l10n.messageDelete : l10n.messageDiscard,
          run: () => setState(() => _deleting = message),
        ),
    ];
  }

  void _delete(Message message, {required bool forAll}) {
    _chat.delete(message.id, forAll: forAll);
    setState(() => _deleting = null);
    if (_editing?.id == message.id) {
      _stopEditing();
    }
    if (_reply?.id == message.id) {
      setState(() => _reply = null);
    }
    _focusField();
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final String title = chatTitle(l10n, _chat.kind, _chat.title);
    return LayoutBuilder(
      builder: (BuildContext context, BoxConstraints box) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Padding(
            padding: const EdgeInsets.all(8),
            child: Row(
              spacing: 8,
              children: <Widget>[
                if (widget.onBack != null)
                  IconButton(
                    onPressed: widget.onBack,
                    tooltip: l10n.actionBack,
                    icon: const Icon(Icons.arrow_back),
                  ),
                if (_chat.kind == ChatKind.secret)
                  Icon(
                    Icons.lock,
                    size: 20,
                    color: Theme.of(context).colorScheme.primary,
                    semanticLabel: l10n.secretChat,
                  ),
                Expanded(child: _heading(l10n, title)),
                // У видаленого акаунта назви немає, і дзвонити нікому.
                if (_chat.kind == ChatKind.person && _chat.title.isNotEmpty)
                  ListenableBuilder(
                    listenable: widget.calls,
                    builder: (BuildContext context, Widget? _) =>
                        _callButtons(l10n),
                  ),
                ?_menu(l10n),
              ],
            ),
          ),
          const Divider(height: 1),
          Expanded(
            child: MessageList(key: _list, chat: _chat, actions: _actions),
          ),
          const Divider(height: 1),
          // Мале вікно чи великий шрифт: низ прокручується, а не витісняє повідомлення.
          ConstrainedBox(
            constraints: BoxConstraints(maxHeight: box.maxHeight / 2),
            child: SingleChildScrollView(
              padding: const EdgeInsets.all(8),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                spacing: 8,
                children: _bottom(l10n, title),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _heading(AppLocalizations l10n, String title) {
    final TextTheme text = Theme.of(context).textTheme;
    final SecretInfo? secret = _chat.secret;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Semantics(
          header: true,
          child: Text(
            title,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: text.titleMedium,
          ),
        ),
        // Чинний таймер — завжди на очах: від нього залежить, чи написане лишиться.
        if (secret != null &&
            secret.stage == SecretStage.open &&
            secret.timer > 0)
          Text(
            l10n.secretTimerNow(timerText(l10n, secret.timer)),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: text.bodySmall,
          ),
      ],
    );
  }

  Widget _callButtons(AppLocalizations l10n) {
    VoidCallback? dial({required bool video}) => widget.calls.isFree
        ? () => widget.calls.dial(_chat.chat, title: _chat.title, video: video)
        : null;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        IconButton(
          onPressed: dial(video: false),
          tooltip: l10n.callVoice,
          icon: const Icon(Icons.call_outlined),
        ),
        IconButton(
          onPressed: dial(video: true),
          tooltip: l10n.callVideo,
          icon: const Icon(Icons.videocam_outlined),
        ),
      ],
    );
  }

  /// Рідкісні дії — в одному меню: ряд кнопок у шапці витіснив би назву. `null` — дій немає.
  Widget? _menu(AppLocalizations l10n) {
    final List<Widget> items = <Widget>[
      for (final (SecretQuestion question, String label)
          in <(SecretQuestion, String)>[
            (SecretQuestion.start, l10n.secretStart),
            (SecretQuestion.timer, l10n.secretTimer),
            (SecretQuestion.close, l10n.secretClose),
          ])
        if (_fits(question))
          MenuItemButton(onPressed: () => _ask(question), child: Text(label)),
    ];
    if (_chat.secret?.hasPrint ?? false) {
      items.insert(
        0,
        MenuItemButton(onPressed: _chat.showKey, child: Text(l10n.secretKey)),
      );
    }
    return items.isEmpty
        ? null
        : MenuAnchor(
            consumeOutsideTap: true,
            semanticLabel: l10n.chatActions,
            menuChildren: items,
            builder: (_, MenuController menu, _) => IconButton(
              onPressed: () => menu.isOpen ? menu.close() : menu.open(),
              tooltip: l10n.chatActions,
              icon: const Icon(Icons.more_vert),
            ),
          );
  }

  List<Widget> _bottom(AppLocalizations l10n, String title) {
    final ChatRefused? refusal = _refusal;
    final Message? deleting = _deleting;
    final Message? editing = _editing;
    final Message? reply = _reply;
    final SecretInfo? secret = _chat.secret;
    final VoidCallback? onSoftEraseClosed = widget.onSoftEraseClosed;
    return <Widget>[
      if (refusal != null)
        _bar(
          l10n,
          onClose: _chat.forgetRefusal,
          child: ErrorNote(
            refusal.reason == ChatRefusal.tooMany && !_flood.isOver
                ? l10n.chatFailedTooManyWait(_flood.clock)
                : refusalText(l10n, refusal.reason),
          ),
        ),
      if (FileNotice.of(_chat) case final FileNotice notice)
        _bar(l10n, onClose: _chat.forgetRefusal, child: notice),
      if (secret != null && onSoftEraseClosed != null)
        _bar(
          l10n,
          onClose: onSoftEraseClosed,
          child: ErrorNote(l10n.warningSoftErase),
        ),
      if (deleting != null) ..._confirm(l10n, deleting),
      if (_chat.starting) ...<Widget>[
        Text(l10n.secretStarting, textAlign: TextAlign.center),
        const LinearProgressIndicator(),
      ],
      if (_question case final SecretQuestion question)
        SecretPanel(
          // Нове питання — без галочок попереднього.
          key: ValueKey<SecretQuestion>(question),
          question: question,
          chat: _chat,
          name: title,
          onDone: _answered,
        ),
      if (secret != null && secret.stage != SecretStage.open)
        SecretBand(
          chat: _chat,
          stage: secret.stage,
          name: title,
          onForget: _question == null
              ? () => _ask(SecretQuestion.forget)
              : null,
        )
      else if (_chat.info != null && !_chat.canWrite)
        Text(
          _chat.kind == ChatKind.channel
              ? l10n.chatReadOnlyChannel
              : l10n.chatReadOnly,
          textAlign: TextAlign.center,
        ),
      if (_chat.canWrite) ...<Widget>[
        if (editing != null)
          _bar(l10n, onClose: _stopEditing, child: Text(l10n.composerEditing)),
        if (reply != null)
          _bar(
            l10n,
            onClose: () => setState(() => _reply = null),
            child: Text(
              <String>[
                l10n.messageReplyTo(_authorOf(l10n, reply, title)),
                _excerpt(l10n, reply),
              ].join('\n'),
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
            ),
          ),
        if (_attachment.file case final FilePicked file when _sendsFile)
          AttachPanel(
            attachment: _attachment,
            file: file,
            kind: _chat.kind,
            tooLong: _captionTooLong,
            onChanged: _focusField,
          ),
        Row(
          // Інакше рядок над полем, зникаючи, забирав би його стан собі.
          key: const ValueKey<String>('composer'),
          crossAxisAlignment: CrossAxisAlignment.end,
          spacing: 8,
          children: <Widget>[
            // Файлів секретний чат ще не вміє (AUDIT.md D70): ядро відмовило б.
            if (_chat.kind != ChatKind.secret)
              IconButton(
                onPressed:
                    editing != null ||
                        _attachment.isAsking ||
                        _attachment.file != null
                    ? null
                    : _attachment.pick,
                tooltip: l10n.attachPick,
                icon: const Icon(Icons.attach_file),
              ),
            Expanded(
              child: MessageField(
                controller: _text,
                focusNode: _field,
                label: switch (_chat.kind) {
                  ChatKind.group => l10n.composerToGroup(title),
                  ChatKind.channel => l10n.composerToChannel(title),
                  ChatKind.secret => l10n.composerToSecret(title),
                  _ => l10n.composerTo(title),
                },
                maxLength: messageMax,
                onChanged: _onText,
                onSubmitted: _send,
              ),
            ),
            IconButton.filled(
              onPressed: _canSend ? _send : null,
              tooltip: editing == null ? l10n.composerSend : l10n.composerSave,
              icon: Icon(editing == null ? Icons.send : Icons.check),
            ),
          ],
        ),
      ],
    ];
  }

  static String _authorOf(AppLocalizations l10n, Message of, String title) =>
      of.out
      ? l10n.chatYou
      : of.author.isEmpty
      ? title
      : of.author;

  static String _excerpt(AppLocalizations l10n, Message of) {
    final String text = of.text.isEmpty ? of.detail : of.text;
    return contentText(l10n, of.content, name: of.author, detail: text);
  }

  Widget _bar(
    AppLocalizations l10n, {
    required VoidCallback onClose,
    required Widget child,
  }) => Row(
    children: <Widget>[
      Expanded(child: child),
      IconButton(
        onPressed: onClose,
        tooltip: l10n.actionClose,
        icon: const Icon(Icons.close),
      ),
    ],
  );

  /// Друга згода — на екрані, а не діалогом: він лишився б поверх екрана, який змінило ядро.
  List<Widget> _confirm(AppLocalizations l10n, Message message) {
    final bool sent = message.id > 0;
    return <Widget>[
      ErrorNote(sent ? l10n.messageDeleteConfirm : l10n.messageDiscardConfirm),
      Wrap(
        alignment: WrapAlignment.center,
        spacing: 8,
        runSpacing: 8,
        children: <Widget>[
          CancelButton(
            label: l10n.actionCancel,
            onPressed: () {
              setState(() => _deleting = null);
              _focusField();
            },
          ),
          if (!sent)
            FilledButton(
              onPressed: () => _delete(message, forAll: false),
              child: Text(l10n.messageDiscard),
            ),
          if (sent && message.canDelete)
            FilledButton(
              onPressed: () => _delete(message, forAll: false),
              child: Text(l10n.messageDeleteForMe),
            ),
          if (sent && message.canRevoke)
            FilledButton(
              onPressed: () => _delete(message, forAll: true),
              child: Text(l10n.messageDeleteForAll),
            ),
        ],
      ),
    ];
  }
}
