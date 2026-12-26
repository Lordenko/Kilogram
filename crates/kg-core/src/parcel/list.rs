//! Перелік перетягнутих файлів. Окремо від каналу: цей самий файл бере ціль фазингу `dropped_files`.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use kg_ipc::{FileTrouble, PICKS_MAX};

/// Шляхи з `text/uri-list` (RFC 2483). Щось із переліченого — не файл цього комп'ютера: не беремо
/// нічого, бо половина перетягнутого — не те, що людина тягла.
pub(crate) fn files(list: &[u8]) -> Result<Vec<PathBuf>, FileTrouble> {
    let mut paths = Vec::new();
    for line in list.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        // Дехто кінчає перелік нулем.
        let line = line.strip_suffix(b"\0").unwrap_or(line);
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        if paths.len() == PICKS_MAX {
            return Err(FileTrouble::TooMany);
        }
        paths.push(path(line).ok_or(FileTrouble::Unreadable)?);
    }
    if paths.is_empty() {
        return Err(FileTrouble::Unreadable);
    }
    Ok(paths)
}

/// `file:///шлях` чи `file://localhost/шлях`; інший комп'ютер і решта адрес — `None`.
fn path(uri: &[u8]) -> Option<PathBuf> {
    let (scheme, rest) = uri.split_at_checked(7)?;
    if !scheme.eq_ignore_ascii_case(b"file://") {
        return None;
    }
    let slash = rest.iter().position(|b| *b == b'/')?;
    let (host, path) = rest.split_at_checked(slash)?;
    if !host.is_empty() && !host.eq_ignore_ascii_case(b"localhost") {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut left = path.iter();
    while let Some(byte) = left.next() {
        bytes.push(match byte {
            b'%' => {
                let digit = |b: &u8| char::from(*b).to_digit(16);
                let (high, low) = (digit(left.next()?)?, digit(left.next()?)?);
                u8::try_from(high << 4 | low).ok()?
            }
            byte => *byte,
        });
    }
    // Нуль обрізав би шлях уже в ОС: відкрили б не той файл.
    (!bytes.contains(&0)).then(|| PathBuf::from(OsString::from_vec(bytes)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn list(text: &str) -> Result<Vec<String>, FileTrouble> {
        let paths = files(text.as_bytes())?;
        Ok(paths
            .into_iter()
            .map(|path| path.into_os_string().into_string().unwrap())
            .collect())
    }

    #[test]
    fn a_list_becomes_paths() {
        let text = "# коментар\r\nfile:///home/a%20b.txt\r\nFILE://localhost/%D0%BA.png\r\n";
        assert_eq!(list(text).unwrap(), ["/home/a b.txt", "/к.png"]);
        assert_eq!(list("file:///a").unwrap(), ["/a"]);
        assert_eq!(list("file:///a\0").unwrap(), ["/a"]);
    }

    #[test]
    fn only_whole_lists_of_our_own_files_are_taken() {
        for bad in [
            "",
            "# лише коментар",
            "https://example.org/a.png",
            "file:///a\r\nhttps://example.org/b",
            "file://other/a",
            "file://",
            "file:///a%0",
            "file:///a%zz",
            "file:///a%00b",
        ] {
            assert_eq!(list(bad), Err(FileTrouble::Unreadable), "{bad}");
        }
        let many = "file:///a\r\n".repeat(PICKS_MAX + 1);
        assert_eq!(list(&many), Err(FileTrouble::TooMany));
    }
}
