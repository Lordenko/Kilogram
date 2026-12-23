import 'package:material_ui/material_ui.dart';

/// «Скасувати» в панелі питання: бере фокус сама, щоб випадковий Enter нічого не зробив, а зчитувач
/// екрана не лишився там, де питання викликали.
class CancelButton extends StatefulWidget {
  const CancelButton({required this.label, required this.onPressed, super.key});

  final String label;
  final VoidCallback onPressed;

  @override
  State<CancelButton> createState() => _CancelButtonState();
}

class _CancelButtonState extends State<CancelButton> {
  final FocusNode _focus = FocusNode();

  @override
  void initState() {
    super.initState();
    // Не `autofocus`: питання приходить із меню, а закрите меню повертає фокус туди, де його
    // відкрили, — і `autofocus` мовчки поступається (AUDIT.md U17).
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _focus.requestFocus();
      }
    });
  }

  @override
  void dispose() {
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => TextButton(
    focusNode: _focus,
    onPressed: widget.onPressed,
    child: Text(widget.label),
  );
}
