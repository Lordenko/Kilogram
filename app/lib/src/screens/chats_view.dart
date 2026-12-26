import 'package:material_ui/material_ui.dart';

import '../actions/action.dart';
import '../actions/chat_acts.dart';
import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../chats/faces.dart';
import '../chats/forwarding.dart';
import '../chats/hoard.dart';
import '../chats/library.dart';
import '../chats/people.dart';
import '../chats/search.dart';
import '../chats/topics.dart';
import '../core/core_client.dart';
import '../design/design_view.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/chat_back.dart';
import '../design/parts/service_pill.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';
import '../motion/slide.dart';
import '../motion/sparks.dart';
import '../security/safety.dart';
import '../widgets/row_list.dart';
import '../widgets/search_field.dart';
import 'act_sheets.dart';
import 'chat_list_view.dart';
import 'chat_sheets.dart';
import 'chat_texts.dart';
import 'chat_view.dart';
import 'devices_view.dart';
import 'film_window.dart';
import 'folder_places.dart';
import 'hoard_view.dart';
import 'main_menu.dart';
import 'message_focus.dart';
import 'notice_strip.dart';
import 'once_view.dart';
import 'photo_editor.dart';
import 'photo_view.dart';
import 'pick_bar.dart';
import 'search_view.dart';
import 'secret_key_view.dart';
import 'spread_bar.dart';
import 'topics_view.dart';

/// Головний екран: список чатів і відкритий чат. Широке вікно показує обидва, вузьке — один.
class ChatsView extends StatefulWidget {
  const ChatsView({
    required this.chats,
    required this.safety,
    required this.link,
    required this.failedAttempts,
    required this.warnings,
    required this.softErase,
    required this.secretsLost,
    required this.onActive,
    required this.onLock,
    required this.onSecurity,
    required this.onFolders,
    required this.account,
    required this.menu,
    required this.calls,
    super.key,
  });

  final Chats chats;

  /// Нові входи й хмарний пароль.
  final Safety safety;
  final LinkState link;

  /// Невдалі спроби входу до цього; 0 — не було чи вже закрито.
  final int failedAttempts;

  /// Скільки попереджень на екрані «Безпека».
  final int warnings;

  /// Стерте в секретних чатах можна відновити зі старої копії диска.
  final bool softErase;

  /// Старі секретні чати втрачено.
  final bool secretsLost;
  final VoidCallback onActive;
  final VoidCallback onLock;
  final VoidCallback onSecurity;

  /// Налаштувати папки.
  final VoidCallback onFolders;

  /// Ім'я акаунта.
  final String account;

  /// Що в головному меню.
  final List<MainMenuEntry> menu;
  final CallShow calls;

  @override
  State<ChatsView> createState() => _ChatsViewState();
}

class _ChatsViewState extends State<ChatsView> {
  /// Частини переходять із місця на місце разом зі своїм станом: ні зміна ширини вікна, ні «назад»
  /// не гублять ні місця в списку, ні набраного.
  final GlobalKey _listPane = GlobalKey();
  final GlobalKey _chatPane = GlobalKey();

  /// Власник закрив повідомлення про невдалі спроби.
  bool _attemptsClosed = false;

  /// Так само — про секретні чати: сказаного раз досить до наступного входу, а далі про це каже
  /// екран «Безпека».
  bool _lostClosed = false;
  bool _softClosed = false;
  bool _menuOpen = false;

  final TextEditingController _query = TextEditingController();
  final FocusNode _searching = FocusNode();
  final GlobalKey<RowListState> _found = GlobalKey<RowListState>();
  final FocusNode _listing = FocusNode();

  /// Де шукали востаннє: нове місце — поле бере фокус.
  SearchPlace? _searchPlace;

  Search get _search => widget.chats.search;

  @override
  void initState() {
    super.initState();
    _search.addListener(_onSearch);
  }

  @override
  void dispose() {
    _search.removeListener(_onSearch);
    _query.dispose();
    _searching.dispose();
    _listing.dispose();
    super.dispose();
  }

  void _onSearch() {
    if (_query.text != _search.query) {
      // Хештег натиснули в розмові, а не набрали тут.
      _query.text = _search.query;
    }
    if (_search.place != _searchPlace) {
      _searchPlace = _search.place;
      if (_searchPlace != null) {
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (mounted) {
            _searching.requestFocus();
          }
        });
      }
    }
    setState(() {});
  }

  void _closeTopics() => _backToList(widget.chats.closeTopics);

  void _backToList(VoidCallback close) {
    close();
    // Аж коли список знову видно: доти фокуса він не бере.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _listing.requestFocus();
      }
    });
  }

  void _closeSearch() {
    _query.clear();
    widget.chats.closeSearch();
  }

  /// Enter у полі: перший зі знайдених.
  void _openFirst() {
    if (_search.chats.isNotEmpty) {
      widget.chats.openFoundChat(
        _search.chats.firstWhere(
          (FoundChat chat) => chat.known,
          orElse: () => _search.chats.first,
        ),
      );
    } else if (_search.messages.isNotEmpty) {
      widget.chats.openFound(_search.messages.first);
    }
  }

  @override
  Widget build(BuildContext context) {
    widget.chats.library.look(
      scale: MediaQuery.devicePixelRatioOf(context),
      calm: !Motion.of(context).stickers,
    );
    return FaceScope(
      faces: widget.chats.faces,
      child: LibraryScope(
        library: widget.chats.library,
        child: PeopleScope(
          people: widget.chats.people,
          child: Scaffold(
            body: SafeArea(
              child: ListenableBuilder(
                listenable: Listenable.merge(<Listenable>[
                  widget.chats,
                  widget.safety,
                ]),
                builder: (BuildContext context, Widget? child) => LayoutBuilder(
                  builder: (BuildContext context, BoxConstraints box) => Sparks(
                    child: MessageFocus(
                      chats: widget.chats,
                      child: _panes(context, box.biggest),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _panes(BuildContext context, Size size) {
    final Look look = Look.of(context);
    final OpenChat? open = widget.chats.open;
    final double listWidth = look.metric(Metric.windowListWidth);
    final double pair = listWidth + look.metric(Metric.windowChatMinWidth);
    final bool wide = size.width >= pair;
    // Стовпець папок — лише коли чат від нього не вужчає за свою межу; інакше папки стають рядком.
    final bool column =
        hasFolders(widget.chats) &&
        size.width >= pair + look.metric(Metric.windowFoldersWidth);
    // У вузькому вікні список виходить наперед і тоді, коли без нього не обійтись.
    final bool needsList =
        open == null || widget.chats.isAiming || widget.chats.looksFor;
    // Tab обходить частини по черзі: за самим розташуванням меню чату стояло б між кнопками
    // списку й самим списком (AUDIT.md U17).
    final Widget list = FocusTraversalGroup(
      key: _listPane,
      child: _list(context, size.height, strip: !column),
    );
    final Widget chat = FocusTraversalGroup(
      key: _chatPane,
      child: SlideSwitch(
        id: open,
        rank: open == null ? 0 : 1,
        moves: wide,
        // Секретний чат не лишається на екрані й на мить.
        keeps: open?.kind != ChatKind.secret,
        child: _chat(context, open, wide: wide),
      ),
    );
    return Stack(
      children: <Widget>[
        Positioned.fill(
          child: wide
              ? DesignView(
                  screen: DesignScreen.main,
                  pieces: PartPieces(<DesignNode, WidgetBuilder>{
                    if (column)
                      DesignNode.foldersColumn: (_) => FoldersColumn(
                        chats: widget.chats,
                        onEdit: widget.onFolders,
                      ),
                    DesignNode.listPane: (_) =>
                        SizedBox(width: listWidth, child: list),
                    DesignNode.chatPane: (_) => chat,
                  }),
                )
              : SlideSwitch(
                  id: needsList,
                  rank: needsList ? 0 : 1,
                  keeps: needsList || open.kind != ChatKind.secret,
                  child: Stack(
                    fit: StackFit.expand,
                    children: <Widget>[
                      _shown(list, visible: needsList),
                      _shown(chat, visible: !needsList),
                    ],
                  ),
                ),
        ),
        Positioned.fill(
          key: const ValueKey<String>('film'),
          child: FilmWindow(chats: widget.chats),
        ),
        // Поверх обох частин: фото займає все вікно.
        if (open != null)
          Positioned.fill(
            key: ObjectKey(open.pictures),
            child: PhotoView(chat: open),
          ),
        if (open != null)
          Positioned.fill(
            key: ValueKey<int>(open.chat),
            child: SecretKeyView(chat: open),
          ),
        if (open != null)
          Positioned.fill(
            key: ObjectKey(open.attachment),
            child: PhotoEditor(
              attachment: open.attachment,
              films: widget.chats.films,
            ),
          ),
        if (open != null)
          Positioned.fill(
            key: ObjectKey(open.duties),
            child: ChatSheets(chats: widget.chats, chat: open),
          ),
        Positioned.fill(
          key: const ValueKey<String>('acts'),
          child: ActSheets(chats: widget.chats),
        ),
        Positioned.fill(
          key: const ValueKey<String>('following'),
          child: FollowingSheet(following: widget.chats.following),
        ),
        Positioned.fill(
          key: const ValueKey<String>('once'),
          child: OnceView(once: widget.chats.once),
        ),
        if (_menuOpen)
          Positioned.fill(
            key: const ValueKey<String>('menu'),
            child: MainMenu(
              account: widget.account,
              people: widget.chats.people,
              link: widget.link,
              entries: widget.menu,
              onClose: () => setState(() => _menuOpen = false),
            ),
          ),
      ],
    );
  }

  static Widget _shown(Widget pane, {required bool visible}) =>
      Visibility(visible: visible, maintainState: true, child: pane);

  Widget _chat(BuildContext context, OpenChat? open, {required bool wide}) =>
      open == null
      ? Stack(
          fit: StackFit.expand,
          children: <Widget>[
            const ChatBack(),
            Center(
              child: ServicePill(AppLocalizations.of(context).chatNothingOpen),
            ),
          ],
        )
      : ChatView(
          key: ObjectKey(open),
          chats: widget.chats,
          chat: open,
          calls: widget.calls,
          onActive: widget.onActive,
          onSoftEraseClosed: widget.softErase && !_softClosed
              ? () => setState(() => _softClosed = true)
              : null,
          onBack: wide ? null : widget.chats.closeChat,
        );

  /// Новий вхід чужим лишитись не мусить: рядок не закрити, доки людина не скаже, чий він
  /// (<https://core.telegram.org/api/auth#confirming-login>).
  Notice _newLogin(AppLocalizations l10n, Device device) {
    final Safety safety = widget.safety;
    final bool busy = safety.isAskingDevices;
    return Notice(
      text: <String>[
        newLoginText(l10n, device),
        ?devicesTroubleText(l10n, safety.devicesTrouble),
      ].join('\n'),
      urgent: true,
      must: true,
      actions: <Widget>[
        TextButton(
          onPressed: busy ? null : () => safety.confirmDevice(device),
          child: Text(l10n.deviceItWasMe),
        ),
        FilledButton(
          onPressed: busy ? null : () => safety.endDevice(device),
          child: Text(l10n.deviceNotMe),
        ),
      ],
    );
  }

  Widget _list(BuildContext context, double height, {required bool strip}) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Safety safety = widget.safety;
    final List<Notice> notices = <Notice>[
      if (safety.newLogins.firstOrNull case final Device device)
        _newLogin(l10n, device),
      if (widget.failedAttempts > 0 && !_attemptsClosed)
        Notice(
          text: l10n.sessionFailedAttempts(widget.failedAttempts),
          urgent: true,
          onClose: () => setState(() => _attemptsClosed = true),
        ),
      if (widget.secretsLost && !_lostClosed)
        Notice(
          text: l10n.warningSecretsLost,
          urgent: true,
          onClose: () => setState(() => _lostClosed = true),
        ),
      // Слово самого Telegram: показати його — умова API.
      for (final NoticeArrived notice in widget.chats.notices)
        Notice(
          text: notice.text,
          must: true,
          onClose: () => widget.chats.closeNotice(notice),
        ),
      if (widget.chats.rowTrouble ?? widget.chats.folderTrouble
          case final ChatRefusal trouble)
        Notice(
          text: refusalText(l10n, trouble),
          urgent: true,
          onClose: widget.chats.forgetTrouble,
        ),
      if (safety.remindsCloudPassword)
        Notice(
          text: l10n.twoFactorMissing,
          onClose: safety.remindLater,
          closeTip: l10n.twoFactorLater,
        ),
    ];
    final List<Widget> strips = <Widget>[
      if (widget.chats.forwarding case final Forwarding what
          when widget.chats.isAiming)
        SpreadBar(
          // Інше пересилають — інший і вигляд.
          key: ObjectKey(what),
          chats: widget.chats,
          what: what,
        ),
      if (notices.isNotEmpty)
        NoticeStrip(notices: notices, maxHeight: height / 4),
    ];
    return Stack(
      children: <Widget>[
        Positioned.fill(
          child: DesignView(
            screen: DesignScreen.list,
            pieces: PartPieces(<DesignNode, WidgetBuilder>{
              // Тло — тут, а не в дереві: на нього зважає перевірка контрасту.
              DesignNode.listHeader: (_) => Material(
                color: look.color(ColorRole.headerBg),
                child: SizedBox(
                  height: look.grown(context, Metric.windowHeaderHeight),
                  child:
                      widget.chats.picks.isOn && widget.chats.forwarding == null
                      ? PickBar(
                          title: l10n.actPicked(widget.chats.picks.count),
                          actions: bound(
                            chatActs,
                            l10n,
                            pickedChats(widget.chats),
                          ),
                          onClose: widget.chats.picks.stop,
                        )
                      : _header(l10n, look),
                ),
              ),
              if (strips.isNotEmpty)
                DesignNode.notices: (_) => Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: strips,
                ),
              if (strip && hasFolders(widget.chats) && !_search.isOpen)
                DesignNode.foldersStrip: (_) =>
                    FoldersStrip(chats: widget.chats, onEdit: widget.onFolders),
              DesignNode.chatList: (_) => _rows(),
            }),
          ),
        ),
        if (widget.link != LinkState.online)
          // Крізь неї можна натиснути чат, який вона закрила.
          Positioned(
            left: 8,
            right: 8,
            bottom: 8,
            child: IgnorePointer(
              child: Align(
                alignment: Alignment.bottomLeft,
                child: _LinkPill(widget.link),
              ),
            ),
          ),
      ],
    );
  }

  /// Список чатів, а поверх нього — теми чи знайдене: сам він свого місця не губить.
  Widget _rows() {
    final Topics? topics = widget.chats.topics;
    final Hoard? hoard = widget.chats.hoard;
    final bool found = _search.isOpen;
    final ChatPlace place = widget.chats.place;
    final int folder = widget.chats.folders.folders.indexWhere(
      (Folder folder) => folder.id == place.folder,
    );
    return SlideSwitch(
      id: (place, topics, hoard, found),
      // Папки — в тому порядку, у якому стоять; теми — глибше за них, а пошук — над усім.
      rank: found
          ? 1 << 17
          : topics == null && hoard == null
          ? folder
          : 1 << 16,
      child: Stack(
        fit: StackFit.expand,
        children: <Widget>[
          _shown(
            ChatListView(
              key: ValueKey<ChatPlace>(widget.chats.place),
              chats: widget.chats,
              focus: _listing,
            ),
            visible: !found && topics == null && hoard == null,
          ),
          if (topics != null)
            _shown(
              TopicsView(
                key: ObjectKey(topics),
                chats: widget.chats,
                topics: topics,
                onBack: _closeTopics,
              ),
              visible: !found,
            ),
          if (hoard != null)
            _shown(
              HoardView(
                key: ObjectKey(hoard),
                chats: widget.chats,
                hoard: hoard,
                onBack: () => _backToList(widget.chats.closeHoard),
              ),
              visible: !found,
            ),
          if (found) SearchView(chats: widget.chats, rows: _found),
        ],
      ),
    );
  }

  Widget _header(AppLocalizations l10n, Look look) => DesignView(
    screen: DesignScreen.listHeader,
    pieces: PartPieces(
      <DesignNode, WidgetBuilder>{
        DesignNode.searchField: (_) => SearchField(
          controller: _query,
          focusNode: _searching,
          closes: _search.isOpen,
          onChanged: () {
            // Введене через IME інакше лишилось би непоміченим (AUDIT.md D45).
            widget.onActive();
            _search.type(_query.text);
          },
          onSubmitted: _openFirst,
          onDown: () => _found.currentState?.takeFocus(),
          onClose: _closeSearch,
        ),
      },
      texts: <DesignField, String>{DesignField.account: widget.account},
      flags: <DesignFlag>{if (widget.warnings > 0) DesignFlag.hasWarnings},
      actions: <DesignAction, PieceAction>{
        DesignAction.openMenu: PieceAction(
          icon: AppIcon.menu,
          tip: l10n.menuOpen,
          dot: widget.menu.any((MainMenuEntry entry) => entry.dot),
          run: () => setState(() => _menuOpen = true),
        ),
        DesignAction.openSecurity: PieceAction(
          icon: AppIcon.twoStep,
          tip: l10n.securityOpen(widget.warnings),
          run: widget.onSecurity,
        ),
        DesignAction.lock: PieceAction(
          icon: AppIcon.lock,
          tip: l10n.sessionLock,
          run: widget.onLock,
        ),
      },
    ),
  );
}

/// Немає зв'язку: рядок у кутку списку, як у зразка.
class _LinkPill extends StatelessWidget {
  const _LinkPill(this.link);

  final LinkState link;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: look.color(ColorRole.windowBg),
        borderRadius: BorderRadius.circular(18),
        boxShadow: <BoxShadow>[
          BoxShadow(color: look.color(ColorRole.shadow), blurRadius: 4),
        ],
      ),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(10, 8, 14, 8),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          spacing: 8,
          children: <Widget>[
            const ExcludeSemantics(
              child: SizedBox.square(
                dimension: 16,
                child: CircularProgressIndicator(strokeWidth: 2),
              ),
            ),
            Flexible(
              child: Text(
                linkText(AppLocalizations.of(context), link),
                style: look.text(TextRole.body, ColorRole.windowSubFg),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

String linkText(AppLocalizations l10n, LinkState link) => switch (link) {
  LinkState.off => l10n.linkOff,
  LinkState.connecting => l10n.linkConnecting,
  LinkState.online => l10n.linkOnline,
};
