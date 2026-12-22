import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'chat_list_view.dart';
import 'chat_view.dart';
import 'once_view.dart';
import 'photo_view.dart';

/// Головний екран: список чатів і відкритий чат. Широке вікно показує обидва, вузьке — один.
class ChatsView extends StatefulWidget {
  const ChatsView({
    required this.chats,
    required this.link,
    required this.failedAttempts,
    required this.warnings,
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
  final LinkState link;

  /// Невдалі спроби входу до цього; 0 — не було чи вже закрито.
  final int failedAttempts;

  /// Скільки попереджень на екрані «Безпека».
  final int warnings;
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

  @override
  Widget build(BuildContext context) => Scaffold(
    body: SafeArea(
      child: ListenableBuilder(
        listenable: widget.chats,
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
                  onBack: wide ? null : widget.chats.closeChat,
                ),
        ),
        // Поверх обох частин: фото займає все вікно.
        if (open != null)
          Positioned.fill(
            key: ObjectKey(open.pictures),
            child: PhotoView(chat: open),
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
      child: SizedBox(width: width, child: child),
    ),
  );

  Widget _list(BuildContext context, double height) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final TextTheme text = Theme.of(context).textTheme;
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
                tooltip: l10n.accountOpen,
                icon: const Icon(Icons.account_circle_outlined),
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
        if (widget.failedAttempts > 0 && !_attemptsClosed)
          // Не більше за третину: у малому вікні з великим шрифтом витіснило б сам список.
          ConstrainedBox(
            constraints: BoxConstraints(maxHeight: height / 3),
            child: SingleChildScrollView(
              child: Row(
                children: <Widget>[
                  Expanded(
                    child: ErrorNote(
                      l10n.sessionFailedAttempts(widget.failedAttempts),
                    ),
                  ),
                  IconButton(
                    onPressed: () => setState(() => _attemptsClosed = true),
                    tooltip: l10n.actionClose,
                    icon: const Icon(Icons.close),
                  ),
                ],
              ),
            ),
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
