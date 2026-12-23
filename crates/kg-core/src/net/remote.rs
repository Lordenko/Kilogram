//! Файл на сервері: звідки його брати й що про нього показати. Усе — з чужого повідомлення, тож
//! кожне число тут перевірене, а розмір — лише обіцянка (інваріант 10).
//!
//! У базі лежить власний запис, а не сирий об'єкт: старого шару TL нова версія вже не прочитає, і
//! файли старих повідомлень стали б недосяжні.

use grammers_tl_types::{enums, types};
use kg_ipc::{MediaKind, SHOWN_PIXELS_MAX, SHOWN_SIDE_MAX, WAVE_MAX};

use super::parse::line;

/// Більшого за стільки пікселів фото не беремо: на екрані різниці не видно.
const SIDE_MAX: i32 = 2560;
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

/// Скільки байтів такого виду можна віддати програвачу.
pub(crate) const fn played_max(kind: MediaKind) -> u64 {
    match kind {
        MediaKind::Voice => VOICE_MAX,
        _ => STICKER_MAX,
    }
}

const VERSION: u8 = 2;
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
}

/// Розмір фото: назва, сторони, байти.
fn photo_size(size: &enums::PhotoSize) -> Option<(&str, i32, i32, i32)> {
    match size {
        enums::PhotoSize::Size(s) => Some((&s.r#type, s.w, s.h, s.size)),
        enums::PhotoSize::Progressive(s) => {
            Some((&s.r#type, s.w, s.h, s.sizes.iter().copied().max()?))
        }
        _ => None,
    }
}

fn tiny(sizes: &[enums::PhotoSize]) -> Vec<u8> {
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
            enums::MessageMedia::Document(m) => Self::document(m.document.as_ref()?)?,
            _ => return None,
        };
        let fits = (1..=SIZE_MAX).contains(&remote.size)
            && (1..=REFERENCE_MAX).contains(&remote.reference.len())
            && u8::try_from(remote.dc).is_ok();
        fits.then_some(remote)
    }

    fn photo(photo: &enums::Photo) -> Option<Self> {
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
        })
    }

    fn document(document: &enums::Document) -> Option<Self> {
        let enums::Document::Document(document) = document else {
            return None;
        };
        let size = u64::try_from(document.size).ok()?;
        let (mut sides, mut name) = ((0, 0), String::new());
        let (mut sticker, mut voice) = (false, false);
        let (mut seconds, mut wave) = (0, Vec::new());
        for attribute in &document.attributes {
            match attribute {
                enums::DocumentAttribute::Sticker(_) | enums::DocumentAttribute::CustomEmoji(_) => {
                    sticker = true;
                }
                enums::DocumentAttribute::Audio(a) if a.voice => {
                    (voice, seconds) = (true, side(a.duration));
                    wave = a.waveform.clone().unwrap_or_default();
                    wave.truncate(WAVE_MAX);
                }
                enums::DocumentAttribute::ImageSize(a) => sides = (side(a.w), side(a.h)),
                enums::DocumentAttribute::Video(a) => sides = (side(a.w), side(a.h)),
                enums::DocumentAttribute::Filename(a) if name.is_empty() => {
                    name = line(&a.file_name);
                }
                _ => {}
            }
        }
        // Знімок камери, надісланий файлом, декодеру завеликий: краще рядок файла, ніж картинка,
        // яка ніколи не відкриється (`AUDIT.md` P15).
        let area = u64::from(sides.0).saturating_mul(sides.1.into());
        let long = sides.0.max(sides.1);
        let kind = match document.mime_type.as_str() {
            "audio/ogg" if voice && size <= VOICE_MAX => MediaKind::Voice,
            _ if sticker && (size > STICKER_MAX || long > STICKER_SIDE) => MediaKind::File,
            "image/webp" if sticker => MediaKind::Sticker,
            "application/x-tgsticker" if sticker => MediaKind::Vector,
            // Без сторін не сказати, якого розміру кадри просити.
            "video/webm" if sticker && area > 0 => MediaKind::Clip,
            "image/jpeg" | "image/png"
                if long <= SHOWN_SIDE_MAX
                    && (1..=SHOWN_PIXELS_MAX).contains(&area)
                    && size <= PICTURE_MAX =>
            {
                MediaKind::Picture
            }
            _ => MediaKind::File,
        };
        Some(Self {
            file: document.id,
            dc: document.dc_id,
            size,
            sides,
            kind,
            seconds,
            wave,
            name,
            tiny: tiny(document.thumbs.as_deref().unwrap_or_default()),
            hash: document.access_hash,
            reference: document.file_reference.clone(),
            thumb: String::new(),
        })
    }

    pub(super) fn location(&self) -> enums::InputFileLocation {
        if self.thumb.is_empty() {
            types::InputDocumentFileLocation {
                id: self.file,
                access_hash: self.hash,
                file_reference: self.reference.clone(),
                thumb_size: String::new(),
            }
            .into()
        } else {
            types::InputPhotoFileLocation {
                id: self.file,
                access_hash: self.hash,
                file_reference: self.reference.clone(),
                thumb_size: self.thumb.clone(),
            }
            .into()
        }
    }

    /// Запис для бази. `None` — не вміщається: такого [`of`](Self::of) не повертає.
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let mut out = vec![VERSION, u8::try_from(self.dc).ok()?, self.kind.code()];
        out.extend(self.hash.to_le_bytes());
        out.extend(self.size.to_le_bytes());
        out.extend(self.sides.0.to_le_bytes());
        out.extend(self.sides.1.to_le_bytes());
        out.extend(self.seconds.to_le_bytes());
        let parts = [
            self.reference.as_slice(),
            self.thumb.as_bytes(),
            self.name.as_bytes(),
            &self.tiny,
            &self.wave,
        ];
        for part in parts {
            out.extend(u16::try_from(part.len()).ok()?.to_le_bytes());
            out.extend(part);
        }
        Some(out)
    }

    /// `None` — запису немає або він новішої версії.
    pub(crate) fn decode(file: i64, place: &[u8]) -> Option<Self> {
        let (&[version @ (OLD | VERSION), dc, kind], rest) = place.split_first_chunk()? else {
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
        let mut part = || {
            let (len, tail) = rest.split_first_chunk()?;
            let (part, tail) = tail.split_at_checked(u16::from_le_bytes(*len).into())?;
            rest = tail;
            Some(part.to_vec())
        };
        let (reference, thumb, name, tiny) = (part()?, part()?, part()?, part()?);
        let wave = if version == OLD { Vec::new() } else { part()? };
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
        }
    }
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

    /// Рядки, записані до стікерів і голосових: замість виду — чи це картинка.
    #[test]
    fn an_older_record_is_still_read() {
        let remote = Remote::of(&media(photo(sizes())).into()).unwrap();
        let mut bytes = remote.encode().unwrap();
        // Заголовок 3, хеш і розмір 16, сторони 8; далі тривалість, а в кінці — порожня хвиля.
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
            *more.first_mut().unwrap() = 3;
            assert!(Remote::decode(1, &more).is_none());
        }
    }
}
