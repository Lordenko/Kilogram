import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../bubble.dart';
import '../history.dart';

/// Список повідомлень, однаковий для сценаріїв: різниться лише тим, чим зроблено.
abstract class ChatList extends StatefulWidget {
  const ChatList({required this.history, required this.openAt, super.key});

  final History history;

  /// З якого повідомлення почати: перше непрочитане.
  final int openAt;

  @override
  ChatListState<ChatList> createState();
}

abstract class ChatListState<T extends ChatList> extends State<T> {
  final Map<int, _RowState> _rows = <int, _RowState>{};
  int _shown = 0;
  bool _scheduled = false;

  History get history => widget.history;

  /// Скільки повідомлень уже в списку: менше за [History.length], поки вхідні чекають кадру.
  int get shown => _shown;

  ScrollController get scroll;

  @override
  void initState() {
    super.initState();
    _shown = history.length;
    history.addListener(_onIncoming);
  }

  @override
  void dispose() {
    history.removeListener(_onIncoming);
    scroll.dispose();
    super.dispose();
  }

  /// Ставить верх повідомлення [id] на верх списку.
  Future<void> jumpTo(int id);

  /// Прокручує до старіших на [pixels]; від'ємне — до новіших. Як колесо миші.
  void scrollUp(double pixels);

  /// У списку стало на [count] новіших більше; викликається до перебудови.
  void appended(int count);

  // Усі вхідні кадру — однією зміною: `scrollview_observer` запам'ятовує опору один раз на кадр.
  void _onIncoming() {
    if (_scheduled) {
      return;
    }
    _scheduled = true;
    SchedulerBinding.instance.scheduleFrameCallback((_) {
      _scheduled = false;
      if (mounted) {
        final int count = history.length - _shown;
        appended(count);
        setState(() => _shown += count);
      }
    });
  }

  Widget row(int id) => _Row(id: id, list: this, key: ValueKey<int>(id));

  RenderObject? renderOf(int id) => _rows[id]?.context.findRenderObject();

  /// Відстань від верху списку до верху повідомлення; `null` — його не розкладено.
  double? topOf(int id) {
    final RenderObject? box = renderOf(id);
    final RenderObject? list = context.findRenderObject();
    if (box is! RenderBox || !box.attached || list is! RenderBox) {
      return null;
    }
    return box.localToGlobal(Offset.zero, ancestor: list).dy;
  }

  double? bottomOf(int id) {
    final RenderObject? box = renderOf(id);
    final double? top = topOf(id);
    return top == null || box is! RenderBox ? null : top + box.size.height;
  }

  /// Найстаріше й найновіше повідомлення, цілком видимі на екрані.
  (int, int)? get visible {
    final double height = context.size!.height;
    int? first;
    int? last;
    for (final int id in _rows.keys) {
      final double? top = topOf(id);
      if (top == null || top < 0 || bottomOf(id)! > height) {
        continue;
      }
      first = first == null || id < first ? id : first;
      last = last == null || id > last ? id : last;
    }
    return first == null ? null : (first, last!);
  }
}

class _Row extends StatefulWidget {
  const _Row({required this.id, required this.list, super.key});

  final int id;
  final ChatListState<ChatList> list;

  @override
  State<_Row> createState() => _RowState();
}

class _RowState extends State<_Row> {
  @override
  void initState() {
    super.initState();
    widget.list._rows[widget.id] = this;
  }

  @override
  void dispose() {
    // Після стрибка новий рядок того самого повідомлення міг з'явитись раніше, ніж зник старий.
    if (widget.list._rows[widget.id] == this) {
      widget.list._rows.remove(widget.id);
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Bubble(widget.list.history[widget.id]);
}
