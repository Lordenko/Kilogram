import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../chats/pictures.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';

/// Накриває фото чи відео, яке відправник сховав під спойлером, доки на нього не натиснуть. Самого
/// вмісту доти в дереві немає: лише мініатюра, розмита так, що нічого не розібрати.
class SpoilerVeil extends StatelessWidget {
  const SpoilerVeil({
    required this.message,
    required this.pictures,
    required this.child,
    super.key,
  });

  static const double _blur = 24;

  final Message message;
  final Pictures pictures;
  final Widget child;

  @override
  Widget build(BuildContext context) => message.file?.spoiler ?? false
      ? ListenableBuilder(
          listenable: pictures,
          builder: (BuildContext context, _) =>
              pictures.isVeiled(message) ? _veil(context) : child,
        )
      : child;

  Widget _veil(BuildContext context) {
    final Look look = Look.of(context);
    final ui.Image? tiny = pictures[(message.id, PictureSize.tiny)];
    void show() => pictures.bare(message.id);
    return Semantics(
      button: true,
      excludeSemantics: true,
      label: AppLocalizations.of(context).spoilerShow,
      onTap: show,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          onTap: show,
          child: ColoredBox(
            color: look.color(ColorRole.windowBgOver),
            child: Stack(
              fit: StackFit.expand,
              children: <Widget>[
                if (tiny != null)
                  ClipRect(
                    child: ImageFiltered(
                      imageFilter: ui.ImageFilter.blur(
                        sigmaX: _blur,
                        sigmaY: _blur,
                        tileMode: TileMode.clamp,
                      ),
                      child: RawImage(image: tiny, fit: BoxFit.cover),
                    ),
                  ),
                Center(
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: look.color(ColorRole.mediaBg),
                      shape: BoxShape.circle,
                    ),
                    child: Padding(
                      padding: const EdgeInsets.all(10),
                      child: AppIconView(
                        AppIcon.spoiler,
                        color: look.color(ColorRole.mediaFg),
                      ),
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
}
