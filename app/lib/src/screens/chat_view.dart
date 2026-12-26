import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/attachment.dart';
import '../chats/chats.dart';
import '../chats/duties.dart';
import '../chats/forwarding.dart';
import '../chats/marks.dart';
import '../content/file.dart';
import '../content/forwarded.dart';
import '../content/scene.dart';
import '../core/core_client.dart';
import '../design/design_view.dart';
import '../design/dressed.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/avatar.dart';
import '../design/parts/chat_back.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../design/parts/trust_badge.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';
import '../widgets/cancel_button.dart';
import '../widgets/countdown.dart';
import '../widgets/message_field.dart';
import '../widgets/screen_body.dart';
import 'ask_panel.dart';
import 'attach_panel.dart';
import 'chat_slots.dart';
import 'chat_status.dart';
import 'chat_texts.dart';
import 'forward_bar.dart';
import 'message_list.dart';
import 'pinned_strip.dart' show excerptOf;
import 'quote_bar.dart';
import 'secret_panels.dart';
import 'send_menu.dart';

/// Відкритий чат: шапка, повідомлення, поле.
class ChatView extends StatefulWidget {
  const ChatView({
    required this.chats,
    required this.chat,
    required this.calls,
    required this.onActive,
    this.onBack,
    this.onSoftEraseClosed,
    super.key,
  });

  final Chats chats;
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
  Marked _draft = Marked.empty;

  /// Що питаємо про сам чат чи повідомлення.
  _Ask? _asking;

  /// Що прибрати з пересланого.
  ForwardLook _forwardLook = ForwardLook.whole;

  /// Чекає на другу згоду.
  Message? _deleting;

  /// Що зараз питаємо про секретний чат.
  SecretQuestion? _question;

  /// Підпис і відповідь, з якими пішов вибраний файл.
  String _sentText = '';
  Message? _sentReply;

  /// Файли відкладено: у розмові їх не буде, і показувати там нема чого.
  bool _sentLater = false;

  /// Поверх чату розгорнуто фото.
  bool _covered = false;
  bool _hadFile = false;

  OpenChat get _chat => widget.chat;

  /// Живе в чаті: на те саме відповідає й голосове, а його пише не цей екран.
  Message? get _reply => _chat.reply;
  set _reply(Message? message) => _chat.reply = message;
  int get _draftReply => _chat.draftReply;
  set _draftReply(int id) => _chat.draftReply = id;
  Attachment get _attachment => _chat.attachment;

  @override
  void initState() {
    super.initState();
    _chat
      ..addListener(_onChange)
      ..onSent = _onSent
      ..onDraft = _onDraft
      ..onEmoji = _insertEmoji
      ..onPost = _post
      ..onDelay = _delay;
    widget.chats.typists.addListener(_onStatus);
    widget.chats.people.addListener(_onStatus);
    _chat.once.addListener(_onCover);
    _attachment.addListener(_onAttachment);
    _text.addListener(_rebuild);
    _flood.addListener(_rebuild);
    _hadFile = _attachment.file != null;
    _records = _chat.recorder.isOpen;
    _veiled = _attachment.once != null;
    if (_chat.typedDraft case final Draft draft) {
      _onDraft(draft);
    }
    _field.requestFocus();
  }

  @override
  void dispose() {
    _settling?.cancel();
    _chat
      ..removeListener(_onChange)
      ..onSent = null
      ..onDraft = null
      ..onEmoji = null
      ..onPost = null
      ..onDelay = null;
    widget.chats.typists.removeListener(_onStatus);
    widget.chats.people.removeListener(_onStatus);
    _chat.once.removeListener(_onCover);
    _attachment.removeListener(_onAttachment);
    _text.dispose();
    _field.dispose();
    _flood.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  /// Чи є що сказати під назвою: сам рядок оновлюється без решти чату.
  bool _hasStatus = false;

  bool get _hasStatusNow =>
      chatStatus(AppLocalizations.of(context), widget.chats, _chat) != null;

  void _onStatus() {
    if (_hasStatusNow != _hasStatus) {
      setState(() => _hasStatus = !_hasStatus);
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _hasStatus = _hasStatusNow;
  }

  /// Панель запису на екрані.
  bool _records = false;

  void _onChange() {
    final ChatRefused? refusal = _chat.refusal;
    if (!identical(refusal, _refusal)) {
      _refusal = refusal;
      _flood.start(refusal?.wait ?? Duration.zero);
      _restoreEdit(refusal?.edit ?? 0);
    }
    _settleDelayed();
    _onCover();
    // Кнопка мікрофона щойно вимкнулась, а її фокус дістався б сусідній: Enter відкрив би емодзі,
    // а не надіслав голосове.
    if (_chat.recorder.isOpen && !_records) {
      _focusField();
    }
    _records = _chat.recorder.isOpen;
    if (!_fits(_question)) {
      // Співрозмовник прийняв чи закрив чат, поки людина думала: питання вже не про те.
      _question = null;
    }
    if (_chat.window[_draftReply] case final Message message) {
      _reply = message;
      _draftReply = 0;
    }
    setState(() => _hasStatus = _hasStatusNow);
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
    final bool once = _attachment.once != null;
    if (has && !_hadFile) {
      _focusField();
    }
    final bool changed = has != _hadFile || (once && !_veiled);
    _hadFile = has;
    _veiled |= once;
    if (changed) {
      _keepDraft();
    }
    setState(() {});
  }

  /// У полі — підпис одноразового. Файл могли прибрати чи не надіслати, а підпис однаково не
  /// чернетка (AUDIT.md S124), доки людина не змінить його сама.
  bool _veiled = false;

  void _keepDraft() {
    if (_editing != null) {
      return;
    }
    if (_veiled) {
      _chat.keepDraft(Marked.empty);
    } else {
      // Одноразовим вибране можуть зробити й потім, а відіслане серверу вже не повернути.
      _chat.keepDraft(
        _text.value,
        reply: _chat.replyId,
        waits: _attachment.file != null,
      );
    }
  }

  void _onDraft(Draft draft) {
    final Marked text = Marked(draft.text, draft.marks);
    // Набраного підпису чернетка з іншого пристрою не заступає.
    if (_veiled || _attachment.file != null) {
      return;
    }
    if (_editing != null) {
      _draft = text;
      return;
    }
    if (_text.text != text.text) {
      _text.value = text;
    }
    setState(() {
      _reply = _chat.window[draft.reply];
      _draftReply = _reply == null ? draft.reply : 0;
    });
  }

  void _setReply(Message? message) {
    setState(() {
      _reply = message;
      _draftReply = 0;
    });
    _keepDraft();
  }

  void _insertEmoji(String text, int custom) {
    if (_text.insert(text, max: messageMax, emoji: custom)) {
      _onText();
    }
    _keepField();
  }

  void _toggleStock() {
    _chat.toggleStock();
    _keepField();
  }

  /// Натиск мишею забрав фокус із поля й не дав нікому, а людина пише далі. З клавіатури фокус — у
  /// кнопці чи в сітці, і там він лишається.
  void _keepField() {
    if (FocusManager.instance.primaryFocus is FocusScopeNode) {
      _focusField();
    }
  }

  void _post(int doc, {bool quiet = false, bool sure = false}) {
    if (widget.chats.prefs.confirm && !sure) {
      _askAbout(_AskSend(() => _post(doc, quiet: quiet, sure: true)));
      return;
    }
    _chat.post(doc, quiet: quiet);
    if (_chat.window.end) {
      _list.currentState?.toEnd();
    }
  }

  void _askAbout(_Ask ask) => setState(() => _asking = ask);

  /// Питання закрито; [answer] — що просити в ядра, `null` — передумали.
  void _settled([VoidCallback? answer]) {
    setState(() => _asking = null);
    answer?.call();
    _focusField();
  }

  /// Вибрано чат для пересилання: далі Enter чи кнопка.
  Forwarding? get _forwarding => widget.chats.isAiming || _editing != null
      ? null
      : widget.chats.forwarding;

  /// Є що надіслати з підписом. Поки редагують старе, файл чекає.
  bool get _sendsFile => _editing == null && _attachment.file != null;

  bool get _captionTooLong => _text.text.length > captionMax;

  bool get _canSend => _sendsFile
      ? _attachment.isReady &&
            !_captionTooLong &&
            !_attachment.isTooLong &&
            !_attachment.hasNoPlace(_text.text)
      : _text.text.trim().isNotEmpty || _forwarding != null;

  /// Фокус під час запису — у полі: інакше голосове з клавіатури надсилали б за три Tab. Але лише
  /// коли в полі нічого не робили: другий Enter після тексту — не згода надіслати голосове.
  bool get _enterSendsRecording =>
      _editing == null &&
      !_sendsFile &&
      _forwarding == null &&
      _text.text.isEmpty &&
      !_chat.recorder.typed &&
      _chat.recorder.canSend;

  /// На місці «надіслати» ось-ось з'явиться мікрофон, а друге клацання вже летить.
  void _settle() {
    _settling?.cancel();
    _settling = Timer(_settleTime, () => setState(() => _settling = null));
  }

  void _send({bool sure = false, bool quiet = false}) {
    if (_enterSendsRecording) {
      _chat.sendRecording();
      return;
    }
    if (!_canSend) {
      return;
    }
    if (widget.chats.prefs.confirm && !sure && _editing == null) {
      _askAbout(_AskSend(() => _send(sure: true, quiet: quiet)));
      return;
    }
    final Message? editing = _editing;
    if (editing != null) {
      if (_chat.edit(editing, _text.value)) {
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
      _sentLater = false;
      final Marked text = _text.value;
      if (!_chat.sendAttachment(
        text.text,
        marks: text.marks,
        reply: _chat.replyId,
        quiet: quiet,
      )) {
        _tooLong();
      }
      return;
    }
    if (_text.text.trim().isNotEmpty) {
      final Marked text = _text.value;
      if (!_chat.send(
        text.text,
        marks: text.marks,
        reply: _chat.replyId,
        quiet: quiet,
      )) {
        _tooLong();
        return;
      }
      _text.text = '';
      setState(() {
        _reply = null;
        _draftReply = 0;
      });
    }
    _settle();
    _forward();
    if (_chat.window.end) {
      _list.currentState?.toEnd();
    }
    _focusField();
  }

  /// Слова — перед тим, що пересилають: так вони про нього й кажуть.
  void _forward() {
    if (_forwarding != null) {
      widget.chats.forward(_forwardLook);
      _forwardLook = ForwardLook.whole;
    }
  }

  /// Файл став повідомленням — і підпис із ним. Не став — набране лишається (AUDIT.md U15), як і
  /// те, що набрали вже потім.
  void _onSent(FileTrouble? trouble) {
    if (trouble != null) {
      return;
    }
    if (_editing != null) {
      if (_draft.text == _sentText) {
        _draft = Marked.empty;
      }
    } else if (_text.text == _sentText) {
      _text.text = '';
      _veiled = false;
    }
    setState(() {
      if (identical(_reply, _sentReply)) {
        _reply = null;
        _draftReply = 0;
      }
    });
    _keepDraft();
    if (_sentLater) {
      return;
    }
    // Лише тепер: переслане не мусить випередити файл, із яким його надсилають.
    _forward();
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
    _setReply(message);
    _focusField();
  }

  void _edit(Message message) {
    if (_editing == null) {
      _draft = _text.value;
    }
    // Зміна, якої не прийнято: набране цінніше за те, що було.
    _text.value =
        _chat.takeEdit(message.id)?.$2 ??
        Marked(message.text, message.more.marks);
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
    if (_chat.takeEdit(id) case (final Message message, final Marked text)) {
      _text.value = text;
      _editing = message;
    }
  }

  /// Про секретний чат серверу нема чого розповісти.
  bool get _hasCard => _chat.kind != ChatKind.secret;

  void _showCard() => _chat.openSheet(const CardSheet());

  /// Удвох із людиною й самому собі опитувань сервер не бере.
  bool get _canPoll =>
      _chat.canWrite &&
      switch (_chat.kind) {
        ChatKind.group || ChatKind.channel || ChatKind.bot => true,
        _ => false,
      };

  /// Пересланого й одноразового відкласти не можна: першого ядро не вміє, другого не бере сервер.
  bool get _canDelay =>
      _hasCard &&
      _chat.canWrite &&
      _editing == null &&
      _forwarding == null &&
      (_attachment.file == null
          ? _text.text.trim().isNotEmpty
          : _canSend && _attachment.once == null);

  /// Секретний чат такого прапорця не має, а пересланого він не стосується.
  bool get _canQuiet =>
      _canSend &&
      _editing == null &&
      _forwarding == null &&
      _chat.kind != ChatKind.secret;

  void _askDelay() => _chat.openSheet(const DelaySheet());

  /// Відкладене, про яке сервер ще не сказав свого, — за номером прохання.
  final Map<int, (Marked, int)> _delayed = <int, (Marked, int)>{};

  /// Відкладене, якого сервер не взяв: у поле — щойно воно вільне.
  final List<(Marked, int)> _returned = <(Marked, int)>[];

  void _delay(int? date) {
    if (_sendsFile) {
      _delayFiles(date ?? whenOnline);
      return;
    }
    final (Marked, int) what = (_text.value, _chat.replyId);
    final int? number = _chat.duties.sendLater(
      Draft(
        chat: _chat.chat,
        topic: _chat.topic,
        reply: what.$2,
        text: what.$1.text,
        marks: what.$1.marks,
      ),
      date: date,
    );
    if (number == null) {
      _chat.duties.close();
      _tooLong();
      return;
    }
    _delayed[number] = what;
    _text.text = '';
    _setReply(null);
    // Там видно, що воно справді чекає, — або чому ні.
    _chat.openSheet(const LaterSheet());
  }

  void _delayFiles(int date) {
    _sentText = _text.text;
    _sentReply = _reply;
    _sentLater = true;
    final Marked text = _text.value;
    if (_chat.sendAttachment(
      text.text,
      marks: text.marks,
      reply: _chat.replyId,
      later: date,
    )) {
      _chat.openSheet(const LaterSheet());
    } else {
      _chat.duties.close();
      _tooLong();
    }
  }

  /// Відкладене, якого сервер не взяв, вертається в поле. Чия відмова, каже номер: інша відмова в
  /// цьому ж чаті його не стосується (AUDIT.md U120).
  void _settleDelayed() {
    if (_chat.duties.posted case PostAnswered(
      :final int number,
      :final ChatRefusal? reason,
    )) {
      final (Marked, int)? what = _delayed.remove(number);
      if (what != null && reason != null) {
        _returned.add(what);
      }
    }
    if (_returned.isEmpty || _text.text.isNotEmpty || _editing != null) {
      return;
    }
    final (Marked text, int reply) = _returned.removeAt(0);
    _text.value = text;
    _reply = _chat.window[reply];
    _draftReply = _reply == null ? reply : 0;
    _keepDraft();
  }

  void _stopEditing() {
    _text.value = _draft;
    _draft = Marked.empty;
    setState(() => _editing = null);
    _focusField();
  }

  void _onText() {
    widget.onActive();
    if (_text.text.isNotEmpty) {
      _chat.recorder.typed = true;
    }
    if (_editing == null) {
      if (_text.text.isNotEmpty) {
        _chat.typed();
      }
      if (_attachment.file == null) {
        _veiled = false;
      }
      _keepDraft();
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
      if (moving && !message.isLeaving)
        action(AppIcon.remove, l10n.fileStop, media.stop),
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
      if (message.more.canForward) ...<MessageAction>[
        action(
          AppIcon.forward,
          l10n.talkForward,
          () => widget.chats.aim(
            Forwarding(
              message,
              from: _chat.chat,
              author: _authorOf(l10n, message, _title(l10n)),
            ),
          ),
        ),
        if (_chat.kind != ChatKind.saved)
          action(
            AppIcon.archive,
            l10n.talkKeep,
            () => widget.chats.keep(_chat, message),
          ),
      ],
      if (sent && message.more.canPin)
        message.more.pinned
            ? action(
                AppIcon.unpin,
                l10n.talkUnpin,
                () => _chat.unpinMessage(message.id),
              )
            : action(
                AppIcon.pin,
                l10n.talkPin,
                () => _askAbout(_AskPin(message)),
              ),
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
      _setReply(null);
    }
    _focusField();
  }

  String _title(AppLocalizations l10n) => placeTitle(l10n, _chat);

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final String title = _title(l10n);
    return LayoutBuilder(
      builder: (BuildContext context, BoxConstraints box) => DesignView(
        screen: DesignScreen.chat,
        pieces: PartPieces(<DesignNode, WidgetBuilder>{
          // Тло — тут, а не в дереві: на нього зважає перевірка контрасту.
          DesignNode.chatHeader: (_) => Material(
            color: look.color(ColorRole.headerBg),
            child: SizedBox(
              height: look.grown(context, Metric.windowHeaderHeight),
              // Натиск на саму шапку розгортає картку; те саме — перший пункт меню чату.
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                excludeFromSemantics: true,
                onTap: _hasCard ? _showCard : null,
                child: _header(l10n, look, title),
              ),
            ),
          ),
          DesignNode.strips: (BuildContext context) => Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              for (final ChatSlot strip in chatStrips) ?strip(context, _chat),
            ],
          ),
          DesignNode.messages: (_) => DressedChat(
            chats: widget.chats,
            chat: _chat,
            child: Stack(
              fit: StackFit.expand,
              children: <Widget>[
                const ChatBack(),
                ChatLinks(
                  chat: _chat,
                  onChat: (int chat, String title) =>
                      widget.chats.goToChat(chat, title: title),
                  child: MessageList(
                    key: _list,
                    chat: _chat,
                    actions: _actions,
                  ),
                ),
                ?dropHint(context, _chat),
              ],
            ),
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
              )
            else if (_hasStatus)
              DesignNode.status: (_) =>
                  ChatStatus(chats: widget.chats, chat: _chat),
            // У видаленого акаунта назви немає, і дзвонити нікому.
            if (_chat.kind == ChatKind.person && _chat.title.isNotEmpty)
              DesignNode.callButtons: (_) => ListenableBuilder(
                listenable: widget.calls,
                builder: (BuildContext context, Widget? _) =>
                    _callButtons(l10n),
              ),
            DesignNode.peerBadges: (_) =>
                TrustBadge.of(_chat.info?.more.trust ?? Trust.none) ??
                const SizedBox.shrink(),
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
          actions: <DesignAction, PieceAction>{
            // У секретному чаті шукати нема чим: серверу такого запиту не дають.
            if (!isSecret)
              DesignAction.searchChat: PieceAction(
                icon: AppIcon.search,
                tip: l10n.talkSearchHere,
                run: widget.chats.searchHere,
              ),
          },
          heading: DesignField.title,
          face: AvatarFace.chat(
            _chat.chat,
            _chat.kind,
            title,
            photo: _chat.photo,
          ),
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
      if (_hasCard)
        MenuEntry(
          icon: AppIcon.info,
          label: l10n.dutyCard,
          onPressed: _showCard,
        ),
      if (_canQuiet)
        MenuEntry(
          icon: AppIcon.silent,
          label: l10n.composerQuiet,
          onPressed: () => _send(quiet: true),
        ),
      if (_canDelay)
        MenuEntry(
          icon: AppIcon.schedule,
          label: l10n.dutyDelay,
          onPressed: _askDelay,
        ),
      if (_chat.duties.card?.later ?? false)
        MenuEntry(
          icon: AppIcon.scheduled,
          label: l10n.dutyLater,
          onPressed: () => _chat.openSheet(const LaterSheet()),
        ),
      if (_canPoll)
        MenuEntry(
          icon: AppIcon.poll,
          label: l10n.dutyPollNew,
          onPressed: () => _chat.openSheet(const PollSheet()),
        ),
      // Решті чатів вигляд міняють не звідси: ядро однаково відмовило б.
      if (_chat.kind == ChatKind.person)
        MenuEntry(
          icon: AppIcon.palette,
          label: l10n.dressTitle,
          onPressed: () => _chat.openSheet(const OutfitSheet()),
        ),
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
      if ((_chat.pins?.messages.isNotEmpty ?? false) &&
          (_chat.info?.more.canPin ?? false))
        MenuEntry(
          icon: AppIcon.unpin,
          label: l10n.talkUnpinAll,
          onPressed: () => _askAbout(const _AskUnpin()),
        ),
      if (_chat.info?.more.canLeave ?? false)
        MenuEntry(
          icon: AppIcon.leave,
          label: _chat.kind == ChatKind.channel
              ? l10n.talkLeaveChannel
              : l10n.talkLeaveGroup,
          danger: true,
          onPressed: () => _askAbout(const _AskLeave()),
        ),
    ];
    return items.isEmpty
        ? null
        : MenuAnchor(
            animated: Motion.of(context).chat,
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
      if (_chat.kept)
        _bar(
          l10n,
          onClose: _chat.forgetRefusal,
          child: Text(l10n.talkKept, textAlign: TextAlign.center, style: note),
        ),
      if (secret != null && onSoftEraseClosed != null)
        _bar(
          l10n,
          onClose: onSoftEraseClosed,
          child: ErrorNote(l10n.warningSoftErase),
        ),
      if (deleting != null) ..._confirm(l10n, deleting),
      if (_asking case final _Ask ask)
        KeyedSubtree(
          // Нове питання — нова й відповідь: позначка попереднього лишилась би.
          key: ObjectKey(ask),
          child: _askPanel(l10n, ask, title),
        ),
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
      else if (_chat.info?.more.canJoin ?? false)
        Center(
          child: FilledButton(
            onPressed: () => _chat.join(on: true),
            child: Text(
              _chat.kind == ChatKind.channel
                  ? l10n.talkJoinChannel
                  : l10n.talkJoinGroup,
            ),
          ),
        )
      else if (_chat.info != null && !_chat.canWrite)
        Text(
          _chat.kind == ChatKind.channel
              ? l10n.chatReadOnlyChannel
              : _chat.info!.more.topic?.closed ?? false
              ? l10n.talkTopicClosed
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
            timer: _chat.secret?.timer ?? 0,
            tooLong: _captionTooLong || _attachment.isTooLong,
            noPlace: _attachment.hasNoPlace(_text.text),
            onChanged: _focusField,
            onSend: _send,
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
      if (_forwarding case final Forwarding what)
        ForwardBar(
          what: what,
          look: _forwardLook,
          onLook: (ForwardLook look) => setState(() => _forwardLook = look),
          onClose: widget.chats.stopForwarding,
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
            onClose: () => _setReply(null),
          )
        else if (_draftReply != 0)
          QuoteBar(
            icon: AppIcon.composerReply,
            title: l10n.messageReply,
            text: l10n.chatLoading,
            onClose: () => _setReply(null),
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
            // Секретний чат шле лише слова (AUDIT.md D122).
            canMark: _chat.kind != ChatKind.secret,
            label: switch (_chat.kind) {
              _ when _chat.topic != 0 => l10n.talkToTopic(title, _chat.title),
              ChatKind.group => l10n.composerToGroup(title),
              ChatKind.channel => l10n.composerToChannel(title),
              ChatKind.secret => l10n.composerToSecret(title),
              _ => l10n.composerTo(title),
            },
            maxLength: messageMax,
            onChanged: _onText,
            onSubmitted: _send,
            onPastePicture: _editing == null ? _attachment.paste : null,
          ),
          DesignNode.sendButton: (BuildContext context) =>
              (_editing == null &&
                      !_sendsFile &&
                      _forwarding == null &&
                      _text.text.isEmpty &&
                      _settling == null
                  ? composerIdle(context, _chat)
                  : null) ??
              SendMenu(
                onQuiet: _canQuiet ? () => _send(quiet: true) : null,
                onDelay: _canDelay ? _askDelay : null,
                child: IconAction(
                  icon: _editing == null ? AppIcon.send : AppIcon.save,
                  tip: _editing == null ? l10n.composerSend : l10n.composerSave,
                  color: ColorRole.composerSend,
                  size: const Size(44, 46),
                  onPressed: _canSend ? _send : null,
                ),
              ),
        },
        flags: <DesignFlag>{
          if (_chat.kind == ChatKind.secret) DesignFlag.isSecret,
          if (_chat.kind == ChatKind.channel) DesignFlag.isChannel,
        },
        actions: <DesignAction, PieceAction>{
          DesignAction.emoji: PieceAction(
            icon: AppIcon.emoji,
            tip: _chat.stock ? l10n.stockClose : l10n.stockOpen,
            run: _toggleStock,
          ),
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

  static String _excerpt(AppLocalizations l10n, Message of) =>
      excerptOf(l10n, of);

  Widget _askPanel(AppLocalizations l10n, _Ask ask, String title) =>
      switch (ask) {
        _AskSend(:final VoidCallback send) => AskPanel(
          text: l10n.talkSendAsk(title),
          action: l10n.composerSend,
          danger: false,
          onNo: _settled,
          onYes: (_) => _settled(send),
        ),
        _AskPin(:final Message message) => AskPanel(
          text: l10n.talkPinAsk,
          action: l10n.talkPin,
          danger: false,
          check: switch (_chat.kind) {
            ChatKind.saved => null,
            ChatKind.group || ChatKind.channel => l10n.talkPinLoud,
            _ => l10n.talkPinBoth(title),
          },
          checked: _chat.chat > 0,
          onNo: _settled,
          onYes: (bool checked) => _settled(
            () => _chat.pinMessage(
              message.id,
              loud: _chat.chat < 0 && checked,
              both: _chat.chat > 0 && checked,
            ),
          ),
        ),
        _AskUnpin() => AskPanel(
          text: l10n.talkUnpinAllAsk,
          action: l10n.talkUnpinAll,
          onNo: _settled,
          onYes: (_) => _settled(_chat.unpinAll),
        ),
        _AskLeave() => AskPanel(
          text: l10n.talkLeaveAsk(_chat.title),
          action: l10n.talkLeave,
          onNo: _settled,
          onYes: (_) => _settled(() => _chat.join(on: false)),
        ),
      };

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
            _choice(
              l10n.messageDeleteForMe,
              // Головна кнопка — одна: та, яку вибрано в налаштуваннях (F67).
              main: !message.canRevoke || !widget.chats.prefs.forAll,
              onPressed: () => _delete(message, forAll: false),
            ),
          if (sent && message.canRevoke)
            _choice(
              l10n.messageDeleteForAll,
              main: !message.canDelete || widget.chats.prefs.forAll,
              onPressed: () => _delete(message, forAll: true),
            ),
        ],
      ),
    ];
  }

  static Widget _choice(
    String label, {
    required bool main,
    required VoidCallback onPressed,
  }) => main
      ? FilledButton(onPressed: onPressed, child: Text(label))
      : OutlinedButton(onPressed: onPressed, child: Text(label));
}

/// Що питаємо, перш ніж зробити.
sealed class _Ask {
  const _Ask();
}

/// Надіслати: перепитувати просила сама людина (F66).
final class _AskSend extends _Ask {
  const _AskSend(this.send);

  final VoidCallback send;
}

final class _AskPin extends _Ask {
  const _AskPin(this.message);

  final Message message;
}

final class _AskUnpin extends _Ask {
  const _AskUnpin();
}

final class _AskLeave extends _Ask {
  const _AskLeave();
}
