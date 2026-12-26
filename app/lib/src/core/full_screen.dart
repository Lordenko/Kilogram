import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// Вікно на весь екран. Просить runner (`linux/runner/full_screen.cc`), і він же каже, як вийшло:
/// розгорнути й згорнути вікно людина може й через композитор.
class FullScreen extends ValueNotifier<bool> {
  FullScreen._() : super(false) {
    _channel.setMethodCallHandler(_heard);
  }

  static final FullScreen instance = FullScreen._();

  @visibleForTesting
  static const String channel = 'kilogram/window';
  static const MethodChannel _channel = MethodChannel(channel);

  /// Розгорнули ми, а не людина сама.
  bool _ours = false;

  Future<void> _heard(MethodCall call) async {
    if (call.method == 'fullscreen') {
      value = call.arguments == true;
      _ours = _ours && value;
    }
  }

  void toggle() {
    _ours = !value;
    unawaited(_ask(on: !value));
  }

  /// Того, заради чого розгорнули, вже немає.
  void leave() {
    if (_ours) {
      _ours = false;
      unawaited(_ask(on: false));
    }
  }

  static Future<void> _ask({required bool on}) async {
    try {
      await _channel.invokeMethod<void>('fullscreen', on);
    } on PlatformException {
      // Лишається, як було.
    } on MissingPluginException {
      // Те саме.
    }
  }
}
