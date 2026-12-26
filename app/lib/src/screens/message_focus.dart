import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/duties.dart';
import '../content/forwarded.dart';
import '../core/core_client.dart';
import '../design/dressed.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/dust.dart' show RenderBubbleSpot;
import '../motion/lift.dart';
import '../motion/motion.dart';
import '../motion/pop.dart';
import '../widgets/layer_focus.dart';
import 'chat_sheets.dart' show ReactionButton;
import 'chat_slots.dart';
import 'duty_actions.dart' show reactsTo;

/// Список, з якого піднімають повідомлення.
abstract interface class FocusSource {
  OpenChat get chat;

  /// Частина вікна з повідомленнями.
  RenderBox? get area;

  /// Рядок повідомлення [id]; `null` — його не розкладено чи списку не видно.
  RenderBox? rowOf(int id);

  /// Те саме повідомлення (чи весь його альбом) ще раз; `null` — його вже немає.
  Widget? copyOf(BuildContext context, int id);

  List<MessageAction> actionsOf(Message message);

  /// Рядок повідомлення [id] поки показує шар; `null` — список знову показує все сам.
  void hide(int? id);
}

/// Повідомлення у фокусі (F451): затиснуте лишається чітким, решта вікна розмивається, над ним —
/// реакції, під ним — меню. Стоїть над чатами, а не маршрутом: екран задає ядро, і зі зміною чату,
/// екрана чи самого повідомлення шар мусить зникнути сам.
///
/// Піднімається друга копія рядка, а не його знімок, тож стерте зникає з неї разом зі списком.
class MessageFocus extends StatefulWidget {
  const MessageFocus({required this.chats, required this.child, super.key});

  final Chats chats;
  final Widget child;

  static MessageFocusState? of(BuildContext context) =>
      context.getInheritedWidgetOfExactType<_FocusScope>()?.state;

  @override
  State<MessageFocus> createState() => MessageFocusState();
}

class _FocusScope extends InheritedWidget {
  const _FocusScope({required this.state, required super.child});

  final MessageFocusState state;

  @override
  bool updateShouldNotify(_FocusScope old) => false;
}

/// Що піднято. Самого повідомлення тут немає — лише його номер: стерте не мусить жити в полі.
class _Lifted {
  _Lifted({
    required this.source,
    required this.id,
    required this.reacts,
    required this.home,
    required this.before,
  });

  final FocusSource source;

  /// Ненадіслане дістає новий, щойно дійде.
  int id;

  /// На якому повідомленні ставити реакцію; 0 — тут не можна.
  int reacts;
  LiftHome home;

  /// Де людина була до затискання.
  final FocusNode? before;

  /// Де починається місце для рядка.
  double top = 0;

  /// Видно цілим: рядок у списку під ним не потрібен.
  bool isWhole = false;
  bool leaves = false;

  /// Показане востаннє: доки шар зникає, нового в ньому вже немає.
  Widget? copy;
  List<MessageAction> actions = const <MessageAction>[];

  OpenChat get chat => source.chat;
}

class MessageFocusState extends State<MessageFocus>
    with SingleTickerProviderStateMixin {
  late final AnimationController _place = AnimationController(
    vsync: this,
    duration: Times.lift,
  )..addStatusListener(_onPlace);
  final FocusNode _first = FocusNode();
  _From _scroll = _From(() => 0);
  _Lifted? _now;
  Size? _window;
  bool _moves = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _moves = Motion.of(context).chat;
    final Size window = MediaQuery.sizeOf(context);
    final bool isSame = window == (_window ??= window);
    _window = window;
    if (_now != null && !(isSame && Visibility.of(context))) {
      _dropSoon();
    }
  }

  @override
  void didUpdateWidget(MessageFocus oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (_now case final _Lifted now
        when !identical(widget.chats.open, now.chat)) {
      _drop();
    }
  }

  @override
  void dispose() {
    _now?.chat.removeListener(_onChat);
    _place.dispose();
    _first.dispose();
    _scroll.dispose();
    super.dispose();
  }

  /// Піднімає повідомлення [id].
  void lift(FocusSource source, int id) {
    if (_now?.leaves ?? false) {
      _drop();
    }
    final OpenChat chat = source.chat;
    final Message? message = chat.window[id];
    final RenderBox? row = source.rowOf(id);
    final RenderBox? area = source.area;
    if (_now != null ||
        message == null ||
        row == null ||
        area == null ||
        chat.picks.isOn ||
        chat.isCovered ||
        source.actionsOf(message).isEmpty) {
      return;
    }
    final RenderBox own = context.findRenderObject()! as RenderBox;
    Rect placed(RenderBox box) =>
        own.globalToLocal(box.localToGlobal(Offset.zero)) & box.size;
    final _Lifted now = _Lifted(
      source: source,
      id: id,
      reacts: reactsTo(chat, message) ?? 0,
      home: LiftHome(
        row: placed(row),
        body: RenderBubbleSpot.bodyOf(row),
        area: placed(area),
        side: message.content.isService ? 0 : (message.out ? 1 : -1),
      ),
      before: FocusManager.instance.primaryFocus,
    );
    _scroll.dispose();
    _scroll = _From(() => now.top - now.home.row.top);
    setState(() => _now = now);
    chat
      ..addListener(_onChat)
      ..openSheet(LiftSheet(now.reacts));
    if (_moves && isWatched) {
      unawaited(_place.forward(from: 0));
    } else {
      _place.value = 1;
    }
  }

  void _onChat() {
    final _Lifted? now = _now;
    if (now == null) {
      return;
    }
    final Message? message =
        now.chat.window[now.id] ??
        now.chat.window.messages
            .where((Message one) => one.was != 0 && one.was == now.id)
            .firstOrNull;
    if (message == null) {
      _drop();
      _closeSheet(now.chat);
    } else {
      now.id = message.id;
      // Дійшле чи альбом без першого фото — уже інший рядок, і стане він туди лише з кадром.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (identical(_now, now) && !now.leaves) {
          _hide(now);
          _measure(now);
        }
      });
      // Альбом утратив перше фото: реакція стоїть уже на іншому.
      final int reacts = reactsTo(now.chat, message) ?? 0;
      if (!now.leaves &&
          now.reacts != 0 &&
          reacts != 0 &&
          reacts != now.reacts) {
        now.reacts = reacts;
        now.chat.duties.open(LiftSheet(reacts));
        return;
      }
      if (now.leaves) {
        return;
      }
      if (now.chat.duties.sheet is! LiftSheet) {
        _leave(now);
      }
    }
    setState(() {});
  }

  /// Змінене повідомлення дістає інше місце, але починається там само.
  void _measure(_Lifted now) {
    final RenderBox? row = now.source.rowOf(now.id);
    if (row == null) {
      return;
    }
    final LiftHome old = now.home;
    final Rect body = RenderBubbleSpot.bodyOf(row);
    if (row.size != old.row.size || body != old.body) {
      setState(
        () => now.home = LiftHome(
          row: old.row.topLeft & row.size,
          body: body,
          area: old.area,
          side: old.side,
        ),
      );
    }
  }

  static void _closeSheet(OpenChat chat) {
    if (chat.duties.sheet is LiftSheet) {
      chat.duties.close();
    }
  }

  /// Закриває шар; [then] — що людина вибрала в ньому.
  void _close([VoidCallback? then]) {
    if (_now case final _Lifted now when !now.leaves) {
      _closeSheet(now.chat);
      // Після фокуса: дія може забрати його в поле.
      then?.call();
    }
  }

  void _leave(_Lifted now) {
    now.leaves = true;
    _restoreFocus(now);
    if (_moves && isWatched) {
      unawaited(_place.reverse());
    } else {
      _drop();
    }
  }

  /// Чат, з якого зняли шар, просить фокус у поле. Людина була не там — після нього вертаємо туди.
  /// Миша, натискаючи, забирає фокус із поля й не дає нікому: тоді поле — це воно і є.
  void _restoreFocus(_Lifted now) {
    final FocusNode? before = now.before;
    if (before != null && before is! FocusScopeNode) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        // Вибрана дія могла відкрити питання чи вибір кількох: клавіші тепер їхні.
        if ((before.context?.mounted ?? false) &&
            !now.chat.isCovered &&
            !now.chat.picks.isOn) {
          before.requestFocus();
        }
      });
    }
  }

  void _onPlace(AnimationStatus status) {
    if (status == AnimationStatus.dismissed && (_now?.leaves ?? false)) {
      setState(_drop);
    }
  }

  /// Без руху й негайно: повідомлення, чату чи екрана вже немає.
  void _drop() {
    if (_now case final _Lifted now) {
      _now = null;
      now.chat.removeListener(_onChat);
      now.source.hide(null);
      if (!now.leaves) {
        _restoreFocus(now);
      }
      _place.value = 0;
    }
  }

  /// Посеред збирання дерева чатові про це не сказати.
  void _dropSoon() => WidgetsBinding.instance.addPostFrameCallback((_) {
    if (_now case final _Lifted now when mounted) {
      setState(_drop);
      _closeSheet(now.chat);
    }
  });

  void _onRoom(double top, {required bool isWhole}) {
    if (_now case final _Lifted now) {
      now
        ..top = top
        ..isWhole = isWhole;
      _hide(now);
    }
  }

  /// Вищий за своє місце рядок у списку лишається: видно не весь, і без нього решта зникла б
  /// вмить, а не розмилась.
  void _hide(_Lifted now) => now.source.hide(now.isWhole ? now.id : null);

  /// Де рядок стоїть у списку зараз.
  double? _topNow() {
    final RenderBox? own = context.findRenderObject() as RenderBox?;
    final _Lifted? now = _now;
    final RenderBox? row = now?.source.rowOf(now.id);
    if (own == null || now == null || row == null) {
      return null;
    }
    final double top = own.globalToLocal(row.localToGlobal(Offset.zero)).dy;
    final Rect area = now.home.area;
    return top >= area.bottom || top + row.size.height <= area.top ? null : top;
  }

  double _scrolled() => _scroll.hasClients && _scroll.position.hasPixels
      ? _scroll.position.pixels
      : 0;

  void _onSignal(PointerSignalEvent event) {
    if (event is PointerScrollEvent) {
      // Глибше взяв його той, хто гортається сам: довге меню.
      GestureBinding.instance.pointerSignalResolver.register(
        event,
        (_) => _scrollBy(event.scrollDelta.dy),
      );
    }
  }

  void _scrollBy(double by) {
    if (_scroll.hasClients) {
      _scroll.position.pointerScroll(by);
    }
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent || !_scroll.hasClients) {
      return KeyEventResult.ignored;
    }
    final double page = _scroll.position.viewportDimension * 0.9;
    switch (event.logicalKey) {
      case LogicalKeyboardKey.pageUp:
        _scrollBy(-page);
      case LogicalKeyboardKey.pageDown:
        _scrollBy(page);
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) => _FocusScope(
    state: this,
    child: Stack(
      fit: StackFit.passthrough,
      children: <Widget>[
        Haze(
          place: _place,
          shade: Look.of(context).color(ColorRole.layerBg),
          // Щоб розмиття не перемальовувало чатів.
          child: RepaintBoundary(child: widget.child),
        ),
        if (_now case final _Lifted now)
          Positioned.fill(key: ObjectKey(now), child: _layer(context, now)),
      ],
    ),
  );

  Widget _layer(BuildContext context, _Lifted now) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    if (!now.leaves) {
      final Message? message = now.chat.window[now.id];
      now
        ..copy = now.source.copyOf(context, now.id)
        ..actions = message == null
            ? const <MessageAction>[]
            : now.source.actionsOf(message);
    }
    return IgnorePointer(
      ignoring: now.leaves,
      child: LayerFocus(
        label: l10n.messageMenu,
        first: _first,
        onClose: _close,
        leaves: now.leaves,
        child: Focus(
          canRequestFocus: false,
          skipTraversal: true,
          onKeyEvent: _onKey,
          child: Listener(
            onPointerSignal: _onSignal,
            child: Stack(
              fit: StackFit.expand,
              children: <Widget>[
                GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  excludeFromSemantics: true,
                  onTap: _close,
                  onSecondaryTap: _close,
                ),
                Lift(
                  place: _place,
                  home: now.home,
                  topNow: _topNow,
                  scrolled: _scrolled,
                  onRoom: _onRoom,
                  row: RepaintBoundary(child: _row(now)),
                  above: now.reacts == 0
                      ? null
                      : RepaintBoundary(
                          child: _Reactions(
                            chat: now.chat,
                            id: now.reacts,
                            onDone: _close,
                          ),
                        ),
                  below: RepaintBoundary(
                    child: _Menu(
                      actions: now.actions,
                      first: _first,
                      onDone: _close,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _row(_Lifted now) => SingleChildScrollView(
    controller: _scroll,
    physics: const ClampingScrollPhysics(),
    // Тут повідомлення лише показано: робить усе меню.
    child: IgnorePointer(
      child: ExcludeFocus(
        child: DressedChat(
          chats: widget.chats,
          chat: now.chat,
          child: ChatLinks(
            chat: now.chat,
            onChat: (_, _) {},
            child: now.copy ?? const SizedBox.shrink(),
          ),
        ),
      ),
    ),
  );
}

/// Гортання, що починається там, де рядок стояв у списку: читане лишається на місці.
class _From extends ScrollController {
  _From(this._from);

  final double Function() _from;

  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) => _FromPosition(
    _from,
    physics: physics,
    context: context,
    oldPosition: oldPosition,
  );
}

class _FromPosition extends ScrollPositionWithSingleContext {
  _FromPosition(
    this._from, {
    required super.physics,
    required super.context,
    super.oldPosition,
  });

  /// Відоме лише посеред розкладки; далі місце — своє.
  double Function()? _from;

  @override
  bool applyContentDimensions(double minScrollExtent, double maxScrollExtent) {
    if (_from case final double Function() from) {
      _from = null;
      correctPixels(from().clamp(minScrollExtent, maxScrollExtent));
    }
    return super.applyContentDimensions(minScrollExtent, maxScrollExtent);
  }
}

/// Чим відреагувати. Відповідь ядра приходить пізніше, тож місце стоїть одразу: меню під
/// вказівником не мусить стрибнути.
class _Reactions extends StatelessWidget {
  const _Reactions({
    required this.chat,
    required this.id,
    required this.onDone,
  });

  static const double _side = 44;
  static const double _padding = 4;

  final OpenChat chat;
  final int id;
  final void Function([VoidCallback? then]) onDone;

  @override
  Widget build(BuildContext context) {
    final List<ReactionMark> marks =
        chat.duties.choice?.marks ?? const <ReactionMark>[];
    return SizedBox(
      height: _side + 2 * _padding,
      child: Appearing(
        visible: marks.isNotEmpty,
        child: LayoutBuilder(
          builder: (BuildContext context, BoxConstraints box) =>
              _strip(context, marks, box.maxWidth),
        ),
      ),
    );
  }

  Widget _strip(BuildContext context, List<ReactionMark> marks, double width) {
    final List<ReactionMark> mine = <ReactionMark>[
      for (final Reaction one
          in chat.window[id]?.more.reactions ?? const <Reaction>[])
        if (one.mine) one.mark,
    ];
    // Свої — першими: інакше їх не забрати, коли всі не влізли.
    final List<ReactionMark> all = <ReactionMark>[
      ...marks.where(mine.contains),
      ...marks.where((ReactionMark one) => !mine.contains(one)),
    ];
    final int most = math.max(1, (width - 2 * _padding) ~/ _side);
    final bool isAll = all.length <= most;
    return _Panel(
      padding: const EdgeInsets.all(_padding),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          for (final ReactionMark mark in all.take(isAll ? most : most - 1))
            ReactionButton(
              message: id,
              mark: mark,
              on: mine.contains(mark),
              onTap: () => onDone(
                () => chat.duties.react(id, mark, on: !mine.contains(mark)),
              ),
            ),
          if (!isAll)
            IconAction(
              icon: AppIcon.down,
              tip: AppLocalizations.of(context).dutyReact,
              size: const Size.square(_side),
              onPressed: () => onDone(() => chat.openSheet(ReactSheet(id))),
            ),
        ],
      ),
    );
  }
}

/// Дії з реєстру — ті самі, що в меню правої кнопки.
class _Menu extends StatelessWidget {
  const _Menu({
    required this.actions,
    required this.first,
    required this.onDone,
  });

  final List<MessageAction> actions;
  final FocusNode first;
  final void Function([VoidCallback? then]) onDone;

  @override
  Widget build(BuildContext context) => _Panel(
    child: SingleChildScrollView(
      padding: const EdgeInsets.symmetric(vertical: 5),
      child: IntrinsicWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            for (final (int index, MessageAction one) in actions.indexed)
              MenuEntry(
                icon: one.icon,
                label: one.label,
                danger: one.danger,
                focusNode: index == 0 ? first : null,
                onPressed: () => onDone(one.run),
              ),
          ],
        ),
      ),
    ),
  );
}

/// Тло таке саме, як у меню.
class _Panel extends StatelessWidget {
  const _Panel({required this.child, this.padding = EdgeInsets.zero});

  final EdgeInsets padding;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Material(
      color: look.color(ColorRole.windowBg),
      elevation: 6,
      shadowColor: look.color(ColorRole.shadow),
      borderRadius: BorderRadius.circular(look.metric(Metric.menuRadius)),
      clipBehavior: Clip.antiAlias,
      child: Padding(padding: padding, child: child),
    );
  }
}
