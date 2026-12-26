//! Файли вигаданого акаунта: лежать у датацентрах, посилання на них старіють, а шматки мусять
//! бути рівні — як у справжнього сервера (<https://core.telegram.org/api/files>).

use std::collections::{BTreeMap, HashMap};

use grammers_tl_types::{Serializable, enums, functions, types};

use crate::say;
use crate::world::{Answer, number, refuse};

/// Датацентр акаунта.
pub const HOME: i32 = 2;
const PART: usize = 512 * 1024;
const MIB: i64 = 1024 * 1024;
/// Відкрите одноразове: номер уже нічого не означає.
const SPENT: i64 = 0;

/// Файл повідомлення.
#[derive(Clone, Copy)]
pub struct Media {
    file: i64,
    ttl: Option<i32>,
    /// Під спойлером.
    pub hidden: bool,
}

impl Media {
    pub const fn of(file: i64) -> Self {
        Self {
            file,
            ttl: None,
            hidden: false,
        }
    }

    pub const fn file(self) -> i64 {
        self.file
    }

    pub const fn is_once(self) -> bool {
        self.ttl.is_some()
    }

    pub const fn open(&mut self) {
        self.file = SPENT;
    }
}

struct Stored {
    bytes: Vec<u8>,
    /// Порожнє — фото.
    name: String,
    /// Те, що показують чи грають, а не лише зберігають: вид і подробиці документа.
    special: Option<(String, Vec<enums::DocumentAttribute>)>,
    /// Обкладинка відео чи менше фото.
    cover: Option<Vec<u8>>,
    sides: (i32, i32),
    /// Де він, як каже повідомлення, і де насправді.
    said: i32,
    dc: i32,
}

/// Файл секретного чату: сервер бачить лише шифротекст і відбиток ключа.
struct Sealed {
    bytes: Vec<u8>,
    key_fingerprint: i32,
}

#[derive(Default)]
pub struct Files {
    stored: HashMap<i64, Stored>,
    sealed: HashMap<i64, Sealed>,
    uploads: HashMap<i64, BTreeMap<i32, Vec<u8>>>,
    /// Маленькі фото чатів і людей: чат і номер фото.
    faces: HashMap<(i64, i64), Vec<u8>>,
    /// Котре вже покоління посилань.
    age: u8,
}

/// Щоб відрізнити одні байти від інших: FNV-1a, як і в заглушки UI.
pub fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Files {
    /// Рядок від того, хто керує: `<датацентр>[/<справжній>] <сторони чи 0> <шлях>`. Менше фото,
    /// якщо воно є, — поруч, у `<шлях>.x`.
    pub fn put(&mut self, line: &str, ttl: Option<i32>) -> Option<Media> {
        let (dc, rest) = line.split_once(' ')?;
        let (sides, path) = rest.split_once(' ')?;
        let (said, dc) = dc.split_once('/').unwrap_or((dc, dc));
        let photo = sides.split_once('x');
        let name = path.rsplit('/').next().filter(|_| photo.is_none());
        let sides = photo.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        Some(self.store(
            Stored {
                bytes: std::fs::read(path).ok()?,
                cover: std::fs::read(format!("{path}.x")).ok(),
                name: name.unwrap_or_default().to_owned(),
                special: None,
                sides: sides.unwrap_or_default(),
                said: said.parse().ok()?,
                dc: dc.parse().ok()?,
            },
            ttl,
        ))
    }

    /// Стікер, голосове чи відео: `<датацентр> <вид> <сторони чи секунди> <шлях>`. Відео —
    /// `<film|round|gif>:<сторони>:<секунди>`, а його обкладинка, якщо є, — поруч, у `<шлях>.jpg`.
    /// Музика — `song:<назва>:<секунди>`, пробіли в назві — підкреслення.
    /// `:<строк>` наприкінці робить голосове чи відео одноразовим.
    pub fn special(&mut self, line: &str) -> Option<Media> {
        let mut words = line.splitn(4, ' ');
        let (dc, mime, what, path) = (words.next()?, words.next()?, words.next()?, words.next()?);
        let dc = dc.parse().ok()?;
        let mut parts = what.split(':');
        let kind = parts.next()?;
        let film = ["film", "round", "gif"].contains(&kind);
        let song = kind == "song";
        let (what, seconds) = if film || song {
            (parts.next()?, parts.next()?.parse().ok()?)
        } else {
            (kind, 0.0)
        };
        let ttl = parts.next().and_then(|ttl| ttl.parse().ok());
        let attributes: Vec<enums::DocumentAttribute> = match what.split_once('x').filter(|_| !song)
        {
            Some((w, h)) if film => {
                let video = types::DocumentAttributeVideo {
                    round_message: kind == "round",
                    supports_streaming: true,
                    nosound: false,
                    duration: seconds,
                    w: w.parse().ok()?,
                    h: h.parse().ok()?,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                };
                let gif = (kind == "gif").then_some(enums::DocumentAttribute::Animated);
                gif.into_iter().chain([video.into()]).collect()
            }
            Some((w, h)) => {
                let (w, h) = (w.parse().ok()?, h.parse().ok()?);
                let sticker = types::DocumentAttributeSticker {
                    mask: false,
                    alt: "🙂".to_owned(),
                    stickerset: enums::InputStickerSet::Empty,
                    mask_coords: None,
                };
                let sides = types::DocumentAttributeImageSize { w, h };
                vec![sticker.into(), sides.into()]
            }
            None if song => vec![
                types::DocumentAttributeAudio {
                    voice: false,
                    duration: seconds as i32,
                    title: Some(what.replace('_', " ")),
                    performer: None,
                    waveform: None,
                }
                .into(),
            ],
            None => vec![
                types::DocumentAttributeAudio {
                    voice: true,
                    duration: what.parse().ok()?,
                    title: None,
                    performer: None,
                    waveform: Some(vec![0x55; 63]),
                }
                .into(),
            ],
        };
        let stored = Stored {
            bytes: std::fs::read(path).ok()?,
            name: "special".to_owned(),
            special: Some((mime.to_owned(), attributes)),
            cover: std::fs::read(format!("{path}.jpg")).ok(),
            sides: (0, 0),
            said: dc,
            dc,
        };
        Some(self.store(stored, ttl))
    }

    /// Стікер чи власний емодзі набору `set` — номер і хеш; рядок той самий, що в [`Self::special`].
    pub fn sticker(&mut self, line: &str, set: (i64, i64), emoji: bool) -> Option<Media> {
        let media = self.special(line)?;
        let set = types::InputStickerSetId {
            id: set.0,
            access_hash: set.1,
        };
        let (_, attributes) = self.stored.get_mut(&media.file)?.special.as_mut()?;
        for attribute in attributes {
            if let enums::DocumentAttribute::Sticker(sticker) = attribute {
                sticker.stickerset = set.clone().into();
                if emoji {
                    let custom = types::DocumentAttributeCustomEmoji {
                        free: true,
                        text_color: false,
                        alt: sticker.alt.clone(),
                        stickerset: set.clone().into(),
                    };
                    *attribute = custom.into();
                }
            }
        }
        Some(media)
    }

    /// Документ, на який послались: він є, і посилання свіже.
    pub fn known(&self, document: &enums::InputDocument) -> Result<Media, Answer> {
        let enums::InputDocument::Document(document) = document else {
            return Err(refuse(400, "MEDIA_EMPTY"));
        };
        if !self.stored.contains_key(&document.id) {
            return Err(refuse(400, "STICKER_ID_INVALID"));
        }
        if document.file_reference != self.reference() {
            say(&format!("expired {}", document.id));
            return Err(refuse(400, "FILE_REFERENCE_EXPIRED"));
        }
        Ok(Media::of(document.id))
    }

    /// Шпалери: фото, але документом.
    pub fn wallpaper(&mut self, sides: &str, path: &str) -> Option<i64> {
        let (w, h) = sides.split_once('x')?;
        let sides = types::DocumentAttributeImageSize {
            w: w.parse().ok()?,
            h: h.parse().ok()?,
        };
        let stored = Stored {
            bytes: std::fs::read(path).ok()?,
            name: "wallpaper".to_owned(),
            special: Some(("image/jpeg".to_owned(), vec![sides.into()])),
            cover: std::fs::read(format!("{path}.x")).ok(),
            sides: (0, 0),
            said: HOME,
            dc: HOME,
        };
        Some(self.store(stored, None).file)
    }

    pub fn document(&self, file: i64) -> Option<enums::Document> {
        match self.show(Media::of(file))? {
            enums::MessageMedia::Document(media) => media.document,
            _ => None,
        }
    }

    /// Чи це голосове або кружечок: про них кажуть, коли їх прослухали.
    pub fn is_voice(&self, media: Media) -> bool {
        let special = self.stored.get(&media.file).map(|stored| &stored.special);
        special.is_some_and(|special| {
            let round = |attribute: &enums::DocumentAttribute| {
                matches!(attribute, enums::DocumentAttribute::Video(v) if v.round_message)
            };
            special.as_ref().is_some_and(|(mime, attributes)| {
                mime.starts_with("audio/") || attributes.iter().any(round)
            })
        })
    }

    fn store(&mut self, stored: Stored, ttl: Option<i32>) -> Media {
        let file = i64::try_from(self.stored.len()).map_or(i64::MAX, |n| n.saturating_add(1000));
        self.stored.insert(file, stored);
        Media {
            ttl,
            ..Media::of(file)
        }
    }

    /// Усі посилання, які вже комусь дали, більше не діють.
    pub const fn expire(&mut self) {
        self.age = self.age.wrapping_add(1);
    }

    fn reference(&self) -> Vec<u8> {
        vec![self.age; 25]
    }

    /// Те, що піде в повідомленні.
    pub fn show(&self, media: Media) -> Option<enums::MessageMedia> {
        let photo = |photo| types::MessageMediaPhoto {
            spoiler: media.hidden,
            live_photo: false,
            photo,
            ttl_seconds: media.ttl,
            video: None,
        };
        if media.file == SPENT {
            return Some(photo(None).into());
        }
        let Stored {
            bytes,
            name,
            special,
            cover,
            sides: (w, h),
            said: dc_id,
            ..
        } = self.stored.get(&media.file)?;
        let (id, access_hash, dc_id) = (media.file, media.file, *dc_id);
        let file_reference = self.reference();
        if name.is_empty() {
            let size = |name: &str, bytes: &[u8], (w, h)| {
                let size = types::PhotoSize {
                    r#type: name.to_owned(),
                    w,
                    h,
                    size: i32::try_from(bytes.len()).ok()?,
                };
                Some(enums::PhotoSize::from(size))
            };
            let small = cover
                .as_ref()
                .and_then(|small| size("x", small, (800, 800 * h / w.max(&1))));
            let sizes = small.into_iter().chain([size("y", bytes, (*w, *h))?]);
            let shown = types::Photo {
                has_stickers: false,
                id,
                access_hash,
                file_reference,
                date: 1,
                sizes: sizes.collect(),
                video_sizes: None,
                dc_id,
            };
            return Some(photo(Some(shown.into())).into());
        }
        let file_name = name.clone();
        let plain = || {
            let name = types::DocumentAttributeFilename { file_name };
            ("application/octet-stream".to_owned(), vec![name.into()])
        };
        let (mime_type, attributes) = special.clone().unwrap_or_else(plain);
        let cover = cover.as_ref().and_then(|cover| {
            Some(types::PhotoSize {
                r#type: "m".to_owned(),
                w: 320,
                h: 180,
                size: i32::try_from(cover.len()).ok()?,
            })
        });
        let document = types::Document {
            id,
            access_hash,
            file_reference,
            date: 1,
            mime_type,
            size: i64::try_from(bytes.len()).ok()?,
            thumbs: cover.map(|cover| vec![cover.into()]),
            video_thumbs: None,
            dc_id,
            attributes,
        };
        Some(
            types::MessageMediaDocument {
                nopremium: false,
                spoiler: media.hidden,
                video: false,
                round: false,
                voice: false,
                document: Some(document.into()),
                alt_documents: None,
                video_cover: None,
                video_timestamp: None,
                ttl_seconds: media.ttl,
            }
            .into(),
        )
    }

    /// Кладе шифротекст: тепер на нього можна послатись із повідомлення.
    pub fn seal(&mut self, bytes: Vec<u8>, key_fingerprint: i32) -> Option<enums::EncryptedFile> {
        let count = i64::try_from(self.sealed.len()).ok()?;
        let id = count.saturating_add(5000);
        let size = i64::try_from(bytes.len()).ok()?;
        let sealed = Sealed {
            bytes,
            key_fingerprint,
        };
        self.sealed.insert(id, sealed);
        let file = types::EncryptedFile {
            id,
            access_hash: id,
            size,
            dc_id: HOME,
            key_fingerprint,
        };
        Some(file.into())
    }

    /// Файл, який їде з повідомленням секретного чату: сам шифротекст і чим він тут є.
    pub fn send_sealed(
        &mut self,
        file: &enums::InputEncryptedFile,
    ) -> Result<(Vec<u8>, enums::EncryptedFile), Answer> {
        let bad = || refuse(400, "MEDIA_INVALID");
        let (id, count, big, key) = match file {
            enums::InputEncryptedFile::Uploaded(f) => (f.id, f.parts, false, f.key_fingerprint),
            enums::InputEncryptedFile::BigUploaded(f) => (f.id, f.parts, true, f.key_fingerprint),
            // Повторене після обриву: файл уже тут.
            enums::InputEncryptedFile::File(f) => {
                let sealed = self.sealed.get(&f.id).ok_or_else(bad)?;
                let (bytes, key) = (sealed.bytes.clone(), sealed.key_fingerprint);
                let file = types::EncryptedFile {
                    id: f.id,
                    access_hash: f.access_hash,
                    size: i64::try_from(bytes.len()).map_err(|_| bad())?,
                    dc_id: HOME,
                    key_fingerprint: key,
                };
                return Ok((bytes, file.into()));
            }
            enums::InputEncryptedFile::Empty => return Err(bad()),
        };
        let bytes = self.collect(id, count, big)?;
        if bytes.is_empty() || bytes.len() % 16 != 0 {
            return Err(bad());
        }
        say(&format!("sealed {}", bytes.len()));
        let file = self.seal(bytes.clone(), key).ok_or_else(bad)?;
        Ok((bytes, file))
    }

    pub fn face(&mut self, chat: i64, photo: i64, bytes: Vec<u8>) {
        self.faces.insert((chat, photo), bytes);
    }

    /// Шматок файла для того, хто ввійшов у датацентрі `dc`.
    pub fn get(&self, request: &functions::upload::GetFile, dc: i32) -> Answer {
        if let enums::InputFileLocation::InputEncryptedFileLocation(l) = &request.location {
            return match self.sealed.get(&l.id) {
                Some(sealed) if l.access_hash == l.id => {
                    part(request, &sealed.bytes, &format!("-sealed {}", l.id))
                }
                _ => refuse(400, "LOCATION_INVALID"),
            };
        }
        if let enums::InputFileLocation::InputPeerPhotoFileLocation(l) = &request.location {
            let face = number(&l.peer).and_then(|chat| self.faces.get(&(chat, l.photo_id)));
            return match face {
                Some(face) if !l.big => part(request, face, "-face"),
                _ => refuse(400, "LOCATION_INVALID"),
            };
        }
        let (id, reference, thumb) = match &request.location {
            enums::InputFileLocation::InputPhotoFileLocation(l) => {
                let thumb = Some(l.thumb_size.as_str()).filter(|thumb| *thumb != "y");
                (l.id, &l.file_reference, thumb.unwrap_or_default())
            }
            enums::InputFileLocation::InputDocumentFileLocation(l) => {
                (l.id, &l.file_reference, l.thumb_size.as_str())
            }
            _ => return refuse(400, "LOCATION_INVALID"),
        };
        let Some(stored) = self.stored.get(&id) else {
            return refuse(400, "FILE_ID_INVALID");
        };
        if stored.dc != dc {
            say(&format!("moved {id} {}", stored.dc));
            return refuse(303, &format!("FILE_MIGRATE_{}", stored.dc));
        }
        if *reference != self.reference() {
            say(&format!("expired {id}"));
            return refuse(400, "FILE_REFERENCE_EXPIRED");
        }
        let whole = match (thumb, &stored.cover) {
            ("", _) => &stored.bytes,
            ("m" | "x", Some(cover)) => cover,
            _ => return refuse(400, "LOCATION_INVALID"),
        };
        part(request, whole, &format!("{thumb} {id}"))
    }

    pub fn save(&mut self, file: i64, part: i32, bytes: Vec<u8>) -> Answer {
        if bytes.is_empty() || bytes.len() > PART || !(0..8000).contains(&part) {
            return refuse(400, "FILE_PART_INVALID");
        }
        say(&format!("took {part} {}", bytes.len()));
        self.uploads.entry(file).or_default().insert(part, bytes);
        Ok(true.to_bytes())
    }

    /// Вивантажене стає файлом, якого ще ніхто не бачить: з таких складають альбом.
    pub fn upload(&mut self, media: &enums::InputMedia) -> Answer {
        let media = match self.send(media) {
            Ok(media) => media,
            Err(refusal) => return refusal,
        };
        match self.show(media) {
            Some(shown) => Ok(shown.to_bytes()),
            None => refuse(400, "MEDIA_INVALID"),
        }
    }

    /// Файл, який сервер уже має, стає частиною альбому: самого вивантаженого тут не беруть.
    pub fn attach(&self, media: &enums::InputMedia) -> Result<Media, Answer> {
        let (id, reference, hidden) = match media {
            enums::InputMedia::Photo(m) => match &m.id {
                enums::InputPhoto::Photo(photo) => (photo.id, &photo.file_reference, m.spoiler),
                enums::InputPhoto::Empty => return Err(refuse(400, "MEDIA_EMPTY")),
            },
            enums::InputMedia::Document(m) => match &m.id {
                enums::InputDocument::Document(file) => (file.id, &file.file_reference, m.spoiler),
                enums::InputDocument::Empty => return Err(refuse(400, "MEDIA_EMPTY")),
            },
            _ => return Err(refuse(400, "MEDIA_INVALID")),
        };
        if !self.stored.contains_key(&id) {
            return Err(refuse(400, "MEDIA_INVALID"));
        }
        if *reference != self.reference() {
            return Err(refuse(400, "FILE_REFERENCE_0_EXPIRED"));
        }
        Ok(Media {
            hidden,
            ..Media::of(id)
        })
    }

    /// Вивантажене стає файлом повідомлення.
    pub fn send(&mut self, media: &enums::InputMedia) -> Result<Media, Answer> {
        let bad = || refuse(400, "MEDIA_INVALID");
        let (mut special, mut cover) = (None, None);
        let hidden = match media {
            // Уже на сервері: стікер, GIF.
            enums::InputMedia::Document(m) => {
                let hidden = m.spoiler;
                return Ok(Media {
                    hidden,
                    ..self.known(&m.id)?
                });
            }
            enums::InputMedia::UploadedPhoto(m) => m.spoiler,
            enums::InputMedia::UploadedDocument(m) => m.spoiler,
            _ => false,
        };
        let (file, named, ttl) = match media {
            enums::InputMedia::UploadedPhoto(m) => (&m.file, None, m.ttl_seconds),
            enums::InputMedia::UploadedDocument(m) if m.mime_type == "audio/ogg" => {
                let voice = m.attributes.iter().find_map(|attribute| match attribute {
                    enums::DocumentAttribute::Audio(a) if a.voice => Some(a),
                    _ => None,
                });
                let (voice, attributes) = (voice.ok_or_else(bad)?, m.attributes.clone());
                special = Some((m.mime_type.clone(), attributes));
                let wave = voice.waveform.as_ref().map_or(0, Vec::len);
                let what = format!("{} {wave}", voice.duration);
                (&m.file, Some(what), m.ttl_seconds)
            }
            enums::InputMedia::UploadedDocument(m) if !m.force_file => {
                let film = m.attributes.iter().find_map(|attribute| match attribute {
                    enums::DocumentAttribute::Video(a) if a.supports_streaming => Some(a),
                    _ => None,
                });
                // Відео без цього стало б анімацією, а кружечок і так зі звуком.
                let film = film.filter(|film| m.nosound_video != film.round_message);
                let film = film.ok_or_else(bad)?;
                special = Some((m.mime_type.clone(), m.attributes.clone()));
                if let Some(enums::InputFile::File(thumb)) = &m.thumb {
                    cover = Some(self.collect(thumb.id, thumb.parts, false)?);
                }
                let cover = cover.as_ref().map_or(0, Vec::len);
                let what = format!("{}x{} {} {cover}", film.w, film.h, film.duration);
                (&m.file, Some(what), m.ttl_seconds)
            }
            enums::InputMedia::UploadedDocument(m) => {
                let name = m.attributes.iter().find_map(|attribute| match attribute {
                    enums::DocumentAttribute::Filename(name) => Some(name.file_name.clone()),
                    _ => None,
                });
                (&m.file, Some(name.ok_or_else(bad)?), None)
            }
            _ => return Err(bad()),
        };
        let (id, count, big) = match file {
            enums::InputFile::File(f) => (f.id, f.parts, false),
            enums::InputFile::Big(f) => (f.id, f.parts, true),
            enums::InputFile::StoryDocument(_) => return Err(bad()),
        };
        let bytes = self.collect(id, count, big)?;
        let what = match (&named, &special) {
            (None, _) => "photo",
            (_, None) => "file",
            (_, Some((mime, attributes))) if mime == "video/mp4" => {
                // Індекс — спереду, і в ньому немає нічого, що дописала камера.
                let has = |word: &[u8]| bytes.windows(4).any(|part| part == word);
                let plain = bytes.get(36..40) == Some(b"moov") && !has(b"udta") && !has(b"tmcd");
                let round = attributes.iter().any(|attribute| {
                    matches!(attribute, enums::DocumentAttribute::Video(a) if a.round_message)
                });
                match (plain, round) {
                    (true, false) => "video",
                    (true, true) => "round",
                    _ => "raw-video",
                }
            }
            (_, Some(_)) => "voice",
        };
        let (len, sum, ttl_said) = (bytes.len(), sum(&bytes), ttl.unwrap_or(0));
        let name = named.unwrap_or_default();
        say(&format!("media {what} {len} {sum:016x} {ttl_said} {name}"));
        let stored = Stored {
            bytes,
            name,
            special,
            cover,
            sides: (40, 30),
            said: HOME,
            dc: HOME,
        };
        let stored = self.store(stored, ttl);
        Ok(Media { hidden, ..stored })
    }

    /// Усе вивантажене під номером `id` одним файлом.
    fn collect(&mut self, id: i64, count: i32, big: bool) -> Result<Vec<u8>, Answer> {
        let parts = self.uploads.remove(&id).unwrap_or_default();
        let missing = (0..count).find(|part| !parts.contains_key(part));
        if let Some(part) = missing {
            return Err(refuse(400, &format!("FILE_PART_{part}_MISSING")));
        }
        let whole = |(part, bytes): (&i32, &Vec<u8>)| {
            part.saturating_add(1) == count || bytes.len() == PART
        };
        if !parts.iter().all(whole) {
            return Err(refuse(400, "FILE_PART_SIZE_INVALID"));
        }
        let bytes = parts.into_values().collect::<Vec<_>>().concat();
        // Великі сервер бере лише іншим запитом.
        if big != (bytes.len() > 10 << 20) {
            return Err(refuse(400, "FILE_PARTS_INVALID"));
        }
        Ok(bytes)
    }
}

/// Стільки `whole`, скільки просять; `what` — чого саме, для того, хто керує.
fn part(request: &functions::upload::GetFile, whole: &[u8], what: &str) -> Answer {
    let (from, limit) = (request.offset, i64::from(request.limit));
    let last = from.saturating_add(limit).saturating_sub(1);
    let even = from >= 0 && from % 4096 == 0 && limit > 0 && limit % 4096 == 0;
    if !even || from / MIB != last / MIB {
        return refuse(400, "LIMIT_INVALID");
    }
    let from = usize::try_from(from).unwrap_or(usize::MAX);
    let rest = whole.get(from..).unwrap_or_default();
    let limit = usize::try_from(limit).unwrap_or(0);
    let bytes = rest.get(..limit).unwrap_or(rest).to_vec();
    say(&format!("gave{what} {from} {}", bytes.len()));
    let file = types::upload::File {
        r#type: enums::storage::FileType::FileUnknown,
        mtime: 1,
        bytes,
    };
    Ok(enums::upload::File::File(file).to_bytes())
}
