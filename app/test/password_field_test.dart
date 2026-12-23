import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/widgets/password_field.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

void main() {
  late PasswordController controller;
  setUp(() => controller = PasswordController());
  tearDown(() => controller.dispose());

  Future<void> show(WidgetTester tester) => tester.pumpWidget(
    lookApp(
      home: Scaffold(
        body: PasswordField(
          controller: controller,
          label: 'x',
          autofocus: true,
        ),
      ),
    ),
  );

  Future<void> chord(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(key);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
  }

  testWidgets('asks the input method to treat the text as a secret', (
    WidgetTester tester,
  ) async {
    await show(tester);
    final Map<String, dynamic> sent = tester.testTextInput.setClientArgs!;
    expect(sent['obscureText'], isTrue);
    expect(sent['autocorrect'], isFalse);
    expect(sent['enableSuggestions'], isFalse);
    expect(sent['enableIMEPersonalizedLearning'], isFalse);
    expect(
      (sent['inputType'] as Map<String, dynamic>)['name'],
      'TextInputType.visiblePassword',
    );
    // Автозаповнення поля не бачить.
    expect(sent['autofill'], isNull);
  });

  testWidgets('neither keys nor a mouse copy the text', (
    WidgetTester tester,
  ) async {
    final List<String> clipboard = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (MethodCall call) async {
        if (call.method.startsWith('Clipboard.set')) {
          clipboard.add(call.method);
        }
        return null;
      },
    );
    await show(tester);
    await tester.enterText(find.byType(TextField), 'correct horse');
    await chord(tester, LogicalKeyboardKey.keyA);
    await chord(tester, LogicalKeyboardKey.keyC);
    await chord(tester, LogicalKeyboardKey.keyX);
    await tester.longPress(find.byType(TextField));
    await tester.tap(find.byType(TextField), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    expect(clipboard, isEmpty);
    expect(find.byType(AdaptiveTextSelectionToolbar), findsNothing);
    expect(controller.length, 'correct horse'.length);
  });

  testWidgets('a taken password does not come back with undo', (
    WidgetTester tester,
  ) async {
    await show(tester);
    await tester.enterText(find.byType(TextField), 'correct horse');
    // Історія зберігає крок із затримкою.
    await tester.pump(const Duration(seconds: 1));
    expect(controller.take(), 'correct horse');
    await tester.pump(const Duration(seconds: 1));
    expect(controller.length, 0);

    await tester.tap(find.byType(TextField));
    await tester.pump();
    await chord(tester, LogicalKeyboardKey.keyZ);
    await tester.pump(const Duration(seconds: 1));
    expect(controller.length, 0);
  });

  testWidgets('length counts characters, not UTF-16 units', (
    WidgetTester tester,
  ) async {
    await show(tester);
    await tester.enterText(find.byType(TextField), 'пароль🙂');
    expect(controller.length, 7);
  });
}
