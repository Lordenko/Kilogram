import 'package:material_ui/material_ui.dart';

/// Проміжок між елементами екрана.
const double screenGap = 16;

/// Стовпчик посередині вікна. Мале вікно чи довгий переклад прокручується, а не обрізається.
class ScreenBody extends StatelessWidget {
  const ScreenBody({required this.children, this.maxWidth = 420, super.key});

  final double maxWidth;

  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.all(screenGap),
            child: ConstrainedBox(
              constraints: BoxConstraints(maxWidth: maxWidth),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                spacing: screenGap,
                children: children,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class ScreenTitle extends StatelessWidget {
  const ScreenTitle(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Text(
    text,
    style: Theme.of(context).textTheme.headlineSmall,
    textAlign: TextAlign.center,
  );
}

/// Відповідь ядра про невдачу: кольором теми й уголос для зчитувача екрана.
class ErrorNote extends StatelessWidget {
  const ErrorNote(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Semantics(
    liveRegion: true,
    child: Text(
      text,
      style: TextStyle(color: Theme.of(context).colorScheme.error),
      textAlign: TextAlign.center,
    ),
  );
}
