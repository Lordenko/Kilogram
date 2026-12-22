import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/connect.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';

void main() {
  test('the descriptor comes only from its own argument', () {
    expect(ipcFd(<String>['--kg-ipc-fd=7']), 7);
    expect(ipcFd(<String>[]), isNull);
    expect(ipcFd(<String>['--kg-ipc-fd=']), isNull);
    expect(ipcFd(<String>['--kg-ipc-fd=x']), isNull);
    expect(ipcFd(<String>['7', '--other=7']), isNull);
  });

  test('the fake never stands in for a real core', () async {
    expect(await connectCore(<String>[]), isA<FakeCoreClient>());
    // Моста поруч із flutter_tester немає: помилка, а не тихий фейк.
    await expectLater(
      connectCore(<String>['--kg-ipc-fd=7']),
      throwsA(anything),
    );
  });

  test('the fake throttles and counts failures like the vault', () async {
    final FakeCoreClient core = FakeCoreClient(
      first: const LockScreen(),
      stepDelay: Duration.zero,
    );
    final List<CoreEvent> seen = <CoreEvent>[];
    core.events.listen(seen.add);
    for (int i = 0; i < FakeCoreClient.freeAttempts; i++) {
      core.unlock(password: 'wrong');
      await pumpEventQueue();
    }
    final UnlockFailed last = seen.last as UnlockFailed;
    expect(last.reason, UnlockFailure.wrongPassword);
    expect(last.wait, greaterThan(Duration.zero));

    core.unlock(password: 'wrong');
    await pumpEventQueue();
    expect((seen.last as UnlockFailed).reason, UnlockFailure.tooEarly);
  });
}
