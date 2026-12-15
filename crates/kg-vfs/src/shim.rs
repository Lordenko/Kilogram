//! Методи `sqlite3_vfs` і `sqlite3_io_methods`.
//!
//! SQLite обіцяє (sqlite.org/c3ref/io_methods.html, /c3ref/vfs.html): `xOpen` отримує пам'ять на
//! `szOsFile` байтів; решту методів файла вона кличе лише після вдалого `xOpen` і до `xClose`;
//! одне з'єднання не кличе їх із двох потоків одразу; буфери мають названу довжину. На цьому й
//! тримаються `SAFETY` нижче. Паніка через `extern "C"` не розмотується, а обриває процес.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::slice;
use std::sync::{Arc, OnceLock};

use rusqlite::ffi;

use crate::{Backend, Fault, File, resolve};

pub(crate) const NAME: &CStr = c"kilogram";

/// Сектор — корисні байти блока контейнера.
const SECTOR: c_int = 4096;

/// Те, що SQLite тримає як `sqlite3_file`.
#[repr(C)]
struct Handle {
    base: ffi::sqlite3_file,
    /// `Box<Open>` між вдалим `xOpen` і `xClose`.
    open: *mut Open,
}

struct Open {
    backend: Arc<dyn Backend>,
    file: File,
}

static METHODS: ffi::sqlite3_io_methods = ffi::sqlite3_io_methods {
    // Версія 1: без спільної пам'яті й mmap.
    iVersion: 1,
    xClose: Some(close),
    xRead: Some(read),
    xWrite: Some(write),
    xTruncate: Some(truncate),
    xSync: Some(sync),
    xFileSize: Some(file_size),
    xLock: Some(lock),
    xUnlock: Some(lock),
    xCheckReservedLock: Some(check_reserved_lock),
    xFileControl: Some(file_control),
    xSectorSize: Some(sector_size),
    xDeviceCharacteristics: Some(device_characteristics),
    xShmMap: None,
    xShmLock: None,
    xShmBarrier: None,
    xShmUnmap: None,
    xFetch: None,
    xUnfetch: None,
};

/// Реєструє VFS раз на процес, не типовою. Структура живе вічно: SQLite і з'єднання тримають
/// на неї вказівники.
pub(crate) fn register() -> bool {
    static DONE: OnceLock<bool> = OnceLock::new();
    *DONE.get_or_init(|| {
        // SAFETY: нульове ім'я — запит типової VFS; вона статична й живе весь процес.
        let host = unsafe { ffi::sqlite3_vfs_find(std::ptr::null()) };
        if host.is_null() {
            return false;
        }
        let Ok(size) = c_int::try_from(size_of::<Handle>()) else {
            return false;
        };
        let vfs = Box::leak(Box::new(ffi::sqlite3_vfs {
            iVersion: 1,
            szOsFile: size,
            mxPathname: 64,
            pNext: std::ptr::null_mut(),
            zName: NAME.as_ptr(),
            pAppData: host.cast(),
            xOpen: Some(open),
            xDelete: Some(delete),
            xAccess: Some(access),
            xFullPathname: Some(full_pathname),
            // Розширень у збірці немає (`SQLITE_OMIT_LOAD_EXTENSION`).
            xDlOpen: None,
            xDlError: None,
            xDlSym: None,
            xDlClose: None,
            xRandomness: Some(randomness),
            xSleep: Some(sleep),
            xCurrentTime: Some(current_time),
            xGetLastError: Some(get_last_error),
            xCurrentTimeInt64: None,
            xSetSystemCall: None,
            xGetSystemCall: None,
            xNextSystemCall: None,
        }));
        // SAFETY: структура заповнена, живе вічно й далі змінюється лише самою SQLite.
        unsafe { ffi::sqlite3_vfs_register(vfs, 0) == ffi::SQLITE_OK }
    })
}

/// Файл і том за вказівником SQLite.
///
/// # Safety
/// `file` — після вдалого [`open`] і до [`close`]; посилання не довше за виклик методу.
unsafe fn opened<'a>(file: *mut ffi::sqlite3_file) -> Option<&'a Open> {
    // SAFETY: SQLite виділила під файл szOsFile байтів, і `open` записав там Handle.
    let handle = unsafe { file.cast::<Handle>().as_ref() }?;
    // SAFETY: або null, або Box, який звільняє лише `close`.
    unsafe { handle.open.as_ref() }
}

/// Байти імені; `None` — безіменний тимчасовий файл.
///
/// # Safety
/// `name` — null або рядок C, живий протягом виклику.
unsafe fn bytes<'a>(name: *const c_char) -> Option<&'a [u8]> {
    if name.is_null() {
        return None;
    }
    // SAFETY: не null; решту обіцяє викликач.
    Some(unsafe { CStr::from_ptr(name) }.to_bytes())
}

unsafe extern "C" fn open(
    _vfs: *mut ffi::sqlite3_vfs,
    name: ffi::sqlite3_filename,
    file: *mut ffi::sqlite3_file,
    flags: c_int,
    out_flags: *mut c_int,
) -> c_int {
    let handle = file.cast::<Handle>();
    let empty = Handle {
        base: ffi::sqlite3_file {
            // Без методів SQLite не кличе xClose: так позначено невдалий xOpen.
            pMethods: std::ptr::null(),
        },
        open: std::ptr::null_mut(),
    };
    // SAFETY: SQLite дала szOsFile = size_of::<Handle>() байтів, вирівняних на 8.
    unsafe { handle.write(empty) };
    // SAFETY: ім'я — null або рядок, живий, поки відкритий файл.
    let Some((backend, kind)) = (unsafe { bytes(name) }).and_then(resolve) else {
        return ffi::SQLITE_CANTOPEN;
    };
    // Тип із прапорців мусить збігтися з іменем: журнал відкату чи тимчасовий файл з іменем
    // бази сюди не пройде.
    let expected = match kind {
        File::Database => ffi::SQLITE_OPEN_MAIN_DB,
        File::Wal => ffi::SQLITE_OPEN_WAL,
    };
    if flags & expected == 0 {
        return ffi::SQLITE_CANTOPEN;
    }
    let full = Handle {
        base: ffi::sqlite3_file {
            pMethods: &raw const METHODS,
        },
        open: Box::into_raw(Box::new(Open {
            backend,
            file: kind,
        })),
    };
    // SAFETY: те саме місце; Drop у Handle немає.
    unsafe { handle.write(full) };
    if !out_flags.is_null() {
        // SAFETY: не null — місце для одного int.
        unsafe { out_flags.write(flags) };
    }
    ffi::SQLITE_OK
}

unsafe extern "C" fn close(file: *mut ffi::sqlite3_file) -> c_int {
    let empty = Handle {
        base: ffi::sqlite3_file {
            pMethods: std::ptr::null(),
        },
        open: std::ptr::null_mut(),
    };
    // SAFETY: Handle, записаний в `open`; після заміни другий виклик побачив би null.
    let old = unsafe { file.cast::<Handle>().replace(empty) };
    if !old.open.is_null() {
        // SAFETY: вказівник — з Box::into_raw в `open`, і забирають його лише тут.
        drop(unsafe { Box::from_raw(old.open) });
    }
    ffi::SQLITE_OK
}

unsafe extern "C" fn read(
    file: *mut ffi::sqlite3_file,
    out: *mut c_void,
    len: c_int,
    offset: ffi::sqlite3_int64,
) -> c_int {
    let (Ok(len), Ok(offset)) = (usize::try_from(len), u64::try_from(offset)) else {
        return ffi::SQLITE_IOERR_READ;
    };
    if len == 0 {
        return ffi::SQLITE_OK;
    }
    // SAFETY: SQLite кличе методи лише відкритого файла.
    let Some(open) = (unsafe { opened(file) }) else {
        return ffi::SQLITE_IOERR_READ;
    };
    let out = out.cast::<u8>();
    // SAFETY: буфер SQLite на len байтів. Він може бути неініціалізований, тож спершу нулі, і
    // лише тоді — посилання; заразом непрочитане лишається нулями, як вимагає xRead.
    unsafe { out.write_bytes(0, len) };
    // SAFETY: len ініціалізованих байтів, на час виклику лише наші.
    let out = unsafe { slice::from_raw_parts_mut(out, len) };
    match open.backend.read(open.file, offset, out) {
        Ok(n) if n >= len => ffi::SQLITE_OK,
        Ok(_) => ffi::SQLITE_IOERR_SHORT_READ,
        Err(_) => ffi::SQLITE_IOERR_READ,
    }
}

unsafe extern "C" fn write(
    file: *mut ffi::sqlite3_file,
    data: *const c_void,
    len: c_int,
    offset: ffi::sqlite3_int64,
) -> c_int {
    let (Ok(len), Ok(offset)) = (usize::try_from(len), u64::try_from(offset)) else {
        return ffi::SQLITE_IOERR_WRITE;
    };
    if len == 0 {
        return ffi::SQLITE_OK;
    }
    // SAFETY: SQLite кличе методи лише відкритого файла.
    let Some(open) = (unsafe { opened(file) }) else {
        return ffi::SQLITE_IOERR_WRITE;
    };
    // SAFETY: SQLite дає len записаних байтів, незмінних протягом виклику.
    let data = unsafe { slice::from_raw_parts(data.cast::<u8>(), len) };
    code(
        open.backend.write(open.file, offset, data),
        ffi::SQLITE_IOERR_WRITE,
    )
}

unsafe extern "C" fn truncate(file: *mut ffi::sqlite3_file, len: ffi::sqlite3_int64) -> c_int {
    // SAFETY: SQLite кличе методи лише відкритого файла.
    let open = unsafe { opened(file) };
    let (Some(open), Ok(len)) = (open, u64::try_from(len)) else {
        return ffi::SQLITE_IOERR_TRUNCATE;
    };
    code(
        open.backend.truncate(open.file, len),
        ffi::SQLITE_IOERR_TRUNCATE,
    )
}

unsafe extern "C" fn sync(file: *mut ffi::sqlite3_file, _flags: c_int) -> c_int {
    // SAFETY: SQLite кличе методи лише відкритого файла.
    let Some(open) = (unsafe { opened(file) }) else {
        return ffi::SQLITE_IOERR_FSYNC;
    };
    code(open.backend.sync(open.file), ffi::SQLITE_IOERR_FSYNC)
}

unsafe extern "C" fn file_size(
    file: *mut ffi::sqlite3_file,
    out: *mut ffi::sqlite3_int64,
) -> c_int {
    // SAFETY: SQLite кличе методи лише відкритого файла.
    let len = unsafe { opened(file) }.and_then(|o| o.backend.len(o.file).ok());
    let Some(len) = len.and_then(|len| i64::try_from(len).ok()) else {
        return ffi::SQLITE_IOERR_FSTAT;
    };
    // SAFETY: місце SQLite для одного i64.
    unsafe { out.write(len) };
    ffi::SQLITE_OK
}

/// Замки не потрібні: процес один (`.lock`), а друге з'єднання з тим самим томом не дає
/// викликач — `kg-store`, `Session::open_database`.
unsafe extern "C" fn lock(_file: *mut ffi::sqlite3_file, _level: c_int) -> c_int {
    ffi::SQLITE_OK
}

unsafe extern "C" fn check_reserved_lock(_file: *mut ffi::sqlite3_file, out: *mut c_int) -> c_int {
    // SAFETY: місце SQLite для одного int.
    unsafe { out.write(0) };
    ffi::SQLITE_OK
}

unsafe extern "C" fn file_control(
    _file: *mut ffi::sqlite3_file,
    _op: c_int,
    _arg: *mut c_void,
) -> c_int {
    ffi::SQLITE_NOTFOUND
}

unsafe extern "C" fn sector_size(_file: *mut ffi::sqlite3_file) -> c_int {
    SECTOR
}

unsafe extern "C" fn device_characteristics(_file: *mut ffi::sqlite3_file) -> c_int {
    0
}

unsafe extern "C" fn delete(
    _vfs: *mut ffi::sqlite3_vfs,
    name: *const c_char,
    _sync_dir: c_int,
) -> c_int {
    // SAFETY: рядок SQLite, живий протягом виклику.
    match unsafe { bytes(name) }.and_then(resolve) {
        Some((backend, File::Wal)) => {
            code(backend.truncate(File::Wal, 0), ffi::SQLITE_IOERR_DELETE)
        }
        // Базу SQLite не видаляє ніколи.
        Some((_, File::Database)) => ffi::SQLITE_IOERR_DELETE,
        None => ffi::SQLITE_IOERR_DELETE_NOENT,
    }
}

unsafe extern "C" fn access(
    _vfs: *mut ffi::sqlite3_vfs,
    name: *const c_char,
    _flags: c_int,
    out: *mut c_int,
) -> c_int {
    // SAFETY: рядок SQLite, живий протягом виклику.
    let exists = match unsafe { bytes(name) }.and_then(resolve) {
        Some((backend, File::Wal)) => match backend.len(File::Wal) {
            Ok(len) => len > 0,
            Err(_) => return ffi::SQLITE_IOERR_ACCESS,
        },
        Some((_, File::Database)) => true,
        None => false,
    };
    // SAFETY: місце SQLite для одного int.
    unsafe { out.write(c_int::from(exists)) };
    ffi::SQLITE_OK
}

unsafe extern "C" fn full_pathname(
    _vfs: *mut ffi::sqlite3_vfs,
    name: *const c_char,
    len: c_int,
    out: *mut c_char,
) -> c_int {
    // SAFETY: рядок SQLite, живий протягом виклику.
    let (Some(name), Ok(len)) = (unsafe { bytes(name) }, usize::try_from(len)) else {
        return ffi::SQLITE_CANTOPEN;
    };
    if name.len() >= len {
        return ffi::SQLITE_CANTOPEN;
    }
    // SAFETY: out — len байтів SQLite, окремих від імені, а ім'я коротше за len.
    unsafe {
        out.cast::<u8>()
            .copy_from_nonoverlapping(name.as_ptr(), name.len())
    };
    let end = out.wrapping_add(name.len());
    // SAFETY: name.len() < len, тож кінець — у межах out.
    unsafe { end.write(0) };
    ffi::SQLITE_OK
}

/// Типова VFS: сон, час і насіння генератора SQLite — її. Лише сирий вказівник: SQLite міняє в
/// структурах `pNext`, тож посилання на них обіцяло б зайве.
///
/// # Safety
/// `vfs` — структура з [`register`]: вона живе вічно, а `pAppData` після реєстрації не
/// змінюється і вказує на статичну VFS, знайдену `sqlite3_vfs_find`.
unsafe fn host(vfs: *mut ffi::sqlite3_vfs) -> *mut ffi::sqlite3_vfs {
    // SAFETY: за умовою функції.
    unsafe { (*vfs).pAppData }.cast()
}

unsafe extern "C" fn randomness(vfs: *mut ffi::sqlite3_vfs, len: c_int, out: *mut c_char) -> c_int {
    // SAFETY: SQLite передає нашу структуру.
    let host = unsafe { host(vfs) };
    // SAFETY: статична VFS; методи в ній незмінні.
    let method = unsafe { (*host).xRandomness };
    // SAFETY: її метод, її структура, а буфер — як дала SQLite.
    method.map_or(0, |f| unsafe { f(host, len, out) })
}

unsafe extern "C" fn sleep(vfs: *mut ffi::sqlite3_vfs, microseconds: c_int) -> c_int {
    // SAFETY: SQLite передає нашу структуру.
    let host = unsafe { host(vfs) };
    // SAFETY: статична VFS; методи в ній незмінні.
    let method = unsafe { (*host).xSleep };
    // SAFETY: її метод, її структура.
    method.map_or(0, |f| unsafe { f(host, microseconds) })
}

unsafe extern "C" fn current_time(vfs: *mut ffi::sqlite3_vfs, out: *mut f64) -> c_int {
    // SAFETY: SQLite передає нашу структуру.
    let host = unsafe { host(vfs) };
    // SAFETY: статична VFS; методи в ній незмінні.
    let method = unsafe { (*host).xCurrentTime };
    // SAFETY: її метод, її структура, а місце для f64 дала SQLite.
    method.map_or(ffi::SQLITE_ERROR, |f| unsafe { f(host, out) })
}

unsafe extern "C" fn get_last_error(
    _vfs: *mut ffi::sqlite3_vfs,
    _len: c_int,
    _out: *mut c_char,
) -> c_int {
    0
}

const fn code(result: Result<(), Fault>, io: c_int) -> c_int {
    match result {
        Ok(()) => ffi::SQLITE_OK,
        Err(Fault::Full) => ffi::SQLITE_FULL,
        Err(Fault::Io) => io,
    }
}
