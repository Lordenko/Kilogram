import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/binding.dart';

/// Записує, що пішло б до рушія.
class _Engine extends Fake implements BinaryMessenger {
  final List<(String, MethodCall)> sent = <(String, MethodCall)>[];

  @override
  Future<ByteData?> send(String channel, ByteData? message) async {
    final MethodCodec codec = channel == GuardedMessenger.channel
        ? const StandardMethodCodec()
        : const JSONMethodCodec();
    sent.add((channel, codec.decodeMethodCall(message)));
    return codec.encodeSuccessEnvelope(null);
  }
}

void main() {
  test('copied text never goes without the mark', () async {
    final _Engine engine = _Engine();
    final GuardedMessenger guarded = GuardedMessenger(engine);
    final MethodChannel platform = OptionalMethodChannel(
      SystemChannels.platform.name,
      const JSONMethodCodec(),
      guarded,
    );
    await platform.invokeMethod<void>('Clipboard.setData', <String, Object?>{
      'text': 'секрет',
    });
    final (String channel, MethodCall call) = engine.sent.single;
    expect(channel, 'kilogram/clipboard');
    expect((call.method, call.arguments), ('copy', 'секрет'));

    // Решта — як була.
    engine.sent.clear();
    await platform.invokeMethod<void>('Clipboard.getData', 'text/plain');
    expect(engine.sent.single.$1, 'flutter/platform');
    expect(engine.sent.single.$2.method, 'Clipboard.getData');
  });
}
