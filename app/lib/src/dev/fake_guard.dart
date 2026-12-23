import 'dart:async';

import '../core/core_client.dart';

/// Екран безпеки фейкового ядра: паролі, межа спроб, пристрої.
class FakeGuard {
  FakeGuard(this._tell, this._delay);

  final void Function(CoreEvent event) _tell;
  final Duration _delay;

  int _eraseAfter = 0;
  bool _reminds = true;
  late List<Device> _devices = <Device>[
    Device(
      id: 0,
      current: true,
      name: 'Arch Linux',
      app: 'Kilogram 0.1',
      system: 'Linux',
      place: 'Kyiv, Ukraine',
      address: '192.0.2.7',
      seen: _now,
    ),
    Device(
      id: 1,
      unconfirmed: true,
      name: 'Pixel 9',
      app: 'Telegram Android 12.1',
      system: 'Android 16',
      place: 'Lviv, Ukraine',
      address: '198.51.100.4',
      seen: _now - 90,
    ),
    Device(
      id: 2,
      name: 'iPad',
      app: 'Telegram iOS 12.0',
      system: 'iPadOS 20.1',
      place: 'Kyiv, Ukraine',
      address: '192.0.2.9',
      seen: _now - 86400,
    ),
  ];

  static int get _now => DateTime.now().millisecondsSinceEpoch ~/ 1000;

  void greet({required bool account}) {
    _tell(EraseAfterChanged(_eraseAfter));
    if (account) {
      show();
      _tellTwoFactor();
    }
  }

  /// Відповідь на дію з паролем; [then] — що зробити, коли він правильний.
  // Перший аргумент — відповідь на питання, названа в самому виклику.
  // ignore: avoid_positional_boolean_parameters
  void check(bool right, GuardDeed deed, {void Function()? then}) {
    unawaited(
      Future<void>.delayed(_delay, () {
        if (right) {
          then?.call();
        }
        _tell(
          right
              ? GuardSucceeded(deed)
              : const GuardRefused(GuardFailure.wrongPassword),
        );
      }),
    );
  }

  void eraseAfter(int times) {
    _eraseAfter = times;
    _tell(EraseAfterChanged(times));
  }

  void show() => _tell(DevicesChanged(_devices));

  void end(int id) => _keep((Device device) => device.id != id);

  void endOthers() => _keep((Device device) => device.current);

  void _keep(bool Function(Device device) stays) {
    _devices = _devices.where(stays).toList(growable: false);
    show();
  }

  void confirm(int id) {
    _devices = <Device>[
      for (final Device device in _devices)
        device.id == id
            ? Device(
                id: id,
                name: device.name,
                app: device.app,
                system: device.system,
                place: device.place,
                address: device.address,
                seen: device.seen,
              )
            : device,
    ];
    show();
  }

  void remindLater() {
    _reminds = false;
    _tellTwoFactor();
  }

  void _tellTwoFactor() =>
      _tell(TwoFactorChanged(missing: true, remind: _reminds));
}
