import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api.dart' as rust;
import '../rust/api/act.dart' as rust show ActInfo;
import '../rust/api/duty.dart' as rust show DutyInfo;
import '../rust/api/panel.dart' as rust show PanelInfo;
import '../rust/api/reach.dart' as rust show ReachInfo;
import '../rust/api/scene.dart' as rust show SceneInfo;
import '../rust/api/studio.dart' as rust show StudioInfo;
import '../rust/api/talk.dart' as rust show TalkInfo, showChats;
import '../rust/api/warm.dart'
    as rust
    show RoomInfo, SpotInfo, WarmInfo, standAt;
import '../rust/frb_generated.dart';
import 'bridge_act.dart';
import 'bridge_duty.dart';
import 'bridge_panel.dart';
import 'bridge_reach.dart';
import 'bridge_scene.dart';
import 'bridge_studio.dart';
import 'bridge_talk.dart';
import 'core_client.dart';

/// Справжнє ядро: `kg-bridge` у цьому ж процесі читає й пише сокет, який дав runner.
class BridgeCoreClient implements CoreClient {
  BridgeCoreClient._(Stream<rust.FromCore> messages) {
    messages.listen(
      (rust.FromCore message) {
        _setup = _setup || message.setup != null;
        _events.add(coreEvent(message, setup: _setup));
      },
      onError: _events.addError,
      onDone: _events.close,
    );
  }

  /// Завантажує міст і забирає сокет [fd].
  static Future<BridgeCoreClient> connect(int fd) async {
    // Лише за абсолютним шляхом. Типовий завантажувач бере бібліотеку зі змінної середовища або
    // з поточного каталогу раніше, ніж з бандла: туди може писати будь-хто (інваріант 12).
    await RustLib.init(externalLibrary: ExternalLibrary.open(_library()));
    return BridgeCoreClient._(rust.connect(fd: fd));
  }

  static String _library() {
    final Directory bundle = File(Platform.resolvedExecutable).parent;
    return '${bundle.path}/lib/libkg_bridge.so';
  }

  final StreamController<CoreEvent> _events = StreamController<CoreEvent>();

  /// Відмова одна на обидва екрани, а який зараз — каже перше повідомлення.
  bool _setup = false;

  @override
  Stream<CoreEvent> get events => _events.stream;

  @override
  void createVault({
    required String password,
    required int gib,
    required bool bind,
  }) => _sent(rust.create(gib: gib, bind: bind, password: password));

  @override
  void freeChip(int places) => rust.freeChip(places: places);

  @override
  void unlock({required String password}) =>
      _sent(rust.unlock(password: password));

  /// Задовгий пароль до ядра не доходить, тож і відмовити замість нього нікому: екран чекав би
  /// вічно.
  void _sent(bool sent) {
    if (!sent) {
      _events.add(coreEvent(tooLong, setup: _setup));
    }
  }

  @override
  void startOver() => rust.startOver();

  @override
  void loginWithPhone(String phone) =>
      _loginSent(rust.loginPhone(phone: phone), LoginFailure.phone);

  @override
  void loginWithQr() => rust.loginQr();

  @override
  void loginCode(String code) =>
      _loginSent(rust.loginCode(code: code), LoginFailure.code);

  @override
  void loginPassword(String password) =>
      _loginSent(rust.loginPassword(password: password), LoginFailure.password);

  void _loginSent(bool sent, LoginFailure tooLong) {
    if (!sent) {
      _events.add(LoginRefused(tooLong));
    }
  }

  @override
  void loginResend() => rust.loginResend();

  @override
  void loginBack() => rust.loginBack();

  @override
  void logOut() => rust.logOut();

  @override
  TalkClient get talk => const BridgeTalk();

  @override
  DutyClient get duty => const BridgeDuty();

  @override
  ActClient get acts => const BridgeAct();

  @override
  ReachClient get reach => const BridgeReach();

  @override
  PanelClient get panel => const BridgePanel();

  @override
  SceneClient get scene => const BridgeScene();

  @override
  StudioClient get studio => const BridgeStudio();

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) => rust.showChats(place: placeTo(place), first: first, count: count);

  @override
  void openChat(int chat, {int at = 0}) => rust.openChat(chat: chat, at: at);

  @override
  void standAt(
    int chat, {
    required int topic,
    required int id,
    int shift = 0,
  }) => rust.standAt(chat: chat, topic: topic, id: id, shift: shift);

  @override
  void closeChat() => rust.closeChat();

  @override
  void loadHistory(int chat, {required int from, required bool newer}) =>
      rust.loadHistory(chat: chat, from: from, newer: newer);

  @override
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  }) => rust.sendText(
    chat: chat,
    topic: topic,
    reply: replyTo(reply),
    text: text,
    marks: marksTo(marks),
    quiet: quiet,
  );

  @override
  bool editText(
    int chat,
    int id,
    String text, {
    List<Mark> marks = const <Mark>[],
  }) => rust.editText(chat: chat, id: id, text: text, marks: marksTo(marks));

  @override
  void deleteMessage(int chat, int id, {required bool forAll}) =>
      rust.deleteMessage(chat: chat, id: id, forAll: forAll);

  @override
  void retryMessage(int chat, int id) => rust.retryMessage(chat: chat, id: id);

  @override
  void readChat(int chat, int id) => rust.readChat(chat: chat, id: id);

  @override
  void typing(int chat) => rust.typing(chat: chat);

  @override
  void startSecret(int chat) => rust.startSecret(chat: chat);

  @override
  void acceptSecret(int chat) => rust.acceptSecret(chat: chat);

  @override
  void closeSecret(int chat, {required bool forget, required bool forAll}) =>
      rust.closeSecret(chat: chat, forget: forget, forAll: forAll);

  @override
  void setSecretTimer(int chat, int seconds) =>
      rust.setSecretTimer(chat: chat, seconds: seconds);

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) => rust.showPicture(
    chat: chat,
    id: id,
    full: full,
    side: side,
    need: switch (need) {
      PictureNeed.ahead => rust.PictureNeed.ahead,
      PictureNeed.seen => rust.PictureNeed.seen,
      PictureNeed.tapped => rust.PictureNeed.tapped,
    },
  );

  @override
  void showFace(int chat, {required int side, bool tapped = false}) =>
      rust.showFace(chat: chat, side: side, tapped: tapped);

  @override
  void openOnce(int chat, int id) => rust.openOnce(chat: chat, id: id);

  @override
  void closeOnce() => rust.closeOnce();

  @override
  void saveFile(int chat, int id) => rust.saveFile(chat: chat, id: id);

  @override
  void stopFile(int chat, int id) => rust.stopFile(chat: chat, id: id);

  @override
  void pickFiles() => rust.pickFiles(many: true);

  @override
  void unpickFiles() => rust.unpickFiles();

  @override
  bool sendPicked(
    int chat,
    String text, {
    ReplySpot reply = ReplySpot.none,
    List<PickedLook> looks = const <PickedLook>[],
    OnceLimit? once,
    List<Mark> marks = const <Mark>[],
    bool hd = false,
    bool quiet = false,
    int later = 0,
  }) => rust.sendPicked(
    chat: chat,
    reply: replyTo(reply),
    text: text,
    marks: marksTo(marks),
    looks: <rust.PickedLook>[
      for (final PickedLook look in looks) pickedLook(look),
    ],
    how: rust.PickedHow(
      hd: hd,
      quiet: quiet,
      once: switch (once) {
        null => null,
        OnceLimit.view => rust.OnceLimit.view,
        OnceLimit.three => rust.OnceLimit.three,
        OnceLimit.ten => rust.OnceLimit.ten,
        OnceLimit.thirty => rust.OnceLimit.thirty,
      },
      later: later,
    ),
  );

  @override
  void setCache(CacheLimit limit) => rust.setCache(
    limit: switch (limit) {
      CacheLimit.mib256 => rust.CacheLimit.mib256,
      CacheLimit.gib1 => rust.CacheLimit.gib1,
      CacheLimit.gib4 => rust.CacheLimit.gib4,
      CacheLimit.whole => rust.CacheLimit.whole,
    },
  );

  @override
  void clearCache([CacheKind? kind]) => rust.clearCache(
    kind: switch (kind) {
      null => null,
      CacheKind.photos => rust.CacheKind.photos,
      CacheKind.films => rust.CacheKind.films,
      CacheKind.stickers => rust.CacheKind.stickers,
      CacheKind.faces => rust.CacheKind.faces,
      CacheKind.other => rust.CacheKind.other,
    },
  );

  @override
  void askCache() => rust.askCache();

  @override
  int? playSticker(
    int chat,
    int id, {
    required bool clip,
    required int side,
    bool tapped = false,
  }) => rust.playSticker(
    chat: chat,
    id: id,
    clip: clip,
    side: side,
    tapped: tapped,
  );

  @override
  void stopSticker(int chat, int id, {required bool keep}) =>
      rust.stopSticker(chat: chat, id: id, keep: keep);

  @override
  FilmTake? playFilm(
    int chat,
    int id, {
    required int from,
    required bool loud,
    required int side,
    bool tapped = false,
    VoiceSpeed speed = VoiceSpeed.usual,
    int volume = 100,
    int? instead,
  }) => switch (rust.playFilm(
    chat: chat,
    id: id,
    how: rust.FilmHow(
      from: from,
      loud: loud,
      side: side,
      tapped: tapped,
      speed: _speedTo(speed),
      volume: volume,
    ),
    instead: instead,
  )) {
    final rust.FilmTake film => (take: film.take, place: film.place),
    null => null,
  };

  @override
  int? pauseFilm(int take) => rust.pauseFilm(take: take);

  @override
  void stopFilm(int take) => rust.stopFilm(take: take);

  @override
  int? filmAt(int take) => rust.filmAt(take: take);

  @override
  void playVoice(
    int chat,
    int id, {
    required int from,
    required VoiceSpeed speed,
  }) => rust.playVoice(chat: chat, id: id, from: from, speed: _speedTo(speed));

  @override
  void stopVoice() => rust.stopVoice();

  @override
  void recordVoice() => rust.recordVoice();

  @override
  void sendVoice(
    int chat, {
    ReplySpot reply = ReplySpot.none,
    bool once = false,
  }) => rust.sendVoice(chat: chat, reply: replyTo(reply), once: once);

  @override
  void dropVoice() => rust.dropVoice();

  @override
  void dial(int chat, {required bool video}) =>
      rust.dial(chat: chat, video: video);

  @override
  void answerCall({required bool video}) => rust.answerCall(video: video);

  @override
  void hangUp() => rust.hangUp();

  @override
  void setMicrophone({required bool on}) => rust.setMicrophone(on_: on);

  @override
  void setCamera({required bool on}) => rust.setCamera(on_: on);

  @override
  void setCallDirect({required bool on}) => rust.setCallDirect(on_: on);

  @override
  void changePassword({required String current, required String fresh}) =>
      _guardSent(rust.changePassword(current: current, fresh: fresh));

  @override
  void addDuress({
    required String current,
    required String fresh,
    required bool logOut,
    required bool endOthers,
  }) => _guardSent(
    rust.addDuress(
      logOut: logOut,
      endOthers: endOthers,
      current: current,
      fresh: fresh,
    ),
  );

  @override
  void removeDuress({required String current}) =>
      _guardSent(rust.removeDuress(current: current));

  @override
  void createHidden({required String current, required String fresh}) =>
      _guardSent(rust.createHidden(current: current, fresh: fresh));

  @override
  void enterReserve({required String current}) =>
      _guardSent(rust.enterReserve(current: current));

  @override
  void switchAccount(int slot) => rust.switchAccount(slot: slot);

  @override
  void addAccount() => rust.addAccount();

  @override
  void accountArrived() => rust.accountArrived();

  /// Як у [_sent].
  void _guardSent(bool sent) {
    if (!sent) {
      _events.add(const GuardRefused(GuardFailure.tooLong));
    }
  }

  @override
  void setEraseAfter(int times, {String current = ''}) =>
      _guardSent(rust.eraseAfter(times: times, current: current));

  @override
  void leavePassword() => rust.leavePassword();

  @override
  void showDevices() => rust.showDevices();

  @override
  void endDevice(int id) => rust.endDevice(id: id);

  @override
  void endOtherDevices() => rust.endOtherDevices();

  @override
  void confirmDevice(int id) => rust.confirmDevice(id: id);

  @override
  void remindLater() => rust.remindLater();

  @override
  void setProxy(String link) {
    // Задовге: про відмову і про те, що записано, скаже ядро.
    if (!rust.setProxy(link: link)) {
      rust.setProxy(link: '');
    }
  }

  @override
  void useProxy({required bool on}) => rust.useProxy(on_: on);

  @override
  void forgetProxy() => rust.forgetProxy();

  @override
  void setAutoload({required bool on}) => rust.setAutoload(on_: on);

  @override
  void setNotify(NotifyMode mode) => rust.setNotify(
    mode: switch (mode) {
      NotifyMode.off => rust.NotifyMode.off,
      NotifyMode.plain => rust.NotifyMode.plain,
      NotifyMode.names => rust.NotifyMode.names,
    },
  );

  @override
  void showPrivacy() => rust.showPrivacy();

  @override
  void setLastSeen(LastSeen seen) => rust.setLastSeen(
    by: switch (seen) {
      LastSeen.everybody => rust.LastSeenBy.everybody,
      LastSeen.contacts => rust.LastSeenBy.contacts,
      LastSeen.nobody => rust.LastSeenBy.nobody,
    },
  );

  @override
  void hideRead({required bool hide}) => rust.hideRead(hide_: hide);

  @override
  void setTheme(ThemeChoice theme) => rust.setTheme(
    theme: switch (theme) {
      ThemeChoice.system => rust.ThemeChoice.system,
      ThemeChoice.light => rust.ThemeChoice.light,
      ThemeChoice.dark => rust.ThemeChoice.dark,
    },
  );

  @override
  String designPrompt(String wish) => rust.designPrompt(wish: wish);

  @override
  void checkDesign(String answer) => rust.checkDesign(answer: answer);

  @override
  void pickDesign() => rust.pickDesign();

  // Задовгого перевірка не прийняла б.
  @override
  void tryDesign(DesignFile file) => rust.tryDesign(text: file.text);

  @override
  void keepDesign() => rust.keepDesign();

  @override
  void dropDesign() => rust.dropDesign();

  @override
  void resetDesign() => rust.resetDesign();

  @override
  void useContrastDesign() => rust.useContrastDesign();

  @override
  List<int> lockColors(List<int> cells, {bool? dark}) =>
      rust.lockColors(cells: cells, dark: dark);

  @override
  void setLockLook(List<int> record) => rust.setLockLook(record: record);

  @override
  void lock() => rust.lock();

  @override
  void failedAttemptsShown() => rust.seen();

  @override
  void setLockPrefs(LockPrefs prefs) => rust.setLock(
    settings: rust.LockSettingsInfo(
      strict: prefs.strict,
      panicErases: prefs.panicErases,
      onBlur: prefs.onBlur,
      idleMinutes: prefs.idleMinutes,
    ),
  );

  @override
  void userActive() => rust.active();

  @override
  void filming() => rust.filming();

  @override
  void windowBlurred() => rust.blurred();

  @override
  void windowFocused() => rust.focused();

  @override
  void close() => rust.bye();

  @override
  void putNote(String text) => rust.putNote(text: text);
}

/// Відповідь на пароль, який не вліз у повідомлення.
@visibleForTesting
const rust.FromCore tooLong = rust.FromCore(
  refused: rust.RefusedInfo(why: rust.RefusedWhy.tooLong, waitMs: 0),
);

/// Що повідомлення ядра означає для екранів. [setup] — чи це процес екрана створення.
@visibleForTesting
CoreEvent coreEvent(rust.FromCore message, {required bool setup}) {
  if (message.setup case final rust.SetupInfo info) {
    return SetupScreen(
      gibLevels: info.sizes,
      suggestedGib: info.suggested == 0 ? null : info.suggested,
      minPasswordChars: info.minChars,
      headerLeft: info.headerLeft,
    );
  }
  if (message.lock case final rust.LockInfo info) {
    return LockScreen(
      wait: Duration(milliseconds: info.waitMs),
      dead: info.dead,
      notErased: info.notErased,
    );
  }
  if (message.session case final rust.SessionInfo info) {
    return SessionScreen(
      failedAttempts: info.failedBefore,
      eraseAfterLost: info.eraseAfterLost,
      minPasswordChars: info.minChars,
      lock: _lockPrefs(info.lock),
      warnings: _warnings(info.warnings),
    );
  }
  if (message.lockSettings case final rust.LockSettingsInfo info) {
    return LockPrefsChanged(_lockPrefs(info));
  }
  if (message.warnings case final rust.WarningsInfo info) {
    return WarningsChanged(_warnings(info));
  }
  if (message.link case final rust.LinkState link) {
    return LinkChanged(switch (link) {
      rust.LinkState.off => LinkState.off,
      rust.LinkState.connecting => LinkState.connecting,
      rust.LinkState.online => LinkState.online,
    });
  }
  if (message.login case final rust.LoginInfo info) {
    return _loginStep(info);
  }
  if (message.loginRefused case final rust.LoginRefusedInfo info) {
    return LoginRefused(
      _loginFailure(info.why),
      wait: Duration(seconds: info.wait),
    );
  }
  if (message.account case final String name) {
    return AccountChanged(name);
  }
  if (message.chats case final rust.ChatListInfo info) {
    return ChatsChanged(
      ChatList(
        place: placeFrom(info.place),
        first: info.first,
        total: info.total,
        loading: info.loading,
        rows: info.rows.map(_chatRow).toList(growable: false),
      ),
    );
  }
  if (message.chat case final rust.ChatInfo info) {
    return ChatChanged(
      ChatInfo(
        chat: info.chat,
        kind: chatKindFrom(info.kind),
        title: info.title,
        canWrite: info.canWrite,
        protected: info.protected,
        readOut: info.readOut,
        readIn: info.readIn,
        unread: info.unread,
        secret: switch (info.secret) {
          final rust.SecretInfo secret => _secret(secret),
          null => null,
        },
        more: chatMoreFrom(info.more),
      ),
    );
  }
  if (message.history case final rust.HistoryInfo info) {
    return HistoryLoaded(
      History(
        chat: info.chat,
        topic: info.topic,
        part: switch (info.part_) {
          rust.HistoryPart.opened => HistoryPart.opened,
          rust.HistoryPart.older => HistoryPart.older,
          rust.HistoryPart.newer => HistoryPart.newer,
        },
        start: info.start,
        end: info.end,
        at: info.at,
        messages: info.messages.map(messageFrom).toList(growable: false),
      ),
    );
  }
  if (message.messages case final rust.MessagesInfo info) {
    return MessagesChanged(
      info.chat,
      info.messages.map(messageFrom).toList(growable: false),
      topic: info.topic,
    );
  }
  if (message.gone case final rust.GoneInfo info) {
    return MessagesGone(
      info.chat,
      info.ids.map((BigInt id) => id.toInt()).toList(growable: false),
    );
  }
  if (message.chatRefused case final rust.ChatRefusedInfo info) {
    return ChatRefused(
      info.chat,
      refusalFrom(info.why),
      wait: Duration(seconds: info.wait),
      edit: info.edit,
    );
  }
  if (message.talk case final rust.TalkInfo info) {
    if (talkNews(info) case final TalkNews news) {
      return TalkChanged(news);
    }
  }
  if (message.warm case final rust.WarmInfo info) {
    if (_returnEvent(info) case final CoreEvent event) {
      return event;
    }
  }
  if (message.duty case final rust.DutyInfo info) {
    if (dutyNews(info) case final DutyNews news) {
      return DutyChanged(news);
    }
  }
  if (message.act case final rust.ActInfo info) {
    if (actNews(info) case final ActNews news) {
      return ActChanged(news);
    }
  }
  if (message.reach case final rust.ReachInfo info) {
    if (reachNews(info) case final ReachNews news) {
      return ReachChanged(news);
    }
  }
  if (message.panel case final rust.PanelInfo info) {
    if (panelNews(info) case final PanelNews news) {
      return PanelChanged(news);
    }
  }
  if (message.studio case final rust.StudioInfo info) {
    if (studioNews(info) case final StudioNews news) {
      return StudioChanged(news);
    }
  }
  if (message.scene case final rust.SceneInfo info) {
    if (sceneEvent(info) case final CoreEvent event) {
      return event;
    }
  }
  if (message.secretReady case final rust.SecretReadyInfo info) {
    return SecretReady(from: info.with_, chat: info.chat);
  }
  if (message.picture case final rust.PictureInfo info) {
    return _picture(info);
  }
  if (message.face case final rust.FaceInfo info) {
    return _face(info);
  }
  if (message.call case final rust.CallInfo info) {
    return CallChanged(_call(info));
  }
  if (message.callFrame case final rust.CallFrameInfo info) {
    return CallFrameChanged(
      ours: info.ours,
      width: info.width,
      height: info.height,
    );
  }
  if (message.coveredCall case final rust.CoveredCall call) {
    return CallCoveredChanged(switch (call) {
      rust.CoveredCall.nothing => CoveredCall.nothing,
      rust.CoveredCall.incoming => CoveredCall.incoming,
      rust.CoveredCall.going => CoveredCall.going,
    });
  }
  if (message.theme case final rust.ThemeChoice theme) {
    return ThemeChanged(switch (theme) {
      rust.ThemeChoice.system => ThemeChoice.system,
      rust.ThemeChoice.light => ThemeChoice.light,
      rust.ThemeChoice.dark => ThemeChoice.dark,
    });
  }
  if (message.systemDark case final bool dark) {
    return SystemThemeChanged(dark: dark);
  }
  if (message.lockLook case final rust.LockLook look) {
    return LockLookChanged(look.record, look.cells);
  }
  if (message.design case final rust.DesignShown shown) {
    return DesignChanged(
      switch (shown.state) {
        rust.DesignState.kept => DesignState.kept,
        rust.DesignState.trial => DesignState.trial,
        rust.DesignState.paused => DesignState.paused,
      },
      _design(shown.design),
      left: Duration(milliseconds: shown.leftMs),
    );
  }
  if (message.designChecked case final rust.DesignInfo info) {
    return DesignChecked(_design(info));
  }
  if (message.designNotPicked case final rust.FileTroubleWhy why) {
    return DesignNotPicked(_trouble(why));
  }
  if (message.callDirect case final bool direct) {
    return CallDirectChanged(direct: direct);
  }
  if (message.once case final rust.OnceInfo info) {
    return info.open
        ? OnceOpened(
            info.chat,
            info.id,
            width: info.width,
            height: info.height,
            kind: mediaKindFrom(info.kind),
            length: Duration(seconds: info.length),
            left: switch (info.seconds) {
              final int seconds => Duration(seconds: seconds),
              null => null,
            },
          )
        : OnceClosed(info.chat, info.id, _maybeTrouble(info.trouble));
  }
  if (message.moving case final rust.MovingInfo info) {
    return FileMoving(info.chat, info.id, done: info.done, total: info.total);
  }
  if (message.moved case final rust.MovedInfo info) {
    return FileMoved(info.chat, info.id, _maybeTrouble(info.trouble));
  }
  if (message.picked case final rust.PickedInfo info) {
    return FilePicked(
      name: info.name,
      size: info.size,
      picture: info.picture,
      length: info.length,
      raw: info.raw,
      place: info.place,
      count: info.count,
    );
  }
  if (message.sticker case final rust.StickerInfo info) {
    return info.width == 0
        ? StickerStill(info.chat, info.id, playTroubleFrom(info.trouble))
        : StickerMoving(
            info.chat,
            info.id,
            width: info.width,
            height: info.height,
          );
  }
  if (message.film case final rust.FilmInfo info) {
    return switch (info.stage) {
      rust.FilmStage.shown => FilmShown(
        info.take,
        width: info.width,
        height: info.height,
        length: info.length,
        loud: info.loud,
      ),
      rust.FilmStage.muted => FilmMuted(info.take),
      rust.FilmStage.stalled => FilmStalled(info.take, info.at),
      rust.FilmStage.stopped => FilmStopped(info.take),
      rust.FilmStage.over => FilmOver(
        info.take,
        info.trouble == null ? null : playTroubleFrom(info.trouble),
      ),
    };
  }
  if (message.voice case final rust.VoicePlay info) {
    return switch (info.speed) {
      final rust.VoiceSpeed speed => VoicePlaying(
        info.chat,
        info.id,
        info.at,
        switch (speed) {
          rust.VoiceSpeed.usual => VoiceSpeed.usual,
          rust.VoiceSpeed.fast => VoiceSpeed.fast,
          rust.VoiceSpeed.double => VoiceSpeed.twice,
        },
      ),
      null => VoiceSilent(
        info.chat,
        info.id,
        info.at,
        info.trouble == null ? null : playTroubleFrom(info.trouble),
      ),
    };
  }
  if (message.record case final rust.RecordInfo info) {
    return RecordChanged(
      on: info.on_,
      listening: info.listening,
      at: info.at,
      level: info.level,
      trouble: info.trouble == null ? null : playTroubleFrom(info.trouble),
    );
  }
  if (message.cache case final rust.CacheInfo info) {
    return CacheChanged(
      used: <CacheKind, int>{
        for (final rust.CacheShare share in info.used)
          switch (share.kind) {
            rust.CacheKind.photos => CacheKind.photos,
            rust.CacheKind.films => CacheKind.films,
            rust.CacheKind.stickers => CacheKind.stickers,
            rust.CacheKind.faces => CacheKind.faces,
            rust.CacheKind.other => CacheKind.other,
          }: share.used,
      },
      isFull: info.full,
      limit: switch (info.limit) {
        rust.CacheLimit.mib256 => CacheLimit.mib256,
        rust.CacheLimit.gib1 => CacheLimit.gib1,
        rust.CacheLimit.gib4 => CacheLimit.gib4,
        rust.CacheLimit.whole => CacheLimit.whole,
      },
    );
  }
  if (message.notPicked case final rust.FileTroubleWhy why) {
    return FileNotPicked(_trouble(why));
  }
  if (_guardEvent(message) case final GuardEvent event) {
    return event;
  }
  if (_accountsEvent(message) case final AccountsEvent event) {
    return event;
  }
  if (_systemEvent(message) case final CoreEvent event) {
    return event;
  }
  if (message.progress case final rust.ProgressInfo info) {
    return SetupProgress(info.total == 0 ? 0 : info.done / info.total);
  }
  if (message.refused case final rust.RefusedInfo info) {
    return setup
        ? SetupFailed(_setupFailure(info.why))
        : UnlockFailed(
            _unlockFailure(info.why),
            wait: Duration(milliseconds: info.waitMs),
          );
  }
  return NoteChanged(message.note ?? '');
}

LockPrefs _lockPrefs(rust.LockSettingsInfo info) => LockPrefs(
  strict: info.strict,
  panicErases: info.panicErases,
  onBlur: info.onBlur,
  idleMinutes: info.idleMinutes,
);

Set<SecurityWarning> _warnings(rust.WarningsInfo info) => <SecurityWarning>{
  if (info.replaceable) SecurityWarning.replaceable,
  if (info.weakerMemory) SecurityWarning.weakerMemory,
  if (info.sharedParent) SecurityWarning.sharedParent,
  if (info.weakerSandbox) SecurityWarning.weakerSandbox,
  if (info.lockUnseen) SecurityWarning.lockUnseen,
  if (info.sleepUnheld) SecurityWarning.sleepUnheld,
  if (info.keepsOld) SecurityWarning.keepsOld,
  if (info.softErase) SecurityWarning.softErase,
  if (info.secretsLost) SecurityWarning.secretsLost,
};

ChatRow _chatRow(rust.ChatRowInfo info) => ChatRow(
  chat: info.chat,
  kind: chatKindFrom(info.kind),
  title: info.title,
  author: info.author,
  out: info.out,
  read: info.read,
  delivery: deliveryFrom(info.delivery),
  content: contentFrom(info.content),
  text: info.text,
  date: info.date,
  unread: info.unread,
  marked: info.marked,
  pinned: info.pinned,
  archived: info.archived,
  more: rowMoreFrom(info.more),
);

Message messageFrom(rust.MessageInfo info) => Message(
  id: info.id,
  was: info.was,
  date: info.date,
  edited: info.edited,
  out: info.out,
  delivery: deliveryFrom(info.delivery),
  author: info.author,
  authorId: info.authorId,
  authorPhoto: info.authorPhoto,
  content: contentFrom(info.content),
  text: info.text,
  detail: info.detail,
  reply: switch (info.reply) {
    final rust.ReplyInfo reply => Reply(
      id: reply.id,
      author: reply.author,
      content: switch (reply.content) {
        final rust.ContentKind kind => contentFrom(kind),
        null => null,
      },
      text: reply.text,
    ),
    null => null,
  },
  canEdit: info.canEdit,
  canRevoke: info.canRevoke,
  canDelete: info.canDelete,
  protected: info.protected,
  media: switch (info.media) {
    final rust.MediaInfo media => _media(media),
    null => null,
  },
  once: _once(info.once),
  album: info.album,
  more: messageMoreFrom(info.more),
);

DesignFile _design(rust.DesignInfo info) => DesignFile(
  kind: switch (info.kind) {
    rust.DesignKind.standard => DesignKind.standard,
    rust.DesignKind.contrast => DesignKind.contrast,
    rust.DesignKind.own => DesignKind.own,
  },
  name: info.name,
  text: info.text,
  cells: info.cells,
  pictures: <Pixels>[
    for (final rust.DesignPicture picture in info.pictures)
      Pixels(
        width: picture.width,
        height: picture.height,
        rgba: picture.pixels,
      ),
  ],
  problems: <DesignProblem>[
    for (final rust.DesignProblem problem in info.problems)
      DesignProblem(
        pointer: problem.pointer,
        line: problem.line,
        expected: problem.expected,
        got: problem.got,
      ),
  ],
  retry: info.retry,
);

Media _media(rust.MediaInfo info) => Media(
  width: info.width,
  height: info.height,
  size: info.size,
  song: info.song,
  picture: info.picture,
  save: info.save,
  spoiler: info.spoiler,
  tiny: pixelsFrom(info.tinyWidth, info.tinyHeight, info.tiny),
  kind: mediaKindFrom(info.kind),
  voice: switch (info.voice) {
    final rust.VoiceInfo voice => Voice(
      seconds: voice.seconds,
      wave: voice.wave,
      unheard: voice.unheard,
    ),
    null => null,
  },
  film: switch (info.film) {
    final rust.FilmPreview film => FilmPreview(
      seconds: film.seconds,
      unseen: film.unseen,
    ),
    null => null,
  },
);

MediaKind mediaKindFrom(rust.MediaKind kind) => switch (kind) {
  rust.MediaKind.file => MediaKind.file,
  rust.MediaKind.picture => MediaKind.picture,
  rust.MediaKind.sticker => MediaKind.sticker,
  rust.MediaKind.vector => MediaKind.vector,
  rust.MediaKind.clip => MediaKind.clip,
  rust.MediaKind.voice => MediaKind.voice,
  rust.MediaKind.video => MediaKind.video,
  rust.MediaKind.round => MediaKind.round,
  rust.MediaKind.gif => MediaKind.gif,
  rust.MediaKind.music => MediaKind.music,
};

rust.VoiceSpeed _speedTo(VoiceSpeed speed) => switch (speed) {
  VoiceSpeed.usual => rust.VoiceSpeed.usual,
  VoiceSpeed.fast => rust.VoiceSpeed.fast,
  VoiceSpeed.twice => rust.VoiceSpeed.double,
};

/// Без причини ядро теж не каже «не вийшло», але назвати її людині треба.
PlayTrouble playTroubleFrom(rust.PlayTroubleWhy? why) => switch (why) {
  rust.PlayTroubleWhy.noDecoder => PlayTrouble.noDecoder,
  rust.PlayTroubleWhy.noDevice => PlayTrouble.noDevice,
  rust.PlayTroubleWhy.noCamera => PlayTrouble.noCamera,
  rust.PlayTroubleWhy.tooShort => PlayTrouble.tooShort,
  rust.PlayTroubleWhy.gone => PlayTrouble.gone,
  rust.PlayTroubleWhy.unreadable => PlayTrouble.unreadable,
  rust.PlayTroubleWhy.noSpace => PlayTrouble.noSpace,
  rust.PlayTroubleWhy.tooLarge => PlayTrouble.tooLarge,
  rust.PlayTroubleWhy.off => PlayTrouble.off,
  rust.PlayTroubleWhy.failed || null => PlayTrouble.other,
};

/// `null` — картинки немає.
Pixels? pixelsFrom(int width, int height, Uint8List rgba) =>
    width == 0 || height == 0
    ? null
    : Pixels(width: width, height: height, rgba: rgba);

ReturnEvent? _returnEvent(rust.WarmInfo info) {
  if (info.resume case final rust.RoomInfo room) {
    return ChatResumed(room.chat, room.topic);
  }
  if (info.stood case final rust.SpotInfo spot) {
    return ChatStood(spot.chat, spot.topic, id: spot.id, shift: spot.shift);
  }
  if (info.forget case final rust.RoomInfo room) {
    return ChatForgotten(room.chat, room.topic);
  }
  return null;
}

CoreEvent _picture(rust.PictureInfo info) {
  final Pixels? pixels = pixelsFrom(info.width, info.height, info.rgba);
  return switch (info.of) {
    rust.PictureKind.picked => PickedPicture(pixels, place: info.id),
    rust.PictureKind.origin => OriginShown(info.id, pixels),
    rust.PictureKind.message when pixels != null => PictureArrived(
      info.chat,
      info.id,
      pixels,
      full: info.full,
    ),
    rust.PictureKind.message => PictureFailed(
      info.chat,
      info.id,
      _maybeTrouble(info.trouble) ?? FileTrouble.other,
    ),
  };
}

CoreEvent _face(rust.FaceInfo info) =>
    switch (pixelsFrom(info.width, info.height, info.rgba)) {
      final Pixels pixels => FaceArrived(info.chat, info.photo, pixels),
      null => FaceFailed(
        info.chat,
        _maybeTrouble(info.trouble) ?? FileTrouble.other,
      ),
    };

FileTrouble? _maybeTrouble(rust.FileTroubleWhy? why) =>
    why == null ? null : _trouble(why);

FileTrouble _trouble(rust.FileTroubleWhy why) => switch (why) {
  rust.FileTroubleWhy.cancelled => FileTrouble.cancelled,
  rust.FileTroubleWhy.gone => FileTrouble.gone,
  rust.FileTroubleWhy.forbidden => FileTrouble.forbidden,
  rust.FileTroubleWhy.noSpace => FileTrouble.noSpace,
  rust.FileTroubleWhy.tooLarge => FileTrouble.tooLarge,
  rust.FileTroubleWhy.empty => FileTrouble.empty,
  rust.FileTroubleWhy.unreadable => FileTrouble.unreadable,
  rust.FileTroubleWhy.changed => FileTrouble.changed,
  rust.FileTroubleWhy.busy => FileTrouble.busy,
  rust.FileTroubleWhy.tooMany => FileTrouble.tooMany,
  rust.FileTroubleWhy.noDialog => FileTrouble.noDialog,
  rust.FileTroubleWhy.off => FileTrouble.off,
  rust.FileTroubleWhy.failed => FileTrouble.other,
};

ChatRefusal refusalFrom(rust.ChatRefusedWhy why) => switch (why) {
  rust.ChatRefusedWhy.offline => ChatRefusal.offline,
  rust.ChatRefusedWhy.forbidden => ChatRefusal.forbidden,
  rust.ChatRefusedWhy.tooLong => ChatRefusal.tooLong,
  rust.ChatRefusedWhy.gone => ChatRefusal.gone,
  rust.ChatRefusedWhy.tooMany => ChatRefusal.tooMany,
  rust.ChatRefusedWhy.attach => ChatRefusal.attach,
  rust.ChatRefusedWhy.requested => ChatRefusal.requested,
  rust.ChatRefusedWhy.failed => ChatRefusal.other,
};

ChatKind chatKindFrom(rust.ChatKind kind) => switch (kind) {
  rust.ChatKind.person => ChatKind.person,
  rust.ChatKind.bot => ChatKind.bot,
  rust.ChatKind.saved => ChatKind.saved,
  rust.ChatKind.group => ChatKind.group,
  rust.ChatKind.channel => ChatKind.channel,
  rust.ChatKind.secret => ChatKind.secret,
};

SecretInfo _secret(rust.SecretInfo info) => SecretInfo(
  stage: switch (info.stage) {
    rust.SecretStage.waiting => SecretStage.waiting,
    rust.SecretStage.invited => SecretStage.invited,
    rust.SecretStage.joining => SecretStage.joining,
    rust.SecretStage.open => SecretStage.open,
    rust.SecretStage.closed => SecretStage.closed,
  },
  timer: info.timer,
  keyPrint: info.keyPrint,
);

Delivery deliveryFrom(rust.DeliveryState state) => switch (state) {
  rust.DeliveryState.sent => Delivery.sent,
  rust.DeliveryState.pending => Delivery.pending,
  rust.DeliveryState.failed => Delivery.failed,
};

OnceStage _once(rust.OnceStage stage) => switch (stage) {
  rust.OnceStage.no => OnceStage.no,
  rust.OnceStage.fresh => OnceStage.fresh,
  rust.OnceStage.viewed => OnceStage.viewed,
  rust.OnceStage.foreign => OnceStage.foreign,
  rust.OnceStage.waiting => OnceStage.waiting,
  rust.OnceStage.seen => OnceStage.seen,
};

Content contentFrom(rust.ContentKind kind) => switch (kind) {
  rust.ContentKind.text => Content.text,
  rust.ContentKind.photo => Content.photo,
  rust.ContentKind.video => Content.video,
  rust.ContentKind.videoNote => Content.videoNote,
  rust.ContentKind.voice => Content.voice,
  rust.ContentKind.audio => Content.audio,
  rust.ContentKind.animation => Content.animation,
  rust.ContentKind.sticker => Content.sticker,
  rust.ContentKind.file => Content.file,
  rust.ContentKind.contact => Content.contact,
  rust.ContentKind.location => Content.location,
  rust.ContentKind.poll => Content.poll,
  rust.ContentKind.story => Content.story,
  rust.ContentKind.oneTime => Content.oneTime,
  rust.ContentKind.unsupported => Content.unsupported,
  rust.ContentKind.joined => Content.joined,
  rust.ContentKind.left => Content.left,
  rust.ContentKind.created => Content.created,
  rust.ContentKind.renamed => Content.renamed,
  rust.ContentKind.photoChanged => Content.photoChanged,
  rust.ContentKind.pinned => Content.pinned,
  rust.ContentKind.call => Content.call,
  rust.ContentKind.timerChanged => Content.timerChanged,
  rust.ContentKind.service => Content.service,
  rust.ContentKind.secretInvite => Content.secretInvite,
  rust.ContentKind.screenshot => Content.screenshot,
  rust.ContentKind.guarded => Content.guarded,
  rust.ContentKind.guardAsked => Content.guardAsked,
  rust.ContentKind.cleared => Content.cleared,
};

LoginStep _loginStep(rust.LoginInfo info) => switch (info.step) {
  rust.LoginStepKind.phone => const LoginPhone(),
  rust.LoginStepKind.qr => LoginQr(side: info.qrSide, modules: info.qrModules),
  rust.LoginStepKind.code => LoginCode(
    via: switch (info.via) {
      rust.CodeVia.app => CodeVia.app,
      rust.CodeVia.sms => CodeVia.sms,
      rust.CodeVia.call => CodeVia.call,
      rust.CodeVia.missedCall => CodeVia.missedCall,
      rust.CodeVia.email => CodeVia.email,
      rust.CodeVia.fragment => CodeVia.fragment,
      rust.CodeVia.words => CodeVia.words,
    },
    digits: info.digits,
    resendAfter: switch (info.resendAfter) {
      final int seconds => Duration(seconds: seconds),
      null => null,
    },
    hint: info.hint,
  ),
  rust.LoginStepKind.password => LoginPassword(hint: info.hint),
};

LoginFailure _loginFailure(rust.LoginRefusedWhy why) => switch (why) {
  rust.LoginRefusedWhy.phone => LoginFailure.phone,
  rust.LoginRefusedWhy.banned => LoginFailure.banned,
  rust.LoginRefusedWhy.code => LoginFailure.code,
  rust.LoginRefusedWhy.codeExpired => LoginFailure.codeExpired,
  rust.LoginRefusedWhy.password => LoginFailure.password,
  rust.LoginRefusedWhy.tooMany => LoginFailure.tooMany,
  rust.LoginRefusedWhy.noAccount => LoginFailure.noAccount,
  rust.LoginRefusedWhy.officialOnly => LoginFailure.officialOnly,
  rust.LoginRefusedWhy.offline => LoginFailure.offline,
  rust.LoginRefusedWhy.signedOut => LoginFailure.signedOut,
  rust.LoginRefusedWhy.noApiId => LoginFailure.noApiId,
  rust.LoginRefusedWhy.failed => LoginFailure.other,
};

SetupFailure _setupFailure(rust.RefusedWhy why) => switch (why) {
  rust.RefusedWhy.tooShort => SetupFailure.passwordTooShort,
  rust.RefusedWhy.tooLong => SetupFailure.passwordTooLong,
  rust.RefusedWhy.forbidden => SetupFailure.passwordForbidden,
  rust.RefusedWhy.noSpace => SetupFailure.noSpace,
  rust.RefusedWhy.chip => SetupFailure.chip,
  rust.RefusedWhy.chipFull => SetupFailure.chipFull,
  rust.RefusedWhy.wrongPassword ||
  rust.RefusedWhy.tooEarly ||
  rust.RefusedWhy.damaged ||
  rust.RefusedWhy.newer ||
  rust.RefusedWhy.rolledBack ||
  rust.RefusedWhy.chipGone ||
  rust.RefusedWhy.failed => SetupFailure.other,
};

UnlockFailure _unlockFailure(rust.RefusedWhy why) => switch (why) {
  rust.RefusedWhy.wrongPassword => UnlockFailure.wrongPassword,
  // Такого пароля не прийняло б і створення, тож він просто хибний.
  rust.RefusedWhy.tooShort ||
  rust.RefusedWhy.tooLong ||
  rust.RefusedWhy.forbidden => UnlockFailure.wrongPassword,
  rust.RefusedWhy.tooEarly => UnlockFailure.tooEarly,
  rust.RefusedWhy.damaged => UnlockFailure.damaged,
  rust.RefusedWhy.newer => UnlockFailure.newer,
  rust.RefusedWhy.chip => UnlockFailure.chip,
  rust.RefusedWhy.chipGone => UnlockFailure.chipGone,
  rust.RefusedWhy.rolledBack ||
  rust.RefusedWhy.noSpace ||
  rust.RefusedWhy.chipFull ||
  rust.RefusedWhy.failed => UnlockFailure.other,
};

Call _call(rust.CallInfo info) => Call(
  chat: info.chat,
  name: info.name,
  outgoing: info.outgoing,
  video: info.video,
  stage: switch (info.stage) {
    rust.CallStageKind.dialing => CallStage.dialing,
    rust.CallStageKind.ringing => CallStage.ringing,
    rust.CallStageKind.incoming => CallStage.incoming,
    rust.CallStageKind.connecting => CallStage.connecting,
    rust.CallStageKind.talking => CallStage.talking,
    rust.CallStageKind.reconnecting => CallStage.reconnecting,
    rust.CallStageKind.ended => CallStage.ended,
  },
  end: switch (info.end) {
    null => null,
    rust.CallEndWhy.hungUp => CallEnd.hungUp,
    rust.CallEndWhy.busy => CallEnd.busy,
    rust.CallEndWhy.missed => CallEnd.missed,
    rust.CallEndWhy.elsewhere => CallEnd.elsewhere,
    rust.CallEndWhy.forbidden => CallEnd.forbidden,
    rust.CallEndWhy.version => CallEnd.version,
    rust.CallEndWhy.unsafe => CallEnd.unsafe,
    rust.CallEndWhy.lost => CallEnd.lost,
    rust.CallEndWhy.failed => CallEnd.other,
  },
  talked: Duration(seconds: info.seconds),
  emoji: info.emoji,
  direct: info.direct,
  microphone: _gear(info.microphone),
  camera: _gear(info.camera),
  speaker: info.speaker,
  theirMicrophone: info.theirMicrophone,
  theirCamera: info.theirCamera,
);

Gear _gear(rust.GearState gear) => switch (gear) {
  rust.GearState.off => Gear.off,
  rust.GearState.on_ => Gear.on,
  rust.GearState.broken => Gear.broken,
};

/// Повідомлення про акаунти; `null` — це не воно.
AccountsEvent? _accountsEvent(rust.FromCore message) {
  if (message.accounts case final rust.AccountsInfo info) {
    return AccountsChanged(
      <AccountRow>[
        for (final rust.AccountInfo row in info.rows)
          AccountRow(
            slot: row.slot,
            name: row.name,
            unread: row.unread,
            alert: row.alert,
          ),
      ],
      shown: info.shown,
      entering: switch (info.entering) {
        rust.EnteringWhere.nobody => Entering.nobody,
        rust.EnteringWhere.own => Entering.own,
        rust.EnteringWhere.reserve => Entering.reserve,
      },
      full: info.full,
    );
  }
  if (message.switched != null) {
    return const AccountSwitched();
  }
  if (message.accountNotice case final rust.AccountNoticeInfo info) {
    return AccountNotice(switch (info.what) {
      rust.AccountNoticeWhat.full => AccountTrouble.full,
      rust.AccountNoticeWhat.same => AccountTrouble.same,
      rust.AccountNoticeWhat.lost => AccountTrouble.lost,
    }, name: info.name);
  }
  return null;
}

/// Повідомлення екрана безпеки; `null` — це не воно.
GuardEvent? _guardEvent(rust.FromCore message) {
  if (message.guardDone case final rust.GuardDoneInfo info) {
    return GuardSucceeded(switch (info.what) {
      rust.GuardDoneWhat.passwordChanged => GuardDeed.passwordChanged,
      rust.GuardDoneWhat.duressAdded => GuardDeed.duressAdded,
      rust.GuardDoneWhat.duressRemoved => GuardDeed.duressRemoved,
      rust.GuardDoneWhat.hiddenCreated => GuardDeed.hiddenCreated,
      rust.GuardDoneWhat.reserveReady => GuardDeed.reserveReady,
      rust.GuardDoneWhat.limitChanged => GuardDeed.limitChanged,
    }, oldLeft: info.oldLeft);
  }
  if (message.guardRefused case final rust.GuardRefusedInfo info) {
    return GuardRefused(
      _guardFailure(info.why),
      wait: Duration(milliseconds: info.waitMs),
    );
  }
  if (message.reserve case final rust.ReserveInfo info) {
    return ReserveChanged(info.name);
  }
  if (message.erasesAfter case final int times) {
    return EraseAfterChanged(times);
  }
  if (message.devices case final List<rust.DeviceInfo> devices) {
    return DevicesChanged(devices.map(_device).toList(growable: false));
  }
  if (message.deviceRefused case final rust.DeviceRefusedInfo info) {
    return DevicesRefused(switch (info.why) {
      rust.DeviceRefusedWhy.offline => DeviceFailure.offline,
      rust.DeviceRefusedWhy.tooMany => DeviceFailure.tooMany,
      rust.DeviceRefusedWhy.tooFresh => DeviceFailure.tooFresh,
      rust.DeviceRefusedWhy.failed => DeviceFailure.other,
    }, wait: Duration(seconds: info.wait));
  }
  if (message.twoFactor case final rust.TwoFactorInfo info) {
    return TwoFactorChanged(missing: info.missing, remind: info.remind);
  }
  return null;
}

/// Повідомлення про проксі чи сповіщення; `null` — це не воно.
CoreEvent? _systemEvent(rust.FromCore message) {
  if (message.proxy case final rust.ProxyNews news) {
    final rust.ProxyInfo? saved = news.saved;
    return ProxyChanged(
      saved == null
          ? null
          : ProxyServer(host: saved.host, port: saved.port, on: saved.on_),
      failure: switch (news.refused) {
        null => null,
        rust.ProxyRefusedWhy.link => ProxyFailure.link,
        rust.ProxyRefusedWhy.failed => ProxyFailure.other,
      },
    );
  }
  if (message.chip case final rust.ChipInfo info) {
    return ChipChanged(
      minPasswordChars: info.minChars == 0 ? null : info.minChars,
      places: info.places,
    );
  }
  if (message.autoload case final bool on) {
    return AutoloadChanged(on: on);
  }
  if (message.notify case final rust.NotifyMode mode) {
    return NotifyChanged(switch (mode) {
      rust.NotifyMode.off => NotifyMode.off,
      rust.NotifyMode.plain => NotifyMode.plain,
      rust.NotifyMode.names => NotifyMode.names,
    });
  }
  if (message.open case final int chat) {
    return NoteOpened(chat);
  }
  if (message.privacy case final rust.PrivacyNews news) {
    final rust.PrivacyInfo? now = news.now;
    return PrivacyChanged(
      now == null
          ? null
          : AccountPrivacy(
              lastSeen: switch (now.lastSeen) {
                rust.LastSeenBy.everybody => LastSeen.everybody,
                rust.LastSeenBy.contacts => LastSeen.contacts,
                rust.LastSeenBy.nobody => LastSeen.nobody,
              },
              hasExceptions: now.exceptions,
              hidesRead: now.hidesRead,
            ),
      failure: switch (news.refused) {
        null => null,
        rust.PrivacyRefusedWhy.offline => PrivacyFailure.offline,
        rust.PrivacyRefusedWhy.tooMany => PrivacyFailure.tooMany,
        rust.PrivacyRefusedWhy.failed => PrivacyFailure.other,
      },
    );
  }
  return null;
}

GuardFailure _guardFailure(rust.GuardRefusedWhy why) => switch (why) {
  rust.GuardRefusedWhy.wrongPassword => GuardFailure.wrongPassword,
  rust.GuardRefusedWhy.tooEarly => GuardFailure.tooEarly,
  rust.GuardRefusedWhy.tooShort => GuardFailure.tooShort,
  rust.GuardRefusedWhy.tooLong => GuardFailure.tooLong,
  rust.GuardRefusedWhy.forbidden => GuardFailure.forbidden,
  rust.GuardRefusedWhy.inUse => GuardFailure.inUse,
  rust.GuardRefusedWhy.unavailable => GuardFailure.unavailable,
  rust.GuardRefusedWhy.duressFirst => GuardFailure.duressFirst,
  rust.GuardRefusedWhy.noSpace => GuardFailure.noSpace,
  rust.GuardRefusedWhy.closed => GuardFailure.closed,
  rust.GuardRefusedWhy.failed => GuardFailure.other,
};

Device _device(rust.DeviceInfo info) => Device(
  id: info.id,
  current: info.current,
  unconfirmed: info.unconfirmed,
  half: info.half,
  name: info.name,
  app: info.app,
  system: info.system,
  place: info.place,
  address: info.address,
  seen: info.seen,
);
