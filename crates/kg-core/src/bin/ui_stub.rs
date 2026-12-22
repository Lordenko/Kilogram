//! Заглушка UI для живих перевірок: робить, що їй скажуть рядками через сокет `KG_DEV_STUB`, і
//! розповідає рядками, що сказало ядро. Той самий протокол і той самий вхід, що й у справжнього
//! UI.
#![forbid(unsafe_code)]

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use kg_ipc::{BUILD, Heap, Receiver, Step, ToCore, ToUi};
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
    let path = std::env::var_os("KG_DEV_STUB").ok_or(io::ErrorKind::NotFound)?;
    let mut control = UnixStream::connect(path)?;
    writeln!(control, "ui {}", std::process::id())?;
    let hello = ToCore::Hello { build: BUILD }.frame();
    core.write_all(&hello.map_err(io::Error::other)?)?;

    let mut told = control.try_clone()?;
    let mut from_core = core.try_clone()?;
    // Ядро закрило канал — процесу нема чого робити, хоч головний потік і чекає на команди.
    std::thread::spawn(move || {
        let _ = tell(&mut from_core, &mut told);
        std::process::exit(0);
    });

    for line in BufReader::new(control).lines() {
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
            "strict" => ToCore::SetLock {
                strict: true,
                panic_erases: false,
            },
            "note" => ToCore::PutNote(rest),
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
                suggested, sizes, ..
            } => writeln!(told, "setup {suggested} {sizes:?}")?,
            ToUi::Locked { wait_ms } => writeln!(told, "locked {wait_ms}")?,
            ToUi::Session {
                failed_before,
                strict,
                ..
            } => writeln!(told, "session {failed_before} {strict}")?,
            ToUi::Progress { done, total } => writeln!(told, "progress {done} {total}")?,
            ToUi::Refused { why, wait_ms } => writeln!(told, "refused {why:?} {wait_ms}")?,
            ToUi::Note(text) => writeln!(told, "note {text}")?,
        }
    }
    Ok(())
}
