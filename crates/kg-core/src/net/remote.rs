//! Файл на сервері: звідки його брати й що про нього показати. Усе — з чужого повідомлення, тож
//! кожне число тут перевірене, а розмір — лише обіцянка (інваріант 10).
//!
//! У базі лежить власний запис, а не сирий об'єкт: старого шару TL нова версія вже не прочитає, і
//! файли старих повідомлень стали б недосяжні.

use grammers_crypto::sha256;
use grammers_tl_types::{enums, types};
use kg_e2e::chat::{FILE_BLOCK, FileKey, FileNote, Kind};
use kg_ipc::{MediaKind, SHOWN_PIXELS_MAX, SHOWN_SIDE_MAX, URL_MAX, WAVE_MAX};
use kg_store::Lock;

use super::parse::line;
use super::reach::{micro, point};

/// Більшого за стільки пікселів фото не беремо: на екрані різниці не видно.
const SIDE_MAX: i32 = 2560;
/// Менший розмір фото, для чату: сервер готує такий майже кожному (`x` — 800). Ще менший був би
/// розмитий на щільному екрані (`AUDIT.md` D260).
const SMALL_SIDES: std::ops::RangeInclusive<i32> = 640..=800;
/// Мініатюра — кількасот байтів JPEG без заголовків.
const TINY_MAX: usize = 2048;
/// Посилання на файл — десятки байтів.
const REFERENCE_MAX: usize = 1024;
/// Найбільший файл Telegram: 8000 частин по 512 КіБ.
const SIZE_MAX: u64 = 8000 * 512 * 1024;
/// Картинку, більшу за стільки, не показуємо: вона йде в UI цілою.
pub(crate) const PICTURE_MAX: u64 = 20 * 1024 * 1024;
/// Межі для того, що програємо: далі це просто файл. Стікер у Telegram — до 512 КіБ, TGS — до 64,
/// відеостікер — до 256; запас — на чужі застосунки. Голосове — години дві.
const STICKER_MAX: u64 = 1024 * 1024;
const STICKER_SIDE: u32 = 512;
const VOICE_MAX: u64 = 32 * 1024 * 1024;
/// Музику декодер бере цілою з пам'яті: година MP3 найкращої якості — удвічі менше.
const MUSIC_MAX: u64 = 64 * 1024 * 1024;
/// Анімація, більша за стільки, — уже відео: сама вона не грає.
const GIF_MAX: u64 = PICTURE_MAX;
/// Те саме про кадр: більшого декодер не візьме (`PIXELS_ALONE` у `kg-platform-linux`).
const GIF_AREA: u64 = 2048 * 2048;
/// Сторона відео: більшого декодеру не дамо (8K).
const FILM_SIDE: u32 = 8192;
/// Обкладинка відео в Telegram — до 320 пікселів; запас — на чужі застосунки.
const COVER_SIDE: i32 = 1280;
const COVER_MAX: u64 = 1024 * 1024;
/// Одноразове відео лежить у пам'яті цілим. Хвилина з телефона — десятки мегабайтів.
pub(crate) const ONCE_MAX: u64 = 64 * 1024 * 1024;

/// Скільки байтів такого виду можна віддати програвачу.
pub(crate) const fn played_max(kind: MediaKind) -> u64 {
    match kind {
        MediaKind::Voice => VOICE_MAX,
        MediaKind::Music => MUSIC_MAX,
        MediaKind::Video | MediaKind::Round | MediaKind::Gif => ONCE_MAX,
        MediaKind::Picture => PICTURE_MAX,
        _ => STICKER_MAX,
    }
}

const VERSION: u8 = 6;
/// До карт і файлів, які сервер бере деінде сам.
const NO_WEB: u8 = 5;
/// До наборів.
const NO_KIT: u8 = 4;
/// До файлів секретних чатів.
const NO_KEYS: u8 = 3;
/// До відео: обкладинки немає.
const NO_COVER: u8 = 2;
/// До голосових і стікерів: замість виду — чи це картинка, а тривалості й хвилі немає.
const OLD: u8 = 1;

/// Фото чи документ на сервері.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Remote {
    pub(crate) file: i64,
    pub(crate) dc: i32,
    pub(crate) size: u64,
    /// Ширина й висота; 0 — невідомі.
    pub(crate) sides: (u32, u32),
    /// Чим воно є для екрана.
    pub(crate) kind: MediaKind,
    /// Скільки триває, секунд; 0 — невідомо або не триває.
    pub(crate) seconds: u32,
    /// Хвиля голосового: по 5 біт на стовпчик, як її шле Telegram.
    pub(crate) wave: Vec<u8>,
    /// Ім'я документа; порожнє — фото чи без імені.
    pub(crate) name: String,
    /// Мініатюра: JPEG без заголовків, як її шле Telegram.
    pub(crate) tiny: Vec<u8>,
    hash: i64,
    reference: Vec<u8>,
    /// Який із розмірів фото; порожньо — документ.
    thumb: String,
    /// Менша картинка того самого: обкладинка відео чи фото для чату.
    cover: Option<Cover>,
    /// Чи це вона сама, а не файл цілком ([`Remote::cover`]).
    part: Part,
    /// Номер на сервері файла секретного чату; 0 — файл хмарний або ще не там. `file` у такого —
    /// свій: серверний у відкритій колонці видав би, що це за файл.
    server: i64,
    /// Чим відкрити файл секретного чату.
    pub(crate) keys: Option<Box<Keys>>,
    /// Набір, із якого він: у ньому свіже посилання на файл, і його можна показати цілим.
    pub(crate) kit: Option<Kit>,
    /// Файл, який сервер дістане сам; розміру його до того не знає ніхто.
    web: Option<Web>,
}

/// Набір стікерів чи емодзі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kit {
    pub(crate) id: i64,
    /// Право звертатись.
    pub(crate) hash: i64,
    /// Це власні емодзі, а не стікери.
    pub(crate) emoji: bool,
}

const KIT_LEN: usize = 8 + 8 + 1;

impl Kit {
    /// Значки тем, які сервер дає всім. Справжній номер набору назве він сам.
    pub(crate) const TOPICS: Self = Self {
        id: 0,
        hash: 0,
        emoji: true,
    };

    fn of(set: &enums::InputStickerSet, emoji: bool) -> Option<Self> {
        match set {
            enums::InputStickerSet::Id(set) => Some(Self {
                id: set.id,
                hash: set.access_hash,
                emoji,
            }),
            _ => None,
        }
    }

    pub(super) fn input(self) -> enums::InputStickerSet {
        if self == Self::TOPICS {
            return enums::InputStickerSet::EmojiDefaultTopicIcons;
        }
        types::InputStickerSetId {
            id: self.id,
            access_hash: self.hash,
        }
        .into()
    }

    fn encode(self) -> Vec<u8> {
        let numbers = [self.id.to_le_bytes(), self.hash.to_le_bytes()];
        [&numbers.concat()[..], &[self.emoji.into()]].concat()
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; KIT_LEN] = bytes.try_into().ok()?;
        let (id, rest) = bytes.split_first_chunk()?;
        let (hash, rest) = rest.split_first_chunk()?;
        Some(Self {
            id: i64::from_le_bytes(*id),
            hash: i64::from_le_bytes(*hash),
            emoji: rest == [1],
        })
    }
}

/// Картинка, якої Telegram у себе не тримає, але дістане сам: карта чи файл, на який послався бот.
/// На чужий сервер застосунок не ходить (інваріант 9).
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Web {
    /// Широта й довгота в мільйонних частках градуса.
    Map(i32, i32),
    /// Адреса, яку знає лише сервер: ні показати, ні відкрити її тут нема де.
    File(String),
}

/// Датацентр, який це вміє: `webfile_dc_id`, на справжніх серверах і на тестових.
pub(super) const WEB_DC: (i32, i32) = (4, 2);
/// Більшого за це картинці не треба.
pub(super) const WEB_MAX: u64 = 4 * 1024 * 1024;
/// Карта: ширина й висота, які просимо, масштаб і щільність.
const MAP: (i32, i32, i32, i32) = (400, 220, 15, 2);

impl Web {
    fn encode(&self) -> Vec<u8> {
        match self {
            Self::Map(lat, long) => [&[0][..], &lat.to_le_bytes(), &long.to_le_bytes()].concat(),
            Self::File(url) => [&[1], url.as_bytes()].concat(),
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        match bytes.split_first()? {
            (0, rest) => {
                let (lat, long) = rest.split_first_chunk()?;
                let long = long.first_chunk().filter(|_| rest.len() == 8)?;
                Some(Self::Map(
                    i32::from_le_bytes(*lat),
                    i32::from_le_bytes(*long),
                ))
            }
            (1, url) => Some(Self::File(String::from_utf8(url.to_vec()).ok()?)),
            _ => None,
        }
    }

    /// Номер: свого в такого файла немає. Два місця поруч — різні картинки, те саме місце — одна.
    fn number(&self) -> i64 {
        let hash: [u8; 32] = sha256!(self.encode());
        let number = hash
            .first_chunk()
            .map_or(0, |head| i64::from_le_bytes(*head));
        // Додатний, як у Telegram: від'ємні — обкладинки й секретні чати.
        (number & i64::MAX).max(1)
    }
}

/// Котрий це з файлів, які сервер тримає під одним номером.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Whole,
    /// Обкладинка документа.
    Cover,
    /// Менше фото.
    Small,
}

/// Ключі файла секретного чату.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Keys {
    /// Від шифротексту на сервері.
    pub(crate) file: FileKey,
    /// Від того, що в сховищі (`AUDIT.md` S145).
    pub(crate) lock: Lock,
}

const KEYS_LEN: usize = 8 + 32 + 32 + 32;

impl Keys {
    fn encode(&self, server: i64) -> Vec<u8> {
        let FileKey { key, iv } = &self.file;
        [&server.to_le_bytes()[..], key, iv, &self.lock].concat()
    }

    fn decode(bytes: &[u8]) -> Option<(i64, Self)> {
        let bytes: &[u8; KEYS_LEN] = bytes.try_into().ok()?;
        let (server, rest) = bytes.split_first_chunk()?;
        let (key, rest) = rest.split_first_chunk()?;
        let (iv, lock) = rest.split_first_chunk()?;
        let keys = Self {
            file: FileKey { key: *key, iv: *iv },
            lock: *lock.first_chunk()?,
        };
        Some((i64::from_le_bytes(*server), keys))
    }
}

/// Що каже про файл його відправник: із цього видно, чим він буде для екрана.
#[derive(Clone, Copy)]
struct Look<'a> {
    mime: &'a str,
    size: u64,
    sides: (u32, u32),
    sticker: bool,
    voice: bool,
    /// Звук, але не голосове.
    music: bool,
    animated: bool,
    /// Відео чи кружечок, якщо він назвав сторони.
    film: Option<MediaKind>,
}

impl Look<'_> {
    fn kind(self) -> MediaKind {
        let Self { size, sides, .. } = self;
        // Знімок камери, надісланий файлом, декодеру завеликий: краще рядок файла, ніж картинка,
        // яка ніколи не відкриється (`AUDIT.md` P15).
        let area = u64::from(sides.0).saturating_mul(sides.1.into());
        let long = sides.0.max(sides.1);
        // Без сторін не сказати, якого розміру кадри просити; формат — той, чию розкладку ми знаємо
        // (`kg-movie`).
        let film = self.film.filter(|_| area > 0 && long <= FILM_SIDE);
        match self.mime {
            "audio/ogg" if self.voice && size <= VOICE_MAX => MediaKind::Voice,
            // Що це за файл насправді, скажуть його перші байти (`kg_movie::song`).
            mime if self.music && size <= MUSIC_MAX && mime.starts_with("audio/") => {
                MediaKind::Music
            }
            _ if self.sticker && (size > STICKER_MAX || long > STICKER_SIDE) => MediaKind::File,
            "image/webp" if self.sticker => MediaKind::Sticker,
            "application/x-tgsticker" if self.sticker => MediaKind::Vector,
            // Без сторін не сказати, якого розміру кадри просити.
            "video/webm" if self.sticker && area > 0 => MediaKind::Clip,
            "image/jpeg" | "image/png"
                if long <= SHOWN_SIDE_MAX
                    && (1..=SHOWN_PIXELS_MAX).contains(&area)
                    && size <= PICTURE_MAX =>
            {
                MediaKind::Picture
            }
            "video/mp4" | "video/quicktime" => match film {
                Some(_) if self.animated && size <= GIF_MAX && area <= GIF_AREA => MediaKind::Gif,
                Some(film) => film,
                None => MediaKind::File,
            },
            _ => MediaKind::File,
        }
    }
}

/// Кадр із відео чи менше фото: сервер зробив їх сам.
#[derive(Clone, PartialEq, Eq)]
struct Cover {
    thumb: String,
    size: u32,
    sides: (u32, u32),
}

impl Cover {
    /// Обкладинка — найбільша з мініатюр.
    fn of(sizes: &[enums::PhotoSize]) -> Option<Self> {
        Self::best(sizes, 1..=COVER_SIDE)
    }

    /// Найбільший розмір, у якого довша сторона — в межах `long`.
    fn best(sizes: &[enums::PhotoSize], long: std::ops::RangeInclusive<i32>) -> Option<Self> {
        let sizes = sizes.iter().filter_map(photo_size);
        let fits = |&(_, w, h, size): &(&str, i32, i32, i32)| {
            let small = u64::try_from(size).is_ok_and(|size| (1..=COVER_MAX).contains(&size));
            small && w.min(h) > 0 && long.contains(&w.max(h))
        };
        let (thumb, w, h, size) = sizes.filter(fits).max_by_key(|(_, w, h, _)| *w.max(h))?;
        Some(Self {
            thumb: short(thumb)?,
            size: u32::try_from(size).ok()?,
            sides: (side(w), side(h)),
        })
    }
}

/// Розмір фото: назва, сторони, байти.
pub(super) fn photo_size(size: &enums::PhotoSize) -> Option<(&str, i32, i32, i32)> {
    match size {
        enums::PhotoSize::Size(s) => Some((&s.r#type, s.w, s.h, s.size)),
        enums::PhotoSize::Progressive(s) => {
            Some((&s.r#type, s.w, s.h, s.sizes.iter().copied().max()?))
        }
        _ => None,
    }
}

pub(super) fn tiny(sizes: &[enums::PhotoSize]) -> Vec<u8> {
    let stripped = sizes.iter().find_map(|size| match size {
        enums::PhotoSize::PhotoStrippedSize(s) if s.bytes.len() <= TINY_MAX => Some(&s.bytes),
        _ => None,
    });
    stripped.cloned().unwrap_or_default()
}

fn side(side: i32) -> u32 {
    side.max(0).unsigned_abs()
}

impl Remote {
    /// `None` — тут немає нічого, що можна забрати.
    pub(super) fn of(media: &enums::MessageMedia) -> Option<Self> {
        let remote = match media {
            enums::MessageMedia::Photo(m) => Self::photo(m.photo.as_ref()?)?,
            enums::MessageMedia::Document(m) => return Self::document(m.document.as_ref()?),
            enums::MessageMedia::WebPage(m) => return Self::page(&m.webpage),
            enums::MessageMedia::Geo(m) => return Self::map(&m.geo),
            enums::MessageMedia::GeoLive(m) => return Self::map(&m.geo),
            enums::MessageMedia::Venue(m) => return Self::map(&m.geo),
            _ => return None,
        };
        remote.checked()
    }

    /// Карта з точкою: малює її сервер Telegram.
    pub(super) fn map(geo: &enums::GeoPoint) -> Option<Self> {
        let enums::GeoPoint::Point(geo) = geo else {
            return None;
        };
        let (lat, long) = micro(geo.lat, geo.long)?;
        let (w, h, _, scale) = MAP;
        let sides = (side(w.saturating_mul(scale)), side(h.saturating_mul(scale)));
        Some(Self::web(Web::Map(lat, long), geo.access_hash, sides))
    }

    /// Картинка, на яку послався бот. Ту, по яку довелося б іти на його сайт, не беремо.
    pub(super) fn linked(document: &enums::WebDocument) -> Option<Self> {
        let enums::WebDocument::Document(document) = document else {
            return None;
        };
        let known = matches!(
            document.mime_type.as_str(),
            "image/jpeg" | "image/png" | "image/webp"
        );
        let fits = u64::try_from(document.size).is_ok_and(|size| size <= WEB_MAX);
        if !known || !fits || document.url.len() > URL_MAX {
            return None;
        }
        let sides = document
            .attributes
            .iter()
            .find_map(|attribute| match attribute {
                enums::DocumentAttribute::ImageSize(a) => Some((side(a.w), side(a.h))),
                _ => None,
            });
        let web = Web::File(document.url.clone());
        Some(Self::web(
            web,
            document.access_hash,
            sides.unwrap_or((0, 0)),
        ))
    }

    fn web(web: Web, hash: i64, sides: (u32, u32)) -> Self {
        Self {
            file: web.number(),
            dc: WEB_DC.0,
            size: 0,
            sides,
            kind: MediaKind::Picture,
            seconds: 0,
            wave: Vec::new(),
            name: String::new(),
            tiny: Vec::new(),
            hash,
            reference: Vec::new(),
            thumb: String::new(),
            cover: None,
            part: Part::Whole,
            server: 0,
            keys: None,
            kit: None,
            web: Some(web),
        }
    }

    /// Де його бере сервер; `None` — він у нього й лежить.
    pub(super) fn web_location(&self) -> Option<enums::InputWebFileLocation> {
        Some(match self.web.as_ref()? {
            Web::Map(lat, long) => {
                let (w, h, zoom, scale) = MAP;
                types::InputWebFileGeoPointLocation {
                    geo_point: point(*lat, *long),
                    access_hash: self.hash,
                    w,
                    h,
                    zoom,
                    scale,
                }
                .into()
            }
            Web::File(url) => types::InputWebFileLocation {
                url: url.clone(),
                access_hash: self.hash,
            }
            .into(),
        })
    }

    /// Картинка на картці посилання — з Telegram, а не із сайту (інваріант 9): фото сторінки або
    /// кадр із її відео.
    pub(super) fn page(page: &enums::WebPage) -> Option<Self> {
        let enums::WebPage::Page(page) = page else {
            return None;
        };
        if let Some(photo) = page.photo.as_ref().and_then(Self::photo) {
            return photo.checked();
        }
        let whole = Self::document(page.document.as_ref()?)?;
        let shown = whole.kind == MediaKind::Picture || whole.cover.is_some();
        shown.then_some(whole)
    }

    /// Те саме для документа, який прийшов без повідомлення: зі стікерів набору чи збережених GIF.
    pub(super) fn document(document: &enums::Document) -> Option<Self> {
        Self::file(document)?.checked()
    }

    fn checked(self) -> Option<Self> {
        let remote = self;
        let fits = (1..=SIZE_MAX).contains(&remote.size)
            && (1..=REFERENCE_MAX).contains(&remote.reference.len())
            && u8::try_from(remote.dc).is_ok();
        fits.then_some(remote)
    }

    pub(super) fn photo(photo: &enums::Photo) -> Option<Self> {
        let enums::Photo::Photo(photo) = photo else {
            return None;
        };
        let sizes = photo.sizes.iter().filter_map(photo_size);
        let fits = |&(_, w, h, _): &(&str, i32, i32, i32)| w.max(h) <= SIDE_MAX;
        let (thumb, w, h, size) = sizes.filter(fits).max_by_key(|(_, w, h, _)| *w.max(h))?;
        let size = u64::try_from(size)
            .ok()
            .filter(|size| *size <= PICTURE_MAX)?;
        Some(Self {
            file: photo.id,
            dc: photo.dc_id,
            size,
            sides: (side(w), side(h)),
            kind: MediaKind::Picture,
            seconds: 0,
            wave: Vec::new(),
            name: String::new(),
            tiny: tiny(&photo.sizes),
            hash: photo.access_hash,
            reference: photo.file_reference.clone(),
            thumb: short(thumb)?,
            // Найбільше й саме невелике — іншого не треба.
            cover: Cover::best(&photo.sizes, SMALL_SIDES).filter(|small| small.thumb != thumb),
            part: Part::Whole,
            server: 0,
            keys: None,
            kit: None,
            web: None,
        })
    }

    /// Файл із повідомлення секретного чату. `number` — номер, який дамо йому ми. `None` — без нього
    /// обійдемось: розмір неможливий.
    pub(crate) fn secret(note: FileNote, number: i64, lock: Lock) -> Option<Self> {
        let size = u64::try_from(note.size).ok();
        let size = size.filter(|size| (1..=SIZE_MAX).contains(size))?;
        let sides = (side(note.sides.0), side(note.sides.1));
        let mut wave = note.wave;
        wave.truncate(WAVE_MAX);
        let look = Look {
            // Фото — завжди JPEG, що б не було написано поруч.
            mime: if note.kind == Kind::Photo {
                "image/jpeg"
            } else {
                &note.mime
            },
            size,
            sides,
            sticker: note.kind == Kind::Sticker,
            voice: note.kind == Kind::Voice,
            music: note.kind == Kind::Audio,
            animated: note.kind == Kind::Animation,
            film: match note.kind {
                Kind::Video | Kind::Animation => Some(MediaKind::Video),
                Kind::Round => Some(MediaKind::Round),
                _ => None,
            },
        };
        Some(Self {
            file: number,
            dc: 0,
            size,
            sides,
            kind: look.kind(),
            seconds: side(note.seconds),
            wave,
            name: line(&note.name),
            tiny: Vec::new(),
            hash: 0,
            reference: Vec::new(),
            thumb: String::new(),
            cover: None,
            part: Part::Whole,
            server: 0,
            keys: Some(Box::new(Keys {
                file: note.key,
                lock,
            })),
            kit: None,
            web: None,
        })
    }

    /// Тепер файл секретного чату лежить на сервері тут. `false` — це не він: ключ чужий чи файл
    /// коротший, ніж обіцяно.
    #[must_use]
    pub(crate) fn settle(&mut self, at: &types::EncryptedFile) -> bool {
        let whole = self.size.checked_next_multiple_of(FILE_BLOCK as u64);
        let size = u64::try_from(at.size).ok();
        let ours = self.keys.as_ref().is_some_and(|keys| {
            keys.file.fingerprint() == at.key_fingerprint
                && size >= whole
                && at.id != 0
                && u8::try_from(at.dc_id).is_ok()
        });
        if ours {
            (self.server, self.hash, self.dc) = (at.id, at.access_hash, at.dc_id);
        }
        ours
    }

    /// Файл піде на сервер ще раз, і вже з іншим ключем: тим самим нічого двічі не шифрують.
    pub(crate) fn renew(&mut self, key: FileKey) {
        if let Some(keys) = &mut self.keys {
            keys.file = key;
            (self.server, self.hash, self.dc) = (0, 0, 0);
        }
    }

    /// Чи сервер його має.
    pub(crate) const fn is_there(&self) -> bool {
        self.keys.is_none() || self.server != 0
    }

    fn file(document: &enums::Document) -> Option<Self> {
        let enums::Document::Document(document) = document else {
            return None;
        };
        let size = u64::try_from(document.size).ok()?;
        let (mut sides, mut name) = ((0, 0), String::new());
        let (mut sticker, mut voice, mut music) = (false, false, false);
        let mut kit = None;
        let mut film = None;
        let mut animated = false;
        let (mut seconds, mut wave) = (0, Vec::new());
        for attribute in &document.attributes {
            match attribute {
                enums::DocumentAttribute::Sticker(a) => {
                    (sticker, kit) = (true, Kit::of(&a.stickerset, false));
                }
                enums::DocumentAttribute::CustomEmoji(a) => {
                    (sticker, kit) = (true, Kit::of(&a.stickerset, true));
                }
                enums::DocumentAttribute::Audio(a) if a.voice => {
                    (voice, seconds) = (true, side(a.duration));
                    wave = a.waveform.clone().unwrap_or_default();
                    wave.truncate(WAVE_MAX);
                }
                enums::DocumentAttribute::Audio(a) => (music, seconds) = (true, side(a.duration)),
                enums::DocumentAttribute::ImageSize(a) => sides = (side(a.w), side(a.h)),
                enums::DocumentAttribute::Video(a) => {
                    sides = (side(a.w), side(a.h));
                    seconds = whole(a.duration);
                    film = Some(if a.round_message {
                        MediaKind::Round
                    } else {
                        MediaKind::Video
                    });
                }
                enums::DocumentAttribute::Animated => animated = true,
                enums::DocumentAttribute::Filename(a) if name.is_empty() => {
                    name = line(&a.file_name);
                }
                _ => {}
            }
        }
        let look = Look {
            mime: &document.mime_type,
            size,
            sides,
            sticker,
            voice,
            music,
            animated,
            film,
        };
        let kind = look.kind();
        let thumbs = document.thumbs.as_deref().unwrap_or_default();
        Some(Self {
            file: document.id,
            dc: document.dc_id,
            size,
            sides,
            kind,
            seconds,
            wave,
            name,
            tiny: tiny(thumbs),
            hash: document.access_hash,
            reference: document.file_reference.clone(),
            thumb: String::new(),
            // Мініатюра рухомого стікера — той самий WebP: у панелі їх сотня, і грати всім разом
            // нічим.
            cover: Cover::of(thumbs).filter(|_| kind.is_film() || moves(kind)),
            part: Part::Whole,
            server: 0,
            keys: None,
            kit,
            web: None,
        })
    }

    /// Обкладинка чи менше фото — окремий файл: у сховищі він лежить сам, бо цілого можуть і не
    /// забрати.
    pub(crate) fn cover(&self) -> Option<Self> {
        let cover = self.cover.as_ref()?;
        Some(Self {
            // Номери в Telegram додатні, тож чужого цей не заступить.
            file: !self.file,
            dc: self.dc,
            size: cover.size.into(),
            sides: cover.sides,
            kind: if moves(self.kind) {
                MediaKind::Sticker
            } else {
                MediaKind::Picture
            },
            seconds: 0,
            wave: Vec::new(),
            name: String::new(),
            tiny: Vec::new(),
            hash: self.hash,
            reference: self.reference.clone(),
            thumb: cover.thumb.clone(),
            cover: None,
            part: if self.thumb.is_empty() {
                Part::Cover
            } else {
                Part::Small
            },
            server: 0,
            keys: None,
            kit: self.kit,
            web: None,
        })
    }

    pub(super) const fn is_cover(&self) -> bool {
        !matches!(self.part, Part::Whole)
    }

    /// Чи лежить він серед зашифрованих: посилання на такий не застаріває, і питати про нього нема де.
    pub(super) const fn is_secret(&self) -> bool {
        self.server != 0
    }

    pub(super) fn location(&self) -> enums::InputFileLocation {
        if self.server != 0 {
            return types::InputEncryptedFileLocation {
                id: self.server,
                access_hash: self.hash,
            }
            .into();
        }
        let id = if self.is_cover() {
            !self.file
        } else {
            self.file
        };
        let (access_hash, file_reference) = (self.hash, self.reference.clone());
        let thumb_size = self.thumb.clone();
        let photo = match self.part {
            Part::Whole => !self.thumb.is_empty(),
            Part::Cover => false,
            Part::Small => true,
        };
        if photo {
            types::InputPhotoFileLocation {
                id,
                access_hash,
                file_reference,
                thumb_size,
            }
            .into()
        } else {
            types::InputDocumentFileLocation {
                id,
                access_hash,
                file_reference,
                thumb_size,
            }
            .into()
        }
    }

    /// Чим назвати документ серверу, коли надсилають саме його.
    pub(super) fn input(&self) -> enums::InputDocument {
        types::InputDocument {
            id: self.file,
            access_hash: self.hash,
            file_reference: self.reference.clone(),
        }
        .into()
    }

    /// Запис для бази. `None` — не вміщається: такого [`of`](Self::of) не повертає.
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let mut out = vec![VERSION, u8::try_from(self.dc).ok()?, self.kind.code()];
        out.extend(self.hash.to_le_bytes());
        out.extend(self.size.to_le_bytes());
        out.extend(self.sides.0.to_le_bytes());
        out.extend(self.sides.1.to_le_bytes());
        out.extend(self.seconds.to_le_bytes());
        let none = Cover {
            thumb: String::new(),
            size: 0,
            sides: (0, 0),
        };
        let cover = self.cover.as_ref().unwrap_or(&none);
        let keys = self.keys.as_ref().map(|keys| keys.encode(self.server));
        for number in [cover.size, cover.sides.0, cover.sides.1] {
            out.extend(number.to_le_bytes());
        }
        let parts = [
            self.reference.as_slice(),
            self.thumb.as_bytes(),
            self.name.as_bytes(),
            &self.tiny,
            &self.wave,
            cover.thumb.as_bytes(),
            &keys.unwrap_or_default(),
            &self.kit.map(Kit::encode).unwrap_or_default(),
            &self.web.as_ref().map(Web::encode).unwrap_or_default(),
        ];
        for part in parts {
            out.extend(u16::try_from(part.len()).ok()?.to_le_bytes());
            out.extend(part);
        }
        Some(out)
    }

    /// `None` — запису немає або він новішої версії.
    pub(crate) fn decode(file: i64, place: &[u8]) -> Option<Self> {
        let (&[version @ OLD..=VERSION, dc, kind], rest) = place.split_first_chunk()? else {
            return None;
        };
        let kind = match (version, kind) {
            (OLD, 0) => MediaKind::File,
            (OLD, 1) => MediaKind::Picture,
            (OLD, _) => return None,
            _ => MediaKind::from_code(kind)?,
        };
        let (hash, rest) = rest.split_first_chunk()?;
        let (size, rest) = rest.split_first_chunk()?;
        let (width, rest) = rest.split_first_chunk()?;
        let (height, mut rest) = rest.split_first_chunk()?;
        let mut seconds = &[0; 4];
        if version != OLD {
            (seconds, rest) = rest.split_first_chunk()?;
        }
        let mut cover = [0; 3];
        if version >= NO_KEYS {
            for number in &mut cover {
                let (bytes, tail) = rest.split_first_chunk()?;
                (*number, rest) = (u32::from_le_bytes(*bytes), tail);
            }
        }
        let mut part = || {
            let (len, tail) = rest.split_first_chunk()?;
            let (part, tail) = tail.split_at_checked(u16::from_le_bytes(*len).into())?;
            rest = tail;
            Some(part.to_vec())
        };
        let (reference, thumb, name, tiny) = (part()?, part()?, part()?, part()?);
        let wave = if version == OLD { Vec::new() } else { part()? };
        let covers = if matches!(version, OLD | NO_COVER) {
            Vec::new()
        } else {
            part()?
        };
        let keys = if version >= NO_KIT {
            Some(part()?).filter(|keys| !keys.is_empty())
        } else {
            None
        };
        let kit = if version >= NO_WEB {
            Some(part()?).filter(|kit| !kit.is_empty())
        } else {
            None
        };
        let web = if version == VERSION {
            Some(part()?).filter(|web| !web.is_empty())
        } else {
            None
        };
        let web = match web {
            Some(web) => Some(Web::decode(&web)?),
            None => None,
        };
        let kit = match kit {
            Some(kit) => Some(Kit::decode(&kit)?),
            None => None,
        };
        let (server, keys) = match keys {
            Some(keys) => Keys::decode(&keys).map(|(at, keys)| (at, Some(Box::new(keys))))?,
            None => (0, None),
        };
        let [cover_size, width_of, height_of] = cover;
        rest.is_empty().then_some(())?;
        Some(Self {
            file,
            dc: dc.into(),
            size: u64::from_le_bytes(*size),
            sides: (u32::from_le_bytes(*width), u32::from_le_bytes(*height)),
            kind,
            seconds: u32::from_le_bytes(*seconds),
            wave,
            name: String::from_utf8(name).ok()?,
            tiny,
            hash: i64::from_le_bytes(*hash),
            reference,
            thumb: String::from_utf8(thumb).ok()?,
            cover: match String::from_utf8(covers).ok()? {
                none if none.is_empty() => None,
                thumb => Some(Cover {
                    thumb,
                    size: cover_size,
                    sides: (width_of, height_of),
                }),
            },
            part: Part::Whole,
            server,
            keys,
            kit,
            web,
        })
    }
}

#[cfg(test)]
impl Remote {
    /// Картинка для тестів інших модулів.
    pub(crate) fn sample(file: i64, size: u64) -> Self {
        Self {
            file,
            dc: 2,
            size,
            sides: (4, 3),
            kind: MediaKind::Picture,
            seconds: 0,
            wave: Vec::new(),
            name: String::new(),
            tiny: Vec::new(),
            hash: 1,
            reference: vec![1],
            thumb: "y".into(),
            cover: None,
            part: Part::Whole,
            server: 0,
            keys: None,
            kit: None,
            web: None,
        }
    }

    /// Відео з обкладинкою.
    pub(crate) fn film(file: i64, size: u64, kind: MediaKind) -> Self {
        Self {
            kind,
            sides: (640, 360),
            seconds: 12,
            thumb: String::new(),
            cover: Some(Cover {
                thumb: "m".into(),
                size: 700,
                sides: (320, 180),
            }),
            ..Self::sample(file, size)
        }
    }
}

/// Рухомий стікер.
const fn moves(kind: MediaKind) -> bool {
    matches!(kind, MediaKind::Vector | MediaKind::Clip)
}

/// Секунди з чужого числа: воно дробове, а буває й не числом зовсім.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "обрізання — це і є намір, а NaN стає нулем"
)]
fn whole(seconds: f64) -> u32 {
    seconds.ceil().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// Назва розміру — одна літера.
fn short(name: &str) -> Option<String> {
    (1..=8).contains(&name.len()).then(|| name.to_owned())
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
pub(super) mod tests {
    use super::*;

    fn size(name: &str, w: i32, h: i32, size: i32) -> enums::PhotoSize {
        types::PhotoSize {
            r#type: name.into(),
            w,
            h,
            size,
        }
        .into()
    }

    pub(in crate::net) fn photo(sizes: Vec<enums::PhotoSize>) -> types::Photo {
        types::Photo {
            has_stickers: false,
            id: 501,
            access_hash: 502,
            file_reference: vec![5; 30],
            date: 1,
            sizes,
            video_sizes: None,
            dc_id: 4,
        }
    }

    pub(in crate::net) fn sizes() -> Vec<enums::PhotoSize> {
        vec![
            types::PhotoStrippedSize {
                r#type: "i".into(),
                bytes: vec![1, 30, 40, 7],
            }
            .into(),
            size("m", 320, 240, 9000),
            types::PhotoSizeProgressive {
                r#type: "y".into(),
                w: 1280,
                h: 960,
                sizes: vec![1000, 120_000, 40_000],
            }
            .into(),
        ]
    }

    pub(in crate::net) fn media(photo: types::Photo) -> types::MessageMediaPhoto {
        types::MessageMediaPhoto {
            spoiler: false,
            live_photo: false,
            photo: Some(photo.into()),
            ttl_seconds: None,
            video: None,
        }
    }

    fn document(mime: &str, size: i64) -> enums::MessageMedia {
        let document = types::Document {
            id: 601,
            access_hash: 602,
            file_reference: vec![6; 30],
            date: 1,
            mime_type: mime.into(),
            size,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![
                types::DocumentAttributeImageSize { w: 40, h: 30 }.into(),
                types::DocumentAttributeFilename {
                    file_name: "звіт\u{202e}fdp.exe".into(),
                }
                .into(),
            ],
        };
        types::MessageMediaDocument {
            nopremium: false,
            spoiler: false,
            video: false,
            round: false,
            voice: false,
            document: Some(document.into()),
            alt_documents: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        }
        .into()
    }

    #[test]
    fn the_largest_useful_size_of_a_photo_is_taken() {
        let mut all = sizes();
        all.push(size("w", 5000, 4000, 9_000_000));
        let remote = Remote::of(&media(photo(all)).into()).unwrap();
        assert_eq!(remote.sides, (1280, 960));
        assert_eq!((remote.size, remote.thumb.as_str()), (120_000, "y"));
        assert_eq!(remote.tiny, [1, 30, 40, 7]);
        assert_eq!((remote.kind, remote.dc), (MediaKind::Picture, 4));
        let enums::InputFileLocation::InputPhotoFileLocation(place) = remote.location() else {
            panic!("not a photo");
        };
        assert_eq!((place.id, place.access_hash), (501, 502));
    }

    /// Для чату досить меншого фото, і це — окремий файл того самого фото.
    #[test]
    fn a_photo_carries_its_smaller_size() {
        let mut all = sizes();
        all.push(size("x", 800, 600, 70_000));
        let remote = Remote::of(&media(photo(all)).into()).unwrap();
        let read = Remote::decode(501, &remote.encode().unwrap()).unwrap();
        assert!(read == remote);
        let small = read.cover().unwrap();
        assert_eq!(
            (small.file, small.size, small.sides),
            (!501, 70_000, (800, 600))
        );
        assert!(small.is_cover() && small.kind.is_picture() && small.cover().is_none());
        let enums::InputFileLocation::InputPhotoFileLocation(place) = small.location() else {
            panic!("not a photo");
        };
        assert_eq!((place.id, place.thumb_size.as_str()), (501, "x"));
        // Немає підхожого чи саме воно й найбільше — береться те, що є.
        let only = vec![size("m", 320, 240, 9000), size("x", 800, 600, 70_000)];
        for sizes in [sizes(), only] {
            let remote = Remote::of(&media(photo(sizes)).into()).unwrap();
            assert!(remote.cover().is_none());
        }
    }

    #[test]
    fn only_small_pictures_are_shown() {
        let of = |mime, size| Remote::of(&document(mime, size)).unwrap();
        assert!(of("image/png", 1000).kind.is_picture());
        assert_eq!(of("image/svg+xml", 1000).kind, MediaKind::File);
        assert_eq!(of("image/png", 30 << 20).kind, MediaKind::File);
        let remote = of("application/pdf", 1000);
        assert_eq!(
            (remote.name.as_str(), remote.sides),
            ("звітfdp.exe", (40, 30))
        );
        let place = remote.location();
        assert!(matches!(
            place,
            enums::InputFileLocation::InputDocumentFileLocation(_)
        ));
    }

    /// Знімок камери файлом: декодеру завеликий, тож це файл із мініатюрою.
    #[test]
    fn a_picture_too_big_to_decode_is_a_file() {
        let of = |w, h| {
            let mut document = document("image/jpeg", 5_000_000);
            if let enums::MessageMedia::Document(m) = &mut document
                && let Some(enums::Document::Document(d)) = &mut m.document
            {
                d.attributes = vec![types::DocumentAttributeImageSize { w, h }.into()];
            }
            Remote::of(&document).unwrap()
        };
        assert!(of(4000, 2500).kind.is_picture() && of(4096, 100).kind.is_picture());
        for (w, h) in [(4032, 3024), (4097, 100), (0, 100), (-5, -5)] {
            assert_eq!(of(w, h).kind, MediaKind::File, "{w} {h}");
        }
        assert_eq!(of(4032, 3024).sides, (4032, 3024));
    }

    fn with(mime: &str, size: i64, attributes: Vec<enums::DocumentAttribute>) -> Option<Remote> {
        let mut document = document(mime, size);
        if let enums::MessageMedia::Document(m) = &mut document
            && let Some(enums::Document::Document(d)) = &mut m.document
        {
            d.attributes = attributes;
        }
        Remote::of(&document)
    }

    fn sticker() -> enums::DocumentAttribute {
        types::DocumentAttributeSticker {
            mask: false,
            alt: "🙂".into(),
            stickerset: enums::InputStickerSet::Empty,
            mask_coords: None,
        }
        .into()
    }

    #[test]
    fn a_sticker_is_known_by_its_format() {
        let of = |mime, size, side| {
            let sides = types::DocumentAttributeImageSize { w: side, h: side };
            with(mime, size, vec![sticker(), sides.into()])
                .unwrap()
                .kind
        };
        assert_eq!(of("image/webp", 9000, 512), MediaKind::Sticker);
        assert_eq!(of("application/x-tgsticker", 9000, 512), MediaKind::Vector);
        assert_eq!(of("video/webm", 9000, 512), MediaKind::Clip);
        // Більше за стікер, без сторін чи чужим форматом — просто файл.
        assert_eq!(of("image/webp", 9000, 513), MediaKind::File);
        assert_eq!(of("image/webp", 2 << 20, 512), MediaKind::File);
        assert_eq!(of("video/webm", 9000, 0), MediaKind::File);
        assert_eq!(of("video/mp4", 9000, 512), MediaKind::File);
        let plain = with("image/webp", 9000, Vec::new()).unwrap();
        assert_eq!(plain.kind, MediaKind::File);
    }

    #[test]
    fn a_voice_brings_its_length_and_wave() {
        let voice = |wave: Vec<u8>| {
            let audio = types::DocumentAttributeAudio {
                voice: true,
                duration: 7,
                title: None,
                performer: None,
                waveform: Some(wave),
            };
            vec![audio.into()]
        };
        let remote = with("audio/ogg", 9000, voice(vec![9; WAVE_MAX])).unwrap();
        assert_eq!((remote.kind, remote.seconds), (MediaKind::Voice, 7));
        assert_eq!(remote.wave, [9; WAVE_MAX]);
        let bytes = remote.encode().unwrap();
        assert!(Remote::decode(601, &bytes).unwrap() == remote);
        assert!((0..bytes.len()).all(|end| Remote::decode(1, &bytes[..end]).is_none()));
        // Хвиля, довша за дозволену, обрізається, а не псує рядок.
        let long = with("audio/ogg", 9000, voice(vec![1; 5000])).unwrap();
        assert_eq!(long.wave.len(), WAVE_MAX);
        // Голосове, якого не програти, — просто файл.
        for (mime, size) in [("audio/mpeg", 9000), ("audio/ogg", 64 << 20)] {
            assert_eq!(
                with(mime, size, voice(Vec::new())).unwrap().kind,
                MediaKind::File
            );
        }
    }

    #[test]
    fn music_is_what_the_server_calls_so() {
        let song = |mime, size, voice| {
            let audio = types::DocumentAttributeAudio {
                voice,
                duration: 200,
                title: Some("Пісня".to_owned()),
                performer: Some("Гурт".to_owned()),
                waveform: None,
            };
            with(mime, size, vec![audio.into()]).unwrap()
        };
        let remote = song("audio/mpeg", 9000, false);
        assert_eq!((remote.kind, remote.seconds), (MediaKind::Music, 200));
        let bytes = remote.encode().unwrap();
        assert!(Remote::decode(601, &bytes).unwrap() == remote);
        let most = i64::try_from(MUSIC_MAX).unwrap();
        assert_eq!(song("audio/flac", most, false).kind, MediaKind::Music);
        // Завелике, чуже чи голосове, якого не програти, — просто файл.
        for odd in [
            song("audio/mpeg", most + 1, false),
            song("video/mp4", 9000, false),
            song("audio/mpeg", 9000, true),
            with("audio/mpeg", 9000, Vec::new()).unwrap(),
        ] {
            assert_eq!(odd.kind, MediaKind::File);
        }
    }

    /// Рядки, записані до стікерів і голосових: замість виду — чи це картинка.
    #[test]
    fn an_older_record_is_still_read() {
        let remote = Remote::of(&media(photo(sizes())).into()).unwrap();
        let mut bytes = remote.encode().unwrap();
        // Наприкінці — карта, набір і ключі: нічого з цього тут немає.
        bytes.truncate(bytes.len() - 2);
        bytes[0] = NO_WEB;
        assert!(Remote::decode(remote.file, &bytes).unwrap() == remote);
        bytes.truncate(bytes.len() - 2);
        bytes[0] = NO_KIT;
        assert!(Remote::decode(remote.file, &bytes).unwrap() == remote);
        bytes.truncate(bytes.len() - 2);
        bytes[0] = NO_KEYS;
        assert!(Remote::decode(remote.file, &bytes).unwrap() == remote);
        // Заголовок 3, хеш і розмір 16, сторони 8; далі тривалість, а в кінці — порожня хвиля.
        // За тривалістю — обкладинка: три числа тут і порожня назва наприкінці.
        bytes.drain(31..43);
        bytes.truncate(bytes.len() - 2);
        bytes[0] = NO_COVER;
        assert!(Remote::decode(remote.file, &bytes).unwrap() == remote);
        bytes.drain(27..31);
        bytes.truncate(bytes.len() - 2);
        bytes[0] = OLD;
        assert!(Remote::decode(remote.file, &bytes).unwrap() == remote);
        bytes[2] = 0;
        let file = Remote::decode(remote.file, &bytes).unwrap();
        assert_eq!(file.kind, MediaKind::File);
        bytes[2] = 2;
        assert!(Remote::decode(remote.file, &bytes).is_none());
    }

    fn note(kind: Kind, mime: &str) -> FileNote {
        FileNote {
            kind,
            size: 1_000,
            key: FileKey {
                key: [1; 32],
                iv: [2; 32],
            },
            name: "звіт.pdf".to_owned(),
            mime: mime.to_owned(),
            sides: (40, 30),
            seconds: 7,
            wave: vec![9; WAVE_MAX + 1],
            thumb: vec![1, 2, 3],
        }
    }

    fn on_server(key: &FileKey) -> types::EncryptedFile {
        types::EncryptedFile {
            id: 900,
            access_hash: 6,
            size: 1_008,
            dc_id: 4,
            key_fingerprint: key.fingerprint(),
        }
    }

    /// Що це за файл, каже співрозмовник, а де він — сервер: сходитись мусить і те, й те.
    #[test]
    fn a_secret_file_is_found_where_the_server_says() {
        let note = note(Kind::Photo, "image/jpeg");
        let at = on_server(&note.key);
        let mut remote = Remote::secret(note, -5, [3; 32]).unwrap();
        assert!(!remote.is_there() && !remote.is_secret());
        assert!(remote.kind == MediaKind::Picture && remote.sides == (40, 30));
        // Мініатюра чужого кодування: декодувати її нема чим, та й місце їй — не в рядку.
        assert!(remote.tiny.is_empty() && remote.cover().is_none());
        let wrong = [
            types::EncryptedFile {
                key_fingerprint: at.key_fingerprint ^ 1,
                ..at.clone()
            },
            types::EncryptedFile {
                size: 1_000,
                ..at.clone()
            },
            types::EncryptedFile {
                size: -1,
                ..at.clone()
            },
            types::EncryptedFile {
                dc_id: 300,
                ..at.clone()
            },
        ];
        for at in wrong {
            assert!(!remote.settle(&at) && !remote.is_there());
        }
        assert!(remote.settle(&at) && remote.is_there() && remote.is_secret());
        let bytes = remote.encode().unwrap();
        assert!(Remote::decode(-5, &bytes).unwrap() == remote);
        assert!((0..bytes.len()).all(|end| Remote::decode(-5, &bytes[..end]).is_none()));
        let place = types::InputEncryptedFileLocation {
            id: 900,
            access_hash: 6,
        };
        assert!(remote.location() == place.into());
        assert!(remote.dc == 4 && remote.file == -5);
    }

    #[test]
    fn a_secret_file_is_what_we_can_show() {
        let kind = |note| Remote::secret(note, -5, [3; 32]).unwrap().kind;
        assert_eq!(kind(note(Kind::Voice, "audio/ogg")), MediaKind::Voice);
        assert_eq!(kind(note(Kind::Video, "video/mp4")), MediaKind::Video);
        assert_eq!(kind(note(Kind::Round, "video/mp4")), MediaKind::Round);
        assert_eq!(kind(note(Kind::Animation, "video/mp4")), MediaKind::Gif);
        assert_eq!(kind(note(Kind::File, "application/pdf")), MediaKind::File);
        // Слово «голосове» ще не робить голосовим того, чого не програти.
        assert_eq!(kind(note(Kind::Voice, "audio/mpeg")), MediaKind::File);
        let mut huge = note(Kind::Photo, "image/jpeg");
        huge.sides = (60_000, 60_000);
        assert_eq!(kind(huge), MediaKind::File);
        for size in [-1, 0, i64::MAX] {
            let mut odd = note(Kind::File, "");
            odd.size = size;
            let _ = Remote::secret(odd, -5, [3; 32]);
        }
    }

    fn video(w: i32, h: i32, duration: f64, round: bool) -> types::DocumentAttributeVideo {
        types::DocumentAttributeVideo {
            round_message: round,
            supports_streaming: true,
            nosound: false,
            duration,
            w,
            h,
            preload_prefix_size: None,
            video_start_ts: None,
            video_codec: None,
        }
    }

    #[test]
    fn a_film_is_known_by_what_we_can_play() {
        let of = |mime, size, attributes| with(mime, size, attributes).unwrap();
        let plain = of(
            "video/mp4",
            9 << 30 >> 3,
            vec![video(1920, 1080, 61.2, false).into()],
        );
        assert_eq!(
            (plain.kind, plain.seconds, plain.sides),
            (MediaKind::Video, 62, (1920, 1080))
        );
        let round = of("video/mp4", 9000, vec![video(384, 384, 5.0, true).into()]);
        assert_eq!(round.kind, MediaKind::Round);
        let animated = || {
            vec![
                video(320, 240, 2.5, false).into(),
                enums::DocumentAttribute::Animated,
            ]
        };
        assert_eq!(of("video/mp4", 9000, animated()).kind, MediaKind::Gif);
        // Сама вона не грає: качати стільки без прохання не можна.
        assert_eq!(of("video/mp4", 64 << 20, animated()).kind, MediaKind::Video);
        for (mime, w, h, duration) in [
            ("video/x-matroska", 640, 360, 5.0),
            ("video/mp4", 0, 360, 5.0),
            ("video/mp4", 640, 9000, 5.0),
        ] {
            let file = of(mime, 9000, vec![video(w, h, duration, false).into()]);
            assert_eq!(file.kind, MediaKind::File, "{mime} {w} {h}");
        }
        for (duration, seconds) in [(f64::NAN, 0), (-1.0, 0), (f64::INFINITY, u32::MAX)] {
            let odd = of("video/mp4", 9000, vec![video(4, 4, duration, false).into()]);
            assert_eq!(odd.seconds, seconds);
        }
    }

    #[test]
    fn a_cover_is_a_file_of_its_own() {
        let mut film = document("video/mp4", 9000);
        if let enums::MessageMedia::Document(m) = &mut film
            && let Some(enums::Document::Document(d)) = &mut m.document
        {
            d.attributes = vec![video(640, 360, 5.0, false).into()];
            d.thumbs = Some(sizes());
        }
        let film = Remote::of(&film).unwrap();
        assert_eq!(film.tiny, [1, 30, 40, 7]);
        let bytes = film.encode().unwrap();
        let read = Remote::decode(601, &bytes).unwrap();
        assert!(read == film);
        assert!((0..bytes.len()).all(|end| Remote::decode(1, &bytes[..end]).is_none()));
        let cover = read.cover().unwrap();
        assert_eq!((cover.kind, cover.size), (MediaKind::Picture, 120_000));
        assert_eq!((cover.file, cover.sides), (!601, (1280, 960)));
        let enums::InputFileLocation::InputDocumentFileLocation(place) = cover.location() else {
            panic!("not a document");
        };
        assert_eq!((place.id, place.thumb_size.as_str()), (601, "y"));
        assert!(cover.cover().is_none());
        // Без мініатюр — без обкладинки.
        let bare = with("video/mp4", 9000, vec![video(4, 4, 1.0, false).into()]).unwrap();
        assert!(bare.cover().is_none());
    }

    #[test]
    fn nonsense_from_the_server_is_not_a_file() {
        assert!(Remote::of(&document("a/b", -1)).is_none());
        assert!(Remote::of(&document("a/b", 0)).is_none());
        assert!(Remote::of(&document("a/b", i64::MAX)).is_none());
        assert!(Remote::of(&media(photo(Vec::new())).into()).is_none());
        let mut wrong = photo(sizes());
        wrong.dc_id = 1 << 20;
        assert!(Remote::of(&media(wrong).into()).is_none());
        let mut wrong = photo(sizes());
        wrong.file_reference = vec![0; 1 << 17];
        assert!(Remote::of(&media(wrong).into()).is_none());
    }

    #[test]
    fn a_record_round_trips_and_a_torn_one_is_refused() {
        for remote in [
            Remote::of(&media(photo(sizes())).into()).unwrap(),
            Remote::of(&document("image/jpeg", 1 << 40))
                .unwrap_or_else(|| Remote::of(&document("image/jpeg", 1 << 31)).unwrap()),
        ] {
            let bytes = remote.encode().unwrap();
            assert!(Remote::decode(remote.file, &bytes).unwrap() == remote);
            for end in 0..bytes.len() {
                assert!(Remote::decode(1, bytes.get(..end).unwrap()).is_none());
            }
            let mut more = bytes.clone();
            more.push(0);
            assert!(Remote::decode(1, &more).is_none());
            more = bytes;
            *more.first_mut().unwrap() = VERSION + 1;
            assert!(Remote::decode(1, &more).is_none());
        }
    }
}
