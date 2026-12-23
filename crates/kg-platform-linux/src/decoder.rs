//! Чужі звук і відео: декодує їх системний FFmpeg в окремому процесі без мережі, запису на диск і
//! ключів (рішення власника 23/12/2026, `ARCHITECTURE.md` §1.11 і §1.13; інваріанти 1, 10 і 17).
//!
//! Чужа програма, а не бібліотека: прив'язка до `libav*` — це `unsafe` і перезбірка з кожною мажорною
//! версією, а захисту вона не додає. Виходимо з того, що декодер колись зламають, тож обмеження діють
//! ще до його першої інструкції: Landlock ([`Sandbox::decoder`]), фільтр syscalls, межі пам'яті й
//! часу. Усе, що він може, — прочитати свій вхід і написати щось у свій вихід.
//!
//! Що FFmpeg розбирає, кажемо ми, а не файл: контейнер, кодек, потік і розмір кадру задано явно, тож
//! сотні інших його декодерів чужим байтам недосяжні.
//!
//! З PipeWire говорить `pw-cat`, як і в дзвінках: він чужих байтів не розбирає, лише грає готовий
//! звук ([`speaker`]) або пише з мікрофона ([`microphone`]).

use std::fs::File;
use std::io::{self, Seek, Write};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::time::Duration;

use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};

use crate::sandbox::{Sandbox, pipewire_socket};
use crate::spawn::{Child, ChildCommand, Limits, SpawnError};

const FFMPEG: &str = "/usr/bin/ffmpeg";
const PLAYER: &str = "/usr/bin/pw-cat";

/// Адресного простору: 512 МіБ вистачає на VP9 512×512 (dep-auditor, 23/12/2026), запас — на нові
/// версії бібліотек.
const MEMORY: u64 = 1 << 30;
/// Часу процесора: три секунди відеостікера — частки секунди, година голосового — кілька секунд.
const CPU: u64 = 60;
/// Семплів за секунду: моно, 16 біт.
const RATE: &str = "48000";

/// Що зробити з байтами.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decode {
    /// Голосове (Ogg Opus) → звук: моно, 16 біт, 48 кГц.
    Voice {
        /// Від якого місця.
        from: Duration,
        /// Як швидко, у відсотках: 50–200.
        tempo: u16,
    },
    /// Звук, такий самий, → голосове.
    Record,
    /// Відеостікер (WebM, VP9) → кадри RGBA, [`rate`](Self::Clip::rate) за секунду. Кадр завжди саме
    /// такого розміру, хоч би що казав файл.
    Clip {
        /// Ширина кадру.
        width: u16,
        /// Висота кадру.
        height: u16,
        /// Кадрів за секунду.
        rate: u32,
        /// Не більше за стільки кадрів.
        frames: u32,
    },
}

impl Decode {
    fn arguments(self) -> Vec<String> {
        let mut all = words("-nostdin -hide_banner -nostats -v quiet -max_alloc 67108864");
        // `fd:` — це stdin, але з перемотуванням: вхід — файл у пам'яті.
        match self {
            Self::Voice { from, tempo } => {
                all.extend(words(
                    "-filter_threads 1 -protocol_whitelist fd,pipe -format_whitelist ogg \
                     -codec_whitelist libopus,opus -probesize 262144 -analyzeduration 0 \
                     -max_streams 1 -threads 1 -f ogg -c:a libopus",
                ));
                all.extend(["-ss".to_owned(), format!("{}ms", from.as_millis())]);
                all.extend(words("-fd 0 -i fd: -map 0:a:0 -vn -sn -dn"));
                if tempo != 100 {
                    let (whole, rest) = (tempo / 100, tempo % 100);
                    all.extend(["-af".to_owned(), format!("atempo={whole}.{rest:02}")]);
                }
                all.extend(words("-ac 1 -c:a pcm_s16le -f s16le pipe:1"));
                let last = all.len().saturating_sub(5);
                all.splice(last..last, ["-ar".to_owned(), RATE.to_owned()]);
            }
            Self::Record => {
                all.extend(words(
                    "-filter_threads 1 -protocol_whitelist fd,pipe -f s16le -ch_layout mono",
                ));
                all.extend(["-ar".to_owned(), RATE.to_owned()]);
                all.extend(words(
                    "-i pipe:0 -map 0:a:0 -c:a libopus -b:a 32k -application voip \
                     -map_metadata -1 -flags:a +bitexact -fflags +bitexact -f ogg pipe:1",
                ));
            }
            Self::Clip {
                width,
                height,
                rate,
                frames,
            } => {
                all.extend(words(
                    "-protocol_whitelist fd,pipe -format_whitelist matroska,webm \
                     -codec_whitelist libvpx-vp9 -max_pixels 262144 -max_streams 2 -threads 1 \
                     -f matroska -c:v libvpx-vp9 -fd 0 -i fd: -filter_threads 1 -map 0:v:0 \
                     -an -sn -dn",
                ));
                all.extend(["-frames:v".to_owned(), frames.to_string()]);
                let shape = format!("fps={rate},scale={width}:{height},format=rgba");
                all.extend(["-vf".to_owned(), shape]);
                all.extend(words("-pix_fmt rgba -f rawvideo pipe:1"));
            }
        }
        all
    }
}

fn words(text: &str) -> Vec<String> {
    text.split_ascii_whitespace().map(str::to_owned).collect()
}

/// Файл у пам'яті з цими байтами: декодер перемотує вхід, а канал цього не вміє. Міняти його вже не
/// можна нікому.
///
/// # Errors
/// Помилка ОС.
pub fn memory_file(bytes: &[u8]) -> io::Result<OwnedFd> {
    let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
    let mut file = File::from(memfd_create("kg-media", flags)?);
    file.write_all(bytes)?;
    file.rewind()?;
    let seals = SealFlags::WRITE | SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL;
    fcntl_add_seals(&file, seals)?;
    Ok(file.into())
}

/// Запускає декодер: читає `input`, пише в `output`. Лише з головного потоку. `input` — файл у
/// пам'яті, для [`Decode::Record`] — канал.
///
/// # Errors
/// [`SpawnError::Os`] з `ENOENT` — FFmpeg не встановлено.
pub fn decode(what: Decode, input: OwnedFd, output: OwnedFd) -> Result<Child, SpawnError> {
    let filter = crate::seccomp::decoder_filter().map_err(|_| SpawnError::NoFilter)?;
    let limits = Limits {
        memory: MEMORY,
        cpu: CPU,
    };
    let command = ChildCommand::new(FFMPEG).sandbox(Sandbox::decoder(FFMPEG.as_ref())?);
    let arguments = what.arguments().into_iter();
    let command = arguments.fold(command, ChildCommand::arg);
    command
        .confine(limits, filter)
        .pipes(input, output)
        .launch()
}

/// Грає звук із `input` — моно, 16 біт, 48 кГц — і завершується, коли той скінчився й дограв. Лише з
/// головного потоку.
///
/// # Errors
/// [`SpawnError`].
pub fn speaker(input: OwnedFd) -> Result<Child, SpawnError> {
    sound("--playback", "Music", input, null(true)?)
}

/// Пише звук мікрофона в `output`, доки процес живий. Лише з головного потоку.
///
/// # Errors
/// [`SpawnError`].
pub fn microphone(output: OwnedFd) -> Result<Child, SpawnError> {
    sound("--record", "Communication", null(false)?, output)
}

fn null(write: bool) -> Result<OwnedFd, SpawnError> {
    let file = File::options()
        .read(!write)
        .write(write)
        .open("/dev/null")?;
    Ok(file.into())
}

fn sound(mode: &str, role: &str, input: OwnedFd, output: OwnedFd) -> Result<Child, SpawnError> {
    let server = pipewire_socket().unwrap_or_else(|| "/nonexistent".into());
    let player = Path::new(PLAYER);
    let command = ChildCommand::new(player)
        .sandbox(Sandbox::sound(&server, player)?)
        .env(
            std::env::vars_os()
                .filter(|(name, _)| name == "XDG_RUNTIME_DIR")
                .collect(),
        );
    let arguments = [
        mode,
        "--raw",
        "--format",
        "s16",
        "--channels",
        "1",
        "--rate",
        RATE,
        "--media-role",
        role,
        "--properties",
        // Інакше в налаштуваннях звуку стояло б «pw-cat».
        r#"{ application.name = "Kilogram" node.description = "Kilogram" }"#,
        "-",
    ];
    let command = arguments.into_iter().fold(command, ChildCommand::arg);
    command.pipes(input, output).launch()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Кожен параметр входу стоїть до `-i`: після нього він стосувався б виходу, і контейнер із
    /// кодеком вибирав би вже файл.
    #[test]
    fn the_file_chooses_nothing() {
        for what in [
            Decode::Voice {
                from: Duration::from_millis(1500),
                tempo: 150,
            },
            Decode::Record,
            Decode::Clip {
                width: 512,
                height: 300,
                rate: 30,
                frames: 180,
            },
        ] {
            let all = what.arguments();
            let at = |name: &str| all.iter().position(|a| a == name);
            let input = at("-i").unwrap();
            for name in ["-protocol_whitelist", "-f"] {
                assert!(at(name).unwrap() < input, "{what:?}: {name}");
            }
            if what != Decode::Record {
                for name in ["-format_whitelist", "-codec_whitelist", "-max_streams"] {
                    assert!(at(name).unwrap() < input, "{what:?}: {name}");
                }
            }
            assert_eq!(all.last().unwrap(), "pipe:1");
            assert!(all.iter().all(|a| !a.contains('/')), "{all:?}");
        }
    }

    #[test]
    fn numbers_reach_the_decoder() {
        let voice = |from, tempo| {
            let from = Duration::from_millis(from);
            Decode::Voice { from, tempo }.arguments().join(" ")
        };
        assert!(voice(61_500, 150).contains(" -ss 61500ms -fd 0 -i fd: "));
        assert!(voice(0, 150).contains(" -af atempo=1.50 -ac 1 -ar 48000 -c:a pcm_s16le "));
        assert!(!voice(0, 100).contains("atempo"));
        let clip = Decode::Clip {
            width: 512,
            height: 300,
            rate: 30,
            frames: 180,
        };
        let clip = clip.arguments().join(" ");
        assert!(clip.contains("-frames:v 180 -vf fps=30,scale=512:300,format=rgba "));
    }
}
