//! Канал між ядром і дочірнім процесом (`ARCHITECTURE.md` §1.5): `socketpair`, кінець
//! якого успадковує дочірній процес. Іменованого сокета немає, тож немає й гонки з будь-яким
//! процесом користувача за його ім'я.

use std::io;
use std::os::fd::OwnedFd;

use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};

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
}
