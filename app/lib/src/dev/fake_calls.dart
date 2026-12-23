import 'dart:async';

import '../core/core_client.dart';

/// Дзвінки фейкового ядра: співрозмовник відповідає сам, а звуку й кадрів немає.
class FakeCalls {
  FakeCalls(this._tell, this._step);

  final void Function(CoreEvent event) _tell;
  final Duration _step;

  Call? _call;

  void dial(int chat, {required bool video}) {
    if (_call == null) {
      unawaited(_run(chat, video: video));
    }
  }

  Future<void> _run(int chat, {required bool video}) async {
    final Call call = _show(
      Call(
        chat: chat,
        name: 'Telegram',
        outgoing: true,
        video: video,
        stage: CallStage.dialing,
        microphone: Gear.on,
        camera: video ? Gear.on : Gear.off,
      ),
    );
    for (final CallStage stage in <CallStage>[
      CallStage.ringing,
      CallStage.connecting,
      CallStage.talking,
    ]) {
      await Future<void>.delayed(_step * 4);
      final Call? now = _call;
      if (now == null || now.chat != call.chat) {
        return;
      }
      _change(stage: stage);
    }
  }

  void answer({required bool video}) =>
      _change(stage: CallStage.talking, camera: video ? Gear.on : Gear.off);

  void hangUp() {
    if (_call != null) {
      _change(stage: CallStage.ended);
      _call = null;
    }
  }

  void microphone({required bool on}) =>
      _change(microphone: on ? Gear.on : Gear.off);

  void camera({required bool on}) => _change(camera: on ? Gear.on : Gear.off);

  void _change({CallStage? stage, Gear? microphone, Gear? camera}) {
    final Call? call = _call;
    if (call == null) {
      return;
    }
    final CallStage next = stage ?? call.stage;
    _show(
      Call(
        chat: call.chat,
        name: call.name,
        outgoing: call.outgoing,
        video: call.video,
        stage: next,
        end: next == CallStage.ended ? CallEnd.hungUp : null,
        emoji: next.isTalk
            ? const <String>['🐶', '🌍', '🚀', '🎲']
            : const <String>[],
        microphone: microphone ?? call.microphone,
        camera: camera ?? call.camera,
      ),
    );
  }

  Call _show(Call call) {
    _call = call;
    _tell(CallChanged(call));
    return call;
  }
}
