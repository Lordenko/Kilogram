//! Повідомлення Wayland і канали, якими вони йдуть: номер об'єкта, довжина з номером дії, тіло з
//! 32-бітних слів; дескриптори — окремо, у тому ж порядку, що й повідомлення.
//!
//! Тут проходять натиснуті клавіші, а серед них — пароль, тож прочитане й відправлене стирається
//! одразу (`AUDIT.md` S200).

use std::collections::VecDeque;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use zeroize::Zeroize;

/// Заголовок повідомлення.
pub(super) const HEAD: usize = 8;
/// Скільки читати за раз.
const PART: usize = 16 * 1024;
/// Скільки дескрипторів libwayland шле разом і готова прийняти.
const FDS: usize = 28;
/// Стільки прийнятих, але ще нікому не потрібних дескрипторів — уже не помилка в порядку, а потік.
const FDS_MAX: usize = 1024;

/// З чого складається тіло повідомлення.
#[derive(Clone, Copy)]
pub(crate) enum Arg {
    /// Число: цілі й дробові нам однакові.
    Word,
    /// Рядок чи масив: довжина й байти, доповнені до слова.
    Bytes,
    /// Дескриптор: у тілі його немає.
    Fd,
    Object,
    /// Номер нового об'єкта.
    New(&'static Interface),
}

/// Одна дія чи подія.
pub(crate) struct Message {
    /// З якої версії вона є.
    pub(super) since: u32,
    /// Чи кінчається нею об'єкт.
    pub(super) ends: bool,
    pub(super) args: &'static [Arg],
}

pub(super) const fn says(since: u32, args: &'static [Arg]) -> Message {
    Message {
        since,
        ends: false,
        args,
    }
}

pub(super) const fn ends(since: u32, args: &'static [Arg]) -> Message {
    Message {
        since,
        ends: true,
        args,
    }
}

pub(crate) struct Interface {
    pub(super) name: &'static str,
    /// Найвища версія, яку ми знаємо.
    pub(super) version: u32,
    pub(super) requests: &'static [Message],
    pub(super) events: &'static [Message],
}

impl Interface {
    /// Кожен інтерфейс — один `static`, тож порівнювати досить адреси.
    pub(super) fn is(&'static self, other: &'static Self) -> bool {
        std::ptr::eq(self, other)
    }

    /// Чим попрощатися з об'єктом за того, хто вже не може.
    pub(super) fn farewell(&self, version: u32) -> Option<u16> {
        let fits = |m: &Message| m.ends && m.args.is_empty() && m.since <= version;
        let at = self.requests.iter().position(fits)?;
        u16::try_from(at).ok()
    }
}

/// Не за протоколом, або з'єднання обірвалось: говорити далі нема з ким.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Broken;

/// Слово за місцем `at`.
pub(super) fn word(body: &[u8], at: usize) -> Result<u32, Broken> {
    let bytes = body.get(at..).and_then(<[u8]>::first_chunk).ok_or(Broken)?;
    Ok(u32::from_ne_bytes(*bytes))
}

pub(super) fn put(body: &mut [u8], at: usize, value: u32) -> Result<(), Broken> {
    let place = body.get_mut(at..).and_then(<[u8]>::first_chunk_mut);
    *place.ok_or(Broken)? = value.to_ne_bytes();
    Ok(())
}

/// Скільки байтів тіла займає рядок чи масив, що починається словом довжини на місці `at`.
pub(super) fn span(body: &[u8], at: usize) -> Result<usize, Broken> {
    let len = usize::try_from(word(body, at)?).map_err(|_| Broken)?;
    let padded = len.checked_next_multiple_of(4).ok_or(Broken)?;
    padded.checked_add(4).ok_or(Broken)
}

/// Рядок на місці `at`, без кінцевого нуля.
pub(super) fn text(body: &[u8], at: usize) -> Result<&[u8], Broken> {
    let len = usize::try_from(word(body, at)?).map_err(|_| Broken)?;
    let start = at.checked_add(4).ok_or(Broken)?;
    let end = start.checked_add(len).ok_or(Broken)?;
    let bytes = body.get(start..end).ok_or(Broken)?;
    bytes.strip_suffix(&[0]).ok_or(Broken)
}

/// Рядок у тілі: довжина з кінцевим нулем і байти, доповнені до слова.
pub(super) fn string(text: &str) -> Result<Vec<u8>, Broken> {
    let len = u32::try_from(text.len()).map_err(|_| Broken)?;
    let mut body = words(&[len.saturating_add(1)]);
    body.extend(text.as_bytes());
    body.push(0);
    body.resize(body.len().next_multiple_of(4), 0);
    Ok(body)
}

/// Тіло повідомлення зі слів.
pub(super) fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_ne_bytes()).collect()
}

/// Стирає перші `count` байтів, а решту зсуває на їхнє місце.
fn forget(bytes: &mut Vec<u8>, count: usize) {
    let count = count.min(bytes.len());
    let left = bytes.len().saturating_sub(count);
    bytes.copy_within(count.., 0);
    if let Some(old) = bytes.get_mut(left..) {
        old.zeroize();
    }
    bytes.truncate(left);
}

/// Те, що прийшло, але ще не розібране.
#[derive(Default)]
pub(crate) struct Inbox {
    bytes: Vec<u8>,
    /// Скільки з них уже розібрано.
    taken: usize,
    pub(super) fds: VecDeque<OwnedFd>,
}

/// Розібраний заголовок; тіло лишається в [`Inbox`], доки його не заберуть.
#[derive(Clone, Copy)]
pub(super) struct Head {
    pub(super) object: u32,
    pub(super) opcode: u16,
    size: usize,
}

impl Inbox {
    /// Одне читання. `false` — поки нічого.
    pub(crate) fn fill(&mut self, socket: impl AsFd) -> Result<bool, Broken> {
        self.forget_taken();
        let start = self.bytes.len();
        let end = start.checked_add(PART).ok_or(Broken)?;
        self.bytes.resize(end, 0);
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(FDS))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let to = self.bytes.get_mut(start..).ok_or(Broken)?;
        let flags = RecvFlags::CMSG_CLOEXEC;
        let read = recvmsg(socket, &mut [IoSliceMut::new(to)], &mut control, flags);
        let (count, cut) = match read {
            Ok(read) => (read.bytes, read.flags.contains(ReturnFlags::CTRUNC)),
            Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => {
                self.bytes.truncate(start);
                return Ok(false);
            }
            Err(_) => return Err(Broken),
        };
        self.bytes.truncate(start.saturating_add(count));
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(given) = message {
                self.fds.extend(given);
            }
        }
        if count == 0 || cut || self.fds.len() > FDS_MAX {
            return Err(Broken);
        }
        Ok(true)
    }

    /// Те саме, але готовими байтами: для перевірок і фазингу.
    pub(crate) fn put(&mut self, bytes: &[u8]) {
        self.forget_taken();
        self.bytes.extend_from_slice(bytes);
    }

    fn forget_taken(&mut self) {
        forget(&mut self.bytes, std::mem::take(&mut self.taken));
    }

    /// Заголовок наступного повідомлення, яке прийшло цілим.
    pub(super) fn next(&self) -> Result<Option<Head>, Broken> {
        let rest = self.bytes.get(self.taken..).unwrap_or_default();
        if rest.len() < HEAD {
            return Ok(None);
        }
        let (object, second) = (word(rest, 0)?, word(rest, 4)?);
        let size = usize::try_from(second >> 16).map_err(|_| Broken)?;
        let opcode = u16::try_from(second & 0xffff).map_err(|_| Broken)?;
        if size < HEAD || size % 4 != 0 {
            return Err(Broken);
        }
        Ok((rest.len() >= size).then_some(Head {
            object,
            opcode,
            size,
        }))
    }

    /// Тіло повідомлення, про яке щойно сказав [`Self::next`]; своє місце воно звільняє.
    pub(super) fn body(&mut self, head: Head) -> Result<Vec<u8>, Broken> {
        let end = self.taken.checked_add(head.size).ok_or(Broken)?;
        let start = self.taken.checked_add(HEAD).ok_or(Broken)?;
        let bytes = self.bytes.get_mut(start..end).ok_or(Broken)?;
        let body = bytes.to_vec();
        bytes.zeroize();
        self.taken = end;
        Ok(body)
    }
}

/// Сказане, але ще не взяте.
#[derive(Default)]
pub(crate) struct Outbox {
    bytes: Vec<u8>,
    /// Дескриптори й місце повідомлення, якому кожен належить.
    fds: VecDeque<(usize, OwnedFd)>,
}

impl Outbox {
    pub(super) fn say(
        &mut self,
        object: u32,
        opcode: u16,
        mut body: Vec<u8>,
        given: impl IntoIterator<Item = OwnedFd>,
    ) -> Result<(), Broken> {
        let size = body.len().checked_add(HEAD).ok_or(Broken)?;
        let size = u16::try_from(size).map_err(|_| Broken)?;
        let at = self.bytes.len();
        self.fds.extend(given.into_iter().map(|fd| (at, fd)));
        self.bytes.extend(object.to_ne_bytes());
        let second = u32::from(size) << 16 | u32::from(opcode);
        self.bytes.extend(second.to_ne_bytes());
        self.bytes.extend_from_slice(&body);
        body.zeroize();
        Ok(())
    }

    /// Скільки ще чекає.
    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Дописує, скільки влазить у сокет. Відправлене стирає одразу, хоч би скільки ще лишалось.
    pub(crate) fn flush(&mut self, socket: impl AsFd) -> Result<(), Broken> {
        while self.len() > 0 {
            // Дескриптор мусить прийти не пізніше за своє повідомлення: більше, ніж ідуть разом, —
            // решту байтів наступним разом.
            let more = self.fds.get(FDS).map(|(at, _)| *at);
            let end = more.unwrap_or(self.bytes.len()).max(1);
            let part = self.bytes.get(..end).ok_or(Broken)?;
            let given: Vec<_> = self
                .fds
                .iter()
                .take(FDS)
                .map(|(_, fd)| fd.as_fd())
                .collect();
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(FDS))];
            let mut control = SendAncillaryBuffer::new(&mut space);
            if !given.is_empty() && !control.push(SendAncillaryMessage::ScmRights(&given)) {
                return Err(Broken);
            }
            let flags = SendFlags::NOSIGNAL;
            match sendmsg(&socket, &[IoSlice::new(part)], &mut control, flags) {
                Ok(0) => return Err(Broken),
                Ok(written) => {
                    let gone = given.len();
                    drop(self.fds.drain(..gone));
                    for (at, _) in &mut self.fds {
                        *at = at.saturating_sub(written);
                    }
                    forget(&mut self.bytes, written);
                }
                Err(rustix::io::Errno::INTR) => {}
                Err(rustix::io::Errno::AGAIN) => return Ok(()),
                Err(_) => return Err(Broken),
            }
        }
        Ok(())
    }

    /// Усе, що чекає: для перевірок і фазингу.
    pub(crate) fn take(&mut self) -> Vec<u8> {
        self.fds.clear();
        std::mem::take(&mut self.bytes)
    }
}

/// Анонімний файл на один піксель `XRGB8888`: тло, яким вікно закрите, доки в ньому нікого.
pub(super) fn pixel(color: [u8; 3]) -> io::Result<OwnedFd> {
    let fd = rustix::fs::memfd_create("kilogram-cover", rustix::fs::MemfdFlags::CLOEXEC)?;
    let [red, green, blue] = color;
    let mut file = std::fs::File::from(fd);
    io::Write::write_all(&mut file, &[blue, green, red, 0xff])?;
    Ok(file.into())
}
