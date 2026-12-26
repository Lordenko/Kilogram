import 'dart:async';
import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support.dart' show moves;

/// Справжні шрифти замість тестового, де кожна літера — квадрат: розміри дизайну мають зміст лише з
/// ними.
Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  TestWidgetsFlutterBinding.ensureInitialized();
  final List<Object?> families = jsonDecode(
    await rootBundle.loadString('FontManifest.json'),
  ) as List<Object?>;
  for (final Object? entry in families) {
    final Map<String, Object?> family = entry! as Map<String, Object?>;
    final FontLoader loader = FontLoader(family['family']! as String);
    for (final Object? font in family['fonts']! as List<Object?>) {
      loader.addFont(
        rootBundle.load((font! as Map<String, Object?>)['asset']! as String),
      );
    }
    await loader.load();
  }
  // Що робить застосунок, перевіряємо без руху: так само він мусить працювати й у того, хто рух
  // вимкнув. Сам рух — у `motion_test.dart`.
  setUp(() => moves(on: false));
  await testMain();
}
