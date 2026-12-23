import 'package:flutter/widgets.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';

/// Над полем: на що відповідаємо чи що редагуємо.
class QuoteBar extends StatelessWidget {
  const QuoteBar({
    required this.icon,
    required this.title,
    required this.text,
    required this.onClose,
    super.key,
  });

  static const double _height = 49;

  final AppIcon icon;
  final String title;
  final String text;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return ConstrainedBox(
      constraints: const BoxConstraints(minHeight: _height),
      child: Row(
        children: <Widget>[
          SizedBox(
            width: 44,
            child: Center(
              child: AppIconView(
                icon,
                color: look.color(ColorRole.composerTitle),
              ),
            ),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.author, ColorRole.composerTitle),
                ),
                Text(
                  text.replaceAll('\n', ' '),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.message, ColorRole.composerFg),
                ),
              ],
            ),
          ),
          IconAction(
            icon: AppIcon.close,
            tip: AppLocalizations.of(context).actionClose,
            size: const Size(44, _height),
            onPressed: onClose,
          ),
        ],
      ),
    );
  }
}
