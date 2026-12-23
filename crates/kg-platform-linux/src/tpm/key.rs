//! Апаратний перець у TPM 2.0 ([`HardwareKey`], `AUDIT.md` D17).
//!
//! `K_hw` — первинний ключ HMAC: чип щоразу виводить його із свого секрету й нашого шаблону, а в
//! шаблоні — зерно. Тож назовні ключ не виходить ніколи, і кожна спроба пароля потребує самого чипа.
//! Зерна (їх два, [`Half`]) лежать в окремому NV-індексі: затерте зерно — це ключ, якого більше не
//! вивести, хоч би скільки копій диска лишилось.
//!
//! - **Пароль індексу — сіль заголовка**, тобто не секрет: зерно треба прочитати ще до пароля
//!   людини. Хто має чип, має й зерно; захищає воно не від нього, а від стертого й від копії диска.
//! - **Ієрархія підтвердження, а не власника:** чужий пароль власника чипа, поставлений пізніше,
//!   не замкне сховища. Скидання чипа губить зерна в будь-якому разі.
//! - **Захист чипа від підбору вимкнено:** він спільний на весь чип, і забутий пароль Kilogram
//!   замкнув би чужі ключі. Підбір тримають Argon2id і швидкість самого чипа.

use std::path::PathBuf;

use kg_platform::{
    CellsError, Half, HardwareKey, HardwareKeyError, PASSWORD_HASH_LEN, PEPPER_LEN, PepperKind,
    SEED_LEN, SEEDS_LEN,
};

use super::{
    Chip, Command, DEVICE, Fields, NV_READ, NV_READ_PUBLIC, RC_HANDLE, RC_NV_UNINITIALIZED, SHA256,
    TAG_SESSIONS, TpmError, answer_body, define, is_absent, look, nv_data, nv_public, open,
    undefine, write,
};

pub(super) const CREATE_PRIMARY: u32 = 0x0131;
pub(super) const HMAC_COMMAND: u32 = 0x0155;
pub(super) const FLUSH_CONTEXT: u32 = 0x0165;
pub(super) const GET_CAPABILITY: u32 = 0x017A;

pub(super) const ENDORSEMENT: u32 = 0x4000_000B;
const KEYEDHASH: u16 = 0x0008;
const HMAC_SCHEME: u16 = 0x0005;

/// `fixedTPM | fixedParent | sensitiveDataOrigin | userWithAuth | noDA | sign`: ключ вигадує сам
/// чип, і з нього він не вийде.
const KEY_ATTRIBUTES: u32 = 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6 | 1 << 10 | 1 << 18;

const CAP_HANDLES: u32 = 1;
const CAP_PROPERTIES: u32 = 6;
const PT_PERMANENT: u32 = 0x200;
/// `ownerAuthSet | endorsementAuthSet`.
const AUTH_SET: u32 = 1 | 1 << 1;

/// Звідки починаються NV-індекси.
const FIRST_INDEX: u32 = 0x0100_0000;
/// Скільки номерів просити за раз і скільки разів: на чипах їх одиниці, а відповідь — з шини.
const LIST_MAX: u32 = 64;
const LISTS_MAX: u32 = 16;

/// Ключ перцю в TPM цього комп'ютера.
#[derive(Clone, Debug)]
pub struct TpmKey(PathBuf);

impl TpmKey {
    /// Як [`TpmCells::at`](super::TpmCells::at).
    #[must_use]
    pub fn at(device: PathBuf) -> Self {
        Self(device)
    }
}

impl Default for TpmKey {
    fn default() -> Self {
        Self(DEVICE.into())
    }
}

/// Де зерна сховища із сіллю `place`: інші її байти, ніж у комірок.
fn handle(place: &[u8; 32]) -> u32 {
    let [_, _, _, _, a, b, c, d, ..] = *place;
    super::owner_index([a, b, c, d])
}

fn error(e: CellsError) -> HardwareKeyError {
    match e {
        CellsError::Unavailable => HardwareKeyError::Unavailable,
        // Чуже на нашому місці — нашого там немає.
        CellsError::Gone | CellsError::Foreign => HardwareKeyError::Gone,
        CellsError::Full => HardwareKeyError::Full,
        CellsError::Failed => HardwareKeyError::Failed,
    }
}

/// Тимчасовий ключ, створений відповіддю `TPM2_CreatePrimary`: дескриптор — до довжини тіла.
///
/// # Errors
/// [`TpmError`].
pub fn primary_handle(answer: &[u8]) -> Result<u32, TpmError> {
    let mut fields = Fields(answer);
    let (tag, size) = (fields.u16()?, fields.u32()?);
    if fields.u32()? != 0 {
        // Решту про відмову скаже спільний розбір.
        let refused = answer_body(answer, true).err();
        return Err(refused.unwrap_or(TpmError::Malformed));
    }
    if tag != TAG_SESSIONS || usize::try_from(size) != Ok(answer.len()) {
        return Err(TpmError::Malformed);
    }
    fields.u32()
}

/// Відповідь `TPM2_HMAC`: рівно один SHA-256.
///
/// # Errors
/// [`TpmError`].
pub fn hmac_data(answer: &[u8], out: &mut [u8; PEPPER_LEN]) -> Result<(), TpmError> {
    nv_data(answer, out)
}

fn run(chip: &mut impl Chip, command: Command) -> Result<Vec<u8>, HardwareKeyError> {
    chip.run(&command.finish()).map_err(error)
}

/// HMAC(K, `p`), де K чип виводить із зерна.
fn hmac(
    chip: &mut impl Chip,
    place: &[u8; 32],
    seed: &[u8; SEED_LEN],
    p: &[u8; PASSWORD_HASH_LEN],
    out: &mut [u8; PEPPER_LEN],
) -> Result<(), HardwareKeyError> {
    let mut unique = Vec::with_capacity(SEED_LEN + place.len());
    unique.extend_from_slice(seed);
    unique.extend_from_slice(place.first_chunk::<SEED_LEN>().unwrap_or(&[0; SEED_LEN]));
    let mut public = Command(Vec::with_capacity(super::ANSWER_MAX));
    public.u16(KEYEDHASH).u16(SHA256).u32(KEY_ATTRIBUTES);
    public
        .sized(&[])
        .u16(HMAC_SCHEME)
        .u16(SHA256)
        .sized(&unique);
    let mut command = Command::new(CREATE_PRIMARY, &[ENDORSEMENT], Some(&[]));
    // Порожній пароль ключа й порожнє «своє» у ньому: `TPM2B` із двох порожніх `TPM2B`.
    command.sized(&[0; 4]).sized(&public.0).sized(&[]).u32(0);
    let answer = run(chip, command)?;
    let key = primary_handle(&answer).map_err(|_| HardwareKeyError::Failed)?;

    let mut command = Command::new(HMAC_COMMAND, &[key], Some(&[]));
    command.sized(p).u16(SHA256);
    let answer = run(chip, command);
    let mut flush = Command::new(FLUSH_CONTEXT, &[], None);
    flush.u32(key);
    // Не вийшло — ключ зникне разом із нашим дескриптором.
    let _ = run(chip, flush);
    hmac_data(&answer?, out).map_err(|_| HardwareKeyError::Failed)
}

fn seed(
    chip: &mut impl Chip,
    place: &[u8; 32],
    half: Half,
    out: &mut [u8; SEED_LEN],
) -> Result<(), HardwareKeyError> {
    let index = handle(place);
    let at = u16::try_from(half.offset()).map_err(|_| HardwareKeyError::Failed)?;
    let len = u16::try_from(SEED_LEN).map_err(|_| HardwareKeyError::Failed)?;
    // Спершу — чий він: хибний пароль на чужому індексі без `NO_DA` наближав би блокування чипа.
    if !look(chip, index, SEEDS_LEN).map_err(error)? {
        return Err(HardwareKeyError::Gone);
    }
    let mut command = Command::new(NV_READ, &[index, index], Some(place));
    command.u16(len).u16(at);
    let answer = run(chip, command)?;
    nv_data(&answer, out).map_err(|e| match e {
        TpmError::Refused(RC_HANDLE | RC_NV_UNINITIALIZED) => HardwareKeyError::Gone,
        _ => HardwareKeyError::Failed,
    })
}

fn pepper(
    chip: &mut impl Chip,
    place: &[u8; 32],
    half: Half,
    p: &[u8; PASSWORD_HASH_LEN],
    out: &mut [u8; PEPPER_LEN],
) -> Result<(), HardwareKeyError> {
    let mut own = [0; SEED_LEN];
    seed(chip, place, half, &mut own)?;
    hmac(chip, place, &own, p, out)
}

fn create(
    chip: &mut impl Chip,
    place: &[u8; 32],
    seeds: &[u8; SEEDS_LEN],
) -> Result<(), HardwareKeyError> {
    let index = handle(place);
    // Сіль щойно вигадана: зайняте місце — збіг, і наступна спроба візьме інше.
    if look(chip, index, SEEDS_LEN).map_err(error)? {
        return Err(HardwareKeyError::Failed);
    }
    define(chip, index, place, SEEDS_LEN).map_err(error)?;
    let kept = fill(chip, index, place, seeds);
    if kept.is_err() {
        let _ = undefine(chip, index);
    }
    kept
}

/// Пише зерна й читає їх назад: сховище, зачинене зерном, якого чип не зберіг, не відкрити вже
/// ніколи.
fn fill(
    chip: &mut impl Chip,
    index: u32,
    place: &[u8; 32],
    seeds: &[u8; SEEDS_LEN],
) -> Result<(), HardwareKeyError> {
    write(chip, index, place, 0, seeds).map_err(error)?;
    let (first, second) = seeds.split_at(SEED_LEN);
    for (half, expected) in [(Half::First, first), (Half::Second, second)] {
        let mut found = [0; SEED_LEN];
        seed(chip, place, half, &mut found)?;
        if found != expected {
            return Err(HardwareKeyError::Failed);
        }
    }
    Ok(())
}

fn forget(
    chip: &mut impl Chip,
    place: &[u8; 32],
    half: Half,
    noise: &[u8; SEED_LEN],
) -> Result<(), HardwareKeyError> {
    let index = handle(place);
    if !look(chip, index, SEEDS_LEN).map_err(error)? {
        return Err(HardwareKeyError::Gone);
    }
    write(chip, index, place, half.offset(), noise).map_err(error)
}

fn destroy(chip: &mut impl Chip, place: &[u8; 32]) -> Result<(), HardwareKeyError> {
    let index = handle(place);
    match look(chip, index, SEEDS_LEN) {
        Ok(true) => {}
        // Немає чи чуже — нашого там уже немає.
        Ok(false) | Err(CellsError::Foreign) => return Ok(()),
        Err(e) => return Err(error(e)),
    }
    // Затерти — перше: видалити індекс міг би й не дати пароль власника чипа.
    let wiped = write(chip, index, place, 0, &[0; SEEDS_LEN]);
    let removed = undefine(chip, index);
    removed.or(wiped).map_err(error)
}

/// Чи дасть чип ключ новому сховищу: пароля власника немає, і спроба вдалась двічі однаково.
fn is_ready(chip: &mut impl Chip) -> Result<bool, HardwareKeyError> {
    let mut command = Command::new(GET_CAPABILITY, &[], None);
    command.u32(CAP_PROPERTIES).u32(PT_PERMANENT).u32(1);
    let answer = run(chip, command)?;
    if permanent(&answer).map_err(|_| HardwareKeyError::Failed)? & AUTH_SET != 0 {
        return Ok(false);
    }
    let mut tries = [[0; PEPPER_LEN]; 2];
    for out in &mut tries {
        hmac(chip, &[0; 32], &[0; SEED_LEN], &[0; PASSWORD_HASH_LEN], out)?;
    }
    let [first, second] = tries;
    Ok(first == second)
}

/// Усі місця з позначкою Kilogram, чиї б вони не були: солі їхніх сховищ чип не знає.
fn places(chip: &mut impl Chip) -> Result<Vec<u32>, HardwareKeyError> {
    let mut found = Vec::new();
    let mut from = FIRST_INDEX;
    for _ in 0..LISTS_MAX {
        let mut command = Command::new(GET_CAPABILITY, &[], None);
        command.u32(CAP_HANDLES).u32(from).u32(LIST_MAX);
        let answer = run(chip, command)?;
        let (more, listed) = handles(&answer).map_err(|_| HardwareKeyError::Failed)?;
        let last = listed.last().copied();
        for index in listed {
            let command = Command::new(NV_READ_PUBLIC, &[index], None);
            let public = nv_public(&run(chip, command)?);
            if public.is_ok_and(|public| public.index == index && public.is_marked()) {
                found.push(index);
            }
        }
        match last.and_then(|last| last.checked_add(1)) {
            Some(next) if more && next > from => from = next,
            _ => break,
        }
    }
    Ok(found)
}

/// Номери з відповіді `TPM2_GetCapability` і чи є ще.
///
/// # Errors
/// [`TpmError`].
pub fn handles(answer: &[u8]) -> Result<(bool, Vec<u32>), TpmError> {
    let mut fields = Fields(answer_body(answer, false)?);
    let more = fields.take(1)? != [0];
    let (cap, count) = (fields.u32()?, fields.u32()?);
    let mut listed = Vec::new();
    while !fields.0.is_empty() {
        listed.push(fields.u32()?);
    }
    if cap != CAP_HANDLES || usize::try_from(count) != Ok(listed.len()) {
        return Err(TpmError::Malformed);
    }
    Ok((more, listed))
}

/// `TPM_PT_PERMANENT` із відповіді `TPM2_GetCapability`.
///
/// # Errors
/// [`TpmError`].
pub fn permanent(answer: &[u8]) -> Result<u32, TpmError> {
    let mut fields = Fields(answer_body(answer, false)?);
    let _more = fields.take(1)?;
    let (cap, count, property) = (fields.u32()?, fields.u32()?, fields.u32()?);
    let value = fields.u32()?;
    let whole = fields.0.is_empty();
    if (cap, count, property, whole) != (CAP_PROPERTIES, 1, PT_PERMANENT, true) {
        return Err(TpmError::Malformed);
    }
    Ok(value)
}

/// Чужа команда посередині — не привід лишити людину без сховища.
fn again(mut ask: impl FnMut() -> Result<(), HardwareKeyError>) -> Result<(), HardwareKeyError> {
    match ask() {
        Err(HardwareKeyError::Failed) => ask(),
        done => done,
    }
}

impl HardwareKey for TpmKey {
    fn kind(&self) -> PepperKind {
        PepperKind::Tpm2
    }

    fn is_ready(&self) -> bool {
        let asked = open(&self.0).map_err(error);
        asked
            .and_then(|mut chip| is_ready(&mut chip))
            .unwrap_or(false)
    }

    fn create(&self, place: &[u8; 32], seeds: &[u8; SEEDS_LEN]) -> Result<(), HardwareKeyError> {
        create(&mut open(&self.0).map_err(error)?, place, seeds)
    }

    fn pepper(
        &self,
        place: &[u8; 32],
        half: Half,
        p: &[u8; PASSWORD_HASH_LEN],
        out: &mut [u8; PEPPER_LEN],
    ) -> Result<(), HardwareKeyError> {
        again(|| pepper(&mut open(&self.0).map_err(error)?, place, half, p, out))
    }

    fn forget(
        &self,
        place: &[u8; 32],
        half: Half,
        noise: &[u8; SEED_LEN],
    ) -> Result<(), HardwareKeyError> {
        again(|| forget(&mut open(&self.0).map_err(error)?, place, half, noise))
    }

    fn places(&self) -> Result<usize, HardwareKeyError> {
        Ok(places(&mut open(&self.0).map_err(error)?)?.len())
    }

    fn free_places(&self, agreed: usize) -> Result<(), HardwareKeyError> {
        let mut chip = open(&self.0).map_err(error)?;
        let found = places(&mut chip)?;
        if found.len() != agreed {
            return Err(HardwareKeyError::Failed);
        }
        for index in found {
            undefine(&mut chip, index).map_err(error)?;
        }
        Ok(())
    }

    fn destroy(&self, place: &[u8; 32]) -> Result<(), HardwareKeyError> {
        again(|| match open(&self.0) {
            // Немає пристрою — немає й ключів; немає прав — вони можуть бути цілі.
            Err(CellsError::Unavailable) if is_absent(&self.0) => Ok(()),
            chip => destroy(&mut chip.map_err(error)?, place),
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{Fake, Space};
    use super::super::{ATTRIBUTES, MARK, WRITTEN};
    use super::*;

    const PLACE: [u8; 32] = [0xC7; 32];
    const INPUT: [u8; 32] = [0x5A; 32];

    fn seeds() -> [u8; SEEDS_LEN] {
        std::array::from_fn(|n| if n < SEED_LEN { 1 } else { 2 })
    }

    fn ask(chip: &mut Fake, half: Half, p: [u8; 32]) -> Result<[u8; 32], HardwareKeyError> {
        let mut out = [0; 32];
        pepper(chip, &PLACE, half, &p, &mut out).map(|()| out)
    }

    pub(in super::super) fn count(chip: &mut impl Chip) -> usize {
        places(chip).unwrap().len()
    }

    /// Від створення до стирання: на підставному чипі й на програмному TPM.
    pub(in super::super) fn life_of_a_key(chip: &mut impl Chip) {
        let ask = |chip: &mut _, half| {
            let mut out = [0; 32];
            pepper(chip, &PLACE, half, &INPUT, &mut out).map(|()| out)
        };
        assert_eq!(is_ready(chip), Ok(true));
        assert_eq!(ask(chip, Half::First), Err(HardwareKeyError::Gone));
        create(chip, &PLACE, &seeds()).unwrap();
        assert_eq!(count(chip), 1);
        // Стільки разів, щоб забутий тимчасовий ключ переповнив чип.
        let first = ask(chip, Half::First).unwrap();
        for _ in 0..8 {
            assert_eq!(ask(chip, Half::First), Ok(first));
        }
        let second = ask(chip, Half::Second).unwrap();
        assert_ne!(first, second);
        forget(chip, &PLACE, Half::First, &[9; SEED_LEN]).unwrap();
        assert_ne!(ask(chip, Half::First), Ok(first));
        assert_eq!(ask(chip, Half::Second), Ok(second));
        destroy(chip, &PLACE).unwrap();
        assert_eq!(ask(chip, Half::Second), Err(HardwareKeyError::Gone));
        assert_eq!(count(chip), 0);
    }

    #[test]
    fn each_half_and_each_password_has_its_pepper() {
        let mut chip = Fake::default();
        life_of_a_key(&mut chip);
        assert_eq!(
            ask(&mut chip, Half::First, INPUT),
            Err(HardwareKeyError::Gone)
        );
        create(&mut chip, &PLACE, &seeds()).unwrap();
        let first = ask(&mut chip, Half::First, INPUT).unwrap();
        assert_eq!(ask(&mut chip, Half::First, INPUT), Ok(first));
        let second = ask(&mut chip, Half::Second, INPUT).unwrap();
        let other = ask(&mut chip, Half::First, [0; 32]).unwrap();
        assert!(first != second && first != other);
        // Чип тримає лише кілька тимчасових ключів на всіх.
        assert!(chip.keys.is_empty());
    }

    #[test]
    fn a_forgotten_half_is_gone_and_the_other_works() {
        let mut chip = Fake::default();
        create(&mut chip, &PLACE, &seeds()).unwrap();
        let before = [Half::First, Half::Second].map(|half| ask(&mut chip, half, INPUT));
        forget(&mut chip, &PLACE, Half::First, &[9; SEED_LEN]).unwrap();
        let after = [Half::First, Half::Second].map(|half| ask(&mut chip, half, INPUT));
        assert_ne!(before[0], after[0]);
        assert_eq!(before[1], after[1]);
    }

    #[test]
    fn destruction_is_final_and_repeatable() {
        let mut chip = Fake::default();
        create(&mut chip, &PLACE, &seeds()).unwrap();
        for _ in 0..2 {
            destroy(&mut chip, &PLACE).unwrap();
            assert!(chip.spaces.is_empty());
        }
        let gone = Err(HardwareKeyError::Gone);
        assert_eq!(ask(&mut chip, Half::First, INPUT), gone);
        assert_eq!(
            forget(&mut chip, &PLACE, Half::First, &[0; SEED_LEN]),
            Err(HardwareKeyError::Gone)
        );
        // Видалити не дає пароль власника, поставлений пізніше, а затерти — дає, і ключа вже немає.
        create(&mut chip, &PLACE, &seeds()).unwrap();
        chip.owner = b"set".to_vec();
        destroy(&mut chip, &PLACE).unwrap();
        assert_eq!(chip.spaces[&handle(&PLACE)].data, [0; SEEDS_LEN]);
    }

    #[test]
    fn a_foreign_index_is_left_alone() {
        let mut chip = Fake::default();
        let data = vec![9; 64];
        let foreign = Space {
            policy: Vec::new(),
            attributes: ATTRIBUTES | WRITTEN,
            auth: PLACE.to_vec(),
            data: data.clone(),
        };
        chip.spaces.insert(handle(&PLACE), foreign);
        assert!(create(&mut chip, &PLACE, &seeds()).is_err());
        assert!(ask(&mut chip, Half::First, INPUT).is_err());
        assert!(forget(&mut chip, &PLACE, Half::First, &[0; SEED_LEN]).is_err());
        destroy(&mut chip, &PLACE).unwrap();
        assert_eq!(chip.spaces[&handle(&PLACE)].data, data);
    }

    #[test]
    fn a_failed_creation_leaves_no_place_behind() {
        let mut full = Fake {
            room: Some(0),
            ..Fake::default()
        };
        let refused = create(&mut full, &PLACE, &seeds());
        assert_eq!(refused, Err(HardwareKeyError::Full));
        let mut tired = Fake {
            writes: Some(0),
            ..Fake::default()
        };
        let refused = create(&mut tired, &PLACE, &seeds());
        assert_eq!(refused, Err(HardwareKeyError::Failed));
        assert!(full.spaces.is_empty() && tired.spaces.is_empty());
    }

    #[test]
    fn a_chip_with_an_owner_is_not_offered() {
        let mut chip = Fake::default();
        assert_eq!(is_ready(&mut chip), Ok(true));
        assert!(chip.keys.is_empty() && chip.spaces.is_empty());
        for (permanent, ready) in [(1, false), (2, false), (1 << 8, true)] {
            chip.permanent = permanent;
            assert_eq!(is_ready(&mut chip), Ok(ready));
        }
    }

    #[test]
    fn only_marked_places_are_counted() {
        let mut chip = Fake::default();
        create(&mut chip, &PLACE, &seeds()).unwrap();
        let own = handle(&PLACE);
        let foreign = |policy: &[u8], attributes, len| Space {
            policy: policy.to_vec(),
            attributes,
            auth: Vec::new(),
            data: vec![0; len],
        };
        let ours = ATTRIBUTES | WRITTEN;
        // Старе місце без позначки — теж чуже: довести протилежне нічим.
        chip.spaces.insert(0x0180_0000, foreign(&[], ours, 512));
        chip.spaces.insert(0x01C0_0002, foreign(&[5; 32], ours, 32));
        chip.spaces.insert(0x01BF_FFFF, foreign(MARK, ours | 2, 32));
        assert_eq!(places(&mut chip), Ok(vec![own]));
        chip.spaces.insert(0x01BF_FFFE, foreign(MARK, ours, 288));
        assert_eq!(places(&mut chip), Ok(vec![own, 0x01BF_FFFE]));
        assert_eq!(places(&mut Fake::default()), Ok(Vec::new()));
    }

    #[test]
    fn a_broken_answer_is_an_error() {
        let mut chip = Fake::default();
        let mut command = Command::new(GET_CAPABILITY, &[], None);
        command.u32(CAP_PROPERTIES).u32(PT_PERMANENT).u32(1);
        let answer = chip.run(&command.finish()).unwrap();
        assert_eq!(permanent(&answer), Ok(0));
        for len in 0..answer.len() {
            assert_eq!(permanent(&answer[..len]), Err(TpmError::Malformed));
            assert_eq!(primary_handle(&answer[..len]), Err(TpmError::Malformed));
            assert_eq!(handles(&answer[..len]), Err(TpmError::Malformed));
        }
        // Відповідь на іншу команду — не ключ.
        assert_eq!(primary_handle(&answer), Err(TpmError::Malformed));
        assert_eq!(handles(&answer), Err(TpmError::Malformed));
        let refused = [0x80, 1, 0, 0, 0, 10, 0, 0, 0x09, 0x02];
        assert_eq!(primary_handle(&refused), Err(TpmError::Refused(0x902)));
    }

    #[test]
    fn cells_and_seeds_live_apart() {
        let place: [u8; 32] = std::array::from_fn(|n| u8::try_from(n).unwrap());
        assert_ne!(handle(&place), super::super::handle(&place));
        assert!((0x0180_0000..=0x01BF_FFFF).contains(&handle(&place)));
    }

    // Справжній чип: `cargo test -p kg-platform-linux -- --ignored the_real_chip`.
    #[test]
    #[ignore = "потрібен TPM і група tss"]
    fn the_real_chip_makes_a_pepper() {
        use std::io::Read;
        let mut place = [0; 32];
        let mut random = std::fs::File::open("/dev/urandom").unwrap();
        random.read_exact(&mut place).unwrap();
        let key = TpmKey::default();
        assert!(key.is_ready());
        key.create(&place, &seeds()).unwrap();
        let ask = |half| {
            let mut out = [0; 32];
            key.pepper(&place, half, &INPUT, &mut out).map(|()| out)
        };
        let before = [ask(Half::First), ask(Half::First), ask(Half::Second)];
        let forgotten = key.forget(&place, Half::First, &[9; SEED_LEN]);
        let after = [ask(Half::First), ask(Half::Second)];
        let destroyed = key.destroy(&place);
        assert_eq!((forgotten, destroyed), (Ok(()), Ok(())));
        assert!(before[0].is_ok() && before[0] == before[1] && before[0] != before[2]);
        assert!(after[0].is_ok() && after[0] != before[0] && after[1] == before[2]);
        assert_eq!(ask(Half::Second), Err(HardwareKeyError::Gone));
    }
}
