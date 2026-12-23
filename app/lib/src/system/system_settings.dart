import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Проксі й сповіщення відкритого профілю: те, що сказало ядро.
class SystemSettings extends ChangeNotifier {
  SystemSettings(this._core);

  final CoreClient _core;

  ProxyServer? _proxy;
  ProxyFailure? _proxyFailure;
  bool _savingProxy = false;
  NotifyMode? _notify;
  bool _savingNotify = false;

  /// `null` — проксі немає.
  ProxyServer? get proxy => _proxy;

  /// Чому останню зміну не записано.
  ProxyFailure? get proxyFailure => _proxyFailure;

  /// Зміну надіслано, відповіді ще немає.
  bool get isSavingProxy => _savingProxy;

  /// `null` — ядро ще не сказало або зміна ще записується.
  NotifyMode? get notify => _savingNotify ? null : _notify;

  /// Те, що показувати, поки зміна записується.
  NotifyMode get shownNotify => _notify ?? NotifyMode.plain;

  void apply(SystemEvent event) {
    switch (event) {
      case ProxyChanged():
        _proxy = event.saved;
        _proxyFailure = event.failure;
        _savingProxy = false;
      case NotifyChanged():
        _notify = event.mode;
        _savingNotify = false;
    }
    notifyListeners();
  }

  void setProxy(String link) => _saveProxy(() => _core.setProxy(link));

  void useProxy({required bool on}) => _saveProxy(() => _core.useProxy(on: on));

  void forgetProxy() => _saveProxy(_core.forgetProxy);

  /// Новий екран починає без чужої відмови.
  void forgetFailure() => _proxyFailure = null;

  void _saveProxy(VoidCallback send) {
    _proxyFailure = null;
    _savingProxy = true;
    // До надсилання: на задовге посилання відповідь приходить одразу.
    notifyListeners();
    send();
  }

  void setNotify(NotifyMode mode) {
    _savingNotify = true;
    notifyListeners();
    _core.setNotify(mode);
  }
}
