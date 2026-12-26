import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import '../content/ink.dart';
import '../core/core_client.dart';
import 'marks.dart';
import 'photo_edit.dart';
import 'pictures.dart';

/// Один із вибраних файлів.
class PickedFile {
  PickedFile(this.file) : _checking = file.picture;

  final FilePicked file;

  /// Як фото його ще може й не вийти надіслати.
  bool _checking;
  ui.Image? _preview;

  /// Саме фото чи перший кадр відео: доки його немає, надіслати файл можна лише файлом.
  ui.Image? get preview => _preview;

  bool get isVideo => file.length > 0;

  /// Свій підпис; порожній — спільний, із поля чату.
  Marked caption = Marked.empty;

  /// Що з фото зробили в редакторі; `null` — нічого.
  PhotoEdit? _edit;
  PhotoEdit? get edit => _edit;

  /// Правка, якої міст ще не зробив.
  (PhotoEdit?,)? _making;

  /// Що лишилось від відео; `null` — різати його й не брались.
  FilmPart? _part;
  FilmPart? get part => _part;

  /// Відрізок, про який ядро ще не відповіло, і той, який просять за ним.
  bool _trimming = false;
  TrimBounds? _asked;
  TrimBounds? _wanted;

  /// Межі, які вибрала людина: ще не вирізані теж, інакше наступна правка їх загубила б.
  TrimBounds get bounds =>
      _wanted ??
      _asked ??
      (from: _part?.from ?? 0, to: _keepsEnd ? null : _part?.to);
  bool _keepsEnd = true;

  /// Скільки триває те, що піде, мілісекунд, і скільки важить.
  int get length => switch (_part) {
    final FilmPart part => part.to - part.from,
    null => file.length * Duration.millisecondsPerSecond,
  };
  int get size => _part?.size ?? file.size;

  /// Чи можна відкрити його в редакторі.
  bool get canEdit => _preview != null;

  /// Фото й відео, у яких камера пише місце зйомки. Де ядро впізнало їх саме, воно каже про це, а
  /// тут — решта: назва — лише здогад, але вмісту інших видів ядро не розбирає.
  static final RegExp _shot = RegExp(
    r'\.(jpe?g|png|webp|gif|hei[cf]|avif|tiff?|dng|cr[23]|nef|arw|mp4|mov|m4v|3gp|mkv|webm|avi|m2?ts)$',
    caseSensitive: false,
  );

  bool get _mayTellPlace =>
      file.picture || file.raw || _shot.hasMatch(file.name);
}

/// Що лишити від відео, мілісекунди; без `to` — до самого кінця. Точну довжину каже лише показ, а
/// доти відома округлена: назвати її межею означало б відрізати останні частки секунди.
typedef TrimBounds = ({int from, int? to});

/// Файли, вибрані для надсилання в цей чат: від кнопки до миті, коли вони стали повідомленнями.
class Attachment extends ChangeNotifier {
  Attachment(this._core, {this._decode = imageOf, this._draw = inkPixels});

  final CoreClient _core;
  final PictureDecoder _decode;
  final Future<Uint8List?> Function(PhotoEdit edit) _draw;

  /// Діалог на екрані.
  bool _asking = false;
  List<PickedFile> _files = <PickedFile>[];
  bool _asPhoto = true;
  bool _hd = false;

  /// Місця тих, що підуть під спойлером.
  final Set<int> _spoilers = <int>{};

  /// Файли тримають над вікном.
  bool _held = false;
  OnceLimit? _once;
  bool _sending = false;
  FileMoving? _moving;
  bool _disposed = false;

  /// Фото, відкрите в редакторі, і воно саме, без правок і великим.
  PickedFile? _editing;
  ui.Image? _origin;

  /// Кого змінити не вийшло: він лишився попереднім.
  PickedFile? _failed;

  PickedFile? get editing => _editing;
  ui.Image? get origin => _origin;

  /// Останню правку фото чи відео зробити не вийшло.
  bool get editFailed => _failed != null && !_failed!.isVideo;
  bool get trimFailed => _failed != null && _failed!.isVideo;

  /// Щось із вибраного змінено: файлом воно б пішло таким, яким було, — з тим, що людина прибрала.
  bool get hasEdits =>
      _files.any((PickedFile file) => file._edit != null || file._part != null);

  List<PickedFile> get files => _files;

  /// Перший із вибраних; `null` — не вибрано нічого.
  FilePicked? get file => _files.firstOrNull?.file;

  /// Ядро називає їх по одному.
  bool get _complete =>
      _files.isNotEmpty && _files.length == _files.first.file.count;

  bool get isChecking =>
      _files.isNotEmpty &&
      (!_complete || _files.any((PickedFile file) => file._checking));
  bool get isAsking => _asking;

  /// Кинути сюди файли можна просто зараз.
  bool get isAimed => _held && !_asking && _files.isEmpty;
  bool get isSending => _sending;
  FileMoving? get moving => _moving;

  /// Разом, байтів.
  int get size => _files.fold(0, (int sum, PickedFile file) => sum + file.size);

  /// Поки не ясно, чи це фото, не надсилаємо: файлом пішли б і координати, яких людина не бачить.
  bool get isReady => _complete && !isChecking && !_sending;

  /// Серед вибраного є фото чи відео.
  bool get hasPhotos => _files.any((PickedFile file) => file._preview != null);

  /// Самі відео; фото серед них — ні.
  bool get onlyVideos => _shown.every((PickedFile file) => file.isVideo);

  /// Є й те, й те.
  bool get isMixed =>
      !onlyVideos && _shown.any((PickedFile file) => file.isVideo);

  Iterable<PickedFile> get _shown =>
      _files.where((PickedFile file) => file._preview != null);

  bool get asPhoto => (_asPhoto || hasEdits) && hasPhotos;

  /// Скільки фото й відео підуть байт у байт, разом із тим, що записала камера. Решту фото міст
  /// перекодував, відео ядро склало заново, і зайвого в них немає.
  int get asIs => _files
      .where(
        (PickedFile file) =>
            !file._checking &&
            file._mayTellPlace &&
            (file._preview == null || !asPhoto),
      )
      .length;

  /// Фото довшою стороною до 2560 пікселів, а не 1280; відео й так іде своїми.
  bool get hd => _hd;
  bool get canHd => asPhoto && !onlyVideos;

  /// Чи ховати файл [place] під спойлером; без нього — усі.
  bool isSpoiler([int? place]) => place == null
      ? _shown.every((PickedFile file) => _spoilers.contains(file.file.place))
      : _spoilers.contains(place);

  void setSpoiler({required bool on, int? place}) {
    for (final PickedFile file in _shown) {
      if (place == null || file.file.place == place) {
        on ? _spoilers.add(file.file.place) : _spoilers.remove(file.file.place);
      }
    }
    notifyListeners();
  }

  /// Чи задовгий котрийсь зі своїх підписів.
  bool get isTooLong =>
      _files.any((PickedFile file) => file.caption.text.length > captionMax);

  /// Свій підпис файла: від нього залежить, чи можна надсилати.
  void describe(PickedFile file, Marked caption) {
    file.caption = caption;
    notifyListeners();
  }

  /// Чи нікуди поставити [text] із поля: свій підпис уже має кожен.
  bool hasNoPlace(String text) =>
      text.trim().isNotEmpty &&
      _files.isNotEmpty &&
      _files.every((PickedFile file) => file.caption.text.trim().isNotEmpty);

  /// Одноразовим буває лише одне фото чи відео.
  bool get canOnce => asPhoto && _files.length == 1;

  /// `null` — звичайне.
  OnceLimit? get once => canOnce ? _once : null;

  set asPhoto(bool value) {
    _asPhoto = value;
    notifyListeners();
  }

  set hd(bool value) {
    _hd = value;
    notifyListeners();
  }

  set once(OnceLimit? value) {
    _once = value;
    notifyListeners();
  }

  /// Відкрити фото чи відео в редакторі.
  void openEditor(PickedFile file) {
    if (file.canEdit && isReady) {
      _closeEditor();
      _editing = file;
      _failed = null;
      if (!file.isVideo) {
        _core.studio.showOrigin(file.file.place);
      }
      notifyListeners();
    }
  }

  /// Лишити від відео [file] мілісекунди від [from] до [to], а без нього — до самого кінця. Ядро ріже по одному разу: доки воно
  /// робить попереднє, чекає лише останнє бажане.
  void trim(PickedFile file, {required int from, int? to}) {
    if (!_files.contains(file) || !file.isVideo || _sending) {
      return;
    }
    if (file._checking) {
      file._wanted = (from: from, to: to);
      return;
    }
    file
      .._checking = true
      .._trimming = true
      .._asked = (from: from, to: to);
    _failed = null;
    _core.studio.trimPicked(file.file.place, from: from, to: to);
    notifyListeners();
  }

  /// Відповідь на [trim]. Далі ще прийде нова обкладинка, а не вийшло — лишається стара.
  void trimmed(PickedTrimmed news) {
    final PickedFile? file = _files.elementAtOrNull(news.place);
    if (file == null || !file._trimming) {
      return;
    }
    if (news.part case final FilmPart part) {
      file
        .._part = part.whole ? null : part
        .._keepsEnd = file._asked?.to == null
        .._asked = null;
      _asPhoto = _asPhoto || hasEdits;
    } else {
      _failed = file;
      _settle(file);
    }
    notifyListeners();
  }

  /// Ядро з відео [file] впоралось: час для того, що просили тим часом.
  void _settle(PickedFile file) {
    file
      .._checking = false
      .._trimming = false
      .._asked = null;
    if (file._wanted case (:final int from, :final int? to)) {
      file._wanted = null;
      trim(file, from: from, to: to);
    }
  }

  void closeEditor() {
    _closeEditor();
    notifyListeners();
  }

  void _closeEditor() {
    _editing = null;
    _origin?.dispose();
    _origin = null;
  }

  /// Правки готові; [edit] без жодної — фото знов таке, яким його взяли. Доки міст їх не зробив,
  /// надіслати не можна: пішло б фото без них.
  Future<void> saveEdit(PhotoEdit edit) async {
    final PickedFile? file = _editing;
    if (file == null) {
      return;
    }
    final PhotoEdit? now = edit.isNone ? null : edit;
    if (now == null && file._edit == null && !file._checking) {
      return closeEditor();
    }
    file
      .._making = (now,)
      .._checking = true;
    closeEditor();
    PhotoChange? change;
    try {
      change = now == null
          ? null
          : PhotoChange(
              flip: now.flip,
              quarters: now.quarters,
              frame: now.cut,
              ink: await _draw(now),
            );
    } on Object {
      _edited(file, null);
      return;
    }
    if (!_disposed && _files.contains(file)) {
      _core.studio.editPicked(file.file.place, change);
    }
  }

  /// Правку зроблено; [image] — нова мініатюра, `null` — не вийшло.
  void _edited(PickedFile file, ui.Image? image) {
    final (PhotoEdit?,)? making = file._making;
    if (_disposed || making == null || !_files.contains(file)) {
      image?.dispose();
      return;
    }
    file
      .._making = null
      .._checking = false;
    _failed = image == null ? file : null;
    if (image != null) {
      file._preview?.dispose();
      file
        .._preview = image
        .._edit = making.$1;
      // Правлене файлом не йде, навіть коли вибрано «Файл».
      _asPhoto = _asPhoto || hasEdits;
    }
    notifyListeners();
  }

  void pick() {
    if (!_asking && _files.isEmpty) {
      _asking = true;
      _core.pickFiles();
      notifyListeners();
    }
  }

  /// Узяти картинку з буфера обміну.
  void paste() {
    if (!_asking && _files.isEmpty) {
      _asking = true;
      _core.panel.pastePicture();
      notifyListeners();
    }
  }

  /// Файли тримають над вікном чи вже кинули: кинуте ядро бере саме й далі каже про нього так само,
  /// як про вибране в діалозі.
  void drag(DragStep step) {
    _held = step == DragStep.over;
    _asking = _asking || step == DragStep.dropped && _files.isEmpty;
    notifyListeners();
  }

  void cancel() {
    if (_files.isNotEmpty) {
      _core.unpickFiles();
      _clear();
    }
  }

  void apply(PickEvent event) {
    switch (event) {
      case FilePicked():
        // Про відео ядро каже двічі: спершу що воно є, а з готовим кадром — чим піде.
        if (_files.lastOrNull case final PickedFile last
            when last._checking &&
                last.file.length == 0 &&
                event.place == last.file.place &&
                event.count == last.file.count) {
          _files = <PickedFile>[
            ..._files.take(_files.length - 1),
            PickedFile(event),
          ];
          notifyListeners();
          return;
        }
        final bool next =
            !_complete &&
            _files.isNotEmpty &&
            event.count == _files.first.file.count &&
            event.place == _files.length;
        if (!next) {
          if (!_asking || event.place != 0) {
            // Вибрано для чату, який уже закрили: у цей воно потрапити не мусить.
            _core.unpickFiles();
            _clear();
            return;
          }
          // Мовчки: між старим і новим вибором ніхто не мусить побачити, що не вибрано нічого.
          _reset();
        }
        _files = <PickedFile>[..._files, PickedFile(event)];
      case PickedPicture(:final int place, :final Pixels? pixels):
        if (_files.elementAtOrNull(place) case final PickedFile file
            when file._checking) {
          unawaited(_check(file, pixels));
          return;
        }
      case OriginShown(:final int place, :final Pixels? pixels):
        if (_editing case final PickedFile file when file.file.place == place) {
          unawaited(_show(file, pixels));
        }
        return;
      case FileNotPicked():
        _asking = false;
        // Відмова могла прийти й після вибору: файл змінився, поки його читали.
        _clear();
    }
    notifyListeners();
  }

  Future<void> _check(PickedFile file, Pixels? pixels) async {
    ui.Image? image;
    try {
      image = pixels == null ? null : await _decode(pixels);
    } on Object {
      // Нижче: показати нема чого, тож і піде воно файлом.
    }
    if (file._making != null) {
      _edited(file, image);
      return;
    }
    if (_disposed || !_files.contains(file)) {
      image?.dispose();
      return;
    }
    // Відео без нової обкладинки надіслати однаково не вийде, тож і стара тут ні до чого.
    file._preview?.dispose();
    file._preview = image;
    _settle(file);
    notifyListeners();
  }

  Future<void> _show(PickedFile file, Pixels? pixels) async {
    ui.Image? image;
    try {
      image = pixels == null ? null : await _decode(pixels);
    } on Object {
      // Нижче: редагувати нема чого.
    }
    if (_disposed || !identical(file, _editing)) {
      image?.dispose();
      return;
    }
    if (image == null) {
      _closeEditor();
      _failed = file;
    } else {
      _origin?.dispose();
      _origin = image;
    }
    notifyListeners();
  }

  PickedLook _lookOf(PickedFile file) => PickedLook(
    file.file.place,
    photo: asPhoto && file._preview != null,
    // Одноразове й так закрите, доки його не відкриють.
    spoiler:
        asPhoto &&
        once == null &&
        file._preview != null &&
        _spoilers.contains(file.file.place),
    text: file.caption.text,
    marks: file.caption.marks,
  );

  /// `false` — підпис задовгий: ядро нічого не отримало, і файли досі вибрано.
  bool send(
    int chat,
    String text, {
    required ReplySpot reply,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
    int later = 0,
  }) {
    final bool taken = _core.sendPicked(
      chat,
      text,
      reply: reply,
      looks: <PickedLook>[for (final PickedFile file in _files) _lookOf(file)],
      hd: _hd,
      once: once,
      marks: marks,
      quiet: quiet,
      later: later,
    );
    _sending = taken;
    notifyListeners();
    return taken;
  }

  /// Замінити вибраним файл повідомлення [id]; підпис — уже новий. `false` — як у [send].
  bool replace(int chat, int id, Marked text) {
    final bool taken = _core.acts.replaceFile(
      chat,
      id,
      text.text,
      marks: text.marks,
      look: _lookOf(_files.first),
      hd: _hd,
    );
    _sending = taken;
    notifyListeners();
    return taken;
  }

  void moved(FileMoving event) {
    if (_sending) {
      _moving = event;
      notifyListeners();
    }
  }

  /// Файли пішли або не пішли. В обох випадках ядро їх уже не тримає, і надіслати ті самі ще раз
  /// не вийде. `false` — про надсилання, якого вже немає.
  bool finish() {
    final bool mine = _sending;
    if (mine) {
      _clear();
    }
    return mine;
  }

  void _clear() {
    _reset();
    if (!_disposed) {
      notifyListeners();
    }
  }

  void _reset() {
    _asking = false;
    _closeEditor();
    _failed = null;
    for (final PickedFile file in _files) {
      file._preview?.dispose();
    }
    _files = <PickedFile>[];
    _asPhoto = true;
    _hd = false;
    _spoilers.clear();
    _once = null;
    _sending = false;
    _moving = null;
  }

  @override
  void dispose() {
    _disposed = true;
    // Те, що вже надсилається, — рішення людини: закритий чат його не скасовує.
    if (_asking || _files.isNotEmpty && !_sending) {
      _core.unpickFiles();
    }
    _clear();
    super.dispose();
  }
}
