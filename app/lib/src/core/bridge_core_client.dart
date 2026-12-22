import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api.dart' as rust;
import '../rust/frb_generated.dart';
import 'core_client.dart';

/// Справжнє ядро: `kg-bridge` у цьому ж процесі читає й пише сокет, який дав runner.
class BridgeCoreClient implements CoreClient {
  BridgeCoreClient._(Stream<rust.FromCore> messages) {
    messages.listen(
      (rust.FromCore message) {
        _setup = _setup || message.setup != null;
        _events.add(coreEvent(message, setup: _setup));
      },
      onError: _events.addError,
      onDone: _events.close,
    );
  }

  /// Завантажує міст і забирає сокет [fd].
  static Future<BridgeCoreClient> connect(int fd) async {
    // Лише за абсолютним шляхом. Типовий завантажувач бере бібліотеку зі змінної середовища або
    // з поточного каталогу раніше, ніж з бандла: туди може писати будь-хто (інваріант 12).
    await RustLib.init(externalLibrary: ExternalLibrary.open(_library()));
    return BridgeCoreClient._(rust.connect(fd: fd));
  }

  static String _library() {
    final Directory bundle = File(Platform.resolvedExecutable).parent;
    return '${bundle.path}/lib/libkg_bridge.so';
  }

  final StreamController<CoreEvent> _events = StreamController<CoreEvent>();

  /// Відмова одна на обидва екрани, а який зараз — каже перше повідомлення.
  bool _setup = false;

  @override
  Stream<CoreEvent> get events => _events.stream;

  @override
  void createVault({required String password, required int gib}) =>
      _sent(rust.create(gib: gib, password: password));

  @override
  void unlock({required String password}) =>
      _sent(rust.unlock(password: password));

  /// Задовгий пароль до ядра не доходить, тож і відмовити замість нього нікому: екран чекав би
  /// вічно.
  void _sent(bool sent) {
    if (!sent) {
      _events.add(coreEvent(tooLong, setup: _setup));
    }
  }

  @override
  void startOver() => rust.startOver();

  @override
  void loginWithPhone(String phone) =>
      _loginSent(rust.loginPhone(phone: phone), LoginFailure.phone);

  @override
  void loginWithQr() => rust.loginQr();

  @override
  void loginCode(String code) =>
      _loginSent(rust.loginCode(code: code), LoginFailure.code);

  @override
  void loginPassword(String password) =>
      _loginSent(rust.loginPassword(password: password), LoginFailure.password);

  void _loginSent(bool sent, LoginFailure tooLong) {
    if (!sent) {
      _events.add(LoginRefused(tooLong));
    }
  }

  @override
  void loginResend() => rust.loginResend();

  @override
  void loginBack() => rust.loginBack();

  @override
  void logOut() => rust.logOut();

  @override
  void lock() => rust.lock();

  @override
  void failedAttemptsShown() => rust.seen();

  @override
  void setLockPrefs(LockPrefs prefs) => rust.setLock(
    settings: rust.LockSettingsInfo(
      strict: prefs.strict,
      panicErases: prefs.panicErases,
      onBlur: prefs.onBlur,
      idleMinutes: prefs.idleMinutes,
    ),
  );

  @override
  void userActive() => rust.active();

  @override
  void windowBlurred() => rust.blurred();

  @override
  void close() => rust.bye();

  @override
  void putNote(String text) => rust.putNote(text: text);
}

/// Відповідь на пароль, який не вліз у повідомлення.
@visibleForTesting
const rust.FromCore tooLong = rust.FromCore(
  refused: rust.RefusedInfo(why: rust.RefusedWhy.tooLong, waitMs: 0),
);

/// Що повідомлення ядра означає для екранів. [setup] — чи це процес екрана створення.
@visibleForTesting
CoreEvent coreEvent(rust.FromCore message, {required bool setup}) {
  if (message.setup case final rust.SetupInfo info) {
    return SetupScreen(
      gibLevels: info.sizes,
      suggestedGib: info.suggested == 0 ? null : info.suggested,
      minPasswordChars: info.minChars,
      headerLeft: info.headerLeft,
    );
  }
  if (message.lock case final rust.LockInfo info) {
    return LockScreen(
      wait: Duration(milliseconds: info.waitMs),
      dead: info.dead,
      notErased: info.notErased,
    );
  }
  if (message.session case final rust.SessionInfo info) {
    return SessionScreen(
      failedAttempts: info.failedBefore,
      eraseAfterLost: info.eraseAfterLost,
      lock: _lockPrefs(info.lock),
      warnings: _warnings(info.warnings),
    );
  }
  if (message.lockSettings case final rust.LockSettingsInfo info) {
    return LockPrefsChanged(_lockPrefs(info));
  }
  if (message.warnings case final rust.WarningsInfo info) {
    return WarningsChanged(_warnings(info));
  }
  if (message.link case final rust.LinkState link) {
    return LinkChanged(switch (link) {
      rust.LinkState.off => LinkState.off,
      rust.LinkState.connecting => LinkState.connecting,
      rust.LinkState.online => LinkState.online,
    });
  }
  if (message.login case final rust.LoginInfo info) {
    return _loginStep(info);
  }
  if (message.loginRefused case final rust.LoginRefusedInfo info) {
    return LoginRefused(
      _loginFailure(info.why),
      wait: Duration(seconds: info.wait),
    );
  }
  if (message.account case final String name) {
    return AccountChanged(name);
  }
  if (message.progress case final rust.ProgressInfo info) {
    return SetupProgress(info.total == 0 ? 0 : info.done / info.total);
  }
  if (message.refused case final rust.RefusedInfo info) {
    return setup
        ? SetupFailed(_setupFailure(info.why))
        : UnlockFailed(
            _unlockFailure(info.why),
            wait: Duration(milliseconds: info.waitMs),
          );
  }
  return NoteChanged(message.note ?? '');
}

LockPrefs _lockPrefs(rust.LockSettingsInfo info) => LockPrefs(
  strict: info.strict,
  panicErases: info.panicErases,
  onBlur: info.onBlur,
  idleMinutes: info.idleMinutes,
);

Set<SecurityWarning> _warnings(rust.WarningsInfo info) => <SecurityWarning>{
  if (info.replaceable) SecurityWarning.replaceable,
  if (info.weakerMemory) SecurityWarning.weakerMemory,
  if (info.sharedParent) SecurityWarning.sharedParent,
  if (info.weakerSandbox) SecurityWarning.weakerSandbox,
  if (info.lockUnseen) SecurityWarning.lockUnseen,
  if (info.sleepUnheld) SecurityWarning.sleepUnheld,
  if (info.keepsOld) SecurityWarning.keepsOld,
};

LoginStep _loginStep(rust.LoginInfo info) => switch (info.step) {
  rust.LoginStepKind.phone => const LoginPhone(),
  rust.LoginStepKind.qr => LoginQr(side: info.qrSide, modules: info.qrModules),
  rust.LoginStepKind.code => LoginCode(
    via: switch (info.via) {
      rust.CodeVia.app => CodeVia.app,
      rust.CodeVia.sms => CodeVia.sms,
      rust.CodeVia.call => CodeVia.call,
      rust.CodeVia.missedCall => CodeVia.missedCall,
      rust.CodeVia.email => CodeVia.email,
      rust.CodeVia.fragment => CodeVia.fragment,
      rust.CodeVia.words => CodeVia.words,
    },
    digits: info.digits,
    resendAfter: switch (info.resendAfter) {
      final int seconds => Duration(seconds: seconds),
      null => null,
    },
    hint: info.hint,
  ),
  rust.LoginStepKind.password => LoginPassword(hint: info.hint),
};

LoginFailure _loginFailure(rust.LoginRefusedWhy why) => switch (why) {
  rust.LoginRefusedWhy.phone => LoginFailure.phone,
  rust.LoginRefusedWhy.banned => LoginFailure.banned,
  rust.LoginRefusedWhy.code => LoginFailure.code,
  rust.LoginRefusedWhy.codeExpired => LoginFailure.codeExpired,
  rust.LoginRefusedWhy.password => LoginFailure.password,
  rust.LoginRefusedWhy.tooMany => LoginFailure.tooMany,
  rust.LoginRefusedWhy.noAccount => LoginFailure.noAccount,
  rust.LoginRefusedWhy.officialOnly => LoginFailure.officialOnly,
  rust.LoginRefusedWhy.offline => LoginFailure.offline,
  rust.LoginRefusedWhy.signedOut => LoginFailure.signedOut,
  rust.LoginRefusedWhy.noApiId => LoginFailure.noApiId,
  rust.LoginRefusedWhy.failed => LoginFailure.other,
};

SetupFailure _setupFailure(rust.RefusedWhy why) => switch (why) {
  rust.RefusedWhy.tooShort => SetupFailure.passwordTooShort,
  rust.RefusedWhy.tooLong => SetupFailure.passwordTooLong,
  rust.RefusedWhy.forbidden => SetupFailure.passwordForbidden,
  rust.RefusedWhy.noSpace => SetupFailure.noSpace,
  rust.RefusedWhy.wrongPassword ||
  rust.RefusedWhy.tooEarly ||
  rust.RefusedWhy.damaged ||
  rust.RefusedWhy.newer ||
  rust.RefusedWhy.rolledBack ||
  rust.RefusedWhy.failed => SetupFailure.other,
};

UnlockFailure _unlockFailure(rust.RefusedWhy why) => switch (why) {
  rust.RefusedWhy.wrongPassword => UnlockFailure.wrongPassword,
  // Такого пароля не прийняло б і створення, тож він просто хибний.
  rust.RefusedWhy.tooShort ||
  rust.RefusedWhy.tooLong ||
  rust.RefusedWhy.forbidden => UnlockFailure.wrongPassword,
  rust.RefusedWhy.tooEarly => UnlockFailure.tooEarly,
  rust.RefusedWhy.damaged => UnlockFailure.damaged,
  rust.RefusedWhy.newer => UnlockFailure.newer,
  rust.RefusedWhy.rolledBack ||
  rust.RefusedWhy.noSpace ||
  rust.RefusedWhy.failed => UnlockFailure.other,
};
