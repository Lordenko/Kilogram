import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Повідомлення, для яких вибирають чат, а потім — що з ними прибрати.
@immutable
final class Forwarding {
  const Forwarding(this.message, {required this.from, required this.author});

  final Message message;

  /// З якого чату.
  final int from;

  /// Хто написав, словами.
  final String author;
}
