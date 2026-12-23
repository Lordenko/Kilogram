//! Модель стікера: з JSON — лише те, що малюємо, з перевіреними межами. Чого Telegram у стікерах не
//! дозволяє (маски, ефекти, вирази, тексти, картинки, повторювачі, 3D, розтягнутий час), те мовчки
//! пропущено: такий стікер лишиться простішим, але не зламається.

use super::json::Json;
use super::shape::{Outline, Spot, lerp};

/// Шарів у всьому файлі.
const LAYERS: usize = 2000;
/// Ключів в однієї властивості.
const KEYS: usize = 2000;
/// Точок в одного контуру.
const POINTS: usize = 5000;
/// Кольорів у градієнта.
const COLOURS: usize = 64;

/// Те, що міняється між ключами плавно.
pub trait Blend: Clone {
    fn blend(&self, other: &Self, by: f32) -> Self;
}

impl Blend for f32 {
    fn blend(&self, other: &Self, by: f32) -> Self {
        lerp(*self, *other, by)
    }
}

impl Blend for Spot {
    fn blend(&self, other: &Self, by: f32) -> Self {
        [lerp(self[0], other[0], by), lerp(self[1], other[1], by)]
    }
}

impl Blend for Vec<f32> {
    fn blend(&self, other: &Self, by: f32) -> Self {
        let both = self.iter().zip(other);
        both.map(|(a, b)| lerp(*a, *b, by)).collect()
    }
}

impl Blend for Outline {
    fn blend(&self, other: &Self, by: f32) -> Self {
        // Контури з різною кількістю точок між собою не змішати: лишається перший.
        if self.points.len() != other.points.len() {
            return self.clone();
        }
        let both = self.points.iter().zip(&other.points);
        let mix = |(a, b): (&[Spot; 3], &[Spot; 3])| {
            [
                a[0].blend(&b[0], by),
                a[1].blend(&b[1], by),
                a[2].blend(&b[2], by),
            ]
        };
        Self {
            points: both.map(mix).collect(),
            closed: self.closed,
        }
    }
}

/// Те, що читається зі значення ключа.
pub trait Value: Blend {
    fn value(json: &Json<'_>) -> Option<Self>;
}

impl Value for f32 {
    fn value(json: &Json<'_>) -> Option<Self> {
        json.number()
    }
}

impl Value for Spot {
    fn value(json: &Json<'_>) -> Option<Self> {
        match json.list()? {
            [x, y, ..] => Some([x.number()?, y.number()?]),
            _ => None,
        }
    }
}

impl Value for Vec<f32> {
    fn value(json: &Json<'_>) -> Option<Self> {
        let list = json.list()?;
        // Колір — чотири числа на крапку й ще два на прозорість.
        if list.len() > COLOURS.saturating_mul(6) {
            return None;
        }
        list.iter().map(Json::number).collect()
    }
}

impl Value for Outline {
    fn value(json: &Json<'_>) -> Option<Self> {
        // У ключах контур загорнуто в список.
        let json = match json {
            Json::List(list) => list.first()?,
            json => json,
        };
        let part = |name| json.get(name).and_then(Json::list);
        let (at, before, after) = (part("v")?, part("i")?, part("o")?);
        if at.len() > POINTS || at.len() != before.len() || at.len() != after.len() {
            return None;
        }
        let mut points = Vec::with_capacity(at.len());
        for ((at, before), after) in at.iter().zip(before).zip(after) {
            let [x, y] = Spot::value(at)?;
            let near = |json| Spot::value(json).map(|[dx, dy]| [x + dx, y + dy]);
            points.push([near(before)?, [x, y], near(after)?]);
        }
        Some(Self {
            points,
            closed: json.is_set("c"),
        })
    }
}

/// Крива швидкості між ключами: дві середні точки кубічної кривої від (0, 0) до (1, 1).
#[derive(Clone, Copy)]
struct Ease {
    out: Spot,
    into: Spot,
}

impl Ease {
    const LINE: Self = Self {
        out: [0.0, 0.0],
        into: [1.0, 1.0],
    };

    fn read(key: &Json<'_>) -> Self {
        let point = |name, other: Spot| {
            let point = key.get(name)?;
            let [x, y] = [point.number_in("x")?, point.number_in("y")?];
            // Час назад не йде; рух може й перелетіти, але не як завгодно далеко.
            let sound = x.is_finite() && y.is_finite();
            sound
                .then_some([x.clamp(0.0, 1.0), y.clamp(-10.0, 10.0)])
                .or(Some(other))
        };
        Self {
            out: point("o", Self::LINE.out).unwrap_or(Self::LINE.out),
            into: point("i", Self::LINE.into).unwrap_or(Self::LINE.into),
        }
    }

    /// Яку частку шляху пройдено за частку часу.
    fn at(self, time: f32) -> f32 {
        let along = |a: f32, b: f32, t: f32| {
            let u = 1.0 - t;
            3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
        };
        let [[x1, y1], [x2, y2]] = [self.out, self.into];
        if x1 == y1 && x2 == y2 {
            return time;
        }
        // Час на кривій лише росте, тож ділимо навпіл: кроків стала кількість.
        let (mut low, mut high) = (0.0_f32, 1.0_f32);
        for _ in 0..16 {
            let middle = f32::midpoint(low, high);
            if along(x1, x2, middle) < time {
                low = middle;
            } else {
                high = middle;
            }
        }
        along(y1, y2, f32::midpoint(low, high))
    }
}

struct Key<T> {
    at: f32,
    from: T,
    /// Чим закінчується проміжок, якщо не початком наступного: так пишуть старі файли.
    to: Option<T>,
    ease: Ease,
    /// Значення стоїть до наступного ключа й міняється стрибком.
    hold: bool,
    /// Середні точки шляху, коли місце рухається кривою.
    bend: Option<[Spot; 2]>,
}

/// Куди йде значення і яку частку шляху вже пройшло; `None` — стоїть.
type Way<'k, T> = Option<(&'k T, f32)>;

/// Властивість: одне значення або ключі в порядку часу. Порожньою не буває.
pub struct Keys<T>(Vec<Key<T>>);

impl<T: Blend> Keys<T> {
    pub fn still(value: T) -> Self {
        Self(vec![Key {
            at: 0.0,
            from: value,
            to: None,
            ease: Ease::LINE,
            hold: true,
            bend: None,
        }])
    }

    /// Проміжок, у який потрапляє кадр: ключ, кінцеве значення й пройдена частка.
    fn spot(&self, frame: f32) -> Option<(&Key<T>, Way<'_, T>)> {
        let next = self.0.partition_point(|key| key.at <= frame);
        let Some(at) = next.checked_sub(1) else {
            return self.0.first().map(|key| (key, None));
        };
        let key = self.0.get(at)?;
        let Some(next) = self.0.get(next).filter(|_| !key.hold) else {
            return Some((key, None));
        };
        let end = key.to.as_ref().unwrap_or(&next.from);
        let long = next.at - key.at;
        let part = if long > 0.0 {
            key.ease.at((frame - key.at) / long)
        } else {
            1.0
        };
        Some((key, Some((end, part))))
    }

    pub fn at(&self, frame: f32) -> Option<T> {
        let (key, way) = self.spot(frame)?;
        Some(way.map_or_else(|| key.from.clone(), |(end, by)| key.from.blend(end, by)))
    }
}

impl Keys<Spot> {
    /// Місце, що може рухатись кривою.
    fn along(&self, frame: f32) -> Option<Spot> {
        let (key, way) = self.spot(frame)?;
        Some(match (way, key.bend) {
            (None, _) => key.from,
            (Some((end, by)), None) => key.from.blend(end, by),
            (Some((end, by)), Some([first, second])) => {
                let curve = [key.from, first, second, *end];
                super::shape::along(&curve, by.clamp(0.0, 1.0))
            }
        })
    }
}

impl<T: Value> Keys<T> {
    fn read(json: &Json<'_>) -> Option<Self> {
        let value = json.get("k")?;
        let keys = match value {
            Json::List(list) if list.first()?.get("t").is_some() => list,
            _ => return T::value(value).map(Self::still),
        };
        if keys.len() > KEYS {
            return None;
        }
        let mut read: Vec<Key<T>> = Vec::with_capacity(keys.len());
        for json in keys {
            let at = json.number_in("t")?;
            let last = read.last();
            if last.is_some_and(|last| last.at > at) {
                return None;
            }
            let from = json.get("s").and_then(T::value);
            // Останній ключ старих файлів — лише час: значення — кінець попереднього.
            let from = from.or_else(|| last.and_then(|last| last.to.clone()))?;
            let to = json.get("e").and_then(T::value);
            read.push(Key {
                at,
                bend: None,
                from,
                to,
                ease: Ease::read(json),
                hold: json.is_set("h"),
            });
        }
        Some(Self(read))
    }

    /// Властивість за назвою; немає — `other`, а зіпсована — помилка.
    fn of(json: &Json<'_>, name: &str, other: T) -> Option<Self> {
        match json.get(name) {
            None | Some(Json::Nothing) => Some(Self::still(other)),
            Some(json) => Self::read(json),
        }
    }
}

enum Place {
    Whole(Keys<Spot>),
    Split(Keys<f32>, Keys<f32>),
}

impl Place {
    fn read(json: &Json<'_>) -> Option<Self> {
        let Some(place) = json.get("p") else {
            return Some(Self::Whole(Keys::still([0.0; 2])));
        };
        if place.is_set("s") {
            let of = |name| Keys::of(place, name, 0.0);
            return Some(Self::Split(of("x")?, of("y")?));
        }
        let mut keys = Keys::<Spot>::read(place)?;
        let list = place.get("k").and_then(Json::list).unwrap_or_default();
        let ends: Vec<Spot> = keys.0.iter().skip(1).map(|key| key.from).collect();
        for ((key, json), next) in keys.0.iter_mut().zip(list).zip(ends) {
            let bend = |name| json.get(name).and_then(Spot::value);
            if let (Some([ax, ay]), Some([bx, by])) = (bend("to"), bend("ti"))
                && [ax, ay, bx, by] != [0.0; 4]
            {
                let ([x, y], [ex, ey]) = (key.from, key.to.unwrap_or(next));
                key.bend = Some([[x + ax, y + ay], [ex + bx, ey + by]]);
            }
        }
        Some(Self::Whole(keys))
    }
}

/// Місце, розмір, поворот і прозорість шару чи групи. Скосу немає: його не малює і rlottie, за якою
/// стікери перевіряють автори.
pub struct Motion {
    anchor: Keys<Spot>,
    place: Place,
    scale: Keys<Spot>,
    turn: Keys<f32>,
    opacity: Keys<f32>,
}

/// Значення [`Motion`] на кадрі.
pub struct Moved {
    pub anchor: Spot,
    pub place: Spot,
    /// Частки, а не відсотки.
    pub scale: Spot,
    /// Градуси за годинниковою.
    pub turn: f32,
    pub opacity: f32,
}

/// Відсотки — у частку від нуля до одиниці.
pub fn share(percent: f32) -> f32 {
    (percent / 100.0).clamp(0.0, 1.0)
}

impl Motion {
    fn read(json: &Json<'_>) -> Option<Self> {
        Some(Self {
            anchor: Keys::of(json, "a", [0.0; 2])?,
            place: Place::read(json)?,
            scale: Keys::of(json, "s", [100.0; 2])?,
            turn: Keys::of(json, "r", 0.0)?,
            opacity: Keys::of(json, "o", 100.0)?,
        })
    }

    pub fn at(&self, frame: f32) -> Option<Moved> {
        let place = match &self.place {
            Place::Whole(keys) => keys.along(frame)?,
            Place::Split(x, y) => [x.at(frame)?, y.at(frame)?],
        };
        let [x, y] = self.scale.at(frame)?;
        Some(Moved {
            anchor: self.anchor.at(frame)?,
            place,
            scale: [x / 100.0, y / 100.0],
            turn: self.turn.at(frame)?,
            opacity: share(self.opacity.at(frame)?),
        })
    }
}

pub enum Geometry {
    Free(Keys<Outline>),
    Ellipse {
        center: Keys<Spot>,
        size: Keys<Spot>,
    },
    Rectangle {
        center: Keys<Spot>,
        size: Keys<Spot>,
        round: Keys<f32>,
    },
}

pub enum Colour {
    /// Червоний, зелений, синій — від нуля до одиниці.
    Plain(Keys<Vec<f32>>),
    Gradient(Box<Gradient>),
}

pub struct Gradient {
    pub radial: bool,
    pub from: Keys<Spot>,
    pub to: Keys<Spot>,
    /// Скільки крапок кольору; решта чисел — крапки прозорості.
    pub colours: usize,
    pub stops: Keys<Vec<f32>>,
    /// Де осередок радіального: частка радіуса й кут від напрямку на кінець.
    pub shine: Keys<f32>,
    pub angle: Keys<f32>,
}

pub enum How {
    Fill { even: bool },
    Stroke(Box<Line>),
}

pub struct Line {
    pub width: Keys<f32>,
    pub cap: u8,
    pub join: u8,
    pub miter: f32,
    /// Штрихи й проміжки по черзі.
    pub dash: Vec<Keys<f32>>,
    pub shift: Keys<f32>,
}

pub struct Paint {
    pub colour: Colour,
    pub opacity: Keys<f32>,
    pub how: How,
}

pub struct Trim {
    pub from: Keys<f32>,
    pub to: Keys<f32>,
    pub shift: Keys<f32>,
    /// Усі контури — як один довгий, а не кожен окремо.
    pub joined: bool,
}

pub enum Item {
    Group(Vec<Self>, Motion),
    /// `true` — обходити навпаки: від цього залежать дірки й обрізання.
    Shape(Geometry, bool),
    Paint(Paint),
    Trim(Trim),
    Round(Keys<f32>),
}

/// Число з поля, що означає вибір.
fn choice(json: &Json<'_>, name: &str) -> u8 {
    let number = json.number_in(name).unwrap_or(0.0);
    (0..=9).find(|n| f32::from(*n) == number).unwrap_or(0)
}

impl Item {
    fn list(json: &Json<'_>) -> Option<Vec<Self>> {
        let mut items = Vec::new();
        for item in json.list()?.iter().filter(|item| !item.is_set("hd")) {
            Self::read(item, &mut items)?;
        }
        Some(items)
    }

    /// Чого не малюємо, того в списку не буде.
    fn read(json: &Json<'_>, into: &mut Vec<Self>) -> Option<()> {
        into.push(match json.get("ty")?.text()? {
            b"gr" => {
                let items = json.get("it")?;
                let moves = |item: &&Json<'_>| {
                    item.get("ty").and_then(Json::text) == Some(b"tr".as_slice())
                };
                let motion = items.list()?.iter().find(moves);
                let motion = motion.map_or_else(|| Motion::read(&Json::Nothing), Motion::read);
                Self::Group(Self::list(items)?, motion?)
            }
            kind @ (b"sh" | b"el" | b"rc") => {
                let spot = |name| Keys::of(json, name, [0.0; 2]);
                let geometry = match kind {
                    b"sh" => Geometry::Free(Keys::read(json.get("ks")?)?),
                    b"el" => Geometry::Ellipse {
                        center: spot("p")?,
                        size: spot("s")?,
                    },
                    _ => Geometry::Rectangle {
                        center: spot("p")?,
                        size: spot("s")?,
                        round: Keys::of(json, "r", 0.0)?,
                    },
                };
                Self::Shape(geometry, choice(json, "d") == 3)
            }
            kind @ (b"fl" | b"st" | b"gf" | b"gs") => {
                let colour = if matches!(kind, b"fl" | b"st") {
                    Colour::Plain(Keys::read(json.get("c")?)?)
                } else {
                    Colour::Gradient(Box::new(Gradient::read(json)?))
                };
                let how = if matches!(kind, b"fl" | b"gf") {
                    How::Fill {
                        even: choice(json, "r") == 2,
                    }
                } else {
                    How::Stroke(Box::new(Line::read(json)?))
                };
                Self::Paint(Paint {
                    colour,
                    opacity: Keys::of(json, "o", 100.0)?,
                    how,
                })
            }
            b"tm" => Self::Trim(Trim {
                from: Keys::of(json, "s", 0.0)?,
                to: Keys::of(json, "e", 100.0)?,
                shift: Keys::of(json, "o", 0.0)?,
                joined: choice(json, "m") == 2,
            }),
            b"rd" => Self::Round(Keys::of(json, "r", 0.0)?),
            _ => return Some(()),
        });
        Some(())
    }
}

impl Gradient {
    fn read(json: &Json<'_>) -> Option<Self> {
        let colours = json.get("g")?;
        let count = colours.number_in("p")?;
        let count = (1..=COLOURS).find(|n| u16::try_from(*n).is_ok_and(|n| f32::from(n) == count));
        Some(Self {
            radial: choice(json, "t") == 2,
            from: Keys::of(json, "s", [0.0; 2])?,
            to: Keys::of(json, "e", [0.0; 2])?,
            colours: count?,
            stops: Keys::read(colours.get("k")?)?,
            shine: Keys::of(json, "h", 0.0)?,
            angle: Keys::of(json, "a", 0.0)?,
        })
    }
}

impl Line {
    fn read(json: &Json<'_>) -> Option<Self> {
        let mut dash = Vec::new();
        let mut shift = Keys::still(0.0);
        let parts = json.get("d").and_then(Json::list).unwrap_or_default();
        for part in parts.iter().take(8) {
            let value = Keys::read(part.get("v")?)?;
            match part.get("n")?.text()? {
                b"o" => shift = value,
                _ => dash.push(value),
            }
        }
        Some(Self {
            width: Keys::of(json, "w", 0.0)?,
            cap: choice(json, "lc"),
            join: choice(json, "lj"),
            miter: json.number_in("ml").unwrap_or(4.0).clamp(1.0, 100.0),
            dash,
            shift,
        })
    }
}

/// За чим показується шар: сам попередній не малюється.
#[derive(Clone, Copy)]
pub struct Matte {
    /// За яскравістю, а не за прозорістю.
    pub luma: bool,
    pub inverted: bool,
}

pub enum What {
    Nothing,
    Shapes(Vec<Item>),
    /// Номер вкладеної сцени і її розмір.
    Scene {
        scene: usize,
        size: Spot,
    },
}

pub struct Layer {
    /// Місце шару, за яким цей рухається.
    pub parent: Option<usize>,
    pub first: f32,
    pub last: f32,
    /// Початок і розтягнення часу вкладеної сцени.
    pub start: f32,
    pub stretch: f32,
    pub motion: Motion,
    pub matte: Option<Matte>,
    /// Лише показує, де видно інший.
    pub cover: bool,
    pub what: What,
}

/// Стікер: сцени (остання — головна) і час.
pub struct Model {
    pub scenes: Vec<Vec<Layer>>,
    pub size: Spot,
    pub first: f32,
    pub last: f32,
    pub rate: f32,
}

impl Model {
    pub fn read(json: &Json<'_>) -> Option<Self> {
        let assets = json.get("assets").and_then(Json::list).unwrap_or_default();
        // Картинки серед них — без шарів: Telegram їх не дозволяє, і в нас вони не малюються.
        let scenes = assets.iter().filter(|asset| asset.get("layers").is_some());
        let scenes: Vec<&Json<'_>> = scenes.collect();
        let mut left = LAYERS;
        let mut names = Vec::with_capacity(scenes.len());
        for scene in &scenes {
            names.push(scene.get("id")?.text()?);
        }
        let mut read = Vec::with_capacity(scenes.len().saturating_add(1));
        for scene in scenes.into_iter().chain([json]) {
            read.push(Self::scene(scene.get("layers")?, &names, &mut left)?);
        }
        Some(Self {
            scenes: read,
            size: [json.number_in("w")?, json.number_in("h")?],
            first: json.number_in("ip")?,
            last: json.number_in("op")?,
            rate: json.number_in("fr")?,
        })
    }

    fn scene(json: &Json<'_>, names: &[&[u8]], left: &mut usize) -> Option<Vec<Layer>> {
        let list = json.list()?;
        *left = left.checked_sub(list.len())?;
        let numbers: Vec<Option<f32>> = list.iter().map(|layer| layer.number_in("ind")).collect();
        let layer = |json| Layer::read(json, &numbers, names);
        list.iter().map(layer).collect()
    }
}

impl Layer {
    fn read(json: &Json<'_>, numbers: &[Option<f32>], names: &[&[u8]]) -> Option<Self> {
        let nothing = Json::Nothing;
        let parent = json.number_in("parent");
        let parent = parent.and_then(|parent| numbers.iter().position(|n| *n == Some(parent)));
        let what = match choice(json, "ty") {
            _ if json.is_set("hd") => What::Nothing,
            4 => What::Shapes(Item::list(json.get("shapes")?)?),
            0 => {
                let name = json.get("refId")?.text()?;
                What::Scene {
                    scene: names.iter().position(|other| *other == name)?,
                    size: [json.number_in("w")?, json.number_in("h")?],
                }
            }
            _ => What::Nothing,
        };
        let matte = match choice(json, "tt") {
            0 => None,
            kind => Some(Matte {
                luma: kind > 2,
                inverted: kind == 2 || kind == 4,
            }),
        };
        let stretch = json.number_in("sr").unwrap_or(1.0);
        Some(Self {
            parent,
            first: json.number_in("ip")?,
            last: json.number_in("op")?,
            start: json.number_in("st").unwrap_or(0.0),
            stretch: if stretch > 0.01 { stretch } else { 1.0 },
            motion: Motion::read(json.get("ks").unwrap_or(&nothing))?,
            matte,
            cover: json.is_set("td"),
            what,
        })
    }
}
