import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../core/core_client.dart';

/// Кадри однієї камери: `Texture` і її розмір.
typedef CallFrame = ({int texture, int width, int height});

/// Дзвінок відкритого профілю: один на вікно, від першої звістки ядра до зникнення з екрана.
///
/// Стан — лише той, що сказало ядро: кнопка, яка зрушила сама, збрехала б про ввімкнений мікрофон.
class CallShow extends ChangeNotifier {
  CallShow(this._core);

  /// Скільки видно, чим закінчився дзвінок.
  static const Duration farewell = Duration(seconds: 4);

  final CoreClient _core;
  late final CallScreen _theirs = CallScreen(
    'kilogram/call/theirs',
    notifyListeners,
  );
  late final CallScreen _ours = CallScreen(
    'kilogram/call/ours',
    notifyListeners,
  );

  Call? _call;

  /// Кому й під якою назвою дзвонили звідси.
  (int, String)? _dialed;
  bool _expanded = false;
  final Stopwatch _since = Stopwatch();
  Timer? _clock;
  Timer? _leaving;

  /// `null` — дзвінка немає.
  Call? get call => _call;

  /// Як звати співрозмовника. Доки ядро не спитало сервера, — так, як у чаті, з якого дзвонили.
  String get name => switch ((_call, _dialed)) {
    (final Call call, (final int chat, final String title))
        when call.name.isEmpty && call.outgoing && call.chat == chat =>
      title,
    (final Call call, _) => call.name,
    _ => '',
  };

  /// На все вікно чи рядком угорі.
  bool get isExpanded => _expanded && _call != null;

  /// Кадри співрозмовника; `null` — показувати нічого.
  CallFrame? get theirs => _theirs.frame;

  /// Кадри своєї камери.
  CallFrame? get ours => _ours.frame;

  /// Чи можна подзвонити: ядро веде один дзвінок.
  bool get isFree => _call == null || _call!.stage == CallStage.ended;

  /// Скільки триває розмова.
  Duration get talked => (_call?.talked ?? Duration.zero) + _since.elapsed;

  void dial(int chat, {required String title, required bool video}) {
    if (isFree) {
      _expanded = true;
      _dialed = (chat, title);
      _core.dial(chat, video: video);
    }
  }

  void answer({required bool video}) {
    _expanded = true;
    _core.answerCall(video: video);
    notifyListeners();
  }

  void hangUp() => _core.hangUp();

  void toggleMicrophone() =>
      _core.setMicrophone(on: _call?.microphone == Gear.off);

  void toggleCamera() => _core.setCamera(on: _call?.camera == Gear.off);

  void expand() {
    _expanded = true;
    notifyListeners();
  }

  void collapse() {
    _expanded = false;
    notifyListeners();
  }

  /// Прибрати закінчений дзвінок, не чекаючи.
  void dismiss() {
    if (_call?.stage == CallStage.ended) {
      _forget();
      notifyListeners();
    }
  }

  void apply(CallEvent event) {
    switch (event) {
      case CallChanged(:final Call call):
        _change(call);
      case CallFrameChanged(:final bool ours):
        (ours ? _ours : _theirs).sized(event.width, event.height);
      case CallDirectChanged() || CallCoveredChanged():
        // Їх показують екрани безпеки й блокування.
        return;
    }
    notifyListeners();
  }

  void _change(Call call) {
    final bool fresh = isFree;
    _leaving?.cancel();
    if (fresh && call.stage == CallStage.incoming) {
      // Рядком: шар на все вікно забрав би фокус у людини, яка саме пише.
      _expanded = false;
    }
    _call = call;
    _since
      ..reset()
      ..stop();
    _clock?.cancel();
    if (call.stage.isTalk) {
      _since.start();
      _clock = Timer.periodic(const Duration(seconds: 1), (_) {
        // Саме звідси, а не з ядра: вікно, що зависло, замовкне, і профіль заблокується
        // (SECURITY.md, інваріант 4).
        if (call.camera == Gear.on) {
          _core.filming();
        }
        notifyListeners();
      });
    }
    final bool ended = call.stage == CallStage.ended;
    if (ended || !call.theirCamera) {
      _theirs.off();
    }
    if (ended || call.camera != Gear.on) {
      _ours.off();
    }
    if (ended) {
      _leaving = Timer(farewell, dismiss);
    }
  }

  void _forget() {
    _leaving?.cancel();
    _clock?.cancel();
    _call = null;
    _dialed = null;
    _expanded = false;
  }

  @override
  void dispose() {
    _forget();
    _theirs.dispose();
    _ours.dispose();
    super.dispose();
  }
}

/// Одна камера дзвінка чи кружечка: коли кадри є, runner малює їх у `Texture`, повз купу Dart.
class CallScreen {
  CallScreen(String name, this._changed) : channel = MethodChannel(name);

  /// Відповідає runner: `linux/runner/bridge_texture.cc`.
  @visibleForTesting
  final MethodChannel channel;
  final VoidCallback _changed;

  (int, int)? _size;
  int? _texture;

  /// Котрий це показ: відповідь на попередній уже нікому не потрібна.
  int _round = 0;
  bool _asked = false;

  CallFrame? get frame => switch ((_size, _texture)) {
    ((final int width, final int height), final int texture) => (
      texture: texture,
      width: width,
      height: height,
    ),
    _ => null,
  };

  void sized(int width, int height) {
    _size = (width, height);
    if (!_asked) {
      _asked = true;
      unawaited(_show(++_round));
    }
  }

  void off() {
    _size = null;
    _texture = null;
    if (_asked) {
      _asked = false;
      _round++;
      unawaited(_call('hide'));
    }
  }

  Future<void> _show(int round) async {
    final int? texture = await _call('show');
    if (round == _round) {
      _texture = texture;
      _changed();
    }
  }

  /// Без runner (тести, інша платформа) розмова йде без картинки.
  Future<int?> _call(String method) async {
    try {
      return await channel.invokeMethod<int>(method);
    } on PlatformException {
      return null;
    } on MissingPluginException {
      return null;
    }
  }

  void dispose() => off();
}
