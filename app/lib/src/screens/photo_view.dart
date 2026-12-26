import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/pictures.dart';
import '../chats/viewing.dart';
import '../content/file.dart';
import '../content/photo.dart';
import '../core/binding.dart';
import '../core/core_client.dart';
import '../core/full_screen.dart';
import '../design/generated.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/photo_zoom.dart';
import '../widgets/window_layer.dart';
import 'film_view.dart';

/// Фото чи відео з чату на все вікно; поки жодного не розгорнуто — нічого.
class PhotoView extends StatefulWidget {
  const PhotoView({required this.chat, super.key});

  final OpenChat chat;

  @override
  State<PhotoView> createState() => _PhotoViewState();
}

class _PhotoViewState extends State<PhotoView> {
  static const double _maxScale = 8;
  static const double _zoomStep = 1.5;

  /// Скільки частин історії без жодного фото просити за один натиск.
  static const int _pagesMax = 5;

  final TransformationController _zoom = TransformationController();
  Offset _tapped = Offset.zero;

  /// Куди гортають, доки серед завантаженого там нічого немає; 0 — нікуди.
  int _seeks = 0;
  int _pages = 0;

  /// Повідомлень у вікні, коли просили востаннє: нові прийшли — подивитись іще раз.
  int _had = 0;

  OpenChat get _chat => widget.chat;

  @override
  void initState() {
    super.initState();
    _chat.addListener(_onChat);
  }

  @override
  void dispose() {
    _chat.removeListener(_onChat);
    if (_chat.viewed != null) {
      FullScreen.instance.leave();
    }
    _zoom.dispose();
    super.dispose();
  }

  void _onChat() {
    if (_chat.viewed == null) {
      _seeks = 0;
      // Віджет живе далі: наступне фото інакше відкрилось би збільшеним.
      _zoom.value = Matrix4.identity();
      FullScreen.instance.leave();
    } else if (_seeks != 0 && _chat.window.messages.length != _had) {
      _turn(_seeks, again: true);
    }
  }

  void _turn(int step, {bool again = false}) {
    if (_chat.beside(step) case final Message next) {
      _seeks = 0;
      _zoom.value = Matrix4.identity();
      _chat.turnTo(next);
      return;
    }
    _pages = again ? _pages + 1 : 0;
    final bool asks = _chat.hasMore(step) && _pages < _pagesMax;
    setState(() => _seeks = asks ? step : 0);
    if (asks) {
      _had = _chat.window.messages.length;
      _chat.askBeside(step);
    }
  }

  /// Збільшити в [times] разів довкола [at]; без нього — довкола середини.
  void _scale(double times, [Offset? at]) {
    final double now = _zoom.value.getMaxScaleOnAxis();
    final double next = (now * times).clamp(1, _maxScale).toDouble();
    if (next == 1) {
      _zoom.value = Matrix4.identity();
      return;
    }
    final Offset focus = at ?? (context.size ?? Size.zero).center(Offset.zero);
    final Offset scene = _zoom.toScene(focus);
    _zoom.value = Matrix4.identity()
      ..translateByDouble(focus.dx, focus.dy, 0, 1)
      ..scaleByDouble(next, next, 1, 1)
      ..translateByDouble(-scene.dx, -scene.dy, 0, 1);
  }

  void _toggleZoom() => _zoom.value.isIdentity()
      ? _scale(_zoomStep * _zoomStep, _tapped)
      : _zoom.value = Matrix4.identity();

  void _copy(Message message) {
    final ui.Image? image =
        _chat.pictures[(message.id, PictureSize.full)] ??
        _chat.pictures[(message.id, PictureSize.small)];
    if (image != null && _chat.canCopy(message)) {
      unawaited(copyPicture(image));
    }
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[
      _chat,
      _chat.pictures,
      FullScreen.instance,
    ]),
    builder: (BuildContext context, _) {
      final Message? message = _chat.viewed;
      final Media? media = message?.file;
      return PhotoZoom(
        pictures: _chat.pictures,
        id: message?.id,
        ratio: media == null ? 1 : photoPlace(media).ratio,
        // Стерте, поки на нього дивились, зникає одразу, а секретне — завжди.
        leaves: (int id) =>
            _chat.kind != ChatKind.secret && _chat.window[id] != null,
        builder: (BuildContext context, Widget Function(Widget) fly) =>
            _layer(context, message!, fly),
      );
    },
  );

  Widget _layer(
    BuildContext context,
    Message message,
    Widget Function(Widget picture) fly,
  ) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final bool film = message.file?.kind.isFilm ?? false;
    final bool copies = _chat.canCopy(message);
    final bool full = FullScreen.instance.value;
    return CallbackShortcuts(
      bindings: <ShortcutActivator, VoidCallback>{
        const SingleActivator(LogicalKeyboardKey.arrowLeft): () => _turn(-1),
        const SingleActivator(LogicalKeyboardKey.arrowRight): () => _turn(1),
        const SingleActivator(LogicalKeyboardKey.keyF):
            FullScreen.instance.toggle,
        const SingleActivator(LogicalKeyboardKey.f11):
            FullScreen.instance.toggle,
        if (!film) ...<ShortcutActivator, VoidCallback>{
          const CharacterActivator('+'): () => _scale(_zoomStep),
          const CharacterActivator('='): () => _scale(_zoomStep),
          const CharacterActivator('-'): () => _scale(1 / _zoomStep),
          const CharacterActivator('0'): () => _zoom.value = Matrix4.identity(),
          const SingleActivator(LogicalKeyboardKey.keyC, control: true): () =>
              _copy(message),
        },
      },
      child: WindowLayer(
        label: switch (message.file?.kind) {
          MediaKind.gif => l10n.contentAnimation,
          MediaKind.video => l10n.contentVideo,
          _ => l10n.contentPhoto,
        },
        closeLabel: l10n.actionClose,
        onClose: _chat.closePhoto,
        note: film
            ? FilmNote(chat: _chat, message: message)
            : FileNotice.of(_chat),
        buttons: <Widget>[
          if (copies)
            IconButton.filledTonal(
              onPressed: () => _copy(message),
              tooltip: l10n.photoCopy,
              icon: const AppIconView(AppIcon.copy),
            ),
          FileButton(
            leaving: message.isLeaving,
            save: message.file?.save ?? false,
            moving: _chat.movingOf(message.id),
            commands: _chat.commandsFor(message),
          ),
          if (message.file?.kind == MediaKind.video)
            IconButton.filledTonal(
              onPressed: _chat.shrinkFilm,
              tooltip: l10n.filmShrink,
              icon: const AppIconView(AppIcon.showInChat),
            ),
          IconButton.filledTonal(
            onPressed: FullScreen.instance.toggle,
            tooltip: full ? l10n.viewerFullScreenExit : l10n.viewerFullScreen,
            icon: AppIconView(
              full ? AppIcon.fullscreenExit : AppIcon.fullscreen,
            ),
          ),
        ],
        child: Stack(
          fit: StackFit.expand,
          children: <Widget>[
            KeyedSubtree(
              key: ValueKey<int>(message.id),
              child: film
                  ? FilmStage(chat: _chat, message: message)
                  : _photo(l10n, message, fly),
            ),
            for (final int step in const <int>[-1, 1]) ?_arrow(l10n, step),
          ],
        ),
      ),
    );
  }

  Widget _photo(
    AppLocalizations l10n,
    Message message,
    Widget Function(Widget picture) fly,
  ) {
    final Pictures pictures = _chat.pictures;
    final int id = message.id;
    return Stack(
      fit: StackFit.expand,
      children: <Widget>[
        GestureDetector(
          excludeFromSemantics: true,
          onDoubleTapDown: (TapDownDetails tap) => _tapped = tap.localPosition,
          onDoubleTap: _toggleZoom,
          child: fly(
            InteractiveViewer(
              transformationController: _zoom,
              maxScale: _maxScale,
              child: SizedBox.expand(
                child: MessagePicture(pictures: pictures, id: id, full: true),
              ),
            ),
          ),
        ),
        if (pictures[(id, PictureSize.full)] == null)
          Center(
            child: pictures.troubleOf(id) == null
                // Мініатюру вже можна збільшувати.
                ? IgnorePointer(
                    child: CircularProgressIndicator(
                      semanticsLabel: l10n.photoLoading,
                    ),
                  )
                : FilledButton.tonalIcon(
                    onPressed: () => pictures.retry(id),
                    icon: const AppIconView(AppIcon.restart),
                    label: Text(l10n.photoRetry),
                  ),
          ),
      ],
    );
  }

  /// `null` — у той бік гортати нема куди.
  Widget? _arrow(AppLocalizations l10n, int step) {
    if (_chat.beside(step) == null && !_chat.hasMore(step)) {
      return null;
    }
    final bool back = step < 0;
    return Align(
      alignment: back ? Alignment.centerLeft : Alignment.centerRight,
      child: Padding(
        padding: const EdgeInsets.all(8),
        child: IconButton.filledTonal(
          // Вимкнена кнопка віддала б фокус «Закрити», і наступний пробіл закрив би перегляд.
          onPressed: () {
            if (_seeks != step) {
              _turn(step);
            }
          },
          tooltip: back ? l10n.viewerOlder : l10n.viewerNewer,
          icon: _seeks == step
              ? SizedBox.square(
                  dimension: 20,
                  child: CircularProgressIndicator(
                    strokeWidth: 2,
                    semanticsLabel: l10n.chatLoading,
                  ),
                )
              : Transform.flip(
                  flipX: back,
                  child: const AppIconView(AppIcon.viewerNext),
                ),
        ),
      ),
    );
  }
}
