import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/design_view.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/chat_back.dart';
import '../design/parts/service_pill.dart';
import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import '../widgets/closable_note.dart';
import '../widgets/screen_body.dart';
import 'chat_list_view.dart';
import 'chat_view.dart';
import 'devices_view.dart';
import 'main_menu.dart';
import 'once_view.dart';
import 'photo_view.dart';
import 'secret_key_view.dart';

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

  @override
  Widget build(BuildContext context) => Scaffold(
    body: SafeArea(
      child: ListenableBuilder(
        listenable: Listenable.merge(<Listenable>[widget.chats, widget.safety]),
        builder: (BuildContext context, Widget? child) => LayoutBuilder(
          builder: (BuildContext context, BoxConstraints box) =>
              _panes(context, box.biggest),
        ),
      ),
    ),
  );

  Widget _panes(BuildContext context, Size size) {
    final Look look = Look.of(context);
    final OpenChat? open = widget.chats.open;
    final double listWidth = look.metric(Metric.windowListWidth);
    final bool wide =
        size.width >= listWidth + look.metric(Metric.windowChatMinWidth);
    // Tab обходить частини по черзі: за самим розташуванням меню чату стояло б між кнопками
    // списку й самим списком (AUDIT.md U17).
    final Widget list = FocusTraversalGroup(
      key: _listPane,
      child: _list(context, size.height),
    );
    final Widget chat = FocusTraversalGroup(
      key: _chatPane,
      child: _chat(context, open, wide: wide),
    );
    return Stack(
      children: <Widget>[
        Positioned.fill(
          child: wide
              ? DesignView(
                  screen: DesignScreen.main,
                  pieces: PartPieces(<DesignNode, WidgetBuilder>{
                    DesignNode.listPane: (_) =>
                        SizedBox(width: listWidth, child: list),
                    DesignNode.chatPane: (_) => chat,
                  }),
                )
              : Stack(
                  fit: StackFit.expand,
                  children: <Widget>[
                    _shown(list, visible: open == null),
                    _shown(chat, visible: open != null),
                  ],
                ),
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
        Positioned.fill(
          key: const ValueKey<String>('once'),
          child: OnceView(once: widget.chats.once),
        ),
        if (_menuOpen)
          Positioned.fill(
            key: const ValueKey<String>('menu'),
            child: MainMenu(
              account: widget.account,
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
  Widget _newLogin(AppLocalizations l10n, Device device) {
    final Safety safety = widget.safety;
    final bool busy = safety.isAskingDevices;
    final String? trouble = devicesTroubleText(l10n, safety.devicesTrouble);
    return Padding(
      padding: const EdgeInsets.fromLTRB(0, 8, 8, 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 8,
        children: <Widget>[
          ErrorNote(newLoginText(l10n, device)),
          if (trouble != null) ErrorNote(trouble),
          Wrap(
            alignment: WrapAlignment.center,
            spacing: 8,
            runSpacing: 8,
            children: <Widget>[
              TextButton(
                onPressed: busy ? null : () => safety.confirmDevice(device),
                child: Text(l10n.deviceItWasMe),
              ),
              FilledButton(
                onPressed: busy ? null : () => safety.endDevice(device),
                child: Text(l10n.deviceNotMe),
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _list(BuildContext context, double height) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Safety safety = widget.safety;
    final List<Widget> notes = <Widget>[
      if (safety.newLogins.firstOrNull case final Device device)
        _newLogin(l10n, device),
      if (widget.failedAttempts > 0 && !_attemptsClosed)
        ClosableNote(
          l10n.sessionFailedAttempts(widget.failedAttempts),
          onClose: () => setState(() => _attemptsClosed = true),
        ),
      if (widget.secretsLost && !_lostClosed)
        ClosableNote(
          l10n.warningSecretsLost,
          onClose: () => setState(() => _lostClosed = true),
        ),
      if (safety.remindsCloudPassword)
        ClosableNote(
          l10n.twoFactorMissing,
          onClose: safety.remindLater,
          tooltip: l10n.twoFactorLater,
        ),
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
                  child: _header(l10n, look),
                ),
              ),
              if (notes.isNotEmpty)
                // Не більше за третину: у малому вікні з великим шрифтом витіснило б сам список.
                DesignNode.notices: (_) => ConstrainedBox(
                  constraints: BoxConstraints(maxHeight: height / 3),
                  child: SingleChildScrollView(
                    padding: const EdgeInsets.only(left: 8),
                    child: Column(children: notes),
                  ),
                ),
              DesignNode.chatList: (_) => ChatListView(chats: widget.chats),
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

  Widget _header(AppLocalizations l10n, Look look) => DesignView(
    screen: DesignScreen.listHeader,
    pieces: PartPieces(
      <DesignNode, WidgetBuilder>{
        // Поле пошуку приносить потік чатів (F310).
        DesignNode.searchField: (_) => Text(
          l10n.chatsTitle,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: look.text(TextRole.headerTitle, ColorRole.headerTitle),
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
