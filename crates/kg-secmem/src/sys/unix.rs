//! Linux і Android: резерв адрес із guard-сторінками, `memfd_secret` чи `mlock` посередині.

#[cfg(target_os = "linux")]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr;

use crate::wipe::wipe_raw;
use crate::{Backing, SecMemError};

pub(crate) fn page_size() -> usize {
    // SAFETY: sysconf лише читає параметр системи.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    usize::try_from(size)
        .ok()
        .filter(|size| size.is_power_of_two())
        .unwrap_or(4096)
}

fn os_error(call: &'static str) -> SecMemError {
    SecMemError::Os {
        call,
        errno: std::io::Error::last_os_error().raw_os_error().unwrap_or(0),
    }
}

/// Діапазон адрес від `mmap`. Drop знімає весь діапазон разом із тим, що змаплено поверх.
struct Reservation {
    base: *mut u8,
    total: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        // SAFETY: base і total — рівно те, що повернув mmap, і після Drop цих адрес не торкаються.
        unsafe { libc::munmap(self.base.cast(), self.total) };
    }
}

/// Сторінки арени: `len` байтів від `data`, по guard-сторінці з обох боків.
pub(crate) struct Region {
    /// Лише заради Drop: знімає мапінг після того, як `Region::drop` стер сторінки.
    _reservation: Reservation,
    data: *mut u8,
    len: usize,
    backing: Backing,
}

// SAFETY: регіон — пам'ять процесу, доступна з будь-якого потоку. Хто пише в яку його частину,
// вирішують слоти арени, і кожен слот має одного власника.
unsafe impl Send for Region {}
// SAFETY: через &self регіон лише віддає адресу й розміри, а не доступ до вмісту.
unsafe impl Sync for Region {}

impl Region {
    /// `len` — ненульове кратне розміру сторінки.
    pub(crate) fn new(len: usize, backing: Backing) -> Result<Self, SecMemError> {
        let page = page_size();
        let total = len.checked_add(2 * page).ok_or(SecMemError::TooLarge)?;
        // Резерв без доступу: перша й остання сторінки так і лишаються guard-сторінками, а
        // середину нижче змаплено поверх із MAP_FIXED.
        // SAFETY: новий анонімний мапінг за адресою, яку обирає ядро; наявного не зачіпає.
        let base = unsafe {
            libc::mmap(
                ptr::null_mut(),
                total,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        if base == libc::MAP_FAILED {
            return Err(os_error("mmap"));
        }
        let reservation = Reservation {
            base: base.cast(),
            total,
        };
        let data = reservation.base.wrapping_add(page);
        match backing {
            Backing::SecretMem => map_secret(data, len, page)?,
            Backing::Locked => map_locked(data, len)?,
        }
        advise(data, len, libc::MADV_DONTDUMP, "madvise(MADV_DONTDUMP)")?;
        // Дочірній процес після fork (запуск UI) не отримує цих сторінок зовсім: доступ —
        // SIGSEGV, а не копія ключів до execve.
        advise(data, len, libc::MADV_DONTFORK, "madvise(MADV_DONTFORK)")?;
        // Дотик до кожної сторінки зараз: далі робота з ареною не дає page fault, а з ним і
        // SIGBUS (AUDIT.md S11).
        // SAFETY: data..data + len змаплено на запис вище.
        unsafe { wipe_raw(data, len) };
        Ok(Self {
            _reservation: reservation,
            data,
            len,
            backing,
        })
    }

    pub(crate) fn data(&self) -> *mut u8 {
        self.data
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn backing(&self) -> Backing {
        self.backing
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: data..data + len змаплено на запис, поки живе _reservation (поля звільняються
        // після цього тіла). Слотів, що вказують сюди, вже немає: кожен тримає арену живою.
        unsafe { wipe_raw(self.data, self.len) };
    }
}

fn advise(
    data: *mut u8,
    len: usize,
    advice: libc::c_int,
    call: &'static str,
) -> Result<(), SecMemError> {
    // SAFETY: data..data + len — змаплений діапазон регіону; порада лише змінює прапорці VMA.
    let rc = unsafe { libc::madvise(data.cast(), len, advice) };
    if rc == 0 { Ok(()) } else { Err(os_error(call)) }
}

fn map_locked(data: *mut u8, len: usize) -> Result<(), SecMemError> {
    // SAFETY: MAP_FIXED лише поверх середини власного резерву, якої ще ніхто не використовує.
    let mapped = unsafe {
        libc::mmap(
            data.cast(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED,
            -1,
            0,
        )
    };
    if mapped != data.cast() {
        return Err(os_error("mmap"));
    }
    // mlock одразу займає й блокує сторінки; понад RLIMIT_MEMLOCK — помилка, а не сигнал.
    // SAFETY: діапазон щойно змаплено.
    let rc = unsafe { libc::mlock(data.cast_const().cast(), len) };
    if rc == 0 {
        Ok(())
    } else {
        Err(os_error("mlock"))
    }
}

#[cfg(target_os = "android")]
fn map_secret(_data: *mut u8, _len: usize, _page: usize) -> Result<(), SecMemError> {
    // Seccomp застосунків Android убиває процес на невідомому syscall: не пробуємо зовсім.
    Err(SecMemError::Unsupported)
}

#[cfg(target_os = "linux")]
fn map_secret(data: *mut u8, len: usize, page: usize) -> Result<(), SecMemError> {
    // Прапорець — O_CLOEXEC: FD_CLOEXEC ядро відкидає з EINVAL (спайк PR 2 фази 1).
    // SAFETY: memfd_secret лише створює дескриптор; єдиний аргумент — прапорці.
    let raw = unsafe { libc::syscall(libc::SYS_memfd_secret, libc::O_CLOEXEC) };
    if raw < 0 {
        return Err(os_error("memfd_secret"));
    }
    let raw = libc::c_int::try_from(raw).map_err(|_| SecMemError::Os {
        call: "memfd_secret",
        errno: 0,
    })?;
    // SAFETY: raw — щойно створений дескриптор, яким більше ніхто не володіє.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let size = libc::off_t::try_from(len).map_err(|_| SecMemError::TooLarge)?;
    // SAFETY: fd дійсний, поки живе OwnedFd.
    let rc = unsafe { libc::ftruncate(fd.as_raw_fd(), size) };
    if rc != 0 {
        return Err(os_error("ftruncate"));
    }
    // SAFETY: MAP_FIXED лише поверх середини власного резерву, якої ще ніхто не використовує.
    let mapped = unsafe {
        libc::mmap(
            data.cast(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED | libc::MAP_FIXED,
            fd.as_raw_fd(),
            0,
        )
    };
    if mapped != data.cast() {
        return Err(os_error("mmap"));
    }
    // Мапінг тримає файл живим; дескриптор закриваємо одразу, щоб його не успадкував ніхто.
    drop(fd);
    probe(data, len, page)
}

/// Займає сторінки `memfd_secret` у дочірньому процесі.
///
/// Перший дотик до такої сторінки понад бюджет `RLIMIT_MEMLOCK` — не помилка, а SIGBUS, а
/// бюджет спільний для процесів користувача; `MADV_POPULATE_WRITE` на цих сторінках дає
/// `EINVAL` (спайк PR 2, `AUDIT.md` S11). Тож першим торкається нащадок: загине він — арена
/// перейде на запасний шлях; виживе — сторінки вже у файлі, і батько торкається їх без нового
/// рахунку.
#[cfg(target_os = "linux")]
fn probe(data: *mut u8, len: usize, page: usize) -> Result<(), SecMemError> {
    // SAFETY: нащадок нижче робить лише async-signal-safe виклики й записи в пам'ять, без
    // алокацій і блокувань, тож fork безпечний і в багатопотоковому процесі.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(os_error("fork"));
    }
    if pid == 0 {
        probe_child(data, len, page);
    }
    let mut status: libc::c_int = 0;
    loop {
        // SAFETY: чекаємо на власного щойно створеного нащадка; status — на стеку.
        let rc = unsafe { libc::waitpid(pid, &mut status, 0) };
        if rc == pid {
            break;
        }
        if rc < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return Err(os_error("waitpid"));
    }
    if libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0 {
        Ok(())
    } else {
        Err(SecMemError::SecretMemBudget)
    }
}

#[cfg(target_os = "linux")]
fn probe_child(data: *mut u8, len: usize, page: usize) -> ! {
    // Нащадок — копія ядра: якщо він загине від SIGBUS, дампа бути не повинно.
    let no_core = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: setrlimit async-signal-safe; аргумент — дійсна структура на стеку.
    unsafe { libc::setrlimit(libc::RLIMIT_CORE, &no_core) };
    let off: libc::c_ulong = 0;
    // SAFETY: prctl async-signal-safe; аргумент варіадика — unsigned long, як читає ядро.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, off) };
    let mut offset = 0;
    while offset < len {
        // SAFETY: data..data + len змаплено на запис у батька, і fork скопіював мапінг
        // (MADV_DONTFORK ще не стоїть).
        unsafe { data.wrapping_add(offset).write_volatile(0) };
        offset += page;
    }
    // SAFETY: _exit завершує нащадка без деструкторів і atexit батьківського коду.
    unsafe { libc::_exit(0) }
}
