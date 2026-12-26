import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';
import '../widgets/sheet_layer.dart';
import 'chat_texts.dart';
import 'pinned_strip.dart' show excerptOf;

/// Коли піде відкладене, словами.
String laterText(AppLocalizations l10n, int date) => date >= whenOnline
    ? l10n.dutyWhenOnline
    : '${dateText(date)} ${clockText(date)}';

/// Дата й час із двох полів, Unix; `null` — такого часу немає.
int? dateFrom(String day, String time) {
  final RegExpMatch? date = RegExp(r'^(\d{1,2})[./](\d{1,2})[./](\d{4})$')
      .firstMatch(day.trim());
  final RegExpMatch? clock = RegExp(r'^(\d{1,2}):(\d{2})$')
      .firstMatch(time.trim());
  if (date == null || clock == null) {
    return null;
  }
  int part(RegExpMatch match, int at) => int.parse(match[at]!);
  final DateTime when = DateTime(
    part(date, 3),
    part(date, 2),
    part(date, 1),
    part(clock, 1),
    part(clock, 2),
  );
  // `DateTime` мовчки зробив би з 31/02 третє березня.
  final bool same =
      when.day == part(date, 1) &&
      when.month == part(date, 2) &&
      when.hour == part(clock, 1) &&
      when.minute == part(clock, 2);
  return same ? when.millisecondsSinceEpoch ~/ 1000 : null;
}

/// Вибір часу: готові відповіді й поля для власного.
class WhenPicker extends StatefulWidget {
  const WhenPicker({
    required this.action,
    required this.onDate,
    this.from,
    super.key,
  });

  /// Що станеться.
  final String action;
  final ValueChanged<int> onDate;

  /// Час, від якого починати; `null` — за годину.
  final int? from;

  @override
  State<WhenPicker> createState() => _WhenPickerState();
}

class _WhenPickerState extends State<WhenPicker> {
  late final int _start =
      widget.from ??
      DateTime.now().add(const Duration(hours: 1)).millisecondsSinceEpoch ~/
          1000;
  late final TextEditingController _day = TextEditingController(
    text: dateText(_start),
  );
  late final TextEditingController _time = TextEditingController(
    text: clockText(_start),
  );

  /// Що не так із введеним; `null` — ще не пробували або все гаразд.
  String? _wrong;

  @override
  void dispose() {
    _day.dispose();
    _time.dispose();
    super.dispose();
  }

  void _done() {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final int? date = dateFrom(_day.text, _time.text);
    if (date == null) {
      setState(() => _wrong = l10n.dutyWhenWrong);
    } else if (date * 1000 <= DateTime.now().millisecondsSinceEpoch) {
      setState(() => _wrong = l10n.dutyWhenPast);
    } else {
      widget.onDate(date);
    }
  }

  void _forget() => setState(() => _wrong = null);

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        EntryField(
          controller: _day,
          label: l10n.dutyWhenDay,
          keyboardType: TextInputType.datetime,
          autofocus: false,
          onChanged: _forget,
          onSubmitted: _done,
        ),
        EntryField(
          controller: _time,
          label: l10n.dutyWhenTime,
          keyboardType: TextInputType.datetime,
          autofocus: false,
          onChanged: _forget,
          onSubmitted: _done,
        ),
        if (_wrong case final String wrong) ErrorNote(wrong),
        FilledButton(onPressed: _done, child: Text(widget.action)),
      ],
    );
  }
}

/// Відкласти набране.
class DelayPicker extends StatelessWidget {
  const DelayPicker({required this.chat, super.key});

  final OpenChat chat;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        // Лише в розмові з людиною: у групі «у мережі» — невідомо хто.
        if (chat.kind == ChatKind.person)
          SettingsRow(
            icon: AppIcon.schedule,
            label: l10n.dutyWhenOnline,
            onTap: () => chat.onDelay?.call(null),
          ),
        WhenPicker(
          action: l10n.dutyDelay,
          onDate: (int date) => chat.onDelay?.call(date),
        ),
      ],
    );
  }
}

/// Відкладені повідомлення чату: надіслати вже, перенести, викинути.
class LaterList extends StatefulWidget {
  const LaterList({required this.chat, super.key});

  final OpenChat chat;

  @override
  State<LaterList> createState() => _LaterListState();
}

class _LaterListState extends State<LaterList> {
  /// Яке переносять.
  int? _moving;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final LaterChanged? later = widget.chat.duties.later;
    if (later == null || (later.loading && later.messages.isEmpty)) {
      return SheetText(l10n.chatLoading, quiet: true);
    }
    if (later.messages.isEmpty) {
      return SheetText(l10n.dutyLaterEmpty, quiet: true);
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        for (final Message message in later.messages) _row(l10n, message),
      ],
    );
  }

  Widget _row(AppLocalizations l10n, Message message) {
    final Look look = Look.of(context);
    // Сервер його ще не має: переносити нема чого, а час відомий лише нам.
    final bool own = message.id < 0;
    final String when = own
        ? '${laterText(l10n, message.date)} · '
              '${deliveryText(l10n, message.delivery, read: false)}'
        : laterText(l10n, message.date);
    return Column(
      key: ValueKey<int>(message.id),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Row(
          children: <Widget>[
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    when,
                    style: look.text(TextRole.small, ColorRole.windowSubFg),
                  ),
                  Text(
                    excerptOf(l10n, message),
                    maxLines: 3,
                    overflow: TextOverflow.ellipsis,
                    style: look.text(TextRole.body),
                  ),
                ],
              ),
            ),
            if (!own) ...<Widget>[
              IconAction(
                icon: AppIcon.send,
                tip: l10n.dutyLaterNow,
                onPressed: () => widget.chat.duties.sendNow(message.id),
              ),
              IconAction(
                icon: AppIcon.calendar,
                tip: l10n.dutyLaterMove,
                onPressed: () => setState(
                  () => _moving = _moving == message.id ? null : message.id,
                ),
              ),
            ] else if (message.delivery == Delivery.failed)
              IconAction(
                icon: AppIcon.restart,
                tip: l10n.messageRetry,
                onPressed: () => widget.chat.retry(message.id),
              ),
            IconAction(
              icon: AppIcon.delete,
              tip: l10n.messageDelete,
              onPressed: () => widget.chat.duties.deleteLater(message.id),
            ),
          ],
        ),
        if (_moving == message.id)
          WhenPicker(
            action: l10n.dutyLaterMove,
            from: message.date >= whenOnline ? null : message.date,
            onDate: (int date) {
              setState(() => _moving = null);
              widget.chat.duties.moveLater(message.id, date);
            },
          ),
      ],
    );
  }
}
