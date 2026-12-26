import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Проксі, сповіщення, автозавантаження й приватність акаунта на екрані: те, що сказало ядро.
class SystemSettings extends ChangeNotifier {
  SystemSettings(this._core);

  final CoreClient _core;

  ProxyServer? _proxy;
  ProxyFailure? _proxyFailure;
  bool _savingProxy = false;
  NotifyMode? _notify;
  bool _savingNotify = false;
  bool? _autoload;
  bool _savingAutoload = false;
  LoadRules? _loads;
  bool _savingLoads = false;
  AccountPrivacy? _privacy;
  PrivacyFailure? _privacyFailure;
  bool _askingPrivacy = false;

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

  /// Чи забираються файли без натиску; `null` — ядро ще не сказало або зміна ще записується.
  bool? get autoload => _savingAutoload ? null : _autoload;

  /// Те, що показувати, поки зміна записується.
  bool get shownAutoload => _autoload ?? true;

  /// Що саме забирається без натиску; `null` — ядро ще не сказало або зміна ще записується.
  LoadRules? get loads => _savingLoads ? null : _loads;

  /// Те, що показувати, поки зміна записується.
  LoadRules get shownLoads => _loads ?? const LoadRules();

  /// `null` — сервер ще не сказав.
  AccountPrivacy? get privacy => _privacy;

  /// Чому останнє прохання не виконано.
  PrivacyFailure? get privacyFailure => _privacyFailure;

  /// На відповідь сервера ще чекаємо.
  bool get isAskingPrivacy => _askingPrivacy;

  void apply(SystemEvent event) {
    switch (event) {
      case ProxyChanged():
        _proxy = event.saved;
        _proxyFailure = event.failure;
        _savingProxy = false;
      case NotifyChanged():
        _notify = event.mode;
        _savingNotify = false;
      case AutoloadChanged():
        _autoload = event.on;
        _savingAutoload = false;
      case PrivacyChanged():
        _privacy = event.now;
        _privacyFailure = event.failure;
        _askingPrivacy = false;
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

  /// Екран відкрили: те, що було відомо, могло змінитись в іншому застосунку, а сам акаунт — бути
  /// вже іншим.
  void showPrivacy() {
    _privacy = null;
    _privacyFailure = null;
    _askingPrivacy = true;
    _core.showPrivacy();
  }

  void setLastSeen(LastSeen seen) => _askPrivacy(() => _core.setLastSeen(seen));

  void hideRead({required bool hide}) =>
      _askPrivacy(() => _core.hideRead(hide: hide));

  void _askPrivacy(VoidCallback send) {
    _privacyFailure = null;
    _askingPrivacy = true;
    notifyListeners();
    send();
  }

  void setAutoload({required bool on}) {
    _savingAutoload = true;
    notifyListeners();
    _core.setAutoload(on: on);
  }

  void loadsChanged(LoadsChanged event) {
    _loads = event.rules;
    _savingLoads = false;
    notifyListeners();
  }

  void setLoads(LoadRules rules) {
    _loads = rules;
    _savingLoads = true;
    notifyListeners();
    _core.studio.setLoads(rules);
  }

  void setNotify(NotifyMode mode) {
    _savingNotify = true;
    notifyListeners();
    _core.setNotify(mode);
  }
}
