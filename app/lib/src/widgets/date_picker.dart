import 'package:material_ui/material_ui.dart';

import '../l10n/generated/app_localizations.dart';

/// Календар із кнопкою: зміна місяця чи року — ще не вибір.
class DatePicker extends StatefulWidget {
  const DatePicker({required this.onDate, this.action, super.key});

  /// Початок вибраного дня, Unix.
  final ValueChanged<int> onDate;

  /// Напис кнопки; `null` — «Перейти».
  final String? action;

  @override
  State<DatePicker> createState() => DatePickerState();
}

class DatePickerState extends State<DatePicker> {
  /// Раніше за Telegram повідомлень не буває.
  static final DateTime _first = DateTime(2013, 8);

  final DateTime _last = DateTime.now();
  late DateTime _day = _last;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: <Widget>[
      CalendarDatePicker(
        initialDate: _day,
        firstDate: _first,
        lastDate: _last,
        onDateChanged: (DateTime day) => _day = day,
      ),
      FilledButton(
        onPressed: () => widget.onDate(
          DateTime(_day.year, _day.month, _day.day).millisecondsSinceEpoch ~/
              1000,
        ),
        child: Text(widget.action ?? AppLocalizations.of(context).actGo),
      ),
    ],
  );
}
