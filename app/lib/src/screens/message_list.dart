import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/albums.dart';
import '../chats/chat_window.dart';
import '../chats/chats.dart';
import '../chats/kept.dart';
import '../content/photo.dart' show photoPlace;
import '../content/scene.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/badge.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../design/parts/service_pill.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/dust.dart';
import '../motion/motion.dart';
import '../motion/mover.dart';
import '../motion/pick_mark.dart';
import '../motion/pop.dart';
import '../motion/still.dart';
import '../motion/swipe.dart';
import '../widgets/anchored_scroll.dart';
import '../widgets/pick_row.dart';
import 'ad_view.dart';
import 'chat_outlines.dart';
import 'chat_slots.dart';
import 'chat_texts.dart';
import 'duty_actions.dart' show asksUnguard;
import 'message_bubble.dart';
import 'message_focus.dart';

/// Повідомлення відкритого чату: два списки, що ростуть у різні боки від опори вікна. Чому саме
/// так — `docs/research/ui.md` §8.
///
/// Перед кожною зміною вікна опорою стає те, що читають зверху екрана: усе старіше росте вгору
/// від нього, новіше — вниз, тож ні вставка, ні обрізання його не зсувають.
class MessageList extends StatefulWidget {
  const MessageList({
    required this.chat,
    required this.actions,
    this.picked,
    super.key,
  });

  final OpenChat chat;
  final List<MessageAction> Function(Message message) actions;

  /// Вибрані повідомлення; `null` — зараз не вибирають.
  final Set<int>? picked;

  @override
  State<MessageList> createState() => MessageListState();
}

class MessageListState extends State<MessageList>
    with TickerProviderStateMixin
    implements FocusSource {
  static const Duration _flashTime = Duration(milliseconds: 1500);
  static const Duration _moveTime = Duration(milliseconds: 300);

  /// За скільки екранів до краю просити наступну частину.
  static const double _ahead = 2;

  /// Найнижче повідомлення: текст в один рядок.
  static const double _line = 36;

  /// Довша мовчанка — уже нова група.
  static const int _joinSeconds = 15 * 60;

  /// Під останнім повідомленням.
  static const double _underLast = 8;

  /// Скільки дата лишається вгорі після останнього руху.
  static const Duration _dateTime = Duration(milliseconds: 1200);

  /// Де стоїть рядок із датою, коли його видно весь.
  static const double _dateHeight = 32;

  final Map<int, _RowState> _rows = <int, _RowState>{};
  final GlobalKey _area = GlobalKey();

  /// Де список стояв, коли цей чат закрили минулого разу.
  late final ChatSpot? _spot = _chat.takeSpot();
  late final AnchoredScrollController _scroll = AnchoredScrollController(
    below: _below,
    follows: () => _follows,
    initialScrollOffset: _spot?.pixels ?? _atLine,
  );
  final FocusNode _focus = FocusNode();
  final FocusNode _firstAction = FocusNode();
  final MenuController _menu = MenuController();
  late final AppLifecycleListener _lifecycle;

  /// Список від опори вниз. Нова опора — новий ключ: старий ішов би до неї через усе проміжне.
  GlobalKey _newer = GlobalKey();
  late int _epoch;

  /// Екран стоїть на кінці чату: нові повідомлення його посувають. Історія може прийти й раніше за
  /// перший кадр: тоді місце каже вже вона.
  late bool _follows;

  /// Опору вже поставлено, а розкладено ще стару: другий раз рахувати місце нема з чого.
  bool _anchored = false;

  /// Іде перехід до повідомлення: воно й є опорою.
  bool _moving = false;
  int _moves = 0;
  bool _lookScheduled = false;
  bool _shown = true;

  /// Пікселів екрана на один логічний.
  double _scale = 1;
  Motion _motion = Motion.still;
  late final Mover _mover = Mover(this);
  late final Dust _dust = Dust(this);
  final GlobalKey<State<StatefulWidget>> _laid = GlobalKey();

  /// Де що стояло перед видаленням: решта з'їжджається звідти.
  final Map<int, double> _stood = <int, double>{};

  /// Найновіше з показаного.
  int _last = 0;

  /// День того, що зараз угорі; `null` — його й так видно.
  final ValueNotifier<int?> _topDate = ValueNotifier<int?>(null);
  final ValueNotifier<bool> _dateShown = ValueNotifier<bool>(false);
  Timer? _dateOver;

  /// Повідомлення, на якому стоїть клавіатура.
  int? _selected;
  int? _menuFor;

  /// Повідомлення, до якого перейшли й підсвітили.
  int? _flashed;

  /// Повідомлення, заради якого попросили інше вікно.
  int? _awaited;
  Timer? _flash;

  /// Реклама, для якої місця вже знайдено, і після якого повідомлення стоїть котра.
  AdsChanged? _posts;
  final Map<int, Ad> _adAfter = <int, Ad>{};

  /// Котра далі й від якого повідомлення вгору їй лічити місце.
  int _adNext = 1;
  int _adFrom = 0;

  OpenChat get _chat => widget.chat;
  ChatWindow get _window => _chat.window;
  AnchoredScrollPosition get _position => _scroll.anchored;

  @override
  void initState() {
    super.initState();
    _epoch = _window.epoch;
    _follows = _spot?.follows ?? _window.at == 0;
    _chat
      ..addListener(_onChange)
      ..onGoTo = goTo
      ..whereNow = _whereNow
      ..placeNow = _placeNow
      ..beforeChange = _anchor
      ..beforeGone = _scatter;
    _last = _window.messages.lastOrNull?.id ?? 0;
    _scroll.addListener(_onScroll);
    // Те, що вже на екрані, прочитано з миті, коли вікно знову у фокусі.
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _look());
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _shown = Visibility.of(context);
    _scale = MediaQuery.devicePixelRatioOf(context);
    _motion = Motion.of(context);
    if (!_motion.chat) {
      _mover.stop();
      _dust.clear();
    }
    // Інша ширина — інші висоти: без опори читане з'їхало б.
    MediaQuery.sizeOf(context);
    _anchor();
  }

  @override
  void dispose() {
    _chat
      ..removeListener(_onChange)
      ..onGoTo = null
      ..whereNow = null
      ..placeNow = null
      ..beforeChange = null
      ..beforeGone = null;
    _flash?.cancel();
    _dateOver?.cancel();
    _topDate.dispose();
    _dateShown.dispose();
    _mover.dispose();
    _dust.dispose();
    _lifecycle.dispose();
    _scroll.dispose();
    _focus.dispose();
    _firstAction.dispose();
    super.dispose();
  }

  void _onChange() {
    setState(() {
      if (_window.epoch != _epoch) {
        _restart();
      } else {
        _welcome();
      }
      _last = _window.messages.lastOrNull?.id ?? 0;
      if (_menuFor != null && _window[_menuFor!] == null) {
        _menu.close();
        _menuFor = null;
      }
    });
  }

  /// Нове внизу виростає, а не вискакує; своє — з боку поля, де його щойно набрали.
  void _welcome() {
    final List<Message> messages = _window.messages;
    for (final Message message in messages.reversed.take(8)) {
      if (message.was != 0) {
        _mover.rename(message.was, message.id);
      }
    }
    // Повідомлення, що дістало номер, — не нове.
    final int last =
        messages.reversed
            .where((Message message) => message.was == _last && _last != 0)
            .map((Message message) => message.id)
            .firstOrNull ??
        _last;
    if (!_lively ||
        !_follows ||
        _window.held ||
        last == 0 ||
        !_scroll.hasClients ||
        _window[last] == null) {
      return;
    }
    final Iterable<Message> fresh = messages.reversed.takeWhile(
      (Message message) => compareIds(message.id, last) > 0,
    );
    if (fresh.isEmpty) {
      return;
    }
    _position.glide();
    for (final Message message in fresh.take(8)) {
      _mover.move(
        message.id,
        from: Offset(message.out ? 24 : -24, 0),
        scale: 0.86,
        anchor: message.out ? Alignment.bottomRight : Alignment.bottomLeft,
      );
    }
  }

  /// Чи є кому показувати рух.
  bool get _lively => _motion.chat && _shown && isWatched;

  /// Повідомлення [ids] зараз зникнуть: видимі розсипаються на місці, а решта з'їжджається.
  void _scatter(List<int> ids) {
    if (!_lively ||
        _chat.kind == ChatKind.secret ||
        !_scroll.hasClients ||
        !_position.hasContentDimensions) {
      return;
    }
    final Set<int> gone = ids.toSet();
    final RenderObject? area = _area.currentContext?.findRenderObject();
    final double height = _height;
    final Look look = Look.of(context);
    bool scattered = false;
    _stood.clear();
    for (final _RowState row in _rows.values.toSet()) {
      final List<Message> messages = row.widget.messages;
      final ({double top, double bottom})? place = _placeOf(messages.first.id);
      if (place == null || place.bottom <= 0 || place.top >= height) {
        continue;
      }
      if (!messages.every((Message message) => gone.contains(message.id))) {
        _stood[messages.first.id] = place.top;
        continue;
      }
      // Одноразове не лишається навіть на мить (інваріант 15).
      if (messages.any(
        (Message message) =>
            message.once != OnceStage.no || message.content == Content.oneTime,
      )) {
        continue;
      }
      final RenderMovingRow? render = _mover.rows[messages.first.id];
      final Still? still = render?.takeStill();
      if (render == null || still == null) {
        continue;
      }
      final Tone tone = Tone(out: messages.first.out);
      _dust.add(
        still,
        place: render.localToGlobal(Offset.zero, ancestor: area),
        body: RenderBubbleSpot.bodyOf(render),
        colors: messages.first.content.isService
            ? <Color>[look.color(ColorRole.serviceFg)]
            : <Color>[
                look.color(ColorRole.bubbleBg, tone),
                look.color(ColorRole.bubbleDate, tone),
                look.color(ColorRole.bubbleText, tone),
              ],
      );
      scattered = true;
    }
    if (scattered) {
      (_laid.currentContext?.findRenderObject() as RenderAfterLayout?)?.wait();
    } else {
      _stood.clear();
    }
  }

  /// Без видаленого вже розкладено: хто з'їхав, їде звідти, де стояв.
  void _closeUp() {
    for (final MapEntry<int, double> one in _stood.entries) {
      if (_placeOf(one.key) case final ({double top, double bottom}) place) {
        final double by = one.value - place.top;
        if (by.abs() > 0.5) {
          _mover.move(one.key, from: Offset(0, by));
        }
      }
    }
    _stood.clear();
  }

  /// Чат відкрито на першому непрочитаному: над ним мусить бути видно й риску.
  double get _atLine {
    final int unread = _chat.unreadIndex;
    return unread >= 0 &&
            albumStart(_window.messages, unread) ==
                albumStart(_window.messages, _window.pivotIndex)
        ? -_UnreadLine.space
        : 0;
  }

  void _restart() {
    _mover.stop();
    _dust.clear();
    _epoch = _window.epoch;
    // Після пароля чат відкривається там, де стояв до блокування.
    final ChatSpot? spot = _chat.takeSpot();
    _pivotAt(spot?.pixels ?? _atLine);
    _moving = false;
    _moves++;
    _follows = spot?.follows ?? _window.at == 0;
    _selected = null;
    final int? awaited = _awaited;
    _awaited = null;
    if (awaited != null && _window[awaited] != null) {
      _flashOn(awaited);
    }
  }

  /// Нова опора вже у вікні; [pixels] — де її верх відносно верху екрана, зі знаком мінус.
  void _pivotAt(double pixels) {
    _newer = GlobalKey();
    _anchored = true;
    if (_scroll.hasClients) {
      _position.restartAt(pixels);
    } else {
      _scroll.startsAt = pixels;
    }
  }

  void _flashOn(int id) {
    _flashed = id;
    _flash?.cancel();
    _flash = Timer(_flashTime, () => setState(() => _flashed = null));
  }

  double _below() {
    final RenderSliver? sliver =
        _newer.currentContext?.findRenderObject() as RenderSliver?;
    return sliver?.geometry?.scrollExtent ?? double.infinity;
  }

  /// Верх і низ повідомлення відносно екрана; `null` — його не розкладено.
  ({double top, double bottom})? _placeOf(int id) {
    final RenderObject? row = _rows[id]?.context.findRenderObject();
    final RenderObject? area = _area.currentContext?.findRenderObject();
    if (row is! RenderBox || !row.attached || !row.hasSize || area == null) {
      return null;
    }
    final double top = row.localToGlobal(Offset.zero, ancestor: area).dy;
    return (top: top, bottom: top + row.size.height);
  }

  double get _height =>
      (_area.currentContext!.findRenderObject()! as RenderBox).size.height;

  /// Прокрутка, за якої верх повідомлення збігся б із верхом екрана.
  double? _offsetOf(int id) {
    final RenderObject? row = _rows[id]?.context.findRenderObject();
    return row == null || !row.attached
        ? null
        : RenderAbstractViewport.of(row).getOffsetToReveal(row, 0).offset;
  }

  /// Найвище повідомлення, яке хоч трохи видно.
  int? get _firstVisible {
    int? first;
    final double height = _height;
    for (final int id in _rows.keys) {
      final ({double top, double bottom})? place = _placeOf(id);
      if (place != null &&
          place.bottom > 0 &&
          place.top < height &&
          (first == null || compareIds(id, first) < 0)) {
        first = id;
      }
    }
    return first;
  }

  void _anchor() {
    if (_anchored || _moving || !_scroll.hasClients || _rows.isEmpty) {
      return;
    }
    final int? first = _firstVisible;
    if (first == null || first == _window.pivot || _window[first] == null) {
      return;
    }
    _position.rebase(_offsetOf(first)!);
    _window.pivot = first;
    _newer = GlobalKey();
    _anchored = true;
  }

  ChatSpot? _whereNow() {
    if (!_scroll.hasClients ||
        !_position.hasContentDimensions ||
        _rows.isEmpty) {
      return null;
    }
    _anchor();
    return ChatSpot(
      // Перехід, який не встиг закінчитись, наступного разу вже закінчено.
      pixels: _moving ? _goal : _position.pixels,
      follows: _follows,
      middle: _middle ?? _window.pivot,
    );
  }

  /// Те саме для ядра: воно пам'ятає місце повідомленням, а не опорою.
  ({int id, int shift})? _placeNow() {
    if (!_scroll.hasClients ||
        !_position.hasContentDimensions ||
        _rows.isEmpty) {
      return null;
    }
    if (_moving && _window.pivot > 0) {
      return (id: _window.pivot, shift: _goal.round());
    }
    if (_follows) {
      return (id: 0, shift: 0);
    }
    final int? first = _firstVisible;
    if (first == null || _window[first] == null) {
      return null;
    }
    // Вище за все надіслане — лише ненадіслане: це вже кінець.
    return first < 0
        ? (id: 0, shift: 0)
        : (id: first, shift: -_placeOf(first)!.top.round());
  }

  /// Надіслане повідомлення, найближче до середини екрана.
  int? get _middle {
    int? middle;
    double least = double.infinity;
    final double center = _height / 2;
    for (final int id in _rows.keys) {
      final ({double top, double bottom})? place = _placeOf(id);
      if (id > 0 && place != null) {
        final double away = (center - center.clamp(place.top, place.bottom))
            .abs();
        if (away < least) {
          least = away;
          middle = id;
        }
      }
    }
    return middle;
  }

  void _onScroll() {
    _updateFollows();
    _scheduleLook();
    // Дату показуємо тому, хто гортає, а не щоразу, як прийшло нове.
    if (!_follows && !_moving) {
      _dateShown.value = true;
      _dateOver?.cancel();
      _dateOver = Timer(_dateTime, () => _dateShown.value = false);
    }
  }

  /// Чий день стоїть над повідомленнями.
  void _nameTop() {
    final int? first = _firstVisible;
    final int index = first == null
        ? -1
        : _window.messages.indexWhere((Message one) => one.id == first);
    if (index < 0) {
      return;
    }
    // Свій рядок із датою ще на екрані: двох однакових поруч не треба.
    final bool named =
        _startsDay(index) && _placeOf(first!)!.top > _dateHeight / 2;
    _topDate.value = named ? null : _window.messages[index].date;
  }

  void _updateFollows() {
    final bool follows = _window.end && _position.isAtEnd;
    if (follows != _follows) {
      setState(() => _follows = follows);
    }
  }

  /// Після кадру: до нього повідомлення ще на старих місцях.
  void _scheduleLook() {
    if (!_lookScheduled) {
      _lookScheduled = true;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        _lookScheduled = false;
        _anchored = false;
        _look();
      });
    }
  }

  void _look() {
    if (!mounted ||
        !_scroll.hasClients ||
        !_position.hasContentDimensions ||
        _anchored) {
      return;
    }
    _updateFollows();
    final double ahead = _ahead * _position.viewportDimension;
    if (_position.extentBefore < ahead) {
      _chat.askOlder();
    }
    if (_position.extentAfter < ahead) {
      _chat.askNewer();
    }
    final AppLifecycleState? life = WidgetsBinding.instance.lifecycleState;
    // У згорнутому вікні стікери декодувались би ні для кого.
    final bool hidden =
        life == AppLifecycleState.hidden || life == AppLifecycleState.paused;
    final List<Message> visible = _shown && !hidden
        ? _visible().toList()
        : const <Message>[];
    _chat.show(
      visible,
      ahead: _near(visible),
      scale: _scale,
      calm: !_motion.stickers,
    );
    _chat.moved();
    _nameTop();
    _chat.isWatched =
        _shown && life == AppLifecycleState.resumed && !_chat.isHazed;
    if (_chat.isWatched) {
      _tellSeen();
    }
  }

  Iterable<Message> _visible() sync* {
    final double height = _height;
    for (final int id in _rows.keys) {
      final ({double top, double bottom})? place = _placeOf(id);
      if (place != null && place.bottom > 0 && place.top < height) {
        if (_window[id] case final Message message) {
          yield message;
        }
      }
    }
  }

  /// Те, до чого від [visible] у кожен бік не більше за [_ahead] екранів. Висота — на око: цих
  /// повідомлень ще не розкладено.
  List<Message> _near(List<Message> visible) {
    if (visible.isEmpty) {
      return const <Message>[];
    }
    final List<Message> all = _window.messages;
    final Set<int> seen = <int>{for (final Message one in visible) one.id};
    final int first = all.indexWhere((Message one) => seen.contains(one.id));
    final int last = all.lastIndexWhere((Message one) => seen.contains(one.id));
    final double far = _ahead * _position.viewportDimension;
    Iterable<Message> within(Iterable<Message> messages) {
      double height = 0;
      return messages.takeWhile((Message one) {
        final bool isNear = height < far;
        height += _guess(one);
        return isNear;
      });
    }

    return <Message>[
      ...within(all.skip(last + 1)),
      ...within(all.take(math.max(first, 0)).toList().reversed),
    ];
  }

  static double _guess(Message message) {
    if (message.file case final Media media when media.still) {
      final ({double width, double ratio}) place = photoPlace(media);
      return place.width / place.ratio;
    }
    return _line;
  }

  /// Прочитане — те, чий кінець видно: довге повідомлення ще читають, доки до нього не дійшли.
  void _tellSeen() {
    final double height = _height;
    int seen = 0;
    for (final int id in _rows.keys) {
      if (id > seen && !(_window[id]?.out ?? true)) {
        final ({double top, double bottom})? place = _placeOf(id);
        if (place != null && place.bottom > 0 && place.bottom <= height + 1) {
          seen = id;
        }
      }
    }
    if (seen > 0) {
      _chat.seen(seen);
    }
    for (final Message message in _visible()) {
      if (message.more.stirs) {
        _chat.sawStir(message.id);
      }
    }
  }

  /// До кінця чату.
  void toEnd() {
    final bool isHere = _window.end && _window.messages.isNotEmpty;
    if (!isHere || _window.held) {
      _chat.openAt(0);
    }
    if (!isHere) {
      return;
    }
    setState(() {
      _window.pivot = _window.messages.last.id;
      _pivotAt(0);
      _moving = false;
      _moves++;
      _follows = true;
    });
  }

  /// До повідомлення [id]: є у вікні — плавно, немає — новим вікном.
  void goTo(int id) {
    if (_window[id] == null) {
      _awaited = id;
      _chat.openAt(id);
      return;
    }
    final double page = _position.viewportDimension;
    final double? offset = _anchored ? null : _offsetOf(id);
    final bool older = compareIds(id, _firstVisible ?? _window.pivot) < 0;
    setState(() {
      _window.pivot = id;
      // Далеке не гортаємо: воно виїжджає з того боку, де й було, за один екран.
      _pivotAt(
        offset != null
            ? _position.pixels - offset
            : older
            ? page
            : -page,
      );
      _moving = true;
      _follows = false;
      _selected = id;
      _flashOn(id);
    });
    final int move = ++_moves;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && move == _moves) {
        unawaited(_settle(move));
      }
    });
  }

  /// Повідомлення, до якого переходять, стає на чверть екрана нижче від верху.
  double get _goal => (-_position.viewportDimension / 4).clamp(
    _position.minScrollExtent,
    _position.maxScrollExtent,
  );

  Future<void> _settle(int move) async {
    final double goal = _goal;
    if (!_motion.chat) {
      _position.jumpTo(goal);
    } else {
      await _position.animateTo(
        goal,
        duration: _moveTime,
        curve: Curves.easeOut,
      );
    }
    if (mounted && move == _moves) {
      _moving = false;
      _look();
    }
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent) {
      return KeyEventResult.ignored;
    }
    final double page = _scroll.hasClients
        ? _position.viewportDimension * 0.9
        : 0;
    switch (event.logicalKey) {
      case LogicalKeyboardKey.arrowUp:
        _select(-1);
      case LogicalKeyboardKey.arrowDown:
        _select(1);
      case LogicalKeyboardKey.pageUp:
        _position.pointerScroll(-page);
      case LogicalKeyboardKey.pageDown:
        _position.pointerScroll(page);
      case LogicalKeyboardKey.end:
        toEnd();
      case LogicalKeyboardKey.enter ||
              LogicalKeyboardKey.space ||
              LogicalKeyboardKey.contextMenu
          when event is KeyDownEvent:
        _openSelected();
      case LogicalKeyboardKey.f10
          when event is KeyDownEvent &&
              HardwareKeyboard.instance.isShiftPressed:
        _openSelected();
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  /// Останнє, що видно цілком.
  int? get _lastVisible {
    int? last;
    final double height = _height;
    for (final int id in _rows.keys) {
      final ({double top, double bottom})? place = _placeOf(id);
      if (place != null &&
          place.bottom <= height + 1 &&
          (last == null || compareIds(id, last) > 0)) {
        last = id;
      }
    }
    return last;
  }

  void _select(int step) {
    final List<Message> messages = _window.messages;
    if (messages.isEmpty) {
      return;
    }
    final int now = messages.indexWhere((Message m) => m.id == _selected);
    final int? next = now < 0
        ? _lastVisible
        : messages[(now + step).clamp(0, messages.length - 1)].id;
    if (next == null) {
      return;
    }
    setState(() => _selected = next);
    final ({double top, double bottom})? place = _placeOf(next);
    if (place == null) {
      goTo(next);
    } else if (place.top < 0) {
      _position.pointerScroll(place.top);
    } else if (place.bottom > _height) {
      _position.pointerScroll(math.min(place.top, place.bottom - _height));
    }
  }

  /// Повідомлення, на якому стоїть клавіатура, доки вона у списку.
  Message? get selected =>
      _focus.hasFocus && _selected != null ? _window[_selected!] : null;

  void _openSelected() {
    final int? id = _selected;
    if (_chat.picks.isOn) {
      if (_window[id ?? 0] case final Message message) {
        _chat.picks.toggle(<Message>[message]);
      }
      return;
    }
    final RenderObject? row = _rows[id]?.context.findRenderObject();
    if (id != null && row is RenderBox && row.attached) {
      _openMenu(id, row.localToGlobal(row.size.center(Offset.zero)));
    }
  }

  void _openMenu(int id, Offset at) {
    final Message? message = _window[id];
    if (message == null || widget.actions(message).isEmpty) {
      return;
    }
    setState(() {
      _menuFor = id;
      _selected = id;
    });
    _focus.requestFocus();
    final RenderBox area =
        _area.currentContext!.findRenderObject()! as RenderBox;
    _menu.open(position: area.globalToLocal(at));
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _firstAction.requestFocus();
      }
    });
  }

  @override
  OpenChat get chat => _chat;

  @override
  RenderBox? get area => _area.currentContext?.findRenderObject() as RenderBox?;

  @override
  RenderBox? rowOf(int id) {
    final RenderObject? row = mounted && _shown
        ? _rows[id]?.context.findRenderObject()
        : null;
    return row is RenderBox && row.attached && row.hasSize ? row : null;
  }

  @override
  Widget? copyOf(BuildContext context, int id) {
    final List<Message> messages = _window.messages;
    final int at = messages.indexWhere((Message one) => one.id == id);
    return at < 0
        ? null
        : _row(albumStart(messages, at)).bubble(context, lifted: id);
  }

  @override
  List<MessageAction> actionsOf(Message message) => widget.actions(message);

  @override
  void hide(int? id) => _mover.hide(_rows[id]?.widget.messages.first.id);

  List<Widget> _menuItems() {
    final Message? message = _menuFor == null ? null : _window[_menuFor!];
    return <Widget>[
      if (message != null)
        for (final (int index, MessageAction action)
            in widget.actions(message).indexed)
          MenuEntry(
            icon: action.icon,
            danger: action.danger,
            focusNode: index == 0 ? _firstAction : null,
            onPressed: () {
              // Меню вже немає: без цього фокус пішов би в поле, а не назад до повідомлення.
              _focus.requestFocus();
              action.run();
            },
            label: action.label,
          ),
    ];
  }

  /// Перша реклама стоїть під останнім дописом, решта — між старішими, не ближче, ніж велить
  /// сервер. Знайдене місце лишається: нові дописи не мусять її посувати.
  void _placeAds() {
    final AdsChanged? posts = _chat.duties.posts;
    final List<Message> messages = _window.messages;
    if (!identical(posts, _posts)) {
      _posts = posts;
      _adAfter.clear();
      _adNext = 1;
      _adFrom = 0;
    }
    if (posts == null || posts.between == 0) {
      return;
    }
    if (_adFrom == 0) {
      if (!_window.end) {
        return;
      }
      _adFrom = messages.last.id;
    }
    while (_adNext < posts.ads.length) {
      final int from = messages.indexWhere((Message m) => m.id == _adFrom);
      int at = from - posts.between;
      if (at >= 0 && albumEnd(messages, at) != at + 1) {
        // Альбом на екрані один, усередину нього не стати: місце — над ним.
        at = albumStart(messages, at) - 1;
      }
      if (at < 0) {
        return;
      }
      _adFrom = messages[at].id;
      _adAfter[_adFrom] = posts.ads[_adNext++];
    }
  }

  Widget? _adUnder(int index) => switch (_adAfter[_window.messages[index].id]) {
    null => null,
    final Ad ad => _ad(ad),
  };

  Widget _ad(Ad ad) => AdPost(
    key: ValueKey<(String, int)>(('ad', ad.ad)),
    ad: ad,
    following: _chat.following,
  );

  bool _startsDay(int index) {
    final List<Message> messages = _window.messages;
    // Без початку історії не знаємо, чи не того самого дня попереднє.
    return index == 0
        ? _window.start
        : !sameDay(messages[index - 1].date, messages[index].date);
  }

  @override
  Widget build(BuildContext context) {
    _scheduleLook();
    final AppLocalizations l10n = AppLocalizations.of(context);
    final List<Message> messages = _window.messages;
    if (messages.isEmpty) {
      return SizedBox.expand(
        key: _area,
        child: !_window.isLoading
            ? Center(child: ServicePill(l10n.chatEmpty))
            // Чату вже немає, і причину сказано рядком: вантажити нема чого.
            : _chat.isGone
            ? null
            : const ChatOutlines(),
      );
    }
    _placeAds();
    final Ad? lastAd = _posts?.ads.firstOrNull;
    // Альбом — один рядок: стоїть на місці першого зі своїх повідомлень.
    final int pivot = albumStart(messages, _window.pivotIndex);
    final int unread = _chat.unreadIndex;
    final int line = unread < 0 ? -1 : albumStart(messages, unread);
    // День — окремий рядок, а не частина повідомлення: інакше довантажене зсувало б його.
    final List<Widget> older = <Widget>[
      if (pivot == line) const _UnreadLine(),
      if (_startsDay(pivot)) _Day(messages[pivot].date),
      for (int i = pivot - 1; i >= 0; i--)
        if (albumStart(messages, i) == i) ...<Widget>[
          ?_adUnder(albumEnd(messages, i) - 1),
          _row(i),
          if (i == line) const _UnreadLine(),
          if (_startsDay(i)) _Day(messages[i].date),
        ],
      if (!_window.start) ServicePill(l10n.chatLoading),
    ];
    final List<Widget> newer = <Widget>[
      _row(pivot),
      ?_adUnder(albumEnd(messages, pivot) - 1),
      for (
        int i = albumEnd(messages, pivot);
        i < messages.length;
        i = albumEnd(messages, i)
      ) ...<Widget>[
        if (_startsDay(i)) _Day(messages[i].date),
        if (i == line) const _UnreadLine(),
        _row(i),
        ?_adUnder(albumEnd(messages, i) - 1),
      ],
      if (_window.end && lastAd != null) _ad(lastAd),
      if (_window.end)
        const SizedBox(height: _underLast)
      else
        ServicePill(l10n.chatLoading),
    ];
    return MenuAnchor(
      animated: Motion.of(context).chat,
      controller: _menu,
      childFocusNode: _focus,
      consumeOutsideTap: true,
      semanticLabel: l10n.messageMenu,
      menuChildren: _menuItems(),
      child: Focus(
        focusNode: _focus,
        onKeyEvent: _onKey,
        // Рамка довкола повідомлення — лише поки клавіатура тут.
        onFocusChange: (bool focused) => setState(() {
          if (focused) {
            _selected ??= _lastVisible;
          }
        }),
        child: Stack(
          key: _area,
          children: <Widget>[
            Positioned.fill(
              child: NotificationListener<ScrollMetricsNotification>(
                onNotification: (_) {
                  _look();
                  return false;
                },
                child: ScrollConfiguration(
                  // Смуга показувала б місце у вікні, а не в чаті, і ривок нею — U13.
                  behavior: ScrollConfiguration.of(context)
                      .copyWith(scrollbars: false),
                  child: AfterLayout(
                    key: _laid,
                    onLayout: _closeUp,
                    child: CustomScrollView(
                      controller: _scroll,
                      center: _newer,
                      physics: const ClampingScrollPhysics(),
                      slivers: <Widget>[
                        _sliver(older, key: ObjectKey(_newer)),
                        _sliver(newer, key: _newer),
                      ],
                    ),
                  ),
                ),
              ),
            ),
            Positioned.fill(child: DustLayer(_dust)),
            Positioned(top: 4, left: 0, right: 0, child: _floatingDate()),
            Positioned(
              right: 12,
              bottom: 12,
              child: Appearing(
                visible: !_follows,
                child: _ToEnd(
                  unread: _chat.info?.unread ?? 0,
                  onPressed: toEnd,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  /// Та сама дата, що в рядку з нею: зчитувачу екрана вона не потрібна двічі.
  Widget _floatingDate() => IgnorePointer(
    child: ExcludeSemantics(
      child: ListenableBuilder(
        listenable: Listenable.merge(<Listenable>[_topDate, _dateShown]),
        builder: (BuildContext context, _) => Appearing(
          visible: _dateShown.value && _topDate.value != null,
          from: 1,
          child: ServicePill(dateText(_topDate.value ?? 0)),
        ),
      ),
    ),
  );

  Widget _sliver(List<Widget> rows, {required Key key}) => SliverList.builder(
    key: key,
    addAutomaticKeepAlives: false,
    // Межу малювання кожен рядок має сам: `MovingRow`.
    addRepaintBoundaries: false,
    addSemanticIndexes: false,
    itemCount: rows.length,
    itemBuilder: (_, int index) => switch (rows[index]) {
      final _Row row => MovingRow(
        key: ValueKey<(String, Key?)>(('row', row.key)),
        mover: _mover,
        id: row.messages.first.id,
        child: row,
      ),
      final Widget row => RepaintBoundary(
        key: switch (row.key) {
          null => null,
          final Key key => ValueKey<(String, Key)>(('row', key)),
        },
        child: row,
      ),
    },
  );

  _Row _row(int index) {
    final List<Message> messages = _window.messages;
    final Message message = messages[index];
    final int end = albumEnd(messages, index);
    final List<Message> album = messages.sublist(index, end);
    return _Row(
      key: ValueKey<int>(message.id),
      messages: album,
      joinedUp:
          index > 0 &&
          !_startsDay(index) &&
          _joins(messages[index - 1], message),
      joinedDown:
          end < messages.length &&
          !_startsDay(end) &&
          _joins(messages[end - 1], messages[end]),
      selected: _focus.hasFocus && album.any((Message m) => m.id == _selected)
          ? _selected
          : null,
      flashed: album.any((Message m) => m.id == _flashed),
      picked: switch (widget.picked) {
        null => null,
        final Set<int> picked => album.any(
          (Message m) => picked.contains(m.id),
        ),
      },
      list: this,
    );
  }

  /// Чи стоять два сусідні повідомлення однією групою: той самий автор, і між ними недовго. Свої —
  /// від одного автора завжди: поки повідомлення в черзі, номера автора в нього ще немає.
  static bool _joins(Message before, Message after) =>
      !before.content.isService &&
      !after.content.isService &&
      before.out == after.out &&
      (after.out || before.authorId == after.authorId) &&
      (after.date - before.date).abs() < _joinSeconds;
}

/// Повідомлення чи альбом, які знає список: за їхнім місцем на екрані ставиться опора.
class _Row extends StatefulWidget {
  const _Row({
    required this.messages,
    required this.joinedUp,
    required this.joinedDown,
    required this.selected,
    required this.flashed,
    required this.picked,
    required this.list,
    super.key,
  });

  /// Одне або весь альбом.
  final List<Message> messages;
  final bool joinedUp;
  final bool joinedDown;

  /// Котре з них вибрано з клавіатури.
  final int? selected;
  final bool flashed;

  /// Чи вибрано його; `null` — зараз не вибирають.
  final bool? picked;
  final MessageListState list;

  @override
  State<_Row> createState() => _RowState();

  /// Сама бульбашка. [lifted] — друга, у фокусі: котре з повідомлень затиснули.
  MessageBubble bubble(BuildContext context, {int? lifted}) {
    final OpenChat chat = list._chat;
    final Message message = messages.first;
    final int quoted = message.reply?.id ?? 0;
    final int? chosen = lifted ?? selected;
    void menu(int id, Offset at) => list._openMenu(id, at);
    void hold(int id) => MessageFocus.of(list.context)?.lift(list, id);
    return MessageBubble(
      message: message,
      peer: chatTitle(AppLocalizations.of(context), chat.kind, chat.title),
      album: <AlbumPart>[
        if (messages.length > 1)
          for (final Message message in messages)
            (
              message: message,
              moving: chat.movingOf(message.id),
              commands: chat.commandsFor(message),
              selected: chosen == message.id,
              onMenu: (Offset at) => menu(message.id, at),
              onHold: () => hold(message.id),
            ),
      ],
      read:
          messages.last.id > 0 && messages.last.id <= (chat.info?.readOut ?? 0),
      inGroup: chat.kind == ChatKind.group,
      joinedUp: joinedUp,
      joinedDown: joinedDown,
      selected: lifted == null && selected != null,
      flashed: lifted == null && flashed,
      onMenu: (Offset at) => menu(selected ?? message.id, at),
      onHold: () => hold(message.id),
      onQuote: quoted == 0 ? null : () => list.goTo(quoted),
      pictures: chat.pictures,
      stickers: chat.stickers,
      voices: chat.voices,
      music: chat.music,
      films: chat.films,
      chat: chat.chat,
      moving: chat.movingOf(message.id),
      commands: chat.commandsFor(message),
      onUnguard: asksUnguard(chat, message)
          ? (bool yes) => chat.duties.answerUnprotect(message.id, yes: yes)
          : null,
    );
  }
}

class _RowState extends State<_Row> {
  @override
  void initState() {
    super.initState();
    _enter();
  }

  VoidCallback? _reply() => widget.list.widget
      .actions(widget.messages.first)
      .where((MessageAction action) => action.icon == AppIcon.reply)
      .firstOrNull
      ?.run;

  /// Місце в альбомі одне на всіх: гортаючи до будь-якого з них, показуємо його весь.
  void _enter() {
    for (final Message message in widget.messages) {
      widget.list._rows[message.id] = this;
    }
  }

  void _leave(List<Message> messages) {
    for (final Message message in messages) {
      // З новою опорою новий рядок того самого повідомлення з'являється раніше, ніж зникає старий.
      if (widget.list._rows[message.id] == this) {
        widget.list._rows.remove(message.id);
      }
    }
  }

  @override
  void didUpdateWidget(_Row old) {
    super.didUpdateWidget(old);
    _leave(old.messages);
    _enter();
  }

  @override
  void activate() {
    super.activate();
    _enter();
  }

  /// Ще до кінця кадру: місце рядків питають і посеред розкладання, а цього вже немає.
  @override
  void deactivate() {
    _leave(widget.messages);
    super.deactivate();
  }

  @override
  Widget build(BuildContext context) {
    final OpenChat chat = widget.list._chat;
    final List<Message> messages = widget.messages;
    return PickRow(
      picked: widget.picked,
      onPick: ({required bool range}) => range
          ? chat.picks.upTo(chat.window.messages, messages)
          : chat.picks.toggle(messages),
      child: SwipeReply(
        find: _reply,
        child: PickSlot(picked: widget.picked, child: widget.bubble(context)),
      ),
    );
  }
}

/// Риска, під якою — те, чого людина ще не бачила.
class _UnreadLine extends StatelessWidget {
  const _UnreadLine();

  /// Скільки лишити над першим непрочитаним, коли чат відкривається на ньому.
  static const double space = 44;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Semantics(
      header: true,
      child: Container(
        margin: const EdgeInsets.symmetric(vertical: 6),
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
        color: look.color(ColorRole.unreadBarBg),
        child: Text(
          AppLocalizations.of(context).chatUnreadLine,
          textAlign: TextAlign.center,
          style: look.text(TextRole.service, ColorRole.unreadBarFg),
        ),
      ),
    );
  }
}

class _Day extends StatelessWidget {
  const _Day(this.date);

  final int date;

  @override
  Widget build(BuildContext context) =>
      Semantics(header: true, child: ServicePill(dateText(date)));
}

/// Кругла кнопка «до кінця» з лічильником над нею.
class _ToEnd extends StatelessWidget {
  const _ToEnd({required this.unread, required this.onPressed});

  static const double _size = 42;

  final int unread;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Stack(
      clipBehavior: Clip.none,
      alignment: Alignment.topCenter,
      children: <Widget>[
        DecoratedBox(
          decoration: BoxDecoration(
            color: look.color(ColorRole.toEndBg),
            shape: BoxShape.circle,
            boxShadow: <BoxShadow>[
              BoxShadow(
                color: look.color(ColorRole.shadow),
                offset: const Offset(0, 1),
                blurRadius: 2,
              ),
            ],
          ),
          child: IconAction(
            icon: AppIcon.down,
            tip: AppLocalizations.of(context).chatToEnd(unread),
            color: ColorRole.toEndFg,
            size: const Size.square(_size),
            onPressed: onPressed,
          ),
        ),
        if (unread > 0)
          Positioned(
            top: -CountBadge.height / 2,
            // Число — у підписі кнопки.
            child: ExcludeSemantics(child: CountBadge(count: unread)),
          ),
      ],
    );
  }
}
