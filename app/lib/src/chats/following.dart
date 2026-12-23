import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Натиснуті посилання й реклама: спершу питання, коли воно потрібне, далі — чат чи браузер.
/// Адресу UI лише показує: відкриває її ядро за номером (інваріант 17).
class Following extends ChangeNotifier {
  Following(this._core, this._go);

  final DutyClient _core;

  /// Перейти в чат; `starts` — там бот, якому є що передати.
  final void Function(LinkFollowed link, {required bool starts}) _go;

  /// Мітка, яку відкривають: з якого повідомлення й котра.
  (int, int, int)? _mark;

  /// Чат, керування ботом якого відкривають; 0 — не його.
  int _managed = 0;

  /// Про що питаємо чи чому не вийшло; `null` — нема про що.
  LinkFollowed? asked;

  /// Скарга на рекламу.
  AdReported? report;

  /// Реклама, про рекламодавця якої читають.
  Ad? about;

  bool get isOpen => asked != null || report != null || about != null;

  void openMark(int chat, int id, int at) {
    _mark = (chat, id, at);
    _managed = 0;
    _core.openLink(chat, id, at);
  }

  void openAd(Ad ad) {
    _mark = null;
    _managed = 0;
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
    _mark = null;
    _managed = chat;
    _core.manageBot(chat);
  }

  /// Людина побачила адресу й згодна.
  void agree() {
    final LinkFollowed? link = asked;
    asked = null;
    if (link != null && link.ad != 0) {
      _core.openAd(link.ad);
    } else if (_mark case (final int chat, final int id, final int at)) {
      _core.openLink(chat, id, at, sure: true);
    } else if (_managed != 0) {
      _core.manageBot(_managed, sure: true);
    }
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
