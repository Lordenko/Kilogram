import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import '../widgets/countdown.dart';
import '../widgets/screen_body.dart';
import 'chat_texts.dart';

/// Пристрої, з яких увійшли в акаунт.
class DevicesView extends StatefulWidget {
  const DevicesView({required this.safety, required this.onBack, super.key});

  final Safety safety;
  final VoidCallback onBack;

  @override
  State<DevicesView> createState() => _DevicesViewState();
}

class _DevicesViewState extends State<DevicesView> {
  /// Сеанс, який просять завершити; потрібна друга згода.
  int? _ending;
  bool _endingOthers = false;

  @override
  void initState() {
    super.initState();
    widget.safety.showDevices();
  }

  void _ask({int? ending, bool others = false}) => setState(() {
    _ending = ending;
    _endingOthers = others;
  });

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.safety,
    builder: (BuildContext context, Widget? child) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      final Safety safety = widget.safety;
      final List<Device>? devices = safety.devices;
      final bool busy = safety.isAskingDevices;
      final bool hasOthers =
          devices?.any((Device device) => !device.current) ?? false;
      return ScreenBody(
        children: <Widget>[
          ScreenTitle(l10n.devicesTitle),
          if (devicesTroubleText(l10n, safety.devicesTrouble)
              case final String text)
            ErrorNote(text),
          if (busy || (devices == null && safety.devicesTrouble == null))
            const LinearProgressIndicator(),
          for (final Device device in devices ?? const <Device>[])
            _card(l10n, device, busy: busy),
          if (hasOthers) const Divider(),
          if (hasOthers && _endingOthers)
            ..._confirm(
              l10n,
              question: l10n.deviceEndOthersConfirm,
              action: l10n.deviceEndOthers,
              onConfirmed: busy ? null : safety.endOtherDevices,
            )
          else if (hasOthers)
            OutlinedButton(
              onPressed: busy ? null : () => _ask(others: true),
              child: Text(l10n.deviceEndOthers),
            ),
          OutlinedButton(
            onPressed: widget.onBack,
            child: Text(l10n.actionBack),
          ),
        ],
      );
    },
  );

  Widget _card(AppLocalizations l10n, Device device, {required bool busy}) {
    final TextTheme text = Theme.of(context).textTheme;
    final Safety safety = widget.safety;
    final List<String> lines = <String>[
      _joined(<String>[device.app, device.system]),
      _joined(<String>[device.place, device.address]),
      if (!device.current) l10n.deviceSeen(_when(device.seen)),
      if (device.half) l10n.deviceHalf,
    ];
    return Card(
      key: ValueKey<int>(device.id),
      child: Padding(
        padding: const EdgeInsets.all(screenGap),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: screenGap / 4,
          children: <Widget>[
            Text(deviceName(device), style: text.titleMedium),
            if (device.current)
              Text(l10n.deviceCurrent, style: text.labelLarge),
            if (device.unconfirmed && !device.current)
              ErrorNote(l10n.deviceUnconfirmed),
            for (final String line in lines)
              if (line.isNotEmpty) Text(line),
            if (!device.current && _ending == device.id)
              ..._confirm(
                l10n,
                question: l10n.deviceEndConfirm(deviceName(device)),
                action: l10n.deviceEnd,
                onConfirmed: busy ? null : () => safety.endDevice(device),
              )
            else if (!device.current)
              Wrap(
                spacing: screenGap / 2,
                runSpacing: screenGap / 2,
                children: <Widget>[
                  if (device.unconfirmed)
                    FilledButton(
                      onPressed: busy
                          ? null
                          : () => safety.confirmDevice(device),
                      child: Text(l10n.deviceItWasMe),
                    ),
                  TextButton(
                    onPressed: busy ? null : () => _ask(ending: device.id),
                    child: Text(l10n.deviceEnd),
                  ),
                ],
              ),
          ],
        ),
      ),
    );
  }

  List<Widget> _confirm(
    AppLocalizations l10n, {
    required String question,
    required String action,
    required VoidCallback? onConfirmed,
  }) => <Widget>[
    ErrorNote(question),
    Wrap(
      alignment: WrapAlignment.center,
      spacing: screenGap / 2,
      runSpacing: screenGap / 2,
      children: <Widget>[
        TextButton(onPressed: _ask, child: Text(l10n.actionCancel)),
        FilledButton(
          onPressed: onConfirmed == null
              ? null
              : () {
                  _ask();
                  onConfirmed();
                },
          child: Text(action),
        ),
      ],
    ),
  ];

  static String _when(int seen) => '${dateText(seen)} ${clockText(seen)}';
}

String _joined(List<String> parts) =>
    parts.where((String part) => part.isNotEmpty).join(', ');

/// Назва пристрою, а без неї — застосунок.
String deviceName(Device device) =>
    device.name.isEmpty ? device.app : device.name;

const int _nameMost = 40;

/// Новий вхід, якого ніхто не підтвердив: де й з чого. Місце й адресу каже сервер, а назву — сам
/// той, хто ввійшов: вона остання й коротка, щоб не заступила решти.
String newLoginText(AppLocalizations l10n, Device device) {
  final Characters name = deviceName(device).characters;
  return l10n.deviceNewLogin(
    _joined(<String>[
      device.place,
      device.address,
      if (name.length > _nameMost) '${name.take(_nameMost)}…' else '$name',
    ]),
  );
}

/// `null` — усе гаразд.
String? devicesTroubleText(AppLocalizations l10n, DevicesRefused? trouble) =>
    switch (trouble) {
      null => null,
      DevicesRefused(reason: DeviceFailure.offline) => l10n.loginFailedOffline,
      DevicesRefused(reason: DeviceFailure.tooFresh) =>
        l10n.deviceFailedTooFresh,
      DevicesRefused(reason: DeviceFailure.tooMany, :final Duration wait)
          when wait > Duration.zero =>
        l10n.deviceFailedTooMany(durationText(wait.inSeconds)),
      DevicesRefused(reason: DeviceFailure.tooMany) => l10n.loginFailedTooMany,
      DevicesRefused(reason: DeviceFailure.other) => l10n.loginFailedOther,
    };
