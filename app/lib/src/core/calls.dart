/// Дзвінок, яким його віддає ядро. Те саме, що `kg_ipc::calls`; лише показуване (інваріант 17).
library;

/// Де дзвінок зараз.
enum CallStage {
  /// Шукаємо співрозмовника.
  dialing,

  /// У нього дзвонить.
  ringing,

  /// Дзвонять нам.
  incoming,

  /// Домовляємось про ключ і з'єднуємось.
  connecting,
  talking,

  /// Зв'язок зник, відновлюємо.
  reconnecting,

  /// Кінець: далі про цей дзвінок ядро нічого не скаже.
  ended;

  /// Чи йде вже розмова.
  bool get isTalk => this == talking || this == reconnecting;
}

/// Чим закінчився дзвінок.
enum CallEnd {
  hungUp,

  /// Співрозмовник відхилив чи говорить з іншим.
  busy,

  /// Ніхто не відповів.
  missed,

  /// Відповіли з іншого пристрою.
  elsewhere,

  /// Співрозмовник не дозволяє собі дзвонити.
  forbidden,

  /// Спільної версії протоколу немає.
  version,

  /// Ключі не збіглись: між співрозмовниками хтось став.
  unsafe,

  /// Зв'язок утрачено чи не встановлено.
  lost,
  other,
}

/// Пристрій: чого хоче людина й чи він узагалі є.
enum Gear { off, on, broken }

/// Дзвінок.
final class Call {
  const Call({
    required this.chat,
    required this.stage,
    this.name = '',
    this.outgoing = false,
    this.video = false,
    this.end,
    this.talked = Duration.zero,
    this.emoji = const <String>[],
    this.direct = false,
    this.microphone = Gear.off,
    this.camera = Gear.off,
    this.speaker = true,
    this.theirMicrophone = true,
    this.theirCamera = false,
  });

  /// Чат зі співрозмовником.
  final int chat;

  /// Його ім'я; порожнє — ще невідоме.
  final String name;
  final bool outgoing;

  /// Дзвінок почато з камерою.
  final bool video;
  final CallStage stage;

  /// Чим закінчився; лише для [CallStage.ended].
  final CallEnd? end;

  /// Скільки вже триває розмова.
  final Duration talked;

  /// Чотири емодзі, які співрозмовники звіряють голосом; ключа ще немає — порожньо.
  final List<String> emoji;

  /// З'єднання напряму: співрозмовник бачить нашу IP-адресу.
  final bool direct;
  final Gear microphone;
  final Gear camera;

  /// Чи є чим слухати.
  final bool speaker;
  final bool theirMicrophone;
  final bool theirCamera;
}

/// Дзвінок очима екрана блокування: ні з ким, ні скільки триває.
enum CoveredCall {
  nothing,

  /// Дзвонять; відповісти можна, лише розблокувавши.
  incoming,

  /// Розмова чи дзвінок від нас.
  going,
}
