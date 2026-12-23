//! Вибір файла через портал робочого столу (`org.freedesktop.portal.FileChooser`) і адреса сайту
//! для браузера (`org.freedesktop.portal.OpenURI`).
//!
//! Діалог просить ядро, а не UI: UI-процес у пісочниці й недовірений (інваріант 17), і
//! зламаний UI назвав би шляхом будь-який файл. Тут шлях називає лише портал, тобто людина.
//!
//! - Відповідь (`Request.Response`) приймається лише від власника `org.freedesktop.portal.Desktop`,
//!   якого ми кликали, і лише за шляхом нашого запиту; зміна власника —
//!   [`PortalError::OwnerChanged`].
//! - Адресно писати нам може будь-хто на шині: чуже ігнорується, а [`FileDialog::poll`]
//!   обробляє не більше [`MAX_PER_POLL`] повідомлень за раз (`AUDIT.md` P8).
//! - Запропоноване ім'я файла вигадала чужа людина — [`safe_file_name`].
//! - Адресу теж вигадала чужа людина: портал запустив би за нею будь-яку програму, тож далі `http`
//!   й `https` не йде нічого.

#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::ffi::OsString;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::io::Errno;
use rustix::process::geteuid;

use crate::dbus::conn::{BUS_NAME, BusError, Connection, Received};
use crate::dbus::wire::{Kind, Message, NO_REPLY_EXPECTED, Type, Value};
use crate::logind::MAX_PER_POLL;

pub(crate) const PORTAL: &str = "org.freedesktop.portal.Desktop";
pub(crate) const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const OPEN_URI: &str = "org.freedesktop.portal.OpenURI";
const REQUEST: &str = "org.freedesktop.portal.Request";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// Скільки чекати на кожен крок: автентифікацію, запуск порталу, його відповідь на виклик.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(5);

/// Найдовше запропоноване ім'я в байтах: межа файлових систем — 255, решта — на « (1)» чи
/// тимчасовий суфікс того, хто пише.
const MAX_NAME: usize = 200;

/// Довше після останньої крапки — вже не розширення, а частина імені.
const MAX_EXTENSION: usize = 16;

/// Чого хочемо від людини.
#[derive(Clone, Copy)]
pub enum FileRequest<'a> {
    /// Файл, щоб прочитати; `many` — чи можна вибрати кілька.
    Open { title: &'a str, many: bool },
    /// Місце, куди записати; `name` — запропоноване ім'я файла, його чистить
    /// [`safe_file_name`].
    Save { title: &'a str, name: &'a str },
    /// Сайт, який треба відкрити в браузері.
    Link { url: &'a str },
}

/// Чим скінчився діалог.
#[derive(Clone, PartialEq, Eq)]
pub enum FileChoice {
    /// Абсолютні шляхи, які вибрала людина; хоча б один, а кілька — лише якщо їх просили.
    Chosen(Vec<PathBuf>),
    /// Діалог закрито без вибору.
    Cancelled,
    /// Сайт відкрито.
    Opened,
}

/// Без шляху: він описав би користувача в журналі (інваріант 8).
impl fmt::Debug for FileChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Chosen(_) => "Chosen(..)",
            Self::Cancelled => "Cancelled",
            Self::Opened => "Opened",
        })
    }
}

/// Чому діалогу немає чи він обірвався.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PortalError {
    /// Сесійної шини чи порталу на ній немає, і запустити його шина не може.
    Unavailable,
    /// Власник `org.freedesktop.portal.Desktop` змінився: діалог зник разом із ним.
    OwnerChanged,
    /// Сокет сесійної шини слухає інший користувач.
    NotOurs,
    /// Помилка з'єднання чи протоколу; [`BusError::Call`] — портал відмовив у діалозі.
    Bus(BusError),
    /// Відповідь порталу — не локальні файли, яких просили.
    BadAnswer,
    /// Адреса — не сайт.
    BadAddress,
}

impl fmt::Display for PortalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("desktop portal is not available"),
            Self::OwnerChanged => f.write_str("desktop portal owner changed"),
            Self::NotOurs => f.write_str("session bus socket belongs to another user"),
            Self::Bus(e) => e.fmt(f),
            Self::BadAnswer => f.write_str("unexpected answer from the desktop portal"),
            Self::BadAddress => f.write_str("not an address of a site"),
        }
    }
}

impl std::error::Error for PortalError {}

impl PortalError {
    /// Чи може та сама розмова вдатись згодом. Повільний портал на старті сесії — не відповідь; а
    /// що порталу немає чи він такого не вміє, вже сказано.
    #[must_use]
    pub const fn may_pass(self) -> bool {
        match self {
            Self::OwnerChanged => true,
            Self::Bus(error) => !matches!(error, BusError::Call | BusError::Auth),
            Self::Unavailable | Self::NotOurs | Self::BadAnswer | Self::BadAddress => false,
        }
    }
}

impl From<BusError> for PortalError {
    fn from(e: BusError) -> Self {
        Self::Bus(e)
    }
}

/// Сокет сесійної шини користувача, від чийого імені працює процес.
#[must_use]
pub fn session_bus() -> PathBuf {
    format!("/run/user/{}/bus", geteuid().as_raw()).into()
}

/// Відкритий діалог. Дескриптор ([`AsFd`]) стає читабельним, коли є що обробити, — тоді
/// [`Self::poll`]. `Drop` без відповіді закриває діалог.
pub struct FileDialog {
    conn: Connection,
    owner: String,
    /// Шлях об'єкта `Request` нашого діалогу.
    handle: String,
    /// Діалогу вже немає: відповідь прийшла чи портал зник.
    over: bool,
    wants: Wants,
}

/// Без буферів з'єднання: у них — шлях із відповіді порталу.
impl fmt::Debug for FileDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileDialog")
            .field("over", &self.over)
            .finish_non_exhaustive()
    }
}

impl FileDialog {
    /// Просить діалог на сесійній шині користувача. Чекає на шину й портал (кожен крок — до
    /// кількох секунд), тож не з головного потоку. `DBUS_SESSION_BUS_ADDRESS` не читає:
    /// середовище міг підставити той, хто запустив ядро.
    pub fn open(request: &FileRequest<'_>) -> Result<Self, PortalError> {
        Self::open_at(&session_bus(), request)
    }

    /// Те саме на шині за шляхом сокета: для тестів із приватним `dbus-daemon`.
    pub fn open_at(bus: &Path, request: &FileRequest<'_>) -> Result<Self, PortalError> {
        if matches!(request, FileRequest::Link { url } if !is_site(url)) {
            return Err(PortalError::BadAddress);
        }
        let (mut conn, owner) = connect(bus)?;
        let token = random_token()?;
        let handle = request_path(conn.unique_name(), &token);
        // До виклику: відповідь може прийти раніше, ніж ми дізнаємось шлях із нього.
        subscribe(&mut conn, &handle)?;
        // Діалог є вже з моменту виклику: збій нижче закриє його через `Drop`.
        let mut dialog = Self {
            conn,
            owner,
            handle,
            over: false,
            wants: Wants::of(request),
        };
        let (interface, member, body) = portal_call(request, &token);
        // Кличемо того самого власника, від якого чекаємо відповідь, а не ім'я.
        let reply = dialog.conn.call(
            Message::method_call(&dialog.owner, PORTAL_PATH, interface, member, body),
            &dialog.owner,
            TIMEOUT,
        )?;
        let [Value::Path(actual)] = reply.message.body.as_slice() else {
            return Err(BusError::Unexpected.into());
        };
        // Портал до версії 0.9 вигадує шлях сам.
        if *actual != dialog.handle {
            dialog.handle.clone_from(actual);
            subscribe(&mut dialog.conn, actual)?;
        }
        Ok(dialog)
    }

    /// Обробляє те, що вже прийшло, без очікування; `None` — людина ще вибирає. Відповідь —
    /// одна: після неї чи після помилки діалогу немає, і значення слід кинути.
    pub fn poll(&mut self) -> Result<Option<FileChoice>, PortalError> {
        for _ in 0..MAX_PER_POLL {
            let Some(r) = self.conn.receive()? else {
                return Ok(None);
            };
            if self.over {
                continue;
            }
            if let Some(answer) = judge(&r.message, &self.owner, &self.handle, self.wants) {
                self.over = true;
                return answer.map(Some);
            }
        }
        Ok(None)
    }

    /// Чи лишилось у буфері готове до обробки: тоді [`Self::poll`] треба кликати знову, не
    /// чекаючи, поки дескриптор стане читабельним. Після [`Self::open`] — теж: відповідь могла
    /// прийти ще під час виклику.
    pub fn has_buffered(&self) -> bool {
        self.conn.has_buffered()
    }
}

impl AsFd for FileDialog {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }
}

impl Drop for FileDialog {
    fn drop(&mut self) {
        if self.over {
            return;
        }
        let mut close = Message::method_call(&self.owner, &self.handle, REQUEST, "Close", vec![]);
        close.flags = NO_REPLY_EXPECTED;
        // Не вийшло — з'єднання вже немає, а без нього портал закриває діалог сам.
        let _ = self.conn.send(close, &[]);
    }
}

/// Якої відповіді чекати.
#[derive(Clone, Copy)]
enum Wants {
    File,
    Files,
    /// Просили не файл, а відкрити сайт.
    Site,
}

impl Wants {
    const fn of(request: &FileRequest<'_>) -> Self {
        match request {
            FileRequest::Open { many: true, .. } => Self::Files,
            FileRequest::Open { .. } | FileRequest::Save { .. } => Self::File,
            FileRequest::Link { .. } => Self::Site,
        }
    }
}

/// Що означає повідомлення для діалогу `handle` порталу `owner`; `None` — не про нас.
fn judge(
    m: &Message,
    owner: &str,
    handle: &str,
    wants: Wants,
) -> Option<Result<FileChoice, PortalError>> {
    if m.kind != Kind::Signal {
        return None;
    }
    if owner_changed(m, owner) {
        return Some(Err(PortalError::OwnerChanged));
    }
    // Підписка вже фільтрує, але сигнал можна надіслати й адресно, повз неї.
    if m.sender() != Some(owner)
        || m.path() != Some(handle)
        || m.interface() != Some(REQUEST)
        || m.member() != Some("Response")
    {
        return None;
    }
    Some(match wants {
        Wants::Site => opened(&m.body),
        Wants::File => answer(&m.body, false),
        Wants::Files => answer(&m.body, true),
    })
}

/// Те саме для сайту: результатів портал не має, лише код.
fn opened(body: &[Value]) -> Result<FileChoice, PortalError> {
    match body {
        [Value::U32(0), Value::Array(..)] => Ok(FileChoice::Opened),
        [Value::U32(1), Value::Array(..)] => Ok(FileChoice::Cancelled),
        _ => Err(PortalError::BadAnswer),
    }
}

/// Адреса сайту, а не команда якійсь іншій програмі.
fn is_site(url: &str) -> bool {
    let known = |scheme: &str| {
        url.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    (known("https://") || known("http://"))
        && !url.contains(|c: char| c.is_control() || c.is_whitespace())
}

/// Тіло `Response`: код і словник результатів; `many` — чи просили кілька файлів. Відкрите заради
/// фазингу (ціль `portal_answer`).
///
/// # Errors
/// [`PortalError::BadAnswer`] — не локальні файли, або їх кілька, коли просили один.
pub fn answer(body: &[Value], many: bool) -> Result<FileChoice, PortalError> {
    let [Value::U32(code), Value::Array(_, results)] = body else {
        return Err(PortalError::BadAnswer);
    };
    match code {
        0 => {}
        // 1 — скасовано, 2 — «скінчилось інакше» (вікно закрив композитор, упав бекенд
        // порталу). Для нас це те саме: файла не вибрано. Інших кодів специфікація не має.
        1 | 2 => return Ok(FileChoice::Cancelled),
        _ => return Err(PortalError::BadAnswer),
    }
    let mut uris = results.iter().filter_map(|entry| match entry {
        Value::DictEntry(k, v) if matches!(&**k, Value::Str(k) if k == "uris") => Some(&**v),
        _ => None,
    });
    let (Some(Value::Variant(uris)), None) = (uris.next(), uris.next()) else {
        return Err(PortalError::BadAnswer);
    };
    match &**uris {
        Value::Array(_, uris) if uris.len() == 1 || (many && !uris.is_empty()) => {
            let paths = uris.iter().map(|uri| match uri {
                Value::Str(uri) => file_uri_path(uri),
                _ => None,
            });
            // Один незрозумілий — відмова від усіх: мовчки надіслати не все гірше.
            let paths = paths.collect::<Option<_>>();
            paths.map(FileChoice::Chosen).ok_or(PortalError::BadAnswer)
        }
        _ => Err(PortalError::BadAnswer),
    }
}

/// Шлях із `file://` URI (RFC 8089) — сирі байти, бо ім'я файла не мусить бути UTF-8. Хост —
/// лише порожній чи `localhost`. `None` — і для `%2F`, і для `%00`: в імені файла таких байтів
/// не буває, тож це не ім'я, а спроба видати один шлях за інший.
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let mut out = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let byte = hex(bytes.next()?)?.checked_shl(4)? | hex(bytes.next()?)?;
                if matches!(byte, 0 | b'/') {
                    return None;
                }
                byte
            }
            // Запит і фрагмент — не частина шляху, а в імені вони закодовані.
            0 | b'?' | b'#' => return None,
            b => b,
        });
    }
    Some(OsString::from_vec(out).into())
}

/// Значення шістнадцяткової цифри.
fn hex(c: u8) -> Option<u8> {
    char::from(c)
        .to_digit(16)
        .and_then(|d| u8::try_from(d).ok())
}

/// Ім'я файла, яке можна запропонувати людині: лише ім'я, а не шлях, не приховане й не
/// видає одне розширення за інше символами напрямку (`gpj.exe` після U+202E показалось би як `exe.jpg`).
/// Для імен від чужих людей.
pub fn safe_file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && !is_direction_mark(*c))
        .collect();
    let clean = clean
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end();
    match cut(clean).as_str() {
        "" => "file".into(),
        name => name.into(),
    }
}

/// Обрізає до [`MAX_NAME`] між символами. Розширення лишається: за ним людина бачить, що це, а
/// система — чим відкрити.
fn cut(name: &str) -> String {
    if name.len() <= MAX_NAME {
        return name.into();
    }
    let known = |(_, extension): &(&str, &str)| (1..=MAX_EXTENSION).contains(&extension.len());
    let (stem, dot, extension) = match name.rsplit_once('.').filter(known) {
        Some((stem, extension)) => (stem, ".", extension),
        None => (name, "", ""),
    };
    let room = MAX_NAME.saturating_sub(dot.len().saturating_add(extension.len()));
    let end = stem.floor_char_boundary(room);
    // Обрізане могло скінчитись пробілом.
    let stem = stem.get(..end).unwrap_or_default().trim_end();
    format!("{stem}{dot}{extension}")
}

/// Символи, що міняють напрямок тексту.
const fn is_direction_mark(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Інтерфейс, метод і його аргументи: вікно-власник, заголовок чи адреса, параметри. Вікна не
/// називаємо: воно належить UI-процесу, і ядро не має чим його описати.
fn portal_call(request: &FileRequest<'_>, token: &str) -> (&'static str, &'static str, Vec<Value>) {
    let mut options = vec![option("handle_token", Value::Str(token.into()))];
    let (interface, member, title) = match *request {
        FileRequest::Open { title, many } => {
            options.push(option("modal", Value::Bool(true)));
            options.push(option("multiple", Value::Bool(many)));
            (FILE_CHOOSER, "OpenFile", title)
        }
        FileRequest::Save { title, name } => {
            options.push(option("modal", Value::Bool(true)));
            options.push(option("current_name", Value::Str(safe_file_name(name))));
            (FILE_CHOOSER, "SaveFile", title)
        }
        FileRequest::Link { url } => (OPEN_URI, "OpenURI", url),
    };
    let entry = Type::DictEntry(Box::new(Type::Basic(b's')), Box::new(Type::Variant));
    let body = vec![
        Value::Str(String::new()),
        Value::Str(title.into()),
        Value::Array(entry, options),
    ];
    (interface, member, body)
}

fn option(key: &str, value: Value) -> Value {
    Value::DictEntry(
        Box::new(Value::Str(key.into())),
        Box::new(Value::Variant(Box::new(value))),
    )
}

/// Шлях запиту, який портал складе сам: `:1.42` і токен → `…/request/1_42/токен`.
fn request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("{PORTAL_PATH}/request/{sender}/{token}")
}

/// Невгадуваний токен запиту. `/dev/urandom`, бо крейта випадковості тут немає, а пул ядра ОС
/// на час роботи сесії вже засіяний.
fn random_token() -> Result<String, BusError> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| BusError::Os(e.raw_os_error().unwrap_or(Errno::IO.raw_os_error())))?;
    Ok(format!("kilogram_{:032x}", u128::from_ne_bytes(bytes)))
}

/// З'єднання з порталом на шині `bus` і унікальне ім'я його власника. Про зміну власника скаже
/// сигнал, який упізнає [`owner_changed`].
pub(crate) fn connect(bus: &Path) -> Result<(Connection, String), PortalError> {
    let mut conn = Connection::connect(bus, TIMEOUT).map_err(|e| match e {
        BusError::Os(c)
            if c == Errno::NOENT.raw_os_error() || c == Errno::CONNREFUSED.raw_os_error() =>
        {
            PortalError::Unavailable
        }
        e => PortalError::Bus(e),
    })?;
    if conn.peer_uid()? != geteuid().as_raw() {
        return Err(PortalError::NotOurs);
    }
    // Портал запускає сама шина, коли він уперше потрібен. Робимо це до підписки на зміну
    // власника, щоб його поява не виглядала підміною.
    if portal_owner(&mut conn) == Err(BusError::NoOwner) {
        let start = vec![Value::Str(PORTAL.into()), Value::U32(0)];
        match call_bus(&mut conn, "StartServiceByName", start) {
            Ok(_) => {}
            Err(BusError::Call) => return Err(PortalError::Unavailable),
            Err(e) => return Err(e.into()),
        }
    }
    // Спершу підписка, потім питання: так зміна власника між ними не загубиться.
    add_match(
        &mut conn,
        &format!(
            "type='signal',sender='{BUS_NAME}',interface='{BUS_NAME}',member='NameOwnerChanged',arg0='{PORTAL}'"
        ),
    )?;
    let owner = portal_owner(&mut conn).map_err(|e| match e {
        BusError::NoOwner => PortalError::Unavailable,
        e => PortalError::Bus(e),
    })?;
    Ok((conn, owner))
}

/// Чи каже шина, що ім'ям порталу володіє вже не `owner`.
pub(crate) fn owner_changed(m: &Message, owner: &str) -> bool {
    m.sender() == Some(BUS_NAME)
        && m.interface() == Some(BUS_NAME)
        && m.member() == Some("NameOwnerChanged")
        && matches!(
            m.body.as_slice(),
            [Value::Str(name), Value::Str(_), Value::Str(new)] if name == PORTAL && new != owner
        )
}

/// Унікальне ім'я поточного власника порталу.
fn portal_owner(conn: &mut Connection) -> Result<String, BusError> {
    let r = call_bus(conn, "GetNameOwner", vec![Value::Str(PORTAL.into())])?;
    match r.message.body.as_slice() {
        [Value::Str(owner)] => Ok(owner.clone()),
        _ => Err(BusError::Unexpected),
    }
}

/// Підписка на відповідь за шляхом запиту.
fn subscribe(conn: &mut Connection, handle: &str) -> Result<(), BusError> {
    add_match(
        conn,
        &format!(
            "type='signal',sender='{PORTAL}',interface='{REQUEST}',member='Response',path='{handle}'"
        ),
    )
}

pub(crate) fn add_match(conn: &mut Connection, rule: &str) -> Result<(), BusError> {
    call_bus(conn, "AddMatch", vec![Value::Str(rule.into())]).map(|_| ())
}

/// Виклик самої шини.
fn call_bus(conn: &mut Connection, member: &str, body: Vec<Value>) -> Result<Received, BusError> {
    conn.call(
        Message::method_call(BUS_NAME, BUS_PATH, BUS_NAME, member, body),
        BUS_NAME,
        TIMEOUT,
    )
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use super::*;
    use crate::dbus::wire::field;

    const OWNER: &str = ":1.7";
    const HANDLE: &str = "/org/freedesktop/portal/desktop/request/1_9/t";

    #[test]
    fn only_a_passing_trouble_is_worth_a_retry() {
        for error in [BusError::Timeout, BusError::Closed, BusError::NoOwner] {
            assert!(PortalError::from(error).may_pass(), "{error}");
        }
        assert!(PortalError::OwnerChanged.may_pass());
        for error in [
            PortalError::Unavailable,
            PortalError::NotOurs,
            PortalError::BadAnswer,
            BusError::Call.into(),
        ] {
            assert!(!error.may_pass(), "{error}");
        }
    }

    #[test]
    fn file_uris_become_raw_paths() {
        for (uri, path) in [
            ("file:///home/a/b.txt", &b"/home/a/b.txt"[..]),
            ("file://localhost/a", b"/a"),
            ("file:///a%20b%25", b"/a b%"),
            ("file:///%D1%84%d0%b0", "/фа".as_bytes()),
            // Не UTF-8: такі імена на диску бувають.
            ("file:///%ff%FE", b"/\xff\xfe"),
            ("file:///%3f%23", b"/?#"),
            ("file:///", b"/"),
        ] {
            let got = file_uri_path(uri).unwrap();
            assert_eq!(got.as_os_str().as_bytes(), path, "{uri}");
            assert!(got.is_absolute());
        }
    }

    #[test]
    fn foreign_and_broken_uris_are_refused() {
        for uri in [
            "",
            "file:",
            "file:/a",
            "file://",
            "file://localhost",
            "file://localhostile/a",
            "file://host/a",
            "file://user@localhost/a",
            "file://%2Fetc/passwd",
            "FILE:///a",
            "http:///a",
            "/home/a",
            " file:///a",
            "file:///a%",
            "file:///a%4",
            "file:///a%zz",
            "file:///a%+1",
            "file:///a%é",
            "file:///a%00b",
            "file:///a\0b",
            "file:///a%2Fb",
            "file:///a%2fb",
            "file:///a?q",
            "file:///a#f",
        ] {
            assert_eq!(file_uri_path(uri), None, "{uri:?}");
        }
    }

    #[test]
    fn suggested_names_are_only_names() {
        for (name, safe) in [
            ("звіт 2026.pdf", "звіт 2026.pdf"),
            ("../../etc/passwd", "etcpasswd"),
            ("/", "file"),
            ("", "file"),
            ("..", "file"),
            (" . .bashrc ", "bashrc"),
            ("\u{202E}.profile", "profile"),
            ("a\0b\nc\u{7f}\u{85}d", "abcd"),
            ("x\u{202E}gpj.exe", "xgpj.exe"),
            ("\u{061C}\u{200E}\u{200F}\u{202A}\u{2066}\u{2069}", "file"),
            ("\u{3000}a\u{a0}", "a"),
            ("a.", "a."),
        ] {
            assert_eq!(safe_file_name(name), safe, "{name:?}");
        }
    }

    #[test]
    fn long_names_are_cut_between_characters() {
        assert_eq!(safe_file_name(&"a".repeat(500)).len(), 200);
        // Символ із трьох байтів: 66 × 3 = 198, шістдесят сьомий не влазить.
        assert_eq!(safe_file_name(&"€".repeat(100)), "€".repeat(66));
        // Пробіл, що став останнім після обрізання.
        let name = format!("{} b", "a".repeat(199));
        assert_eq!(safe_file_name(&name), "a".repeat(199));
    }

    #[test]
    fn long_names_keep_their_extension() {
        let name = format!("{}.pdf", "ї".repeat(200));
        assert_eq!(safe_file_name(&name), format!("{}.pdf", "ї".repeat(98)));
        let name = format!("{} {}.pdf", "a".repeat(195), "b".repeat(50));
        assert_eq!(safe_file_name(&name), format!("{}.pdf", "a".repeat(195)));
        let longest = "e".repeat(16);
        let name = format!("{}.{longest}", "a".repeat(300));
        assert_eq!(
            safe_file_name(&name),
            format!("{}.{longest}", "a".repeat(183))
        );
        for tail in ["", "e".repeat(17).as_str()] {
            let name = format!("{}.{tail}", "a".repeat(300));
            assert_eq!(safe_file_name(&name), "a".repeat(200));
        }
    }

    fn response(sender: &str, path: &str, body: Vec<Value>) -> Message {
        let mut m = Message::signal(path, REQUEST, "Response", body);
        m.fields.push((field::SENDER, Value::Str(sender.into())));
        m
    }

    fn results(uris: Value) -> Value {
        let entry = Type::DictEntry(Box::new(Type::Basic(b's')), Box::new(Type::Variant));
        Value::Array(entry, vec![option("uris", uris)])
    }

    fn strings(uris: &[&str]) -> Value {
        let uris = uris.iter().map(|u| Value::Str((*u).into())).collect();
        Value::Array(Type::Basic(b's'), uris)
    }

    fn chosen(uris: &[&str]) -> Vec<Value> {
        vec![Value::U32(0), results(strings(uris))]
    }

    #[test]
    fn only_the_portal_answers_and_only_for_our_request() {
        let body = || chosen(&["file:///a"]);
        assert_eq!(
            judge(&response(OWNER, HANDLE, body()), OWNER, HANDLE, Wants::File),
            Some(Ok(FileChoice::Chosen(vec!["/a".into()])))
        );
        for m in [
            response(":1.8", HANDLE, body()),
            response(PORTAL, HANDLE, body()),
            response(
                OWNER,
                "/org/freedesktop/portal/desktop/request/1_9/x",
                body(),
            ),
            Message::signal(HANDLE, REQUEST, "Response", body()),
        ] {
            assert_eq!(judge(&m, OWNER, HANDLE, Wants::File), None);
        }
        let mut call = response(OWNER, HANDLE, body());
        call.kind = Kind::MethodCall;
        assert_eq!(judge(&call, OWNER, HANDLE, Wants::File), None);
    }

    #[test]
    fn only_sites_are_opened() {
        for url in ["https://example.org/a?b#c", "HTTP://example.org"] {
            assert!(is_site(url), "{url}");
        }
        for url in [
            "",
            "file:///etc/passwd",
            "mailto:a@example.org",
            "steam://run/1",
            "https:/example.org",
            "https://example.org/a b",
            "https://example.org/\n",
            " https://example.org",
        ] {
            assert!(!is_site(url), "{url:?}");
            let request = FileRequest::Link { url };
            let opened = FileDialog::open_at(Path::new("/nowhere"), &request);
            assert_eq!(opened.err(), Some(PortalError::BadAddress));
        }
        let answered = |code, results| opened(&[Value::U32(code), results]);
        let none = || strings(&[]);
        assert_eq!(answered(0, none()), Ok(FileChoice::Opened));
        assert_eq!(answered(1, none()), Ok(FileChoice::Cancelled));
        assert_eq!(answered(2, none()), Err(PortalError::BadAnswer));
        assert_eq!(opened(&[Value::U32(0)]), Err(PortalError::BadAnswer));
    }

    #[test]
    fn owner_change_is_believed_only_from_the_bus() {
        let changed = |sender: &str, name: &str, new: &str| {
            let body = vec![
                Value::Str(name.into()),
                Value::Str(OWNER.into()),
                Value::Str(new.into()),
            ];
            let mut m = Message::signal(BUS_PATH, BUS_NAME, "NameOwnerChanged", body);
            m.fields.push((field::SENDER, Value::Str(sender.into())));
            judge(&m, OWNER, HANDLE, Wants::File)
        };
        let gone = Some(Err(PortalError::OwnerChanged));
        assert_eq!(changed(BUS_NAME, PORTAL, ""), gone);
        assert_eq!(changed(BUS_NAME, PORTAL, ":1.8"), gone);
        assert_eq!(changed(BUS_NAME, PORTAL, OWNER), None);
        assert_eq!(changed(BUS_NAME, "org.example.Other", ""), None);
        assert_eq!(changed(":1.8", PORTAL, ""), None);
    }

    #[test]
    fn answers_that_are_not_one_local_file() {
        let empty = || {
            let Value::Array(t, _) = results(strings(&[])) else {
                unreachable!()
            };
            Value::Array(t, vec![])
        };
        for code in [1, 2] {
            assert_eq!(
                answer(&[Value::U32(code), empty()], false),
                Ok(FileChoice::Cancelled)
            );
        }
        let twice = || {
            let Value::Array(t, mut v) = results(strings(&["file:///a"])) else {
                unreachable!()
            };
            v.extend(v.clone());
            Value::Array(t, v)
        };
        for body in [
            vec![],
            vec![Value::U32(0)],
            vec![Value::U32(0), empty()],
            vec![Value::U32(3), empty()],
            vec![Value::U32(0), results(Value::Str("file:///a".into()))],
            vec![Value::U32(0), twice()],
            chosen(&[]),
            chosen(&["file:///a", "file:///b"]),
            chosen(&["https://example.org/a"]),
        ] {
            let many = body == chosen(&["file:///a", "file:///b"]);
            for asked in [false, true] {
                let bad = answer(&body, asked) == Err(PortalError::BadAnswer);
                assert_eq!(bad, !(many && asked), "{body:?}");
            }
        }
    }

    #[test]
    fn several_files_keep_their_order_and_one_bad_spoils_all() {
        let paths = vec!["/b".into(), "/a b".into(), "/b".into()];
        assert_eq!(
            answer(&chosen(&["file:///b", "file:///a%20b", "file:///b"]), true),
            Ok(FileChoice::Chosen(paths))
        );
        for bad in ["https://example.org/a", "file:///a%2Fb", ""] {
            assert_eq!(
                answer(&chosen(&["file:///a", bad, "file:///b"]), true),
                Err(PortalError::BadAnswer)
            );
        }
        let mixed = Value::Array(
            Type::Variant,
            vec![Value::Str("file:///a".into()), Value::U32(1)],
        );
        let body = [Value::U32(0), results(mixed)];
        assert_eq!(answer(&body, true), Err(PortalError::BadAnswer));
    }

    #[test]
    fn request_paths_follow_the_specification() {
        assert_eq!(
            request_path(":1.42", "t"),
            "/org/freedesktop/portal/desktop/request/1_42/t"
        );
        let (a, b) = (random_token().unwrap(), random_token().unwrap());
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'));
    }

    #[test]
    fn debug_shows_no_path() {
        let shown = format!("{:?}", FileChoice::Chosen(vec!["/home/secret".into()]));
        assert!(!shown.contains("secret"), "{shown}");
    }
}
