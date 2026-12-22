import 'package:flutter/foundation.dart';

import '../dev/fake_core_client.dart';
import 'bridge_core_client.dart';
import 'core_client.dart';

const String _ipcFdFlag = '--kg-ipc-fd=';

/// Ядро для цього процесу.
///
/// Фейк — лише в збірці розробника, запущеній без ядра. [kReleaseMode] — константа, тож у release
/// його немає в самому бінарнику, а не лише не вибрано під час роботи.
Future<CoreClient> connectCore(List<String> args) async {
  final int? fd = ipcFd(args);
  if (!kReleaseMode && fd == null) {
    return FakeCoreClient();
  }
  // У release без дескриптора runner сюди не доходить: -1 міст відхилить, і екран лишиться
  // порожнім.
  return BridgeCoreClient.connect(fd ?? -1);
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
