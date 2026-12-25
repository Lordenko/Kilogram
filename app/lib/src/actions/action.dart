import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../design/generated.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_slots.dart' show MessageAction;

/// Дія: назва, скорочення й умова в одному місці. Меню, клавіші, смуга вибраного й наступні фази
/// беруть її звідси, а не описують удруге (`ARCHITECTURE.md` §1.17).
///
/// [T] — із чим її роблять: повідомлення, вибрані повідомлення, чати.
@immutable
class AppAction<T> {
  const AppAction(
    this.id, {
    required this.icon,
    required this.name,
    required this.when,
    required this.run,
    this.keys = const <SingleActivator>[],
    this.danger = false,
  });

  /// Сталий: за ним людина колись призначить своє скорочення.
  final String id;
  final AppIcon icon;
  final String Function(AppLocalizations l10n, T of) name;

  /// Чи є ця дія зараз. Чого не можна, того немає ні в меню, ні з клавіатури.
  final bool Function(T of) when;
  final void Function(T of) run;

  /// Скорочення, доки людина не вибрала своїх.
  final List<SingleActivator> keys;

  /// Назад не повернути.
  final bool danger;

  MessageAction bind(AppLocalizations l10n, T of) =>
      (icon: icon, label: name(l10n, of), run: () => run(of), danger: danger);
}

/// Ті з [all], що можна зробити з [of], готові до показу.
List<MessageAction> bound<T>(
  Iterable<AppAction<T>> all,
  AppLocalizations l10n,
  T of,
) => <MessageAction>[
  for (final AppAction<T> one in all)
    if (one.when(of)) one.bind(l10n, of),
];

/// Робить дію, на яку вказує клавіша. `false` — такої немає або зараз її не можна.
bool pressed<T>(Iterable<AppAction<T>> all, T of, KeyEvent event) {
  // Затиснута клавіша не мусить видалити й наступне.
  if (event is! KeyDownEvent) {
    return false;
  }
  for (final AppAction<T> one in all) {
    final bool mine = one.keys.any(
      (SingleActivator key) => key.accepts(event, HardwareKeyboard.instance),
    );
    if (mine && one.when(of)) {
      one.run(of);
      return true;
    }
  }
  return false;
}
