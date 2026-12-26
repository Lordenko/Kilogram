import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../chats/library.dart';
import '../chats/pictures.dart';
import '../core/panel.dart';

/// Власне емодзі картинкою. Доки її немає чи з вимкненим автозавантаженням — звичайне, яке за ним
/// стоїть: місце те саме, тож текст не зсувається.
class EmojiFace extends StatefulWidget {
  const EmojiFace(
    this.id, {
    required this.text,
    required this.style,
    this.side,
    super.key,
  });

  /// Номер документа.
  final int id;

  /// Звичайне емодзі; порожнє — взяти з самого документа.
  final String text;

  /// Розмір і колір тексту довкола: ним фарбують одноколірне.
  final TextStyle style;

  /// `null` — у розмір тексту.
  final double? side;

  /// Картинка трохи більша за літери, як у зразка.
  static double sideFor(BuildContext context, TextStyle style) =>
      MediaQuery.textScalerOf(context).scale(style.fontSize ?? 14) * 1.35;

  @override
  State<EmojiFace> createState() => _EmojiFaceState();
}

class _EmojiFaceState extends State<EmojiFace> {
  Library? _library;
  StockDoc? _doc;
  ui.Image? _image;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final Library? library = LibraryScope.of(context);
    if (!identical(library, _library)) {
      _leave(widget.id);
      _library = library;
      _enter();
    }
  }

  @override
  void didUpdateWidget(EmojiFace old) {
    super.didUpdateWidget(old);
    if (old.id != widget.id) {
      _leave(old.id);
      _enter();
    }
  }

  @override
  void dispose() {
    _leave(widget.id);
    super.dispose();
  }

  void _enter() {
    if (_library case final Library library) {
      library
        ..addListener(_look)
        ..pictures.addListener(_look)
        ..hold(widget.id);
      _read(library);
    }
  }

  void _leave(int id) {
    _library
      ?..removeListener(_look)
      ..pictures.removeListener(_look)
      ..release(id);
    _doc = null;
    _image = null;
  }

  void _read(Library library) {
    _doc = library[widget.id];
    final Pictures pictures = library.pictures;
    _image =
        pictures[(widget.id, PictureSize.small)] ??
        pictures[(widget.id, PictureSize.tiny)];
  }

  /// Чужа картинка прийшла — перебудовувати нема чого: емодзі на екрані бувають сотні.
  void _look() {
    final (StockDoc? doc, ui.Image? image) = (_doc, _image);
    _read(_library!);
    if (!identical(doc, _doc) || !identical(image, _image)) {
      setState(() {});
    }
  }

  @override
  Widget build(BuildContext context) {
    final String text = widget.text.isEmpty ? _doc?.emoji ?? '' : widget.text;
    final bool tint = _doc?.tint ?? false;
    return Semantics(
      label: text,
      excludeSemantics: true,
      child: SizedBox.square(
        dimension: widget.side ?? EmojiFace.sideFor(context, widget.style),
        child: _image == null
            ? FittedBox(
                child: Text(
                  text,
                  textScaler: TextScaler.noScaling,
                  style: widget.style,
                ),
              )
            : RawImage(
                image: _image,
                filterQuality: FilterQuality.medium,
                color: tint ? widget.style.color : null,
                colorBlendMode: tint ? BlendMode.srcIn : null,
              ),
      ),
    );
  }
}
