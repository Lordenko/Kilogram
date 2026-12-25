//! Вигляд чату й рух: хто в мережі, тема й шпалери чату, що людина вже побачила і чи рухатись
//! екрану взагалі (`ARCHITECTURE.md` §1.20).
//!
//! Кольори теми приходять від сервера чи співрозмовника, тож тут вони лише числа: чи видно на них
//! текст, вирішує екран. Візерунок шпалер — завжди наш: чужого файла ніхто не розбирає
//! (інваріант 10), а фото шпалер іде дорогою картинок.

use crate::chats::{TINY_MAX, many, put_count};
use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Скільки людей названо за раз.
pub const PRESENCE_MAX: usize = 256;
/// Скільки тем чатів і скільки шпалер показує вибір.
pub const OUTFITS_MAX: usize = 64;
/// Найдовше емодзі теми, байтів.
pub const THEME_NAME_MAX: usize = 64;
/// Кольорів у шпалерах і в бульбашці.
pub const COLORS_MAX: usize = 4;
/// Найдовший запис вигляду чату: [`Scene::pack`].
pub const SCENE_MAX: usize = 3 * TINY_MAX + THEME_NAME_MAX + 256;

/// Найбільше фото шпалер: приходить воно одним кадром.
pub const WALL_PHOTO_MAX: usize = 960 * 1024;

const MOTION: u16 = 0x90;
const SEEN: u16 = 0x91;
const OUTFITS: u16 = 0x92;
const WEAR: u16 = 0x93;
const HANG: u16 = 0x94;
const PHOTO: u16 = 0x95;

const MOTION_IS: u16 = 0x190;
const CALM: u16 = 0x191;
const PRESENCE: u16 = 0x192;
const CROWD: u16 = 0x193;
const SCENE: u16 = 0x194;
const OUTFITS_ARE: u16 = 0x195;
const ME: u16 = 0x196;
const PHOTO_IS: u16 = 0x197;

/// Що людина вимкнула (F445). Число лежить у сховищі, тож біти сталі.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Motion {
    off: u8,
}

/// Біти [`Motion`]: ввімкнений біт — руху немає.
pub mod motion_off {
    /// Нічого не рухається, хоч би що сказали решта.
    pub const ALL: u8 = 1;
    /// Стікери.
    pub const STICKERS: u8 = 1 << 1;
    /// Емодзі: реакції, що летять, і ті, що на весь чат.
    pub const EMOJI: u8 = 1 << 2;
    /// Чат: переходи, поява, зникнення.
    pub const CHAT: u8 = 1 << 3;
    /// Дзвінки.
    pub const CALLS: u8 = 1 << 4;

    pub(super) const KNOWN: u8 = ALL | STICKERS | EMOJI | CHAT | CALLS;
}

impl Motion {
    /// `None` — біта, якого немає.
    #[must_use]
    pub const fn new(off: u8) -> Option<Self> {
        if off & !motion_off::KNOWN == 0 {
            Some(Self { off })
        } else {
            None
        }
    }

    /// Біти [`motion_off`].
    #[must_use]
    pub const fn off(self) -> u8 {
        self.off
    }
}

/// Коли людину бачили в мережі. Сервер каже або час, або лише «недавно»: так вона вибрала в
/// приватності.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    /// Невідомо чи дуже давно.
    #[default]
    Unknown,
    /// У мережі; нового слова не буде — до цього часу, Unix.
    Online(i32),
    /// Пішла о цій порі, Unix.
    Offline(i32),
    /// Недавно.
    Recently,
    /// Цього тижня.
    Week,
    /// Цього місяця.
    Month,
}

impl Presence {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        match (r.u8()?, r.i32()?) {
            (0, 0) => Ok(Self::Unknown),
            (1, until) => Ok(Self::Online(until)),
            (2, at) => Ok(Self::Offline(at)),
            (3, 0) => Ok(Self::Recently),
            (4, 0) => Ok(Self::Week),
            (5, 0) => Ok(Self::Month),
            _ => Err(WireError::Value),
        }
    }

    fn write(self, body: &mut Vec<u8>) {
        let (kind, at) = match self {
            Self::Unknown => (0, 0),
            Self::Online(until) => (1, until),
            Self::Offline(at) => (2, at),
            Self::Recently => (3, 0),
            Self::Week => (4, 0),
            Self::Month => (5, 0),
        };
        body.push(kind);
        body.extend(at.to_le_bytes());
    }
}

/// Шпалери чату.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Wall {
    /// Номер; 0 — їх у переліку немає, лише кольори.
    pub id: i64,
    /// Кольори тла, RGB: від жодного до [`COLORS_MAX`]. Два — перехід, три й чотири — плями.
    pub colors: Vec<u32>,
    /// Куди йде перехід, градусів; кратне 45.
    pub turn: u16,
    /// Сила візерунка, від −100 до 100; від'ємна — темне тло, світлий візерунок.
    pub depth: i8,
    /// Чи є візерунок.
    pub pattern: bool,
    /// Чи це фото: просити його — за чатом чи номером, як решту картинок.
    pub photo: bool,
    /// Для темної теми.
    pub dark: bool,
    /// Фото розмите.
    pub blur: bool,
    /// Мініатюра фото, доки самого немає.
    pub tiny: Vec<u8>,
}

impl Wall {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let id = r.i64()?;
        let colors = read_colors(r)?;
        let (turn, depth) = (r.u16()?, r.u8()?.cast_signed());
        if turn >= 360 || !turn.is_multiple_of(45) || !(-100..=100).contains(&depth) {
            return Err(WireError::Value);
        }
        Ok(Self {
            id,
            colors,
            turn,
            depth,
            pattern: r.bool()?,
            photo: r.bool()?,
            dark: r.bool()?,
            blur: r.bool()?,
            tiny: r.bytes(TINY_MAX)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        write_colors(body, &self.colors)?;
        if self.turn >= 360 || !self.turn.is_multiple_of(45) || !(-100..=100).contains(&self.depth)
        {
            return Err(WireError::Value);
        }
        body.extend(self.turn.to_le_bytes());
        body.push(self.depth.cast_unsigned());
        body.extend([self.pattern, self.photo, self.dark, self.blur].map(u8::from));
        put_bytes(body, &self.tiny, TINY_MAX)
    }
}

/// Тема чату на світлому чи на темному тлі.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Paint {
    /// Акцент, RGB.
    pub accent: u32,
    /// Своя бульбашка, RGB: від жодного кольору до [`COLORS_MAX`].
    pub bubble: Vec<u32>,
    /// Шпалери.
    pub wall: Wall,
}

impl Paint {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            accent: color(r.u32()?)?,
            bubble: read_colors(r)?,
            wall: Wall::read(r)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(color(self.accent)?.to_le_bytes());
        write_colors(body, &self.bubble)?;
        self.wall.write(body)
    }
}

/// Тема чату: її називають емодзі.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ChatTheme {
    /// Емодзі, за яким її впізнають усі застосунки.
    pub emoji: String,
    /// На світлому.
    pub light: Paint,
    /// На темному.
    pub dark: Paint,
}

impl ChatTheme {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            emoji: r.string(THEME_NAME_MAX)?,
            light: Paint::read(r)?,
            dark: Paint::read(r)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        put_text(body, &self.emoji, THEME_NAME_MAX)?;
        self.light.write(body)?;
        self.dark.write(body)
    }
}

/// Вигляд одного чату. Порожній — як у застосунку.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Scene {
    /// Тема.
    pub theme: Option<ChatTheme>,
    /// Шпалери: вони важливіші за шпалери теми.
    pub wall: Option<Wall>,
    /// Шпалери поставив співрозмовник для обох.
    pub theirs: bool,
}

/// Версія запису [`Scene::pack`].
const PACKED: u8 = 1;

impl Scene {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let theme = r.bool()?.then(|| ChatTheme::read(r)).transpose()?;
        let wall = r.bool()?.then(|| Wall::read(r)).transpose()?;
        Ok(Self {
            theme,
            wall,
            theirs: r.bool()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.push(self.theme.is_some().into());
        if let Some(theme) = &self.theme {
            theme.write(body)?;
        }
        body.push(self.wall.is_some().into());
        if let Some(wall) = &self.wall {
            wall.write(body)?;
        }
        body.push(self.theirs.into());
        Ok(())
    }

    /// Запис для бази; звичайний вигляд — порожній.
    ///
    /// # Errors
    /// [`WireError`]: такого вигляду не буває.
    pub fn pack(&self) -> Result<Vec<u8>, WireError> {
        if *self == Self::default() {
            return Ok(Vec::new());
        }
        let mut body = vec![PACKED];
        self.write(&mut body)?;
        Ok(body)
    }

    /// Із запису [`Self::pack`]. Чужа версія чи зіпсований — звичайний вигляд.
    #[must_use]
    pub fn unpack(bytes: &[u8]) -> Self {
        let Some((&PACKED, body)) = bytes.split_first() else {
            return Self::default();
        };
        let mut r = Reader::new(body);
        match (Self::read(&mut r), r.end()) {
            (Ok(scene), Ok(())) => scene,
            _ => Self::default(),
        }
    }
}

/// Старший байт — не колір: інакше одне значення мало б кілька записів.
const fn color(rgb: u32) -> Result<u32, WireError> {
    if rgb >> 24 == 0 {
        Ok(rgb)
    } else {
        Err(WireError::Value)
    }
}

fn read_colors(r: &mut Reader<'_>) -> Result<Vec<u32>, WireError> {
    let count = usize::from(r.u8()?);
    if count > COLORS_MAX {
        return Err(WireError::Length);
    }
    (0..count).map(|_| color(r.u32()?)).collect()
}

fn write_colors(body: &mut Vec<u8>, colors: &[u32]) -> Result<(), WireError> {
    let count = u8::try_from(colors.len()).map_err(|_| WireError::Length)?;
    if colors.len() > COLORS_MAX {
        return Err(WireError::Length);
    }
    body.push(count);
    for one in colors {
        body.extend(color(*one)?.to_le_bytes());
    }
    Ok(())
}

/// З чого вибирати вигляд чату.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wearing {
    /// Ще завантажується.
    Loading,
    /// Ось перелік.
    Here,
    /// Не вийшло.
    Failed,
}

const WEARINGS: [Wearing; 3] = [Wearing::Loading, Wearing::Here, Wearing::Failed];

/// Чого UI хоче.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SceneAsk<'a> {
    /// Змінити, що рухається. Відповідь — [`SceneNews::Motion`].
    Motion(Motion),
    /// Згадку чи реакцію в повідомленні видно людині.
    Seen {
        /// Чат.
        chat: i64,
        /// Номер.
        id: i64,
    },
    /// Назвати теми й шпалери. Відповідь — [`SceneNews::Outfits`].
    Outfits,
    /// Вдягнути чат у тему; порожня — зняти.
    Wear {
        /// Чат.
        chat: i64,
        /// Емодзі теми.
        emoji: &'a str,
    },
    /// Поставити чату шпалери з переліку.
    Hang {
        /// Чат.
        chat: i64,
        /// Номер; 0 — зняти.
        wall: i64,
        /// І співрозмовнику.
        both: bool,
    },
    /// Дати фото шпалер. Відповідь — [`SceneNews::Photo`]; не вийшло — її немає.
    Photo {
        /// Номер: чужого, якого ядро не показувало, воно не знає.
        wall: i64,
    },
}

/// Що ядро каже.
#[derive(Clone, PartialEq, Eq)]
pub enum SceneNews {
    /// Що людина вимкнула. Лише екрану відкритого профілю.
    Motion(Motion),
    /// Чи просить система менше руху. Будь-якому екрану.
    Calm(bool),
    /// Коли бачили цих людей. Хто не названий, про того нового немає.
    Presence(Vec<(i64, Presence)>),
    /// Скільки учасників групи в мережі: скільки їх усього, каже картка.
    Crowd {
        /// Чат.
        chat: i64,
        /// Скільки; 0 — невідомо.
        online: u32,
    },
    /// Вигляд чату.
    Scene {
        /// Чат.
        chat: i64,
        /// Який.
        scene: Box<Scene>,
    },
    /// З чого вибирати.
    Outfits {
        /// Чи вже є.
        state: Wearing,
        /// Теми.
        themes: Vec<ChatTheme>,
        /// Шпалери.
        walls: Vec<Wall>,
    },
    /// Хто ми в цьому акаунті.
    Me {
        /// Номер: під ним просять і фото.
        chat: i64,
        /// Номер фото; 0 — немає.
        photo: i64,
    },
    /// Фото шпалер, стиснуте: розбирає його міст.
    Photo {
        /// Номер шпалер.
        wall: i64,
        /// Саме фото, до [`WALL_PHOTO_MAX`].
        data: Vec<u8>,
    },
}

impl<'a> SceneAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Motion(_) => MOTION,
            Self::Seen { .. } => SEEN,
            Self::Outfits => OUTFITS,
            Self::Wear { .. } => WEAR,
            Self::Hang { .. } => HANG,
            Self::Photo { .. } => PHOTO,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            MOTION => Some(1),
            SEEN => Some(16),
            PHOTO => Some(8),
            OUTFITS => Some(0),
            WEAR => Some(8 + THEME_NAME_MAX),
            HANG => Some(17),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            MOTION => Self::Motion(Motion::new(r.u8()?).ok_or(WireError::Value)?),
            SEEN => Self::Seen {
                chat: r.i64()?,
                id: r.i64()?,
            },
            OUTFITS => Self::Outfits,
            WEAR => {
                let (chat, emoji) = (r.i64()?, r.text()?);
                if emoji.len() > THEME_NAME_MAX {
                    return Err(WireError::Length);
                }
                Self::Wear { chat, emoji }
            }
            HANG => Self::Hang {
                chat: r.i64()?,
                wall: r.i64()?,
                both: r.bool()?,
            },
            PHOTO => Self::Photo { wall: r.i64()? },
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Motion(motion) => body.push(motion.off),
            Self::Seen { chat, id } => {
                body.extend(chat.to_le_bytes());
                body.extend(id.to_le_bytes());
            }
            Self::Outfits => {}
            Self::Wear { chat, emoji } => {
                if emoji.len() > THEME_NAME_MAX {
                    return Err(WireError::Length);
                }
                body.extend(chat.to_le_bytes());
                body.extend_from_slice(emoji.as_bytes());
            }
            Self::Hang { chat, wall, both } => {
                body.extend(chat.to_le_bytes());
                body.extend(wall.to_le_bytes());
                body.push(both.into());
            }
            Self::Photo { wall } => body.extend(wall.to_le_bytes()),
        }
        Ok(())
    }
}

/// Найдовше тіло переліку тем і шпалер.
const OUTFITS_LEN: usize = {
    let wall = 8 + 1 + 4 * COLORS_MAX + 2 + 1 + 4 + 2 + TINY_MAX;
    let paint = 4 + 1 + 4 * COLORS_MAX + wall;
    1 + 4 + OUTFITS_MAX * (2 + THEME_NAME_MAX + 2 * paint) + 4 + OUTFITS_MAX * wall
};
const _: () = assert!(OUTFITS_LEN <= crate::frame::MAX_BODY);

impl SceneNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Motion(_) => MOTION_IS,
            Self::Calm(_) => CALM,
            Self::Presence(_) => PRESENCE,
            Self::Crowd { .. } => CROWD,
            Self::Scene { .. } => SCENE,
            Self::Outfits { .. } => OUTFITS_ARE,
            Self::Me { .. } => ME,
            Self::Photo { .. } => PHOTO_IS,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            MOTION_IS | CALM => Some(1),
            PRESENCE => Some(4 + 13 * PRESENCE_MAX),
            CROWD => Some(12),
            ME => Some(16),
            PHOTO_IS => Some(8 + WALL_PHOTO_MAX),
            SCENE => Some(8 + SCENE_MAX),
            OUTFITS_ARE => Some(OUTFITS_LEN),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            MOTION_IS => Self::Motion(Motion::new(r.u8()?).ok_or(WireError::Value)?),
            CALM => Self::Calm(r.bool()?),
            PRESENCE => Self::Presence(few(r, PRESENCE_MAX, |r| {
                Ok((r.i64()?, Presence::read(r)?))
            })?),
            CROWD => Self::Crowd {
                chat: r.i64()?,
                online: r.u32()?,
            },
            SCENE => Self::Scene {
                chat: r.i64()?,
                scene: Box::new(Scene::read(r)?),
            },
            OUTFITS_ARE => Self::Outfits {
                state: by_code(&WEARINGS, r.u8()?)?,
                themes: few(r, OUTFITS_MAX, ChatTheme::read)?,
                walls: few(r, OUTFITS_MAX, Wall::read)?,
            },
            ME => Self::Me {
                chat: r.i64()?,
                photo: r.i64()?,
            },
            PHOTO_IS => Self::Photo {
                wall: r.i64()?,
                data: r.rest().to_vec(),
            },
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Motion(motion) => body.push(motion.off),
            Self::Calm(calm) => body.push((*calm).into()),
            Self::Presence(all) => {
                put_few(body, all.len(), PRESENCE_MAX)?;
                for (user, presence) in all {
                    body.extend(user.to_le_bytes());
                    presence.write(body);
                }
            }
            Self::Crowd { chat, online } => {
                body.extend(chat.to_le_bytes());
                body.extend(online.to_le_bytes());
            }
            Self::Scene { chat, scene } => {
                body.extend(chat.to_le_bytes());
                scene.write(body)?;
            }
            Self::Outfits {
                state,
                themes,
                walls,
            } => {
                body.push(code(&WEARINGS, state)?);
                put_few(body, themes.len(), OUTFITS_MAX)?;
                themes.iter().try_for_each(|theme| theme.write(body))?;
                put_few(body, walls.len(), OUTFITS_MAX)?;
                walls.iter().try_for_each(|wall| wall.write(body))?;
            }
            Self::Me { chat, photo } => {
                body.extend(chat.to_le_bytes());
                body.extend(photo.to_le_bytes());
            }
            Self::Photo { wall, data } => {
                body.extend(wall.to_le_bytes());
                body.extend_from_slice(data);
            }
        }
        Ok(())
    }
}

fn few<T>(
    r: &mut Reader<'_>,
    max: usize,
    one: impl Fn(&mut Reader<'_>) -> Result<T, WireError>,
) -> Result<Vec<T>, WireError> {
    let all = many(r, one)?;
    if all.len() > max {
        return Err(WireError::Length);
    }
    Ok(all)
}

fn put_few(body: &mut Vec<u8>, count: usize, max: usize) -> Result<(), WireError> {
    if count > max {
        return Err(WireError::Length);
    }
    put_count(body, count)
}

/// Приклади для тестів схеми: сусідні поля різні, тож переставлені місцями вони не зійшлися б.
#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<SceneAsk<'static>> {
        vec![
            SceneAsk::Motion(Motion::default()),
            SceneAsk::Motion(Motion::new(motion_off::KNOWN).unwrap()),
            SceneAsk::Seen { chat: -7, id: 9 },
            SceneAsk::Outfits,
            SceneAsk::Wear {
                chat: 42,
                emoji: "🐥",
            },
            SceneAsk::Wear {
                chat: 42,
                emoji: "",
            },
            SceneAsk::Hang {
                chat: 42,
                wall: 77,
                both: true,
            },
            SceneAsk::Photo { wall: 77 },
        ]
    }

    pub(super) fn wall() -> Wall {
        Wall {
            id: 77,
            colors: vec![0x11_2233, 0x44_5566, 0x77_8899],
            turn: 315,
            depth: -40,
            pattern: true,
            photo: false,
            dark: true,
            blur: false,
            tiny: vec![1, 2, 3],
        }
    }

    pub(super) fn theme() -> ChatTheme {
        ChatTheme {
            emoji: "🐥".to_owned(),
            light: Paint {
                accent: 0xff_8800,
                bubble: vec![1, 2, 3, 4],
                wall: wall(),
            },
            dark: Paint {
                accent: 0x00_88ff,
                bubble: Vec::new(),
                wall: Wall::default(),
            },
        }
    }

    pub(crate) fn news() -> Vec<SceneNews> {
        let seen = [
            Presence::Unknown,
            Presence::Online(1_900_000_000),
            Presence::Offline(1_800_000_000),
            Presence::Recently,
            Presence::Week,
            Presence::Month,
        ];
        let mut all = vec![
            SceneNews::Motion(Motion::new(motion_off::CHAT).unwrap()),
            SceneNews::Calm(true),
            SceneNews::Presence(Vec::new()),
            SceneNews::Presence((1..).zip(seen).collect()),
            SceneNews::Crowd {
                chat: -7,
                online: 34,
            },
            SceneNews::Photo {
                wall: 77,
                data: vec![0xff, 0xd8, 0xff],
            },
            SceneNews::Me {
                chat: 42,
                photo: 0x0102_0304_0506,
            },
        ];
        for (theme, wall) in [
            (None, None),
            (Some(theme()), None),
            (Some(theme()), Some(wall())),
        ] {
            let scene = Scene {
                theirs: wall.is_some(),
                theme,
                wall,
            };
            let scene = Box::new(scene);
            all.push(SceneNews::Scene { chat: 42, scene });
        }
        all.extend(WEARINGS.map(|state| SceneNews::Outfits {
            state,
            themes: vec![theme()],
            walls: vec![wall(), Wall::default()],
        }));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::samples::{theme, wall};
    use super::*;

    #[test]
    fn a_kept_scene_comes_back_and_a_broken_one_is_plain() {
        let scene = Scene {
            theme: Some(theme()),
            wall: Some(wall()),
            theirs: true,
        };
        let mut packed = scene.pack().unwrap();
        assert!(packed.len() <= SCENE_MAX);
        assert!(Scene::unpack(&packed) == scene);
        packed.push(0);
        assert!(Scene::unpack(&packed) == Scene::default());
        packed.truncate(9);
        assert!(Scene::unpack(&packed) == Scene::default());
        assert!(Scene::default().pack().unwrap().is_empty());
        assert!(Scene::unpack(&[]) == Scene::default());
        assert!(Scene::unpack(&[9, 0, 0, 0]) == Scene::default());
    }

    #[test]
    fn colors_angles_and_switches_have_bounds() {
        let write = |wall: &Wall| wall.write(&mut Vec::new());
        assert!(write(&wall()).is_ok());
        let bad = [
            Wall {
                colors: vec![0x0100_0000],
                ..wall()
            },
            Wall {
                colors: vec![0; COLORS_MAX + 1],
                ..wall()
            },
            Wall { turn: 44, ..wall() },
            Wall {
                turn: 360,
                ..wall()
            },
            Wall {
                depth: 101,
                ..wall()
            },
            Wall {
                tiny: vec![0; TINY_MAX + 1],
                ..wall()
            },
        ];
        assert!(bad.iter().all(|wall| write(wall).is_err()));
        assert!(Motion::new(motion_off::KNOWN + 1).is_none());
        let many = SceneNews::Presence(vec![(1, Presence::Unknown); PRESENCE_MAX + 1]);
        assert!(many.write(&mut Vec::new()).is_err());
        let long = "x".repeat(THEME_NAME_MAX + 1);
        let wear = SceneAsk::Wear {
            chat: 1,
            emoji: &long,
        };
        assert!(wear.write(&mut Vec::new()).is_err());
    }
}
