import 'dart:typed_data';

import 'package:flutter/foundation.dart' show kReleaseMode;

import 'accounts.dart';
import 'acts.dart';
import 'calls.dart';
import 'chats.dart';
import 'designs.dart';
import 'duty.dart';
import 'guard.dart';
import 'media.dart';
import 'panel.dart';
import 'reach.dart';
import 'scene.dart';
import 'studio.dart';
import 'system.dart';
import 'talk.dart';

export 'accounts.dart';
export 'acts.dart';
export 'calls.dart';
export 'chats.dart';
export 'designs.dart';
export 'duty.dart';
export 'guard.dart';
export 'media.dart';
export 'panel.dart';
export 'reach.dart';
export 'scene.dart';
export 'studio.dart';
export 'system.dart';
export 'talk.dart';

/// Ядро очима UI-процесу: події від нього й команди до нього (`ARCHITECTURE.md` §2).
///
/// Екран задає ядро, а не навігація Dart: за межами цих подій UI про сховище нічого не знає
/// (інваріант 17). Тут немає й не може з'явитись нічого, що відрізняло б примус, прихований чи
/// основний профіль (інваріант 6): усе, що потрапило в UI, видно на екрані й у його пам'яті.
abstract interface class CoreClient {
  /// Події по порядку. Слухає один — корінь застосунку. Подія до підписки не губиться: першою
  /// приходить [CoreScreen], і до неї UI не показує нічого. Кінець потоку чи помилка — ядра
  /// більше немає.
  Stream<CoreEvent> get events;

  /// Створити сховище. Далі — [SetupProgress], потім екран від ядра або [SetupFailed].
  /// [bind] — прив'язати до чипа; можна, лише коли [ChipChanged.canBind].
  void createVault({
    required String password,
    required int gib,
    required bool bind,
  });

  /// Звільнити в чипі місця сховищ Kilogram: ті більше не відкриються ніколи. Лише поки
  /// сховища тут немає. Відповідь — [ChipChanged].
  void freeChip(int places);

  /// Перевірити пароль. Невдача — [UnlockFailed]; успіх окремої події не має: ядро вбиває
  /// процес екрана блокування й запускає новий.
  void unlock({required String password});

  /// Власник побачив [SessionScreen.failedAttempts]: наступний вхід про них уже не скаже.
  void failedAttemptsShown();

  /// Змінити налаштування блокування. Відповідь — [LockPrefsChanged]: екран показує лише її.
  void setLockPrefs(LockPrefs prefs);

  /// Користувач щось робить у вікні. Без цього ядро блокує профіль саме (інваріант 4).
  void userActive();

  /// Вікно живе й показує розмову зі своєю камерою чи грає відео або голосове: людина є, хоч нічого
  /// й не чіпає. Чи це справді так, ядро перевіряє само.
  void filming();

  /// Вікно втратило фокус або згорнуте. Чи блокувати — вирішує ядро.
  void windowBlurred();

  /// До вікна повернувся фокус. Це не те саме, що [userActive]: миша рухається й над чужим вікном.
  void windowFocused();

  /// Записати нотатку живої перевірки; відповідь — [NoteChanged]. У release ядро й міст цього не
  /// вміють.
  void putNote(String text);

  /// Стерти сховище, якого вже не відкрити ([LockScreen.dead], [UnlockFailure.chipGone]), і
  /// почати спочатку.
  void startOver();

  /// Увійти в Telegram за номером. На кожен крок входу ядро відповідає новим [LoginStep],
  /// [LoginRefused] або [AccountChanged].
  void loginWithPhone(String phone);

  /// Увійти за QR-кодом.
  void loginWithQr();

  /// Код з [LoginCode].
  void loginCode(String code);

  /// Хмарний пароль.
  void loginPassword(String password);

  /// Надіслати код іншим способом.
  void loginResend();

  /// Назад до [LoginPhone].
  void loginBack();

  /// Вийти з акаунта. Далі — [LoginPhone] або [LoginRefused].
  void logOut();

  /// Теми, папки, закріплене, чернетки, пересилання й пошук. Відповідь — [TalkChanged].
  TalkClient get talk;

  /// Реакції, опитування, відкладене, реклама, картки, боти й посилання. Відповідь —
  /// [DutyChanged].
  DutyClient get duty;

  /// Кілька чатів чи повідомлень одразу, звук, переходи, скарга, спільні папки. Відповідь —
  /// [ActChanged].
  ActClient get acts;

  /// Кнопки ботів, картки, підказки, «Збережене», запрошення. Відповідь — [ReachChanged].
  ReachClient get reach;

  /// Емодзі, стікери, GIF, перетягнуте й вставлене. Відповідь — [PanelChanged].
  PanelClient get panel;

  /// Вигляд чатів, хто в мережі й що може рухатись.
  SceneClient get scene;

  /// Автозавантаження за видом чату, обрізання відео, кружечок і музика. Відповідь — [StudioChanged].
  StudioClient get studio;

  /// Які рядки списку чатів [place] видно, до [chatRowsMax]. Відповідь — [ChatsChanged], і далі
  /// щоразу, як вони зміняться.
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  });

  /// Відкрити чат біля повідомлення [at]; 0 — там, де людина спинилась минулого разу
  /// ([ChatStood]), а нема такого місця чи чат уже відкрито — з кінця. Відповідь — [ChatChanged]
  /// і [HistoryLoaded].
  void openChat(int chat, {int at = 0});

  /// Відкрита розмова тепер стоїть тут: [id] — перше видиме повідомлення, 0 — на кінці; [shift] —
  /// наскільки верх екрана нижчий за його верх, логічні пікселі. Ядро пам'ятає це й після
  /// блокування.
  void standAt(int chat, {required int topic, required int id, int shift = 0});

  void closeChat();

  /// Старіші чи новіші за [from]. Відповідь — [HistoryLoaded].
  void loadHistory(int chat, {required int from, required bool newer});

  /// Надіслати текст; [topic] — 0 чи тема, [reply] — на що відповідь, [quiet] — без звуку в тих, хто
  /// одержить. `false` — задовгий: ядро його не отримало, тож текст мусить лишитись у полі.
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  });

  /// Замінити текст свого повідомлення разом з оформленням. `false` — як у [sendText].
  bool editText(
    int chat,
    int id,
    String text, {
    List<Mark> marks = const <Mark>[],
  });

  /// Видалити повідомлення чи прибрати ненадіслане.
  void deleteMessage(int chat, int id, {required bool forAll});

  /// Надіслати ще раз те, у чому сервер відмовив.
  void retryMessage(int chat, int id);

  /// Повідомлення до [id] показано.
  void readChat(int chat, int id);

  /// Людина набирає текст.
  void typing(int chat);

  /// Запросити людину зі звичайного чату [chat] у секретний. Відповідь — [SecretReady] чи
  /// [ChatRefused] з тим самим [chat].
  void startSecret(int chat);

  /// Прийняти запрошення. Новий крок приходить у [ChatChanged].
  void acceptSecret(int chat);

  /// Закрити секретний чат назавжди чи відхилити запрошення; [forget] — стерти й історію,
  /// [forAll] — і в співрозмовника. Відкритий чат, якого після цього не стало, ядро називає
  /// відмовою [ChatRefusal.gone].
  void closeSecret(int chat, {required bool forget, required bool forAll});

  /// Скільки секунд житимуть нові повідомлення секретного чату після прочитання; 0 — завжди.
  void setSecretTimer(int chat, int seconds);

  /// Потрібна картинка повідомлення: для чату чи на все вікно ([full]). [side] — довша сторона, у
  /// якій її видно, пікселів екрана: більшої не дадуть. Відповідь — [PictureArrived] чи
  /// [PictureFailed].
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  });

  /// Потрібне фото чату чи автора, зі стороною до [side] пікселів екрана. [tapped] — людина
  /// натиснула: діє й тоді, коли автозавантаження вимкнено. Відповідь — [FaceArrived] чи
  /// [FaceFailed].
  void showFace(int chat, {required int side, bool tapped = false});

  /// Відкрити одноразове. Відповідь — [OnceOpened] чи [OnceClosed].
  void openOnce(int chat, int id);

  /// Закрити одноразове: кадр зникає, а звук замовкає одразу.
  void closeOnce();

  /// Зберегти файл повідомлення: місце вибирають у системному діалозі. Відповідь — [FileMoving] і
  /// [FileMoved].
  void saveFile(int chat, int id);

  /// Кинути збереження.
  void stopFile(int chat, int id);

  /// Вибрати файли в системному діалозі. Відповідь — [FilePicked] на кожен чи [FileNotPicked].
  void pickFiles();

  /// Вибраного не треба, або його надсилання — спинити, доки воно не стало повідомленням.
  void unpickFiles();

  /// Надіслати все вибране, кожне — як каже його [PickedLook]; [text] — спільний підпис. [hd] — фото
  /// удвічі більші за звичайні, [once] — одноразове, лише для одного фото. Відповідь — [FileMoving]
  /// і [FileMoved] з номером 0; `false` — як у [sendText].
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
  });

  /// Скільки місця можна забраним фото й файлам. Відповідь на це й на два наступні —
  /// [CacheChanged].
  void setCache(CacheLimit limit);

  /// Забути забране, усе чи виду [kind]: сервер віддасть його знову.
  void clearCache([CacheKind? kind]);

  void askCache();

  /// Показувати стікер у русі, у квадраті [side] пікселів екрана. Повертає місце — номер каналу
  /// `Texture`; `null` — рухається вже найбільша кількість. [tapped] — людина натиснула: діє й тоді,
  /// коли автозавантаження вимкнено. Відповідь — [StickerMoving] чи [StickerStill].
  int? playSticker(
    int chat,
    int id, {
    required bool clip,
    required int side,
    bool tapped = false,
  });

  /// Стікера не видно: місце вільне одразу.
  /// [keep] — до стікера ще можуть погортати: ядро кадрів його пам'ятає. Ніколи — у чаті, де
  /// повідомлення стираються самі.
  void stopSticker(int chat, int id, {required bool keep});

  /// Показувати відео від місця [from], мілісекунд, із довшою стороною кадру [side] пікселів;
  /// [loud] — зі звуком, і тоді інше замовкає. [instead] — замість показу, який уже на екрані: місце
  /// й останній кадр лишаються, доки не прийде новий. [tapped] — як у [playSticker]; зі звуком — завжди
  /// так. [speed] діє лише на відео зі звуком, [volume] — у відсотках. `null` — показується вже
  /// найбільша кількість. Відповідь — [FilmEvent].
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
  });

  /// Спинити, лишивши кадр. Повертає місце, від якого грати далі; `null` — показу вже немає.
  int? pauseFilm(int take);

  /// Відео не видно: місце вільне одразу.
  void stopFilm(int take);

  /// На якому місці показ зараз, мілісекунд.
  int? filmAt(int take);

  /// Грати голосове від місця [from], мілісекунд. Те, що грало, замовкає. Відповідь —
  /// [VoicePlaying] чи [VoiceSilent].
  void playVoice(
    int chat,
    int id, {
    required int from,
    required VoiceSpeed speed,
  });

  void stopVoice();

  /// Записувати голосове. Відповідь — [RecordChanged], раз на частку секунди.
  void recordVoice();

  /// Досить: надіслати записане; [once] — послухати його можна буде лише раз.
  void sendVoice(
    int chat, {
    ReplySpot reply = ReplySpot.none,
    bool once = false,
  });

  /// Досить: забути записане.
  void dropVoice();

  /// Подзвонити людині з чату [chat]. Відповідь — [CallChanged], і далі щоразу, як дзвінок
  /// зміниться.
  void dial(int chat, {required bool video});

  /// Відповісти на дзвінок.
  void answerCall({required bool video});

  /// Покласти слухавку чи відхилити; можна й з екрана блокування.
  void hangUp();

  void setMicrophone({required bool on});

  void setCamera({required bool on});

  /// Чи можна з'єднуватись із контактами напряму. Відповідь — [CallDirectChanged].
  void setCallDirect({required bool on});

  /// Змінити пароль профілю. Відповідь на це й далі до [createHidden] — [GuardAnswer]; наступну дію
  /// ядро бере лише після неї.
  void changePassword({required String current, required String fresh});

  /// Додати пароль-примус; [logOut] — тоді ж вийти з акаунта на сервері, [endOthers] — завершити
  /// там і решту сеансів.
  void addDuress({
    required String current,
    required String fresh,
    required bool logOut,
    required bool endOthers,
  });

  /// Прибрати всі паролі-примуси.
  void removeDuress({required String current});

  /// Створити прихований профіль.
  void createHidden({required String current, required String fresh});

  /// Увійти в резервний акаунт. Відповідь — [GuardAnswer], а за нею [AccountSwitched] і кроки
  /// входу.
  void enterReserve({required String current});

  /// Показати інший акаунт. Відповідь — завжди [AccountSwitched]; доти все про чати — ще про
  /// попередній.
  void switchAccount(int slot);

  /// Увійти ще в один акаунт. Відповідь — [AccountSwitched] чи [AccountNotice].
  void addAccount();

  /// Відповідь на кожне [AccountSwitched]: попереднього акаунта на екрані вже немає. Доти ядро не
  /// бере нічого про чати (AUDIT.md S163).
  void accountArrived();

  /// Після скількох невдалих спроб поспіль стирати все; 0 — ніколи. Відповідь —
  /// [EraseAfterChanged], а послабити межу можна лише з поточним паролем, і тоді — [GuardAnswer].
  void setEraseAfter(int times, {String current = ''});

  /// Форму, у якій набирали пароль, закрито: ядро замінить цей процес свіжим, бо рядків із купи
  /// Dart не стерти (AUDIT.md S164).
  void leavePassword();

  /// Показати пристрої акаунта. Відповідь на це й далі — [DevicesChanged] чи [DevicesRefused].
  void showDevices();

  /// Завершити сеанс пристрою.
  void endDevice(int id);

  /// Завершити всі сеанси, крім цього.
  void endOtherDevices();

  /// Новий вхід — це я.
  void confirmDevice(int id);

  /// Про хмарний пароль нагадати пізніше. Відповідь — [TwoFactorChanged].
  void remindLater();

  /// З'єднуватись через проксі з цього посилання. Відповідь на це й далі до [forgetProxy] —
  /// [ProxyChanged].
  void setProxy(String link);

  /// Увімкнути чи вимкнути записаний проксі.
  void useProxy({required bool on});

  void forgetProxy();

  /// Які сповіщення показувати. Відповідь — [NotifyChanged].
  void setNotify(NotifyMode mode);

  /// Чи забирати фото, відео, стікери й голосові, на які людина ще не натискала. Відповідь —
  /// [AutoloadChanged].
  void setAutoload({required bool on});

  /// Показати приватність акаунта. Відповідь на це й далі до [hideRead] — [PrivacyChanged].
  void showPrivacy();

  /// Хто бачить, коли людина востаннє була в мережі.
  void setLastSeen(LastSeen seen);

  /// Чи ховати час прочитання.
  void hideRead({required bool hide});

  /// Світла, темна чи як у системі. Відповідь — [ThemeChanged].
  void setTheme(ThemeChoice theme);

  /// Запит до нейронки з побажанням людини. Нікуди не йде: його копіює сама людина.
  String designPrompt(String wish);

  /// Перевірити відповідь нейронки. Відповідь — [DesignChecked].
  void checkDesign(String answer);

  /// Вибрати файл дизайну: діалог показує ядро. Відповідь — [DesignChecked] чи
  /// [DesignNotPicked].
  void pickDesign();

  /// Показати перевірений дизайн на пробу. Відповідь — [DesignChanged]; без [keepDesign] ядро
  /// само поверне попередній.
  void tryDesign(DesignFile file);

  /// Лишити дизайн, що на пробі.
  void keepDesign();

  /// Повернути попередній, не чекаючи кінця проби.
  void dropDesign();

  /// Стандартний дизайн замість будь-якого.
  void resetDesign();

  /// Вбудований контрастний дизайн. Проби він не потребує.
  void useContrastDesign();

  /// Запис кольорів дизайну [cells] для екрана блокування; порожній — вони й так стандартні.
  /// [dark] — яку тему тримає людина; `null` — як у системі.
  List<int> lockColors(List<int> cells, {bool? dark});

  /// Показувати їх на екрані блокування; порожній запис — стандартні. Відповідь —
  /// [LockLookChanged].
  void setLockLook(List<int> record);

  /// Заблокувати зараз. Відповіді UI не дочекається: ядро його вб'є.
  void lock();

  /// Користувач закрив вікно. Чи завершитись, чи лишитись на зв'язку — вирішує ядро.
  void close();
}

/// Найдовше посилання на проксі, байтів (`PROXY_LINK_MAX` у `kg-ipc`).
const int proxyLinkMax = 1024;

/// Рядків списку чатів в одному вікні (`CHAT_ROWS_MAX` у `kg-ipc`).
const int chatRowsMax = 200;

/// Найдовше повідомлення, символів UTF-16 (`MESSAGE_MAX` у `kg-ipc`).
const int messageMax = 4096;

/// Найдовший підпис до фото чи файла, символів UTF-16 (`CAPTION_MAX` у `kg-core`).
const int captionMax = 1024;

sealed class CoreEvent {
  const CoreEvent();
}

/// Який екран показувати. Замінює попередній разом з усім його станом.
sealed class CoreScreen extends CoreEvent {
  const CoreScreen();
}

/// Сховища немає: перший запуск або все стерто.
final class SetupScreen extends CoreScreen {
  const SetupScreen({
    required this.gibLevels,
    required this.suggestedGib,
    required this.minPasswordChars,
    this.headerLeft = false,
  });

  /// Розміри, які влазять на диск, від меншого (`GIB_LEVELS` у `kg-vault`). Порожньо — не
  /// влазить жоден.
  final List<int> gibLevels;

  /// Рекомендований із [gibLevels] (`suggested_gib`); `null`, лише коли той порожній.
  final int? suggestedGib;

  /// Найменша довжина нового пароля без прив'язки до чипа (`MIN_CHARS_WITHOUT_PEPPER` у
  /// `kg-vault`); з нею — [ChipChanged.minPasswordChars].
  final int minPasswordChars;

  /// Старе сховище стерто, але перезаписати його заголовок не вдалось (AUDIT.md D62).
  final bool headerLeft;
}

/// Потрібен пароль.
final class LockScreen extends CoreScreen {
  const LockScreen({
    this.wait = Duration.zero,
    this.dead = false,
    this.notErased = false,
  });

  /// Скільки ще чекати до першої спроби: затримка переживає перезапуск процесу.
  final Duration wait;

  /// Заголовок не прочитати ніколи: лишається [CoreClient.startOver] (AUDIT.md D43).
  final bool dead;

  /// Стерти сховище просили, але не вдалось (AUDIT.md D62).
  final bool notErased;
}

/// Профіль відкрито.
final class SessionScreen extends CoreScreen {
  const SessionScreen({
    this.failedAttempts = 0,
    this.eraseAfterLost = false,
    this.minPasswordChars = 12,
    this.lock = const LockPrefs(),
    this.warnings = const <SecurityWarning>{},
  });

  /// Скільки спроб не вдалося, відколи власник бачив це число востаннє
  /// (`Opened::failed_before`).
  final int failedAttempts;

  /// Налаштування «стерти після N невдач» могло зникнути (`Vault::erase_after_lost`).
  final bool eraseAfterLost;

  /// Як у [SetupScreen.minPasswordChars].
  final int minPasswordChars;

  final LockPrefs lock;
  final Set<SecurityWarning> warnings;
}

/// Налаштування блокування, які тепер діють: власна зміна чи відмова ядра її записати.
final class LockPrefsChanged extends CoreEvent {
  const LockPrefsChanged(this.prefs);

  final LockPrefs prefs;
}

/// Попередження змінились, поки профіль відкрито.
final class WarningsChanged extends CoreEvent {
  const WarningsChanged(this.warnings);

  final Set<SecurityWarning> warnings;
}

/// Налаштування блокування профілю. Типові — ті самі, що в `LockSettings` (`kg-vault`).
final class LockPrefs {
  const LockPrefs({
    this.strict = false,
    this.panicErases = false,
    this.onBlur = false,
    this.idleMinutes = 5,
  });

  /// Після блокування не лишається нічого, навіть мережі.
  final bool strict;

  /// Паніка стирає сховище.
  final bool panicErases;

  /// Блокувати, щойно вікно втратило фокус.
  final bool onBlur;

  /// Хвилин без дій до блокування, від 1 до 60.
  final int idleMinutes;

  LockPrefs copyWith({
    bool? strict,
    bool? panicErases,
    bool? onBlur,
    int? idleMinutes,
  }) => LockPrefs(
    strict: strict ?? this.strict,
    panicErases: panicErases ?? this.panicErases,
    onBlur: onBlur ?? this.onBlur,
    idleMinutes: idleMinutes ?? this.idleMinutes,
  );
}

/// Що на цьому пристрої слабше, ніж мало б бути (`kg_ipc::Status`).
enum SecurityWarning {
  /// Файли застосунку може підмінити користувач без прав адміністратора (інваріант 12).
  replaceable,

  /// Ключі — без `memfd_secret`.
  weakerMemory,

  /// У каталоги над даними може писати група.
  sharedParent,

  /// Цей процес обмежено менше, ніж мало б (AUDIT.md S50).
  weakerSandbox,

  /// Про блокування екрана ядру ніхто не скаже.
  lockUnseen,

  /// Система не чекає з засинанням, доки ядро заблокується.
  sleepUnheld,

  /// Файлова система тримає старі копії змінених файлів (AUDIT.md D62).
  keepsOld,

  /// Стерте в секретних чатах відкриє той, хто має стару копію диска й пароль (інваріант 16).
  softErase,

  /// Чип забув ключ секретних чатів: старих уже не прочитати.
  secretsLost;

  /// Що з [all] показати в «Безпеці». Збірка розробника завжди лежить у теці людини й чипа не
  /// чіпає: замість порад, яких не виконати, вона каже одним рядком, що це вона (AUDIT.md D180).
  static Set<SecurityWarning> shown(
    Set<SecurityWarning> all, {
    bool isDevBuild = !kReleaseMode,
  }) => isDevBuild
      ? all.difference(const <SecurityWarning>{replaceable, softErase})
      : all;
}

/// Зв'язок із Telegram змінився.
final class LinkChanged extends CoreEvent {
  const LinkChanged(this.link);

  final LinkState link;
}

enum LinkState { off, connecting, online }

/// Що вхід у Telegram питає зараз. Замінює попередній крок.
sealed class LoginStep extends CoreEvent {
  const LoginStep();
}

/// Номер телефону чи QR-код.
final class LoginPhone extends LoginStep {
  const LoginPhone();
}

/// QR-код для телефону з Telegram. Він сам — ключ до входу.
final class LoginQr extends LoginStep {
  const LoginQr({required this.side, required this.modules});

  /// Сторона в модулях.
  final int side;

  /// Модулі рядками, від старшого біта; 1 — темний.
  final Uint8List modules;
}

/// Код.
final class LoginCode extends LoginStep {
  const LoginCode({
    required this.via,
    this.digits = 0,
    this.resendAfter,
    this.hint = '',
  });

  /// Де його шукати.
  final CodeVia via;

  /// Скільки в ньому знаків; 0 — невідомо.
  final int digits;

  /// Через скільки можна просити інший спосіб; `null` — не можна.
  final Duration? resendAfter;

  /// Початок номера, адреса пошти чи початок фрази — залежно від [via].
  final String hint;
}

enum CodeVia { app, sms, call, missedCall, email, fragment, words }

/// Хмарний пароль.
final class LoginPassword extends LoginStep {
  const LoginPassword({this.hint = ''});

  /// Підказка, яку лишив власник акаунта.
  final String hint;
}

/// Крок входу чи вихід не вдався; крок той самий.
final class LoginRefused extends CoreEvent {
  const LoginRefused(this.reason, {this.wait = Duration.zero});

  final LoginFailure reason;

  /// Скільки просить чекати сервер.
  final Duration wait;
}

enum LoginFailure {
  phone,
  banned,
  code,
  codeExpired,
  password,
  tooMany,
  noAccount,
  officialOnly,
  offline,
  signedOut,
  noApiId,
  other,
}

/// Вхід є.
final class AccountChanged extends CoreEvent {
  const AccountChanged(this.name);

  /// Ім'я власника; порожнє — в акаунта його немає.
  final String name;
}

/// Подія чатів.
sealed class ChatEvent extends CoreEvent {
  const ChatEvent();
}

/// Вікно списку чатів. Замінює попереднє.
final class ChatsChanged extends ChatEvent {
  const ChatsChanged(this.list);

  final ChatList list;
}

/// Новина про теми, папки, закріплене, чернетки чи знайдене.
final class TalkChanged extends ChatEvent {
  const TalkChanged(this.news);

  final TalkNews news;
}

/// Новина про реакції, відкладене, рекламу, картку чату, ботів чи посилання.
final class DutyChanged extends ChatEvent {
  const DutyChanged(this.news);

  final DutyNews news;
}

/// Новина про медіа: автозавантаження, обрізання, кружечок чи музику.
final class StudioChanged extends CoreEvent {
  const StudioChanged(this.news);

  final StudioNews news;
}

/// Новина про дії: місце, хто прочитав, скарга, посилання, запрошення, теги.
final class ActChanged extends ChatEvent {
  const ActChanged(this.news);

  final ActNews news;
}

/// Новина про кнопки ботів, команди, знайдене ботом, підказки, запрошення чи «Збережене».
final class ReachChanged extends ChatEvent {
  const ReachChanged(this.news);

  final ReachNews news;
}

/// Новина панелі: набори, стікери, GIF, власні емодзі, перетягнуте.
final class PanelChanged extends ChatEvent {
  const PanelChanged(this.news);

  final PanelNews news;
}

/// Хто в мережі, вигляд чату, власне фото.
final class SceneChanged extends ChatEvent {
  const SceneChanged(this.news);

  final SceneNews news;
}

/// Секретний чат створено: його вже можна відкрити.
final class SecretReady extends ChatEvent {
  const SecretReady({required this.from, required this.chat});

  /// Звичайний чат, з якого його почали.
  final int from;

  /// Сам секретний чат.
  final int chat;
}

/// Людина натиснула на сповіщення про цей чат.
final class NoteOpened extends ChatEvent {
  const NoteOpened(this.chat);

  final int chat;
}

/// Повернення в чат: що було на екрані до блокування і де в ньому спинились.
sealed class ReturnEvent extends ChatEvent {
  const ReturnEvent(this.chat, this.topic);

  final int chat;

  /// 0 — чат увесь.
  final int topic;
}

/// Цей чат був на екрані до блокування: відкрити його. Приходить щонайбільше раз.
final class ChatResumed extends ReturnEvent {
  const ChatResumed(super.chat, super.topic);
}

/// Чат, який саме відкривають, стояв на повідомленні [id]; історія звідти — далі.
final class ChatStood extends ReturnEvent {
  const ChatStood(
    super.chat,
    super.topic, {
    required this.id,
    required this.shift,
  });

  final int id;

  /// Наскільки верх екрана нижчий за верх повідомлення, логічні пікселі.
  final int shift;
}

/// Закритий чат змінився чи зник: показаного з нього в пам'яті більше не тримати.
final class ChatForgotten extends ReturnEvent {
  const ChatForgotten(super.chat, super.topic);
}

/// Подія одного чату: може бути й про той, що вже закрито.
sealed class OneChatEvent extends ChatEvent {
  const OneChatEvent();

  int get chat;
}

/// Шапка відкритого чату.
final class ChatChanged extends OneChatEvent {
  const ChatChanged(this.info);

  final ChatInfo info;

  @override
  int get chat => info.chat;
}

/// Частина історії відкритого чату.
final class HistoryLoaded extends OneChatEvent {
  const HistoryLoaded(this.history);

  final History history;

  @override
  int get chat => history.chat;
}

/// Нові чи змінені повідомлення.
final class MessagesChanged extends OneChatEvent {
  const MessagesChanged(this.chat, this.messages, {this.topic = 0});

  @override
  final int chat;

  /// 0 — без теми.
  final int topic;
  final List<Message> messages;
}

/// Повідомлень більше немає.
final class MessagesGone extends OneChatEvent {
  const MessagesGone(this.chat, this.ids);

  @override
  final int chat;
  final List<int> ids;
}

/// Дія в чаті не вдалась.
final class ChatRefused extends OneChatEvent {
  const ChatRefused(
    this.chat,
    this.reason, {
    this.wait = Duration.zero,
    this.edit = 0,
  });

  @override
  final int chat;
  final ChatRefusal reason;

  /// Скільки просить чекати сервер.
  final Duration wait;

  /// Повідомлення, якого не вдалось змінити; 0 — відмова про інше.
  final int edit;
}

/// Картинка повідомлення.
final class PictureArrived extends OneChatEvent {
  const PictureArrived(this.chat, this.id, this.pixels, {required this.full});

  @override
  final int chat;
  final int id;
  final Pixels pixels;

  /// На все вікно чи для чату.
  final bool full;
}

/// Картинки не буде — ні для чату, ні на все вікно: ядро забирає її одну на обидва розміри.
final class PictureFailed extends OneChatEvent {
  const PictureFailed(this.chat, this.id, this.trouble);

  @override
  final int chat;
  final int id;
  final FileTrouble trouble;
}

/// Файл повідомлення зберігається чи надсилається. Номер 0 — вибраний файл готується до
/// надсилання.
final class FileMoving extends OneChatEvent {
  const FileMoving(
    this.chat,
    this.id, {
    required this.done,
    required this.total,
  });

  @override
  final int chat;
  final int id;

  /// Байтів.
  final int done;
  final int total;

  double get fraction => total <= 0 ? 0 : (done / total).clamp(0, 1).toDouble();
}

/// Дорогу файла закінчено. Номер 0 — вибраний файл: далі про нього каже саме повідомлення.
final class FileMoved extends OneChatEvent {
  const FileMoved(this.chat, this.id, [this.trouble]);

  @override
  final int chat;
  final int id;

  /// `null` — вдалося.
  final FileTrouble? trouble;
}

/// Одноразове. Пікселів тут немає й не буде: їх малює `Texture` (інваріант 15).
sealed class OnceEvent extends ChatEvent {
  const OnceEvent(this.chat, this.id);

  final int chat;
  final int id;
}

/// Фото вже є чим намалювати, а відео й голосове можна грати, як звичайні.
final class OnceOpened extends OnceEvent {
  const OnceOpened(
    super.chat,
    super.id, {
    this.width = 0,
    this.height = 0,
    this.kind = MediaKind.picture,
    this.length = Duration.zero,
    this.left,
  });

  /// Розмір кадру фото.
  final int width;
  final int height;
  final MediaKind kind;

  /// Скільки триває відео чи голосове, зі слів відправника.
  final Duration length;

  /// Скільки показуватиметься; `null` — доки не закриють. Час рахує міст, а не UI.
  final Duration? left;
}

/// Його вже немає: час минув, його закрили чи не вийшло.
final class OnceClosed extends OnceEvent {
  const OnceClosed(super.chat, super.id, [this.trouble]);

  final FileTrouble? trouble;
}

/// Стікер пішов: його кадри вже є в каналі `Texture` того місця, яке дав [CoreClient.playSticker].
final class StickerMoving extends OneChatEvent {
  const StickerMoving(
    this.chat,
    this.id, {
    required this.width,
    required this.height,
  });

  @override
  final int chat;
  final int id;

  /// Розмір кадру.
  final int width;
  final int height;
}

/// Стікер не рухатиметься, і його місце вже вільне.
final class StickerStill extends OneChatEvent {
  const StickerStill(this.chat, this.id, this.trouble);

  @override
  final int chat;
  final int id;
  final PlayTrouble trouble;
}

/// Що з показом відео, який почав [CoreClient.playFilm]. Після [FilmStopped] і [FilmOver] нових
/// подій про нього не буде, а кадр лишається.
sealed class FilmEvent extends ChatEvent {
  const FilmEvent(this.take);

  final int take;
}

/// Перший кадр уже є в каналі `Texture`.
final class FilmShown extends FilmEvent {
  const FilmShown(
    super.take, {
    required this.width,
    required this.height,
    required this.length,
    required this.loud,
  });

  /// Розмір кадру.
  final int width;
  final int height;

  /// Мілісекунд.
  final int length;

  /// Разом із кадрами йде й звук: у самого відео його може й не бути.
  final bool loud;
}

/// Звуку немає де грати; кадри йдуть.
final class FilmMuted extends FilmEvent {
  const FilmMuted(super.take);
}

/// Байти не встигають: грати знову з місця [at], щоб звук не втік.
final class FilmStalled extends FilmEvent {
  const FilmStalled(super.take, this.at);

  final int at;
}

/// Зазвучало інше.
final class FilmStopped extends FilmEvent {
  const FilmStopped(super.take);
}

final class FilmOver extends FilmEvent {
  const FilmOver(super.take, [this.trouble]);

  /// `null` — дограло до кінця.
  final PlayTrouble? trouble;
}

/// Голосове.
sealed class VoiceEvent extends ChatEvent {
  const VoiceEvent(this.chat, this.id, this.at);

  final int chat;
  final int id;

  /// Місце, мілісекунд від початку.
  final int at;
}

/// Заграло. Далі час рахує екран.
final class VoicePlaying extends VoiceEvent {
  const VoicePlaying(super.chat, super.id, super.at, this.speed);

  final VoiceSpeed speed;
}

/// Замовкло; місце 0 — дограло до кінця.
final class VoiceSilent extends VoiceEvent {
  const VoiceSilent(super.chat, super.id, super.at, [this.trouble]);

  /// `null` — так і мало бути.
  final PlayTrouble? trouble;
}

/// Запис голосового. Самого звуку тут немає й не буде: він лишається в ядрі.
final class RecordChanged extends ChatEvent {
  const RecordChanged({
    required this.on,
    this.listening = false,
    this.at = 0,
    this.level = 0,
    this.trouble,
  });

  /// Записане є; ні — воно пішло, забуте чи не вдалося.
  final bool on;

  /// Мікрофон слухає; ні, хоч записане є, — він спинився сам.
  final bool listening;

  /// Скільки записано, мілісекунд.
  final int at;

  /// Гучність щойно, від 0 до [Voice.levelMax].
  final int level;
  final PlayTrouble? trouble;
}

/// Скільки займають забрані фото й файли.
final class CacheChanged extends ChatEvent {
  const CacheChanged({
    required this.used,
    required this.limit,
    this.isFull = false,
  });

  /// Байтів за видами.
  final Map<CacheKind, int> used;
  final CacheLimit limit;

  /// У сховищі бракує місця: нове показуємо, але не лишаємо.
  final bool isFull;
}

/// Фото чатів і людей.
sealed class FaceEvent extends ChatEvent {
  const FaceEvent();

  /// Чиє.
  int get chat;
}

/// Фото з номером [photo].
final class FaceArrived extends FaceEvent {
  const FaceArrived(this.chat, this.photo, this.pixels);

  @override
  final int chat;
  final int photo;
  final Pixels pixels;
}

/// Фото не буде.
final class FaceFailed extends FaceEvent {
  const FaceFailed(this.chat, this.trouble);

  @override
  final int chat;
  final FileTrouble trouble;
}

/// Файли, які людина вибирає для надсилання. Чату в них ще немає.
sealed class PickEvent extends ChatEvent {
  const PickEvent();
}

/// Файл вибрано. Ні шляху, ні вмісту UI не бачить.
final class FilePicked extends PickEvent {
  const FilePicked({
    required this.name,
    required this.size,
    this.picture = false,
    this.length = 0,
    this.raw = false,
    this.place = 0,
    this.count = 1,
  });

  /// Котрий із вибраних, від 0.
  final int place;

  /// Скільки їх усього: надсилати можна, коли прийшли всі.
  final int count;

  final String name;

  /// Байтів.
  final int size;

  /// Схожий на фото: далі прийде [PickedPicture]. У відео це його перший кадр, але спершу — ще одне
  /// [FilePicked]: із тривалістю або з тим, що показати його не вийде.
  final bool picture;

  /// Скільки триває відео, секунд; 0 — не відео.
  final int length;

  /// Відео чи фото, яке піде лише файлом, з усім, що дописала камера.
  final bool raw;
}

/// Вибрана картинка.
final class PickedPicture extends PickEvent {
  const PickedPicture(this.pixels, {this.place = 0});

  /// Котрого з вибраних.
  final int place;

  /// `null` — це все ж не фото: надіслати можна лише файлом.
  final Pixels? pixels;
}

/// Вибране фото без правок і великим — для редактора; `null` — показати нічого.
final class OriginShown extends PickEvent {
  const OriginShown(this.place, this.pixels);

  final int place;
  final Pixels? pixels;
}

/// Нічого не вибрано, або вибраного вже немає.
final class FileNotPicked extends PickEvent {
  const FileNotPicked(this.trouble);

  final FileTrouble trouble;
}

/// Подія дзвінків.
sealed class CallEvent extends CoreEvent {
  const CallEvent();
}

/// Дзвінок змінився.
final class CallChanged extends CallEvent {
  const CallChanged(this.call);

  final Call call;
}

/// Розмір кадрів камери. Самі кадри малює `Texture`: у купу Dart вони не потрапляють.
final class CallFrameChanged extends CallEvent {
  const CallFrameChanged({
    required this.ours,
    required this.width,
    required this.height,
  });

  /// Своя камера чи співрозмовник.
  final bool ours;
  final int width;
  final int height;
}

/// Дзвінок під час блокування.
final class CallCoveredChanged extends CallEvent {
  const CallCoveredChanged(this.call);

  final CoveredCall call;
}

/// Чи можна з'єднуватись із контактами напряму: те, що діє.
final class CallDirectChanged extends CallEvent {
  const CallDirectChanged({required this.direct});

  final bool direct;
}

/// Подія екрана безпеки. Чи є паролі-примуси, резервний чи прихований профіль, ядро саме не каже:
/// лише у відповідь на дію з поточним паролем (інваріант 6, `ARCHITECTURE.md` §1.14).
sealed class GuardEvent extends CoreEvent {
  const GuardEvent();
}

/// Відповідь на дію з паролем. Про успіх ядро каже вже свіжому процесу, і той починає з неї.
sealed class GuardAnswer extends GuardEvent {
  const GuardAnswer();
}

final class GuardSucceeded extends GuardAnswer {
  const GuardSucceeded(this.deed, {this.oldLeft = false});

  final GuardDeed deed;

  /// Старі ключі на диску не перезаписано: вони відкриваються тим, чим відкривались.
  final bool oldLeft;
}

/// Не зроблено, і нічого не змінилось.
final class GuardRefused extends GuardAnswer {
  const GuardRefused(this.reason, {this.wait = Duration.zero});

  final GuardFailure reason;

  /// Скільки чекати до наступної спроби.
  final Duration wait;
}

/// Резервний акаунт змінився.
final class ReserveChanged extends GuardEvent {
  const ReserveChanged(this.name);

  /// Ім'я власника; `null` — у нього ще не ввійшли або звідси його не видно.
  final String? name;
}

/// Акаунти профілю.
sealed class AccountsEvent extends CoreEvent {
  const AccountsEvent();
}

/// Список акаунтів. Замінює попередній.
final class AccountsChanged extends AccountsEvent {
  const AccountsChanged(
    this.rows, {
    required this.shown,
    this.entering = Entering.nobody,
    this.full = false,
  });

  final List<AccountRow> rows;

  /// Номер того, що на екрані; під час входу такого в списку немає.
  final int shown;
  final Entering entering;

  /// Більше не додати.
  final bool full;
}

/// На екрані інший акаунт. Усе, що було сказано про попередній, забути, а тоді —
/// [CoreClient.accountArrived].
final class AccountSwitched extends AccountsEvent {
  const AccountSwitched();
}

final class AccountNotice extends AccountsEvent {
  const AccountNotice(this.what, {this.name = ''});

  final AccountTrouble what;

  /// Ім'я власника; порожнє — невідоме.
  final String name;
}

/// Після скількох невдалих спроб поспіль усе стирається: те, що діє; 0 — ніколи.
final class EraseAfterChanged extends GuardEvent {
  const EraseAfterChanged(this.times);

  final int times;
}

/// Пристрої акаунта. Замінює попередній список.
final class DevicesChanged extends GuardEvent {
  const DevicesChanged(this.devices);

  final List<Device> devices;
}

final class DevicesRefused extends GuardEvent {
  const DevicesRefused(this.reason, {this.wait = Duration.zero});

  final DeviceFailure reason;

  /// Скільки просить чекати сервер.
  final Duration wait;
}

/// Хмарний пароль акаунта.
final class TwoFactorChanged extends GuardEvent {
  const TwoFactorChanged({required this.missing, required this.remind});

  /// Його немає.
  final bool missing;

  /// Нагадати про це зараз.
  final bool remind;
}

/// Проксі й сповіщення профілю.
sealed class SystemEvent extends CoreEvent {
  const SystemEvent();
}

/// Записаний проксі: те, що діє.
final class ProxyChanged extends SystemEvent {
  const ProxyChanged(this.saved, {this.failure});

  /// `null` — його немає.
  final ProxyServer? saved;

  /// Чому останню зміну не записано; `null` — записано.
  final ProxyFailure? failure;
}

/// Які сповіщення показуються: те, що діє.
final class NotifyChanged extends SystemEvent {
  const NotifyChanged(this.mode);

  final NotifyMode mode;
}

/// Чи забираються файли без натиску: те, що діє.
final class AutoloadChanged extends SystemEvent {
  const AutoloadChanged({required this.on});

  final bool on;
}

/// Приватність акаунта на екрані.
final class PrivacyChanged extends SystemEvent {
  const PrivacyChanged(this.now, {this.failure});

  /// `null` — ще не відома.
  final AccountPrivacy? now;

  /// Чому прохання не виконано; `null` — виконано.
  final PrivacyFailure? failure;
}

/// Чип цього комп'ютера. Приходить після [SetupScreen]: відповідає він не одразу.
final class ChipChanged extends CoreEvent {
  const ChipChanged({this.minPasswordChars, this.places = 0});

  /// Найменша довжина пароля прив'язаного сховища; `null` — прив'язати не вийде.
  final int? minPasswordChars;

  /// Скільки місць у ньому займають сховища Kilogram.
  final int places;

  bool get canBind => minPasswordChars != null;
}

/// Яку тему вибрала людина.
enum ThemeChoice { system, light, dark }

/// Вибір теми, який діє: живе у профілі, тож відомий лише відкритому.
final class ThemeChanged extends CoreEvent {
  const ThemeChanged(this.theme);

  final ThemeChoice theme;
}

/// Чи просить система темне; доти, доки не сказала, — світле.
final class SystemThemeChanged extends CoreEvent {
  const SystemThemeChanged({required this.dark});

  final bool dark;
}

/// Що людина вимкнула з руху: живе у профілі, тож приходить раніше за його екран.
final class MotionChanged extends CoreEvent {
  const MotionChanged(this.off);

  final MotionOff off;
}

/// Чи просить система менше руху; доти, доки не сказала, — ні. Діє й на екрані блокування.
final class CalmChanged extends CoreEvent {
  const CalmChanged({required this.calm});

  final bool calm;
}

/// Кольори екрана блокування. Перший раз — ще до будь-якого екрана.
final class LockLookChanged extends CoreEvent {
  const LockLookChanged(this.record, this.cells);

  /// Порожній — стандартні.
  final List<int> record;

  /// Перевірений дизайн числами; порожньо — стандартний.
  final List<int> cells;
}

/// Про дизайн відкритого профілю.
sealed class DesignEvent extends CoreEvent {
  const DesignEvent();
}

/// Дизайн, що діє. Перший раз — ще до [SessionScreen].
final class DesignChanged extends DesignEvent {
  const DesignChanged(this.state, this.file, {this.left = Duration.zero});

  final DesignState state;
  final DesignFile file;

  /// Скільки ще триває проба.
  final Duration left;
}

/// Що показала перевірка дизайну, який дала людина.
final class DesignChecked extends DesignEvent {
  const DesignChecked(this.file);

  final DesignFile file;
}

/// Файла дизайну не буде.
final class DesignNotPicked extends DesignEvent {
  const DesignNotPicked(this.trouble);

  final FileTrouble trouble;
}

/// Нотатка живої перевірки, як її віддало ядро (`dev/note_panel.dart`).
final class NoteChanged extends CoreEvent {
  const NoteChanged(this.text);

  final String text;
}

/// Скільки сховища вже створено.
final class SetupProgress extends CoreEvent {
  const SetupProgress(this.fraction);

  /// Від 0 до 1.
  final double fraction;
}

/// Сховище не створено; екран той самий.
final class SetupFailed extends CoreEvent {
  const SetupFailed(this.reason);

  final SetupFailure reason;
}

enum SetupFailure {
  /// Ядро рахує символи після нормалізації, тож може не погодитися з підрахунком у полі.
  passwordTooShort,
  passwordTooLong,

  /// Символ, якого не ввести на іншій клавіатурі (`PasswordError::Forbidden`).
  passwordForbidden,
  noSpace,

  /// Чип не відповів.
  chip,
  chipFull,

  /// Решта — без подробиць (інваріант 8).
  other,
}

/// Спроба входу не вдалася; екран той самий.
final class UnlockFailed extends CoreEvent {
  const UnlockFailed(this.reason, {this.wait = Duration.zero});

  final UnlockFailure reason;

  /// Скільки чекати до наступної спроби; нуль — можна одразу. Відлік у UI — лише показ:
  /// затримку тримає ядро.
  final Duration wait;
}

enum UnlockFailure {
  wrongPassword,

  /// Зарано: пароля ядро не перевіряло.
  tooEarly,
  damaged,
  newer,

  /// Чип не відповідає: можна пробувати ще.
  chip,

  /// Чип відповів, що ключа цього сховища в ньому немає: лишається [CoreClient.startOver].
  chipGone,

  /// Решта — без подробиць (інваріант 8).
  other,
}
