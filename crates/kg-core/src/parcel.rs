//! Перетягнуте у вікно й скопійована картинка: приходять від тримача вікна каналом, повз UI
//! (`AUDIT.md` S240).
//!
//! Чужа програма пише в канал скільки й коли захоче, тож у читання є і межа, і строк, а читає його
//! головний цикл порціями, не чекаючи. Шлях, який назвала вона, — такий самий, як вибраний у
//! діалозі: файл людина вхопила сама. UI його не чує й підмінити не може.

mod list;

use std::io::{ErrorKind, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_ipc::{FileTrouble, PICTURE_MAX};
use kg_platform_linux::ipc_pair;

use crate::seat::Seat;
use crate::ui::Lost;

/// Скільки чекати, доки чужа програма допише. Картинку вона ще мусить стиснути.
const PATIENCE: Duration = Duration::from_secs(10);
/// Скільки на все: програма, яка шле по байту, інакше тримала б нас вічно.
const LONGEST: Duration = Duration::from_secs(60);
/// Найдовший перелік файлів: десять шляхів, кожен байт — трьома.
const LIST_MAX: usize = 128 * 1024;
/// Байтів за один оберт головного циклу.
const TURN: usize = 1024 * 1024;

/// Чого чекаємо.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// Перелік файлів.
    Files,
    /// Картинку.
    Picture,
}

/// Що прийшло.
pub(crate) enum Given {
    Files(Vec<PathBuf>),
    Picture(Vec<u8>),
}

/// Канал, у який пише чужа програма. `Drop` його закриває.
pub(crate) struct Parcel {
    /// Для кого: лише того, хто на екрані.
    pub(crate) seat: Seat,
    what: What,
    socket: UnixStream,
    bytes: Vec<u8>,
    by: Option<Instant>,
    last: Option<Instant>,
}

impl Parcel {
    /// Другим — кінець для чужої програми.
    pub(crate) fn new(seat: Seat, what: What) -> Result<(Self, OwnedFd), Lost> {
        let (ours, theirs) = ipc_pair().map_err(|_| Lost)?;
        let socket = UnixStream::from(ours);
        socket.set_nonblocking(true).map_err(|_| Lost)?;
        let parcel = Self {
            seat,
            what,
            socket,
            bytes: Vec::new(),
            by: Instant::now().checked_add(PATIENCE),
            last: Instant::now().checked_add(LONGEST),
        };
        Ok((parcel, theirs))
    }

    /// Стає читабельним, коли є що читати або чужа програма закінчила.
    pub(crate) fn socket(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }

    /// Чи тягнуть файли: композитору треба сказати, що їх узято.
    pub(crate) fn is_drop(&self) -> bool {
        self.what == What::Files
    }

    pub(crate) const fn deadline(&self) -> Option<Instant> {
        self.by
    }

    /// `None` — ще не все.
    pub(crate) fn read(&mut self) -> Option<Result<Given, FileTrouble>> {
        let most = match self.what {
            What::Files => LIST_MAX,
            What::Picture => usize::try_from(PICTURE_MAX).unwrap_or(usize::MAX),
        };
        // На байт більше за межу: інакше завелике не відрізнити від рівно такого.
        let left = most.saturating_add(1).saturating_sub(self.bytes.len());
        let turn = u64::try_from(left.min(TURN)).unwrap_or(u64::MAX);
        let before = self.bytes.len();
        match (&self.socket).take(turn).read_to_end(&mut self.bytes) {
            // Кінець потоку чи лише кінець порції.
            Ok(_) if self.bytes.len() > most => Some(Err(FileTrouble::TooLarge)),
            Ok(read) if read as u64 == turn => None,
            Ok(_) => Some(self.finish()),
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if self.bytes.len() > most {
                    return Some(Err(FileTrouble::TooLarge));
                }
                let now = Instant::now();
                // Дописує — хай і поволі: строк рахується від останнього байта, але не довше за
                // спільний.
                if self.bytes.len() > before {
                    self.by = now.checked_add(PATIENCE).min(self.last);
                }
                let late = self.by.is_none_or(|by| now >= by);
                late.then_some(Err(FileTrouble::Failed))
            }
            Err(_) => Some(Err(FileTrouble::Failed)),
        }
    }

    fn finish(&mut self) -> Result<Given, FileTrouble> {
        let bytes = std::mem::take(&mut self.bytes);
        match self.what {
            // Порожньо — у буфері не картинка, або її вже немає.
            What::Picture if bytes.is_empty() => Err(FileTrouble::Gone),
            What::Picture => Ok(Given::Picture(bytes)),
            What::Files => list::files(&bytes).map(Given::Files),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Write;

    use super::*;

    fn pair(what: What) -> (Parcel, UnixStream) {
        let (parcel, theirs) = Parcel::new(Seat::NOBODY, what).unwrap();
        (parcel, theirs.into())
    }

    #[test]
    fn a_picture_comes_in_parts_and_ends_with_the_stream() {
        let (mut parcel, mut theirs) = pair(What::Picture);
        assert!(parcel.read().is_none());
        theirs.write_all(&[7; 100]).unwrap();
        assert!(parcel.read().is_none());
        theirs.write_all(&[7; 50]).unwrap();
        drop(theirs);
        let Some(Ok(Given::Picture(bytes))) = parcel.read() else {
            panic!("ще не все");
        };
        assert_eq!(bytes, [7; 150]);
    }

    #[test]
    fn silence_and_floods_end_too() {
        let (mut parcel, theirs) = pair(What::Files);
        parcel.by = Some(Instant::now());
        assert!(matches!(parcel.read(), Some(Err(FileTrouble::Failed))));
        drop(theirs);
        let (mut parcel, mut theirs) = pair(What::Files);
        let writer = std::thread::spawn(move || {
            // Читач піде раніше, ніж усе це влізе.
            let _ = theirs.write_all(&vec![b'a'; LIST_MAX * 4]);
        });
        let why = loop {
            if let Some(Err(why)) = parcel.read() {
                break why;
            }
        };
        assert_eq!(why, FileTrouble::TooLarge);
        drop(parcel);
        writer.join().unwrap();
        let (mut parcel, theirs) = pair(What::Picture);
        drop(theirs);
        assert!(matches!(parcel.read(), Some(Err(FileTrouble::Gone))));
        // Пише по байту: свіжий байт відсуває строк, але не за спільний.
        let (mut parcel, mut theirs) = pair(What::Picture);
        theirs.write_all(&[7]).unwrap();
        assert!(parcel.read().is_none() && parcel.by < parcel.last);
        parcel.last = Some(Instant::now());
        theirs.write_all(&[7]).unwrap();
        assert!(matches!(parcel.read(), Some(Err(FileTrouble::Failed))));
    }
}
