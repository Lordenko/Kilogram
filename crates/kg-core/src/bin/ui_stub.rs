//! Заглушка UI для живих перевірок: робить, що їй скажуть рядками через сокет `KG_DEV_STUB`
//! (абстрактне ім'я: на шлях у глибокому каталозі не вистачає місця), і
//! розповідає рядками, що сказало ядро. Той самий протокол і той самий вхід, що й у справжнього
//! UI.
#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

#[path = "ui_stub/act.rs"]
mod act;
#[path = "ui_stub/duty.rs"]
mod duty;
#[path = "ui_stub/panel.rs"]
mod panel;
#[path = "ui_stub/reach.rs"]
mod reach;
#[path = "ui_stub/scene.rs"]
mod scene;
#[path = "ui_stub/studio.rs"]
mod studio;
#[path = "ui_stub/talk.rs"]
mod talk;

use kg_ipc::{
    BUILD, CacheKind, CacheLimit, CallAsk, CallNews, ChatView, FileAsk, FileNews, GuardAsk,
    GuardNews, Heap, LockPrefs, LoginStep, LookAsk, LookNews, MediaKind, Message, Once, OnceFor,
    PlayAsk, PlayNews, Receiver, ReplyTo, Speed, Status, Step, ThemeChoice, ToCore, ToUi,
};
use kg_ipc::{LastSeen, Need, Notify, Spot, StudioNews, SystemAsk, SystemNews, WarmAsk, WarmNews};
use kg_platform_linux::{GivenReader, Picture, RingError, RingKind, RingReader, enter_child};

/// Про інший акаунт на екрані каже `arrived`, а не заглушка сама: так перевіряють прохання, що
/// розминулись зі зміною.
static LATE: AtomicBool = AtomicBool::new(false);

/// Пишуть двоє: той, хто слухає команди, і той, хто слухає ядро.
type ToTheCore = Arc<Mutex<UnixStream>>;

fn send(core: &ToTheCore, message: &ToCore<'_>) -> io::Result<()> {
    let frame = message.frame().map_err(io::Error::other)?;
    let mut core = core.lock().unwrap_or_else(PoisonError::into_inner);
    core.write_all(&frame)
}

/// Рядок тому, хто керує, — одним записом: кадри, звук і новини йдуть із різних потоків, і рядки,
/// записані по словах, перемішалися б.
macro_rules! say {
    ($told:expr, $($what:tt)*) => {
        $told.write_all(format!("{}\n", format_args!($($what)*)).as_bytes())
    };
}

fn main() -> ExitCode {
    let Ok(core) = enter_child() else {
        return ExitCode::from(2);
    };
    match serve(core.into()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn serve(core: UnixStream) -> io::Result<()> {
    let name = std::env::var("KG_DEV_STUB").map_err(io::Error::other)?;
    let mut control = UnixStream::connect_addr(&SocketAddr::from_abstract_name(name)?)?;
    writeln!(control, "ui {}", std::process::id())?;
    let mut commands = BufReader::new(control.try_clone()?).lines();
    let first = commands.next().ok_or(io::ErrorKind::UnexpectedEof)??;
    let build = if first == "hello" { BUILD } else { !BUILD };
    let mut from_core = core.try_clone()?;
    let core = Arc::new(Mutex::new(core));
    send(&core, &ToCore::Hello { build })?;

    let answers = Arc::clone(&core);
    // Ядро закрило канал — процесу нема чого робити, хоч головний потік і чекає на команди.
    std::thread::spawn(move || {
        let _ = tell(&mut from_core, &answers, &mut control);
        std::process::exit(0);
    });

    for line in commands {
        let line = line?;
        let (command, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let message = match command {
            "create" | "create-bound" => {
                let (gib, password) = rest.split_once(' ').unwrap_or_default();
                ToCore::Create {
                    gib: gib.parse().unwrap_or(0),
                    bind: command == "create-bound",
                    password,
                }
            }
            "free-chip" => ToCore::System(SystemAsk::FreeChip {
                places: rest.parse().unwrap_or(0),
            }),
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
            "late" => {
                LATE.store(true, Ordering::SeqCst);
                continue;
            }
            "arrived" => {
                LATE.store(false, Ordering::SeqCst);
                ToCore::Guard(GuardAsk::Arrived)
            }
            "active" => ToCore::Active,
            "filming" => ToCore::Filming,
            "blurred" => ToCore::Blurred,
            "focused" => ToCore::Focused,
            "note" => ToCore::PutNote(rest),
            "start-over" => ToCore::StartOver,
            "phone" => ToCore::Phone(rest),
            "qr" => ToCore::Qr,
            "code" => ToCore::Code(rest),
            "cloud-password" => ToCore::CloudPassword(rest),
            "resend" => ToCore::Resend,
            "back" => ToCore::Back,
            "log-out" => ToCore::LogOut,
            "close-chat" => ToCore::CloseChat,
            "secret" => ToCore::StartSecret {
                chat: rest.parse().unwrap_or(0),
            },
            "accept" => ToCore::AcceptSecret {
                chat: rest.parse().unwrap_or(0),
            },
            "chats" | "open" | "older" | "newer" | "send" | "edit" | "delete" | "revoke"
            | "retry" | "read" | "typing" | "stand" => chat_command(command, rest),
            "change-password" | "add-duress" | "remove-duress" | "create-hidden" | "reserve"
            | "switch" | "add-account" | "erase-after" | "devices" | "end-device"
            | "end-others" | "it-was-me" | "remind-later" | "left" => {
                ToCore::Guard(guard(command, rest))
            }
            "proxy" => ToCore::System(match rest {
                "on" => SystemAsk::UseProxy(true),
                "off" => SystemAsk::UseProxy(false),
                "forget" => SystemAsk::ForgetProxy,
                link => SystemAsk::SetProxy(link),
            }),
            "notify" => ToCore::System(SystemAsk::Notify(match rest {
                "off" => Notify::Off,
                "names" => Notify::Names,
                _ => Notify::Plain,
            })),
            "autoload" => ToCore::System(SystemAsk::Autoload(rest == "on")),
            "loads" | "trim" | "round" | "music" => ToCore::Studio(studio::command(command, rest)),
            "privacy" => ToCore::System(match rest {
                "everybody" => SystemAsk::LastSeen(LastSeen::Everybody),
                "contacts" => SystemAsk::LastSeen(LastSeen::Contacts),
                "nobody" => SystemAsk::LastSeen(LastSeen::Nobody),
                "hide-read" => SystemAsk::HideRead(true),
                "show-read" => SystemAsk::HideRead(false),
                _ => SystemAsk::Privacy,
            }),
            "show" | "face" | "once" | "close-once" | "save" | "stop" | "pick" | "unpick"
            | "send-picked" | "send-quietly" | "send-once" | "postpone-picked" | "cache" => {
                file_command(command, rest)
            }
            "clip" | "voice" | "hush" | "record" | "send-record" | "drop-record" | "film"
            | "stop-film" => play_command(command, rest),
            // Фото замість вибраного файла — байтами: мосту, який стискає, тут немає.
            "as-photo" => {
                let (place, path) = rest.split_once(' ').unwrap_or((rest, ""));
                for part in std::fs::read(path)?.chunks(kg_ipc::PART_MAX) {
                    let part = ToCore::File(FileAsk::PhotoPart(part));
                    send(&core, &part)?;
                }
                ToCore::File(FileAsk::Photo {
                    place: place.parse().unwrap_or(0),
                    width: 40,
                    height: 30,
                })
            }
            "garbage" => {
                let mut core = core.lock().unwrap_or_else(PoisonError::into_inner);
                core.write_all(&[0xff; 64])?;
                continue;
            }
            "crash" => return Err(io::ErrorKind::Other.into()),
            _ => match call_command(command, rest).or_else(|| look_command(command, rest)) {
                Some(message) => message,
                None => {
                    let frame = match talk::command(command, rest)? {
                        None => match duty::command(command, rest)? {
                            None => match scene::command(command, rest)? {
                                None => match panel::command(command, rest)? {
                                    None => reach::command(command, rest)?,
                                    frame => frame,
                                },
                                frame => frame,
                            },
                            frame => frame,
                        },
                        frame => frame,
                    };
                    let frame = match frame {
                        None => act::command(command, rest)?,
                        frame => frame,
                    };
                    if let Some(frame) = frame {
                        let mut core = core.lock().unwrap_or_else(PoisonError::into_inner);
                        core.write_all(&frame)?;
                    }
                    continue;
                }
            },
        };
        send(&core, &message)?;
    }
    Ok(())
}

fn file_command<'a>(command: &str, rest: &'a str) -> ToCore<'a> {
    let (first, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let (second, text) = rest.split_once(' ').unwrap_or((rest, ""));
    let chat = first.parse().unwrap_or(0);
    let id = second.parse().unwrap_or(0);
    ToCore::File(match command {
        // Третє слово: «full» — на весь екран, «ahead» — наперед, «tap» — натиснуто.
        "show" => FileAsk::Show {
            chat,
            id,
            full: text == "full",
            need: match text {
                "ahead" => Need::Ahead,
                "tap" => Need::Tapped,
                _ => Need::Seen,
            },
        },
        // Друге слово — навіщо.
        "face" => FileAsk::Face {
            chat,
            need: if second == "tap" {
                Need::Tapped
            } else {
                Need::Seen
            },
        },
        "once" => FileAsk::OpenOnce { chat, id },
        "close-once" => FileAsk::CloseOnce,
        "save" => FileAsk::SaveFile { chat, id },
        "stop" => FileAsk::StopFile { chat, id },
        "pick" => FileAsk::Pick {
            many: first == "many",
        },
        "unpick" => FileAsk::Unpick,
        "cache" => match first {
            "clear" => FileAsk::ClearCache(match second {
                "photos" => Some(CacheKind::Photos),
                "faces" => Some(CacheKind::Faces),
                _ => None,
            }),
            "256" => FileAsk::SetCache(CacheLimit::Mib256),
            "all" => FileAsk::SetCache(CacheLimit::Whole),
            _ => FileAsk::AskCache,
        },
        // Друге слово — не відповідь, а строк.
        "send-once" => FileAsk::SendPicked {
            chat,
            reply: ReplyTo::default(),
            once: Some(match second {
                "3" => OnceFor::Three,
                "10" => OnceFor::Ten,
                "30" => OnceFor::Thirty,
                _ => OnceFor::View,
            }),
            quiet: false,
            later: 0,
            marks: &[],
            text,
        },
        // Друге слово — не відповідь, а час.
        "postpone-picked" => FileAsk::SendPicked {
            chat,
            reply: 0.into(),
            once: None,
            quiet: false,
            later: i32::try_from(id).unwrap_or(0),
            marks: &[],
            text,
        },
        _ => FileAsk::SendPicked {
            chat,
            reply: id.into(),
            once: None,
            quiet: command == "send-quietly",
            later: 0,
            marks: &[],
            text,
        },
    })
}

/// Чат, повідомлення (чи відповідь), місце в мілісекундах і швидкість у відсотках. Відео — ще й
/// номер прохання, чи зі звуком (1) і довша сторона.
fn play_command(command: &str, rest: &str) -> ToCore<'static> {
    let mut words = rest.split(' ');
    let mut number = || words.next().and_then(|word| word.parse::<i64>().ok());
    let (chat, id) = (number().unwrap_or(0), number().unwrap_or(0));
    ToCore::Play(match command {
        "clip" => PlayAsk::ShowClip {
            chat,
            id,
            tapped: number() == Some(1),
        },
        "voice" => PlayAsk::Voice {
            chat,
            id,
            from: number().and_then(|from| from.try_into().ok()).unwrap_or(0),
            speed: match number() {
                Some(200) => Speed::Double,
                Some(150) => Speed::Fast,
                _ => Speed::Usual,
            },
        },
        "film" => {
            let mut small = || number().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            let (from, take, loud, side) = (small(), small(), small() == 1, small());
            let (speed, volume) = (small(), small());
            PlayAsk::ShowFilm {
                take,
                chat,
                id,
                from,
                loud,
                side: side.try_into().unwrap_or(0).max(1),
                tapped: false,
                speed: match speed {
                    200 => Speed::Double,
                    150 => Speed::Fast,
                    _ => Speed::Usual,
                },
                // Не названо — на повну.
                volume: volume.try_into().ok().filter(|v| *v > 0).unwrap_or(100),
            }
        }
        "stop-film" => PlayAsk::StopFilm {
            take: chat.try_into().unwrap_or(0),
        },
        "hush" => PlayAsk::Stop,
        "record" => PlayAsk::Record,
        "send-record" => PlayAsk::SendRecord {
            chat,
            reply: id.into(),
            once: number() == Some(1),
        },
        _ => PlayAsk::DropRecord,
    })
}

fn tell_play(told: &mut UnixStream, news: PlayNews, frames: Option<OwnedFd>) -> io::Result<()> {
    match news {
        PlayNews::Clip {
            chat,
            id,
            width,
            height,
        } => {
            let frames = frames.ok_or(io::ErrorKind::InvalidData)?;
            let mut told = told.try_clone()?;
            std::thread::spawn(move || {
                let mut pixels = Vec::new();
                let read = File::from(frames).read_to_end(&mut pixels);
                let frame = usize::from(width) * usize::from(height) * 4;
                let whole = read.is_ok_and(|read| read % frame == 0);
                let count = pixels.len() / frame;
                let corner = pixels.get(..4).unwrap_or_default();
                let _ = say!(
                    told,
                    "clip {chat} {id} {width}x{height} {count} {whole} {corner:?}"
                );
            });
            Ok(())
        }
        PlayNews::Film {
            take,
            width,
            height,
            length,
            loud,
            again: _,
        } => {
            let frames = frames.ok_or(io::ErrorKind::InvalidData)?;
            say!(told, "film {take} {width}x{height} {length} {loud}")?;
            let mut told = told.try_clone()?;
            std::thread::spawn(move || {
                let mut frames = File::from(frames);
                let mut frame = vec![0; usize::from(width) * usize::from(height) * 4];
                let mut count = 0_u32;
                while frames.read_exact(&mut frame).is_ok() {
                    count = count.saturating_add(1);
                    if count.is_multiple_of(100) {
                        let _ = say!(told, "frames {take} {count}");
                    }
                }
                let _ = say!(told, "last-frame {take} {count}");
            });
            Ok(())
        }
        PlayNews::FilmMute { take } => say!(told, "film-mute {take}"),
        PlayNews::FilmOver { take, trouble } => say!(told, "film-over {take} {trouble:?}"),
        PlayNews::NoClip { chat, id, why } => say!(told, "no-clip {chat} {id} {why:?}"),
        PlayNews::Playing {
            chat,
            id,
            at,
            speed,
        } => say!(told, "playing {chat} {id} {at} {speed:?}"),
        PlayNews::Silent {
            chat,
            id,
            at,
            trouble,
        } => say!(told, "silent {chat} {id} {at} {trouble:?}"),
        PlayNews::Recording { at, level } => say!(told, "recording {at} {level}"),
        PlayNews::Recorded { at } => say!(told, "recorded {at}"),
        PlayNews::NotRecording(why) => say!(told, "not-recording {why:?}"),
    }
}

/// Картинка — довжиною й сумою: перевірка звіряє їх зі своїми.
fn tell_file(told: &mut UnixStream, news: FileNews, picture: &mut Vec<u8>) -> io::Result<()> {
    match news {
        FileNews::Picture {
            of,
            chat,
            id,
            offset,
            total,
            data,
        } => {
            if offset == 0 {
                picture.clear();
            }
            picture.extend(data);
            if u32::try_from(picture.len()) != Ok(total) {
                return Ok(());
            }
            // FNV-1a: лише щоб відрізнити одні байти від інших.
            let sum = picture.iter().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
                (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
            });
            say!(told, "picture {of:?} {chat} {id} {total} {sum:016x}")
        }
        FileNews::NoPicture { of, chat, id, why } => {
            say!(told, "no-picture {of:?} {chat} {id} {why:?}")
        }
        FileNews::Once {
            chat,
            id,
            seconds,
            kind,
            length,
        } => say!(told, "once {chat} {id} {seconds} {kind:?} {length}"),
        FileNews::Moving {
            chat,
            id,
            done,
            total,
        } => say!(told, "moving {chat} {id} {done} {total}"),
        FileNews::Moved { chat, id, trouble } => say!(told, "moved {chat} {id} {trouble:?}"),
        FileNews::Picked {
            place,
            count,
            name,
            size,
            picture,
            length,
            raw,
        } => say!(
            told,
            "picked {place}/{count} {size} {picture} {length} {raw} {name}"
        ),
        FileNews::Cache { used, limit, full } => {
            let kinds: Vec<String> = used
                .kinds()
                .map(|(kind, bytes)| format!("{kind:?}={bytes}"))
                .collect();
            let kinds = kinds.join(" ");
            say!(told, "cache {} {limit:?} {full} {kinds}", used.total())
        }
        FileNews::Face { chat, photo, data } => {
            say!(told, "face {chat} {photo} {}", data.len())
        }
        FileNews::NoFace { chat, why } => say!(told, "no-face {chat} {why:?}"),
        FileNews::NotPicked(why) => say!(told, "not-picked {why:?}"),
    }
}

fn tell_call(told: &mut UnixStream, news: CallNews) -> io::Result<()> {
    match news {
        CallNews::Shown(call) => {
            let (chat, stage, direct) = (call.chat, call.stage, call.direct);
            let gear = (call.microphone, call.camera, call.speaker);
            let theirs = (call.their_microphone, call.their_camera);
            let emoji = call.emoji.concat();
            let name = call.name;
            say!(
                told,
                "call {chat} {stage:?} {gear:?} {theirs:?} {direct} [{emoji}] {name}"
            )
        }
        CallNews::Covered(covered) => say!(told, "covered {covered:?}"),
        CallNews::Settings { direct } => say!(told, "direct {direct}"),
        // Їх забирає `watch`.
        CallNews::Pictures => Ok(()),
    }
}

/// Каже про перший кадр із кільця: розмір і яскравість посередині.
fn watch(mut told: UnixStream, name: &'static str, ring: Result<RingReader, RingError>) {
    let Ok(mut ring) = ring else {
        return;
    };
    std::thread::spawn(move || {
        let mut cell = vec![0; RingKind::Video.slot()];
        loop {
            ring.wait(std::time::Duration::from_millis(100));
            if !ring.pop(&mut cell) {
                continue;
            }
            if let Some((picture, [luma, ..])) = Picture::read(&cell) {
                let middle = luma.get(luma.len() / 2).copied().unwrap_or(0);
                let (width, height) = (picture.width, picture.height);
                let _ = say!(told, "frame {name} {width}x{height} {middle}");
            }
            return;
        }
    });
}

/// Команда дзвінка: слово і, може, число чи `on`.
fn call_command(command: &str, rest: &str) -> Option<ToCore<'static>> {
    let on = rest == "on";
    Some(ToCore::Call(match command {
        "dial" => CallAsk::Dial {
            chat: rest.parse().unwrap_or(0),
            video: false,
        },
        "answer" => CallAsk::Answer { video: false },
        "hang-up" => CallAsk::HangUp,
        "microphone" => CallAsk::Microphone(on),
        "camera" => CallAsk::Camera(on),
        "direct" => CallAsk::Direct(on),
        _ => return None,
    }))
}

/// Команда вигляду.
fn look_command<'a>(command: &str, rest: &'a str) -> Option<ToCore<'a>> {
    let theme = match rest {
        "light" => ThemeChoice::Light,
        "dark" => ThemeChoice::Dark,
        _ => ThemeChoice::System,
    };
    Some(ToCore::Look(match command {
        "theme" => LookAsk::Theme(theme),
        "try" => LookAsk::Try(rest),
        "keep" => LookAsk::Keep,
        "use" => LookAsk::Use(rest),
        // `back` — крок входу.
        "previous" => LookAsk::Back,
        "standard" => LookAsk::Reset,
        "design" => LookAsk::Pick,
        _ => return None,
    }))
}

/// Команда чату: до двох чисел, далі текст.
fn chat_command<'a>(command: &str, rest: &'a str) -> ToCore<'a> {
    let (first, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let (second, text) = rest.split_once(' ').unwrap_or((rest, ""));
    let chat = first.parse().unwrap_or(0);
    let id = second.parse().unwrap_or(0);
    match command {
        "chats" => ToCore::Chats {
            view: ChatView::All,
            first: first.parse().unwrap_or(0),
            count: second.parse().unwrap_or(50),
        },
        "open" => ToCore::OpenChat { chat, at: id },
        "stand" => ToCore::Warm(WarmAsk::Place(Spot {
            chat,
            topic: 0,
            id: second.parse().unwrap_or(0),
            shift: text.parse().unwrap_or(0),
        })),
        "older" | "newer" => ToCore::Page {
            chat,
            from: id,
            newer: command == "newer",
        },
        "send" => ToCore::Send {
            chat,
            topic: 0,
            reply: id.into(),
            quiet: false,
            marks: &[],
            text,
        },
        "edit" => ToCore::Edit {
            chat,
            id,
            marks: &[],
            text,
        },
        "delete" | "revoke" => ToCore::Delete {
            chat,
            id,
            for_all: command == "revoke",
        },
        "retry" => ToCore::Retry { chat, id },
        "read" => ToCore::Read { chat, id },
        _ => ToCore::Typing { chat },
    }
}

/// Текст — останнім і одним рядком: перевірка читає рядками. Стан одноразового — ще одним.
fn tell_messages(told: &mut UnixStream, messages: &[Message]) -> io::Result<()> {
    for m in messages {
        let text = m.text.replace('\n', " ");
        let (id, was, delivery) = (m.id, m.was, m.delivery);
        say!(told, "message {id} {was} {delivery:?} {} {text}", m.edited)?;
        if m.album != 0 {
            say!(told, "album {id} {}", m.album)?;
        }
        if let Some(media) = m
            .media
            .as_ref()
            .filter(|media| media.kind != MediaKind::File)
        {
            let (kind, seconds, wave) = (media.kind, media.seconds, media.wave.len());
            say!(
                told,
                "media {id} {kind:?} {seconds} {wave} {}",
                media.unheard
            )?;
        }
        if m.once != Once::No {
            say!(told, "stage {id} {:?} {}", m.once, m.detail)?;
        }
        if m.stirs {
            say!(told, "stirs {id}")?;
        }
        talk::tell_more(told, m)?;
        duty::tell_more(told, m)?;
        reach::tell_more(told, m)?;
        act::tell_more(told, m)?;
        panel::tell_more(told, m)?;
    }
    Ok(())
}

/// Паролі — через «/»: пробіли в них бувають.
fn guard<'a>(command: &str, rest: &'a str) -> GuardAsk<'a> {
    let (current, new) = rest.split_once('/').unwrap_or((rest, ""));
    let id = rest.parse().unwrap_or(0);
    match command {
        "change-password" => GuardAsk::ChangePassword { current, new },
        "add-duress" => GuardAsk::AddDuress {
            log_out: false,
            end_others: false,
            current,
            new,
        },
        "remove-duress" => GuardAsk::RemoveDuress { current },
        "create-hidden" => GuardAsk::CreateHidden { current, new },
        "reserve" => GuardAsk::Reserve { current },
        "switch" => GuardAsk::Switch(rest.parse().unwrap_or(0)),
        "add-account" => GuardAsk::AddAccount,
        "erase-after" => GuardAsk::EraseAfter {
            times: current.parse().unwrap_or(0),
            current: new,
        },
        "left" => GuardAsk::Left,
        "devices" => GuardAsk::Devices,
        "end-device" => GuardAsk::EndDevice(id),
        "end-others" => GuardAsk::EndOthers,
        "it-was-me" => GuardAsk::ConfirmDevice(id),
        _ => GuardAsk::RemindLater,
    }
}

fn tell_guard(told: &mut UnixStream, news: GuardNews) -> io::Result<()> {
    match news {
        GuardNews::Done { what, old_left } => say!(told, "done {what:?} {old_left}"),
        GuardNews::Refused { why, wait_ms } => say!(told, "guard-refused {why:?} {wait_ms}"),
        GuardNews::Reserve(name) => {
            say!(told, "reserve {}", name.as_deref().unwrap_or("-"))
        }
        // Одним рядком: `номер непрочитане тривога ім'я` через кому.
        GuardNews::Accounts(all) => {
            let rows = all.rows.iter();
            let rows = rows.map(|r| format!("{} {} {} {}", r.slot, r.unread, r.alert, r.name));
            let rows = rows.collect::<Vec<_>>().join(", ");
            let (shown, entering, full) = (all.shown, all.entering, all.full);
            say!(told, "accounts {shown} {entering:?} {full}: {rows}")
        }
        GuardNews::Switched => say!(told, "switched"),
        GuardNews::Notice { what, name } => say!(told, "notice {what:?} {name}"),
        GuardNews::ErasesAfter(times) => say!(told, "erases-after {times}"),
        GuardNews::Devices(devices) => {
            for d in &devices {
                let (id, current, new, name) = (d.id, d.current, d.unconfirmed, &d.name);
                say!(told, "device {id} {current} {new} {name}")?;
            }
            say!(told, "devices {}", devices.len())
        }
        GuardNews::DeviceRefused { why, wait } => say!(told, "device-refused {why:?} {wait}"),
        GuardNews::TwoFactor { missing, remind } => {
            say!(told, "two-factor {missing} {remind}")
        }
    }
}

fn tell(core: &mut UnixStream, answers: &ToTheCore, told: &mut UnixStream) -> io::Result<()> {
    let mut receiver = Receiver::new(Heap(ToUi::limit));
    let mut picture = Vec::new();
    let mut core = GivenReader::new(core);
    while let Step::Frame(kind, body) = receiver.read(&mut core).map_err(io::Error::other)? {
        match ToUi::decode(kind, &body).map_err(io::Error::other)? {
            ToUi::Setup {
                suggested,
                header_left,
                sizes,
                ..
            } => {
                say!(told, "setup {suggested} {sizes:?}")?;
                left(told, header_left)?;
            }
            ToUi::Locked {
                wait_ms,
                dead,
                not_erased,
            } => {
                say!(told, "locked {wait_ms}{}", if dead { " dead" } else { "" })?;
                left(told, not_erased)?;
            }
            ToUi::Link(link) => say!(told, "link {link:?}")?,
            ToUi::Login(step) => match step {
                LoginStep::Phone => say!(told, "login phone")?,
                LoginStep::Qr { side, modules } => {
                    let hex: String = modules.iter().map(|b| format!("{b:02x}")).collect();
                    say!(told, "login qr {side} {hex}")?;
                }
                LoginStep::Code { via, digits, .. } => {
                    say!(told, "login code {via:?} {digits}")?;
                }
                LoginStep::Password { .. } => say!(told, "login password")?,
            },
            ToUi::LoginRefused { why, wait } => say!(told, "login-refused {why:?} {wait}")?,
            ToUi::Account(name) => say!(told, "account {name}")?,
            ToUi::Chats(list) => {
                for row in &list.rows {
                    let (chat, unread, title) = (row.chat, row.unread, &row.title);
                    say!(told, "row {chat} {unread} {title} | {}", row.text)?;
                    if row.mentions > 0 || row.reactions > 0 {
                        say!(told, "stirred {chat} {} {}", row.mentions, row.reactions)?;
                    }
                }
                let (total, loading) = (list.total, list.loading);
                say!(told, "chats {total} {} {loading}", list.rows.len())?;
            }
            ToUi::Chat(info) => {
                let (chat, writes, unread) = (info.chat, info.can_write, info.unread);
                say!(told, "chat {chat} {writes} {unread} {}", info.title)?;
                if let Some(secret) = info.secret {
                    say!(told, "secret {chat} {:?}", secret.stage)?;
                }
                if let Some(topic) = info.topic {
                    writeln!(told, "opened-topic {chat} {} {}", topic.topic, topic.title)?;
                }
                if info.can_join {
                    writeln!(told, "can-join {chat}")?;
                }
            }
            ToUi::Talk(news) => talk::tell(told, &news)?,
            ToUi::Scene(news) => scene::tell(told, news)?,
            ToUi::Duty(news) => duty::tell(told, &news)?,
            ToUi::Act(news) => act::tell(told, &news)?,
            ToUi::Panel(news) => panel::tell(told, &news)?,
            ToUi::Reach(news) => reach::tell(told, &news)?,
            ToUi::History(history) => {
                tell_messages(&mut *told, &history.messages)?;
                let (chat, count) = (history.chat, history.messages.len());
                let (part, start, end) = (history.part, history.start, history.end);
                say!(told, "history {chat} {part:?} {start} {end} {count}")?;
            }
            ToUi::Messages { chat, messages, .. } => {
                tell_messages(&mut *told, &messages)?;
                say!(told, "messages {chat} {}", messages.len())?;
            }
            ToUi::Gone { chat, ids } => say!(told, "gone {chat} {ids:?}")?,
            ToUi::Warm(news) => match news {
                WarmNews::Resume { chat, topic } => say!(told, "resume {chat} {topic}")?,
                WarmNews::Forget { chat, topic } => say!(told, "forget {chat} {topic}")?,
                WarmNews::Stood(at) => {
                    say!(
                        told,
                        "stood {} {} {} {}",
                        at.chat,
                        at.topic,
                        at.id,
                        at.shift
                    )?;
                }
            },
            ToUi::ChatRefused {
                chat, why, wait, ..
            } => {
                say!(told, "chat-refused {chat} {why:?} {wait}")?;
            }
            ToUi::Session {
                failed_before,
                lock,
                status,
                ..
            } => {
                say!(told, "session {failed_before} {}", lock.strict)?;
                warnings(told, status)?;
            }
            ToUi::Progress { done, total } => say!(told, "progress {done} {total}")?,
            ToUi::Refused { why, wait_ms } => say!(told, "refused {why:?} {wait_ms}")?,
            ToUi::LockSettings(LockPrefs {
                strict,
                panic_erases,
                on_blur,
                idle_minutes,
            }) => say!(
                told,
                "settings {strict} {panic_erases} {on_blur} {idle_minutes}"
            )?,
            ToUi::Status(status) => warnings(told, status)?,
            ToUi::File(news) => tell_file(told, news, &mut picture)?,
            ToUi::SecretReady { with, chat } => say!(told, "secret-ready {with} {chat}")?,
            ToUi::Play(news) => {
                let frames = matches!(news, PlayNews::Clip { .. } | PlayNews::Film { .. });
                let frames = frames.then(|| core.given::<1>());
                let frames = frames.flatten().map(|[frames]| frames);
                tell_play(told, news, frames)?;
            }
            ToUi::Call(CallNews::Pictures) => {
                let rings: [_; 2] = core.given().ok_or(io::ErrorKind::InvalidData)?;
                for (name, ring) in ["theirs", "ours"].into_iter().zip(rings) {
                    watch(
                        told.try_clone()?,
                        name,
                        RingReader::attach(ring, RingKind::Video),
                    );
                }
            }
            ToUi::Call(news) => tell_call(told, news)?,
            ToUi::Guard(news) => {
                // Перш ніж сказати, що акаунт інший: наступна команда вже про нього.
                if matches!(news, GuardNews::Switched) && !LATE.load(Ordering::SeqCst) {
                    send(answers, &ToCore::Guard(GuardAsk::Arrived))?;
                }
                tell_guard(told, news)?;
            }
            ToUi::System(SystemNews::Proxy { saved, refused }) => {
                let saved = saved.map(|own| {
                    let on = if own.on { "on" } else { "off" };
                    format!("{}:{} {on}", own.host, own.port)
                });
                let saved = saved.unwrap_or_else(|| "none".into());
                match refused {
                    Some(why) => say!(told, "proxy-refused {why:?} {saved}")?,
                    None => say!(told, "proxy {saved}")?,
                }
            }
            ToUi::System(SystemNews::Notify(mode)) => say!(told, "notify {mode:?}")?,
            ToUi::System(SystemNews::Autoload(on)) => say!(told, "autoload {on}")?,
            ToUi::Studio(StudioNews::Lens) => {
                let [ring] = core.given().ok_or(io::ErrorKind::InvalidData)?;
                let ring = RingReader::attach(ring, RingKind::Video);
                watch(told.try_clone()?, "lens", ring);
            }
            ToUi::Studio(news) => say!(told, "{}", studio::said(&news))?,
            ToUi::System(SystemNews::Open(chat)) => say!(told, "open-note {chat}")?,
            ToUi::System(SystemNews::Chip { min_chars, places }) => {
                say!(told, "chip {min_chars} {places}")?;
            }
            ToUi::System(SystemNews::Privacy { now, refused }) => {
                let now = now.map_or_else(
                    || "unknown".into(),
                    |own| {
                        let except = if own.exceptions { " except" } else { "" };
                        let hidden = if own.hides_read { " hidden" } else { "" };
                        format!("{:?}{except}{hidden}", own.last_seen)
                    },
                );
                match refused {
                    Some(why) => say!(told, "privacy-refused {why:?} {now}")?,
                    None => say!(told, "privacy {now}")?,
                }
            }
            ToUi::Look(LookNews::Theme(theme)) => say!(told, "theme {theme:?}")?,
            ToUi::Look(LookNews::Design { state, text, .. }) => {
                say!(told, "design {state:?} {text}")?;
            }
            ToUi::Look(LookNews::Picked(bytes)) => say!(told, "picked {}", bytes.len())?,
            ToUi::Look(LookNews::NotPicked(why)) => say!(told, "not picked {why:?}")?,
            ToUi::Look(LookNews::Lock(record)) if record.is_empty() => {}
            ToUi::Look(LookNews::Lock(record)) => say!(told, "lock-look {}", record.len())?,
            // Залежить від комп'ютера, на якому йде перевірка.
            ToUi::Look(LookNews::SystemDark(_)) => {}
            ToUi::Note(text) => say!(told, "note {text}")?,
        }
    }
    Ok(())
}

fn left(told: &mut UnixStream, something: bool) -> io::Result<()> {
    if something {
        say!(told, "left")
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
    say!(told, "status {lock_unseen} {sleep_unheld}")
}
