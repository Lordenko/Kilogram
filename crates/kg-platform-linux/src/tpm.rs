//! Комірки в пам'яті TPM 2.0 ([`HardwareCells`]): один NV-індекс на встановлення. Перець для пароля —
//! поруч, у [`key`]. Команди пишемо самі, просто в `/dev/tpmrm0`: потрібно їх дев'ять, а `tpm2-tss` —
//! це сотні тисяч рядків C у процесі з ключами. Розкладка — TPM 2.0 Library, частини 2 і 3; числа там — big-endian.
//!
//! - **Чужого не чіпаємо.** Індекс наш, лише якщо в нього наші властивості й розмір; усе інше на
//!   цьому місці — [`CellsError::Foreign`].
//! - **Пароль індексу йде до чипа відкритим.** На окремому чипі (не fTPM) його й комірки видно тому,
//!   хто слухає шину плати, поки Kilogram розблоковано. Самої комірки мало: ключ виводиться ще й із
//!   секрету сховища.
//! - **Стирання — за словом чипа.** Специфікація не обіцяє, що старе значення зникає з флеш-пам'яті
//!   під ним (`AUDIT.md` D12).
//!
//! Буфери з паролем і комірками — у купі: звільнене в ядрі стирає алокатор (`AUDIT.md` S8).

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use kg_platform::{CELL_LEN, CELLS, CELLS_LEN, CellsError, CellsKey, HardwareCells};
use rustix::fs::OFlags;

pub mod key;

/// Пристрій із власним менеджером ресурсів: чужі сесії нам не заважають, а наші — чужим.
const DEVICE: &str = "/dev/tpmrm0";

/// Більшої відповіді TPM не дає (`TPM2_MAX_RESPONSE_SIZE`).
const ANSWER_MAX: usize = 4096;
/// Скільки байтів за раз пише й найскромніший чип (`TPM2_PT_NV_BUFFER_MAX` ≥ 512).
const CHUNK: usize = 256;

const TAG_PLAIN: u16 = 0x8001;
const TAG_SESSIONS: u16 = 0x8002;

const NV_UNDEFINE_SPACE: u32 = 0x0122;
const NV_DEFINE_SPACE: u32 = 0x012A;
const NV_WRITE: u32 = 0x0137;
const NV_READ: u32 = 0x014E;
const NV_READ_PUBLIC: u32 = 0x0169;

const OWNER: u32 = 0x4000_0001;
const PASSWORD_SESSION: u32 = 0x4000_0009;
const SHA256: u16 = 0x000B;

/// Індекси, які роздає власник TPM: `0x0180_0000..=0x01BF_FFFF` (TCG Registry of Reserved Handles).
const FIRST_HANDLE: u32 = 0x0180_0000;
const HANDLE_MASK: u32 = 0x003F_FFFF;

const AUTH_WRITE: u32 = 1 << 2;
const AUTH_READ: u32 = 1 << 18;
/// Хибний пароль не наближає блокування всього TPM: 256 випадкових бітів не підібрати й так.
const NO_DA: u32 = 1 << 25;
const ATTRIBUTES: u32 = AUTH_WRITE | AUTH_READ | NO_DA;
/// Стан, а не властивість: ставить сам TPM.
const WRITTEN: u32 = 1 << 29;

const RC_HANDLE: u32 = 0x08B;
const RC_NV_UNINITIALIZED: u32 = 0x14A;
const RC_NV_SPACE: u32 = 0x14B;
const RC_NV_DEFINED: u32 = 0x14C;

/// Комірки в TPM цього комп'ютера.
#[derive(Clone, Debug)]
pub struct TpmCells(PathBuf);

impl TpmCells {
    /// `device` — інший пристрій замість чипа цього комп'ютера: емулятор у перевірках.
    #[must_use]
    pub fn at(device: PathBuf) -> Self {
        Self(device)
    }
}

impl Default for TpmCells {
    fn default() -> Self {
        Self(DEVICE.into())
    }
}

/// Відмова чипа чи відповідь, якої не розібрати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpmError {
    /// Код відмови без номерів параметра, сесії й дескриптора.
    Refused(u32),
    /// Не відповідь TPM.
    Malformed,
}

/// Відкрита частина NV-індексу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvPublic {
    /// Індекс.
    pub index: u32,
    /// Властивості.
    pub attributes: u32,
    /// Довжина.
    pub size: u16,
    /// Чия політика доступу в нього записана.
    pub mark: Mark,
}

/// Позначка індексу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Політики немає.
    None,
    /// Kilogram.
    Ours,
    /// Чужа.
    Other,
}

/// Позначка наших індексів: лежить на місці політики доступу, яку за нашими властивостями ніхто не
/// перевіряє. Без неї покинуте місце не відрізнити від чужого такої самої довжини (`AUDIT.md`
/// D71); самої присутності Kilogram вона не видає більше, ніж тека з його даними.
const MARK: &[u8; 32] = b"A place that belongs to Kilogram";

/// Довжина комірок сховищ, створених до 24/12/2026: їх було шістнадцять, і без позначки.
const OLD_CELLS_LEN: usize = 512;

impl NvPublic {
    /// Наш, якщо в нього наші властивості, позначка й довжина `size`.
    fn is_ours(self, index: u32, size: usize) -> bool {
        let len = usize::from(self.size);
        self.index == index
            && self.attributes & !WRITTEN == ATTRIBUTES
            && match self.mark {
                Mark::Ours => len == size,
                Mark::None => size == CELLS_LEN && len == OLD_CELLS_LEN,
                Mark::Other => false,
            }
    }

    /// Місце якогось сховища Kilogram. Старих, без позначки, тут немає: довжина й властивості — ще
    /// не доказ, що воно не чуже.
    fn is_marked(self) -> bool {
        self.mark == Mark::Ours && self.attributes & !WRITTEN == ATTRIBUTES
    }
}

/// Індекс власника за чотирма байтами солі.
fn owner_index(bytes: [u8; 4]) -> u32 {
    FIRST_HANDLE | (u32::from_be_bytes(bytes) & HANDLE_MASK)
}

/// Де індекс із місцем `place`.
fn handle(place: &[u8; 32]) -> u32 {
    let [a, b, c, d, ..] = *place;
    owner_index([a, b, c, d])
}

/// Команда, що складається.
struct Command(Vec<u8>);

impl Command {
    fn new(code: u32, handles: &[u32], password: Option<&[u8]>) -> Self {
        let tag = if password.is_some() {
            TAG_SESSIONS
        } else {
            TAG_PLAIN
        };
        // Одразу з запасом: зростання лишало б копії пароля дорогою.
        let mut command = Self(Vec::with_capacity(ANSWER_MAX));
        command.u16(tag).u32(0).u32(code);
        for handle in handles {
            command.u32(*handle);
        }
        if let Some(password) = password {
            let mut session = Self(Vec::with_capacity(ANSWER_MAX));
            session.u32(PASSWORD_SESSION).sized(&[]).byte(0);
            session.sized(password);
            command.u32(u32::try_from(session.0.len()).unwrap_or(0));
            command.0.extend_from_slice(&session.0);
        }
        command
    }

    fn byte(&mut self, value: u8) -> &mut Self {
        self.0.push(value);
        self
    }

    fn u16(&mut self, value: u16) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// `TPM2B`: довжина й самі байти.
    fn sized(&mut self, bytes: &[u8]) -> &mut Self {
        self.u16(u16::try_from(bytes.len()).unwrap_or(0));
        self.0.extend_from_slice(bytes);
        self
    }

    fn finish(mut self) -> Vec<u8> {
        let len = u32::try_from(self.0.len()).unwrap_or(0);
        if let Some(size) = self.0.get_mut(2..6) {
            size.copy_from_slice(&len.to_be_bytes());
        }
        self.0
    }
}

/// Байти відповіді, від початку до кінця.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], TpmError> {
        let (head, rest) = self.0.split_at_checked(len).ok_or(TpmError::Malformed)?;
        self.0 = rest;
        Ok(head)
    }

    fn u16(&mut self) -> Result<u16, TpmError> {
        let bytes = self.take(2)?.try_into().map_err(|_| TpmError::Malformed)?;
        Ok(u16::from_be_bytes(bytes))
    }

    fn u32(&mut self) -> Result<u32, TpmError> {
        let bytes = self.take(4)?.try_into().map_err(|_| TpmError::Malformed)?;
        Ok(u32::from_be_bytes(bytes))
    }

    fn sized(&mut self) -> Result<Fields<'a>, TpmError> {
        let len = self.u16()?;
        Ok(Fields(self.take(len.into())?))
    }
}

/// Тіло відповіді після коду. Відмова коротша за успіх, і мітка в неї інша.
///
/// # Errors
/// [`TpmError`].
pub fn answer_body(answer: &[u8], sessions: bool) -> Result<&[u8], TpmError> {
    let mut fields = Fields(answer);
    let tag = fields.u16()?;
    let size = fields.u32()?;
    let code = fields.u32()?;
    if usize::try_from(size) != Ok(answer.len()) || !matches!(tag, TAG_PLAIN | TAG_SESSIONS) {
        return Err(TpmError::Malformed);
    }
    if code != 0 {
        // Біт 7 — «код формату 1»: у ньому ще й котрий параметр чи сесія винні.
        let bare = if code & 0x80 == 0 { code } else { code & 0x0BF };
        return Err(TpmError::Refused(bare));
    }
    if tag != if sessions { TAG_SESSIONS } else { TAG_PLAIN } {
        return Err(TpmError::Malformed);
    }
    if !sessions {
        return Ok(fields.0);
    }
    let len = usize::try_from(fields.u32()?).map_err(|_| TpmError::Malformed)?;
    fields.take(len)
}

/// Відповідь `TPM2_NV_ReadPublic`.
///
/// # Errors
/// [`TpmError`].
pub fn nv_public(answer: &[u8]) -> Result<NvPublic, TpmError> {
    let mut public = Fields(answer_body(answer, false)?).sized()?;
    let index = public.u32()?;
    let _name_hash = public.u16()?;
    let attributes = public.u32()?;
    let mark = match public.sized()?.0 {
        [] => Mark::None,
        policy if policy == MARK => Mark::Ours,
        _ => Mark::Other,
    };
    let size = public.u16()?;
    if !public.0.is_empty() {
        return Err(TpmError::Malformed);
    }
    Ok(NvPublic {
        index,
        attributes,
        size,
        mark,
    })
}

/// Відповідь `TPM2_NV_Read`: рівно `out.len()` байтів.
///
/// # Errors
/// [`TpmError`].
pub fn nv_data(answer: &[u8], out: &mut [u8]) -> Result<(), TpmError> {
    let mut fields = Fields(answer_body(answer, true)?);
    let data = fields.sized()?;
    if data.0.len() != out.len() || !fields.0.is_empty() {
        return Err(TpmError::Malformed);
    }
    out.copy_from_slice(data.0);
    Ok(())
}

/// Те, що виконує команди: чип або підставний у тестах.
trait Chip {
    fn run(&mut self, command: &[u8]) -> Result<Vec<u8>, CellsError>;
}

impl Chip for File {
    fn run(&mut self, command: &[u8]) -> Result<Vec<u8>, CellsError> {
        // Одна команда — один `write`, одна відповідь — один `read`: інакше драйвер не розуміє.
        let written = self.write(command).map_err(|_| CellsError::Failed)?;
        if written != command.len() {
            return Err(CellsError::Failed);
        }
        let mut answer = vec![0; ANSWER_MAX];
        let read = self.read(&mut answer).map_err(|_| CellsError::Failed)?;
        answer.truncate(read);
        Ok(answer)
    }
}

fn open(device: &Path) -> Result<File, CellsError> {
    let flags = OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NOCTTY;
    let flags = i32::try_from(flags.bits()).map_err(|_| CellsError::Unavailable)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).custom_flags(flags);
    let mut patience = 0_u32;
    let file = loop {
        match options.open(device) {
            Ok(file) => break file,
            // Сигнал чи чужа команда посередині: пристрій є.
            Err(e) if e.kind() == ErrorKind::Interrupted && patience < 8 => {
                patience = patience.saturating_add(1);
            }
            Err(_) => return Err(CellsError::Unavailable),
        }
    };
    let kind = file.metadata().map_err(|_| CellsError::Unavailable)?;
    if kind.file_type().is_char_device() {
        Ok(file)
    } else {
        Err(CellsError::Unavailable)
    }
}

/// Чий індекс на цьому місці: `Ok(true)` — наш, `Ok(false)` — нічий.
fn look(chip: &mut impl Chip, index: u32, size: usize) -> Result<bool, CellsError> {
    let answer = chip.run(&Command::new(NV_READ_PUBLIC, &[index], None).finish())?;
    match nv_public(&answer) {
        Ok(public) if public.is_ours(index, size) => Ok(true),
        Ok(_) => Err(CellsError::Foreign),
        Err(TpmError::Refused(RC_HANDLE)) => Ok(false),
        Err(_) => Err(CellsError::Failed),
    }
}

/// Виконує команду, від якої потрібен лише успіх.
fn done(chip: &mut impl Chip, command: Command) -> Result<(), CellsError> {
    let answer = chip.run(&command.finish())?;
    match answer_body(&answer, true) {
        Ok(_) => Ok(()),
        Err(TpmError::Refused(RC_NV_DEFINED)) => Err(CellsError::Foreign),
        Err(TpmError::Refused(RC_NV_SPACE)) => Err(CellsError::Full),
        Err(_) => Err(CellsError::Failed),
    }
}

fn write(
    chip: &mut impl Chip,
    index: u32,
    auth: &[u8; CELL_LEN],
    offset: usize,
    data: &[u8],
) -> Result<(), CellsError> {
    let offset = u16::try_from(offset).map_err(|_| CellsError::Failed)?;
    let mut command = Command::new(NV_WRITE, &[index, index], Some(auth));
    command.sized(data).u16(offset);
    done(chip, command)
}

fn offset(cell: u8) -> Result<usize, CellsError> {
    let cell = usize::from(cell);
    let place = cell.checked_mul(CELL_LEN).filter(|_| cell < CELLS);
    place.ok_or(CellsError::Failed)
}

/// Займає індекс завдовжки `size` із паролем `auth`.
fn define(
    chip: &mut impl Chip,
    index: u32,
    auth: &[u8; CELL_LEN],
    size: usize,
) -> Result<(), CellsError> {
    let mut public = Command(Vec::new());
    public.u32(index).u16(SHA256).u32(ATTRIBUTES).sized(MARK);
    public.u16(u16::try_from(size).map_err(|_| CellsError::Failed)?);
    let mut command = Command::new(NV_DEFINE_SPACE, &[OWNER], Some(&[]));
    command.sized(auth).sized(&public.0);
    done(chip, command)
}

/// Звільняє індекс, про який [`look`] сказав, що він наш.
fn undefine(chip: &mut impl Chip, index: u32) -> Result<(), CellsError> {
    let command = Command::new(NV_UNDEFINE_SPACE, &[OWNER, index], Some(&[]));
    done(chip, command)
}

fn create(
    chip: &mut impl Chip,
    key: CellsKey<'_>,
    noise: &[u8; CELLS_LEN],
) -> Result<(), CellsError> {
    let index = handle(key.place);
    if look(chip, index, CELLS_LEN)? {
        // Збій живлення посеред створення: індекс є, а шуму в ньому ще немає. Чий він, каже пароль.
        return fill(chip, index, key.auth, noise).map_err(|_| CellsError::Foreign);
    }
    define(chip, index, key.auth, CELLS_LEN)?;
    fill(chip, index, key.auth, noise)
}

fn fill(
    chip: &mut impl Chip,
    index: u32,
    auth: &[u8; CELL_LEN],
    noise: &[u8; CELLS_LEN],
) -> Result<(), CellsError> {
    let mut at = 0_usize;
    for chunk in noise.chunks(CHUNK) {
        write(chip, index, auth, at, chunk)?;
        at = at.saturating_add(chunk.len());
    }
    Ok(())
}

fn read(
    chip: &mut impl Chip,
    key: CellsKey<'_>,
    cell: u8,
    out: &mut [u8; CELL_LEN],
) -> Result<(), CellsError> {
    let index = handle(key.place);
    let at = u16::try_from(offset(cell)?).map_err(|_| CellsError::Failed)?;
    let mut command = Command::new(NV_READ, &[index, index], Some(key.auth));
    command
        .u16(u16::try_from(CELL_LEN).map_err(|_| CellsError::Failed)?)
        .u16(at);
    let answer = chip.run(&command.finish())?;
    match nv_data(&answer, out) {
        Ok(()) => Ok(()),
        Err(TpmError::Refused(RC_HANDLE | RC_NV_UNINITIALIZED)) => Err(CellsError::Gone),
        Err(_) => {
            // Чужий індекс може відмовити в паролі, і тоді «спробуйте ще» — неправда.
            look(chip, index, CELLS_LEN)?;
            Err(CellsError::Failed)
        }
    }
}

fn replace(
    chip: &mut impl Chip,
    key: CellsKey<'_>,
    cell: u8,
    value: &[u8; CELL_LEN],
) -> Result<(), CellsError> {
    let index = handle(key.place);
    // Перед записом, а не після відмови: у чужий індекс без пароля він міг би й вдатись.
    if !look(chip, index, CELLS_LEN)? {
        return Err(CellsError::Gone);
    }
    write(chip, index, key.auth, offset(cell)?, value)
}

fn destroy(chip: &mut impl Chip, place: &[u8; 32]) -> Result<(), CellsError> {
    let index = handle(place);
    if look(chip, index, CELLS_LEN)? {
        undefine(chip, index)?;
    }
    Ok(())
}

impl HardwareCells for TpmCells {
    fn create(&self, key: CellsKey<'_>, noise: &[u8; CELLS_LEN]) -> Result<(), CellsError> {
        create(&mut open(&self.0)?, key, noise)
    }

    fn read(
        &self,
        key: CellsKey<'_>,
        cell: u8,
        out: &mut [u8; CELL_LEN],
    ) -> Result<(), CellsError> {
        read(&mut open(&self.0)?, key, cell, out)
    }

    fn write(&self, key: CellsKey<'_>, cell: u8, value: &[u8; CELL_LEN]) -> Result<(), CellsError> {
        replace(&mut open(&self.0)?, key, cell, value)
    }

    fn destroy(&self, place: &[u8; 32]) -> Result<(), CellsError> {
        match open(&self.0) {
            // Немає пристрою — немає й комірок; немає прав — вони можуть бути цілі.
            Err(CellsError::Unavailable) if is_absent(&self.0) => Ok(()),
            chip => destroy(&mut chip?, place),
        }
    }
}

fn is_absent(device: &Path) -> bool {
    std::fs::symlink_metadata(device).is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests;
