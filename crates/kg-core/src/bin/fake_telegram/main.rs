//! Підставний сервер Telegram для живих перевірок: слухає лише на петлі, акаунт і чати вигадані.
//! Ядро з `KG_DEV_SERVER` ходить до нього замість Telegram.
//!
//! Керують ним рядками на вході, про почуте він розповідає рядками на виході; виконавши команду,
//! каже `done`, а незрозумілу — `what?`. Чого в ньому
//! немає: перевірок, якими справжній сервер захищається від клієнта, і справжнього обміну
//! ключами — ключ ядро називає саме. Код входу — `12345`.
//!
//! - `say <чат> <текст>` — нове повідомлення; `miss` — те, про яке ядру не сказали;
//! - `edit <чат> <номер> <текст>`, `remove <чат> <номер>`, `seen <чат> <номер>` — змінено,
//!   видалено, прочитано співрозмовником;
//! - `photo <чат> <де> <ширина>x<висота> <шлях>`, `file <чат> <де> 0 <шлях>` — повідомлення з
//!   файлом; `<де>` — датацентр або `<сказаний>/<справжній>`; `once <чат> <секунди> <де> …` —
//!   одноразове фото, `viewed <чат> <номер>` — співрозмовник відкрив наше; `expire` — усі
//!   посилання на файли застаріли;
//! - `whisper <текст>` — лист у секретному чаті з «Олею», `whisper-miss` — без сповіщення,
//!   `invite <номер>` — вона запрошує в новий;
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
//! - `too-long` — наступна різниця завелика, `revoke` — сеанс завершили з іншого пристрою.
#![forbid(unsafe_code)]

mod files;
mod friend;
mod wire;
mod world;

use std::io::{self, BufRead, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use world::World;

type Shared = Arc<Mutex<World>>;

fn main() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn serve() -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    say(&format!("port {}", listener.local_addr()?.port()));
    let world = Arc::new(Mutex::new(World::new()));
    let commands = Arc::clone(&world);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let world = Arc::clone(&world);
            std::thread::spawn(move || wire::Connection::new(stream, world).run());
        }
    });
    for line in io::stdin().lock().lines() {
        let done = lock(&commands).command(&line?).is_some();
        // Поки цього не сказано, ядро може випередити команду (`AUDIT.md` W33).
        say(if done { "done" } else { "what?" });
    }
    Ok(())
}

fn lock(world: &Shared) -> MutexGuard<'_, World> {
    world.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Рядок для того, хто керує.
fn say(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}
