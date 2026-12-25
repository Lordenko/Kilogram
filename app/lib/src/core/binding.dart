import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// Зв'язок із рушієм, через який текст потрапляє в буфер обміну лише з позначкою «не
/// запам'ятовувати»: так і «Копіювати» в меню, і Ctrl+C у будь-якому полі йдуть одним шляхом.
class KilogramBinding extends WidgetsFlutterBinding {
  @override
  BinaryMessenger createBinaryMessenger() =>
      GuardedMessenger(super.createBinaryMessenger());
}

/// Перехоплює `Clipboard.setData`: рушій поклав би текст без позначки, і менеджер буфера записав
/// би його на диск (`SECURITY.md`, «Витоки через ОС»).
class GuardedMessenger implements BinaryMessenger {
  GuardedMessenger(this._engine);

  /// Каже раннер: `linux/runner/clipboard.cc`.
  static const String channel = 'kilogram/clipboard';
  static const MethodCodec _json = JSONMethodCodec();

  final BinaryMessenger _engine;

  @override
  Future<ByteData?>? send(String channel, ByteData? message) {
    if (channel == SystemChannels.platform.name && message != null) {
      final MethodCall call = _json.decodeMethodCall(message);
      if (call.method == 'Clipboard.setData') {
        return _copy((call.arguments as Map<Object?, Object?>)['text']);
      }
    }
    return _engine.send(channel, message);
  }

  /// Не вийшло — не скопійовано: без позначки не кладемо зовсім.
  Future<ByteData?> _copy(Object? text) async {
    const MethodCodec codec = StandardMethodCodec();
    await _engine.send(
      channel,
      codec.encodeMethodCall(MethodCall('copy', text)),
    );
    return _json.encodeSuccessEnvelope(null);
  }

  @override
  Future<void> handlePlatformMessage(
    String channel,
    ByteData? data,
    ui.PlatformMessageResponseCallback? callback,
  ) =>
      // Замінника в SDK немає, а інтерфейс його вимагає.
      // ignore: deprecated_member_use
      _engine.handlePlatformMessage(channel, data, callback);

  @override
  void setMessageHandler(String channel, MessageHandler? handler) =>
      _engine.setMessageHandler(channel, handler);
}

/// Кладе картинку в буфер так само — з позначкою. Лише ту, яку вже показують і яку можна зберегти:
/// одноразове сюди не потрапляє, бо пікселів його в Dart немає (інваріант 15).
Future<void> copyPicture(ui.Image image) async {
  final ByteData? png = await image.toByteData(format: ui.ImageByteFormat.png);
  if (png == null) {
    return;
  }
  const MethodCodec codec = StandardMethodCodec();
  await ServicesBinding.instance.defaultBinaryMessenger.send(
    GuardedMessenger.channel,
    codec.encodeMethodCall(
      MethodCall('copyPicture', Uint8List.sublistView(png)),
    ),
  );
}
