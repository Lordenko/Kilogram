//! Простори імен в основній базі (`ARCHITECTURE.md` §5): налаштування, дизайни й дані плагінів.
//!
//! Рядок `ns_kv` — (вид, id, `name_tag`, блоб): ім'я в SQL не потрапляє ніколи, лише тег, а
//! блоб запечатує `kg-crypto` ключем простору з keyring (формат — `kg_crypto::seal_ns_value`).
//! Хто має лише `K_db`, бачить, які простори є, скільки в них рядків і розміри після Padmé, але
//! не імена й не значення (`SECURITY.md`, «Що ще не гарантуємо»). Стирання простору — спершу
//! ключ із keyring (`kg-vault`), потім [`Database::erase_namespace`] (інваріант 5).

use std::fmt;
use std::marker::PhantomData;

use kg_crypto::{
    CryptoError, Entropy, KEY_LEN, KeyKind, KeyringBody, NS_MAX_VALUE_LEN, NS_NAME_TAG_LEN,
    Namespace, NsEntry, ns_plain_len, ns_sealed_len, open_ns_value, seal_ns_value,
};
use rusqlite::{OptionalExtension, params};

use crate::db::Database;
use crate::error::StoreError;

/// Міграція 1: таблиця просторів. `WITHOUT ROWID` — без монотонного rowid, що видав би порядок
/// вставок; `STRICT` — типи колонок перевіряє SQLite; довжина блоба — у межах формату
/// (`kg_crypto::NS_MAX_SEALED_LEN`), щоб зіпсований рядок не змусив читати сотні МБ.
pub(crate) const MIGRATION_1: &str = "\
CREATE TABLE ns_kv (
    kind INTEGER NOT NULL CHECK (kind BETWEEN 1 AND 65535),
    id INTEGER NOT NULL CHECK (id BETWEEN 0 AND 4294967295),
    name_tag BLOB NOT NULL CHECK (length(name_tag) = 32),
    sealed BLOB NOT NULL CHECK (length(sealed) BETWEEN 105 AND 67625),
    PRIMARY KEY (kind, id, name_tag)
) STRICT, WITHOUT ROWID;";

pub(crate) const ERASE: &str = "DELETE FROM ns_kv WHERE kind = ?1 AND id = ?2";

/// Простір у відкритій базі з його ключем. Позичає базу й ключ: не переживе ні
/// [`Database::close_for_lock`], ні стирання keyring.
pub struct NsStore<'a> {
    db: &'a Database,
    ns: Namespace,
    key: &'a [u8; KEY_LEN],
}

// Ні ключа, ні id простору.
impl fmt::Debug for NsStore<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NsStore(..)")
    }
}

/// Розшифроване ім'я й значення. Буфер стирається в `Drop`; ні `Clone`, ні `Debug`. Позичає
/// базу: поки значення живе, [`Database::close_for_lock`] не скомпілюється — відкритий текст не
/// переживе блокування в кеші ядра.
pub struct NsValue<'a> {
    buf: Vec<u8>,
    entry: NsEntry,
    db: PhantomData<&'a Database>,
}

impl NsValue<'_> {
    /// Ім'я.
    #[must_use]
    pub fn name(&self) -> &[u8] {
        self.buf.get(self.entry.name.clone()).unwrap_or_default()
    }

    /// Значення.
    #[must_use]
    pub fn value(&self) -> &[u8] {
        self.buf.get(self.entry.value.clone()).unwrap_or_default()
    }
}

impl Drop for NsValue<'_> {
    fn drop(&mut self) {
        kg_secmem::wipe(&mut self.buf);
    }
}

/// Скільки займає простір: для квоти плагіна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NsUsage {
    /// Рядків.
    pub rows: u64,
    /// Байтів блобів, після Padmé.
    pub bytes: u64,
}

impl Database {
    /// Простір `ns` із його ключем з keyring: ключ береться тут за (вид, id) простору, тож чужий
    /// ключ — бази, акаунта чи іншого простору — сюди не потрапить, і видалення ключа простору
    /// справді стирає його дані.
    ///
    /// # Errors
    /// [`StoreError::NoNamespaceKey`] — у keyring немає ключа цього простору.
    pub fn namespace<'a>(
        &'a self,
        ns: Namespace,
        keys: &'a KeyringBody<'_>,
    ) -> Result<NsStore<'a>, StoreError> {
        // `Namespace::MEDIA_KEYS` — не простір `ns_kv`: рядки під `K_media` тут не з'являються.
        let key = Namespace::new(ns.kind(), ns.id())
            .and_then(|ns| keys.get(ns.kind(), ns.id()))
            .ok_or(StoreError::NoNamespaceKey)?;
        Ok(NsStore { db: self, ns, key })
    }

    /// Стирає всі рядки простору й зливає WAL, щоб старі сторінки не лишились у `-wal`. Ключ —
    /// не потрібен: кличуть після того, як ключ простору прибрано з keyring, і для сиріт.
    /// Повертає, скільки рядків стерто.
    ///
    /// # Errors
    /// Помилка SQLite; [`StoreError::Unexpected`] — контрольна точка не дійшла до кінця.
    pub fn erase_namespace(&self, ns: Namespace) -> Result<u64, StoreError> {
        let erased = self
            .conn
            .execute(ERASE, params![ns.kind().code(), ns.id()])?;
        self.truncate_wal()?;
        u64::try_from(erased).map_err(|_| StoreError::Other)
    }

    /// Id просторів виду `kind`, що мають рядки: зіставлення з keyring знаходить сиріт —
    /// простори, ключ яких уже стерто, а рядки лишились (збій між двома кроками стирання).
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn namespace_ids(&self, kind: KeyKind) -> Result<Vec<u32>, StoreError> {
        let mut s = self
            .conn
            .prepare("SELECT DISTINCT id FROM ns_kv WHERE kind = ?1 ORDER BY id")?;
        let rows = s.query_map(params![kind.code()], |r| r.get::<_, u32>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// Ім'я шматка: саме ім'я, `/` і номер.
fn piece_name(name: &[u8], at: u16) -> Vec<u8> {
    [name, b"/", &at.to_be_bytes()].concat()
}

impl<'a> NsStore<'a> {
    /// Значення імені `name`; `None` — немає.
    ///
    /// # Errors
    /// [`StoreError::Crypto`] — ім'я задовге, або блоб не відкрився цим ключем у цьому просторі
    /// (інший ключ, підміна рядка); помилка SQLite.
    pub fn get(&self, name: &[u8]) -> Result<Option<NsValue<'a>>, StoreError> {
        let tag = self.tag(name)?;
        let sealed: Option<Vec<u8>> = self
            .db
            .conn
            .prepare("SELECT sealed FROM ns_kv WHERE kind = ?1 AND id = ?2 AND name_tag = ?3")?
            .query_row(
                params![self.ns.kind().code(), self.ns.id(), tag.as_slice()],
                |r| r.get(0),
            )
            .optional()?;
        sealed.map(|s: Vec<u8>| self.open(&tag, &s)).transpose()
    }

    /// Кладе значення; те саме ім'я замінює.
    ///
    /// # Errors
    /// [`StoreError::Crypto`] — ім'я чи значення задовгі, ОС не дала випадкових байтів; помилка
    /// SQLite.
    pub fn put(&self, name: &[u8], value: &[u8], rng: &mut dyn Entropy) -> Result<(), StoreError> {
        let mut tag = [0u8; NS_NAME_TAG_LEN];
        let mut sealed = vec![0u8; ns_sealed_len(name.len(), value.len())?];
        seal_ns_value(self.key, self.ns, name, value, rng, &mut tag, &mut sealed)?;
        self.db
            .conn
            .prepare(
                "INSERT INTO ns_kv (kind, id, name_tag, sealed) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (kind, id, name_tag) DO UPDATE SET sealed = excluded.sealed",
            )?
            .execute(params![
                self.ns.kind().code(),
                self.ns.id(),
                tag.as_slice(),
                sealed
            ])?;
        Ok(())
    }

    /// Видаляє ім'я; `false` — його не було.
    ///
    /// # Errors
    /// [`StoreError::Crypto`] — ім'я задовге; помилка SQLite.
    pub fn delete(&self, name: &[u8]) -> Result<bool, StoreError> {
        let tag = self.tag(name)?;
        let n = self
            .db
            .conn
            .prepare("DELETE FROM ns_kv WHERE kind = ?1 AND id = ?2 AND name_tag = ?3")?
            .execute(params![self.ns.kind().code(), self.ns.id(), tag.as_slice()])?;
        Ok(n > 0)
    }

    /// Довге значення: шматками по [`NS_MAX_VALUE_LEN`] і одним комітом, тож після збою лишається
    /// або старе, або нове. Порожнє — видалити.
    ///
    /// # Errors
    /// Як [`NsStore::put`]; [`StoreError::Crypto`] — і коли шматків понад `u16`.
    pub fn put_long(
        &self,
        name: &[u8],
        value: &[u8],
        rng: &mut dyn Entropy,
    ) -> Result<(), StoreError> {
        let count = u16::try_from(value.len().div_ceil(NS_MAX_VALUE_LEN))
            .map_err(|_| StoreError::Crypto(CryptoError::TooLarge))?;
        let commit = self.db.conn.unchecked_transaction()?;
        for (at, piece) in (0..count).zip(value.chunks(NS_MAX_VALUE_LEN)) {
            self.put(&piece_name(name, at), piece, rng)?;
        }
        // Скільки їх було, не питаємо: за пошкодженим лічильником довге значення не можна було б
        // ні замінити, ні стерти.
        let mut more = count..=u16::MAX;
        while let Some(at) = more.next()
            && self.delete(&piece_name(name, at))?
        {}
        if count == 0 {
            self.delete(name)?;
        } else {
            self.put(name, &count.to_le_bytes(), rng)?;
        }
        Ok(commit.commit()?)
    }

    /// Значення, яке поклав [`NsStore::put_long`]; порожнє — немає.
    ///
    /// # Errors
    /// Як [`NsStore::get`]; [`StoreError::Crypto`] — і коли бракує шматка.
    pub fn get_long(&self, name: &[u8]) -> Result<Vec<u8>, StoreError> {
        let mut out = Vec::new();
        for at in 0..self.pieces(name)? {
            let piece = self.get(&piece_name(name, at))?;
            let piece = piece.ok_or(StoreError::Crypto(CryptoError::Malformed))?;
            out.extend_from_slice(piece.value());
        }
        Ok(out)
    }

    fn pieces(&self, name: &[u8]) -> Result<u16, StoreError> {
        let Some(count) = self.get(name)? else {
            return Ok(0);
        };
        let count = count.value().try_into().map(u16::from_le_bytes);
        count.map_err(|_| StoreError::Crypto(CryptoError::Malformed))
    }

    /// Усі імена й значення простору за зростанням імені: порядок рядків у базі — за тегом, а
    /// не за іменем.
    ///
    /// # Errors
    /// Як [`NsStore::get`]: будь-який рядок, що не відкрився, — помилка всього переліку.
    pub fn entries(&self) -> Result<Vec<NsValue<'a>>, StoreError> {
        let mut s = self
            .db
            .conn
            .prepare("SELECT name_tag, sealed FROM ns_kv WHERE kind = ?1 AND id = ?2")?;
        let rows = s.query_map(params![self.ns.kind().code(), self.ns.id()], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (tag, sealed) = row?;
            let tag: [u8; NS_NAME_TAG_LEN] = tag
                .try_into()
                .map_err(|_| StoreError::Crypto(CryptoError::Malformed))?;
            out.push(self.open(&tag, &sealed)?);
        }
        out.sort_by(|a, b| a.name().cmp(b.name()));
        Ok(out)
    }

    /// Рядки й байти простору.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn usage(&self) -> Result<NsUsage, StoreError> {
        let (rows, bytes): (i64, i64) = self.db.conn.query_row(
            "SELECT count(*), coalesce(sum(length(sealed)), 0) FROM ns_kv \
             WHERE kind = ?1 AND id = ?2",
            params![self.ns.kind().code(), self.ns.id()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(NsUsage {
            rows: u64::try_from(rows).map_err(|_| StoreError::Other)?,
            bytes: u64::try_from(bytes).map_err(|_| StoreError::Other)?,
        })
    }

    fn tag(&self, name: &[u8]) -> Result<[u8; NS_NAME_TAG_LEN], StoreError> {
        let mut tag = [0u8; NS_NAME_TAG_LEN];
        kg_crypto::ns_name_tag(self.key, self.ns, name, &mut tag)?;
        Ok(tag)
    }

    fn open(&self, tag: &[u8; NS_NAME_TAG_LEN], sealed: &[u8]) -> Result<NsValue<'a>, StoreError> {
        let mut buf = vec![0u8; ns_plain_len(sealed.len())?];
        let entry = open_ns_value(self.key, self.ns, tag, sealed, &mut buf)?;
        Ok(NsValue {
            buf,
            entry,
            db: PhantomData,
        })
    }
}

impl From<CryptoError> for StoreError {
    fn from(e: CryptoError) -> Self {
        Self::Crypto(e)
    }
}

#[cfg(test)]
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
