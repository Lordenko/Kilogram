import 'dart:async';

import 'package:flutter/gestures.dart' show kPrimaryButton;
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../actions/action.dart';
import '../actions/chat_acts.dart';
import '../actions/message_acts.dart';
import '../calls/call_show.dart';
import '../chats/acts.dart';
import '../chats/attachment.dart';
import '../chats/chats.dart';
import '../chats/duties.dart';
import '../chats/forwarding.dart';
import '../chats/hinting.dart';
import '../chats/marks.dart';
import '../chats/text_pick.dart';
import '../content/file.dart';
import '../content/forwarded.dart';
import '../core/binding.dart' as clipboard;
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
import 'bot_board.dart';
import 'chat_slots.dart';
import 'chat_status.dart';
import 'chat_texts.dart';
import 'forward_bar.dart';
import 'inline_panel.dart';
import 'link_panel.dart';
import 'message_list.dart';
import 'pick_bar.dart';
import 'pinned_strip.dart' show excerptOf;
import 'quote_bar.dart';
import 'round_lens.dart' show roundHint;
import 'secret_panels.dart';
import 'send_menu.dart';
import 'tip_panel.dart';
import 'unseen_buttons.dart';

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

class _ChatViewState extends State<ChatView> implements ChatHost {
  final MessageController _text = MessageController();
  final FocusNode _field = FocusNode();

  /// Клавіші чату, коли фокус не в полі й не у списку.
  final FocusNode _keys = FocusNode(skipTraversal: true);
  bool _picking = false;
  final GlobalKey<MessageListState> _list = GlobalKey<MessageListState>();
  final Countdown _flood = Countdown();
  ChatRefused? _refusal;

  /// Довше за подвійне клацання.
  static const Duration _settleTime = Duration(milliseconds: 500);
  Timer? _settling;

  Message? _editing;

  /// Файл цього повідомлення замінять вибраним; саме воно тоді й [_editing].
  bool _replacing = false;

  /// Заміна пішла; чи прийнято її, скаже [_onSent].
  bool _replaceSent = false;

  /// Набране до того, як узялись редагувати.
  Marked _draft = Marked.empty;

  /// Що питаємо про сам чат чи повідомлення.
  _Ask? _asking;

  /// Що прибрати з пересланого.
  ForwardLook _forwardLook = ForwardLook.whole;

  /// Чекають на другу згоду.
  List<Message> _deleting = const <Message>[];

  /// Що зараз питаємо про секретний чат.
  SecretQuestion? _question;

  /// Підпис і відповідь, з якими пішов вибраний файл.
  String _sentText = '';
  ReplySpot _sentReply = ReplySpot.none;

  /// Файли відкладено: у розмові їх не буде, і показувати там нема чого.
  bool _sentLater = false;

  /// Поверх чату розгорнуто фото.
  bool _covered = false;
  bool _hadFile = false;

  OpenChat get _chat => widget.chat;

  /// Живе в чаті: на те саме відповідає й голосове, а його пише не цей екран.
  Message? get _reply => _chat.reply;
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
      ..onDelay = _delay
      ..onLink = copy
      ..onChat = _goTo
      ..onCopy = copy
      ..onFill = _fill
      ..onTag = widget.chats.searchTag
      ..onCommand = _command;
    _chat.texts.addListener(_onPickText);
    widget.chats.typists.addListener(_onStatus);
    widget.chats.people.addListener(_onStatus);
    _chat.once.addListener(_onCover);
    _attachment.addListener(_onAttachment);
    _chat.reach.addListener(_rebuild);
    _text.addListener(_onField);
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
      ..onDelay = null
      ..onLink = null
      ..onChat = null
      ..onCopy = null
      ..onFill = null
      ..onTag = null
      ..onCommand = null;
    _chat.reach.removeListener(_rebuild);
    _chat.texts.removeListener(_onPickText);
    widget.chats.typists.removeListener(_onStatus);
    widget.chats.people.removeListener(_onStatus);
    _chat.once.removeListener(_onCover);
    _attachment.removeListener(_onAttachment);
    _text.dispose();
    _field.dispose();
    _keys.dispose();
    _flood.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  void _goTo(int chat, String title) =>
      widget.chats.goToChat(chat, title: title);

  /// Змінився текст, курсор чи позначки: інша може бути й підказка.
  void _onField() {
    setState(() {});
    _hint();
  }

  /// Мова емодзі в підказках: до першого показу її ще не спитати.
  String _language = 'uk';

  void _hint() => _chat.hinting.type(
    _text.text,
    _text.caret,
    language: _language,
    // Бота кличуть лише новим повідомленням, а в секретний чат він не ходить.
    isOwn:
        _editing == null &&
        _attachment.file == null &&
        _chat.kind != ChatKind.secret,
  );

  /// Бере підказку. [sends] — Enter чи натиск: команду, набрану самою, одразу й надіслати.
  void _take(Tip tip, {required bool sends}) {
    final Token? token = _chat.hinting.token;
    if (token == null) {
      return;
    }
    if (tip is CommandTip &&
        sends &&
        _editing == null &&
        _text.text.length == token.end) {
      _text.text = '';
      _onText();
      _command(tip.text);
      return;
    }
    final bool taken = _text.complete(
      token.start,
      tip.text,
      max: messageMax,
      person: tip is PersonTip && tip.isByNumber ? tip.hint.chat : 0,
    );
    if (taken) {
      _onText();
    }
    _focusField();
  }

  /// Клавіші, поки над полем є підказки.
  bool _onTipKey(KeyEvent event) {
    final Hinting hinting = _chat.hinting;
    final HardwareKeyboard keys = HardwareKeyboard.instance;
    if (hinting.tips.isEmpty ||
        keys.isControlPressed ||
        keys.isShiftPressed ||
        keys.isAltPressed ||
        keys.isMetaPressed) {
      return false;
    }
    switch (event.logicalKey) {
      case LogicalKeyboardKey.arrowUp:
        hinting.move(-1);
      case LogicalKeyboardKey.arrowDown:
        hinting.move(1);
      case LogicalKeyboardKey.tab:
        _take(hinting.tips[hinting.chosen ?? 0], sends: false);
      case LogicalKeyboardKey.escape:
        hinting.close();
      default:
        return false;
    }
    return true;
  }

  /// Enter: спершу — вибрана підказка, без неї — надіслати.
  void _submit() {
    final Hinting hinting = _chat.hinting;
    if (hinting.chosen case final int chosen) {
      _take(hinting.tips[chosen], sends: true);
    } else {
      _send();
    }
  }

  /// Надіслати команду боту: набране в полі лишається.
  void _command(String command, {bool sure = false}) {
    if (widget.chats.prefs.confirm && !sure) {
      _askAbout(_AskSend(() => _command(command, sure: true)));
      return;
    }
    if (!_chat.sendCommand(command)) {
      _tooLong();
    } else if (_chat.window.end) {
      _list.currentState?.toEnd();
    }
    _focusField();
  }

  /// Перелік команд: той самий, що й після набраної «/».
  void _showCommands() {
    _text.text = '/';
    _onText();
    _focusField();
  }

  /// Слова, які дав бот, — у поле: кличуть його ж.
  void _fill(String text) {
    if (_editing != null) {
      _stopEditing();
    }
    _text.text = text;
    _onText();
    _focusField();
  }

  void _pickInline(int index, {bool sure = false}) {
    if (widget.chats.prefs.confirm && !sure) {
      _askAbout(_AskSend(() => _pickInline(index, sure: true)));
      return;
    }
    // Спершу надіслати: порожнє поле забуло б знайдене.
    _chat.pickInline(index);
    _text.text = '';
    if (_chat.window.end) {
      _list.currentState?.toEnd();
    }
    _focusField();
  }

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
    _language = Localizations.localeOf(context).languageCode;
  }

  /// Панель запису на екрані.
  bool _records = false;

  void _onChange() {
    if (_chat.picks.isOn != _picking) {
      _picking = _chat.picks.isOn;
      if (_picking) {
        // Delete тепер — про вибране, а не про літеру в полі.
        _keys.requestFocus();
      } else {
        _deleting = const <Message>[];
      }
    }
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
    final ReplySpot spot = _chat.replySpot;
    if (_reply == null && !spot.isNone) {
      if (_chat.window[spot.id] case final Message message) {
        _chat.answer(message, spot: spot);
      }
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
    if (_replacing && !has && !_attachment.isAsking) {
      // Файл прибрали чи так і не вибрали: далі — звичайна зміна тексту.
      _replacing = false;
    }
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
        reply: _chat.replySpot,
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
    _answer(draft.reply);
  }

  /// Відповідь, відома лише місцем: повідомлення може ще не бути у вікні.
  void _answer(ReplySpot spot) =>
      setState(() => _chat.answer(_chat.window[spot.id], spot: spot));

  void _setReply(Message? message, {ReplySpot? spot}) {
    setState(() => _chat.answer(message, spot: spot));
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

  /// Є що надіслати з підписом. Поки редагують старе, файл чекає — хіба що саме на нього й міняють.
  bool get _sendsFile =>
      (_editing == null || _replacing) && _attachment.file != null;

  bool get _captionTooLong => _text.text.length > captionMax;

  bool get _canSend => _sendsFile
      ? _attachment.isReady &&
            !_captionTooLong &&
            !_attachment.isTooLong &&
            !_attachment.hasNoPlace(_text.text) &&
            (!_replacing || _attachment.files.length == 1)
      : _replacing
      ? false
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
    if (editing != null && _replacing) {
      _replaceSent = _chat.replaceFile(editing, _text.value);
      if (!_replaceSent) {
        _tooLong();
      }
      return;
    }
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
      _sentReply = _chat.replySpot;
      _sentLater = false;
      final Marked text = _text.value;
      if (!_chat.sendAttachment(
        text.text,
        marks: text.marks,
        reply: _chat.replySpot,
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
        reply: _chat.replySpot,
        quiet: quiet,
      )) {
        _tooLong();
        return;
      }
      _text.text = '';
      setState(() => _chat.answer(null));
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
    final bool replaced = _replaceSent;
    _replaceSent = false;
    if (trouble != null) {
      return;
    }
    if (replaced) {
      _stopEditing();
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
      if (_chat.replySpot == _sentReply) {
        _chat.answer(null);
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
      (_chat.canWrite && !_chat.picks.isOn ? _field : _keys).requestFocus();
    }
  });

  @override
  void replyTo(Message message, {ReplySpot? spot}) {
    if (_editing != null) {
      _stopEditing();
    }
    _setReply(message, spot: spot);
    if (spot != null) {
      _chat.texts.clear();
    }
    _focusField();
  }

  @override
  void replaceFile(Message message) {
    edit(message);
    setState(() => _replacing = true);
    _attachment.pick();
  }

  @override
  void edit(Message message) {
    _cancelReplacing();
    if (_editing == null) {
      _draft = _text.value;
    }
    // Зміна, якої не прийнято: набране цінніше за те, що було.
    _text.value =
        _chat.takeEdit(message.id)?.$2 ??
        Marked(message.text, message.more.marks);
    setState(() {
      _editing = message;
      _chat.answer(null);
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

  /// Місце й контакт секретний чат ще не шле.
  bool get _canShare => _chat.canWrite && _chat.kind != ChatKind.secret;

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
  final Map<int, (Marked, ReplySpot)> _delayed = <int, (Marked, ReplySpot)>{};

  /// Відкладене, якого сервер не взяв: у поле — щойно воно вільне.
  final List<(Marked, ReplySpot)> _returned = <(Marked, ReplySpot)>[];

  void _delay(int? date) {
    if (_sendsFile) {
      _delayFiles(date ?? whenOnline);
      return;
    }
    final (Marked, ReplySpot) what = (_text.value, _chat.replySpot);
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
    _sentReply = _chat.replySpot;
    _sentLater = true;
    final Marked text = _text.value;
    if (_chat.sendAttachment(
      text.text,
      marks: text.marks,
      reply: _chat.replySpot,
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
      final (Marked, ReplySpot)? what = _delayed.remove(number);
      if (what != null && reason != null) {
        _returned.add(what);
      }
    }
    if (_returned.isEmpty || _text.text.isNotEmpty || _editing != null) {
      return;
    }
    final (Marked text, ReplySpot reply) = _returned.removeAt(0);
    _text.value = text;
    _answer(reply);
    _keepDraft();
  }

  /// Вибране на заміну іншому повідомленню ні до чого.
  void _cancelReplacing() {
    if (_replacing) {
      _replacing = false;
      _attachment.cancel();
    }
  }

  void _stopEditing() {
    _cancelReplacing();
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

  @override
  void copy(String text) =>
      unawaited(Clipboard.setData(ClipboardData(text: text)));

  @override
  void copyPicture(Message message) =>
      _chat.copyPicture(message, clipboard.copyPicture);

  @override
  void goTo(int id) => _list.currentState?.goTo(id);

  @override
  void askPin(Message message) => _askAbout(_AskPin(message));

  @override
  void askDelete(List<Message> messages) =>
      setState(() => _deleting = messages);

  @override
  void forward(List<Message> messages) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final String title = _title(l10n);
    widget.chats.aim(
      Forwarding(
        messages,
        from: _chat.chat,
        author: <String>{
          for (final Message one in messages) _authorOf(l10n, one, title),
        }.join(', '),
      ),
    );
  }

  @override
  String quoted(List<Message> messages) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final String title = _title(l10n);
    if (messages case [final Message only]) {
      return only.text;
    }
    return <String>[
      for (final Message one in messages)
        if (one.text.isNotEmpty)
          '${_authorOf(l10n, one, title)}, [${momentText(one.date)}]\n${one.text}',
    ].join('\n\n');
  }

  MessageScope _scope(Message message) => MessageScope(
    chats: widget.chats,
    chat: _chat,
    message: message,
    host: this,
  );

  PicksScope get _picked => PicksScope(
    chats: widget.chats,
    chat: _chat,
    messages: <Message>[
      for (final Message one in _chat.window.messages)
        if (_chat.picks.ids?.contains(one.id) ?? false) one,
    ],
    host: this,
  );

  ChatScope get _here => ChatScope(widget.chats, <ChatTarget>[
    targetOf(
      _chat,
      row: widget.chats.list.rows
          .where((ChatRow row) => row.chat == _chat.chat)
          .firstOrNull,
    ),
  ], open: _chat);

  /// Що можна зробити з повідомленням: свої дії реєстру, між ними — пункти інших частин, а те,
  /// чого не повернути, — останнім.
  List<MessageAction> _actions(Message message) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final List<MessageAction> all = bound(messageActs, l10n, _scope(message));
    return <MessageAction>[
      ...all.where((MessageAction one) => !one.danger),
      for (final MessageActions more in messageActions)
        ...more(context, _chat, message),
      ...all.where((MessageAction one) => one.danger),
    ];
  }

  /// Виділення мишею забирає фокус із поля: набирати далі й Ctrl+C мусять працювати одразу.
  void _onPickText() {
    if (_chat.texts.now != null && !_isCovered && !_field.hasFocus) {
      _focusField();
    }
    setState(() {});
  }

  bool get _isCovered => _chat.isCovered;

  /// Клавіші, яких не взяло ні поле, ні список.
  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (_isCovered) {
      return KeyEventResult.ignored;
    }
    return _press(event) ? KeyEventResult.handled : KeyEventResult.ignored;
  }

  bool _press(KeyEvent event) {
    final bool typing = _field.hasFocus;
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape) {
      return _escape();
    }
    if (_chat.picks.isOn) {
      // У полі, яке ще має фокус, Delete стирає літеру, а Ctrl+C копіює вибране в ньому.
      return !(typing && _text.text.isNotEmpty) &&
          pressed(pickedActs, _picked, event);
    }
    // Виділене в бульбашці копіює й те поле, у якому нічого не вибрано.
    final PickedText? picked = _chat.texts.now;
    final Message? message = picked != null && !_text.hasChosen
        ? picked.message
        : typing
        ? null
        : _list.currentState?.selected;
    // Delete в полі — про літеру, навіть коли поруч є виділене.
    final bool letter = typing && event.logicalKey == LogicalKeyboardKey.delete;
    return message != null &&
            !letter &&
            pressed(messageActs, _scope(message), event) ||
        pressed(chatActs, _here, event);
  }

  /// Esc знімає по одному: спершу вибір, потім виділення.
  bool _escape() {
    if (_chat.picks.isOn) {
      _chat.picks.stop();
      _focusField();
      return true;
    }
    if (_chat.texts.now != null) {
      _chat.texts.clear();
      return true;
    }
    return false;
  }

  void _delete(List<Message> messages, {required bool forAll}) {
    final List<int> ids = <int>[for (final Message one in messages) one.id];
    _chat
      ..delete(ids, forAll: forAll)
      ..picks.stop();
    setState(() => _deleting = const <Message>[]);
    if (ids.contains(_editing?.id)) {
      _stopEditing();
    }
    if (ids.contains(_reply?.id)) {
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
    return Focus(
      focusNode: _keys,
      onKeyEvent: _onKey,
      child: LayoutBuilder(
        builder: (BuildContext context, BoxConstraints box) =>
            _screen(context, l10n, look, title, box),
      ),
    );
  }

  Widget _screen(
    BuildContext context,
    AppLocalizations l10n,
    Look look,
    String title,
    BoxConstraints box,
  ) => DesignView(
    screen: DesignScreen.chat,
    pieces: PartPieces(<DesignNode, WidgetBuilder>{
      // Тло — тут, а не в дереві: на нього зважає перевірка контрасту.
      DesignNode.chatHeader: (_) => Material(
        color: look.color(ColorRole.headerBg),
        child: SizedBox(
          height: look.grown(context, Metric.windowHeaderHeight),
          // Натиск на саму шапку розгортає картку; те саме — перший пункт меню чату.
          child: _chat.picks.isOn
              ? PickBar(
                  title: _chat.picks.reports && _picked.messages.isEmpty
                      ? l10n.actReportPick
                      : l10n.actPicked(_picked.messages.length),
                  actions: bound(pickedActs, l10n, _picked),
                  onClose: _escape,
                )
              : GestureDetector(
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
      DesignNode.messages: (_) => _withHints(
        DressedChat(
          chats: widget.chats,
          chat: _chat,
          child: Stack(
            fit: StackFit.expand,
            children: <Widget>[
              const ChatBack(),
              ChatLinks(
                chat: _chat,
                onChat: _goTo,
                // Клац будь-де в розмові знімає виділене; права кнопка лишає — вона по меню.
                child: Listener(
                  onPointerDown: (PointerDownEvent down) {
                    if (down.buttons == kPrimaryButton) {
                      _chat.texts.clear();
                    }
                  },
                  child: MessageList(
                    key: _list,
                    chat: _chat,
                    actions: _actions,
                    picked: _chat.picks.ids,
                  ),
                ),
              ),
              ?roundHint(context, _chat),
              ?dropHint(context, _chat),
              UnseenButtons(chat: _chat),
            ],
          ),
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
              children: _bottom(context, l10n, look, title, box.maxHeight / 2),
            ),
          ),
        ),
      ),
    }),
  );

  /// Підказки й знайдене ботом — поверх повідомлень, а не над полем: інакше розмова стрибала б з
  /// кожною літерою.
  Widget _withHints(Widget messages) => Stack(
    fit: StackFit.expand,
    children: <Widget>[
      messages,
      if (_chat.canWrite) ...<Widget>[
        Align(
          alignment: Alignment.bottomCenter,
          child: TipPanel(
            hinting: _chat.hinting,
            onTake: (Tip tip) => _take(tip, sends: true),
          ),
        ),
        Align(
          alignment: Alignment.bottomCenter,
          child: InlinePanel(
            hinting: _chat.hinting,
            library: widget.chats.library,
            onPick: _pickInline,
          ),
        ),
      ],
    ],
  );

  /// З коментарів — назад до допису, у вузькому вікні — до списку.
  VoidCallback? get _back {
    final int from = _chat.cameFrom;
    return from != 0 && _chat.hasComments
        ? () => widget.chats.goToChat(from)
        : widget.onBack;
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
            if (_back case final VoidCallback back)
              DesignNode.back: (_) => IconAction(
                icon: AppIcon.back,
                tip: l10n.actionBack,
                onPressed: back,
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
      if (_canShare) ...<Widget>[
        MenuEntry(
          icon: AppIcon.folderTravel,
          label: l10n.reachSpotTitle,
          onPressed: () => _chat.openSheet(const SpotSheet()),
        ),
        MenuEntry(
          icon: AppIcon.contacts,
          label: l10n.reachContactTitle,
          onPressed: () => _chat.openSheet(const ContactSheet()),
        ),
      ],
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
      for (final MessageAction one in bound(chatActs, l10n, _here))
        if (!one.danger) _entry(one),
      if ((_chat.pins?.messages.isNotEmpty ?? false) &&
          (_chat.info?.more.canPin ?? false))
        MenuEntry(
          icon: AppIcon.unpin,
          label: l10n.talkUnpinAll,
          onPressed: () => _askAbout(const _AskUnpin()),
        ),
      for (final MessageAction one in bound(chatActs, l10n, _here))
        if (one.danger) _entry(one),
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

  static Widget _entry(MessageAction one) => MenuEntry(
    icon: one.icon,
    label: one.label,
    danger: one.danger,
    onPressed: one.run,
  );

  List<Widget> _bottom(
    BuildContext context,
    AppLocalizations l10n,
    Look look,
    String title,
    double height,
  ) {
    final ChatRefused? refusal = _refusal;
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
      if (_chat.note case final ChatNote what)
        _bar(
          l10n,
          onClose: _chat.forgetRefusal,
          child: Semantics(
            liveRegion: true,
            child: Text(
              noteText(l10n, what),
              textAlign: TextAlign.center,
              style: note,
            ),
          ),
        ),
      if (_chat.words case final String words)
        _bar(
          l10n,
          onClose: _chat.forgetRefusal,
          child: Semantics(
            liveRegion: true,
            child: Text(words, textAlign: TextAlign.center, style: note),
          ),
        ),
      if (_chat.peeks)
        Row(
          spacing: 8,
          children: <Widget>[
            Expanded(child: Text(l10n.actPeekNote, style: note)),
            TextButton(
              onPressed: _chat.stopPeeking,
              child: Text(l10n.actPeekStop),
            ),
          ],
        ),
      if (secret != null && onSoftEraseClosed != null)
        _bar(
          l10n,
          onClose: onSoftEraseClosed,
          child: ErrorNote(l10n.warningSoftErase),
        ),
      if (_deleting.isNotEmpty) ..._confirm(l10n, _deleting),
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
            onPressed: _chat.join,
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
            // Замінене одноразовим не стає, а пропонують це лише в розмові з людиною.
            kind: _replacing ? ChatKind.group : _chat.kind,
            timer: _chat.secret?.timer ?? 0,
            tooLong: _captionTooLong || _attachment.isTooLong,
            noPlace: _attachment.hasNoPlace(_text.text),
            onChanged: _focusField,
            onSend: _send,
          ),
        if (_replacing && _attachment.files.length > 1)
          ErrorNote(l10n.actReplaceOne),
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
            title: _replacing ? l10n.actReplacing : l10n.composerEditing,
            text: _excerpt(l10n, editing),
            onClose: _stopEditing,
          ),
        if (reply != null)
          QuoteBar(
            icon: AppIcon.composerReply,
            title: _chat.replyQuote == null
                ? l10n.messageReplyTo(_authorOf(l10n, reply, title))
                : l10n.actQuoteTo(_authorOf(l10n, reply, title)),
            text: _chat.replyQuote ?? _excerpt(l10n, reply),
            onClose: () => _setReply(null),
          )
        else if (!_chat.replySpot.isNone)
          QuoteBar(
            icon: AppIcon.composerReply,
            title: l10n.messageReply,
            text: l10n.chatLoading,
            onClose: () => _setReply(null),
          ),
        _composer(l10n, title),
        // Полю над клавіатурою теж треба місце.
        ?botBoard(context, _chat, most: height - 110),
      ],
    ];
  }

  /// Що бот просить написати.
  String get _botHint => _text.text.isEmpty && _editing == null
      ? _chat.reach.board?.hint ?? ''
      : '';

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
          DesignNode.messageField: (BuildContext context) => withBotButtons(
            context,
            _chat,
            isEmpty: _text.text.isEmpty && _editing == null,
            onCommands: _showCommands,
            field: MessageField(
              controller: _text,
              focusNode: _field,
              onKey: _onTipKey,
              onLink: () => _askAbout(_AskLink(_text.chosen)),
              label: switch (_chat.kind) {
                // Бот підказує, що йому написати, але кому — кажемо однаково.
                ChatKind.bot when _botHint.isNotEmpty =>
                  '${l10n.composerTo(title)} · $_botHint',
                _ when _chat.hasComments => l10n.reachCommentIn(_chat.title),
                ChatKind.saved =>
                  _chat.topic == 0 ? l10n.composerTo(title) : title,
                _ when _chat.topic != 0 => l10n.talkToTopic(title, _chat.title),
                ChatKind.group => l10n.composerToGroup(title),
                ChatKind.channel => l10n.composerToChannel(title),
                ChatKind.secret => l10n.composerToSecret(title),
                _ => l10n.composerTo(title),
              },
              maxLength: messageMax,
              onChanged: _onText,
              onSubmitted: _submit,
              onPastePicture: _editing == null || _replacing
                  ? _attachment.paste
                  : null,
            ),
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
        _AskLink(:final TextRange part) => LinkPanel(
          now: linkOn(_text.value.marks, part.start, part.end),
          onClose: _settled,
          onDone: (String? address) => _settled(() {
            _text.link(part, address);
            _onText();
          }),
        ),
        _AskUnpin() => AskPanel(
          text: l10n.talkUnpinAllAsk,
          action: l10n.talkUnpinAll,
          onNo: _settled,
          onYes: (_) => _settled(_chat.unpinAll),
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
  List<Widget> _confirm(AppLocalizations l10n, List<Message> messages) {
    final bool sent = messages.first.id > 0;
    final bool mine = messages.every((Message one) => one.canDelete);
    final bool all = messages.every((Message one) => one.canRevoke);
    return <Widget>[
      ErrorNote(
        !sent
            ? l10n.messageDiscardConfirm
            : messages.length == 1
            ? l10n.messageDeleteConfirm
            : l10n.actDeleteMany(messages.length),
      ),
      Wrap(
        alignment: WrapAlignment.center,
        spacing: 8,
        runSpacing: 8,
        children: <Widget>[
          CancelButton(
            label: l10n.actionCancel,
            onPressed: () {
              setState(() => _deleting = const <Message>[]);
              _focusField();
            },
          ),
          if (!sent)
            FilledButton(
              onPressed: () => _delete(messages, forAll: false),
              child: Text(l10n.messageDiscard),
            ),
          if (sent && mine)
            _choice(
              l10n.messageDeleteForMe,
              // Головна кнопка — одна: та, яку вибрано в налаштуваннях (F67).
              main: !all || !widget.chats.prefs.forAll,
              onPressed: () => _delete(messages, forAll: false),
            ),
          if (sent && all)
            _choice(
              l10n.messageDeleteForAll,
              main: !mine || widget.chats.prefs.forAll,
              onPressed: () => _delete(messages, forAll: true),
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

/// Яку адресу дати вибраним словам.
final class _AskLink extends _Ask {
  const _AskLink(this.part);

  final TextRange part;
}

final class _AskUnpin extends _Ask {
  const _AskUnpin();
}
