//! Пристрій під контейнером: файл на Linux (PR 6c) чи пам'ять зі збоями в тестах.

/// Операція, на якій пристрій відмовив.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceOp {
    /// Довжина.
    Size,
    /// Читання.
    Read,
    /// Запис.
    Write,
    /// Бар'єр довговічності.
    Sync,
    /// Обрізання.
    SetLen,
}

/// Відмова пристрою: операція й код ОС, без зсуву — він назвав би блок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceError {
    /// Операція.
    pub op: DeviceOp,
    /// `errno`; 0 — файл коротший, ніж чекали.
    pub code: i32,
}

/// Байтовий пристрій. Про збій живлення рушій припускає лише одне: запис, не завершений
/// [`sync`](Self::sync), міг дійти, не дійти чи обірватись посередині, але байтів поза собою
/// не псує (`AUDIT.md` D37).
pub trait Device {
    /// Довжина в байтах.
    ///
    /// # Errors
    /// [`DeviceError`], як і решта методів.
    fn size(&self) -> Result<u64, DeviceError>;
    /// Читає рівно `out.len()` байтів.
    ///
    /// # Errors
    /// Зокрема код 0, якщо файл коротший.
    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), DeviceError>;
    /// Пише все; за кінцем — дописує.
    ///
    /// # Errors
    /// Частина байтів могла дійти.
    fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<(), DeviceError>;
    /// Після повернення всі попередні записи й довжина переживуть збій живлення.
    ///
    /// # Errors
    /// Доля попередніх записів невідома, і повтор цього не виправить: Linux після невдалого
    /// `fsync` викидає сторінки з кешу, і наступний неправдиво вдається.
    fn sync(&mut self) -> Result<(), DeviceError>;
    /// Обрізає до `len`: прибрати хвіст невдалого росту.
    ///
    /// # Errors
    /// Довжина могла не змінитись.
    fn set_len(&mut self, len: u64) -> Result<(), DeviceError>;
}
