//! Чи захищені бінарники від підміни користувачем без прав адміністратора (інваріант 12).
//!
//! Рішення власника 10/12/2026: це статус-попередження в налаштуваннях, а не відмова
//! стартувати. Перевірка в тій самій теці бар'єром не є: хто може писати в теку, підмінить
//! і саму перевірку.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Результат перевірки встановлення.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InstallStatus {
    /// Файл і всі каталоги до кореня належать root і не відкриті на запис групі чи іншим.
    Protected,
    /// Хоч один компонент шляху належить не root чи відкритий на запис іншим: бінарник
    /// може підмінити звичайний користувач (збірка розробника, `~/.local/bin`, `/tmp`).
    NotProtected,
    /// Перевірити не вдалося (наприклад, бінарник уже видалено з диска).
    Unknown,
}

/// Статус бінарника поточного процесу. Шлях — з `/proc/self/exe`: ядро вже розгорнуло
/// всі symlink, тож перевіряється те, що справді запущено.
pub fn install_status() -> InstallStatus {
    match std::env::current_exe() {
        Ok(exe) => path_install_status(&exe),
        Err(_) => InstallStatus::Unknown,
    }
}

/// Статус довільного абсолютного шляху: так ядро перевіряє ще й бінарник UI, який запускає.
///
/// Каталог із «липким» бітом (`/tmp`) — теж `NotProtected`: у ньому можна створити свій
/// файл поруч, а вибір файла за ім'ям — це вже довіра до каталогу.
pub fn path_install_status(path: &Path) -> InstallStatus {
    if !path.is_absolute() {
        return InstallStatus::Unknown;
    }
    for component in path.ancestors() {
        // symlink_metadata: посилання в шляху — це ще одне місце, яке можна переписати.
        let Ok(meta) = fs::symlink_metadata(component) else {
            return InstallStatus::Unknown;
        };
        if meta.file_type().is_symlink() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return InstallStatus::NotProtected;
        }
    }
    InstallStatus::Protected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_binary_is_protected() {
        // /usr/bin/env є на Arch і в образі CI (ubuntu-24.04): root:root 0755 до кореня.
        assert_eq!(
            path_install_status(Path::new("/usr/bin/env")),
            InstallStatus::Protected
        );
    }

    #[test]
    fn user_files_are_not_protected() {
        // Тест-бінарник лежить у target/ користувача.
        assert_eq!(install_status(), InstallStatus::NotProtected);
        assert_eq!(
            path_install_status(&std::env::temp_dir()),
            InstallStatus::NotProtected
        );
    }

    #[test]
    fn relative_or_missing_path_is_unknown() {
        assert_eq!(
            path_install_status(Path::new("usr/bin/env")),
            InstallStatus::Unknown
        );
        assert_eq!(
            path_install_status(Path::new("/nonexistent/kilogram")),
            InstallStatus::Unknown
        );
    }
}
