import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../system/system_settings.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';

/// Проксі: посилання, перемикач і чи є через нього зв'язок. Відкривається і до входу: без проксі в
/// Telegram, буває, й не ввійти.
class ProxyPage extends StatefulWidget {
  const ProxyPage({
    required this.settings,
    required this.link,
    required this.onActive,
    required this.onBack,
    super.key,
  });

  final SystemSettings settings;
  final LinkState link;
  final VoidCallback onActive;
  final VoidCallback onBack;

  @override
  State<ProxyPage> createState() => _ProxyPageState();
}

class _ProxyPageState extends State<ProxyPage> {
  final TextEditingController _text = TextEditingController();

  @override
  void initState() {
    super.initState();
    widget.settings.forgetFailure();
    _text.addListener(_rebuild);
    widget.settings.addListener(_onSettings);
  }

  @override
  void dispose() {
    widget.settings.removeListener(_onSettings);
    _text.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  /// Посилання прийнято: у полі воно вже не потрібне.
  bool _sent = false;

  void _onSettings() {
    final SystemSettings settings = widget.settings;
    if (_sent && !settings.isSavingProxy) {
      _sent = false;
      if (settings.proxyFailure == null) {
        _text.clear();
      }
    }
    _rebuild();
  }

  bool get _canSave =>
      !widget.settings.isSavingProxy && _text.text.trim().isNotEmpty;

  void _save() {
    if (_canSave) {
      _sent = true;
      widget.settings.setProxy(_text.text.trim());
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final SystemSettings settings = widget.settings;
    final bool free = !settings.isSavingProxy;
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.proxyTitle),
        Text(l10n.proxyIntro, textAlign: TextAlign.center),
        if (settings.proxy case final ProxyServer proxy) ...<Widget>[
          SwitchListTile(
            title: Text(l10n.proxyServer(proxy.host, proxy.port)),
            subtitle: Text(
              !proxy.on
                  ? l10n.proxyOff
                  : widget.link == LinkState.online
                  ? l10n.proxyOnline
                  : l10n.proxyConnecting,
            ),
            value: proxy.on,
            onChanged: free ? (bool on) => settings.useProxy(on: on) : null,
          ),
          TextButton(
            onPressed: free ? settings.forgetProxy : null,
            child: Text(l10n.proxyForget),
          ),
        ],
        EntryField(
          controller: _text,
          label: l10n.proxyLinkLabel,
          helperText: l10n.proxyLinkHint,
          maxLength: proxyLinkMax,
          keyboardType: TextInputType.url,
          enabled: free,
          onChanged: widget.onActive,
          onSubmitted: _save,
        ),
        if (settings.proxyFailure case final ProxyFailure failure)
          ErrorNote(switch (failure) {
            ProxyFailure.link => l10n.proxyBadLink,
            ProxyFailure.other => l10n.proxyFailed,
          }),
        FilledButton(
          onPressed: _canSave ? _save : null,
          child: Text(l10n.proxyConnect),
        ),
        Text(
          l10n.proxyCalls,
          style: Theme.of(context).textTheme.bodySmall,
          textAlign: TextAlign.center,
        ),
        OutlinedButton(onPressed: widget.onBack, child: Text(l10n.actionBack)),
      ],
    );
  }
}

/// Що показувати про нове повідомлення поза вікном. Тексту повідомлення не показує жоден вибір.
class NotifyPage extends StatefulWidget {
  const NotifyPage({required this.settings, required this.onBack, super.key});

  final SystemSettings settings;
  final VoidCallback onBack;

  @override
  State<NotifyPage> createState() => _NotifyPageState();
}

class _NotifyPageState extends State<NotifyPage> {
  /// Імена — лише після окремої згоди.
  bool _confirms = false;

  void _choose(NotifyMode mode) {
    final SystemSettings settings = widget.settings;
    setState(() {
      _confirms =
          mode == NotifyMode.names && settings.shownNotify != NotifyMode.names;
    });
    if (!_confirms) {
      settings.setNotify(mode);
    }
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.settings,
    builder: (BuildContext context, Widget? child) => _screen(context),
  );

  Widget _screen(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final SystemSettings settings = widget.settings;
    final bool ready = settings.notify != null;
    final NotifyMode shown = _confirms
        ? NotifyMode.names
        : settings.shownNotify;
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.notifyTitle),
        Text(l10n.notifyIntro, textAlign: TextAlign.center),
        RadioGroup<NotifyMode>(
          groupValue: shown,
          onChanged: (NotifyMode? mode) {
            if (mode != null && ready) {
              _choose(mode);
            }
          },
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              for (final (NotifyMode mode, String title, String hint)
                  in <(NotifyMode, String, String)>[
                    (NotifyMode.plain, l10n.notifyPlain, l10n.notifyPlainHint),
                    (NotifyMode.names, l10n.notifyNames, l10n.notifyNamesHint),
                    (NotifyMode.off, l10n.notifyOff, l10n.notifyOffHint),
                  ])
                RadioListTile<NotifyMode>(
                  value: mode,
                  enabled: ready,
                  title: Text(title),
                  subtitle: Text(hint),
                ),
            ],
          ),
        ),
        if (_confirms) ...<Widget>[
          ErrorNote(l10n.notifyNamesConfirm),
          Wrap(
            alignment: WrapAlignment.center,
            spacing: screenGap / 2,
            runSpacing: screenGap / 2,
            children: <Widget>[
              TextButton(
                onPressed: () => setState(() => _confirms = false),
                child: Text(l10n.actionCancel),
              ),
              FilledButton(
                onPressed: ready
                    ? () {
                        setState(() => _confirms = false);
                        settings.setNotify(NotifyMode.names);
                      }
                    : null,
                child: Text(l10n.panicErasesEnable),
              ),
            ],
          ),
        ],
        OutlinedButton(onPressed: widget.onBack, child: Text(l10n.actionBack)),
      ],
    );
  }
}

/// Хто бачить «востаннє в мережі» і час прочитання. Правила діють на сервері, для всіх пристроїв.
class PrivacyPage extends StatefulWidget {
  const PrivacyPage({required this.settings, required this.onBack, super.key});

  final SystemSettings settings;
  final VoidCallback onBack;

  @override
  State<PrivacyPage> createState() => _PrivacyPageState();
}

class _PrivacyPageState extends State<PrivacyPage> {
  @override
  void initState() {
    super.initState();
    widget.settings.showPrivacy();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.settings,
    builder: (BuildContext context, Widget? child) => _screen(context),
  );

  Widget _screen(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final SystemSettings settings = widget.settings;
    final bool ready = !settings.isAskingPrivacy;
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.privacyTitle),
        Text(l10n.privacyIntro, textAlign: TextAlign.center),
        if (settings.privacyFailure case final PrivacyFailure failure)
          ErrorNote(switch (failure) {
            PrivacyFailure.offline => l10n.privacyOffline,
            PrivacyFailure.tooMany => l10n.privacyTooMany,
            PrivacyFailure.other => l10n.privacyFailed,
          }),
        if (!ready) const LinearProgressIndicator(),
        if (settings.privacy case final AccountPrivacy now)
          ..._choices(context, l10n, now, ready: ready),
        OutlinedButton(onPressed: widget.onBack, child: Text(l10n.actionBack)),
      ],
    );
  }

  List<Widget> _choices(
    BuildContext context,
    AppLocalizations l10n,
    AccountPrivacy now, {
    required bool ready,
  }) {
    final SystemSettings settings = widget.settings;
    // Час прочитання Telegram ховає від тих, хто не бачить «востаннє»: коли бачать усі, ховати його
    // нема від кого. Увімкнене вимкнути можна завжди.
    final bool hides =
        now.lastSeen != LastSeen.everybody ||
        now.hasExceptions ||
        now.hidesRead;
    return <Widget>[
      Text(
        l10n.privacyLastSeen,
        style: Theme.of(context).textTheme.titleMedium,
        textAlign: TextAlign.center,
      ),
      RadioGroup<LastSeen>(
        groupValue: now.lastSeen,
        onChanged: (LastSeen? seen) {
          if (seen != null && ready) {
            settings.setLastSeen(seen);
          }
        },
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            for (final (LastSeen seen, String title) in <(LastSeen, String)>[
              (LastSeen.everybody, l10n.privacyEverybody),
              (LastSeen.contacts, l10n.privacyContacts),
              (LastSeen.nobody, l10n.privacyNobody),
            ])
              RadioListTile<LastSeen>(
                value: seen,
                enabled: ready,
                title: Text(title),
              ),
          ],
        ),
      ),
      if (now.hasExceptions)
        Text(l10n.privacyExceptions, textAlign: TextAlign.center),
      SwitchListTile(
        title: Text(l10n.privacyHideRead),
        subtitle: Text(l10n.privacyHideReadHint),
        value: now.hidesRead,
        onChanged: ready && hides
            ? (bool hide) => settings.hideRead(hide: hide)
            : null,
      ),
    ];
  }
}
