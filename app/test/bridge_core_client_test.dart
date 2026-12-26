import 'dart:typed_data';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    as frb;
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/bridge_core_client.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/rust/api.dart'
    hide
        CacheKind,
        CacheLimit,
        ChatInfo,
        ChatKind,
        CodeVia,
        HistoryPart,
        LinkState,
        MediaKind,
        OnceStage,
        SecretInfo,
        SecretStage,
        VoiceSpeed;
import 'package:kilogram/src/rust/api.dart' as rust;
import 'package:kilogram/src/rust/api/act.dart' as act;
import 'package:kilogram/src/rust/api/duty.dart' as duty;
import 'package:kilogram/src/rust/api/studio.dart' as rust;
import 'package:kilogram/src/rust/api/talk.dart' as talk;
import 'package:kilogram/src/rust/api/warm.dart';

CoreEvent _refused(RefusedWhy why, {required bool setup}) => coreEvent(
  FromCore(refused: RefusedInfo(why: why, waitMs: 1500)),
  setup: setup,
);

const talk.ChatMore _more = talk.ChatMore(
  forum: false,
  flat: false,
  canPin: false,
  muted: false,
  canJoin: false,
  canLeave: false,
  trust: duty.TrustKind.none,
  photo: 0,
  mentions: 0,
  reactions: 0,
  lives: 0,
  acts: act.ChatActs(
    clear: true,
    clearBoth: false,
    delete: true,
    deleteBoth: false,
    leave: false,
    destroy: true,
    lives: false,
    mute: true,
    report: false,
    link: true,
    mark: false,
  ),
);

const WarningsInfo _noWarnings = WarningsInfo(
  replaceable: false,
  weakerMemory: false,
  sharedParent: false,
  weakerSandbox: false,
  lockUnseen: false,
  sleepUnheld: false,
  keepsOld: false,
  softErase: false,
  secretsLost: false,
);

Set<SecurityWarning> _warnings(WarningsInfo info) => (coreEvent(
  FromCore(warnings: info),
  setup: false,
) as WarningsChanged).warnings;

/// Сусідні поля тут різні: переставлені місцями впали б.
void _isActs(ChatActs acts) => expect(
  (
    acts.clear,
    acts.clearBoth,
    acts.delete,
    acts.deleteBoth,
    acts.leave,
    acts.destroy,
    acts.lives,
    acts.mute,
    acts.report,
    acts.link,
    acts.mark,
  ),
  (true, false, true, false, false, true, false, true, false, true, false),
);

void main() {
  test('each warning keeps its meaning', () {
    expect(_warnings(_noWarnings), isEmpty);
    for (final SecurityWarning warning in SecurityWarning.values) {
      final WarningsInfo only = WarningsInfo(
        replaceable: warning == SecurityWarning.replaceable,
        weakerMemory: warning == SecurityWarning.weakerMemory,
        sharedParent: warning == SecurityWarning.sharedParent,
        weakerSandbox: warning == SecurityWarning.weakerSandbox,
        lockUnseen: warning == SecurityWarning.lockUnseen,
        sleepUnheld: warning == SecurityWarning.sleepUnheld,
        keepsOld: warning == SecurityWarning.keepsOld,
        softErase: warning == SecurityWarning.softErase,
        secretsLost: warning == SecurityWarning.secretsLost,
      );
      expect(_warnings(only), <SecurityWarning>{warning});
    }
  });

  test('each message becomes its own event', () {
    final SetupScreen setup = coreEvent(
      FromCore(
        setup: SetupInfo(
          sizes: Uint32List.fromList(<int>[2, 4]),
          suggested: 0,
          minChars: 8,
          headerLeft: true,
        ),
      ),
      setup: true,
    ) as SetupScreen;
    expect(setup.gibLevels, <int>[2, 4]);
    expect(setup.suggestedGib, isNull);
    expect(setup.minPasswordChars, 8);
    expect(setup.headerLeft, isTrue);

    for (final (int min, int? chars) in <(int, int?)>[(0, null), (8, 8)]) {
      final ChipChanged chip = coreEvent(
        FromCore(chip: ChipInfo(minChars: min, places: 2)),
        setup: true,
      ) as ChipChanged;
      expect((chip.minPasswordChars, chip.places), (chars, 2));
    }

    final LockScreen lock = coreEvent(
      const FromCore(
        lock: LockInfo(waitMs: 30000, dead: true, notErased: false),
      ),
      setup: false,
    ) as LockScreen;
    expect(lock.wait, const Duration(seconds: 30));
    expect((lock.dead, lock.notErased), (true, false));

    final SessionScreen session = coreEvent(
      const FromCore(
        session: SessionInfo(
          failedBefore: 3,
          eraseAfterLost: true,
          minChars: 12,
          lock: LockSettingsInfo(
            strict: true,
            panicErases: false,
            onBlur: true,
            idleMinutes: 15,
          ),
          warnings: _noWarnings,
        ),
      ),
      setup: false,
    ) as SessionScreen;
    expect(session.failedAttempts, 3);
    expect(session.eraseAfterLost, isTrue);
    expect(
      (session.lock.strict, session.lock.panicErases, session.lock.onBlur),
      (true, false, true),
    );
    expect(session.lock.idleMinutes, 15);
    expect(session.warnings, isEmpty);

    final LockPrefsChanged changed = coreEvent(
      const FromCore(
        lockSettings: LockSettingsInfo(
          strict: false,
          panicErases: true,
          onBlur: false,
          idleMinutes: 1,
        ),
      ),
      setup: false,
    ) as LockPrefsChanged;
    expect(
      (changed.prefs.strict, changed.prefs.panicErases, changed.prefs.onBlur),
      (false, true, false),
    );
    expect(changed.prefs.idleMinutes, 1);

    final SetupProgress progress = coreEvent(
      const FromCore(progress: ProgressInfo(done: 1, total: 4)),
      setup: true,
    ) as SetupProgress;
    expect(progress.fraction, 0.25);
  });

  test('each login step keeps its fields', () {
    LoginStep step(
      LoginStepKind kind, {
      rust.CodeVia via = rust.CodeVia.app,
      int? resendAfter,
    }) => coreEvent(
      FromCore(
        login: LoginInfo(
          step: kind,
          qrSide: 21,
          qrModules: Uint8List.fromList(<int>[0x80]),
          via: via,
          digits: 5,
          resendAfter: resendAfter,
          hint: 'hint',
        ),
      ),
      setup: false,
    ) as LoginStep;
    expect(step(LoginStepKind.phone), isA<LoginPhone>());
    final LoginQr qr = step(LoginStepKind.qr) as LoginQr;
    expect((qr.side, qr.modules.single), (21, 0x80));
    expect((step(LoginStepKind.password) as LoginPassword).hint, 'hint');
    for (final rust.CodeVia via in rust.CodeVia.values) {
      final LoginCode code =
          step(LoginStepKind.code, via: via, resendAfter: 60) as LoginCode;
      expect(code.via.name, via.name);
      expect((code.digits, code.hint), (5, 'hint'));
      expect(code.resendAfter, const Duration(minutes: 1));
    }
    expect((step(LoginStepKind.code) as LoginCode).resendAfter, isNull);
  });

  test('login refusals, the link and the account keep their meaning', () {
    for (final LoginRefusedWhy why in LoginRefusedWhy.values) {
      final LoginRefused refused = coreEvent(
        FromCore(loginRefused: LoginRefusedInfo(why: why, wait: 31)),
        setup: false,
      ) as LoginRefused;
      expect(
        refused.reason.name,
        why == LoginRefusedWhy.failed ? 'other' : why.name,
      );
      expect(refused.wait, const Duration(seconds: 31));
    }
    for (final rust.LinkState link in rust.LinkState.values) {
      final CoreEvent event = coreEvent(FromCore(link: link), setup: false);
      expect((event as LinkChanged).link.name, link.name);
    }
    final CoreEvent account = coreEvent(
      const FromCore(account: 'Оля'),
      setup: false,
    );
    expect((account as AccountChanged).name, 'Оля');
  });

  test('the chat list and the header keep their fields', () {
    for (final rust.ChatKind kind in rust.ChatKind.values) {
      for (final DeliveryState delivery in DeliveryState.values) {
        final ChatList list = (coreEvent(
          FromCore(
            chats: ChatListInfo(
              place: const talk.ChatPlace(
                kind: talk.ChatPlaceKind.folder,
                folder: 4,
              ),
              first: 7,
              total: 9,
              loading: true,
              rows: <ChatRowInfo>[
                ChatRowInfo(
                  chat: -5,
                  kind: kind,
                  title: 'title',
                  author: 'author',
                  out: true,
                  read: false,
                  delivery: delivery,
                  content: ContentKind.file,
                  text: 'text',
                  date: 100,
                  unread: 3,
                  marked: true,
                  pinned: false,
                  archived: true,
                  more: talk.ChatRowMore(
                    forum: true,
                    muted: false,
                    draft: 'draft',
                    trust: duty.TrustKind.fake,
                    photo: 77,
                    tags: Int32List.fromList(<int>[4]),
                    acts: act.ChatActs(
                      clear: true,
                      clearBoth: false,
                      delete: true,
                      deleteBoth: false,
                      leave: false,
                      destroy: true,
                      lives: false,
                      mute: true,
                      report: false,
                      link: true,
                      mark: false,
                    ),
                    mentions: 2,
                    reactions: 1,
                  ),
                ),
              ],
            ),
          ),
          setup: false,
        ) as ChatsChanged).list;
        expect((list.first, list.total, list.loading), (7, 9, true));
        expect((list.place.kind.name, list.place.folder), ('folder', 4));
        final ChatRow row = list.rows.single;
        expect(row.kind.name, kind.name);
        expect(row.delivery.name, delivery.name);
        expect(
          (row.chat, row.title, row.author, row.text, row.content),
          (-5, 'title', 'author', 'text', Content.file),
        );
        expect((row.date, row.unread), (100, 3));
        expect(
          (row.out, row.read, row.marked, row.pinned, row.archived),
          (true, false, true, false, true),
        );
        expect(row.more.tags, <int>[4]);
        _isActs(row.more.acts);
        expect(
          (row.more.forum, row.more.muted, row.more.draft),
          (true, false, 'draft'),
        );
      }
    }
    final ChatInfo info = (coreEvent(
      const FromCore(
        chat: rust.ChatInfo(
          chat: 1,
          kind: rust.ChatKind.group,
          title: 'title',
          canWrite: false,
          protected: true,
          readOut: 2,
          readIn: 3,
          unread: 4,
          more: _more,
        ),
      ),
      setup: false,
    ) as ChatChanged).info;
    expect((info.chat, info.kind, info.title), (1, ChatKind.group, 'title'));
    expect((info.canWrite, info.protected), (false, true));
    expect((info.readOut, info.readIn, info.unread), (2, 3, 4));
    expect(info.secret, isNull);
  });

  test('a secret chat keeps its step, timer and key print', () {
    final Uint8List print = Uint8List.fromList(
      List<int>.generate(SecretInfo.printLength, (int n) => n),
    );
    for (final rust.SecretStage stage in rust.SecretStage.values) {
      final SecretInfo secret = (coreEvent(
        FromCore(
          chat: rust.ChatInfo(
            chat: 1,
            kind: rust.ChatKind.secret,
            title: 'title',
            canWrite: true,
            protected: false,
            readOut: 0,
            readIn: 0,
            unread: 0,
            secret: rust.SecretInfo(stage: stage, timer: 30, keyPrint: print),
            more: _more,
          ),
        ),
        setup: false,
      ) as ChatChanged).info.secret!;
      expect(secret.stage.name, stage.name);
      expect((secret.timer, secret.keyPrint), (30, print));
      expect(secret.hasPrint, isTrue);
    }
    final SecretReady ready = coreEvent(
      const FromCore(secretReady: SecretReadyInfo(with_: 7, chat: -8)),
      setup: false,
    ) as SecretReady;
    expect((ready.from, ready.chat), (7, -8));
  });

  test('messages and history keep their fields', () {
    MessageInfo message(ContentKind content) => MessageInfo(
      id: -3,
      was: 4,
      date: 5,
      edited: true,
      out: false,
      delivery: DeliveryState.failed,
      author: 'author',
      authorId: 6,
      authorPhoto: 66,
      content: content,
      text: 'text',
      detail: 'detail',
      reply: ReplyInfo(
        id: 7,
        author: 'other',
        content: content == ContentKind.text ? null : content,
        text: 'quote',
      ),
      canEdit: true,
      canRevoke: false,
      canDelete: true,
      protected: true,
      album: 11,
      media: content == ContentKind.photo
          ? MediaInfo(
              width: 640,
              height: 480,
              size: 9,
              picture: true,
              kind: rust.MediaKind.picture,
              save: false,
              spoiler: false,
              tinyWidth: 1,
              tinyHeight: 1,
              tiny: Uint8List(4),
            )
          : content == ContentKind.file
          ? MediaInfo(
              width: 0,
              height: 0,
              size: 1 << 33,
              picture: false,
              kind: rust.MediaKind.file,
              save: true,
              spoiler: false,
              tinyWidth: 0,
              tinyHeight: 0,
              tiny: Uint8List(0),
            )
          : content == ContentKind.sticker
          ? MediaInfo(
              width: 512,
              height: 512,
              size: 5,
              picture: false,
              kind: rust.MediaKind.vector,
              save: true,
              spoiler: false,
              tinyWidth: 0,
              tinyHeight: 0,
              tiny: Uint8List(0),
            )
          : content == ContentKind.voice
          ? MediaInfo(
              width: 0,
              height: 0,
              size: 6,
              picture: false,
              kind: rust.MediaKind.voice,
              voice: VoiceInfo(
                seconds: 12,
                wave: Uint8List.fromList(<int>[0, 31]),
                unheard: true,
              ),
              save: true,
              spoiler: false,
              tinyWidth: 0,
              tinyHeight: 0,
              tiny: Uint8List(0),
            )
          : null,
      once: content == ContentKind.oneTime
          ? rust.OnceStage.fresh
          : rust.OnceStage.no,
      more: const talk.MessageMore(
        topic: 0,
        marks: [],
        pinned: false,
        canForward: false,
        canPin: false,
        rank: '',
        reactions: [],
        stirs: false,
      ),
    );
    expect(
      <String>[for (final OnceStage stage in OnceStage.values) stage.name],
      <String>[
        for (final rust.OnceStage stage in rust.OnceStage.values) stage.name,
      ],
    );
    for (final rust.HistoryPart part in rust.HistoryPart.values) {
      final History history = (coreEvent(
        FromCore(
          history: HistoryInfo(
            chat: 1,
            topic: 5,
            part_: part,
            start: true,
            end: false,
            at: 8,
            messages: ContentKind.values.map(message).toList(),
          ),
        ),
        setup: false,
      ) as HistoryLoaded).history;
      expect(history.part.name, part.name);
      expect((history.chat, history.topic, history.at), (1, 5, 8));
      expect((history.start, history.end), (true, false));
      expect(
        <String>[for (final Message m in history.messages) m.content.name],
        <String>[for (final ContentKind kind in ContentKind.values) kind.name],
      );
      final Message first = history.messages.first;
      expect((first.id, first.was, first.date), (-3, 4, 5));
      expect((first.edited, first.out), (true, false));
      expect(first.delivery, Delivery.failed);
      expect((first.author, first.authorId), ('author', 6));
      expect(first.authorPhoto, 66);
      expect((first.text, first.detail), ('text', 'detail'));
      expect(
        (first.canEdit, first.canRevoke, first.canDelete, first.protected),
        (true, false, true, true),
      );
      Message of(Content content) =>
          history.messages.firstWhere((Message m) => m.content == content);
      expect(first.media, isNull);
      expect(first.canOpen, isFalse);
      expect(of(Content.oneTime).canOpen, isTrue);
      final Media photo = of(Content.photo).media!;
      expect((photo.width, photo.height, photo.size), (640, 480, 9));
      expect((photo.picture, photo.save), (true, false));
      expect((photo.tiny!.width, photo.tiny!.rgba.length), (1, 4));
      final Media file = of(Content.file).media!;
      expect((file.size, file.picture, file.save), (1 << 33, false, true));
      expect(file.tiny, isNull);
      expect((photo.kind, file.kind), (MediaKind.picture, MediaKind.file));
      final Media sticker = of(Content.sticker).media!;
      expect((sticker.kind, sticker.moves), (MediaKind.vector, true));
      final Media voice = of(Content.voice).media!;
      expect(voice.kind, MediaKind.voice);
      expect((voice.voice!.seconds, voice.voice!.unheard), (12, true));
      expect(voice.voice!.wave, <int>[0, 31]);
      expect(first.album, 11);
      final Reply reply = first.reply!;
      expect((reply.id, reply.author, reply.text), (7, 'other', 'quote'));
      expect(
        <String?>[
          for (final Message m in history.messages) m.reply!.content?.name,
        ],
        <String?>[
          null,
          for (final ContentKind kind in ContentKind.values.skip(1)) kind.name,
        ],
      );
    }
    final MessagesChanged changed = coreEvent(
      FromCore(
        messages: MessagesInfo(
          chat: 9,
          topic: 6,
          messages: <MessageInfo>[message(ContentKind.text)],
        ),
      ),
      setup: false,
    ) as MessagesChanged;
    expect(
      (changed.chat, changed.topic, changed.messages.single.id),
      (9, 6, -3),
    );
    final MessagesGone gone = coreEvent(
      FromCore(
        gone: GoneInfo(chat: 9, ids: frb.Int64List.fromList(<int>[1, -2])),
      ),
      setup: false,
    ) as MessagesGone;
    expect(gone.chat, 9);
    expect(gone.ids, <int>[1, -2]);
  });

  test('pictures, one-time photos and files keep their fields', () {
    CoreEvent event(FromCore message) => coreEvent(message, setup: false);
    PictureInfo picture(rust.PictureKind of, {int side = 1}) => PictureInfo(
      of: of,
      chat: 1,
      id: 2,
      full: true,
      width: side,
      height: side,
      rgba: Uint8List(side * side * 4),
      trouble: side == 0 ? FileTroubleWhy.gone : null,
    );
    final PictureArrived arrived = event(
      FromCore(picture: picture(rust.PictureKind.message)),
    ) as PictureArrived;
    expect((arrived.chat, arrived.id, arrived.full), (1, 2, true));
    expect((arrived.pixels.width, arrived.pixels.rgba.length), (1, 4));
    final PictureFailed failed = event(
      FromCore(picture: picture(rust.PictureKind.message, side: 0)),
    ) as PictureFailed;
    expect((failed.chat, failed.id), (1, 2));
    expect(failed.trouble, FileTrouble.gone);
    PickedPicture picked(int side) =>
        event(FromCore(picture: picture(rust.PictureKind.picked, side: side)))
            as PickedPicture;
    expect(picked(1).pixels, isNotNull);
    expect(picked(0).pixels, isNull);

    OnceInfo once({required bool open, int? seconds, FileTroubleWhy? why}) =>
        OnceInfo(
          chat: 1,
          id: 2,
          open: open,
          kind: rust.MediaKind.round,
          length: 7,
          seconds: seconds,
          width: 3,
          height: 4,
          trouble: why,
        );
    final OnceOpened opened =
        event(FromCore(once: once(open: true, seconds: 5))) as OnceOpened;
    expect((opened.chat, opened.id), (1, 2));
    expect((opened.width, opened.height), (3, 4));
    expect(opened.left, const Duration(seconds: 5));
    expect(
      (opened.kind, opened.length),
      (MediaKind.round, const Duration(seconds: 7)),
    );
    expect(
      (event(FromCore(once: once(open: true))) as OnceOpened).left,
      isNull,
    );
    expect(
      (event(FromCore(once: once(open: false))) as OnceClosed).trouble,
      isNull,
    );

    final FileMoving moving = event(
      const FromCore(moving: MovingInfo(chat: 1, id: 2, done: 3, total: 12)),
    ) as FileMoving;
    expect((moving.chat, moving.id), (1, 2));
    expect((moving.done, moving.total, moving.fraction), (3, 12, 0.25));
    final FileMoved moved =
        event(const FromCore(moved: MovedInfo(chat: 1, id: 2))) as FileMoved;
    expect((moved.chat, moved.id, moved.trouble), (1, 2, null));
    final FilePicked file = event(
      const FromCore(
        picked: PickedInfo(
          place: 1,
          count: 2,
          name: 'a.jpg',
          size: 7,
          picture: true,
          length: 9,
          raw: true,
        ),
      ),
    ) as FilePicked;
    expect((file.name, file.size, file.picture), ('a.jpg', 7, true));
    expect((file.length, file.raw), (9, true));
    expect((file.place, file.count), (1, 2));

    for (final FileTroubleWhy why in FileTroubleWhy.values) {
      final String name = why == FileTroubleWhy.failed ? 'other' : why.name;
      expect(
        <String>[
          (event(FromCore(notPicked: why)) as FileNotPicked).trouble.name,
          (event(
            FromCore(once: once(open: false, why: why)),
          ) as OnceClosed).trouble!.name,
          (event(
            FromCore(moved: MovedInfo(chat: 1, id: 2, trouble: why)),
          ) as FileMoved).trouble!.name,
        ],
        <String>[name, name, name],
      );
    }
  });

  test('voices, recordings, stickers and the cache keep their fields', () {
    T event<T extends CoreEvent>(FromCore message) =>
        coreEvent(message, setup: false) as T;

    const Map<rust.VoiceSpeed, VoiceSpeed> speeds =
        <rust.VoiceSpeed, VoiceSpeed>{
          rust.VoiceSpeed.usual: VoiceSpeed.usual,
          rust.VoiceSpeed.fast: VoiceSpeed.fast,
          rust.VoiceSpeed.double: VoiceSpeed.twice,
        };
    expect(speeds.keys, unorderedEquals(rust.VoiceSpeed.values));
    for (final MapEntry<rust.VoiceSpeed, VoiceSpeed>(
          :rust.VoiceSpeed key,
          :VoiceSpeed value,
        )
        in speeds.entries) {
      final VoicePlaying playing = event(
        FromCore(voice: VoicePlay(chat: 1, id: 2, at: 3, speed: key)),
      );
      expect(
        (playing.chat, playing.id, playing.at, playing.speed),
        (1, 2, 3, value),
      );
    }
    final VoiceSilent ended = event(
      const FromCore(voice: VoicePlay(chat: 1, id: 2, at: 0)),
    );
    expect((ended.at, ended.trouble), (0, null));

    for (final rust.PlayTroubleWhy why in rust.PlayTroubleWhy.values) {
      final PlayTrouble? trouble = event<VoiceSilent>(
        FromCore(voice: VoicePlay(chat: 1, id: 2, at: 4, trouble: why)),
      ).trouble;
      expect(
        trouble!.name,
        why == rust.PlayTroubleWhy.failed ? 'other' : why.name,
      );
      expect(
        event<StickerStill>(
          FromCore(
            sticker: StickerInfo(
              chat: 1,
              id: 2,
              width: 0,
              height: 0,
              trouble: why,
            ),
          ),
        ).trouble,
        trouble,
      );
      expect(
        event<RecordChanged>(
          FromCore(
            record: RecordInfo(
              on_: false,
              listening: false,
              at: 0,
              level: 0,
              trouble: why,
            ),
          ),
        ).trouble,
        trouble,
      );
    }
    final RecordChanged record = event(
      const FromCore(
        record: RecordInfo(on_: true, listening: true, at: 5, level: 6),
      ),
    );
    expect(
      (record.on, record.listening, record.at, record.level, record.trouble),
      (true, true, 5, 6, null),
    );
    final StickerMoving moving = event(
      const FromCore(
        sticker: StickerInfo(chat: 1, id: 2, width: 30, height: 40),
      ),
    );
    expect(
      (moving.chat, moving.id, moving.width, moving.height),
      (1, 2, 30, 40),
    );
    rust.FilmInfo film(rust.FilmStage stage, {rust.PlayTroubleWhy? trouble}) =>
        rust.FilmInfo(
          take: 9,
          stage: stage,
          width: 30,
          height: 40,
          length: 5000,
          at: 1200,
          loud: true,
          trouble: trouble,
        );
    final FilmShown shown = event(FromCore(film: film(rust.FilmStage.shown)));
    expect(
      (shown.take, shown.width, shown.height, shown.length, shown.loud),
      (9, 30, 40, 5000, true),
    );
    expect(
      event<FilmMuted>(FromCore(film: film(rust.FilmStage.muted))).take,
      9,
    );
    final FilmStalled stalled = event(
      FromCore(film: film(rust.FilmStage.stalled)),
    );
    expect((stalled.take, stalled.at), (9, 1200));
    expect(
      event<FilmStopped>(FromCore(film: film(rust.FilmStage.stopped))).take,
      9,
    );
    expect(
      event<FilmOver>(FromCore(film: film(rust.FilmStage.over))).trouble,
      isNull,
    );
    expect(
      event<FilmOver>(
        FromCore(
          film: film(
            rust.FilmStage.over,
            trouble: rust.PlayTroubleWhy.noDecoder,
          ),
        ),
      ).trouble,
      PlayTrouble.noDecoder,
    );
    for (final rust.CacheLimit limit in rust.CacheLimit.values) {
      final CacheChanged cache = event(
        FromCore(
          cache: CacheInfo(
            used: <CacheShare>[
              for (final rust.CacheKind kind in rust.CacheKind.values)
                CacheShare(kind: kind, used: kind.index + (1 << 33)),
            ],
            limit: limit,
            full: limit == rust.CacheLimit.whole,
          ),
        ),
      );
      expect(cache.limit.name, limit.name);
      expect(cache.isFull, limit == rust.CacheLimit.whole);
      for (final CacheKind kind in CacheKind.values) {
        final int place = rust.CacheKind.values.byName(kind.name).index;
        expect(cache.used[kind], place + (1 << 33));
      }
    }
  });

  test('accounts keep their rows and what happened to them', () {
    CoreEvent event(FromCore message) => coreEvent(message, setup: false);
    for (final EnteringWhere where in EnteringWhere.values) {
      final AccountsChanged changed = event(
        FromCore(
          accounts: AccountsInfo(
            shown: 2,
            entering: where,
            full: true,
            rows: const <AccountInfo>[
              AccountInfo(slot: 1, unread: 3, alert: true, name: 'Оля'),
              AccountInfo(slot: 2, unread: 0, alert: false, name: 'Робота'),
            ],
          ),
        ),
      ) as AccountsChanged;
      expect((changed.shown, changed.full), (2, true));
      expect(changed.entering.name, where.name);
      expect(changed.rows, hasLength(2));
      final AccountRow first = changed.rows.first;
      expect(
        (first.slot, first.unread, first.alert, first.name),
        (1, 3, true, 'Оля'),
      );
      expect(changed.rows.last.alert, isFalse);
    }
    expect(event(const FromCore(switched: true)), isA<AccountSwitched>());
    for (final AccountNoticeWhat what in AccountNoticeWhat.values) {
      final AccountNotice notice = event(
        FromCore(
          accountNotice: AccountNoticeInfo(what: what, name: 'Оля'),
        ),
      ) as AccountNotice;
      expect((notice.what.name, notice.name), (what.name, 'Оля'));
    }
    for (final String? name in <String?>['Оля', null]) {
      expect(
        (event(
          FromCore(reserve: ReserveInfo(name: name)),
        ) as ReserveChanged).name,
        name,
      );
    }
  });

  test('the proxy and the notifications keep their meaning', () {
    CoreEvent event(FromCore message) => coreEvent(message, setup: false);
    final ProxyChanged saved = event(
      const FromCore(
        proxy: ProxyNews(
          saved: ProxyInfo(host: 'proxy.example', port: 443, on_: true),
        ),
      ),
    ) as ProxyChanged;
    expect(saved.failure, isNull);
    expect(
      (saved.saved?.host, saved.saved?.port, saved.saved?.on),
      ('proxy.example', 443, true),
    );
    for (final ProxyRefusedWhy why in ProxyRefusedWhy.values) {
      final ProxyChanged refused =
          event(FromCore(proxy: ProxyNews(refused: why))) as ProxyChanged;
      expect(refused.saved, isNull);
      expect(
        refused.failure?.name,
        why == ProxyRefusedWhy.failed ? 'other' : why.name,
      );
    }
    for (final rust.NotifyMode mode in rust.NotifyMode.values) {
      final NotifyChanged changed =
          event(FromCore(notify: mode)) as NotifyChanged;
      expect(changed.mode.name, mode.name);
    }
    for (final bool on in <bool>[false, true]) {
      expect((event(FromCore(autoload: on)) as AutoloadChanged).on, on);
    }
    for (final rust.LoadsUpTo limit in rust.LoadsUpTo.values) {
      final StudioNews news = (event(
        FromCore(
          studio: rust.StudioInfo(
            loads: rust.LoadsInfo(
              people: limit,
              groups: rust.LoadsUpTo.mib1,
              channels: rust.LoadsUpTo.nothing,
            ),
          ),
        ),
      ) as StudioChanged).news;
      final LoadsChanged changed = news as LoadsChanged;
      expect(
        LoadPlace.values.map((LoadPlace place) => changed.rules.of(place).name),
        <String>[limit.name, 'mib1', 'nothing'],
      );
    }
    expect((event(const FromCore(open: -7)) as NoteOpened).chat, -7);
    final ChatResumed resumed = event(
      const FromCore(warm: WarmInfo(resume: RoomInfo(chat: -7, topic: 3))),
    ) as ChatResumed;
    expect((resumed.chat, resumed.topic), (-7, 3));
    final ChatStood stood = event(
      const FromCore(
        warm: WarmInfo(stood: SpotInfo(chat: 5, topic: 0, id: 41, shift: -12)),
      ),
    ) as ChatStood;
    expect((stood.chat, stood.topic, stood.id, stood.shift), (5, 0, 41, -12));
    final ChatForgotten forgotten = event(
      const FromCore(warm: WarmInfo(forget: RoomInfo(chat: 5, topic: 1))),
    ) as ChatForgotten;
    expect((forgotten.chat, forgotten.topic), (5, 1));
    for (final rust.LastSeenBy by in rust.LastSeenBy.values) {
      final PrivacyChanged changed = event(
        FromCore(
          privacy: PrivacyNews(
            now: PrivacyInfo(lastSeen: by, exceptions: true, hidesRead: false),
          ),
        ),
      ) as PrivacyChanged;
      expect(changed.failure, isNull);
      expect(changed.now?.lastSeen.name, by.name);
      expect(changed.now?.hasExceptions, isTrue);
      expect(changed.now?.hidesRead, isFalse);
    }
    for (final PrivacyRefusedWhy why in PrivacyRefusedWhy.values) {
      final PrivacyChanged refused =
          event(FromCore(privacy: PrivacyNews(refused: why))) as PrivacyChanged;
      expect(refused.now, isNull);
      expect(
        refused.failure?.name,
        why == PrivacyRefusedWhy.failed ? 'other' : why.name,
      );
    }
  });

  test('deeds with passwords keep their outcome', () {
    CoreEvent event(FromCore message) => coreEvent(message, setup: false);
    for (final GuardDoneWhat what in GuardDoneWhat.values) {
      final GuardSucceeded done = event(
        FromCore(guardDone: GuardDoneInfo(what: what, oldLeft: true)),
      ) as GuardSucceeded;
      expect((done.deed.name, done.oldLeft), (what.name, true));
    }
    for (final GuardRefusedWhy why in GuardRefusedWhy.values) {
      final GuardRefused refused = event(
        FromCore(guardRefused: GuardRefusedInfo(why: why, waitMs: 1500)),
      ) as GuardRefused;
      expect(
        refused.reason.name,
        why == GuardRefusedWhy.failed ? 'other' : why.name,
      );
      expect(refused.wait, const Duration(milliseconds: 1500));
    }
  });

  test('a call keeps everything the core says about it', () {
    CoreEvent event(FromCore message) => coreEvent(message, setup: false);
    rust.CallInfo info(
      rust.CallStageKind stage, {
      rust.CallEndWhy? end,
      rust.GearState gear = rust.GearState.off,
    }) => rust.CallInfo(
      chat: 7,
      name: 'Оля',
      outgoing: true,
      video: true,
      stage: stage,
      end: end,
      seconds: 65,
      emoji: const <String>['1', '2', '3', '4'],
      direct: true,
      microphone: gear,
      camera: rust.GearState.broken,
      speaker: false,
      theirMicrophone: false,
      theirCamera: true,
    );
    Call call(rust.CallInfo info) =>
        (event(FromCore(call: info)) as CallChanged).call;
    final Call talk = call(info(rust.CallStageKind.talking));
    expect((talk.chat, talk.name), (7, 'Оля'));
    expect((talk.outgoing, talk.video, talk.direct), (true, true, true));
    expect(talk.talked, const Duration(seconds: 65));
    expect(talk.emoji, hasLength(4));
    expect(talk.camera, Gear.broken);
    expect(
      (talk.speaker, talk.theirMicrophone, talk.theirCamera),
      (false, false, true),
    );
    expect(talk.end, isNull);
    for (final rust.CallStageKind stage in rust.CallStageKind.values) {
      expect(call(info(stage)).stage.name, stage.name);
    }
    for (final rust.CallEndWhy why in rust.CallEndWhy.values) {
      expect(
        call(info(rust.CallStageKind.ended, end: why)).end!.name,
        why == rust.CallEndWhy.failed ? 'other' : why.name,
      );
    }
    for (final rust.GearState gear in rust.GearState.values) {
      expect(
        call(info(rust.CallStageKind.talking, gear: gear)).microphone.index,
        gear.index,
      );
    }
    for (final rust.CoveredCall covered in rust.CoveredCall.values) {
      expect(
        (event(FromCore(coveredCall: covered)) as CallCoveredChanged).call.name,
        covered.name,
      );
    }
    expect(
      (event(const FromCore(callDirect: false)) as CallDirectChanged).direct,
      isFalse,
    );
    final CallFrameChanged frame = event(
      const FromCore(
        callFrame: rust.CallFrameInfo(ours: true, width: 3, height: 4),
      ),
    ) as CallFrameChanged;
    expect((frame.ours, frame.width, frame.height), (true, 3, 4));
  });

  test('chat refusals keep their reason', () {
    for (final ChatRefusedWhy why in ChatRefusedWhy.values) {
      final ChatRefused refused = coreEvent(
        FromCore(
          chatRefused: ChatRefusedInfo(chat: 2, why: why, wait: 30, edit: 7),
        ),
        setup: false,
      ) as ChatRefused;
      expect(
        refused.reason.name,
        why == ChatRefusedWhy.failed ? 'other' : why.name,
      );
      expect((refused.chat, refused.wait), (2, const Duration(seconds: 30)));
      expect(refused.edit, 7);
    }
  });

  test('a password that never reached the core is still refused', () {
    final SetupFailed created = coreEvent(tooLong, setup: true) as SetupFailed;
    expect(created.reason, SetupFailure.passwordTooLong);
    final UnlockFailed typed = coreEvent(tooLong, setup: false) as UnlockFailed;
    expect(typed.reason, UnlockFailure.wrongPassword);
    expect(typed.wait, Duration.zero);
  });

  test('a refusal belongs to the screen that asked', () {
    for (final RefusedWhy why in RefusedWhy.values) {
      expect(_refused(why, setup: true), isA<SetupFailed>());
      expect(
        (_refused(why, setup: false) as UnlockFailed).wait,
        const Duration(milliseconds: 1500),
      );
    }
    expect(
      (_refused(RefusedWhy.damaged, setup: false) as UnlockFailed).reason,
      UnlockFailure.damaged,
    );
    expect(
      (_refused(RefusedWhy.chipGone, setup: false) as UnlockFailed).reason,
      UnlockFailure.chipGone,
    );
    expect(
      (_refused(RefusedWhy.chipFull, setup: true) as SetupFailed).reason,
      SetupFailure.chipFull,
    );
    // Підміна старішою копією (інваріант 6): окремого тексту ще немає, але й «хибний пароль» —
    // неправда.
    expect(
      (_refused(RefusedWhy.rolledBack, setup: false) as UnlockFailed).reason,
      UnlockFailure.other,
    );
  });
}
