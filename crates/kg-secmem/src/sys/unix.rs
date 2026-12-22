//! Linux і Android: резерв адрес із guard-сторінками, `memfd_secret` чи `mlock` посередині.

#[cfg(target_os = "linux")]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr;

use crate::wipe::wipe_raw;
use crate::{Backing, SecMemError};

/// Linux 4.17+. У `libc` для Android константи немає; значення однакове на всіх архітектурах.
#[cfg(target_os = "linux")]
const MAP_FIXED_NOREPLACE: libc::c_int = libc::MAP_FIXED_NOREPLACE;
#[cfg(target_os = "android")]
const MAP_FIXED_NOREPLACE: libc::c_int = 0x10_0000;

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

/// Діапазон адрес від `mmap`: guard-сторінка, середина, guard-сторінка. Drop знімає лише те,
/// чим резерв точно володіє.
struct Reservation {
    base: *mut u8,
    page: usize,
    len: usize,
    /// Хибне, якщо `MAP_FIXED` поверх середини не вдався й лишив там діру, яку міг зайняти
    /// чужий мапінг (`AUDIT.md` S12).
    owns_middle: bool,
}

impl Reservation {
    fn middle(&self) -> *mut u8 {
        self.base.wrapping_add(self.page)
    }

    fn total(&self) -> usize {
        self.len + 2 * self.page
    }

    /// Після невдалого `MAP_FIXED` повертає середину під резерв, не зачіпаючи чужого.
    ///
    /// Ядро могло вже зняти стару середину, а інший потік — змапити щось у діру. Тоді
    /// `munmap` усього діапазону зняв би чужий мапінг, і safe-код писав би в чужу пам'ять.
    fn reclaim_middle(&mut self) {
        let middle = self.middle();
        // SAFETY: MAP_FIXED_NOREPLACE не чіпає наявних мапінгів: займає вільне чи дає EEXIST.
        let got = unsafe {
            libc::mmap(
                middle.cast(),
                self.len,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE | MAP_FIXED_NOREPLACE,
                -1,
                0,
            )
        };
        if got == middle.cast() {
            return;
        }
        if got != libc::MAP_FAILED {
            // Ядро без MAP_FIXED_NOREPLACE сприйняло адресу як підказку й змапило деінде: цей
            // мапінг наш, знімаємо його.
            // SAFETY: got і len — щойно створений нами мапінг.
            unsafe { libc::munmap(got, self.len) };
        }
        // Діру вже зайняли (EEXIST) — або стара середина таки лишилась. Ціна обережності в
        // останньому випадку — невикористаний резерв адрес без пам'яті.
        self.owns_middle = false;
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if self.owns_middle {
            // SAFETY: base і total — рівно те, що повернув mmap, і всім діапазоном володіє резерв.
            unsafe { libc::munmap(self.base.cast(), self.total()) };
            return;
        }
        // SAFETY: перша guard-сторінка належить резерву завжди.
        unsafe { libc::munmap(self.base.cast(), self.page) };
        let tail = self.middle().wrapping_add(self.len);
        // SAFETY: остання guard-сторінка теж.
        unsafe { libc::munmap(tail.cast(), self.page) };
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
        let mut reservation = Reservation {
            base: base.cast(),
            page,
            len,
            owns_middle: true,
        };
        let data = reservation.middle();
        match backing {
            Backing::SecretMem => map_secret(&mut reservation, page)?,
            Backing::Locked => map_locked(&mut reservation)?,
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

/// `MAP_FIXED` поверх середини резерву; невдача — середина назад під резерв.
fn map_middle(
    reservation: &mut Reservation,
    flags: libc::c_int,
    fd: libc::c_int,
) -> Result<(), SecMemError> {
    let middle = reservation.middle();
    // SAFETY: MAP_FIXED лише поверх середини власного резерву, якої ще ніхто не використовує.
    let mapped = unsafe {
        libc::mmap(
            middle.cast(),
            reservation.len,
            libc::PROT_READ | libc::PROT_WRITE,
            flags | libc::MAP_FIXED,
            fd,
            0,
        )
    };
    if mapped == middle.cast() {
        return Ok(());
    }
    let error = os_error("mmap");
    if mapped == libc::MAP_FAILED {
        reservation.reclaim_middle();
    } else {
        // MAP_FIXED не дає іншої адреси; якщо дав — цей мапінг наш, а середина — ні.
        // SAFETY: mapped і len — мапінг, щойно створений цим викликом.
        unsafe { libc::munmap(mapped, reservation.len) };
        reservation.reclaim_middle();
    }
    Err(error)
}

/// Блокує сторінки наявного буфера; `false` — понад `RLIMIT_MEMLOCK`.
pub(crate) fn lock_pages(bytes: &[u8]) -> bool {
    // SAFETY: зріз змаплено; mlock лише читає сторінки в пам'ять і вмісту не змінює.
    unsafe { libc::mlock(bytes.as_ptr().cast(), bytes.len()) == 0 }
}

pub(crate) fn unlock_pages(bytes: &[u8]) {
    // SAFETY: зріз змаплено; munlock змінює лише прапорці сторінок.
    unsafe { libc::munlock(bytes.as_ptr().cast(), bytes.len()) };
}

fn map_locked(reservation: &mut Reservation) -> Result<(), SecMemError> {
    map_middle(reservation, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1)?;
    // mlock одразу займає й блокує сторінки; понад RLIMIT_MEMLOCK — помилка, а не сигнал.
    // SAFETY: діапазон щойно змаплено.
    let rc = unsafe { libc::mlock(reservation.middle().cast_const().cast(), reservation.len) };
    if rc == 0 {
        Ok(())
    } else {
        Err(os_error("mlock"))
    }
}

#[cfg(target_os = "android")]
fn map_secret(_reservation: &mut Reservation, _page: usize) -> Result<(), SecMemError> {
    // Seccomp застосунків Android убиває процес на невідомому syscall: не пробуємо зовсім.
    Err(SecMemError::Unsupported)
}

#[cfg(target_os = "linux")]
fn map_secret(reservation: &mut Reservation, page: usize) -> Result<(), SecMemError> {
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
    let size = libc::off_t::try_from(reservation.len).map_err(|_| SecMemError::TooLarge)?;
    // SAFETY: fd дійсний, поки живе OwnedFd.
    let rc = unsafe { libc::ftruncate(fd.as_raw_fd(), size) };
    if rc != 0 {
        return Err(os_error("ftruncate"));
    }
    // Ядра 6.x рахують memfd_secret як mlock ще в mmap: понад бюджет — EAGAIN, а не SIGBUS при
    // дотику, як 7.x. Для викликача це те саме — бюджет вичерпано.
    map_middle(reservation, libc::MAP_SHARED, fd.as_raw_fd()).map_err(|error| match error {
        SecMemError::Os { errno, .. } if errno == libc::EAGAIN => SecMemError::SecretMemBudget,
        other => other,
    })?;
    // Мапінг тримає файл живим; дескриптор закриваємо одразу, щоб його не успадкував ніхто.
    drop(fd);
    probe(reservation.middle(), reservation.len, page)
}

/// Займає сторінки `memfd_secret` у дочірньому процесі.
///
/// Перший дотик до такої сторінки понад бюджет `RLIMIT_MEMLOCK` — не помилка, а SIGBUS, а
/// бюджет спільний для процесів користувача; `MADV_POPULATE_WRITE` на цих сторінках дає
/// `EINVAL` (спайк PR 2, `AUDIT.md` S11). Тож першим торкається нащадок: загине він — арена
/// перейде на запасний шлях; виживе — сторінки вже у файлі, і батько торкається їх без нового
/// рахунку.
///
/// Успіх нащадок повідомляє байтом у pipe, а не кодом завершення: якщо в процесі `SIGCHLD`
/// ігнорується чи нащадків збирає хтось інший, `waitpid` дає `ECHILD`, і без pipe арена тихо
/// перейшла б на слабший `mlock`.
#[cfg(target_os = "linux")]
fn probe(data: *mut u8, len: usize, page: usize) -> Result<(), SecMemError> {
    let mut fds: [libc::c_int; 2] = [-1; 2];
    // SAFETY: pipe2 пише два дескриптори в масив на стеку.
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    if rc != 0 {
        return Err(os_error("pipe2"));
    }
    // SAFETY: дескриптор щойно створено, іншого власника немає.
    let read_end = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    // SAFETY: так само.
    let write_end = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    // Нащадок — копія пам'яті ядра. Поки він не заборонив собі дамп, сигнал ззовні (SIGQUIT від
    // процесу того самого користувача) міг би його скинути, тож на час fork усі сигнали
    // заблоковано; нащадок їх не розблоковує. SIGBUS від дотику ядро доставляє примусово.
    let blocked = SignalsBlocked::new()?;
    // SAFETY: у нащадку далі лише тонкі обгортки syscall (setrlimit, prctl, write, _exit) і
    // записи в пам'ять, без алокацій і наших блокувань. Обробники pthread_atfork чужих бібліотек
    // glibc виконає й тут — вони для цього й написані.
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        probe_child(data, len, page, write_end.as_raw_fd());
    }
    let forked = if pid < 0 {
        Err(os_error("fork"))
    } else {
        Ok(())
    };
    drop(blocked);
    forked?;
    // Свій кінець на запис закрити, інакше кінця файла в read не буде.
    drop(write_end);
    let mut byte = 0u8;
    let read = loop {
        // SAFETY: читаємо один байт у змінну на стеку з дійсного дескриптора.
        let read = unsafe { libc::read(read_end.as_raw_fd(), (&raw mut byte).cast(), 1) };
        if read < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        break read;
    };
    if read == 1 {
        reap(pid);
        return Ok(());
    }
    let error = if read < 0 {
        os_error("read")
    } else {
        // Нащадок завершився, не дописавши. SIGBUS — бюджет; решта — інша причина.
        match reap(pid) {
            Some(status) if libc::WIFSIGNALED(status) && libc::WTERMSIG(status) == libc::SIGBUS => {
                SecMemError::SecretMemBudget
            }
            _ => SecMemError::ProbeFailed,
        }
    };
    Err(error)
}

/// Маска сигналів потоку на час `fork`; Drop повертає попередню.
#[cfg(target_os = "linux")]
struct SignalsBlocked {
    previous: libc::sigset_t,
}

#[cfg(target_os = "linux")]
impl SignalsBlocked {
    fn new() -> Result<Self, SecMemError> {
        // SAFETY: sigset_t — звичайні дані, нулі — дійсне значення, яке sigfillset перепише.
        let mut all: libc::sigset_t = unsafe { std::mem::zeroed() };
        // SAFETY: sigfillset пише в структуру на стеку.
        unsafe { libc::sigfillset(&mut all) };
        // SAFETY: як вище; pthread_sigmask перепише її попередньою маскою.
        let mut previous: libc::sigset_t = unsafe { std::mem::zeroed() };
        // SAFETY: обидва вказівники — на структури на стеку.
        let rc = unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &all, &mut previous) };
        if rc != 0 {
            return Err(SecMemError::Os {
                call: "pthread_sigmask",
                errno: rc,
            });
        }
        Ok(Self { previous })
    }
}

#[cfg(target_os = "linux")]
impl Drop for SignalsBlocked {
    fn drop(&mut self) {
        // SAFETY: повертаємо маску, яку щойно зберегли; null — стара маска не потрібна.
        unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &self.previous, ptr::null_mut()) };
    }
}

/// Прибирає нащадка-пробу й повертає його статус. `None` — нащадка вже зібрав хтось інший
/// (`ECHILD`: ігнорований `SIGCHLD` чи чужий `waitpid(-1)`).
#[cfg(target_os = "linux")]
fn reap(pid: libc::pid_t) -> Option<libc::c_int> {
    let mut status: libc::c_int = 0;
    loop {
        // SAFETY: чекаємо на власного нащадка; status — на стеку.
        let rc = unsafe { libc::waitpid(pid, &mut status, 0) };
        if rc == pid {
            return Some(status);
        }
        if rc < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return None;
    }
}

#[cfg(target_os = "linux")]
fn probe_child(data: *mut u8, len: usize, page: usize, report: libc::c_int) -> ! {
    // Нащадок — копія ядра: дампа бути не повинно. Не вдалося заборонити — виходимо до дотику,
    // і арена перейде на mlock.
    let no_core = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: тонка обгортка syscall; аргумент — дійсна структура на стеку.
    let core = unsafe { libc::setrlimit(libc::RLIMIT_CORE, &no_core) };
    let off: libc::c_ulong = 0;
    // SAFETY: тонка обгортка syscall; аргумент варіадика — unsigned long, як читає ядро.
    let dumpable = unsafe { libc::prctl(libc::PR_SET_DUMPABLE, off) };
    if core != 0 || dumpable != 0 {
        // SAFETY: _exit завершує нащадка без деструкторів і atexit батьківського коду.
        unsafe { libc::_exit(2) }
    }
    let mut offset = 0;
    while offset < len {
        // SAFETY: data..data + len змаплено на запис у батька, і fork скопіював мапінг
        // (MADV_DONTFORK ще не стоїть).
        unsafe { data.wrapping_add(offset).write_volatile(0) };
        offset += page;
    }
    let done = 1u8;
    // SAFETY: тонка обгортка syscall; буфер — байт на стеку, report — успадкований дескриптор.
    unsafe { libc::write(report, (&raw const done).cast(), 1) };
    // SAFETY: _exit завершує нащадка без деструкторів і atexit батьківського коду.
    unsafe { libc::_exit(0) }
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use super::*;
    use crate::testutil::{child_mode, run_child};

    fn is_mapped(address: *mut u8, len: usize) -> bool {
        let mut pages = vec![0u8; len.div_ceil(page_size())];
        // SAFETY: mincore лише пише стан сторінок у вектор потрібної довжини; на незмапленому
        // діапазоні — ENOMEM.
        let rc = unsafe { libc::mincore(address.cast(), len, pages.as_mut_ptr()) };
        rc == 0
    }

    fn reserve(len: usize) -> Reservation {
        let page = page_size();
        // SAFETY: новий анонімний мапінг за адресою, яку обирає ядро.
        let base = unsafe {
            libc::mmap(
                ptr::null_mut(),
                len + 2 * page,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        assert_ne!(base, libc::MAP_FAILED);
        Reservation {
            base: base.cast(),
            page,
            len,
            owns_middle: true,
        }
    }

    /// Як ядро 6.12+ після невдалого MAP_FIXED: старої середини вже немає.
    fn punch_middle(reservation: &Reservation) {
        // SAFETY: середина належить резерву тесту.
        let rc = unsafe { libc::munmap(reservation.middle().cast(), reservation.len) };
        assert_eq!(rc, 0);
    }

    /// Обидва сценарії — в окремому процесі з одним тестом: у спільному процесі паралельний тест
    /// встигав змапити своє в пробиту діру, а це саме та гонка, від якої захищає резерв.
    #[test]
    fn reservation_child() {
        if child_mode().as_deref() != Some("reservation") {
            return;
        }
        reclaimed_middle_is_owned_again();
        foreign_mapping_in_the_hole_survives_the_reservation();
    }

    #[test]
    fn reservation_never_unmaps_a_foreign_mapping() {
        let status = run_child("sys::unix::tests::reservation_child", "reservation", None);
        assert!(status.success(), "{status:?}");
    }

    fn reclaimed_middle_is_owned_again() {
        let len = 4 * page_size();
        let mut reservation = reserve(len);
        punch_middle(&reservation);
        assert!(!is_mapped(reservation.middle(), len));
        reservation.reclaim_middle();
        assert!(reservation.owns_middle);
        assert!(is_mapped(reservation.middle(), len));
    }

    fn foreign_mapping_in_the_hole_survives_the_reservation() {
        let len = 4 * page_size();
        let mut reservation = reserve(len);
        let middle = reservation.middle();
        punch_middle(&reservation);
        // Чужий мапінг (інший потік) зайняв діру.
        // SAFETY: MAP_FIXED_NOREPLACE лише у вільну діру, яку тест щойно пробив.
        let foreign = unsafe {
            libc::mmap(
                middle.cast(),
                page_size(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
                -1,
                0,
            )
        };
        assert_eq!(foreign, middle.cast());
        reservation.reclaim_middle();
        assert!(!reservation.owns_middle);
        drop(reservation);
        assert!(is_mapped(middle, page_size()), "резерв зняв чужий мапінг");
        // SAFETY: прибираємо мапінг, створений тестом.
        unsafe { libc::munmap(foreign, page_size()) };
    }
}
