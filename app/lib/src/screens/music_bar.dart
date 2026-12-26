import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/music.dart';
import '../content/song.dart' show songTitle;
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart' show durationText;
import 'chat_slots.dart' show MessageAction;
import 'chat_texts.dart';

/// Програвач музики над усіма екранами: доки вона є, спинити її можна звідусіль.
class MusicBar extends StatefulWidget {
  const MusicBar({required this.music, required this.onShow, super.key});

  final MusicShow music;

  /// Показати повідомлення з піснею.
  final void Function(int chat, int id) onShow;

  @override
  State<MusicBar> createState() => _MusicBarState();
}

class _MusicBarState extends State<MusicBar> {
  bool _queue = false;

  /// Куди тягнуть: просимо лише те місце, де відпустили.
  double? _drag;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.music,
    builder: (BuildContext context, _) => switch (widget.music.now) {
      null => const SizedBox.shrink(),
      final SongNow now => Material(
        color: Look.of(context).color(ColorRole.composerBg),
        child: SafeArea(
          bottom: false,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 8),
                child: _row(context, now),
              ),
              if (_queue) _MusicQueue(music: widget.music),
            ],
          ),
        ),
      ),
    },
  );

  Widget _row(BuildContext context, SongNow now) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final MusicShow music = widget.music;
    final bool on = music.isOn;
    return Row(
      children: <Widget>[
        IconAction(
          icon: AppIcon.playerPrevious,
          tip: l10n.musicPrevious,
          onPressed: music.previous,
        ),
        IconAction(
          icon: on ? AppIcon.pause : AppIcon.play,
          tip: on ? l10n.musicPause : l10n.musicPlay,
          onPressed: () => music.toggle(now.chat, now.id),
        ),
        IconAction(
          icon: AppIcon.playerNext,
          tip: l10n.musicNext,
          onPressed: music.hasNext ? music.next : null,
        ),
        const SizedBox(width: 4),
        Expanded(child: _middle(context, now)),
        const SizedBox(width: 4),
        IconAction(
          icon: AppIcon.down,
          color: _queue ? ColorRole.linkFg : ColorRole.iconFg,
          tip: _queue ? l10n.musicQueueHide : l10n.musicQueueShow,
          onPressed: () => setState(() => _queue = !_queue),
        ),
        IconAction(
          icon: AppIcon.close,
          tip: l10n.musicClose,
          onPressed: music.close,
        ),
      ],
    );
  }

  Widget _middle(BuildContext context, SongNow now) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final MusicShow music = widget.music;
    final Song? song = music.song;
    final int length = (song?.seconds ?? 0) * Duration.millisecondsPerSecond;
    final double at =
        _drag ??
        (length == 0 ? music.position : math.min(music.position, length))
            .toDouble();
    final PlayTrouble? trouble = now.trouble;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        const SizedBox(height: 4),
        Row(
          spacing: 8,
          children: <Widget>[
            Expanded(
              child: Tooltip(
                message: l10n.musicShowInChat,
                child: InkWell(
                  onTap: () => widget.onShow(now.chat, now.id),
                  child: Text(
                    songTitle(l10n, song?.title ?? ''),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: look.text(TextRole.body, ColorRole.windowFg),
                  ),
                ),
              ),
            ),
            if (trouble == null)
              ExcludeSemantics(
                child: Text(
                  <String>[
                    _said(at),
                    if (length != 0) _said(length.toDouble()),
                  ].join(' / '),
                  style: look.text(TextRole.body, ColorRole.windowSubFg),
                ),
              ),
          ],
        ),
        if (trouble != null)
          Semantics(
            liveRegion: true,
            child: Text(
              playTroubleText(l10n, trouble),
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: look.text(TextRole.body, ColorRole.dangerFg),
            ),
          )
        else
          _place(l10n, length: length, at: at),
        const SizedBox(height: 4),
      ],
    );
  }

  Widget _place(
    AppLocalizations l10n, {
    required int length,
    required double at,
  }) => Semantics(
    label: l10n.musicPlace,
    child: SliderTheme(
      data: SliderTheme.of(context).copyWith(
        trackHeight: 2,
        padding: EdgeInsets.zero,
        thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 5),
        overlayShape: const RoundSliderOverlayShape(overlayRadius: 10),
      ),
      child: Slider(
        max: length == 0 ? 1 : length.toDouble(),
        value: length == 0 ? 0 : at,
        semanticFormatterCallback: _said,
        // Без тривалості мотати нема куди.
        onChanged: length == 0
            ? null
            : (double at) => setState(() => _drag = at),
        onChangeEnd: (double at) {
          setState(() => _drag = null);
          widget.music.seek(at.round());
        },
      ),
    ),
  );

  static String _said(double at) =>
      durationText(at ~/ Duration.millisecondsPerSecond);
}

/// Черга: натиснути — грати звідти.
class _MusicQueue extends StatefulWidget {
  const _MusicQueue({required this.music});

  final MusicShow music;

  @override
  State<_MusicQueue> createState() => _MusicQueueState();
}

class _MusicQueueState extends State<_MusicQueue> {
  static const double _rowHeight = 40;
  static const int _rows = 6;

  /// Те, що грає, — перед очима, а не десь унизу.
  late final ScrollController _scroll = ScrollController(
    initialScrollOffset:
        math.max(
          0,
          widget.music.songs.indexWhere(
                (Song song) => song.id == widget.music.now?.id,
              ) -
              1,
        ) *
        _rowHeight,
  );

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final List<Song> songs = widget.music.songs;
    return SizedBox(
      height: math.min(songs.length, _rows) * _rowHeight,
      child: ListView.builder(
        controller: _scroll,
        itemExtent: _rowHeight,
        itemCount: songs.length,
        itemBuilder: (BuildContext context, int at) =>
            _song(context, songs[at]),
      ),
    );
  }

  Widget _song(BuildContext context, Song song) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final MusicShow music = widget.music;
    final bool current = song.id == music.now?.id;
    final bool on = current && music.isOn;
    return Semantics(
      button: true,
      selected: current,
      child: InkWell(
        onTap: () => music.toggle(music.now!.chat, song.id),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Row(
            spacing: 12,
            children: <Widget>[
              AppIconView(
                on ? AppIcon.pause : AppIcon.play,
                color: look.color(
                  current ? ColorRole.linkFg : ColorRole.iconFg,
                ),
              ),
              Expanded(
                child: Text(
                  songTitle(l10n, song.title),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(
                    TextRole.body,
                    current ? ColorRole.linkFg : ColorRole.windowFg,
                  ),
                ),
              ),
              if (song.seconds != 0)
                Text(
                  durationText(song.seconds),
                  style: look.text(TextRole.body, ColorRole.windowSubFg),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Грати з меню повідомлення: із клавіатури до кнопки в бульбашці не дійти.
Iterable<MessageAction> musicActions(
  BuildContext context,
  OpenChat chat,
  Message message,
) sync* {
  if (message.file?.song != null) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final bool on = chat.music.isPlaying(chat.chat, message.id);
    yield (
      icon: on ? AppIcon.pause : AppIcon.play,
      label: on ? l10n.musicPause : l10n.musicPlay,
      run: () => chat.music.toggle(chat.chat, message.id),
      danger: false,
    );
  }
}
