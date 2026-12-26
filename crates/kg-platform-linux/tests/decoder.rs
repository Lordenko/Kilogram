//! Декодер голосових, відео й відеостікерів — справжній FFmpeg у справжній пісочниці. Без libtest: запуск
//! дочірнього — лише з головного потоку. Звуку й мікрофона тут немає.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux {
    use std::io::{Read, Write};
    use std::os::fd::OwnedFd;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use kg_platform_linux::{Child, Decode, channel, decode, feed};

    /// Готує взірець тим самим FFmpeg, але без пісочниці.
    fn made(arguments: &str) -> Vec<u8> {
        let made = Command::new("/usr/bin/ffmpeg")
            .args("-nostdin -v error".split(' '))
            .args(arguments.split(' '))
            .arg("pipe:1")
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        assert!(made.status.success(), "{arguments}");
        made.stdout
    }

    fn started(what: Decode, input: OwnedFd) -> (Child, std::fs::File) {
        let (from, to) = channel().unwrap();
        (decode(what, input, to).unwrap(), from.into())
    }

    fn done(what: Decode, input: &[u8]) -> (Vec<u8>, bool) {
        let (mut child, mut from) = started(what, feed(input.to_vec()).unwrap());
        let mut out = Vec::new();
        from.read_to_end(&mut out).unwrap();
        (out, child.wait().unwrap().success())
    }

    /// Межа дампа, яку бачить дочірній.
    fn core_limit() -> String {
        let (input, _keep) = channel().unwrap();
        let (mut child, _from) = started(Decode::Record, input);
        let limits = std::fs::read_to_string(format!("/proc/{}/limits", child.id())).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        let line = limits
            .lines()
            .find_map(|line| line.strip_prefix("Max core file size"));
        let words: Vec<_> = line.unwrap().split_whitespace().take(2).collect();
        words.join(" ")
    }

    fn voice(from: u64, tempo: u16) -> Decode {
        Decode::Voice {
            from: Duration::from_millis(from),
            tempo,
        }
    }

    const CLIP: Decode = Decode::Clip {
        width: 100,
        height: 60,
        rate: 30,
        frames: 60,
    };

    fn film(from: u64, again: Option<u32>) -> Decode {
        Decode::Film {
            from: Duration::from_millis(from),
            jump: false,
            length: Duration::from_secs(2),
            width: 64,
            height: 36,
            rate: 30,
            tempo: 100,
            again,
            alone: again.is_some(),
        }
    }

    /// Те саме, але з перемоткою.
    fn far(from: u64) -> Decode {
        let mut film = film(from, None);
        if let Decode::Film { jump, .. } = &mut film {
            *jump = true;
        }
        film
    }

    fn track(from: u64) -> Decode {
        Decode::Track {
            from: Duration::from_millis(from),
            jump: false,
            length: Duration::from_secs(2),
            tempo: 100,
            volume: 100,
        }
    }

    const COVER: Decode = Decode::Cover {
        width: 64,
        height: 36,
    };

    /// Байтів у кадрі [`film`].
    const FRAME: usize = 64 * 36 * 4;

    /// Відео, як його віддає сервер: індекс спереду, але фрагментів немає.
    fn mp4(name: &str, video: &str) -> Vec<u8> {
        let path = std::env::temp_dir().join(format!("kg-{}-{name}.mp4", std::process::id()));
        let made = Command::new("/usr/bin/ffmpeg")
            .args("-nostdin -y -v error -f lavfi -i testsrc2=s=128x72:r=30:d=2".split(' '))
            .args("-f lavfi -i sine=frequency=440:duration=2".split(' '))
            .args(video.split(' '))
            .args("-g 30 -c:a aac -movflags +faststart".split(' '))
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success(), "{video}");
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        bytes
    }

    fn loudest(sound: &[u8]) -> u16 {
        let samples = sound.as_chunks::<2>().0.iter();
        let loud = samples.map(|s| i16::from_le_bytes(*s).unsigned_abs());
        loud.max().unwrap_or(0)
    }

    /// Мілісекунд звуку, 96 байтів кожна.
    fn length(sound: &[u8]) -> usize {
        sound.len() / 96
    }

    fn near(got: usize, expected: usize) {
        assert!(got.abs_diff(expected) <= 60, "{got} ms, not {expected}");
    }

    pub fn main() {
        if !std::path::Path::new("/usr/bin/ffmpeg").exists() {
            // На CI він мусить бути: інакше цю перевірку ніхто б і не помітив.
            assert!(std::env::var_os("CI").is_none(), "no ffmpeg");
            println!("skipped: no ffmpeg");
            return;
        }
        // Ядро тримає відкритим більше, ніж дозволено декодеру: на запуск це не впливає.
        let open = || std::fs::File::open("/dev/null").unwrap();
        let _many: Vec<_> = std::iter::repeat_with(open).take(40).collect();
        assert_eq!(
            core_limit(),
            "1 1",
            "a dump of a voice could reach the disk"
        );
        let tone = "-f lavfi -i sine=frequency=440:duration=2:sample_rate=48000";
        let ogg = made(&format!("{tone} -c:a libopus -b:a 32k -f ogg"));

        let (sound, fine) = done(voice(0, 100), &ogg);
        assert!(fine && loudest(&sound) > 1000);
        near(length(&sound), 2000);
        near(length(&done(voice(1500, 100), &ogg).0), 500);
        near(length(&done(voice(1000, 200), &ogg).0), 500);
        let (nothing, fine) = done(voice(5000, 100), &ogg);
        assert!(fine && nothing.is_empty());
        near(length(&done(voice(0, 200), &ogg).0), 1000);
        near(length(&done(voice(0, 150), &ogg).0), 1333);
        println!("ok  voice");

        // Записане читається назад, і версії декодера, тобто системи, у ньому немає.
        let (again, to) = channel().unwrap();
        let (mut child, mut from) = started(Decode::Record, again);
        let writer = std::thread::spawn(move || std::fs::File::from(to).write_all(&sound));
        let mut own = Vec::new();
        from.read_to_end(&mut own).unwrap();
        writer.join().unwrap().unwrap();
        assert!(child.wait().unwrap().success() && own.starts_with(b"OggS"));
        near(length(&done(voice(0, 100), &own).0), 2000);
        let version = |w: &[u8]| w.starts_with(b"Lav") && w[4].is_ascii_digit();
        assert!(!own.windows(5).any(version));
        println!("ok  record");

        // Ліва половина прозора: альфа доходить, а розмір кадру — той, якого просили.
        let clear = "-f lavfi -i color=red@0.0:s=200x120:r=30:d=1,format=yuva420p";
        let solid = "-f lavfi -i color=red@1.0:s=100x120:r=30:d=1,format=yuva420p";
        let filter = "-filter_complex [0][1]overlay=x=100:format=auto,format=yuva420p";
        let vp9 = "-c:v libvpx-vp9 -b:v 300k -deadline realtime -auto-alt-ref 0 -f webm";
        let webm = made(&format!("{clear} {solid} {filter} {vp9}"));
        let (frames, fine) = done(CLIP, &webm);
        assert!(fine);
        assert_eq!(frames.len(), 30 * 100 * 60 * 4);
        let pixel = |x: usize| &frames[(30 * 100 + x) * 4..][..4];
        assert!(pixel(20)[3] < 8, "{:?}", pixel(20));
        assert!(pixel(80)[0] > 200 && pixel(80)[3] > 247, "{:?}", pixel(80));
        println!("ok  clip");

        let h264 = mp4("h264", "-c:v libx264 -preset ultrafast -bf 2");
        let (frames, fine) = done(film(0, None), &h264);
        assert!(fine);
        assert_eq!(frames.len(), 60 * FRAME);
        assert!(
            frames
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
        // Від іншого місця — той самий кадр, хоч він і не ключовий: і відкинувши зайве, і з перемоткою.
        for what in [film(1500, None), far(1500)] {
            let (late, fine) = done(what, &h264);
            assert!(fine && late.len() == 15 * FRAME);
            assert!(late[..FRAME] == frames[45 * FRAME..46 * FRAME]);
        }
        // Кадр справжнього відео не влазить у буфер FFmpeg: розпізнавши потоки, назад у каналі він уже
        // не вернеться. З перемоткою до близького місця кадрів тут немає зовсім, а код — успіх.
        let real = mp4("real", "-s 1280x720 -c:v libx264 -preset ultrafast -qp 8");
        assert!(real.len() > 2 << 20, "{}", real.len());
        let (frames, fine) = done(film(0, None), &real);
        assert!(fine && frames.len() == 60 * FRAME);
        let (late, fine) = done(film(700, None), &real);
        assert!(fine && late.len() == 39 * FRAME);
        assert!(late[..FRAME] == frames[21 * FRAME..22 * FRAME]);
        near(length(&done(track(700), &real).0), 1300);
        let (sound, fine) = done(track(0), &h264);
        assert!(fine && loudest(&sound) > 1000);
        near(length(&sound), 2000);
        near(length(&done(track(1500), &h264).0), 500);
        // Удвічі швидше: кадрів і звуку вдвічі менше, а йдуть вони тими самими кроками.
        let mut fast = film(0, None);
        if let Decode::Film { tempo, .. } = &mut fast {
            *tempo = 200;
        }
        let (quick, fine) = done(fast, &h264);
        assert!(fine && quick.len() == 30 * FRAME, "{}", quick.len() / FRAME);
        let own = |volume| Decode::Track {
            from: Duration::ZERO,
            jump: false,
            length: Duration::from_secs(2),
            tempo: 200,
            volume,
        };
        near(length(&done(own(100), &h264).0), 1000);
        let quiet = loudest(&done(own(10), &h264).0);
        assert!((1..loudest(&sound) / 5).contains(&quiet), "{quiet}");
        assert_eq!(loudest(&done(own(0), &h264).0), 0);
        // Анімація йде по колу без кінця, доки її не вб'ють.
        let (mut child, mut from) = started(film(0, Some(90)), feed(h264.clone()).unwrap());
        let mut rounds = vec![0; 150 * FRAME];
        from.read_exact(&mut rounds).unwrap();
        assert!(rounds[..60 * FRAME] == rounds[60 * FRAME..120 * FRAME]);
        assert!(child.try_wait().unwrap().is_none());
        child.kill().unwrap();
        println!("ok  film");

        // Обкладинка — перший кадр картинкою саме такого розміру, і системи в ній не видно.
        let (cover, fine) = done(COVER, &h264);
        assert!(fine && cover.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(cover[16..24], [0, 0, 0, 64, 0, 0, 0, 36]);
        assert!(cover.ends_with(b"IEND\xae\x42\x60\x82") && !cover.windows(5).any(version));
        assert!(!cover.windows(4).any(|word| word == b"tEXt"));
        println!("ok  cover");

        // Не те, чим назвалось: контейнер і кодек вибираємо ми, а не файл.
        let mpeg4 = mp4("mpeg4", "-c:v mpeg4");
        let wav = made(&format!("{tone} -f wav"));
        let vorbis = made(&format!("{tone} -c:a flac -f ogg"));
        let vp8 = made("-f lavfi -i color=red:s=200x120:r=30:d=1 -c:v libvpx -f webm");
        for (what, input) in [
            (voice(0, 100), wav.as_slice()),
            (voice(0, 100), &vorbis),
            (voice(0, 100), &webm),
            (voice(0, 100), b""),
            (voice(0, 100), &[7; 5000]),
            (CLIP, &ogg),
            (CLIP, &vp8),
            (CLIP, &webm[..webm.len() / 20]),
            (film(0, None), &webm),
            (film(0, None), &mpeg4),
            (film(0, None), &h264[..h264.len() / 20]),
            (COVER, &webm),
            (COVER, &mpeg4),
            (COVER, &h264[..h264.len() / 20]),
            (track(0), &ogg),
            (track(0), &[7; 5000]),
        ] {
            let (out, _) = done(what, input);
            assert!(out.is_empty(), "{what:?}: {} bytes", out.len());
        }
        println!("ok  strangers");

        // Ніхто не читає — декодер чекає, а не копить; убитий — зникає одразу.
        let (mut child, from) = started(CLIP, feed(webm).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        assert!(child.try_wait().unwrap().is_none());
        // Чуже око: `/proc/<pid>/fd` відкрив би `pipe` чи файл, хоч пам'ять і закрито (S140).
        for fd in ["0", "1"] {
            let path = format!("/proc/{}/fd/{fd}", child.id());
            let error = std::fs::File::open(path).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(libc::ENXIO), "fd {fd}");
        }
        let at = Instant::now();
        child.kill().unwrap();
        drop(from);
        assert!(at.elapsed() < Duration::from_millis(500));
        println!("ok  kill");
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn main() {
    linux::main();
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn main() {}
