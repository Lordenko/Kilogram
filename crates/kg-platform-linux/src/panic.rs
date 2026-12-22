//! `kilogram --panic`: знайти ядро, що працює, і сказати йому «паніка» (інваріант 6). Гарячих
//! клавіш для всієї системи Wayland застосункам не дає, тож команду вішають на `bind` композитора.

use std::fs;
use std::io;

use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

use crate::datadir::DataDir;

/// Надсилає `SIGUSR1` ядру цього каталогу даних. `false` — воно не працює.
///
/// Ядро впізнається за файлом-замком: хто його тримає, каже `/proc/locks`. Pid-файл брехав би
/// після збою, а ім'я процесу може взяти будь-хто.
///
/// # Errors
/// Помилка ОС: `/proc/locks` не читається чи сигнал не надіслано.
pub fn send_panic() -> io::Result<bool> {
    let Some(inode) = DataDir::lock_inode() else {
        return Ok(false);
    };
    let mut sent = false;
    for pid in holders(&fs::read_to_string("/proc/locks")?, inode) {
        let Some(pid) = Pid::from_raw(pid) else {
            continue;
        };
        let Ok(process) = pidfd_open(pid, PidfdFlags::empty()) else {
            continue;
        };
        // Номер процесу міг перейти іншому, поки ми його відкривали; дескриптор уже не перейде.
        let raw = pid.as_raw_nonzero().get();
        if !holders(&fs::read_to_string("/proc/locks")?, inode).contains(&raw) {
            continue;
        }
        pidfd_send_signal(&process, Signal::USR1)?;
        sent = true;
    }
    Ok(sent)
}

/// Хто тримає `flock` на файлі з таким номером. Пристрій не звіряється: на btrfs `/proc/locks` і
/// `stat` називають його по-різному.
fn holders(locks: &str, inode: u64) -> Vec<i32> {
    let holder = |line: &str| {
        let mut fields = line.split_whitespace().skip(1);
        // Хто лише чекає на замок, має тут «->».
        if fields.next()? != "FLOCK" {
            return None;
        }
        let pid = fields.nth(2)?.parse().ok()?;
        let file = fields.next()?.rsplit(':').next()?;
        (file.parse() == Ok(inode)).then_some(pid)
    };
    locks.lines().filter_map(holder).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_holders_of_that_file_are_found() {
        let locks = "1: FLOCK  ADVISORY  WRITE 4242 103:02:777 0 EOF\n\
                     1: -> FLOCK  ADVISORY  WRITE 4243 103:02:777 0 EOF\n\
                     2: POSIX  ADVISORY  WRITE 4244 103:02:777 0 EOF\n\
                     3: FLOCK  ADVISORY  WRITE 4245 103:02:778 0 EOF\n\
                     4: FLOCK  ADVISORY  READ 4246 00:2a:777 0 EOF\n\
                     5: FLOCK\n\nсміття";
        assert_eq!(holders(locks, 777), [4242, 4246]);
        assert_eq!(holders(locks, 1), [0; 0]);
    }

    #[test]
    fn our_own_lock_is_seen_in_proc() {
        use std::os::unix::fs::MetadataExt;
        let path = std::env::temp_dir().join(format!("kg-panic-{}", std::process::id()));
        let file = fs::File::create(&path).unwrap();
        file.lock().unwrap();
        let inode = file.metadata().unwrap().ino();
        let locks = fs::read_to_string("/proc/locks").unwrap();
        let me = i32::try_from(std::process::id()).unwrap();
        assert!(holders(&locks, inode).contains(&me));
        fs::remove_file(path).unwrap();
    }
}
