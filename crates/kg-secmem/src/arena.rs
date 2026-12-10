use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};

use crate::sys::{Region, page_size};
use crate::wipe::wipe_raw;
use crate::{Backing, SecMemError};

/// Найменша частка арени: кожен секрет займає ціле число гранул, по рядку кешу.
pub const GRANULE: usize = 64;

/// Типова місткість: ключі профілю, ключі авторизації й пароль займають кілька КіБ.
pub const DEFAULT_CAPACITY: usize = 64 * 1024;

/// Стеля арени. Бюджет `RLIMIT_MEMLOCK` (на Arch — 8 MiB) для `memfd_secret` спільний для всіх
/// процесів користувача (`AUDIT.md` S11), тож арена бере з нього малу частку.
pub const MAX_CAPACITY: usize = 1024 * 1024;

/// Арена заблокованої пам'яті для ключів.
///
/// Створюйте одну на процес: після загартування процесу (`RLIMIT_CORE = 0`,
/// `PR_SET_DUMPABLE(0)`) і до запуску дочірніх процесів та сторонніх бібліотек — на Linux
/// створення робить `fork` для проби (`AUDIT.md` S11). Клон — ще одна ручка на ту саму арену,
/// а не копія пам'яті. Арена живе, поки живе хоч один її секрет, і перед звільненням стирає
/// всі сторінки.
#[derive(Clone)]
pub struct Arena {
    inner: Arc<Inner>,
}

struct Inner {
    region: Region,
    /// Чому не `memfd_secret`, якщо [`Arena::new`] перейшла на запасний шлях.
    secretmem_error: Option<SecMemError>,
    granules: usize,
    /// Біт на гранулу: 1 — зайнята. Самі адреси секретів не секрет, тож це звичайна купа.
    used: Mutex<Vec<u64>>,
}

impl Arena {
    /// Арена щонайменше на `capacity` байтів: `memfd_secret`, а якщо не вийшло — `mlock`.
    /// Без жодного з них — помилка: ключ поза заблокованою пам'яттю не створюється.
    ///
    /// На `mlock` переходить за будь-якої помилки `memfd_secret`: і запасний шлях тримає
    /// інваріант 3, а відмова означала б, що користувач не розблокує Kilogram зовсім. Причину
    /// віддає [`Arena::secretmem_error`] — для статусу в налаштуваннях.
    pub fn new(capacity: usize) -> Result<Self, SecMemError> {
        #[cfg(target_os = "linux")]
        let secretmem_error = match Self::build(capacity, Backing::SecretMem, None) {
            Ok(arena) => return Ok(arena),
            Err(error) => error,
        };
        #[cfg(not(target_os = "linux"))]
        let secretmem_error = SecMemError::Unsupported;
        Self::build(capacity, Backing::Locked, Some(secretmem_error))
    }

    /// Арена з конкретним підкріпленням, без запасного шляху.
    pub fn with_backing(capacity: usize, backing: Backing) -> Result<Self, SecMemError> {
        Self::build(capacity, backing, None)
    }

    fn build(
        capacity: usize,
        backing: Backing,
        secretmem_error: Option<SecMemError>,
    ) -> Result<Self, SecMemError> {
        if capacity > MAX_CAPACITY {
            return Err(SecMemError::TooLarge);
        }
        let len = capacity.max(1).next_multiple_of(page_size());
        let region = Region::new(len, backing)?;
        let granules = len / GRANULE;
        Ok(Self {
            inner: Arc::new(Inner {
                region,
                secretmem_error,
                granules,
                used: Mutex::new(vec![0; granules.div_ceil(64)]),
            }),
        })
    }

    /// Чим підкріплена арена — для статусу в налаштуваннях.
    pub fn backing(&self) -> Backing {
        self.inner.region.backing()
    }

    /// Чому арена не на `memfd_secret`, якщо [`Arena::new`] перейшла на `mlock`; інакше `None`.
    pub fn secretmem_error(&self) -> Option<SecMemError> {
        self.inner.secretmem_error
    }

    /// Скільки байтів арени зайнято секретами. Після блокування має бути нуль: так перевірка
    /// «після блокування ключів немає» бачить секрет, який хтось забув звільнити.
    pub fn in_use(&self) -> usize {
        let used = self
            .inner
            .used
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let granules: u32 = used.iter().map(|word| word.count_ones()).sum();
        usize::try_from(granules).map_or(usize::MAX, |granules| granules * GRANULE)
    }

    /// Місткість у байтах: запит, округлений до сторінок.
    pub fn capacity(&self) -> usize {
        self.inner.region.len()
    }

    /// Секрет фіксованого розміру, заповнений нулями.
    pub fn array<const N: usize>(&self) -> Result<SecretArray<N>, SecMemError> {
        Ok(SecretArray {
            slot: self.inner.take(N)?,
        })
    }

    /// Порожній буфер на `capacity` байтів, заповнений нулями.
    pub fn buf(&self, capacity: usize) -> Result<SecretBuf, SecMemError> {
        Ok(SecretBuf {
            slot: self.inner.take(capacity)?,
            capacity,
            len: 0,
        })
    }
}

impl Inner {
    fn take(self: &Arc<Self>, bytes: usize) -> Result<Slot, SecMemError> {
        let count = bytes.div_ceil(GRANULE).max(1);
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let first = find_free_run(&used, self.granules, count).ok_or(SecMemError::Exhausted)?;
        let ptr = NonNull::new(self.region.data().wrapping_add(first * GRANULE))
            .ok_or(SecMemError::Exhausted)?;
        set_run(&mut used, first, count, true);
        Ok(Slot {
            arena: Arc::clone(self),
            ptr,
            first,
            count,
        })
    }

    fn release(&self, first: usize, count: usize) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        set_run(&mut used, first, count, false);
    }
}

fn is_used(used: &[u64], granule: usize) -> bool {
    used[granule / 64] >> (granule % 64) & 1 == 1
}

/// Перша підряд вільна ділянка з `count` гранул. Арена мала (до 16 384 гранул), тож лінійно.
fn find_free_run(used: &[u64], total: usize, count: usize) -> Option<usize> {
    let mut run = 0;
    for granule in 0..total {
        if is_used(used, granule) {
            run = 0;
        } else {
            run += 1;
            if run == count {
                return Some(granule + 1 - count);
            }
        }
    }
    None
}

fn set_run(used: &mut [u64], first: usize, count: usize, value: bool) {
    for granule in first..first + count {
        let bit = 1u64 << (granule % 64);
        if value {
            used[granule / 64] |= bit;
        } else {
            used[granule / 64] &= !bit;
        }
    }
}

/// Гранули арени з одним власником. Drop стирає їх і повертає арені.
struct Slot {
    arena: Arc<Inner>,
    ptr: NonNull<u8>,
    first: usize,
    count: usize,
}

// SAFETY: слот одноосібно володіє своїми гранулами. З якого б потоку не прийшов Drop, він стирає
// лише їх, а повертає під м'ютексом арени.
unsafe impl Send for Slot {}
// SAFETY: через &Slot вміст лише читається; писати можна тільки через &mut.
unsafe impl Sync for Slot {}

impl Slot {
    fn bytes(&self) -> usize {
        self.count * GRANULE
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        // SAFETY: гранули змаплені на запис, поки живе арена (слот тримає її Arc), і належать
        // лише цьому слоту.
        unsafe { wipe_raw(self.ptr.as_ptr(), self.bytes()) };
        self.arena.release(self.first, self.count);
    }
}

/// Секрет фіксованого розміру в заблокованій пам'яті: MK, підключ, ключ авторизації.
///
/// Немає `Debug`, `Display`, `Clone` і `Copy`: секрет не потрапить у лог випадково й не
/// розмножиться (інваріант 3). Переміщення структури не переносить байтів — вони лишаються в
/// арені. Drop стирає.
pub struct SecretArray<const N: usize> {
    slot: Slot,
}

impl<const N: usize> SecretArray<N> {
    /// Байти секрету. Копію, зроблену з них, ніхто не стирає: працюйте за посиланням.
    pub fn expose(&self) -> &[u8; N] {
        // SAFETY: слот має щонайменше N байтів (take(N)), вирівнювання [u8; N] — 1, байти
        // ініціалізовані (арена заповнює нулями), а посилання живе не довше за &self.
        unsafe { &*self.slot.ptr.as_ptr().cast::<[u8; N]>() }
    }

    /// Байти секрету на запис.
    pub fn expose_mut(&mut self) -> &mut [u8; N] {
        // SAFETY: як в expose; &mut self гарантує, що інших посилань на слот немає.
        unsafe { &mut *self.slot.ptr.as_ptr().cast::<[u8; N]>() }
    }
}

/// Секрет змінної довжини до фіксованої місткості: пароль.
///
/// Не росте перенесенням, як `Vec`, тож копій у купі не лишає. Ні `Debug`, ні `Clone`; Drop і
/// [`SecretBuf::truncate`] стирають.
pub struct SecretBuf {
    slot: Slot,
    capacity: usize,
    len: usize,
}

impl SecretBuf {
    /// Місткість, задана при створенні.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Скільки байтів записано.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Чи порожній.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Записані байти.
    pub fn expose(&self) -> &[u8] {
        // SAFETY: перші len <= capacity <= slot.bytes() байтів слота ініціалізовані й належать
        // буферу; посилання живе не довше за &self.
        unsafe { std::slice::from_raw_parts(self.slot.ptr.as_ptr(), self.len) }
    }

    /// Дописує байти. Не влазить — [`SecMemError::BufferFull`], і буфер не змінюється.
    pub fn extend_from_slice(&mut self, bytes: &[u8]) -> Result<(), SecMemError> {
        let end = self
            .len
            .checked_add(bytes.len())
            .filter(|&end| end <= self.capacity)
            .ok_or(SecMemError::BufferFull)?;
        let dst = self.slot.ptr.as_ptr().wrapping_add(self.len);
        // SAFETY: len..end — у межах слота. Джерело не перекривається зі слотом: &mut self
        // виключає інші посилання на нього.
        unsafe { dst.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        self.len = end;
        Ok(())
    }

    /// Скорочує до `len` байтів; відрізане стирається.
    pub fn truncate(&mut self, len: usize) {
        if len >= self.len {
            return;
        }
        // SAFETY: len..self.len — у межах записаної частини слота.
        unsafe { wipe_raw(self.slot.ptr.as_ptr().wrapping_add(len), self.len - len) };
        self.len = len;
    }

    /// Стирає все записане.
    pub fn clear(&mut self) {
        self.truncate(0);
    }
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;
    use crate::testutil::{child_mode, forbid_core_dump, run_child, wait};

    const BOTH: [Backing; 2] = [Backing::SecretMem, Backing::Locked];

    impl Arena {
        fn peek(&self, offset: usize, len: usize) -> Vec<u8> {
            assert!(offset + len <= self.capacity());
            let start = self.inner.region.data().wrapping_add(offset);
            // SAFETY: діапазон у межах змапленої арени; тест читає, коли ніхто не пише.
            unsafe { std::slice::from_raw_parts(start, len) }.to_vec()
        }

        fn offset_of(&self, slot: &Slot) -> usize {
            slot.ptr.as_ptr() as usize - self.inner.region.data() as usize
        }
    }

    fn page() -> usize {
        page_size()
    }

    /// Відповідь «ні» для [`implements!`]: її бере компілятор, коли межа трейту не виконується.
    trait NotImplemented {
        const YES: bool = false;
    }
    impl<T: ?Sized> NotImplemented for T {}

    /// Чи реалізує тип трейт — без нової залежності: інхерентна константа перемагає трейтову,
    /// лише коли межа виконується.
    macro_rules! implements {
        ($ty:ty: $tr:path) => {{
            struct Probe<T: ?Sized>(std::marker::PhantomData<T>);
            // Для типу без трейту ця константа не використовується — у цьому й перевірка.
            #[allow(dead_code)]
            impl<T: ?Sized + $tr> Probe<T> {
                const YES: bool = true;
            }
            <Probe<$ty>>::YES
        }};
    }

    #[test]
    fn secret_types_cannot_leak_through_traits() {
        assert!(implements!(Arena: Clone), "перевірка сама має бачити трейт");
        assert!(!implements!(SecretArray<32>: std::fmt::Debug));
        assert!(!implements!(SecretArray<32>: std::fmt::Display));
        assert!(!implements!(SecretArray<32>: Clone));
        assert!(!implements!(SecretBuf: std::fmt::Debug));
        assert!(!implements!(SecretBuf: std::fmt::Display));
        assert!(!implements!(SecretBuf: Clone));
    }

    /// Ядро без `memfd_secret` (`ENOSYS`) — не поломка Kilogram: такі тести його пропускають.
    fn secretmem_missing() -> bool {
        let missing = Arena::with_backing(page(), Backing::SecretMem).err()
            == Some(SecMemError::Os {
                call: "memfd_secret",
                errno: libc::ENOSYS,
            });
        if missing {
            eprintln!("memfd_secret немає в цьому ядрі: перевіряю лише mlock");
        }
        missing
    }

    fn backings() -> Vec<Backing> {
        if secretmem_missing() {
            vec![Backing::Locked]
        } else {
            BOTH.to_vec()
        }
    }

    #[test]
    fn new_prefers_secretmem() {
        if secretmem_missing() {
            return;
        }
        let arena = Arena::new(DEFAULT_CAPACITY).unwrap();
        assert_eq!(arena.backing(), Backing::SecretMem);
        assert_eq!(arena.secretmem_error(), None);
    }

    #[test]
    fn both_backings_give_zeroed_page_rounded_arena() {
        for backing in backings() {
            let arena = Arena::with_backing(1000, backing).unwrap();
            assert_eq!(arena.backing(), backing);
            assert_eq!(arena.capacity(), page());
            assert!(arena.peek(0, arena.capacity()).iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn too_large_arena_is_rejected() {
        assert_eq!(
            Arena::with_backing(MAX_CAPACITY + 1, Backing::Locked).err(),
            Some(SecMemError::TooLarge)
        );
    }

    #[test]
    fn secrets_do_not_overlap() {
        for backing in backings() {
            let arena = Arena::with_backing(page(), backing).unwrap();
            let mut key = arena.array::<32>().unwrap();
            let mut auth = arena.array::<256>().unwrap();
            key.expose_mut().fill(1);
            auth.expose_mut().fill(2);
            assert!(key.expose().iter().all(|&b| b == 1));
            assert!(auth.expose().iter().all(|&b| b == 2));
        }
    }

    #[test]
    fn drop_wipes_the_secret_and_frees_its_place() {
        for backing in backings() {
            let arena = Arena::with_backing(page(), backing).unwrap();
            let mut key = arena.array::<GRANULE>().unwrap();
            key.expose_mut().fill(0xAA);
            let offset = arena.offset_of(&key.slot);
            drop(key);
            assert!(arena.peek(offset, GRANULE).iter().all(|&b| b == 0));
            let whole = arena.buf(arena.capacity()).unwrap();
            assert_eq!(arena.array::<1>().err(), Some(SecMemError::Exhausted));
            drop(whole);
            assert!(arena.array::<1>().is_ok());
        }
    }

    #[test]
    fn fragmented_arena_refuses_runs_it_does_not_have() {
        let arena = Arena::with_backing(page(), Backing::Locked).unwrap();
        let mut slots: Vec<_> = (0..page() / GRANULE)
            .map(|_| arena.array::<GRANULE>().unwrap())
            .collect();
        // Звільнити кожну другу гранулу: місця вдосталь, але не підряд.
        let mut index = 0;
        slots.retain(|_| {
            index += 1;
            index % 2 == 0
        });
        assert_eq!(
            arena.array::<{ 2 * GRANULE }>().err(),
            Some(SecMemError::Exhausted)
        );
        assert!(arena.array::<GRANULE>().is_ok());
    }

    #[test]
    fn in_use_counts_live_secrets_only() {
        let arena = Arena::with_backing(page(), Backing::Locked).unwrap();
        assert_eq!(arena.in_use(), 0);
        let key = arena.array::<32>().unwrap();
        let password = arena.buf(100).unwrap();
        assert_eq!(arena.in_use(), 3 * GRANULE);
        drop(key);
        assert_eq!(arena.in_use(), 2 * GRANULE);
        drop(password);
        assert_eq!(arena.in_use(), 0);
    }

    #[test]
    fn secret_keeps_its_arena_alive() {
        let key = {
            let arena = Arena::with_backing(page(), Backing::Locked).unwrap();
            let mut key = arena.array::<32>().unwrap();
            key.expose_mut().fill(7);
            key
        };
        assert!(key.expose().iter().all(|&b| b == 7));
    }

    #[test]
    fn buf_never_grows_past_capacity_and_wipes_what_it_cuts() {
        let arena = Arena::with_backing(page(), Backing::Locked).unwrap();
        let mut buf = arena.buf(10).unwrap();
        assert!(buf.is_empty());
        buf.extend_from_slice(b"pass").unwrap();
        buf.extend_from_slice(b"word12").unwrap();
        assert_eq!(buf.extend_from_slice(b"x"), Err(SecMemError::BufferFull));
        assert_eq!(buf.expose(), b"password12");
        assert_eq!(buf.capacity(), 10);
        let offset = arena.offset_of(&buf.slot);
        buf.truncate(4);
        assert_eq!(buf.expose(), b"pass");
        assert!(arena.peek(offset + 4, 6).iter().all(|&b| b == 0));
        buf.clear();
        assert_eq!(buf.len(), 0);
        assert!(arena.peek(offset, 10).iter().all(|&b| b == 0));
    }

    #[test]
    fn child_after_fork_does_not_get_the_arena() {
        for backing in backings() {
            let arena = Arena::with_backing(page(), backing).unwrap();
            let mut key = arena.array::<32>().unwrap();
            key.expose_mut().fill(0x5A);
            let address = key.slot.ptr.as_ptr();
            // SAFETY: нащадок робить лише async-signal-safe дії й одне читання.
            let pid = unsafe { libc::fork() };
            if pid == 0 {
                forbid_core_dump();
                // SAFETY: навмисно: MADV_DONTFORK лишив нащадка без цих сторінок, тож читання
                // має вбити його SIGSEGV до будь-якого використання значення.
                let _ = unsafe { address.read_volatile() };
                // SAFETY: _exit без деструкторів — нащадок не чіпає стану батька.
                unsafe { libc::_exit(0) };
            }
            assert_eq!(wait(pid).signal(), Some(libc::SIGSEGV), "{backing:?}");
            assert!(key.expose().iter().all(|&b| b == 0x5A));
        }
    }

    #[test]
    fn guard_child() {
        let Some(mode) = child_mode() else { return };
        let arena = Arena::new(page()).unwrap();
        let data = arena.inner.region.data();
        // SAFETY: data — початок змапленої арени.
        let _ = unsafe { data.read_volatile() };
        let guard = match mode.as_str() {
            "before" => data.wrapping_sub(1),
            "after" => data.wrapping_add(arena.capacity()),
            _ => return,
        };
        // SAFETY: навмисно: guard-сторінка без доступу, тож читання має вбити процес SIGSEGV до
        // будь-якого використання значення.
        let _ = unsafe { guard.read_volatile() };
        std::process::exit(0);
    }

    #[test]
    fn guard_pages_stop_overruns_both_ways() {
        for mode in ["before", "after"] {
            let status = run_child("arena::tests::guard_child", mode, None);
            assert_eq!(status.signal(), Some(libc::SIGSEGV), "{mode}");
        }
    }

    #[test]
    fn memlock_child() {
        if child_mode().as_deref() != Some("memlock") {
            return;
        }
        // Ліміт 16 КіБ: арена на 64 КіБ не влазить ні в memfd_secret, ні в mlock.
        assert_eq!(
            Arena::with_backing(64 * 1024, Backing::SecretMem).err(),
            Some(SecMemError::SecretMemBudget)
        );
        assert!(matches!(
            Arena::new(64 * 1024),
            Err(SecMemError::Os { call: "mlock", .. })
        ));
        // Мала влазить хоч би в запасний шлях. Який саме — не перевіряємо: бюджет memfd_secret
        // спільний з іншими процесами користувача. Але причину запасного шляху видно.
        let arena = Arena::new(page()).unwrap();
        assert_eq!(
            arena.secretmem_error().is_some(),
            arena.backing() == Backing::Locked
        );
    }

    #[test]
    fn exhausted_memlock_budget_is_an_error_not_a_crash() {
        if secretmem_missing() {
            return;
        }
        let status = run_child("arena::tests::memlock_child", "memlock", Some(16 * 1024));
        assert!(status.success(), "{status:?}");
    }

    #[test]
    fn sigchld_child() {
        if child_mode().as_deref() != Some("sigchld") {
            return;
        }
        // SAFETY: SIG_IGN для SIGCHLD — дія без обробника; процес-нащадок тестового бінаря.
        unsafe { libc::signal(libc::SIGCHLD, libc::SIG_IGN) };
        let arena = Arena::new(page()).unwrap();
        assert_eq!(arena.backing(), Backing::SecretMem);
    }

    #[test]
    fn ignored_sigchld_does_not_push_the_arena_to_mlock() {
        if secretmem_missing() {
            return;
        }
        let status = run_child("arena::tests::sigchld_child", "sigchld", None);
        assert!(status.success(), "{status:?}");
    }
}
