import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

final AppLocalizations l10n = lookupAppLocalizations(const Locale('en'));

void main() {
  late MessageController controller;
  late List<String> sent;
  late int changes;

  setUp(() {
    controller = MessageController();
    sent = <String>[];
    changes = 0;
  });
  tearDown(() => controller.dispose());

  Future<void> show(
    WidgetTester tester, {
    int maxLength = 20,
    bool canMark = true,
  }) async {
    final FocusNode focus = FocusNode();
    addTearDown(focus.dispose);
    await tester.pumpWidget(
      lookApp(
        home: Scaffold(
          body: MessageField(
            controller: controller,
            focusNode: focus,
            label: 'x',
            maxLength: maxLength,
            canMark: canMark,
            onChanged: () => changes++,
            onSubmitted: () {
              sent.add(controller.text);
              controller.text = '';
            },
          ),
        ),
      ),
    );
    focus.requestFocus();
    await tester.pump();
  }

  /// Як веде рушій: спершу клавіша, а незайнята — дія методу вводу.
  Future<void> press(
    WidgetTester tester, {
    LogicalKeyboardKey key = LogicalKeyboardKey.enter,
    int repeats = 0,
  }) async {
    bool taken = await tester.sendKeyDownEvent(key);
    for (int n = 0; n <= repeats; n++) {
      if (!taken) {
        await tester.testTextInput.receiveAction(TextInputAction.send);
      }
      if (n < repeats) {
        // Повтор приходить кадрами пізніше, коли нове поле вже під'єдналось.
        await tester.pump();
        await tester.pump();
        taken = await tester.sendKeyRepeatEvent(key);
      }
    }
    await tester.sendKeyUpEvent(key);
    await tester.pump();
  }

  Future<void> chord(
    WidgetTester tester,
    LogicalKeyboardKey hold,
    LogicalKeyboardKey key,
  ) async {
    await tester.sendKeyDownEvent(hold);
    await tester.sendKeyEvent(key);
    await tester.sendKeyUpEvent(hold);
    await tester.pump();
  }

  testWidgets('one line stands in the middle, more lines grow to a limit', (
    WidgetTester tester,
  ) async {
    await show(tester, maxLength: 4096);
    final Finder field = find.byType(MessageField);
    final Finder text = find.byType(EditableText);
    expect(tester.getSize(field).height, 46);
    expect(
      tester.getCenter(text).dy,
      closeTo(tester.getCenter(field).dy, 0.51),
    );
    controller.text = 'x\n' * 3;
    await tester.pump();
    expect(tester.getSize(field).height, greaterThan(70));
    controller.text = 'x\n' * 60;
    await tester.pump();
    expect(tester.getSize(field).height, 224);
  });

  testWidgets('enter sends, shift and enter starts a new line', (
    WidgetTester tester,
  ) async {
    await show(tester);
    await tester.enterText(find.byType(TextField), 'one');
    await chord(tester, LogicalKeyboardKey.shiftLeft, LogicalKeyboardKey.enter);
    expect(controller.text, 'one\n');
    expect(changes, 2, reason: 'a new line is a change too');
    expect(sent, isEmpty);
    await press(tester);
    await tester.pump();
    expect(sent, <String>['one\n']);
    await tester.enterText(find.byType(TextField), 'two');
    await press(tester, key: LogicalKeyboardKey.numpadEnter);
    expect(sent.last, 'two');
  });

  testWidgets('enter belongs to the input method while a word is composed', (
    WidgetTester tester,
  ) async {
    await show(tester);
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'ni hao',
        selection: TextSelection.collapsed(offset: 6),
        composing: TextRange(start: 0, end: 6),
      ),
    );
    await tester.pump();
    await press(tester);
    await chord(tester, LogicalKeyboardKey.shiftLeft, LogicalKeyboardKey.enter);
    expect(sent, isEmpty);
    expect(controller.text, 'ni hao');
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: '你好',
        selection: TextSelection.collapsed(offset: 2),
      ),
    );
    await tester.pump();
    await press(tester);
    expect(sent, <String>['你好']);
  });

  // Клавіша випереджає текст попередніх: надіслати вже за нею — загубити останню літеру.
  testWidgets('the last letter is not left behind', (
    WidgetTester tester,
  ) async {
    await show(tester);
    await tester.enterText(find.byType(TextField), 'h');
    expect(await tester.sendKeyDownEvent(LogicalKeyboardKey.enter), isFalse);
    expect(sent, isEmpty);
    await tester.enterText(find.byType(TextField), 'hi');
    await tester.testTextInput.receiveAction(TextInputAction.send);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.enter);
    expect(sent, <String>['hi']);
  });

  testWidgets('a held enter does not send again and again', (
    WidgetTester tester,
  ) async {
    await show(tester);
    await press(tester, repeats: 2);
    expect(sent, hasLength(1));
  });

  // Історія зберігає крок із затримкою: надіслане до неї мусить зникнути так само.
  for (final int typed in <int>[0, 1000]) {
    testWidgets('sent text does not come back with undo after $typed ms', (
      WidgetTester tester,
    ) async {
      await show(tester);
      await tester.enterText(find.byType(TextField), 'secret');
      await tester.pump(Duration(milliseconds: typed));
      await press(tester);
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 1));
      expect(sent, <String>['secret']);
      await chord(
        tester,
        LogicalKeyboardKey.controlLeft,
        LogicalKeyboardKey.keyZ,
      );
      await tester.pump(const Duration(seconds: 1));
      expect(controller.text, isEmpty);
    });
  }

  testWidgets('typing goes on right after sending', (
    WidgetTester tester,
  ) async {
    await show(tester);
    await tester.enterText(find.byType(TextField), 'one');
    await press(tester);
    await tester.pump();
    await tester.pump();
    // Без фокуса поля, який дав би `enterText`: чи метод вводу справді під'єднано.
    expect(tester.testTextInput.hasAnyClients, isTrue);
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'two',
        selection: TextSelection.collapsed(offset: 3),
      ),
    );
    await tester.pump();
    expect(controller.text, 'two');
  });

  testWidgets('the limit counts UTF-16 and does not split a character', (
    WidgetTester tester,
  ) async {
    await show(tester);
    await tester.enterText(find.byType(TextField), 'a' * 30);
    expect(controller.text.length, 20);
    await tester.pump();
    expect(find.text('20 / 20'), findsOneWidget);
    await tester.enterText(find.byType(TextField), 'a${'🙂' * 15}');
    expect(controller.text, 'a${'🙂' * 9}');
  });

  testWidgets('the keyboard is asked neither to learn nor to help', (
    WidgetTester tester,
  ) async {
    await show(tester);
    final Map<String, dynamic> asked = tester.testTextInput.setClientArgs!;
    expect(asked['autocorrect'], isFalse);
    expect(asked['enableSuggestions'], isFalse);
    expect(asked['enableIMEPersonalizedLearning'], isFalse);
    expect(asked['autofill'], isNull);
  });

  testWidgets('no spoiler is promised where only words are sent', (
    WidgetTester tester,
  ) async {
    // У вузькому вікні меню ховає останні пункти під «ще».
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(2400, 900);
    addTearDown(tester.view.reset);
    for (final bool canMark in <bool>[true, false]) {
      await show(tester, canMark: canMark);
      controller.text = 'secret';
      await tester.pump();
      final EditableTextState field = tester.state(find.byType(EditableText));
      field.widget.controller.selection = const TextSelection(
        baseOffset: 0,
        extentOffset: 6,
      );
      field.widget.focusNode.requestFocus();
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await chord(
        tester,
        LogicalKeyboardKey.shiftLeft,
        LogicalKeyboardKey.keyP,
      );
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      expect(controller.value.marks.length, canMark ? 1 : 0);
      await tester.tapAt(
        tester.getTopLeft(find.byType(EditableText)) + const Offset(12, 8),
        buttons: kSecondaryMouseButton,
      );
      await tester.pumpAndSettle();
      expect(find.text('Copy'), findsOneWidget);
      expect(
        find.text(l10n.talkSpoiler),
        canMark ? findsOneWidget : findsNothing,
      );
      field.hideToolbar();
      await tester.pumpAndSettle();
    }
  });
}
