import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api.dart' as rust;
import '../rust/frb_generated.dart';
import 'core_client.dart';

/// Справжнє ядро: `kg-bridge` у цьому ж процесі читає й пише сокет, який дав runner.
class BridgeCoreClient implements CoreClient {
  BridgeCoreClient._(this._messages);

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

  final Stream<rust.FromCore> _messages;

  @override
  Stream<CoreEvent> get events {
    // Відмова одна на обидва екрани, а який зараз — каже перше повідомлення.
    bool setup = false;
    return _messages.map((rust.FromCore message) {
      setup = setup || message.setup != null;
      return coreEvent(message, setup: setup);
    });
  }

  @override
  void createVault({required String password, required int gib}) =>
      rust.create(gib: gib, password: password);

  @override
  void unlock({required String password}) => rust.unlock(password: password);

  @override
  void lock() => rust.lock();

  @override
  void failedAttemptsShown() => rust.seen();

  @override
  void close() => rust.bye();

  @override
  void putNote(String text) => rust.putNote(text: text);
}

/// Що повідомлення ядра означає для екранів. [setup] — чи це процес екрана створення.
@visibleForTesting
CoreEvent coreEvent(rust.FromCore message, {required bool setup}) {
  if (message.setup case final rust.SetupInfo info) {
    return SetupScreen(
      gibLevels: info.sizes,
      suggestedGib: info.suggested == 0 ? null : info.suggested,
      minPasswordChars: info.minChars,
    );
  }
  if (message.lock case final rust.LockInfo info) {
    return LockScreen(wait: Duration(milliseconds: info.waitMs));
  }
  if (message.session case final rust.SessionInfo info) {
    return SessionScreen(failedAttempts: info.failedBefore);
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
