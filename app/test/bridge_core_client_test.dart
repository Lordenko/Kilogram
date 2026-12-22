import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/bridge_core_client.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/rust/api.dart';

CoreEvent _refused(RefusedWhy why, {required bool setup}) => coreEvent(
  FromCore(refused: RefusedInfo(why: why, waitMs: 1500)),
  setup: setup,
);

void main() {
  test('each message becomes its own event', () {
    final SetupScreen setup = coreEvent(
      FromCore(
        setup: SetupInfo(
          sizes: Uint32List.fromList(<int>[2, 4]),
          suggested: 0,
          minChars: 8,
        ),
      ),
      setup: true,
    ) as SetupScreen;
    expect(setup.gibLevels, <int>[2, 4]);
    expect(setup.suggestedGib, isNull);
    expect(setup.minPasswordChars, 8);

    final LockScreen lock = coreEvent(
      const FromCore(lock: LockInfo(waitMs: 30000)),
      setup: false,
    ) as LockScreen;
    expect(lock.wait, const Duration(seconds: 30));

    final SessionScreen session = coreEvent(
      const FromCore(session: SessionInfo(failedBefore: 3)),
      setup: false,
    ) as SessionScreen;
    expect(session.failedAttempts, 3);

    final SetupProgress progress = coreEvent(
      const FromCore(progress: ProgressInfo(done: 1, total: 4)),
      setup: true,
    ) as SetupProgress;
    expect(progress.fraction, 0.25);
  });

  test('a password that never reached the core is still refused', () {
    final SetupFailed created = coreEvent(tooLong, setup: true) as SetupFailed;
    expect(created.reason, SetupFailure.passwordTooLong);
    final UnlockFailed typed = coreEvent(tooLong, setup: false) as UnlockFailed;
    expect(typed.reason, UnlockFailure.wrongPassword);
    expect(typed.wait, Duration.zero);
  });

  test('a refusal belongs to the screen that asked', () {
    for (final RefusedWhy why in RefusedWhy.values) {
      expect(_refused(why, setup: true), isA<SetupFailed>());
      expect(
        (_refused(why, setup: false) as UnlockFailed).wait,
        const Duration(milliseconds: 1500),
      );
    }
    expect(
      (_refused(RefusedWhy.damaged, setup: false) as UnlockFailed).reason,
      UnlockFailure.damaged,
    );
    // Підміна старішою копією (інваріант 6): окремого тексту ще немає, але й «хибний пароль» —
    // неправда.
    expect(
      (_refused(RefusedWhy.rolledBack, setup: false) as UnlockFailed).reason,
      UnlockFailure.other,
    );
  });
}
