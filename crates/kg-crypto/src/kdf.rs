//! Argon2id і HKDF-SHA256 (ARCHITECTURE.md §4).

use core::num::NonZeroUsize;
use core::time::Duration;
use std::time::Instant;

use argon2::{Algorithm, Argon2, Block, Params, Version};
use rayon::{ThreadPool, ThreadPoolBuilder};
use zeroize::Zeroize;

use crate::stack::{WORD, wipe_stack};
use crate::{CryptoError, KEY_LEN};

/// Найдовший пароль, який приймаємо, у байтах UTF-8 після нормалізації (її робить `kg-vault`).
pub const MAX_PASSWORD_LEN: usize = 1024;
/// Довжина солі Argon2id (`hdr_salt` заголовка).
pub const SALT_LEN: usize = 32;

// Межі параметрів, які приймає формат (ARCHITECTURE.md §4.1). Їх перевіряють до запуску
// Argon2id, тож підроблений заголовок не попросить гігабайтів і годин. Підняти верхню межу
// пізніше можна без нової версії формату, опустити — ні.

/// Найменша пам'ять, КіБ: 19 MiB — мінімум OWASP для t = 2.
pub const MIN_M_KIB: u32 = 19_456;
/// Найменша пам'ять, КіБ, для одного проходу: 46 MiB — рядок OWASP «t = 1».
pub const MIN_M_KIB_ONE_PASS: u32 = 47_104;
/// Найбільша пам'ять, КіБ: 1 GiB — ціль калібрування на ПК.
pub const MAX_M_KIB: u32 = 1_048_576;
/// Найбільше проходів.
pub const MAX_T: u32 = 64;
/// Найбільше доріжок. На ПК калібрування бере 4 (рішення власника 10/12/2026); запас — для
/// пристроїв, де паралельність дешевша.
pub const MAX_P: u32 = 8;
/// Найбільший добуток m·t, КіБ·проходів: 1 GiB × 8. Найгірший підроблений заголовок — секунди
/// на ПК і десятки секунд на телефоні, а не години.
pub const MAX_WORK: u64 = 8_388_608;

/// Параметри Argon2id у межах формату. Створюються лише через [`Argon2Params::new`], тож
/// неперевірені числа з диска до Argon2id не дійдуть.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Argon2Params {
    m_kib: u32,
    t: u32,
    p: u32,
}

impl Argon2Params {
    /// Перевіряє параметри: пам'ять `m_kib` у КіБ, проходи `t`, доріжки `p`.
    ///
    /// # Errors
    /// [`CryptoError::ParamsOutOfBounds`], якщо будь-яке число поза межами формату.
    pub fn new(m_kib: u32, t: u32, p: u32) -> Result<Self, CryptoError> {
        let memory = (MIN_M_KIB..=MAX_M_KIB).contains(&m_kib);
        let passes = (1..=MAX_T).contains(&t) && (t > 1 || m_kib >= MIN_M_KIB_ONE_PASS);
        let lanes = (1..=MAX_P).contains(&p);
        let work = u64::from(m_kib)
            .checked_mul(u64::from(t))
            .is_some_and(|work| work <= MAX_WORK);
        if memory && passes && lanes && work {
            Ok(Self { m_kib, t, p })
        } else {
            Err(CryptoError::ParamsOutOfBounds)
        }
    }

    /// Пам'ять, КіБ.
    #[must_use]
    pub const fn m_kib(&self) -> u32 {
        self.m_kib
    }

    /// Проходи.
    #[must_use]
    pub const fn t(&self) -> u32 {
        self.t
    }

    /// Доріжки.
    #[must_use]
    pub const fn p(&self) -> u32 {
        self.p
    }
}

/// Argon2id v1.3 від пароля в `out` (P у ARCHITECTURE.md §4): 32 Б, без секрету й AD.
///
/// Доріжки рахує локальний пул потоків, який зупиняється після виклику (глобальний пул rayon
/// жив би до кінця процесу). Робочу пам'ять — до 1 GiB похідних від пароля блоків — крейт
/// виділяє й стирає сам, і на шляху помилки теж. Пам'ять виділяється з перевіркою, але ядро ОС
/// може віддати її ліниво: тоді нестачу помітить не цей виклик, а OOM-killer.
///
/// # Errors
/// [`CryptoError::PasswordTooLong`], [`CryptoError::OutOfMemory`], [`CryptoError::Threads`].
/// Після помилки `out` обнулено.
pub fn derive_password_hash(
    password: &[u8],
    salt: &[u8; SALT_LEN],
    params: &Argon2Params,
    out: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    let result = hash_password(password, salt, params, out);
    if result.is_err() {
        out.zeroize();
    }
    result
}

fn hash_password(
    password: &[u8],
    salt: &[u8; SALT_LEN],
    params: &Argon2Params,
    out: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    if password.len() > MAX_PASSWORD_LEN {
        return Err(CryptoError::PasswordTooLong);
    }
    let argon_params = Params::new(params.m_kib, params.t, params.p, Some(KEY_LEN))
        .map_err(|_| CryptoError::ParamsOutOfBounds)?;
    let mut memory = Memory::new(argon_params.block_count())?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let pool = kdf_pool(params.p)?;
    // Помилки тут не буває: довжини пароля, солі, виходу й пам'яті перевірено вище.
    pool.install(|| {
        argon.hash_password_into_with_memory(
            password,
            salt,
            out.as_mut_slice(),
            memory.0.as_mut_slice(),
        )
    })
    .map_err(|_| CryptoError::ParamsOutOfBounds)
}

/// Робоча пам'ять Argon2id. Крейт `argon2` своєї не стирає (його `Blocks` лише звільняє пам'ять),
/// тому блоки — тут, і `Drop` стирає їх незалежно від того, як закінчився виклик.
struct Memory(Vec<Block>);

impl Memory {
    fn new(blocks: usize) -> Result<Self, CryptoError> {
        let mut memory = Vec::new();
        memory
            .try_reserve_exact(blocks)
            .map_err(|_| CryptoError::OutOfMemory)?;
        memory.resize(blocks, Block::default());
        Ok(Self(memory))
    }
}

impl Memory {
    fn wipe(&mut self) {
        for block in &mut self.0 {
            block.zeroize();
        }
        #[cfg(test)]
        tests::WIPED_BLOCKS.fetch_add(self.0.len(), std::sync::atomic::Ordering::Relaxed);
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Стек потоку пулу: кадри argon2 — кілька КіБ, решта — запас.
const KDF_STACK: usize = 256 * 1024;
/// Скільки стека потік пулу стирає перед виходом. Кадри argon2 лежали глибше за точку, з якої
/// rayon кличе `exit_handler`, тож масив такого розміру їх накриває — оцінка, не вимір
/// (`AUDIT.md` S8: стеки загалом не стираються).
const STACK_WIPE: usize = 64 * 1024 / WORD;

fn kdf_pool(lanes: u32) -> Result<ThreadPool, CryptoError> {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let threads = usize::try_from(lanes).unwrap_or(1).clamp(1, cores.max(1));
    ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("kg-kdf-{i}"))
        .stack_size(KDF_STACK)
        .exit_handler(|_| wipe_stack::<STACK_WIPE>())
        .build()
        .map_err(|_| CryptoError::Threads)
}

/// Ціль калібрування Argon2id під пристрій.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalibrationTarget {
    /// Бажаний час одного розблокування.
    pub time: Duration,
    /// З якої пам'яті почати, КіБ.
    pub max_m_kib: u32,
    /// Нижче якої пам'яті не йти, КіБ. Не менше [`MIN_M_KIB_ONE_PASS`]: на ній можливий t = 1.
    pub min_m_kib: u32,
    /// Доріжки.
    pub lanes: u32,
}

/// ПК: ~2 с, до 1 GiB, 4 доріжки (ARCHITECTURE.md §4, рішення власника 10/12/2026).
pub const DESKTOP_TARGET: CalibrationTarget = CalibrationTarget {
    time: Duration::from_secs(2),
    max_m_kib: MAX_M_KIB,
    min_m_kib: 65_536,
    lanes: 4,
};

/// Android: ~1 с, до 256 MiB. Доріжок поки одна: рішення про паралельність стосувалось ПК, а
/// big.LITTLE і LMK треба поміряти на пристроях (фаза 10, `AUDIT.md` D25).
pub const ANDROID_TARGET: CalibrationTarget = CalibrationTarget {
    time: Duration::from_secs(1),
    max_m_kib: 262_144,
    min_m_kib: 65_536,
    lanes: 1,
};

/// Підбирає параметри Argon2id під цей пристрій справжніми вимірами (кілька секунд).
///
/// # Errors
/// Як у [`calibrate_with`].
pub fn calibrate(target: &CalibrationTarget) -> Result<Argon2Params, CryptoError> {
    calibrate_with(target, &mut |params| {
        let mut out = [0u8; KEY_LEN];
        let started = Instant::now();
        derive_password_hash(b"kilogram-calibration", &[0; SALT_LEN], params, &mut out)?;
        Ok(started.elapsed())
    })
}

/// Калібрування з підставним виміром `measure` — щоб логіку перевіряли тести без секунд Argon2id.
///
/// Починає з `max_m_kib` і одного проходу. Довше за півтори цілі чи нестача пам'яті — пам'ять
/// навпіл, не нижче `min_m_kib`. Вклались — ще вимір із двома проходами відділяє сталі витрати
/// (виділення й стирання пам'яті) від ціни проходу, і проходів стільки, скільки влазить у ціль,
/// у межах формату. Повільний навіть на мінімумі пристрій отримує (min, 1): розблокування
/// довше, ніж хотілося, — чесніше за слабший пароль. Вимірів не більше log₂(max/min) + 2.
///
/// # Errors
/// [`CryptoError::ParamsOutOfBounds`] — ціль поза межами формату; [`CryptoError::OutOfMemory`] —
/// пам'яті не вистачило навіть на мінімум; інші помилки виміру передаються як є.
pub fn calibrate_with(
    target: &CalibrationTarget,
    measure: &mut dyn FnMut(&Argon2Params) -> Result<Duration, CryptoError>,
) -> Result<Argon2Params, CryptoError> {
    Argon2Params::new(target.min_m_kib, 1, target.lanes)?;
    Argon2Params::new(target.max_m_kib, 1, target.lanes)?;
    if target.min_m_kib > target.max_m_kib || target.time.is_zero() {
        return Err(CryptoError::ParamsOutOfBounds);
    }
    let too_slow = target
        .time
        .saturating_add(target.time.checked_div(2).unwrap_or_default());
    let mut m_kib = target.max_m_kib;
    loop {
        let probe = Argon2Params::new(m_kib, 1, target.lanes)?;
        let at_minimum = m_kib == target.min_m_kib;
        match measure(&probe) {
            Ok(one) if one <= too_slow => return fit_passes(target, m_kib, one, measure),
            Ok(_) if at_minimum => return Ok(probe),
            Err(CryptoError::OutOfMemory) if at_minimum => return Err(CryptoError::OutOfMemory),
            Ok(_) | Err(CryptoError::OutOfMemory) => {
                m_kib = m_kib
                    .checked_div(2)
                    .unwrap_or(target.min_m_kib)
                    .max(target.min_m_kib);
            }
            Err(other) => return Err(other),
        }
    }
}

fn fit_passes(
    target: &CalibrationTarget,
    m_kib: u32,
    first: Duration,
    measure: &mut dyn FnMut(&Argon2Params) -> Result<Duration, CryptoError>,
) -> Result<Argon2Params, CryptoError> {
    let single = Argon2Params::new(m_kib, 1, target.lanes)?;
    if first >= target.time {
        return Ok(single);
    }
    // Один прохід на цій пам'яті щойно вдався: нестача пам'яті на наступних вимірах (тиск інших
    // процесів) — не причина відмовити у сховищі, а лише в точнішій оцінці.
    let mut again = |params: &Argon2Params| match measure(params) {
        Ok(time) => Ok(Some(time)),
        Err(CryptoError::OutOfMemory) => Ok(None),
        Err(other) => Err(other),
    };
    // Перший вимір на свіжій пам'яті платить за перші дотики до сторінок і витіснення кешу: на
    // зайнятому ПК — удвічі довше (1,9 с проти 0,9 с на 1 GiB). Без повтору цей шум виглядав би
    // як сталі витрати чи «два проходи не довші за один» і з'їдав би проходи.
    let Some(repeat) = again(&single)? else {
        return Ok(single);
    };
    let one = first.min(repeat);
    let Some(two) = again(&Argon2Params::new(m_kib, 2, target.lanes)?)? else {
        return Ok(single);
    };
    // Шум, з яким два проходи не довші за один, — консервативно: весь час одного — це прохід.
    let per_pass = if two > one {
        two.saturating_sub(one)
    } else {
        one
    };
    let fixed = one.saturating_sub(per_pass);
    let by_time = target
        .time
        .saturating_sub(fixed)
        .as_nanos()
        .checked_div(per_pass.as_nanos().max(1))
        .unwrap_or(1);
    let by_work = MAX_WORK.checked_div(u64::from(m_kib)).unwrap_or(1);
    let passes = by_time
        .min(u128::from(by_work))
        .min(u128::from(MAX_T))
        .max(1);
    Argon2Params::new(m_kib, u32::try_from(passes).unwrap_or(1), target.lanes)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::testutil::hex;

    const SALT: &[u8; 32] = b"kilogram-header-v1-test-salt-32b";

    // Тести з Argon2id ідуть по одному: тест пулу рахує потоки `kg-kdf-*` усього процесу.
    static ARGON: std::sync::Mutex<()> = std::sync::Mutex::new(());
    /// Скільки блоків стерто: доводить, що `Drop` робочої пам'яті справді стирає.
    pub(super) static WIPED_BLOCKS: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);

    #[test]
    fn bounds_accept_the_edges_and_refuse_one_past() {
        assert!(Argon2Params::new(MIN_M_KIB, 2, 1).is_ok());
        assert!(Argon2Params::new(MIN_M_KIB - 1, 2, 1).is_err());
        assert!(Argon2Params::new(MAX_M_KIB, 8, MAX_P).is_ok());
        assert!(Argon2Params::new(MAX_M_KIB + 1, 2, 1).is_err());
        assert!(Argon2Params::new(MIN_M_KIB, MAX_T, 1).is_ok());
        assert!(Argon2Params::new(MIN_M_KIB, MAX_T + 1, 1).is_err());
        assert!(Argon2Params::new(MIN_M_KIB, 0, 1).is_err());
        assert!(Argon2Params::new(MIN_M_KIB, 2, 0).is_err());
        assert!(Argon2Params::new(MIN_M_KIB, 2, MAX_P + 1).is_err());
        assert!(Argon2Params::new(u32::MAX, u32::MAX, u32::MAX).is_err());
    }

    #[test]
    fn one_pass_needs_the_larger_memory() {
        assert!(Argon2Params::new(MIN_M_KIB_ONE_PASS - 1, 1, 1).is_err());
        assert!(Argon2Params::new(MIN_M_KIB_ONE_PASS, 1, 1).is_ok());
    }

    #[test]
    fn work_product_is_bounded() {
        assert!(Argon2Params::new(MAX_M_KIB, 8, 1).is_ok());
        assert!(Argon2Params::new(MAX_M_KIB, 9, 1).is_err());
        assert!(Argon2Params::new(131_072, 64, 1).is_ok());
        assert!(Argon2Params::new(131_073, 64, 1).is_err());
    }

    // Пораховано еталонним argon2 (20190702): `echo -n kg-test-password |
    // argon2 kilogram-header-v1-test-salt-32b -id -v 13 -t 2 -k 19456 -p <p> -l 32 -r`.
    #[test]
    fn password_hash_matches_the_reference_implementation() {
        let _serial = ARGON.lock().unwrap();
        for (p, expected) in [
            (
                1,
                "fbb45be9c296ad759f9c35b832b7ec617a250b21612d9aeaa25fd92d82b0bdaa",
            ),
            (
                4,
                "b26f25bcc68cd807c5782cfb9e1fa799b505f7b92aadd576e75c52ca14f5dc9d",
            ),
        ] {
            let params = Argon2Params::new(MIN_M_KIB, 2, p).unwrap();
            let mut out = [0u8; KEY_LEN];
            derive_password_hash(b"kg-test-password", SALT, &params, &mut out).unwrap();
            assert_eq!(out.as_slice(), hex(expected), "p = {p}");
        }
    }

    // RFC 9106 §5.3 — із секретом і AD, яких наша обгортка не має, тож напряму через крейт.
    #[test]
    fn argon2_crate_matches_rfc9106() {
        let _serial = ARGON.lock().unwrap();
        let params = argon2::ParamsBuilder::new()
            .m_cost(32)
            .t_cost(3)
            .p_cost(4)
            .data(argon2::AssociatedData::new(&[4; 12]).unwrap())
            .output_len(32)
            .build()
            .unwrap();
        let mut memory = Memory::new(params.block_count()).unwrap();
        let argon =
            Argon2::new_with_secret(&[3; 8], Algorithm::Argon2id, Version::V0x13, params).unwrap();
        let mut out = [0u8; 32];
        kdf_pool(4)
            .unwrap()
            .install(|| {
                argon.hash_password_into_with_memory(
                    &[1; 32],
                    &[2; 16],
                    &mut out,
                    memory.0.as_mut_slice(),
                )
            })
            .unwrap();
        assert_eq!(
            out.as_slice(),
            hex("0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659")
        );
    }

    #[test]
    fn too_long_password_is_refused_and_out_is_cleared() {
        let _serial = ARGON.lock().unwrap();
        let params = Argon2Params::new(MIN_M_KIB, 2, 1).unwrap();
        let mut out = [0xAA; KEY_LEN];
        let long = [b'x'; MAX_PASSWORD_LEN + 1];
        assert_eq!(
            derive_password_hash(&long, SALT, &params, &mut out),
            Err(CryptoError::PasswordTooLong)
        );
        assert_eq!(out, [0; KEY_LEN]);
        assert!(derive_password_hash(&long[..MAX_PASSWORD_LEN], SALT, &params, &mut out).is_ok());
    }

    #[test]
    fn derivation_wipes_its_memory() {
        use std::sync::atomic::Ordering;
        let _serial = ARGON.lock().unwrap();
        let params = Argon2Params::new(MIN_M_KIB, 2, 1).unwrap();
        let mut out = [0u8; KEY_LEN];
        let before = WIPED_BLOCKS.load(Ordering::Relaxed);
        derive_password_hash(b"pw", SALT, &params, &mut out).unwrap();
        assert!(WIPED_BLOCKS.load(Ordering::Relaxed) - before >= MIN_M_KIB as usize);
    }

    #[test]
    fn memory_is_wiped_on_drop() {
        let mut memory = Memory::new(4).unwrap();
        for block in &mut memory.0 {
            block.as_mut().fill(u64::MAX);
        }
        memory.wipe();
        assert!(memory.0.iter().all(|b| b.as_ref().iter().all(|w| *w == 0)));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn pool_threads_stop_after_the_call() {
        let _serial = ARGON.lock().unwrap();
        fn kdf_threads() -> usize {
            std::fs::read_dir("/proc/self/task")
                .unwrap()
                .filter(|t| {
                    let comm = t.as_ref().unwrap().path().join("comm");
                    std::fs::read_to_string(comm).is_ok_and(|n| n.starts_with("kg-kdf-"))
                })
                .count()
        }
        let params = Argon2Params::new(MIN_M_KIB, 2, 4).unwrap();
        let mut out = [0u8; KEY_LEN];
        derive_password_hash(b"pw", SALT, &params, &mut out).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while kdf_threads() != 0 {
            assert!(Instant::now() < deadline, "kdf threads outlived the call");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Модель часу: сталі витрати й проходи, обидва пропорційні пам'яті.
    fn model(
        fixed_per_gib: Duration,
        pass_per_gib: Duration,
        oom_above_kib: u32,
    ) -> impl FnMut(&Argon2Params) -> Result<Duration, CryptoError> {
        move |params| {
            if params.m_kib() > oom_above_kib {
                return Err(CryptoError::OutOfMemory);
            }
            let share = f64::from(params.m_kib()) / f64::from(MAX_M_KIB);
            Ok(fixed_per_gib.mul_f64(share) + pass_per_gib.mul_f64(share * f64::from(params.t())))
        }
    }

    fn calibrated(per_gib: Duration, oom_above: u32) -> (Argon2Params, usize) {
        calibrated_with_fixed(Duration::ZERO, per_gib, oom_above)
    }

    fn calibrated_with_fixed(
        fixed: Duration,
        per_gib: Duration,
        oom_above: u32,
    ) -> (Argon2Params, usize) {
        let mut calls = 0;
        let mut inner = model(fixed, per_gib, oom_above);
        let params = calibrate_with(&DESKTOP_TARGET, &mut |p| {
            calls += 1;
            inner(p)
        })
        .unwrap();
        (params, calls)
    }

    #[test]
    fn calibration_scales_passes_then_memory() {
        let gib = MAX_M_KIB;
        // Швидка машина: проходів упирається в межу m·t.
        assert_eq!(
            calibrated(Duration::from_millis(50), gib).0,
            Argon2Params::new(gib, 8, 4).unwrap()
        );
        // Типовий ПК: 0,7 с на прохід → 2 проходи.
        assert_eq!(
            calibrated(Duration::from_millis(700), gib).0,
            Argon2Params::new(gib, 2, 4).unwrap()
        );
        // Повільний ПК: 4 с на гібібайт → 512 MiB, 1 прохід.
        assert_eq!(
            calibrated(Duration::from_secs(4), gib).0,
            Argon2Params::new(gib / 2, 1, 4).unwrap()
        );
        // Нестача пам'яті вище 512 MiB.
        assert_eq!(
            calibrated(Duration::from_millis(500), gib / 2).0,
            Argon2Params::new(gib / 2, 8, 4).unwrap()
        );
        // Дуже повільний пристрій: мінімум і один прохід, а не відмова.
        let (params, calls) = calibrated(Duration::from_secs(600), gib);
        assert_eq!(
            params,
            Argon2Params::new(DESKTOP_TARGET.min_m_kib, 1, 4).unwrap()
        );
        assert_eq!(calls, 5);
        // Довше за ціль, але в межах півтори — один прохід без другого виміру.
        assert_eq!(
            calibrated(Duration::from_millis(2_500), gib),
            (Argon2Params::new(gib, 1, 4).unwrap(), 1)
        );
    }

    #[test]
    fn calibration_separates_fixed_cost_from_passes() {
        // 0,3 с сталих витрат і 0,4 с на прохід: один вимір дав би floor(2 / 0,7) = 2 проходи,
        // два — floor((2 − 0,3) / 0,4) = 4.
        let (params, calls) = calibrated_with_fixed(
            Duration::from_millis(300),
            Duration::from_millis(400),
            MAX_M_KIB,
        );
        assert_eq!(params, Argon2Params::new(MAX_M_KIB, 4, 4).unwrap());
        assert_eq!(calls, 3);
    }

    #[test]
    fn calibration_ignores_a_cold_first_measurement() {
        // Перший вимір на свіжій пам'яті вдвічі довший (живий замір на зайнятому ПК: 1,9 с проти
        // 0,9 с). Без повтору модель побачила б «два проходи не довші за один» і дала б t = 1.
        let mut inner = model(
            Duration::from_millis(300),
            Duration::from_millis(400),
            MAX_M_KIB,
        );
        let mut calls = 0;
        let params = calibrate_with(&DESKTOP_TARGET, &mut |p| {
            calls += 1;
            let time = inner(p)?;
            Ok(if calls == 1 {
                time * 2 + Duration::from_millis(500)
            } else {
                time
            })
        })
        .unwrap();
        assert_eq!(params, Argon2Params::new(MAX_M_KIB, 4, 4).unwrap());
    }

    #[test]
    fn calibration_fails_honestly() {
        let mut oom = |_: &Argon2Params| Err(CryptoError::OutOfMemory);
        assert_eq!(
            calibrate_with(&DESKTOP_TARGET, &mut oom),
            Err(CryptoError::OutOfMemory)
        );
        // Без потоків пам'ять не зменшують: помилка одразу, а не після п'яти вимірів.
        let mut calls = 0;
        let mut no_threads = |_: &Argon2Params| {
            calls += 1;
            Err(CryptoError::Threads)
        };
        assert_eq!(
            calibrate_with(&DESKTOP_TARGET, &mut no_threads),
            Err(CryptoError::Threads)
        );
        assert_eq!(calls, 1);
        // Другий вимір без пам'яті — лишається перевірений один прохід.
        let mut second_fails = |p: &Argon2Params| {
            if p.t() == 2 {
                Err(CryptoError::OutOfMemory)
            } else {
                Ok(Duration::from_millis(500))
            }
        };
        assert_eq!(
            calibrate_with(&DESKTOP_TARGET, &mut second_fails),
            Ok(Argon2Params::new(MAX_M_KIB, 1, 4).unwrap())
        );
        let mut never = |_: &Argon2Params| -> Result<Duration, CryptoError> { unreachable!() };
        for bad in [
            CalibrationTarget {
                min_m_kib: MIN_M_KIB,
                ..DESKTOP_TARGET
            },
            CalibrationTarget {
                max_m_kib: MAX_M_KIB + 1,
                ..DESKTOP_TARGET
            },
            CalibrationTarget {
                min_m_kib: MAX_M_KIB,
                max_m_kib: 65_536,
                ..DESKTOP_TARGET
            },
            CalibrationTarget {
                lanes: 0,
                ..DESKTOP_TARGET
            },
            CalibrationTarget {
                time: Duration::ZERO,
                ..DESKTOP_TARGET
            },
        ] {
            assert_eq!(
                calibrate_with(&bad, &mut never),
                Err(CryptoError::ParamsOutOfBounds)
            );
        }
        for target in [DESKTOP_TARGET, ANDROID_TARGET] {
            let mut instant = |_: &Argon2Params| Ok(Duration::from_nanos(1));
            assert!(calibrate_with(&target, &mut instant).is_ok());
        }
    }

    // Справжній вимір на цьому пристрої: `cargo test -p kg-crypto --release -- --ignored --nocapture`.
    #[test]
    #[ignore = "секунди Argon2id; запускати вручну, цифри — у PR"]
    fn calibrate_on_this_machine() {
        for (name, target) in [("desktop", DESKTOP_TARGET), ("android", ANDROID_TARGET)] {
            let started = Instant::now();
            let params = calibrate(&target).unwrap();
            let calibration = started.elapsed();
            let mut out = [0u8; KEY_LEN];
            let started = Instant::now();
            derive_password_hash(b"pw", SALT, &params, &mut out).unwrap();
            println!(
                "{name}: m = {} MiB, t = {}, p = {}; unlock {:?}, calibration {calibration:?}",
                params.m_kib() / 1024,
                params.t(),
                params.p(),
                started.elapsed()
            );
        }
    }
}
