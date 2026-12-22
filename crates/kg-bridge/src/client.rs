//! Канал до ядра: окремий потік читає, команди пишуться з потоку Dart.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use kg_ipc::{BUILD, Heap, LockPrefs, Receiver, Refusal, Status, Step, ToCore, ToUi};
use kg_platform_linux::claim_core_socket;

use crate::api::{
    FromCore, LockInfo, LockSettingsInfo, ProgressInfo, RefusedInfo, RefusedWhy, SessionInfo,
    SetupInfo, WarningsInfo,
};
use crate::frb_generated::StreamSink;

static CORE: OnceLock<UnixStream> = OnceLock::new();
static CLAIMED: AtomicBool = AtomicBool::new(false);

/// Усе, що пішло не так, — те саме для Dart: потік закінчився. `sink` закриває його в `Drop`.
pub(crate) fn connect(fd: i32, sink: StreamSink<FromCore>) {
    if CLAIMED.swap(true, Ordering::SeqCst) {
        return;
    }
    // SAFETY: номер дав runner, який забрав його з `KG_IPC_FD` і більше ним не користується, а
    // `CLAIMED` не дає взяти той самий дескриптор удруге.
    let Ok(socket) = (unsafe { claim_core_socket(fd) }) else {
        return;
    };
    let from_core = UnixStream::from(socket);
    let Ok(to_core) = from_core.try_clone() else {
        return;
    };
    if CORE.set(to_core).is_err() {
        return;
    }
    send(&ToCore::Hello { build: BUILD });
    let reader = std::thread::Builder::new().name("kg-bridge".into());
    // Не запустився — `sink` зникає разом із замиканням, і потік у Dart закінчується.
    let _ = reader.spawn(move || forward(from_core, &sink));
}

/// `false` — повідомлення завелике, ядро його не побачить і не відповість. Помилка запису — ядра
/// немає; про це скаже кінець потоку.
pub(crate) fn send(message: &ToCore<'_>) -> bool {
    let Ok(frame) = message.frame() else {
        return false;
    };
    if let Some(mut core) = CORE.get() {
        let _ = core.write_all(&frame);
    }
    true
}

fn forward(mut core: UnixStream, sink: &StreamSink<FromCore>) {
    let mut receiver = Receiver::new(Heap(ToUi::limit));
    while let Ok(Step::Frame(kind, body)) = receiver.read(&mut core) {
        let Ok(message) = ToUi::decode(kind, &body) else {
            return;
        };
        if sink.add(show(message)).is_err() {
            return;
        }
    }
}

/// `Default` на самому типі генератор перетворив би на ще одну функцію мосту.
const EMPTY: FromCore = FromCore {
    setup: None,
    lock: None,
    session: None,
    progress: None,
    refused: None,
    lock_settings: None,
    warnings: None,
    note: None,
};

fn show(message: ToUi) -> FromCore {
    let mut event = EMPTY;
    match message {
        ToUi::Setup {
            min_chars,
            suggested,
            sizes,
        } => {
            event.setup = Some(SetupInfo {
                min_chars,
                suggested,
                sizes,
            });
        }
        ToUi::Locked { wait_ms } => event.lock = Some(LockInfo { wait_ms }),
        ToUi::Session {
            failed_before,
            erase_after_lost,
            lock,
            status,
        } => {
            event.session = Some(SessionInfo {
                failed_before,
                erase_after_lost,
                lock: lock_settings(lock),
                warnings: warnings(status),
            });
        }
        ToUi::Progress { done, total } => event.progress = Some(ProgressInfo { done, total }),
        ToUi::Refused { why, wait_ms } => {
            event.refused = Some(RefusedInfo {
                why: refused(why),
                wait_ms,
            });
        }
        ToUi::LockSettings(prefs) => event.lock_settings = Some(lock_settings(prefs)),
        ToUi::Status(status) => event.warnings = Some(warnings(status)),
        #[cfg(feature = "dev")]
        ToUi::Note(text) => event.note = Some(text),
    }
    event
}

const fn lock_settings(prefs: LockPrefs) -> LockSettingsInfo {
    LockSettingsInfo {
        strict: prefs.strict,
        panic_erases: prefs.panic_erases,
        on_blur: prefs.on_blur,
        idle_minutes: prefs.idle_minutes,
    }
}

const fn warnings(status: Status) -> WarningsInfo {
    WarningsInfo {
        replaceable: status.replaceable,
        weaker_memory: status.weaker_memory,
        shared_parent: status.shared_parent,
        weaker_sandbox: status.weaker_sandbox,
        lock_unseen: status.lock_unseen,
        sleep_unheld: status.sleep_unheld,
    }
}

const fn refused(why: Refusal) -> RefusedWhy {
    match why {
        Refusal::WrongPassword => RefusedWhy::WrongPassword,
        Refusal::TooEarly => RefusedWhy::TooEarly,
        Refusal::TooShort => RefusedWhy::TooShort,
        Refusal::TooLong => RefusedWhy::TooLong,
        Refusal::Forbidden => RefusedWhy::Forbidden,
        Refusal::Damaged => RefusedWhy::Damaged,
        Refusal::Newer => RefusedWhy::Newer,
        Refusal::RolledBack => RefusedWhy::RolledBack,
        Refusal::NoSpace => RefusedWhy::NoSpace,
        Refusal::Failed => RefusedWhy::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_that_does_not_fit_is_reported() {
        let long = "я".repeat(kg_ipc::PASSWORD_MAX / 2 + 1);
        let unlock = |password| send(&ToCore::Unlock { password });
        assert!(!unlock(&long));
        assert!(!send(&ToCore::Create {
            gib: 2,
            password: &long
        }));
        assert!(unlock("коротший"));
    }
}
