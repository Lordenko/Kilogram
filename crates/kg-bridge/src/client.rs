//! Канал до ядра: окремий потік читає, команди пишуться з потоку Dart.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use kg_ipc::{
    BUILD, CallNews, CodeVia, Heap, Link, LockPrefs, LoginRefusal, LoginStep, LookNews, Part,
    PlayNews, Receiver, Refusal, Status, Step, StudioNews, ToCore, ToUi,
};
use kg_platform_linux::{GivenReader, claim_core_socket};

use crate::pictures::Pictures;
use crate::{
    acts, calls, chats, designs, duty, films, guard, moving, panel, play, reach, scene, screens,
    studio, system, talk, warm,
};

use crate::api::{
    self, ChatRefusedInfo, FromCore, GoneInfo, LinkState, LockInfo, LockSettingsInfo, LoginInfo,
    LoginRefusedInfo, LoginRefusedWhy, LoginStepKind, ProgressInfo, RefusedInfo, RefusedWhy,
    SecretReadyInfo, SessionInfo, SetupInfo, ThemeChoice, WarningsInfo,
};
use crate::frb_generated::StreamSink;

/// Замок, бо кадр мусить піти цілим, а пишуть двоє: Dart і потік картинок.
static CORE: OnceLock<Mutex<UnixStream>> = OnceLock::new();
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
    if CORE.set(Mutex::new(to_core)).is_err() {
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
    if let Some(core) = CORE.get() {
        let mut core = core.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = core.write_all(&frame);
    }
    true
}

fn forward(core: UnixStream, sink: &StreamSink<FromCore>) {
    let mut core = GivenReader::new(core);
    let mut receiver = Receiver::new(Heap(ToUi::limit));
    let pictures = Pictures::start(sink);
    designs::start(sink);
    let stickers = sink.clone();
    moving::start(move |news| {
        let mut event = EMPTY;
        play::sticker(news, &mut event);
        let _ = stickers.add(event);
    });
    while let Ok(Step::Frame(kind, body)) = receiver.read(&mut core) {
        let Ok(message) = ToUi::decode(kind, &body) else {
            return;
        };
        if let ToUi::File(news) = message {
            pictures.hear(news);
            continue;
        }
        match &message {
            ToUi::Call(CallNews::Pictures) => {
                let Some(rings) = core.given() else {
                    return;
                };
                screens::watch(rings, sink);
                continue;
            }
            ToUi::Call(CallNews::Shown(info)) => screens::heed(info),
            ToUi::Studio(StudioNews::Lens) => {
                let Some([ring]) = core.given() else {
                    return;
                };
                screens::lens(ring, sink);
                continue;
            }
            // Останнього кадру ніхто вже не побачить.
            ToUi::Play(PlayNews::NotRecording(_) | PlayNews::Recorded { .. }) => {
                screens::lens_off();
            }
            ToUi::Play(PlayNews::Clip {
                chat,
                id,
                width,
                height,
            }) => {
                let Some([frames]) = core.given() else {
                    return;
                };
                moving::clip((*chat, *id), (*width, *height), frames);
                continue;
            }
            ToUi::Play(PlayNews::Film {
                take,
                width,
                height,
                length,
                loud,
                again,
            }) => {
                let Some([frames]) = core.given() else {
                    return;
                };
                let (take, sink) = (*take, sink.clone());
                // Спинене, доки кадри були в дорозі: канал закриється сам.
                if !films::plays(take) {
                    continue;
                }
                let lap = again.then_some(*length);
                films::start(take, (*width, *height), *loud, lap, frames, move |word| {
                    let mut event = EMPTY;
                    play::said(take, word, &mut event);
                    let _ = sink.add(event);
                });
            }
            _ => {}
        }
        if sink.add(show(message)).is_err() {
            return;
        }
    }
}

/// `Default` на самому типі генератор перетворив би на ще одну функцію мосту.
pub(crate) const EMPTY: FromCore = FromCore {
    setup: None,
    lock: None,
    session: None,
    progress: None,
    refused: None,
    lock_settings: None,
    warnings: None,
    link: None,
    login: None,
    login_refused: None,
    account: None,
    chats: None,
    chat: None,
    history: None,
    messages: None,
    gone: None,
    chat_refused: None,
    secret_ready: None,
    picture: None,
    face: None,
    once: None,
    moving: None,
    moved: None,
    picked: None,
    not_picked: None,
    cache: None,
    call: None,
    call_frame: None,
    covered_call: None,
    call_direct: None,
    talk: None,
    duty: None,
    act: None,
    reach: None,
    warm: None,
    scene: None,
    guard_done: None,
    guard_refused: None,
    reserve: None,
    accounts: None,
    switched: None,
    account_notice: None,
    erases_after: None,
    devices: None,
    device_refused: None,
    two_factor: None,
    proxy: None,
    notify: None,
    autoload: None,
    open: None,
    chip: None,
    privacy: None,
    sticker: None,
    film: None,
    voice: None,
    record: None,
    theme: None,
    system_dark: None,
    design: None,
    design_checked: None,
    design_not_picked: None,
    lock_look: None,
    panel: None,
    studio: None,
    note: None,
};

fn show(message: ToUi) -> FromCore {
    let mut event = EMPTY;
    match message {
        ToUi::Setup {
            min_chars,
            suggested,
            header_left,
            sizes,
        } => {
            event.setup = Some(SetupInfo {
                min_chars,
                suggested,
                sizes,
                header_left,
            });
        }
        ToUi::Locked {
            wait_ms,
            dead,
            not_erased,
        } => {
            event.lock = Some(LockInfo {
                wait_ms,
                dead,
                not_erased,
            });
        }
        ToUi::Session {
            failed_before,
            erase_after_lost,
            min_chars,
            lock,
            status,
        } => {
            event.session = Some(SessionInfo {
                failed_before,
                erase_after_lost,
                min_chars,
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
        ToUi::Link(link) => event.link = Some(link_state(link)),
        ToUi::Login(step) => event.login = Some(login(step)),
        ToUi::LoginRefused { why, wait } => {
            event.login_refused = Some(LoginRefusedInfo {
                why: login_refused(why),
                wait,
            });
        }
        ToUi::Account(name) => event.account = Some(name),
        ToUi::Chats(list) => event.chats = Some(chats::list(list)),
        ToUi::Chat(info) => event.chat = Some(chats::info(info)),
        ToUi::History(history) => {
            if history.part == Part::Opened {
                moving::rest();
            }
            event.history = Some(chats::history(history));
        }
        ToUi::Messages {
            chat,
            topic,
            messages,
        } => {
            event.messages = Some(chats::messages(chat, topic, messages));
        }
        ToUi::Talk(news) => event.talk = Some(talk::info(news)),
        ToUi::Warm(news) => event.warm = Some(warm::info(news)),
        ToUi::Scene(news) => event.scene = scene::info(news),
        ToUi::Duty(news) => event.duty = Some(duty::info(news)),
        ToUi::Act(news) => event.act = Some(acts::info(news)),
        ToUi::Reach(news) => event.reach = Some(reach::info(news)),
        ToUi::Panel(news) => event.panel = Some(panel::info(news)),
        ToUi::Studio(news) => {
            #[cfg(target_os = "linux")]
            if let StudioNews::Trimmed {
                place,
                part: Some(_),
            } = &news
            {
                crate::pictures::uncover(*place);
            }
            event.studio = Some(studio::info(news));
        }
        ToUi::Gone { chat, ids } => {
            moving::gone(chat, &ids);
            event.gone = Some(GoneInfo { chat, ids });
        }
        ToUi::ChatRefused {
            chat,
            why,
            wait,
            edit,
        } => {
            moving::rest();
            event.chat_refused = Some(ChatRefusedInfo {
                chat,
                why: chats::refused(why),
                wait,
                edit,
            });
        }
        ToUi::SecretReady { with, chat } => {
            event.secret_ready = Some(SecretReadyInfo { with, chat });
        }
        // Їх забирає `Pictures`.
        ToUi::File(_) => {}
        ToUi::Call(news) => match news {
            CallNews::Shown(info) => event.call = Some(calls::info(info)),
            CallNews::Covered(covered) => event.covered_call = Some(calls::covered(covered)),
            CallNews::Settings { direct } => event.call_direct = Some(direct),
            // Їх забирає `screens`.
            CallNews::Pictures => {}
        },
        ToUi::Guard(news) => guard::show(news, &mut event),
        ToUi::System(news) => system::show(news, &mut event),
        ToUi::Play(news) => play::show(news, &mut event),
        ToUi::Look(news) => match news {
            LookNews::Theme(theme) => event.theme = Some(theme_choice(theme)),
            LookNews::SystemDark(dark) => event.system_dark = Some(dark),
            news => designs::hear(news, &mut event),
        },
        #[cfg(feature = "dev")]
        ToUi::Note(text) => event.note = Some(text),
    }
    event
}

const fn theme_choice(theme: kg_ipc::ThemeChoice) -> ThemeChoice {
    match theme {
        kg_ipc::ThemeChoice::System => ThemeChoice::System,
        kg_ipc::ThemeChoice::Light => ThemeChoice::Light,
        kg_ipc::ThemeChoice::Dark => ThemeChoice::Dark,
    }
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
        keeps_old: status.keeps_old,
        soft_erase: status.soft_erase,
        secrets_lost: status.secrets_lost,
    }
}

const fn link_state(link: Link) -> LinkState {
    match link {
        Link::Off => LinkState::Off,
        Link::Connecting => LinkState::Connecting,
        Link::Online => LinkState::Online,
    }
}

fn login(step: LoginStep) -> LoginInfo {
    let mut info = LoginInfo {
        step: LoginStepKind::Phone,
        qr_side: 0,
        qr_modules: Vec::new(),
        via: api::CodeVia::App,
        digits: 0,
        resend_after: None,
        hint: String::new(),
    };
    match step {
        LoginStep::Phone => {}
        LoginStep::Qr { side, modules } => {
            info.step = LoginStepKind::Qr;
            info.qr_side = side;
            info.qr_modules = modules;
        }
        LoginStep::Code {
            via,
            digits,
            resend_after,
            hint,
        } => {
            info.step = LoginStepKind::Code;
            info.via = code_via(via);
            info.digits = digits;
            info.resend_after = (resend_after != u32::MAX).then_some(resend_after);
            info.hint = hint;
        }
        LoginStep::Password { hint } => {
            info.step = LoginStepKind::Password;
            info.hint = hint;
        }
    }
    info
}

const fn code_via(via: CodeVia) -> api::CodeVia {
    match via {
        CodeVia::App => api::CodeVia::App,
        CodeVia::Sms => api::CodeVia::Sms,
        CodeVia::Call => api::CodeVia::Call,
        CodeVia::MissedCall => api::CodeVia::MissedCall,
        CodeVia::Email => api::CodeVia::Email,
        CodeVia::Fragment => api::CodeVia::Fragment,
        CodeVia::Words => api::CodeVia::Words,
    }
}

const fn login_refused(why: LoginRefusal) -> LoginRefusedWhy {
    match why {
        LoginRefusal::Phone => LoginRefusedWhy::Phone,
        LoginRefusal::Banned => LoginRefusedWhy::Banned,
        LoginRefusal::Code => LoginRefusedWhy::Code,
        LoginRefusal::CodeExpired => LoginRefusedWhy::CodeExpired,
        LoginRefusal::Password => LoginRefusedWhy::Password,
        LoginRefusal::TooMany => LoginRefusedWhy::TooMany,
        LoginRefusal::NoAccount => LoginRefusedWhy::NoAccount,
        LoginRefusal::OfficialOnly => LoginRefusedWhy::OfficialOnly,
        LoginRefusal::Offline => LoginRefusedWhy::Offline,
        LoginRefusal::SignedOut => LoginRefusedWhy::SignedOut,
        LoginRefusal::NoApiId => LoginRefusedWhy::NoApiId,
        LoginRefusal::Failed => LoginRefusedWhy::Failed,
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
        Refusal::Chip => RefusedWhy::Chip,
        Refusal::ChipGone => RefusedWhy::ChipGone,
        Refusal::ChipFull => RefusedWhy::ChipFull,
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
            bind: false,
            gib: 2,
            password: &long
        }));
        assert!(unlock("коротший"));
        // Два паролі вміщаються, навіть коли обидва — найдовші, а довший — ні.
        let whole = "я".repeat(kg_ipc::PASSWORD_MAX / 2);
        let change = |new| {
            let current = &whole;
            send(&ToCore::Guard(kg_ipc::GuardAsk::ChangePassword {
                current,
                new,
            }))
        };
        assert!(change(&whole));
        assert!(!change(&long));
    }
}
