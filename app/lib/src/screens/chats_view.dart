import 'package:material_ui/material_ui.dart';

import '../accounts/accounts.dart';
import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import '../widgets/closable_note.dart';
import '../widgets/screen_body.dart';
import 'chat_list_view.dart';
import 'chat_view.dart';
import 'devices_view.dart';
import 'once_view.dart';
import 'photo_view.dart';
import 'secret_key_view.dart';

/// Головний екран: список чатів і відкритий чат. Широке вікно показує обидва, вузьке — один.
class ChatsView extends StatefulWidget {
  const ChatsView({
    required this.chats,
    required this.safety,
    required this.accounts,
    required this.link,
    required this.failedAttempts,
    required this.warnings,
    required this.softErase,
    required this.secretsLost,
    required this.onActive,
    required this.onLock,
    required this.onSecurity,
    required this.onAccount,
    required this.calls,
    super.key,
  });

  /// Від якої ширини видно обидві частини.
  static const double wide = 720;

  final Chats chats;

  /// Нові входи й хмарний пароль.
  final Safety safety;

  /// Акаунти, яких на екрані немає.
  final Accounts accounts;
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
  final VoidCallback onAccount;
  final CallShow calls;

  @override
  State<ChatsView> createState() => _ChatsViewState();
}

class _ChatsViewState extends State<ChatsView> {
  static const double _listWidth = 320;

  /// Власник закрив повідомлення про невдалі спроби.
  bool _attemptsClosed = false;

  /// Так само — про секретні чати: сказаного раз досить до наступного входу, а далі про це каже
  /// екран «Безпека».
  bool _lostClosed = false;
  bool _softClosed = false;

  @override
  Widget build(BuildContext context) => Scaffold(
    body: SafeArea(
      child: ListenableBuilder(
        listenable: Listenable.merge(<Listenable>[
          widget.chats,
          widget.safety,
          widget.accounts,
        ]),
        builder: (BuildContext context, Widget? child) => LayoutBuilder(
          builder: (BuildContext context, BoxConstraints box) =>
              _panes(context, box.biggest),
        ),
      ),
    ),
  );

  Widget _panes(BuildContext context, Size size) {
    final double width = size.width;
    final OpenChat? open = widget.chats.open;
    final bool wide = width >= ChatsView.wide;
    // Обидві частини — завжди в дереві: зміна ширини чи «назад» не губить ні місця в списку, ні
    // набраного.
    return Stack(
      children: <Widget>[
        _pane(
          left: 0,
          width: wide ? _listWidth : width,
          visible: wide || open == null,
          child: _list(context, size.height),
        ),
        if (wide)
          const Positioned(
            left: _listWidth,
            top: 0,
            bottom: 0,
            child: VerticalDivider(width: 1),
          ),
        _pane(
          key: const ValueKey<String>('chat'),
          left: wide ? _listWidth + 1 : 0,
          width: wide ? width - _listWidth - 1 : width,
          visible: wide || open != null,
          child: open == null
              ? Center(
                  child: Text(AppLocalizations.of(context).chatNothingOpen),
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
      ],
    );
  }

  static Widget _pane({
    required double left,
    required double width,
    required bool visible,
    required Widget child,
    Key? key,
  }) => Positioned(
    key: key,
    left: left,
    width: width,
    top: 0,
    bottom: 0,
    child: Visibility(
      visible: visible,
      maintainState: true,
      // Tab обходить частини по черзі: за самим розташуванням меню чату стояло б між кнопками
      // списку й самим списком (AUDIT.md U17).
      child: FocusTraversalGroup(
        child: SizedBox(width: width, child: child),
      ),
    ),
  );

  /// Новий вхід чужим лишитись не мусить: рядок не закрити, доки людина не скаже, чий він
  /// (<https://core.telegram.org/api/auth#confirming-login>).
  Widget _newLogin(AppLocalizations l10n, Device device) {
    final Safety safety = widget.safety;
    final bool busy = safety.isAskingDevices;
    final String? trouble = devicesTroubleText(l10n, safety.devicesTrouble);
    return Padding(
      padding: const EdgeInsets.all(8),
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
    final TextTheme text = Theme.of(context).textTheme;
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
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Padding(
          padding: const EdgeInsets.all(8),
          child: Row(
            children: <Widget>[
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    Text(
                      l10n.chatsTitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: text.titleMedium,
                    ),
                    Text(
                      linkText(l10n, widget.link),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: text.bodySmall,
                    ),
                  ],
                ),
              ),
              IconButton(
                onPressed: widget.onAccount,
                tooltip: l10n.accountOpen(widget.accounts.unreadElsewhere),
                icon: Badge.count(
                  count: widget.accounts.unreadElsewhere,
                  isLabelVisible: widget.accounts.unreadElsewhere > 0,
                  child: Icon(
                    widget.accounts.alertElsewhere
                        ? Icons.notification_important_outlined
                        : Icons.account_circle_outlined,
                  ),
                ),
              ),
              IconButton(
                onPressed: widget.onSecurity,
                tooltip: l10n.securityOpen(widget.warnings),
                icon: Icon(
                  widget.warnings == 0
                      ? Icons.shield_outlined
                      : Icons.gpp_maybe_outlined,
                ),
              ),
              IconButton(
                onPressed: widget.onLock,
                tooltip: l10n.sessionLock,
                icon: const Icon(Icons.lock_outline),
              ),
            ],
          ),
        ),
        const Divider(height: 1),
        if (notes.isNotEmpty)
          // Не більше за третину: у малому вікні з великим шрифтом витіснило б сам список.
          ConstrainedBox(
            constraints: BoxConstraints(maxHeight: height / 3),
            child: SingleChildScrollView(child: Column(children: notes)),
          ),
        Expanded(child: ChatListView(chats: widget.chats)),
      ],
    );
  }
}

String linkText(AppLocalizations l10n, LinkState link) => switch (link) {
  LinkState.off => l10n.linkOff,
  LinkState.connecting => l10n.linkConnecting,
  LinkState.online => l10n.linkOnline,
};
