import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import 'layer_focus.dart';

/// Картка посередині вікна, поверх чатів: не маршрут — екран задає ядро, і зі зміною екрана вона
/// мусить зникнути сама. Закривають Esc, кнопка й клац поруч.
class SheetLayer extends StatefulWidget {
  const SheetLayer({
    required this.title,
    required this.onClose,
    required this.children,
    super.key,
  });

  final String title;
  final VoidCallback onClose;
  final List<Widget> children;

  @override
  State<SheetLayer> createState() => _SheetLayerState();
}

class _SheetLayerState extends State<SheetLayer> {
  static const double _width = 440;

  final FocusNode _close = FocusNode();

  @override
  void dispose() {
    _close.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return LayerFocus(
      label: widget.title,
      first: _close,
      onClose: widget.onClose,
      child: Stack(
        children: <Widget>[
          Positioned.fill(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              excludeFromSemantics: true,
              onTap: widget.onClose,
              child: ColoredBox(color: look.color(ColorRole.layerBg)),
            ),
          ),
          Center(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: _width),
                child: Material(
                  color: look.color(ColorRole.windowBg),
                  borderRadius: BorderRadius.circular(
                    look.metric(Metric.menuRadius),
                  ),
                  clipBehavior: Clip.antiAlias,
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: <Widget>[
                      Padding(
                        padding: const EdgeInsets.fromLTRB(20, 8, 8, 4),
                        child: Row(
                          children: <Widget>[
                            Expanded(
                              child: Semantics(
                                header: true,
                                child: Text(
                                  widget.title,
                                  style: look.text(
                                    TextRole.title,
                                    ColorRole.windowBoldFg,
                                  ),
                                ),
                              ),
                            ),
                            IconAction(
                              focusNode: _close,
                              icon: AppIcon.close,
                              tip: AppLocalizations.of(context).actionClose,
                              onPressed: widget.onClose,
                            ),
                          ],
                        ),
                      ),
                      Flexible(
                        child: SingleChildScrollView(
                          padding: const EdgeInsets.fromLTRB(20, 4, 20, 20),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            spacing: 12,
                            children: widget.children,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Звичайний текст у картці.
class SheetText extends StatelessWidget {
  const SheetText(this.text, {this.quiet = false, super.key});

  final String text;

  /// Пояснення, а не головне.
  final bool quiet;

  @override
  Widget build(BuildContext context) => Text(
    text,
    style: Look.of(
      context,
    ).text(TextRole.body, quiet ? ColorRole.windowSubFg : ColorRole.windowFg),
  );
}
