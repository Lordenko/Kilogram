import 'package:material_ui/material_ui.dart';

import '../generated.dart';
import '../look.dart';
import 'app_icon.dart';

/// Розділ налаштувань: заголовок, рядки, пояснення під ними.
class SettingsSection extends StatelessWidget {
  const SettingsSection({
    required this.children,
    this.title,
    this.about,
    super.key,
  });

  final String? title;
  final String? about;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final double side = look.metric(Metric.settingsPaddingX);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        if (title case final String title)
          Padding(
            padding: EdgeInsets.fromLTRB(side, 14, side, 6),
            child: Semantics(
              header: true,
              child: Text(
                title,
                style: look.text(TextRole.section, ColorRole.linkFg),
              ),
            ),
          ),
        ...children,
        if (about case final String about)
          Padding(
            padding: EdgeInsets.fromLTRB(side, 6, side, 14),
            child: Text(
              about,
              style: look.text(TextRole.small, ColorRole.windowSubFg),
            ),
          ),
      ],
    );
  }
}

/// Рядок налаштувань: іконка, назва, значення праворуч.
class SettingsRow extends StatelessWidget {
  const SettingsRow({
    required this.label,
    required this.onTap,
    this.icon,
    this.value,
    this.trailing,
    this.selected,
    this.danger = false,
    super.key,
  });

  final String label;

  /// `null` — зараз не можна.
  final VoidCallback? onTap;
  final AppIcon? icon;

  /// Чинне значення словами.
  final String? value;
  final Widget? trailing;

  /// Для рядків вибору «один із кількох»: чи вибрано цей.
  final bool? selected;
  final bool danger;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final ColorRole fg = onTap == null
        ? ColorRole.disabledFg
        : danger
        ? ColorRole.dangerFg
        : ColorRole.windowFg;
    return Semantics(
      container: true,
      button: selected == null,
      inMutuallyExclusiveGroup: selected != null,
      checked: selected,
      child: InkWell(
        onTap: onTap,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minHeight: look.metric(Metric.settingsRowHeight),
          ),
          child: Padding(
            padding: EdgeInsets.symmetric(
              horizontal: look.metric(Metric.settingsPaddingX),
              vertical: 4,
            ),
            child: Row(
              spacing: 14,
              children: <Widget>[
                if (icon case final AppIcon icon)
                  SizedBox.square(
                    dimension: 24,
                    child: Center(
                      child: AppIconView(
                        icon,
                        color: look.color(danger ? fg : ColorRole.iconFg),
                      ),
                    ),
                  ),
                if (selected case final bool selected)
                  _Choice(selected: selected),
                Expanded(
                  child: Text(label, style: look.text(TextRole.body, fg)),
                ),
                if (value case final String value)
                  Flexible(
                    child: Text(
                      value,
                      textAlign: TextAlign.end,
                      style: look.text(TextRole.body, ColorRole.linkFg),
                    ),
                  ),
                ?trailing,
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Кружок вибору. Про стан каже рядок.
class _Choice extends StatelessWidget {
  const _Choice({required this.selected});

  final bool selected;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Container(
      width: 18,
      height: 18,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        border: Border.all(
          color: look.color(selected ? ColorRole.accentBg : ColorRole.iconFg),
          width: selected ? 5 : 2,
        ),
      ),
    );
  }
}
