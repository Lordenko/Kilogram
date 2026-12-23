import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../chats/voices.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart' show durationText;

/// Голосове, яке слухають, а його чату на екрані немає: без цього рядка спинити його було б нічим.
class VoiceBar extends StatelessWidget {
  const VoiceBar({
    required this.chats,
    required this.calls,
    required this.covered,
    super.key,
  });

  final Chats chats;
  final CallShow calls;

  /// Замість чатів — інший екран.
  final bool covered;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[
      chats,
      chats.voices,
      chats.once,
      calls,
    ]),
    builder: (BuildContext context, _) {
      final OpenChat? open = chats.open;
      return switch (chats.voices.now) {
        // Одноразове спиняє його власний шар.
        (final int chat, final int id)
            when !chats.once.isOpen &&
                (covered || calls.isExpanded || open?.chat != chat) =>
          _bar(
            context,
            chat,
            id,
            open?.chat == chat ? open!.title : chats.voices.title,
          ),
        _ => const SizedBox.shrink(),
      };
    },
  );

  Widget _bar(BuildContext context, int chat, int id, String title) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final VoiceShow voices = chats.voices;
    final String time = durationText(
      voices.positionOf(chat, id) ~/ Duration.millisecondsPerSecond,
    );
    return Material(
      color: look.color(ColorRole.composerBg),
      child: SafeArea(
        bottom: false,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12),
          child: Row(
            spacing: 8,
            children: <Widget>[
              const AppIconView(AppIcon.play),
              Expanded(
                child: Text(
                  <String>[
                    l10n.contentVoice,
                    if (title.isNotEmpty) title,
                  ].join(' · '),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.body, ColorRole.windowFg),
                ),
              ),
              ExcludeSemantics(
                child: Text(
                  time,
                  style: look.text(TextRole.body, ColorRole.windowSubFg),
                ),
              ),
              IconAction(
                icon: AppIcon.close,
                tip: l10n.voiceStop,
                onPressed: voices.stop,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
