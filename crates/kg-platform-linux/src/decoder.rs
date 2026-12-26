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
//! Усе між процесами йде сокетами ([`channel`]): `pipe` чи файл у пам'яті програма того самого
//! користувача відкрила б через `/proc/<pid>/fd` і прочитала б голосове, а сокет так не відкрити.
//! Чужа програма, на відміну від нас, сховатись від `/proc` не може (`AUDIT.md` S140).
//!
//! З PipeWire говорить `pw-cat`, як і в дзвінках: він чужих байтів не розбирає, лише грає готовий
//! звук ([`speaker`]) або пише з мікрофона ([`microphone`]).

use std::fs::File;
use std::io::{self, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use rustix::io::Errno;
use rustix::net::{RecvFlags, SendFlags, recv, send};

use crate::sandbox::{Sandbox, pipewire_socket};
use crate::spawn::{Child, ChildCommand, Limits, SpawnError};

const FFMPEG: &str = "/usr/bin/ffmpeg";
const PLAYER: &str = "/usr/bin/pw-cat";

/// Адресного простору: 512 МіБ вистачає на VP9 512×512 (dep-auditor, 23/12/2026), запас — на нові
/// версії бібліотек.
const MEMORY: u64 = 1 << 30;
/// Те саме для відео: 4K у чотири потоки тримає десятки кадрів одразу. Це адреси, а не пам'ять: на
/// найбільшу анімацію їх іде 1,8 ГіБ, а пам'яті — 0,4 (23/12/2026).
const MEMORY_FILM: u64 = 2 << 30;
/// Пікселів у кадрі: відео — до 8K, а те, що грає саме, — до 2048×2048.
const PIXELS: u32 = 35_389_440;
/// Те саме для [`alone`](Decode::Film::alone); `net/remote.rs` у ядрі більшого анімацією не вважає.
const PIXELS_ALONE: u32 = 2048 * 2048;
/// Часу процесора: три секунди відеостікера — частки секунди, година голосового — кілька секунд.
const CPU: u64 = 60;
/// Кодувальнику — більше: година запису коштує 16 с і на швидкому процесорі, а вбитий посеред неї
/// забрав би її всю. Чужих байтів він не розбирає, а живе не довше за мікрофон.
const CPU_RECORD: u64 = 60 * 60;
/// Хвилина кружечка на найслабшому процесорі, із запасом.
const CPU_ROUND: u64 = 10 * 60;
/// Скільки секунд процесора коштує секунда відео на найслабшому залізі: 4K у чотири потоки. Довше
/// декодер живе лише тоді, коли робить щось інше.
const CPU_FILM: u64 = 8;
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
    /// Музика → звук, такий самий, як у [`Voice`](Self::Voice), але стерео.
    Song {
        /// Що це за файл.
        sort: SongSort,
        /// Від якого місця.
        from: Duration,
        /// Те саме, що й у [`Film`](Self::Film::jump); буває лише в [`SongSort::Mp4`].
        jump: bool,
    },
    /// Звук, такий самий, → голосове.
    Record,
    /// Камера й мікрофон → кружечок. На вході — AVI, який складає ядро: кадри I420 і звук, як у
    /// [`Record`](Self::Record). На виході — FLV: його FFmpeg пише в канал, не вертаючись назад, а
    /// файлом MP4 його робить `kg-movie`.
    Round,
    /// Перший кадр того самого AVI → JPEG: обкладинка кружечка.
    Still,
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
    /// Відео (MP4, що починається з індексу) → непрозорі кадри RGBA, такі самі, як у
    /// [`Clip`](Self::Clip).
    Film {
        /// Від якого місця.
        from: Duration,
        /// Перемотати до нього: воно лежить далі за перші дані. `false` — читати підряд, а зайве
        /// відкинути: на місце, яке вже прочитано, FFmpeg у каналі не вернеться — і не скаже про це.
        jump: bool,
        /// Скільки триває все відео: від цього залежить, скільки декодер може працювати.
        length: Duration,
        /// Ширина кадру.
        width: u16,
        /// Висота кадру.
        height: u16,
        /// Кадрів за секунду.
        rate: u32,
        /// Як швидко, у відсотках: 50–200.
        tempo: u16,
        /// `Some` — анімація: стільки кадрів декодер тримає в пам'яті й повторює без кінця. Відео,
        /// довше за них, обірветься.
        again: Option<u32>,
        /// Грає без дії людини: межі менші, бо таких відправник може надіслати скільки завгодно.
        alone: bool,
    },
    /// Звук того самого відео → такий самий, як у [`Voice`](Self::Voice).
    Track {
        /// Від якого місця.
        from: Duration,
        /// Те саме, що й у [`Film`](Self::Film::jump).
        jump: bool,
        /// Скільки триває все відео.
        length: Duration,
        /// Як швидко, у відсотках: 50–200.
        tempo: u16,
        /// Гучність, у відсотках: 0–100.
        volume: u8,
    },
    /// Перший кадр того самого відео → PNG саме такого розміру.
    Cover {
        /// Ширина.
        width: u16,
        /// Висота.
        height: u16,
    },
}

/// Контейнер музики: його й лише його декодер і розбирає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongSort {
    /// MP3.
    Mp3,
    /// AAC (ADTS).
    Aac,
    /// MP4, що починається з індексу: AAC чи ALAC.
    Mp4,
    /// FLAC.
    Flac,
    /// Ogg: Vorbis, Opus чи FLAC.
    Ogg,
    /// WAV: звичайний PCM.
    Wav,
}

impl SongSort {
    /// Контейнер і кодеки в ньому.
    const fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Mp3 => ("mp3", "mp3float,mp3"),
            Self::Aac => ("aac", "aac"),
            Self::Mp4 => ("mov", "aac,alac,mp3float,mp3"),
            Self::Flac => ("flac", "flac"),
            Self::Ogg => ("ogg", "vorbis,opus,flac"),
            Self::Wav => ("wav", "pcm_u8,pcm_s16le,pcm_s24le,pcm_s32le,pcm_f32le"),
        }
    }
}

/// Сторона кружечка: квадрат, як в офіційних застосунків.
pub const ROUND_SIDE: u16 = 384;
/// Сторона його обкладинки: більшої сервер не бере.
const STILL_SIDE: u16 = 320;
/// Вхід кружечка. Чужих байтів тут немає, але вхід декодера всюди однаково вузький.
const TAPE: &str = "-filter_threads 1 -protocol_whitelist pipe -format_whitelist avi \
                    -codec_whitelist rawvideo,pcm_s16le -max_streams 2 -probesize 5000000 \
                    -analyzeduration 0 -threads 1 -f avi -i pipe:0 -map_metadata -1 \
                    -fflags +bitexact";

/// Середина кадру квадратом зі стороною `side`.
fn square(side: u16) -> String {
    let short = "min(iw\\,ih)";
    format!("crop={short}:{short},scale={side}:{side}")
}

/// Формати відео з Telegram. Кодеки — ті, якими знімають і стискають телефони: решта сотень
/// декодерів чужим байтам недосяжна.
const FILM: &str = "-filter_threads 1 -protocol_whitelist pipe -format_whitelist mov \
                    -codec_whitelist h264,hevc,aac,mp3float,mp3 -max_streams 8 \
                    -probesize 262144 -analyzeduration 0";

impl Decode {
    fn arguments(self) -> Vec<String> {
        let mut all = words("-nostdin -hide_banner -nostats -v quiet -max_alloc 67108864");
        match self {
            Self::Voice { from, tempo } => {
                all.extend(words(
                    "-filter_threads 1 -protocol_whitelist pipe -format_whitelist ogg \
                     -codec_whitelist libopus,opus -probesize 262144 -analyzeduration 0 \
                     -max_streams 1 -threads 1 -f ogg -c:a libopus -i pipe:0 -map 0:a:0 -vn -sn \
                     -dn",
                ));
                // Сокет не перемотати, тож декодер іде від початку й зайве відкидає: година — це
                // чотири секунди, звичайне голосове — частки секунди.
                let from = from.as_millis();
                let mut filter = format!("atrim=start={from}ms,asetpts=PTS-STARTPTS");
                if tempo != 100 {
                    filter = format!("{filter},atempo={}", share(tempo));
                }
                all.extend(["-af".to_owned(), filter]);
                all.extend(words("-ac 1 -c:a pcm_s16le -f s16le pipe:1"));
                let last = all.len().saturating_sub(5);
                all.splice(last..last, ["-ar".to_owned(), RATE.to_owned()]);
            }
            Self::Song { sort, from, jump } => {
                let (container, codecs) = sort.names();
                all.extend(words("-filter_threads 1 -protocol_whitelist pipe"));
                all.extend(
                    ["-format_whitelist", container, "-codec_whitelist", codecs].map(str::to_owned),
                );
                // Обкладинка всередині — теж потік: її минаємо, не розбираючи.
                all.extend(words(
                    "-max_streams 8 -probesize 262144 -analyzeduration 0 -threads 1 -f",
                ));
                all.push(container.to_owned());
                all.extend(seek(from, jump));
                all.extend(words("-i pipe:0 -map 0:a:0 -vn -sn -dn"));
                if !jump {
                    let from = seconds(from);
                    let filter = format!("atrim=start={from},asetpts=PTS-STARTPTS");
                    all.extend(["-af".to_owned(), filter]);
                }
                all.extend(["-ac", "2", "-ar", RATE].map(str::to_owned));
                all.extend(words("-c:a pcm_s16le -f s16le pipe:1"));
            }
            Self::Record => {
                all.extend(words(
                    "-filter_threads 1 -protocol_whitelist pipe -f s16le -ch_layout mono",
                ));
                all.extend(["-ar".to_owned(), RATE.to_owned()]);
                all.extend(words(
                    "-i pipe:0 -map 0:a:0 -c:a libopus -b:a 32k -application voip \
                     -map_metadata -1 -flags:a +bitexact -fflags +bitexact -f ogg pipe:1",
                ));
            }
            Self::Round => {
                all.extend(words(TAPE));
                all.extend(words("-map 0:v:0 -map 0:a:0 -sn -dn"));
                let shape = format!("{},format=yuv420p", square(ROUND_SIDE));
                all.extend(["-vf".to_owned(), shape]);
                // Хвилина з такою межею — до 10 МБ: більшого сервер кружечком не вважає. Без
                // B-кадрів порядок показу — це й порядок у файлі.
                all.extend(words(
                    "-c:v libx264 -preset veryfast -profile:v main -bf 0 -g 50 -b:v 1000k \
                     -maxrate 1200k -bufsize 2400k -threads 2 -flags:v +bitexact \
                     -c:a aac -b:a 64k -flags:a +bitexact \
                     -flvflags no_duration_filesize -f flv pipe:1",
                ));
            }
            Self::Still => {
                all.extend(words(TAPE));
                all.extend(words("-map 0:v:0 -an -sn -dn -frames:v 1"));
                all.extend(["-vf".to_owned(), square(STILL_SIDE)]);
                all.extend(words(
                    "-c:v mjpeg -pix_fmt yuvj420p -q:v 5 -threads 1 -flags:v +bitexact \
                     -f image2pipe pipe:1",
                ));
            }
            Self::Clip {
                width,
                height,
                rate,
                frames,
            } => {
                all.extend(words(
                    "-protocol_whitelist pipe -format_whitelist matroska,webm \
                     -codec_whitelist libvpx-vp9 -max_pixels 262144 -max_streams 2 -threads 1 \
                     -f matroska -c:v libvpx-vp9 -i pipe:0 -filter_threads 1 -map 0:v:0 \
                     -an -sn -dn",
                ));
                all.extend(["-frames:v".to_owned(), frames.to_string()]);
                let shape = format!("fps={rate},scale={width}:{height},format=rgba");
                all.extend(["-vf".to_owned(), shape]);
                all.extend(words("-pix_fmt rgba -f rawvideo pipe:1"));
            }
            Self::Film {
                from,
                jump,
                width,
                height,
                rate,
                tempo,
                again,
                alone,
                ..
            } => {
                all.extend(words(FILM));
                let (pixels, threads) = if alone {
                    (PIXELS_ALONE, 2)
                } else {
                    (PIXELS, 4)
                };
                all.extend(["-max_pixels".to_owned(), pixels.to_string()]);
                all.extend(["-threads".to_owned(), threads.to_string()]);
                all.extend(words("-f mov"));
                all.extend(seek(from, jump));
                all.extend(words("-i pipe:0 -map 0:v:0 -an -sn -dn"));
                let mut shape = format!("fps={rate},scale={width}:{height}");
                if tempo != 100 {
                    shape = format!("setpts=PTS/{},{shape}", share(tempo));
                }
                if !jump {
                    // Час — знову від нуля: інакше порожнє місце на початку заповнили б копії кадру.
                    let from = seconds(from);
                    shape = format!("trim=start={from},setpts=PTS-STARTPTS,{shape}");
                }
                if let Some(frames) = again {
                    // Повторюємо вже зменшене й ще не розгорнуте в RGBA: так його втричі менше.
                    shape = format!("{shape},format=yuv420p,loop=loop=-1:size={frames}");
                }
                all.extend(["-vf".to_owned(), format!("{shape},format=rgba")]);
                all.extend(words("-pix_fmt rgba -f rawvideo pipe:1"));
            }
            Self::Track {
                from,
                jump,
                tempo,
                volume,
                ..
            } => {
                all.extend(words(FILM));
                all.extend(words("-threads 1 -f mov"));
                all.extend(seek(from, jump));
                all.extend(words("-i pipe:0 -map 0:a:0 -vn -sn -dn"));
                let mut filters = Vec::new();
                if !jump {
                    let from = seconds(from);
                    filters.push(format!("atrim=start={from},asetpts=PTS-STARTPTS"));
                }
                if volume != 100 {
                    filters.push(format!("volume={}", share(volume.into())));
                }
                if tempo != 100 {
                    filters.push(format!("atempo={}", share(tempo)));
                }
                if !filters.is_empty() {
                    all.extend(["-af".to_owned(), filters.join(",")]);
                }
                all.extend(words("-ac 1"));
                all.extend(["-ar".to_owned(), RATE.to_owned()]);
                all.extend(words("-c:a pcm_s16le -f s16le pipe:1"));
            }
            Self::Cover { width, height } => {
                all.extend(words(FILM));
                all.extend(["-max_pixels".to_owned(), PIXELS.to_string()]);
                // Кожен потік тримає ще по кадру наперед, а потрібен один.
                all.extend(words(
                    "-threads 1 -f mov -i pipe:0 -map 0:v:0 -an -sn -dn -frames:v 1",
                ));
                let shape = format!("scale={width}:{height},format=rgb24");
                all.extend(["-vf".to_owned(), shape]);
                all.extend(words(
                    "-map_metadata -1 -fflags +bitexact -c:v png -f image2pipe pipe:1",
                ));
            }
        }
        all
    }
}

impl Decode {
    fn limits(self) -> Limits {
        let (memory, cpu) = match self {
            Self::Voice { .. } | Self::Clip { .. } | Self::Song { .. } | Self::Still => {
                (MEMORY, CPU)
            }
            Self::Round => (MEMORY, CPU_ROUND),
            Self::Record => (MEMORY, CPU_RECORD),
            Self::Film { .. } | Self::Track { .. } | Self::Cover { .. } => {
                (MEMORY_FILM, self.film_time())
            }
        };
        Limits { memory, cpu }
    }

    fn film_time(self) -> u64 {
        match self {
            // Повторює, доки на неї дивляться.
            Self::Film { again: Some(_), .. } => CPU_RECORD,
            Self::Film { length, .. } | Self::Track { length, .. } => {
                let work = length.as_secs().saturating_mul(CPU_FILM);
                work.saturating_add(CPU)
            }
            _ => CPU,
        }
    }
}

fn seek(from: Duration, jump: bool) -> Vec<String> {
    let seek = jump.then(|| ["-ss".to_owned(), seconds(from)]);
    seek.into_iter().flatten().collect()
}

/// Відсотки часткою: 150 — `1.50`.
fn share(percent: u16) -> String {
    format!("{}.{:02}", percent / 100, percent % 100)
}

fn seconds(from: Duration) -> String {
    format!("{}.{:03}", from.as_secs(), from.subsec_millis())
}

fn words(text: &str) -> Vec<String> {
    text.split_ascii_whitespace().map(str::to_owned).collect()
}

/// Канал в один бік: звідки читати й куди писати. Чужий процес його не успадкує й не відкриє.
///
/// # Errors
/// Помилка ОС.
pub fn channel() -> io::Result<(OwnedFd, OwnedFd)> {
    let (from, to) = UnixStream::pair()?;
    from.shutdown(Shutdown::Write)?;
    Ok((from.into(), to.into()))
}

/// Канал, у який окремий потік пише ці байти: увесь файл у буфер не влізе, а чекати на декодер
/// головному потоку не можна. Декодера вбили — потік забуває байти й виходить.
///
/// # Errors
/// Помилка ОС.
pub fn feed(bytes: Vec<u8>) -> io::Result<OwnedFd> {
    let (from, to) = channel()?;
    let thread = std::thread::Builder::new().name("kg-feed".into());
    // Не дописав — декодер уже скінчив або вбитий, і чим, скаже його вихід.
    thread.spawn(move || File::from(to).write_all(&bytes))?;
    Ok(from)
}

/// Пише в канал, скільки туди влізе, і не чекає. `Some(0)` — місця немає, `None` — читати вже нікому.
#[must_use]
pub fn offer(channel: &OwnedFd, bytes: &[u8]) -> Option<usize> {
    let flags = SendFlags::DONTWAIT | SendFlags::NOSIGNAL;
    match send(channel, bytes, flags) {
        Ok(sent) => Some(sent),
        Err(Errno::AGAIN | Errno::INTR | Errno::NOBUFS) => Some(0),
        Err(_) => None,
    }
}

/// Читає з каналу, що там уже є, до `most` байтів, і не чекає. `None` — поки нічого, порожньо — нічого
/// й не буде.
#[must_use]
pub fn take(channel: &OwnedFd, most: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; most];
    match recv(channel, &mut bytes, RecvFlags::DONTWAIT) {
        Ok((read, _)) => {
            bytes.truncate(read);
            Some(bytes)
        }
        Err(Errno::AGAIN | Errno::INTR) => None,
        Err(_) => Some(Vec::new()),
    }
}

/// Чи є що читати з каналу: `None` — ще невідомо, `Some(false)` — нічого й не буде. Не чекає.
#[must_use]
pub fn has_bytes(channel: &OwnedFd) -> Option<bool> {
    let flags = RecvFlags::PEEK | RecvFlags::DONTWAIT;
    match recv(channel, &mut [0_u8; 1], flags) {
        Ok((read, _)) => Some(read > 0),
        Err(Errno::AGAIN | Errno::INTR) => None,
        Err(_) => Some(false),
    }
}

/// Запускає декодер: читає `input` ([`feed`], а для того, що записують, — [`channel`]), пише в
/// `output`. Лише з головного потоку.
///
/// # Errors
/// [`SpawnError::Os`] з `ENOENT` — FFmpeg не встановлено.
pub fn decode(what: Decode, input: OwnedFd, output: OwnedFd) -> Result<Child, SpawnError> {
    let filter = crate::seccomp::decoder_filter().map_err(|_| SpawnError::NoFilter)?;
    let limits = what.limits();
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
    sound("--playback", "Music", "1", input, null(true)?)
}

/// Те саме, але стерео: музика.
///
/// # Errors
/// [`SpawnError`].
pub fn stereo(input: OwnedFd) -> Result<Child, SpawnError> {
    sound("--playback", "Music", "2", input, null(true)?)
}

/// Пише звук мікрофона в `output`, доки процес живий. Лише з головного потоку.
///
/// # Errors
/// [`SpawnError`].
pub fn microphone(output: OwnedFd) -> Result<Child, SpawnError> {
    sound("--record", "Communication", "1", null(false)?, output)
}

fn null(write: bool) -> Result<OwnedFd, SpawnError> {
    let file = File::options()
        .read(!write)
        .write(write)
        .open("/dev/null")?;
    Ok(file.into())
}

fn sound(
    mode: &str,
    role: &str,
    channels: &str,
    input: OwnedFd,
    output: OwnedFd,
) -> Result<Child, SpawnError> {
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
        channels,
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
    use std::io::Read;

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
            Decode::Song {
                sort: SongSort::Mp4,
                from: Duration::from_millis(1500),
                jump: true,
            },
            Decode::Song {
                sort: SongSort::Flac,
                from: Duration::ZERO,
                jump: false,
            },
            Decode::Record,
            Decode::Round,
            Decode::Still,
            Decode::Clip {
                width: 512,
                height: 300,
                rate: 30,
                frames: 180,
            },
            FILM_AT_41,
            Decode::Track {
                from: Duration::from_millis(41_500),
                jump: false,
                length: Duration::from_secs(600),
                tempo: 200,
                volume: 40,
            },
            Decode::Cover {
                width: 320,
                height: 180,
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

    const FILM_AT_41: Decode = Decode::Film {
        from: Duration::from_millis(41_050),
        jump: true,
        length: Duration::from_secs(600),
        width: 640,
        height: 360,
        rate: 30,
        tempo: 100,
        again: None,
        alone: false,
    };

    #[test]
    fn a_long_film_has_time_to_play() {
        assert_eq!(FILM_AT_41.limits().cpu, 60 + 8 * 600);
        let far = FILM_AT_41.arguments().join(" ");
        assert!(far.contains(" -ss 41.050 -i ") && !far.contains("trim"));
        let mut gif = FILM_AT_41;
        if let Decode::Film {
            again, alone, jump, ..
        } = &mut gif
        {
            (*again, *alone, *jump) = (Some(90), true, false);
        }
        let gif = gif.arguments().join(" ");
        assert!(gif.contains(" -max_pixels 4194304 "));
        assert!(gif.contains(" trim=start=41.050,setpts=PTS-STARTPTS,fps=30,"));
        assert!(!gif.contains(" -ss "));
        assert!(gif.contains("scale=640:360,format=yuv420p,loop=loop=-1:size=90,format=rgba "));
    }

    /// Пришвидшене лічить час від місця, з якого грають, і звук не розходиться з кадрами.
    #[test]
    fn speed_and_volume_reach_both_decoders() {
        let mut film = FILM_AT_41;
        if let Decode::Film { tempo, jump, .. } = &mut film {
            (*tempo, *jump) = (150, false);
        }
        let film = film.arguments().join(" ");
        assert!(film.contains("setpts=PTS-STARTPTS,setpts=PTS/1.50,fps=30,scale="));
        let track = |jump, tempo, volume| {
            let track = Decode::Track {
                from: Duration::from_secs(1),
                jump,
                length: Duration::from_secs(9),
                tempo,
                volume,
            };
            track.arguments().join(" ")
        };
        let whole = track(false, 200, 5);
        let filters = "asetpts=PTS-STARTPTS,volume=0.05,atempo=2.00 -ac 1 ";
        assert!(whole.contains(filters), "{whole}");
        assert!(track(true, 100, 0).contains(" -af volume=0.00 -ac 1 "));
        assert!(!track(true, 100, 100).contains("-af"));
    }

    #[test]
    fn a_channel_goes_one_way() {
        let (from, to) = channel().unwrap();
        assert_eq!(has_bytes(&from), None);
        File::from(to.try_clone().unwrap()).write_all(b"x").unwrap();
        assert_eq!(
            (has_bytes(&from), has_bytes(&from)),
            (Some(true), Some(true))
        );
        assert!(
            File::from(from.try_clone().unwrap())
                .write_all(b"x")
                .is_err()
        );
        let mut read = [0; 1];
        File::from(from.try_clone().unwrap())
            .read_exact(&mut read)
            .unwrap();
        // Без очікування: скільки влізло, стільки й узято.
        let much = vec![1; 1 << 22];
        let taken = offer(&to, &much).unwrap();
        assert!((1..much.len()).contains(&taken));
        while offer(&to, &much) != Some(0) {}
        let (closed, gone) = channel().unwrap();
        drop(closed);
        assert_eq!(offer(&gone, b"x"), None);
        drop(to);
        let mut rest = Vec::new();
        File::from(from.try_clone().unwrap())
            .read_to_end(&mut rest)
            .unwrap();
        assert!(rest.len() >= taken);
        assert_eq!(has_bytes(&from), Some(false));
        // Файл більший за буфер чекає в потоці, а не в нас; ніхто не читає — потік виходить.
        drop(feed(vec![1; 1 << 20]).unwrap());
        let mut all = Vec::new();
        File::from(feed(vec![1; 1 << 20]).unwrap())
            .read_to_end(&mut all)
            .unwrap();
        assert_eq!(all.len(), 1 << 20);
    }

    #[test]
    fn numbers_reach_the_decoder() {
        let voice = |from, tempo| {
            let from = Duration::from_millis(from);
            Decode::Voice { from, tempo }.arguments().join(" ")
        };
        let cut = " -af atrim=start=61500ms,asetpts=PTS-STARTPTS";
        assert!(voice(61_500, 100).contains(&format!("{cut} -ac 1 -ar 48000 -c:a pcm_s16le ")));
        assert!(voice(61_500, 150).contains(&format!("{cut},atempo=1.50 -ac 1 ")));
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
