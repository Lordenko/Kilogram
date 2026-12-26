import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart' show kPrimaryButton;
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/attachment.dart';
import '../chats/films.dart';
import '../chats/photo_edit.dart';
import '../content/ink.dart';
import '../design/generated.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/entry_field.dart';
import '../widgets/window_layer.dart';
import 'film_trimmer.dart';

/// Редактор вибраного фото чи відео на все вікно; поки жодного не відкрито — нічого.
class PhotoEditor extends StatelessWidget {
  const PhotoEditor({required this.attachment, required this.films, super.key});

  final Attachment attachment;
  final Films films;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: attachment,
    builder: (BuildContext context, _) {
      final PickedFile? file = attachment.editing;
      final ui.Image? origin = attachment.origin;
      if (file == null) {
        return const SizedBox.shrink();
      }
      if (file.isVideo) {
        return FilmTrimmer(
          key: ObjectKey(file),
          attachment: attachment,
          file: file,
          films: films,
        );
      }
      return origin == null
          ? WindowLayer(
              label: AppLocalizations.of(context).photoEditor,
              closeLabel: AppLocalizations.of(context).actionCancel,
              onClose: attachment.closeEditor,
              child: const Center(child: CircularProgressIndicator()),
            )
          : _Editor(
              key: ObjectKey(origin),
              origin: origin,
              edit: file.edit,
              onClose: attachment.closeEditor,
              onDone: (PhotoEdit edit) => unawaited(attachment.saveEdit(edit)),
            );
    },
  );
}

enum _Tool { crop, draw, text }

class _Editor extends StatefulWidget {
  const _Editor({
    required this.origin,
    required this.edit,
    required this.onClose,
    required this.onDone,
    super.key,
  });

  final ui.Image origin;

  /// Те, що вже зроблено раніше.
  final PhotoEdit? edit;
  final VoidCallback onClose;
  final ValueChanged<PhotoEdit> onDone;

  @override
  State<_Editor> createState() => _EditorState();
}

class _EditorState extends State<_Editor> {
  /// Місце довкола фото: кути рамки мусять бути, за що взяти.
  static const EdgeInsets _margin = EdgeInsets.fromLTRB(24, 64, 24, 16);

  /// Як далеко від краю рамки його ще беруть, логічних пікселів.
  static const double _reach = 20;

  /// Крок стрілок — така частка сторони.
  static const double _step = 0.02;

  /// Найтонше й найгрубіше чорнило — частки довшої сторони рамки.
  static const double _thin = 0.003;
  static const double _thick = 0.06;

  /// Напис настільки більший за лінію тієї самої товщини.
  static const double _letters = 4;
  static const int _textMax = 256;

  late final PhotoEdit _untouched = PhotoEdit.of(
    Size(widget.origin.width.toDouble(), widget.origin.height.toDouble()),
  );
  late PhotoEdit _edit = widget.edit ?? _untouched;

  /// Попередні стани: кнопка «назад» вертає їх по одному.
  final List<PhotoEdit> _past = <PhotoEdit>[];

  _Tool _tool = _Tool.crop;
  Color _color = inkColors[2];

  /// Від 0 до 1.
  double _weight = 0.3;

  /// Лінія, яку ведуть просто зараз.
  Stroke? _stroke;

  /// Напис, який правлять.
  Caption? _caption;
  final TextEditingController _text = TextEditingController();
  final FocusNode _textFocus = FocusNode();
  final FocusNode _photo = FocusNode();

  /// Що й звідки тягнуть.
  FrameGrip? _grip;
  FrameGrip? _hover;
  Offset _from = Offset.zero;
  PhotoEdit? _before;

  @override
  void dispose() {
    _text.dispose();
    _textFocus.dispose();
    _photo.dispose();
    super.dispose();
  }

  /// Що видно: обрізаючи — усе фото, малюючи — лише те, що від нього лишиться.
  Rect get _shown =>
      _tool == _Tool.crop ? Offset.zero & _edit.size : _edit.frame;

  double get _size => _edit.frame.longestSide * _part;
  double get _part => _thin * math.pow(_thick / _thin, _weight);

  void _become(PhotoEdit edit, {PhotoEdit? from}) => setState(() {
    _past.add(from ?? _edit);
    _edit = edit;
  });

  /// Повертає чи віддзеркалює все фото. Напис, який правлять, стає іншим, а правлять його далі.
  void _swing(PhotoEdit edit) {
    final Caption? caption = _caption;
    final int place = caption == null ? -1 : _edit.inks.indexOf(caption);
    _become(edit);
    _caption = place < 0 ? null : edit.inks[place] as Caption;
  }

  void _undo() => setState(() {
    _edit = _past.removeLast();
    _forgetCaption();
  });

  void _reset() {
    _forgetCaption();
    _become(_untouched);
  }

  void _pick(_Tool tool) => setState(() {
    _dropEmpty();
    _forgetCaption();
    _tool = tool;
  });

  void _forgetCaption() {
    _caption = null;
    _text.clear();
  }

  void _done() {
    widget.onDone(_edit.written);
  }

  // Рамка.

  FrameGrip? _gripAt(Offset at, double scale) {
    final Rect frame = _edit.frame;
    final double reach = _reach / scale;
    if (!frame.inflate(reach).contains(at)) {
      return null;
    }
    // Вузьку рамку інакше не посунути: обидва краї — поруч.
    final double wide = math.min(reach, frame.width / 3);
    final double high = math.min(reach, frame.height / 3);
    return (
      left: at.dx < frame.left + wide,
      top: at.dy < frame.top + high,
      right: at.dx > frame.right - wide,
      bottom: at.dy > frame.bottom - high,
    );
  }

  static MouseCursor _cursorOf(FrameGrip? grip) => switch (grip) {
    null => MouseCursor.defer,
    (left: true, top: true, right: _, bottom: _) ||
    (
      left: _,
      top: _,
      right: true,
      bottom: true,
    ) => SystemMouseCursors.resizeUpLeftDownRight,
    (left: true, top: _, right: _, bottom: true) ||
    (
      left: _,
      top: true,
      right: true,
      bottom: _,
    ) => SystemMouseCursors.resizeUpRightDownLeft,
    (left: true, top: _, right: _, bottom: _) ||
    (
      left: _,
      top: _,
      right: true,
      bottom: _,
    ) => SystemMouseCursors.resizeLeftRight,
    (left: _, top: true, right: _, bottom: _) ||
    (
      left: _,
      top: _,
      right: _,
      bottom: true,
    ) => SystemMouseCursors.resizeUpDown,
    _ => SystemMouseCursors.move,
  };

  /// Стрілки рухають рамку чи напис, а з Shift — правий і нижній край рамки.
  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent || _tool == _Tool.draw) {
      return KeyEventResult.ignored;
    }
    final Offset? way = switch (event.logicalKey) {
      LogicalKeyboardKey.arrowLeft => const Offset(-1, 0),
      LogicalKeyboardKey.arrowRight => const Offset(1, 0),
      LogicalKeyboardKey.arrowUp => const Offset(0, -1),
      LogicalKeyboardKey.arrowDown => const Offset(0, 1),
      _ => null,
    };
    if (way == null) {
      return KeyEventResult.ignored;
    }
    final Offset by = way * _shown.longestSide * _step;
    if (_tool == _Tool.text) {
      _changeCaption((Caption c) => c.copyWith(at: _inside(c.at + by)));
      return KeyEventResult.handled;
    }
    final bool resizes = HardwareKeyboard.instance.isShiftPressed;
    _become(
      _edit.pulled((
        left: false,
        top: false,
        right: resizes && way.dx != 0,
        bottom: resizes && way.dy != 0,
      ), by),
    );
    return KeyEventResult.handled;
  }

  // Напис.

  Offset _inside(Offset at) {
    final Rect frame = _edit.frame;
    return Offset(
      at.dx.clamp(frame.left, frame.right),
      at.dy.clamp(frame.top, frame.bottom),
    );
  }

  Caption? _captionAt(Offset at) {
    for (final PhotoInk ink in _edit.inks.reversed) {
      if (ink is Caption &&
          captionPlace(ink).inflate(ink.size / 4).contains(at)) {
        return ink;
      }
    }
    return null;
  }

  /// Замінює вибраний напис; [quiet] — це продовження попередньої правки, і «назад» її не ділить.
  void _changeCaption(Caption? Function(Caption) change, {bool quiet = false}) {
    final Caption? old = _caption;
    if (old == null) {
      return;
    }
    final Caption? now = change(old);
    final PhotoEdit edit = _edit.replaced(old, now);
    if (quiet) {
      setState(() => _edit = edit);
    } else {
      _become(edit);
    }
    _caption = now;
  }

  void _write([Offset? at]) {
    final Caption caption = Caption(
      _color,
      text: '',
      at: at ?? _edit.frame.center,
      size: _size * _letters,
    );
    _become(_edit.drawn(caption));
    _choose(caption);
  }

  void _choose(Caption caption) {
    setState(() => _caption = caption);
    _text.text = caption.text;
    _textFocus.requestFocus();
  }

  // Вказівник.

  void _down(PointerDownEvent event, Offset at, double scale) {
    if (event.buttons & kPrimaryButton == 0) {
      return;
    }
    _photo.requestFocus();
    _from = at;
    switch (_tool) {
      case _Tool.crop:
        _grip = _gripAt(at, scale);
        _before = _edit;
      case _Tool.draw:
        setState(
          () => _stroke = Stroke(_color, width: _size, points: <Offset>[at]),
        );
      case _Tool.text:
        final Caption? caption = _captionAt(at);
        if (caption == null) {
          _dropEmpty();
          _write(_inside(at));
        } else {
          if (!identical(caption, _caption)) {
            _dropEmpty();
          }
          _choose(caption);
          _before = _edit;
        }
    }
  }

  /// Порожнього напису не видно, а «назад» на нього спинявся б.
  void _dropEmpty() {
    if (_caption case final Caption caption when caption.text.isEmpty) {
      _edit = _edit.replaced(caption, null);
      _caption = null;
      if (_past.isNotEmpty && _past.last.isSame(_edit)) {
        _past.removeLast();
      }
    }
  }

  void _move(Offset at, double scale) {
    if (_stroke case final Stroke stroke) {
      // Дрібніше не видно, а точок було б тисячі.
      if ((at - stroke.points.last).distance * scale >= 1) {
        setState(() => _stroke = stroke.to(at));
      }
      return;
    }
    final PhotoEdit? before = _before;
    if (before == null) {
      return;
    }
    if (_tool == _Tool.text) {
      final Offset by = at - _from;
      _from = at;
      _changeCaption(
        (Caption c) => c.copyWith(at: _inside(c.at + by)),
        quiet: true,
      );
    } else if (_grip case final FrameGrip grip) {
      setState(() => _edit = before.pulled(grip, at - _from));
    }
  }

  void _up() {
    final Stroke? stroke = _stroke;
    final PhotoEdit? before = _before;
    _stroke = null;
    _before = null;
    _grip = null;
    if (stroke != null) {
      _become(_edit.drawn(stroke));
    } else if (before != null && !identical(before, _edit)) {
      _become(_edit, from: before);
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return WindowLayer(
      label: l10n.photoEditor,
      closeLabel: l10n.actionCancel,
      onClose: widget.onClose,
      buttons: <Widget>[
        IconButton.filledTonal(
          onPressed: _past.isEmpty ? null : _undo,
          tooltip: l10n.photoUndo,
          icon: const AppIconView(AppIcon.photoUndo),
        ),
      ],
      child: CallbackShortcuts(
        bindings: <ShortcutActivator, VoidCallback>{
          if (_past.isNotEmpty)
            const SingleActivator(LogicalKeyboardKey.keyZ, control: true):
                _undo,
        },
        child: Column(
          children: <Widget>[
            Expanded(
              child: Padding(
                padding: _margin,
                child: LayoutBuilder(builder: _stage),
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 560),
                child: _tools(l10n),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _stage(BuildContext context, BoxConstraints room) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Rect shown = _shown;
    final double scale = math.min(
      room.maxWidth / shown.width,
      room.maxHeight / shown.height,
    );
    if (!scale.isFinite || scale <= 0) {
      return const SizedBox.shrink();
    }
    final Size size = shown.size * scale;
    // Рамку беруть і трохи ззовні фото, тож вказівник ловить усе місце.
    final Offset corner = Offset(
      (room.maxWidth - size.width) / 2,
      (room.maxHeight - size.height) / 2,
    );
    Offset photoAt(Offset at) => (at - corner) / scale + shown.topLeft;
    final Rect cut = _edit.cut;
    return Focus(
      focusNode: _photo,
      onKeyEvent: _onKey,
      child: Semantics(
        container: true,
        image: true,
        label: l10n.photoEditorSize(cut.width.toInt(), cut.height.toInt()),
        child: MouseRegion(
          cursor: switch (_tool) {
            _Tool.crop => _cursorOf(_grip ?? _hover),
            _Tool.draw => SystemMouseCursors.precise,
            _Tool.text => SystemMouseCursors.click,
          },
          onHover: (PointerHoverEvent event) {
            if (_tool == _Tool.crop) {
              final FrameGrip? over = _gripAt(
                photoAt(event.localPosition),
                scale,
              );
              if (over != _hover) {
                setState(() => _hover = over);
              }
            }
          },
          child: Listener(
            key: const ValueKey<String>('photo-stage'),
            behavior: HitTestBehavior.opaque,
            onPointerDown: (PointerDownEvent event) =>
                _down(event, photoAt(event.localPosition), scale),
            onPointerMove: (PointerMoveEvent event) =>
                _move(photoAt(event.localPosition), scale),
            onPointerUp: (_) => _up(),
            onPointerCancel: (_) => _up(),
            child: SizedBox.expand(
              child: CustomPaint(
                painter: _EditPainter(
                  image: widget.origin,
                  edit: _edit,
                  stroke: _stroke,
                  caption: _tool == _Tool.text ? _caption : null,
                  shown: shown,
                  place: corner & size,
                  crops: _tool == _Tool.crop,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _tools(AppLocalizations l10n) => Column(
    mainAxisSize: MainAxisSize.min,
    spacing: 8,
    children: <Widget>[
      if (_tool != _Tool.crop) _inkRow(l10n),
      if (_tool == _Tool.text) _textRow(l10n),
      Wrap(
        alignment: WrapAlignment.center,
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: 8,
        runSpacing: 8,
        children: <Widget>[
          for (final (_Tool tool, String label) in <(_Tool, String)>[
            (_Tool.crop, l10n.photoCrop),
            (_Tool.draw, l10n.photoDraw),
            (_Tool.text, l10n.photoText),
          ])
            ChoiceChip(
              label: Text(label),
              selected: _tool == tool,
              onSelected: (_) => _pick(tool),
            ),
          IconButton(
            onPressed: () => _swing(_edit.turned()),
            tooltip: l10n.photoTurn,
            icon: const AppIconView(AppIcon.viewerRotate),
          ),
          IconButton(
            onPressed: () => _swing(_edit.flipped()),
            tooltip: l10n.photoFlip,
            icon: const AppIconView(AppIcon.photoFlip),
          ),
          TextButton(
            onPressed: _edit.isNone ? null : _reset,
            child: Text(l10n.photoReset),
          ),
          FilledButton(onPressed: _done, child: Text(l10n.photoDone)),
        ],
      ),
    ],
  );

  Widget _inkRow(AppLocalizations l10n) {
    final Color now = _caption?.color ?? _color;
    return Wrap(
      alignment: WrapAlignment.center,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: <Widget>[
        for (final (int index, Color color) in inkColors.indexed)
          Semantics(
            container: true,
            button: true,
            selected: color == now,
            label: l10n.photoColor(index + 1, inkColors.length),
            child: InkResponse(
              radius: 20,
              onTap: () {
                setState(() => _color = color);
                _changeCaption((Caption c) => c.copyWith(color: color));
              },
              child: Padding(
                padding: const EdgeInsets.all(4),
                child: CustomPaint(
                  size: const Size.square(28),
                  painter: _DotPainter(color, on: color == now),
                ),
              ),
            ),
          ),
        SizedBox(
          width: 180,
          child: Slider(
            value: _weight,
            semanticFormatterCallback: (double value) =>
                l10n.photoThickness((value * 100).round()),
            onChanged: (double value) {
              setState(() => _weight = value);
              _changeCaption(
                (Caption c) => c.copyWith(size: _size * _letters),
                quiet: true,
              );
            },
          ),
        ),
      ],
    );
  }

  Widget _textRow(AppLocalizations l10n) => _caption == null
      ? OutlinedButton(onPressed: _write, child: Text(l10n.photoTextAdd))
      : Row(
          spacing: 8,
          children: <Widget>[
            Expanded(
              child: EntryField(
                controller: _text,
                focusNode: _textFocus,
                label: l10n.photoText,
                maxLength: _textMax,
                maxLines: 3,
                onChanged: () => _changeCaption(
                  (Caption c) => c.copyWith(text: _text.text),
                  quiet: true,
                ),
                onSubmitted: () {},
              ),
            ),
            IconButton(
              onPressed: () {
                _changeCaption((_) => null);
                _text.clear();
              },
              tooltip: l10n.photoTextRemove,
              icon: const AppIconView(AppIcon.delete),
            ),
          ],
        );
}

class _EditPainter extends CustomPainter {
  const _EditPainter({
    required this.image,
    required this.edit,
    required this.stroke,
    required this.caption,
    required this.shown,
    required this.place,
    required this.crops,
  });

  final ui.Image image;
  final PhotoEdit edit;
  final Stroke? stroke;

  /// Вибраний напис: довкола нього — рамка.
  final Caption? caption;

  /// Яка частина фото [place] займає.
  final Rect shown;
  final Rect place;
  final bool crops;

  @override
  void paint(Canvas canvas, Size size) {
    final double scale = place.width / shown.width;
    canvas
      ..save()
      ..clipRect(place)
      ..translate(place.left, place.top)
      ..scale(scale)
      ..translate(-shown.left, -shown.top);
    paintOrigin(canvas, image, edit);
    for (final PhotoInk ink in edit.inks) {
      paintInk(canvas, ink);
    }
    if (stroke case final Stroke stroke) {
      paintInk(canvas, stroke);
    }
    canvas.restore();
    Rect onScreen(Rect part) => Rect.fromLTRB(
      place.left + (part.left - shown.left) * scale,
      place.top + (part.top - shown.top) * scale,
      place.left + (part.right - shown.left) * scale,
      place.top + (part.bottom - shown.top) * scale,
    );
    if (caption case final Caption caption) {
      _outline(canvas, onScreen(captionPlace(caption)).inflate(4), 1);
    }
    if (crops) {
      final Rect frame = onScreen(edit.frame);
      canvas
        ..save()
        ..clipRect(frame, clipOp: ui.ClipOp.difference)
        ..drawRect(place, Paint()..color = _shade)
        ..restore();
      _outline(canvas, frame, 1);
      _grips(canvas, frame);
    }
  }

  static const Color _light = Color.from(alpha: 1, red: 1, green: 1, blue: 1);
  static const Color _shade = Color.from(alpha: 0.6, red: 0, green: 0, blue: 0);

  /// Світла лінія з темною довкола: видно на будь-якому фото.
  static void _outline(Canvas canvas, Rect rect, double width) {
    final Paint paint = Paint()..style = PaintingStyle.stroke;
    canvas
      ..drawRect(
        rect,
        paint
          ..color = _shade
          ..strokeWidth = width + 2,
      )
      ..drawRect(
        rect,
        paint
          ..color = _light
          ..strokeWidth = width,
      );
  }

  static void _grips(Canvas canvas, Rect frame) {
    final Paint paint = Paint()
      ..color = _light
      ..strokeWidth = 4
      ..strokeCap = StrokeCap.round;
    final double long = math.min(18, frame.shortestSide / 3);
    for (final (Offset corner, double x, double y)
        in <(Offset, double, double)>[
          (frame.topLeft, 1, 1),
          (frame.topRight, -1, 1),
          (frame.bottomLeft, 1, -1),
          (frame.bottomRight, -1, -1),
        ]) {
      canvas
        ..drawLine(corner, corner.translate(x * long, 0), paint)
        ..drawLine(corner, corner.translate(0, y * long), paint);
    }
  }

  @override
  bool shouldRepaint(_EditPainter old) =>
      !identical(old.edit, edit) ||
      !identical(old.stroke, stroke) ||
      !identical(old.caption, caption) ||
      old.shown != shown ||
      old.place != place ||
      old.crops != crops;
}

class _DotPainter extends CustomPainter {
  const _DotPainter(this.color, {required this.on});

  final Color color;
  final bool on;

  @override
  void paint(Canvas canvas, Size size) {
    final Offset center = size.center(Offset.zero);
    final double radius = size.shortestSide / 2;
    canvas.drawCircle(center, radius - (on ? 5 : 2), Paint()..color = color);
    canvas.drawCircle(
      center,
      radius - 1,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = on ? 2 : 1
        ..color = _EditPainter._light.withValues(alpha: on ? 1 : 0.4),
    );
  }

  @override
  bool shouldRepaint(_DotPainter old) => old.color != color || old.on != on;
}
