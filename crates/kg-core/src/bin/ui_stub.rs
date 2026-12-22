//! Заглушка UI для живих перевірок: робить, що їй скажуть рядками через сокет `KG_DEV_STUB`
//! (абстрактне ім'я: на шлях у глибокому каталозі не вистачає місця), і
//! розповідає рядками, що сказало ядро. Той самий протокол і той самий вхід, що й у справжнього
//! UI.
#![forbid(unsafe_code)]

use std::io::{self, BufRead, BufReader, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::process::ExitCode;

use kg_ipc::{BUILD, Heap, LockPrefs, LoginStep, Receiver, Status, Step, ToCore, ToUi};
use kg_platform_linux::enter_child;

fn main() -> ExitCode {
    let Ok(core) = enter_child() else {
        return ExitCode::from(2);
    };
    match serve(core.into()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn serve(mut core: UnixStream) -> io::Result<()> {
    let name = std::env::var("KG_DEV_STUB").map_err(io::Error::other)?;
    let mut control = UnixStream::connect_addr(&SocketAddr::from_abstract_name(name)?)?;
    writeln!(control, "ui {}", std::process::id())?;
    let mut commands = BufReader::new(control.try_clone()?).lines();
    let first = commands.next().ok_or(io::ErrorKind::UnexpectedEof)??;
    let build = if first == "hello" { BUILD } else { !BUILD };
    let hello = ToCore::Hello { build }.frame();
    core.write_all(&hello.map_err(io::Error::other)?)?;

    let mut from_core = core.try_clone()?;
    // Ядро закрило канал — процесу нема чого робити, хоч головний потік і чекає на команди.
    std::thread::spawn(move || {
        let _ = tell(&mut from_core, &mut control);
        std::process::exit(0);
    });

    for line in commands {
        let line = line?;
        let (command, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let message = match command {
            "create" => {
                let (gib, password) = rest.split_once(' ').unwrap_or_default();
                let gib = gib.parse().unwrap_or(0);
                ToCore::Create { gib, password }
            }
            "unlock" => ToCore::Unlock { password: rest },
            "lock" => ToCore::Lock,
            "bye" => ToCore::Bye,
            // Слова через пробіл: що увімкнути; число — хвилини.
            "set" => {
                let on = |name| rest.split(' ').any(|word| word == name);
                let minutes = rest.split(' ').find_map(|word| word.parse().ok());
                ToCore::SetLock(LockPrefs {
                    strict: on("strict"),
                    panic_erases: on("panic-erases"),
                    on_blur: on("blur"),
                    idle_minutes: minutes.unwrap_or(5),
                })
            }
            "seen" => ToCore::Seen,
            "active" => ToCore::Active,
            "blurred" => ToCore::Blurred,
            "note" => ToCore::PutNote(rest),
            "start-over" => ToCore::StartOver,
            "phone" => ToCore::Phone(rest),
            "qr" => ToCore::Qr,
            "code" => ToCore::Code(rest),
            "cloud-password" => ToCore::CloudPassword(rest),
            "resend" => ToCore::Resend,
            "back" => ToCore::Back,
            "log-out" => ToCore::LogOut,
            "garbage" => {
                core.write_all(&[0xff; 64])?;
                continue;
            }
            "crash" => return Err(io::ErrorKind::Other.into()),
            _ => continue,
        };
        core.write_all(&message.frame().map_err(io::Error::other)?)?;
    }
    Ok(())
}

fn tell(core: &mut UnixStream, told: &mut UnixStream) -> io::Result<()> {
    let mut receiver = Receiver::new(Heap(ToUi::limit));
    while let Step::Frame(kind, body) = receiver.read(core).map_err(io::Error::other)? {
        match ToUi::decode(kind, &body).map_err(io::Error::other)? {
            ToUi::Setup {
                suggested,
                header_left,
                sizes,
                ..
            } => {
                writeln!(told, "setup {suggested} {sizes:?}")?;
                left(told, header_left)?;
            }
            ToUi::Locked {
                wait_ms,
                dead,
                not_erased,
            } => {
                writeln!(told, "locked {wait_ms}{}", if dead { " dead" } else { "" })?;
                left(told, not_erased)?;
            }
            ToUi::Link(link) => writeln!(told, "link {link:?}")?,
            ToUi::Login(step) => match step {
                LoginStep::Phone => writeln!(told, "login phone")?,
                LoginStep::Qr { side, modules } => {
                    let hex: String = modules.iter().map(|b| format!("{b:02x}")).collect();
                    writeln!(told, "login qr {side} {hex}")?;
                }
                LoginStep::Code { via, digits, .. } => {
                    writeln!(told, "login code {via:?} {digits}")?;
                }
                LoginStep::Password { .. } => writeln!(told, "login password")?,
            },
            ToUi::LoginRefused { why, wait } => writeln!(told, "login-refused {why:?} {wait}")?,
            ToUi::Account(name) => writeln!(told, "account {name}")?,
            ToUi::Session {
                failed_before,
                lock,
                status,
                ..
            } => {
                writeln!(told, "session {failed_before} {}", lock.strict)?;
                warnings(told, status)?;
            }
            ToUi::Progress { done, total } => writeln!(told, "progress {done} {total}")?,
            ToUi::Refused { why, wait_ms } => writeln!(told, "refused {why:?} {wait_ms}")?,
            ToUi::LockSettings(LockPrefs {
                strict,
                panic_erases,
                on_blur,
                idle_minutes,
            }) => writeln!(
                told,
                "settings {strict} {panic_erases} {on_blur} {idle_minutes}"
            )?,
            ToUi::Status(status) => warnings(told, status)?,
            ToUi::Note(text) => writeln!(told, "note {text}")?,
        }
    }
    Ok(())
}

fn left(told: &mut UnixStream, something: bool) -> io::Result<()> {
    if something {
        writeln!(told, "left")
    } else {
        Ok(())
    }
}

fn warnings(told: &mut UnixStream, status: Status) -> io::Result<()> {
    let Status {
        lock_unseen,
        sleep_unheld,
        ..
    } = status;
    writeln!(told, "status {lock_unseen} {sleep_unheld}")
}
