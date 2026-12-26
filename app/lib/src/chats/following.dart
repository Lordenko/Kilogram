import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Натиснуті посилання й реклама: спершу питання, коли воно потрібне, далі — чат чи браузер.
/// Адресу UI лише показує: відкриває її ядро за номером (інваріант 17).
class Following extends ChangeNotifier {
  Following(this._core, this._reach, this._go);

  final DutyClient _core;
  final ReachClient _reach;

  /// Перейти в чат; `starts` — там бот, якому є що передати.
  final void Function(LinkFollowed link, {required bool starts}) _go;

  /// Те саме прохання, але людина вже бачила адресу; `null` — питали про рекламу.
  VoidCallback? _again;

  /// Про що питаємо чи чому не вийшло; `null` — нема про що.
  LinkFollowed? asked;

  /// Скарга на рекламу.
  AdReported? report;

  /// Реклама, про рекламодавця якої читають.
  Ad? about;

  /// Чат, куди кличе посилання.
  JoinAsked? invite;

  /// Сказали «так», а сервер ще не відповів.
  bool joins = false;

  bool get isOpen =>
      asked != null || report != null || about != null || invite != null;

  /// Щось відкривають: доведеться питати про адресу — згода піде з [again].
  void follow(VoidCallback again) => _again = again;

  void openMark(int chat, int id, int at) {
    follow(() => _core.openLink(chat, id, at, sure: true));
    _core.openLink(chat, id, at);
  }

  void openAd(Ad ad) {
    _again = null;
    _core.clickAd(ad.ad);
  }

  /// Рядок реклами будується наново з кожним новим дописом, а показ — один.
  void seen(Ad ad) {
    if (_seen.add(ad.ad)) {
      _core.adSeen(ad.ad);
    }
  }

  final Set<int> _seen = <int>{};

  void manageBot(int chat) {
    follow(() => _core.manageBot(chat, sure: true));
    _core.manageBot(chat);
  }

  /// Людина побачила адресу й згодна.
  void agree() {
    final LinkFollowed? link = asked;
    asked = null;
    if (link != null && link.ad != 0) {
      _core.openAd(link.ad);
    } else {
      _again?.call();
    }
    notifyListeners();
  }

  /// Приєднатись до чату, про який щойно прочитали.
  void join() {
    if (invite case final JoinAsked now when !joins) {
      joins = true;
      _reach.answerJoin(now.number, yes: true);
      notifyListeners();
    }
  }

  void invited(JoinAsked news) {
    asked = null;
    joins = false;
    invite = news;
    notifyListeners();
  }

  void tellAbout(Ad ad) {
    about = ad;
    notifyListeners();
  }

  void complain(Ad ad) => _core.reportAd(ad.ad);

  void choose(int option) {
    if (report case final AdReported now) {
      _core.reportAd(now.ad, option: option);
    }
  }

  void close() {
    if (invite case final JoinAsked now) {
      _reach.answerJoin(now.number, yes: false);
    }
    invite = null;
    joins = false;
    asked = null;
    report = null;
    about = null;
    notifyListeners();
  }

  void apply(DutyNews news) {
    switch (news) {
      case LinkFollowed(step: LinkStep.opened):
        asked = null;
      case LinkFollowed(step: LinkStep.chat):
        asked = null;
        invite = null;
        joins = false;
        _go(news, starts: false);
      case LinkFollowed(step: LinkStep.start):
        asked = null;
        _go(news, starts: true);
      case LinkFollowed():
        asked = news;
      case AdReported():
        report = news;
      default:
        return;
    }
    notifyListeners();
  }
}
