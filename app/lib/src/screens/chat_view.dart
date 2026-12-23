import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/attachment.dart';
import '../chats/chats.dart';
import '../content/file.dart';
import '../content/scene.dart';
import '../core/core_client.dart';
import '../design/design_view.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/chat_back.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/cancel_button.dart';
import '../widgets/countdown.dart';
import '../widgets/message_field.dart';
import '../widgets/screen_body.dart';
import 'attach_panel.dart';
import 'chat_slots.dart';
import 'chat_texts.dart';
import 'message_list.dart';
import 'quote_bar.dart';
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

  /// Довше за подвійне клацання.
  static const Duration _settleTime = Duration(milliseconds: 500);
  Timer? _settling;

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

  /// Живе в чаті: на те саме відповідає й голосове, а його пише не цей екран.
  Message? get _reply => _chat.reply;
  set _reply(Message? message) => _chat.reply = message;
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
    _settling?.cancel();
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
    final bool covered = _chat.isCovered;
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

  /// Фокус під час запису — у полі: інакше голосове з клавіатури надсилали б за три Tab. Але лише
  /// коли в полі нічого не робили: другий Enter після тексту — не згода надіслати голосове.
  bool get _enterSendsRecording =>
      _editing == null &&
      !_sendsFile &&
      _text.text.isEmpty &&
      !_chat.recorder.typed &&
      _chat.recorder.canSend;

  /// На місці «надіслати» ось-ось з'явиться мікрофон, а друге клацання вже летить.
  void _settle() {
    _settling?.cancel();
    _settling = Timer(_settleTime, () => setState(() => _settling = null));
  }

  void _send() {
    if (_enterSendsRecording) {
      _chat.sendRecording();
      return;
    }
    if (!_canSend) {
      return;
    }
    final Message? editing = _editing;
    if (editing != null) {
      if (_chat.edit(editing, _text.text)) {
        _settle();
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
    _settle();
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
    if (_text.text.isNotEmpty) {
      _chat.recorder.typed = true;
      if (_editing == null) {
        _chat.typed();
      }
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
    MessageAction action(
      AppIcon icon,
      String label,
      VoidCallback run, {
      bool danger = false,
    }) => (icon: icon, label: label, run: run, danger: danger);
    return <MessageAction>[
      if (file?.picture ?? false)
        action(AppIcon.image, l10n.photoOpen, media.open),
      if (file?.kind.isFilm ?? false)
        action(AppIcon.play, l10n.filmPlay, media.open),
      if (message.canOpen) action(AppIcon.image, l10n.onceOpen, media.open),
      if (sent && moving) action(AppIcon.remove, l10n.fileStop, media.stop),
      if (!moving && (file?.save ?? false))
        action(AppIcon.download, l10n.fileSave, media.save),
      if (message.delivery == Delivery.failed)
        action(
          AppIcon.restart,
          l10n.messageRetry,
          () => _chat.retry(message.id),
        ),
      if (sent && canWrite && !service)
        action(AppIcon.reply, l10n.messageReply, () => _replyTo(message)),
      if (quoted != 0)
        action(
          AppIcon.showInChat,
          l10n.messageGoToReply,
          () => _list.currentState?.goTo(quoted),
        ),
      if (!protected && !service && message.text.isNotEmpty)
        action(AppIcon.copy, l10n.messageCopy, () => _copy(message)),
      // Довше за межу поле обрізало б, а з ним — і саме повідомлення.
      if (sent &&
          canWrite &&
          message.canEdit &&
          message.text.length <= messageMax)
        action(AppIcon.edit, l10n.messageEdit, () => _edit(message)),
      for (final MessageActions more in messageActions)
        ...more(context, _chat, message),
      if (!sent || message.canRevoke || message.canDelete)
        action(
          AppIcon.delete,
          sent ? l10n.messageDelete : l10n.messageDiscard,
          () => setState(() => _deleting = message),
          danger: true,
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
    final Look look = Look.of(context);
    final String title = chatTitle(l10n, _chat.kind, _chat.title);
    return LayoutBuilder(
      builder: (BuildContext context, BoxConstraints box) => DesignView(
        screen: DesignScreen.chat,
        pieces: PartPieces(<DesignNode, WidgetBuilder>{
          // Тло — тут, а не в дереві: на нього зважає перевірка контрасту.
          DesignNode.chatHeader: (_) => Material(
            color: look.color(ColorRole.headerBg),
            child: SizedBox(
              height: look.grown(context, Metric.windowHeaderHeight),
              child: _header(l10n, look, title),
            ),
          ),
          DesignNode.strips: (BuildContext context) => Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              for (final ChatSlot strip in chatStrips) ?strip(context, _chat),
            ],
          ),
          DesignNode.messages: (_) => Stack(
            fit: StackFit.expand,
            children: <Widget>[
              const ChatBack(),
              MessageList(key: _list, chat: _chat, actions: _actions),
            ],
          ),
          // Мале вікно чи великий шрифт: низ прокручується, а не витісняє повідомлення.
          DesignNode.composer: (BuildContext context) => Material(
            color: look.color(ColorRole.composerBg),
            child: ConstrainedBox(
              constraints: BoxConstraints(maxHeight: box.maxHeight / 2),
              child: SingleChildScrollView(
                // Не влізло все — видно поле й те, що найближче до нього: запис.
                reverse: true,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: _bottom(context, l10n, look, title),
                ),
              ),
            ),
          ),
        }),
      ),
    );
  }

  Widget _header(AppLocalizations l10n, Look look, String title) {
    final SecretInfo? secret = _chat.secret;
    final bool isSecret = _chat.kind == ChatKind.secret;
    return Semantics(
      container: true,
      explicitChildNodes: true,
      child: DesignView(
        screen: DesignScreen.chatHeader,
        pieces: PartPieces(
          <DesignNode, WidgetBuilder>{
            if (widget.onBack != null)
              DesignNode.back: (_) => IconAction(
                icon: AppIcon.back,
                tip: l10n.actionBack,
                onPressed: widget.onBack,
              ),
            if (isSecret)
              DesignNode.secretBadge: (_) => Semantics(
                label: l10n.secretChat,
                child: AppIconView(
                  AppIcon.lock,
                  color: look.color(ColorRole.secretFg),
                  size: 16,
                ),
              ),
            // Чинний таймер — завжди на очах: від нього залежить, чи написане лишиться.
            if (secret != null &&
                secret.stage == SecretStage.open &&
                secret.timer > 0)
              DesignNode.status: (_) => Text(
                l10n.secretTimerNow(timerText(l10n, secret.timer)),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: look.text(TextRole.headerStatus, ColorRole.headerStatus),
              ),
            // У видаленого акаунта назви немає, і дзвонити нікому.
            if (_chat.kind == ChatKind.person && _chat.title.isNotEmpty)
              DesignNode.callButtons: (_) => ListenableBuilder(
                listenable: widget.calls,
                builder: (BuildContext context, Widget? _) =>
                    _callButtons(l10n),
              ),
            if (_menu(l10n) case final Widget menu)
              DesignNode.chatMenu: (_) => menu,
          },
          texts: <DesignField, String>{DesignField.title: title},
          flags: <DesignFlag>{
            if (isSecret) DesignFlag.isSecret,
            if (_chat.kind == ChatKind.group) DesignFlag.isGroup,
            if (_chat.kind == ChatKind.channel) DesignFlag.isChannel,
            if (widget.onBack != null) DesignFlag.isNarrow,
          },
          heading: DesignField.title,
        ),
      ),
    );
  }

  Widget _callButtons(AppLocalizations l10n) {
    VoidCallback? dial({required bool video}) => widget.calls.isFree
        ? () => widget.calls.dial(_chat.chat, title: _chat.title, video: video)
        : null;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        IconAction(
          icon: AppIcon.call,
          tip: l10n.callVoice,
          onPressed: dial(video: false),
        ),
        IconAction(
          icon: AppIcon.videoCall,
          tip: l10n.callVideo,
          onPressed: dial(video: true),
        ),
      ],
    );
  }

  /// Рідкісні дії — в одному меню: ряд кнопок у шапці витіснив би назву. `null` — дій немає.
  Widget? _menu(AppLocalizations l10n) {
    final List<Widget> items = <Widget>[
      if (_chat.secret?.hasPrint ?? false)
        MenuEntry(
          icon: AppIcon.lock,
          label: l10n.secretKey,
          onPressed: _chat.showKey,
        ),
      for (final (SecretQuestion question, AppIcon icon, String label)
          in <(SecretQuestion, AppIcon, String)>[
            (SecretQuestion.start, AppIcon.lock, l10n.secretStart),
            (SecretQuestion.timer, AppIcon.ttl, l10n.secretTimer),
            (SecretQuestion.close, AppIcon.delete, l10n.secretClose),
          ])
        if (_fits(question))
          MenuEntry(
            icon: icon,
            label: label,
            danger: question == SecretQuestion.close,
            onPressed: () => _ask(question),
          ),
    ];
    return items.isEmpty
        ? null
        : MenuAnchor(
            consumeOutsideTap: true,
            semanticLabel: l10n.chatActions,
            menuChildren: items,
            builder: (_, MenuController menu, _) => IconAction(
              icon: AppIcon.more,
              tip: l10n.chatActions,
              onPressed: () => menu.isOpen ? menu.close() : menu.open(),
            ),
          );
  }

  List<Widget> _bottom(
    BuildContext context,
    AppLocalizations l10n,
    Look look,
    String title,
  ) {
    final ChatRefused? refusal = _refusal;
    final Message? deleting = _deleting;
    final Message? editing = _editing;
    final Message? reply = _reply;
    final SecretInfo? secret = _chat.secret;
    final VoidCallback? onSoftEraseClosed = widget.onSoftEraseClosed;
    final TextStyle note = look.text(TextRole.body, ColorRole.windowSubFg);
    final List<Widget> panels = <Widget>[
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
        Text(l10n.secretStarting, textAlign: TextAlign.center, style: note),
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
          style: note,
        ),
      if (_chat.canWrite) ...<Widget>[
        if (_attachment.file case final FilePicked file when _sendsFile)
          AttachPanel(
            attachment: _attachment,
            file: file,
            kind: _chat.kind,
            tooLong: _captionTooLong,
            onChanged: _focusField,
          ),
      ],
      for (final ChatSlot panel in composerPanels) ?panel(context, _chat),
    ];
    return <Widget>[
      if (panels.isNotEmpty)
        Padding(
          padding: const EdgeInsets.fromLTRB(8, 8, 8, 4),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            spacing: 8,
            children: panels,
          ),
        ),
      if (_chat.canWrite) ...<Widget>[
        if (editing != null)
          QuoteBar(
            icon: AppIcon.composerEdit,
            title: l10n.composerEditing,
            text: _excerpt(l10n, editing),
            onClose: _stopEditing,
          ),
        if (reply != null)
          QuoteBar(
            icon: AppIcon.composerReply,
            title: l10n.messageReplyTo(_authorOf(l10n, reply, title)),
            text: _excerpt(l10n, reply),
            onClose: () => setState(() => _reply = null),
          ),
        _composer(l10n, title),
      ],
    ];
  }

  Widget _composer(AppLocalizations l10n, String title) => ConstrainedBox(
    // Інакше рядок над полем, зникаючи, забирав би його стан собі.
    key: const ValueKey<String>('composer'),
    constraints: BoxConstraints(
      minHeight: Look.of(context).metric(Metric.composerMinHeight),
    ),
    child: DesignView(
      screen: DesignScreen.composer,
      pieces: PartPieces(
        <DesignNode, WidgetBuilder>{
          DesignNode.messageField: (_) => MessageField(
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
          DesignNode.sendButton: (BuildContext context) =>
              (_editing == null &&
                      !_sendsFile &&
                      _text.text.isEmpty &&
                      _settling == null
                  ? composerIdle(context, _chat)
                  : null) ??
              IconAction(
                icon: _editing == null ? AppIcon.send : AppIcon.save,
                tip: _editing == null ? l10n.composerSend : l10n.composerSave,
                color: ColorRole.composerSend,
                size: const Size(44, 46),
                onPressed: _canSend ? _send : null,
              ),
        },
        flags: <DesignFlag>{
          if (_chat.kind == ChatKind.secret) DesignFlag.isSecret,
          if (_chat.kind == ChatKind.channel) DesignFlag.isChannel,
        },
        actions: <DesignAction, PieceAction>{
          // Файлів секретний чат ще не вміє (AUDIT.md D70): ядро відмовило б.
          if (_chat.kind != ChatKind.secret)
            DesignAction.attach: PieceAction(
              icon: AppIcon.attach,
              tip: l10n.attachPick,
              run:
                  _editing != null ||
                      _attachment.isAsking ||
                      _attachment.file != null
                  ? null
                  : _attachment.pick,
            ),
        },
      ),
    ),
  );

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
      IconAction(
        icon: AppIcon.close,
        tip: l10n.actionClose,
        onPressed: onClose,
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
