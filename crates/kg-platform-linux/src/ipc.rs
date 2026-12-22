//! Канал між ядром і дочірнім процесом (`ARCHITECTURE.md` §1.5): `socketpair`, кінець
//! якого успадковує дочірній процес. Іменованого сокета немає, тож немає й гонки з будь-яким
//! процесом користувача за його ім'я.

use std::collections::VecDeque;
use std::io::{self, IoSlice, IoSliceMut, Read};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags,
    SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketFlags, SocketType, recvmsg,
    sendmsg, socketpair,
};

/// Скільки дескрипторів можна передати разом.
const GIVEN_MAX: usize = 2;

/// Пара з'єднаних сокетів Unix: `(ядро, дочірній)`. Обидва — `CLOEXEC`: дочірній кінець
/// [`crate::ChildCommand::spawn`] відкриває лише для свого процесу, і інші процеси, які ядро
/// запустить тим часом, його не отримають.
///
/// Потік байтів, а не `SEQPACKET`: кадри `kg-ipc` — до 1 MiB із довжиною `u32` попереду,
/// а розмір датаграми `SEQPACKET` обмежено буфером сокета.
///
/// `SO_PEERCRED` на такій парі дає облікові дані *творця* пари, тобто ядра, з обох
/// кінців: з боку ядра перевірка нічого не каже про дочірній процес, і перевіряти її має
/// лише дочірній процес (`ARCHITECTURE.md` §1.5).
pub fn ipc_pair() -> io::Result<(OwnedFd, OwnedFd)> {
    Ok(socketpair(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )?)
}

/// Пише байти й разом із першим із них — дескриптори, не більше двох. Повертає, скільки байтів
/// узято: узято хоч один — дескриптори вже в дорозі.
///
/// # Errors
/// Помилка ОС; `WouldBlock` — на неблокувальному сокеті.
pub fn send_with(socket: impl AsFd, bytes: &[u8], given: &[BorrowedFd<'_>]) -> io::Result<usize> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(GIVEN_MAX))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if given.len() > GIVEN_MAX || !control.push(SendAncillaryMessage::ScmRights(given)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let flags = SendFlags::NOSIGNAL;
    Ok(sendmsg(
        socket,
        &[IoSlice::new(bytes)],
        &mut control,
        flags,
    )?)
}

/// Читає канал і складає дескриптори, які прийшли з байтами. Звичайне читання їх мовчки закрило б.
pub struct GivenReader<S> {
    socket: S,
    given: VecDeque<OwnedFd>,
}

impl<S: AsFd> GivenReader<S> {
    pub const fn new(socket: S) -> Self {
        Self {
            socket,
            given: VecDeque::new(),
        }
    }

    /// Дескриптори, що прийшли до цієї миті, рівно `N`; `None` — їх не стільки.
    pub fn given<const N: usize>(&mut self) -> Option<[OwnedFd; N]> {
        let given: Vec<_> = self.given.drain(..).collect();
        given.try_into().ok()
    }
}

impl<S: AsFd> Read for GivenReader<S> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(GIVEN_MAX))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let flags = RecvFlags::CMSG_CLOEXEC;
        let read = recvmsg(
            &self.socket,
            &mut [IoSliceMut::new(to)],
            &mut control,
            flags,
        )?;
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(given) = message {
                self.given.extend(given);
            }
        }
        // Дескрипторів прийшло більше, ніж ми коли-небудь шлемо, чи їх нікуди класти.
        if read.flags.contains(ReturnFlags::CTRUNC) || self.given.len() > GIVEN_MAX {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(read.bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use rustix::io::{FdFlags, fcntl_getfd};

    use super::*;

    #[test]
    fn pair_is_connected_and_cloexec() {
        let (a, b) = ipc_pair().unwrap();
        assert!(fcntl_getfd(&a).unwrap().contains(FdFlags::CLOEXEC));
        assert!(fcntl_getfd(&b).unwrap().contains(FdFlags::CLOEXEC));
        let mut a = UnixStream::from(a);
        let mut b = UnixStream::from(b);
        a.write_all(b"ping").unwrap();
        let mut buf = [0; 4];
        b.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"ping");
    }

    #[test]
    fn descriptors_arrive_with_their_bytes() {
        use std::io::Seek;

        let (a, b) = ipc_pair().unwrap();
        let mut writer = UnixStream::from(a);
        let mut reader = GivenReader::new(b);
        writer.write_all(b"before").unwrap();
        let mut file = std::fs::File::from(
            rustix::fs::memfd_create("given", rustix::fs::MemfdFlags::empty()).unwrap(),
        );
        file.write_all(b"inside").unwrap();
        file.rewind().unwrap();
        let given = [file.as_fd(), file.as_fd()];
        assert_eq!(send_with(&writer, b"with", &given).unwrap(), 4);
        writer.write_all(b"after").unwrap();
        // Хто читає рівно до межі, як `kg-ipc`, той не бере дескрипторів наперед.
        let mut bytes = [0; 64];
        assert_eq!(reader.read(&mut bytes[..6]).unwrap(), 6);
        assert!(reader.given::<2>().is_none());
        let mut rest = 0;
        while rest < 9 {
            rest += reader.read(&mut bytes).unwrap();
        }
        let [one, _] = reader.given::<2>().unwrap();
        assert!(fcntl_getfd(&one).unwrap().contains(FdFlags::CLOEXEC));
        let mut inside = String::new();
        std::fs::File::from(one)
            .read_to_string(&mut inside)
            .unwrap();
        assert_eq!(inside, "inside");
    }

    #[test]
    fn more_descriptors_than_expected_break_the_channel() {
        let (a, b) = ipc_pair().unwrap();
        let mut reader = GivenReader::new(&b);
        for _ in 0..2 {
            send_with(&a, b"x", &[a.as_fd(), a.as_fd()]).unwrap();
        }
        assert_eq!(reader.read(&mut [0; 1]).unwrap(), 1);
        assert!(reader.read(&mut [0; 1]).is_err());
        assert!(send_with(&a, b"x", &[a.as_fd(); 3]).is_err());
    }
}
