//! Контури: довжина, обрізання, округлення. Усе — кубічні криві в координатах групи.

/// Точка.
pub type Spot = [f32; 2];
type Curve = [Spot; 4];

/// Чверть кола однією кривою: відстань до середніх точок у частках радіуса.
const ARC: f32 = 0.551_915;
/// На скільки відрізків ділиться крива, коли міряємо довжину.
const STEPS: u8 = 12;

pub fn lerp(a: f32, b: f32, by: f32) -> f32 {
    (b - a).mul_add(by, a)
}

fn between(a: Spot, b: Spot, by: f32) -> Spot {
    [lerp(a[0], b[0], by), lerp(a[1], b[1], by)]
}

fn far(a: Spot, b: Spot) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// Ділить криву на частці `by`.
fn split([a, b, c, d]: Curve, by: f32) -> [Curve; 2] {
    let (ab, bc, cd) = (between(a, b, by), between(b, c, by), between(c, d, by));
    let (abc, bcd) = (between(ab, bc, by), between(bc, cd, by));
    let middle = between(abc, bcd, by);
    [[a, ab, abc, middle], [middle, bcd, cd, d]]
}

/// Довжина від початку кривої до кожної з точок поділу.
fn lengths(curve: &Curve) -> [f32; STEPS as usize] {
    let mut sum = 0.0;
    let mut last = curve[0];
    let mut step = 0_u8;
    [(); STEPS as usize].map(|()| {
        step = step.saturating_add(1);
        let [_, [next, ..]] = split(*curve, f32::from(step) / f32::from(STEPS));
        sum += far(last, next);
        last = next;
        sum
    })
}

fn long(lengths: &[f32]) -> f32 {
    lengths.last().copied().unwrap_or(0.0)
}

/// На якій частці кривої пройдено стільки довжини.
fn part(lengths: &[f32], wanted: f32) -> f32 {
    let mut before = 0.0;
    let mut step = 0.0;
    for length in lengths {
        if *length >= wanted {
            let inside = (wanted - before) / (length - before).max(f32::MIN_POSITIVE);
            return ((step + inside.clamp(0.0, 1.0)) / f32::from(STEPS)).clamp(0.0, 1.0);
        }
        before = *length;
        step += 1.0;
    }
    1.0
}

/// Точка кривої на частці її довжини.
pub fn along(curve: &Curve, by: f32) -> Spot {
    let lengths = lengths(curve);
    let [_, [at, ..]] = split(*curve, part(&lengths, long(&lengths) * by));
    at
}

/// Контур: у кожної точки — середня точка кривої до неї, вона сама й середня точка кривої після.
#[derive(Clone, Default)]
pub struct Outline {
    pub points: Vec<[Spot; 3]>,
    pub closed: bool,
}

impl Outline {
    pub fn curves(&self) -> impl Iterator<Item = Curve> {
        let next = self.points.iter().cycle().skip(1);
        let last = usize::from(!self.closed);
        let both = self.points.iter().zip(next);
        both.take(self.points.len().saturating_sub(last))
            .map(|([_, from, after], [before, to, _])| [*from, *after, *before, *to])
    }

    fn open(curves: &[Curve]) -> Self {
        let mut points = Vec::with_capacity(curves.len().saturating_add(1));
        let mut before = curves.first().map(|curve| curve[0]);
        for [from, after, next, _] in curves {
            points.push([before.unwrap_or(*from), *from, *after]);
            before = Some(*next);
        }
        if let (Some([.., end]), Some(before)) = (curves.last(), before) {
            points.push([before, *end, *end]);
        }
        Self {
            points,
            closed: false,
        }
    }

    pub fn reverse(&mut self) {
        self.points.reverse();
        for [before, _, after] in &mut self.points {
            std::mem::swap(before, after);
        }
    }

    pub fn ellipse([x, y]: Spot, [w, h]: Spot) -> Self {
        let (w, h) = (w / 2.0, h / 2.0);
        let (dx, dy) = (w * ARC, h * ARC);
        Self {
            points: vec![
                [[x - dx, y - h], [x, y - h], [x + dx, y - h]],
                [[x + w, y - dy], [x + w, y], [x + w, y + dy]],
                [[x + dx, y + h], [x, y + h], [x - dx, y + h]],
                [[x - w, y + dy], [x - w, y], [x - w, y - dy]],
            ],
            closed: true,
        }
    }

    pub fn rectangle([x, y]: Spot, [w, h]: Spot, round: f32) -> Self {
        let (w, h) = (w / 2.0, h / 2.0);
        let corners = [
            [x + w, y - h],
            [x + w, y + h],
            [x - w, y + h],
            [x - w, y - h],
        ];
        let sharp = Self {
            points: corners.map(|corner| [corner; 3]).to_vec(),
            closed: true,
        };
        sharp.rounded(round)
    }

    /// Округлює гострі кути; решту не чіпає.
    pub fn rounded(self, radius: f32) -> Self {
        if radius <= 0.0 {
            return self;
        }
        let all = &self.points;
        let before = all.iter().cycle().skip(all.len().saturating_sub(1));
        let after = all.iter().cycle().skip(1);
        let mut points = Vec::with_capacity(all.len().saturating_mul(2));
        for (number, ((point, before), after)) in all.iter().zip(before).zip(after).enumerate() {
            let [into, at, out] = *point;
            let edge = number == 0 || number.saturating_add(1) == all.len();
            if into != at || out != at || (edge && !self.closed) {
                points.push(*point);
                continue;
            }
            let cut = |other: Spot| {
                let long = far(at, other);
                let share = (long / 2.0).min(radius) / long.max(f32::MIN_POSITIVE);
                let corner = between(at, other, share);
                (corner, between(corner, at, ARC))
            };
            let (first, after_first) = cut(before[1]);
            let (second, before_second) = cut(after[1]);
            points.push([first, first, after_first]);
            points.push([before_second, second, second]);
        }
        Self {
            points,
            closed: self.closed,
        }
    }

    pub fn long(&self) -> f32 {
        self.curves().map(|curve| long(&lengths(&curve))).sum()
    }

    /// Криві між двома відстанями від початку.
    fn cut(&self, from: f32, to: f32, into: &mut Vec<Curve>) {
        let mut passed = 0.0;
        for curve in self.curves() {
            let lengths = lengths(&curve);
            let (begin, end) = (from - passed, to - passed);
            let long = long(&lengths);
            passed += long;
            if end <= 0.0 || begin >= long {
                continue;
            }
            let begin = part(&lengths, begin.max(0.0));
            let [_, rest] = split(curve, begin);
            // Кінець — у частках того, що лишилось після початку.
            let end =
                (part(&lengths, end.min(long)) - begin) / (1.0 - begin).max(f32::MIN_POSITIVE);
            let [kept, _] = split(rest, end.clamp(0.0, 1.0));
            into.push(kept);
        }
    }

    /// Лишає частини між відстанями: перша, а за нею, якщо обрізане переходить через початок, — друга.
    pub fn trimmed(&self, pieces: [Option<Spot>; 2]) -> Vec<Self> {
        let mut out = Vec::new();
        let mut curves = Vec::new();
        for [from, to] in pieces.into_iter().flatten() {
            // Замкнений контур через початок іде далі без розриву.
            if !self.closed && !curves.is_empty() {
                out.push(Self::open(&curves));
                curves.clear();
            }
            self.cut(from, to, &mut curves);
        }
        if !curves.is_empty() {
            out.push(Self::open(&curves));
        }
        out
    }
}
