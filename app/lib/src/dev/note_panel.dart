import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

/// Нотатка живої перевірки «після блокування тексту немає» (`PIPELINE.md`): поки немає чатів, це
/// єдиний текст, який проходить увесь шлях від поля до бази й назад. Лише збірка розробника.
class NotePanel extends StatefulWidget {
  const NotePanel({required this.note, required this.onSave, super.key});

  final String note;
  final ValueChanged<String> onSave;

  @override
  State<NotePanel> createState() => _NotePanelState();
}

class _NotePanelState extends State<NotePanel> {
  // Коротка мітка нічого не доводить: `free` у glibc псує її й сам (AUDIT.md W8).
  static const int _length = 48 * 1024;

  final TextEditingController _text = TextEditingController();

  void _save(String mark) {
    if (mark.isNotEmpty) {
      widget.onSave('$mark ' * (_length ~/ (mark.length + 1)));
    }
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        if (widget.note.isNotEmpty)
          Text(
            widget.note.substring(0, math.min(200, widget.note.length)),
            maxLines: 3,
            overflow: TextOverflow.ellipsis,
          ),
        TextField(controller: _text, onSubmitted: _save),
      ],
    );
  }
}
