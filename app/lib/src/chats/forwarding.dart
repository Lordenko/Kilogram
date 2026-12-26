import '../core/core_client.dart';

/// Що пересилають, доки вибирають куди.
class Forwarding {
  const Forwarding(this.messages, {required this.from, required this.author});

  /// Щонайменше одне, від найстарішого.
  final List<Message> messages;
  final int from;

  /// Чиї вони: кілька авторів — через кому.
  final String author;

  Message get message => messages.first;

  List<int> get ids => <int>[for (final Message one in messages) one.id];
}
