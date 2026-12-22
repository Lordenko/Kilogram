import 'package:flutter/foundation.dart';

import '../dev/fake_core_client.dart';
import 'core_client.dart';

const String _ipcFdFlag = '--kg-ipc-fd=';

/// Ядро для цього процесу.
///
/// Фейк — лише в збірці розробника, запущеній без ядра. [kReleaseMode] — константа, тож у release
/// його немає в самому бінарнику, а не лише не вибрано під час роботи.
CoreClient connectCore(List<String> args) {
  if (!kReleaseMode && ipcFd(args) == null) {
    return FakeCoreClient();
  }
  return const _NoCore();
}

/// Номер дескриптора IPC, який runner узяв у ядра (`linux/runner/process_guard.h`).
@visibleForTesting
int? ipcFd(List<String> args) {
  for (final String arg in args) {
    if (arg.startsWith(_ipcFdFlag)) {
      return int.tryParse(arg.substring(_ipcFdFlag.length));
    }
  }
  return null;
}

/// Мосту на Rust ще немає (`ARCHITECTURE.md` §12.1, частина 11), тож дескриптора нікому
/// передати: ядро мовчить, і UI не показує нічого.
class _NoCore implements CoreClient {
  const _NoCore();

  @override
  Stream<CoreEvent> get events => const Stream<CoreEvent>.empty();

  @override
  void createVault({required String password, required int gib}) {}

  @override
  void unlock({required String password}) {}

  @override
  void lock() {}

  @override
  void close() {}
}
