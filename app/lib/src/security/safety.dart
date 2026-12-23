import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Що ядро сказало екрану безпеки, поки профіль відкрито: один на вікно.
///
/// Стан — лише той, що сказало ядро. Чи є паролі-примуси й приховані профілі, тут не дізнатись:
/// цього не каже й ядро (інваріант 6).
class Safety extends ChangeNotifier {
  Safety(this._core);

  final CoreClient _core;

  int? _eraseAfter;
  bool _savingEraseAfter = false;
  GuardAnswer? _answer;
  bool _checking = false;
  List<Device>? _devices;
  DevicesRefused? _devicesTrouble;
  bool _askingDevices = false;
  TwoFactorChanged _twoFactor = const TwoFactorChanged(
    missing: false,
    remind: false,
  );

  String? _reserve;

  /// Чий резервний акаунт; `null` — у нього ще не ввійшли або звідси його не видно.
  String? get reserve => _reserve;

  /// `null` — ядро ще не сказало або зміна ще записується.
  int? get eraseAfter => _savingEraseAfter ? null : _eraseAfter;

  /// Те, що показувати, поки зміна записується.
  int get shownEraseAfter => _eraseAfter ?? 0;

  /// Відповідь на останню дію з паролем; `null` — ще не було.
  GuardAnswer? get answer => _answer;

  /// Дію з паролем надіслано, відповіді ще немає. Одна на всі екрани: ядро бере по одній.
  bool get isChecking => _checking;

  /// `null` — список ще не прийшов.
  List<Device>? get devices => _devices;
  DevicesRefused? get devicesTrouble => _devicesTrouble;

  /// Дію з пристроями надіслано, відповіді ще немає.
  bool get isAskingDevices => _askingDevices;

  /// Нові входи, яких ніхто не підтвердив.
  List<Device> get newLogins => <Device>[
    for (final Device device in _devices ?? const <Device>[])
      if (device.unconfirmed && !device.current) device,
  ];

  bool get hasNoCloudPassword => _twoFactor.missing;
  bool get remindsCloudPassword => _twoFactor.remind;

  void apply(GuardEvent event) {
    switch (event) {
      case GuardAnswer():
        _answer = event;
        _checking = false;
      case EraseAfterChanged():
        _eraseAfter = event.times;
        _savingEraseAfter = false;
      case DevicesChanged():
        _devices = event.devices;
        _devicesTrouble = null;
        _askingDevices = false;
      case DevicesRefused():
        _devicesTrouble = event;
        _askingDevices = false;
      case TwoFactorChanged():
        _twoFactor = event;
      case ReserveChanged():
        _reserve = event.name;
    }
    notifyListeners();
  }

  /// Акаунта більше немає.
  void forgetAccount() {
    _devices = null;
    _devicesTrouble = null;
    _askingDevices = false;
    _twoFactor = const TwoFactorChanged(missing: false, remind: false);
    notifyListeners();
  }

  /// Новий екран починає без чужої відповіді.
  void forgetAnswer() => _answer = null;

  void changePassword({required String current, required String fresh}) =>
      _check(() => _core.changePassword(current: current, fresh: fresh));

  void addDuress({
    required String current,
    required String fresh,
    required bool logOut,
    required bool endOthers,
  }) => _check(
    () => _core.addDuress(
      current: current,
      fresh: fresh,
      logOut: logOut,
      endOthers: endOthers,
    ),
  );

  void removeDuress({required String current}) =>
      _check(() => _core.removeDuress(current: current));

  void createHidden({required String current, required String fresh}) =>
      _check(() => _core.createHidden(current: current, fresh: fresh));

  void enterReserve({required String current}) =>
      _check(() => _core.enterReserve(current: current));

  void _check(VoidCallback send) {
    _answer = null;
    _checking = true;
    // До надсилання: на задовгий пароль відповідь приходить одразу.
    notifyListeners();
    send();
  }

  /// Посилити межу можна й без пароля.
  void setEraseAfter(int times) {
    _savingEraseAfter = true;
    notifyListeners();
    _core.setEraseAfter(times);
  }

  /// Чи дозволяє ця межа більше спроб, ніж та, що діє.
  bool isWeaker(int times) =>
      shownEraseAfter != 0 && (times == 0 || times > shownEraseAfter);

  void weakenEraseAfter(int times, {required String current}) =>
      _check(() => _core.setEraseAfter(times, current: current));

  /// Форму, у якій щось набирали, закрито.
  void leavePassword() => _core.leavePassword();

  void showDevices() => _core.showDevices();

  void endDevice(Device device) => _ask(() => _core.endDevice(device.id));

  void endOtherDevices() => _ask(_core.endOtherDevices);

  void confirmDevice(Device device) =>
      _ask(() => _core.confirmDevice(device.id));

  void _ask(VoidCallback send) {
    _devicesTrouble = null;
    _askingDevices = true;
    notifyListeners();
    send();
  }

  void remindLater() => _core.remindLater();
}
