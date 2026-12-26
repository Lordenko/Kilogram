//! Підставний сервер Telegram для живих перевірок: слухає лише на петлі, акаунт і чати вигадані.
//! Ядро з `KG_DEV_SERVER` ходить до нього замість Telegram.
//!
//! Керують ним рядками на вході, про почуте він розповідає рядками на виході; виконавши команду,
//! каже `done`, а незрозумілу — `what?`. Чого в ньому
//! немає: перевірок, якими справжній сервер захищається від клієнта, і справжнього обміну
//! ключами — ключ ядро називає саме. Код входу — `12345`.
//!
//! Акаунтів три, і котрий це, каже остання цифра номера телефону. Команда про другий і третій
//! починається з `@1 ` і `@2 `, як-от `@1 say 5 привіт`.
//!
//! - `say <чат> <текст>` — нове повідомлення; `miss` — те, про яке ядру не сказали;
//! - `edit <чат> <номер> <текст>`, `remove <чат> <номер>`, `seen <чат> <номер>` — змінено,
//!   видалено, прочитано співрозмовником;
//! - `photo <чат> <де> <ширина>x<висота> <шлях>`, `file <чат> <де> 0 <шлях>` — повідомлення з
//!   файлом; `<де>` — датацентр або `<сказаний>/<справжній>`; `once <чат> <секунди> <де> …` —
//!   одноразове фото, `viewed <чат> <номер>` — співрозмовник відкрив наше; `expire` — усі
//!   посилання на файли застаріли;
//! - `whisper <текст>` — лист у секретному чаті з «Олею», слово в `*зірочках*` — жирне;
//!   `whisper-miss` — без сповіщення, `invite <номер>` — вона запрошує в новий;
//! - `drop` — обірвати з'єднання, `mute on|off` — мовчати на запити;
//! - `refuse <запит> <код> <ім'я>` — відмовити на наступний такий запит; код 0 — обрив;
//! - `rename <чат> <назва>`; `phone <номер> <запит>` від нього — запит про дзвінок, на який треба
//!   відповісти: `reply <номер> <байти>`; `update <байти>` — оновлення, `later <байти>` — те, що
//!   буде лише в різниці;
//! - `forum <чат> <назва>` — група з темами, `topic <чат> <назва>` — нова тема, `talk <чат> <тема>
//!   <текст>` — повідомлення в ній; `hidden <чат> <текст>` — приховане; `stranger <чат> <ім'я> <назва>` — публічний канал, де нас немає;
//! - `folder <номер> <назва> <чати…>`, `drafted <чат> <тема> <текст>` — папку чи чернетку змінив
//!   інший пристрій; `types <чат> <тема>` — «Оля» набирає, `pin <чат> <номер>` — закріпила,
//!   `notice <текст>` — слово Telegram;
//! - `mention <чат> <текст>` — звертаються до нас, `love <чат> <номер> <емодзі>` — відреагували
//!   на наше; `own <чат>` — ми власник, `name <чат> <ім'я>` — публічне ім'я; запрошення в папку
//!   `friends` діє завжди й кличе в усі чати, де нас немає; `linked <чат> <адреса> <слова>` —
//!   повідомлення, у якому адреса схована під словами;
//! - `set <номер> <stickers|emoji> <added|new> <назва>` — набір, `doc <набір, 0 — GIF бота> <де>
//!   <вид> <сторони чи gif:сторони:секунди> <шлях>` — документ у ньому (каже `doc <набір> <номер>`),
//!   `kept <recent|faved|saved> <документ>` — лишив собі інший пристрій, `smile <чат> <документ>
//!   <текст>` — повідомлення, перший знак якого — власний емодзі;
//! - `buttons <чат> <текст>`, `keyboard <чат> <текст>`, `keyboard-gone <чат> <текст>` — бот і його
//!   кнопки; `commands <бот> <команда>=<опис> …`, `inline-bot <бот> <підказка>` — що він уміє;
//! - `card <чат> <адреса> <назва>` — картка посилання, `cover <де> <сторони> <шлях>` — картинка
//!   наступних; `place <чат> <широта> <довгота> [назва]`, `map <шлях>` — місце й картинка будь-якої
//!   карти; `contact <чат> <людина> <телефон> <ім'я>`;
//! - `discussed <канал> <група> <текст>` — допис з одним коментарем, `invitation <хеш> <чат>
//!   [request]` — посилання-запрошення, `keep <звідки> <текст>` — «Збережене»;
//! - `only-proxy` — казати `direct` про кожне з'єднання повз підставний MTProxy (`proxy.rs`);
//! - `too-long` — наступна різниця завелика, `revoke` — сеанс завершили з іншого пристрою.
#![forbid(unsafe_code)]

mod files;
mod friend;
mod proxy;
mod server;
mod wire;
mod world;

use std::io::{self, BufRead, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use server::Server;

type Shared = Arc<Mutex<Server>>;

/// Як часто дивитись, чи не настав час відкладеного.
const TICK: Duration = Duration::from_millis(50);

fn main() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn serve() -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    say(&format!("port {port}"));
    say(&format!("proxy-port {}", proxy::listen(port)?));
    let server = Arc::new(Mutex::new(Server::new()));
    let commands = Arc::clone(&server);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let server = Arc::clone(&server);
            std::thread::spawn(move || wire::Connection::new(stream, server).run());
        }
    });
    let clock = Arc::clone(&commands);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(TICK);
            lock(&clock).tick();
        }
    });
    for line in io::stdin().lock().lines() {
        let done = lock(&commands).command(&line?).is_some();
        // Поки цього не сказано, ядро може випередити команду (`AUDIT.md` W33).
        say(if done { "done" } else { "what?" });
    }
    Ok(())
}

fn lock(server: &Shared) -> MutexGuard<'_, Server> {
    server.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Рядок для того, хто керує.
fn say(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}
