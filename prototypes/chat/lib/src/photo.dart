import 'dart:async';
import 'dart:collection';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import 'rust/api.dart' as rust;

/// Фото з сирих пікселів Rust: декодерів Flutter на цьому шляху немає (інваріант 10).
class PhotoView extends StatefulWidget {
  const PhotoView({required this.id, required this.size, super.key});

  final int id;
  final rust.PhotoSize size;

  @override
  State<PhotoView> createState() => _PhotoViewState();
}

class _PhotoViewState extends State<PhotoView> {
  ui.Image? _image;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    final ui.Image image = await _photos.load(widget.id, widget.size);
    if (mounted) {
      setState(() => _image = image);
    } else {
      image.dispose();
    }
  }

  @override
  void dispose() {
    _image?.dispose();
    super.dispose();
  }

  // Розмір відомий до пікселів: інакше рядок змінив би висоту, коли фото прийде.
  @override
  Widget build(BuildContext context) => SizedBox(
    width: widget.size.width.toDouble(),
    height: widget.size.height.toDouble(),
    child: _image == null
        ? const ColoredBox(color: Color(0xff30363d))
        : RawImage(image: _image),
  );
}

final _Photos _photos = _Photos();

/// Останні фото в межах фіксованого бюджету: без нього кожен прогін лишав би картинки в пам'яті GPU.
class _Photos {
  static const int _budget = 32 * 1024 * 1024;

  final LinkedHashMap<int, ui.Image> _images = LinkedHashMap<int, ui.Image>();
  int _bytes = 0;

  /// Копію віддаємо у власність віджета: викинута з кешу картинка ще може бути на екрані.
  Future<ui.Image> load(int id, rust.PhotoSize size) async {
    final ui.Image? kept = _images.remove(id);
    if (kept != null) {
      _images[id] = kept;
      return kept.clone();
    }
    final ui.Image image = await _decode(rust.photo(id: id), size);
    final ui.Image copy = image.clone();
    // Поки чекали, те саме фото міг принести інший рядок.
    _drop(id);
    _images[id] = image;
    _bytes += _sizeOf(image);
    while (_bytes > _budget) {
      _drop(_images.keys.first);
    }
    return copy;
  }

  void _drop(int id) {
    final ui.Image? image = _images.remove(id);
    if (image != null) {
      _bytes -= _sizeOf(image);
      image.dispose();
    }
  }

  static int _sizeOf(ui.Image image) => image.width * image.height * 4;

  static Future<ui.Image> _decode(Uint8List rgba, rust.PhotoSize size) async {
    final ui.ImmutableBuffer buffer = await ui.ImmutableBuffer.fromUint8List(
      rgba,
    );
    final ui.ImageDescriptor descriptor = ui.ImageDescriptor.raw(
      buffer,
      width: size.width,
      height: size.height,
      pixelFormat: ui.PixelFormat.rgba8888,
    );
    final ui.Codec codec = await descriptor.instantiateCodec();
    try {
      return (await codec.getNextFrame()).image;
    } finally {
      codec.dispose();
      descriptor.dispose();
      buffer.dispose();
    }
  }
}
