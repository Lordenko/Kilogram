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
    /// Перевірити не вдалося: бінарник уже видалено з диска чи процес у просторі імен
    /// користувачів (distrobox, toolbox, rootless podman), де файли користувача хоста видно
    /// як root (`AUDIT.md` P6).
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
    match fs::read_to_string("/proc/self/uid_map") {
        Ok(map) if is_identity_map(&map) => {}
        _ => return InstallStatus::Unknown,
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

/// Статус програми разом з усім, що лежить у її каталозі: код UI — це ще й бібліотеки та дані
/// бандла Flutter (`AUDIT.md` D30).
pub fn bundle_install_status(program: &Path) -> InstallStatus {
    let status = path_install_status(program);
    match program.parent() {
        Some(dir) if status == InstallStatus::Protected => contents_status(dir),
        _ => status,
    }
}

/// Предків каталогу вже перевірено.
fn contents_status(dir: &Path) -> InstallStatus {
    let Ok(entries) = fs::read_dir(dir) else {
        return InstallStatus::Unknown;
    };
    for entry in entries {
        let Some((entry, meta)) = entry.ok().and_then(|e| {
            let meta = fs::symlink_metadata(e.path()).ok()?;
            Some((e, meta))
        }) else {
            return InstallStatus::Unknown;
        };
        if meta.file_type().is_symlink() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return InstallStatus::NotProtected;
        }
        if meta.is_dir() {
            let status = contents_status(&entry.path());
            if status != InstallStatus::Protected {
                return status;
            }
        }
    }
    InstallStatus::Protected
}

/// Початковий простір імен: один рядок «0 0 4294967295» — uid усередині й ззовні збігаються.
fn is_identity_map(map: &str) -> bool {
    let mut lines = map.lines();
    let first = lines
        .next()
        .map(|l| l.split_whitespace().collect::<Vec<_>>());
    first.as_deref() == Some(&["0", "0", "4294967295"][..]) && lines.next().is_none()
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
    fn bundle_covers_what_lies_next_to_the_program() {
        // Каталог root із самих файлів root — і на Arch, і в образі CI.
        let system = Path::new("/etc/ld.so.conf.d");
        assert_eq!(contents_status(system), InstallStatus::Protected);
        assert_eq!(
            contents_status(Path::new(env!("CARGO_MANIFEST_DIR"))),
            InstallStatus::NotProtected
        );
        let me = std::env::current_exe().unwrap();
        assert_eq!(bundle_install_status(&me), InstallStatus::NotProtected);
    }

    #[test]
    fn only_the_initial_user_namespace_counts() {
        assert!(is_identity_map("         0          0 4294967295\n"));
        // rootless-контейнер: root усередині — це користувач 1000 ззовні.
        assert!(!is_identity_map(
            "         0       1000          1\n         1     100000      65536\n"
        ));
        assert!(!is_identity_map(""));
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
