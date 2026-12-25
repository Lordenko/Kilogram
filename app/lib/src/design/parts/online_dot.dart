import 'package:flutter/widgets.dart';

import '../../chats/people.dart';
import '../../motion/pop.dart';
import '../generated.dart';
import '../look.dart';

/// Аватар із крапкою «у мережі» в кутку. Стежить лише за своєю людиною: чужа новина рядка не
/// перебудовує.
class OnlineDot extends StatefulWidget {
  const OnlineDot({
    required this.chat,
    required this.size,
    required this.tone,
    required this.child,
    super.key,
  });

  final int chat;

  /// Бік аватара.
  final double size;

  /// На якому тлі: довкола крапки — вирізка його кольору.
  final Tone tone;
  final Widget child;

  @override
  State<OnlineDot> createState() => _OnlineDotState();
}

class _OnlineDotState extends State<OnlineDot> {
  People? _people;
  bool _online = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final People? people = PeopleScope.of(context);
    if (!identical(people, _people)) {
      _people?.removeListener(_look);
      _people = people?..addListener(_look);
    }
    _online = _now;
  }

  @override
  void didUpdateWidget(OnlineDot old) {
    super.didUpdateWidget(old);
    _online = _now;
  }

  bool get _now => _people?.isOnline(widget.chat) ?? false;

  void _look() {
    if (_now != _online) {
      setState(() => _online = _now);
    }
  }

  @override
  void dispose() {
    _people?.removeListener(_look);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final double side = widget.size * 0.28;
    return Stack(
      clipBehavior: Clip.none,
      children: <Widget>[
        widget.child,
        Positioned(
          right: 0,
          bottom: 0,
          child: Appearing(
            visible: _online,
            from: 0,
            child: Container(
              width: side,
              height: side,
              decoration: BoxDecoration(
                color: look.color(ColorRole.listOnline, widget.tone),
                shape: BoxShape.circle,
                border: Border.all(
                  color: look.color(ColorRole.listBg, widget.tone),
                  width: 2,
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}
