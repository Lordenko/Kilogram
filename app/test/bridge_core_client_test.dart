import 'dart:typed_data';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    as frb;
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/bridge_core_client.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/rust/api.dart'
    hide ChatInfo, ChatKind, CodeVia, HistoryPart, LinkState;
import 'package:kilogram/src/rust/api.dart' as rust;

CoreEvent _refused(RefusedWhy why, {required bool setup}) => coreEvent(
  FromCore(refused: RefusedInfo(why: why, waitMs: 1500)),
  setup: setup,
);

const WarningsInfo _noWarnings = WarningsInfo(
  replaceable: false,
  weakerMemory: false,
  sharedParent: false,
  weakerSandbox: false,
  lockUnseen: false,
  sleepUnheld: false,
  keepsOld: false,
);

Set<SecurityWarning> _warnings(WarningsInfo info) => (coreEvent(
  FromCore(warnings: info),
  setup: false,
) as WarningsChanged).warnings;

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
                ),
              ],
            ),
          ),
          setup: false,
        ) as ChatsChanged).list;
        expect((list.first, list.total, list.loading), (7, 9, true));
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
        ),
      ),
      setup: false,
    ) as ChatChanged).info;
    expect((info.chat, info.kind, info.title), (1, ChatKind.group, 'title'));
    expect((info.canWrite, info.protected), (false, true));
    expect((info.readOut, info.readIn, info.unread), (2, 3, 4));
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
    );
    for (final rust.HistoryPart part in rust.HistoryPart.values) {
      final History history = (coreEvent(
        FromCore(
          history: HistoryInfo(
            chat: 1,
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
      expect((history.chat, history.at), (1, 8));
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
      expect((first.text, first.detail), ('text', 'detail'));
      expect(
        (first.canEdit, first.canRevoke, first.canDelete, first.protected),
        (true, false, true, true),
      );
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
          messages: <MessageInfo>[message(ContentKind.text)],
        ),
      ),
      setup: false,
    ) as MessagesChanged;
    expect((changed.chat, changed.messages.single.id), (9, -3));
    final MessagesGone gone = coreEvent(
      FromCore(
        gone: GoneInfo(chat: 9, ids: frb.Int64List.fromList(<int>[1, -2])),
      ),
      setup: false,
    ) as MessagesGone;
    expect(gone.chat, 9);
    expect(gone.ids, <int>[1, -2]);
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
    // Підміна старішою копією (інваріант 6): окремого тексту ще немає, але й «хибний пароль» —
    // неправда.
    expect(
      (_refused(RefusedWhy.rolledBack, setup: false) as UnlockFailed).reason,
      UnlockFailure.other,
    );
  });
}
