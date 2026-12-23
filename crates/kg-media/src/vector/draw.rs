//! Кадр стікера: шари знизу догори, у кожному — контури й пензлі, а рахує пікселі `tiny-skia`.
//!
//! Робота на кадр має межу (`Canvas::spend`): вкладені сцени, повторно залиті контури й проміжні
//! полотна дозволяють у кілька кілобайтів записати кадр, який малювався б хвилинами.

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, MaskType, Path,
    PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Shader, SpreadMode, Stroke,
    StrokeDash, Transform,
};

use super::model::{
    Colour, Geometry, Gradient, How, Item, Layer, Line, Model, Moved, Paint, Trim, What, share,
};
use super::shape::{Outline, Spot};

/// Вкладеність сцен.
const DEPTH: usize = 12;
/// Далі від полотна контуру не малюємо: видно його там не буде.
const FAR: f32 = 1e5;
/// Штрихів у одній лінії.
const DASHES: f32 = 500.0;
/// Робота на кадр: стільки повних полотен...
const CANVASES: u64 = 150;
/// ...і стільки понад те на контури, хоч яке мале полотно.
const EXTRA: u64 = 12_000_000;

/// Роботи більше, ніж дозволено: кадру не буде.
pub struct TooMuch;

type Done = Result<(), TooMuch>;

/// Контури однієї фігури і їхнє місце в шарі.
struct Drawn {
    outlines: Vec<Outline>,
    at: Transform,
}

/// Пензель і фігури, яких він торкається.
struct Brush<'m> {
    paint: &'m Paint,
    from: usize,
    to: usize,
    at: Transform,
    opacity: f32,
}

/// Куди й наскільки прозоро малюємо.
#[derive(Clone, Copy)]
struct Onto<'c> {
    at: Transform,
    opacity: f32,
    clip: Option<&'c Mask>,
}

pub struct Canvas<'m> {
    model: &'m Model,
    side: u16,
    left: u64,
}

fn matrix(moved: &Moved) -> Transform {
    let [x, y] = moved.place;
    let [sx, sy] = moved.scale;
    let [ax, ay] = moved.anchor;
    Transform::from_translate(x, y)
        .pre_rotate(moved.turn)
        .pre_scale(sx, sy)
        .pre_translate(-ax, -ay)
}

/// Додає контури до шляху, уже переставлені, і повертає їхню висоту разом: растеризатор іде кожним
/// краєм згори донизу, рядок за рядком. `None` — задалеко або не число.
fn add(builder: &mut PathBuilder, outlines: &[Outline], at: Transform) -> Option<f32> {
    let place = |[x, y]: Spot| {
        let mut point = Point::from_xy(x, y);
        at.map_point(&mut point);
        (point.x.abs() <= FAR && point.y.abs() <= FAR).then_some(point)
    };
    let mut high = 0.0;
    for outline in outlines {
        let Some([_, first, _]) = outline.points.first() else {
            continue;
        };
        let first = place(*first)?;
        builder.move_to(first.x, first.y);
        let mut last = first.y;
        let mut climb = |point: Point| {
            high += (point.y - last).abs();
            last = point.y;
        };
        for [from, after, before, to] in outline.curves() {
            let end = place(to)?;
            if from == after && before == to {
                builder.line_to(end.x, end.y);
                climb(end);
            } else {
                let (a, b) = (place(after)?, place(before)?);
                builder.cubic_to(a.x, a.y, b.x, b.y, end.x, end.y);
                [a, b, end].into_iter().for_each(&mut climb);
            }
        }
        if outline.closed {
            builder.close();
        }
    }
    Some(high)
}

/// Значення на місці `at` у списку крапок, де перше число — місце.
fn mix<const N: usize>(list: &[[f32; N]], at: f32) -> Option<[f32; N]> {
    let next = list.partition_point(|stop| stop.first().is_some_and(|place| *place <= at));
    let after = list.get(next).or(list.last())?;
    let before = next.checked_sub(1).and_then(|before| list.get(before));
    let before = before.unwrap_or(after);
    let (from, to) = (before.first()?, after.first()?);
    let by = if to > from {
        (at - from) / (to - from)
    } else {
        0.0
    };
    let mut out = *before;
    for (value, end) in out.iter_mut().zip(after) {
        *value = super::shape::lerp(*value, *end, by);
    }
    Some(out)
}

fn colour(rgb: &[f32], opacity: f32) -> Option<Color> {
    let [r, g, b, ..] = rgb else {
        return None;
    };
    let sound = |c: f32| c.clamp(0.0, 1.0);
    Color::from_rgba(sound(*r), sound(*g), sound(*b), sound(opacity))
}

/// Крапки кольору й прозорості — разом: у файлі це два списки з різними місцями.
fn stops(values: &[f32], colours: usize, opacity: f32) -> Option<Vec<GradientStop>> {
    let (colours, alphas) = values.split_at_checked(colours.checked_mul(4)?)?;
    let (colours, alphas) = (colours.as_chunks::<4>().0, alphas.as_chunks::<2>().0);
    let places = colours
        .iter()
        .map(|c| c[0])
        .chain(alphas.iter().map(|a| a[0]));
    let mut places: Vec<f32> = places.map(|at| at.clamp(0.0, 1.0)).collect();
    places.sort_by(f32::total_cmp);
    let stop = |at| {
        let alpha = mix(alphas, at).map_or(1.0, |[_, alpha]| alpha.clamp(0.0, 1.0));
        let [_, rgb @ ..] = mix(colours, at)?;
        Some(GradientStop::new(at, colour(&rgb, alpha * opacity)?))
    };
    places.into_iter().map(stop).collect()
}

fn gradient(
    gradient: &Gradient,
    frame: f32,
    opacity: f32,
    at: Transform,
) -> Option<Shader<'static>> {
    let stops = stops(&gradient.stops.at(frame)?, gradient.colours, opacity)?;
    let ([x, y], [ex, ey]) = (gradient.from.at(frame)?, gradient.to.at(frame)?);
    let (from, to) = (Point::from_xy(x, y), Point::from_xy(ex, ey));
    if !gradient.radial {
        return LinearGradient::new(from, to, stops, SpreadMode::Pad, at);
    }
    let radius = (ex - x).hypot(ey - y);
    // Осередок мусить лишитись усередині кола.
    let shine = (gradient.shine.at(frame)? / 100.0).clamp(-0.99, 0.99) * radius;
    let angle = gradient.angle.at(frame)?.to_radians() + (ey - y).atan2(ex - x);
    let focus = Point::from_xy(shine.mul_add(angle.cos(), x), shine.mul_add(angle.sin(), y));
    RadialGradient::new(focus, 0.0, from, radius, stops, SpreadMode::Pad, at)
}

fn pen(line: &Line, frame: f32, long: f32) -> Option<Stroke> {
    let mut dash = Vec::with_capacity(line.dash.len());
    for part in &line.dash {
        dash.push(part.at(frame)?.max(0.0));
    }
    // Непарний візерунок повторюється двічі, щоб штрихи чергувались із проміжками.
    if !dash.len().is_multiple_of(2) {
        dash.extend_from_within(..);
    }
    let step: f32 = dash.iter().sum();
    let shift = line.shift.at(frame)?;
    let dash = (step > 0.0 && long / step <= DASHES).then(|| StrokeDash::new(dash, shift));
    Some(Stroke {
        width: line.width.at(frame)?.max(0.0),
        miter_limit: line.miter,
        line_cap: match line.cap {
            2 => LineCap::Round,
            3 => LineCap::Square,
            _ => LineCap::Butt,
        },
        line_join: match line.join {
            2 => LineJoin::Round,
            3 => LineJoin::Bevel,
            _ => LineJoin::Miter,
        },
        dash: dash.flatten(),
    })
}

fn trim(shapes: &mut [Drawn], trim: &Trim, frame: f32) -> Option<()> {
    let (a, b) = (share(trim.from.at(frame)?), share(trim.to.at(frame)?));
    let shown = (a - b).abs();
    if shown >= 1.0 {
        return Some(());
    }
    let begin = (a.min(b) + trim.shift.at(frame)? / 360.0).rem_euclid(1.0);
    let end = begin + shown;
    let pieces = [
        (shown > 0.0).then_some([begin, end.min(1.0)]),
        (end > 1.0).then_some([0.0, end - 1.0]),
    ];
    let mut outlines = shapes.iter().flat_map(|shape| &shape.outlines);
    let whole: f32 = if trim.joined {
        outlines.by_ref().map(Outline::long).sum()
    } else {
        0.0
    };
    let mut passed = 0.0;
    for outline in shapes.iter_mut().map(|shape| &mut shape.outlines) {
        let cut = |outline: &Outline| {
            let long = outline.long();
            let whole = if trim.joined { whole } else { long };
            let place = |at: f32| at * whole - passed;
            let pieces = pieces.map(|piece| piece.map(|piece| piece.map(place)));
            if trim.joined {
                passed += long;
            }
            outline.trimmed(pieces)
        };
        *outline = outline.iter().flat_map(cut).collect();
    }
    Some(())
}

fn points(outlines: &[Outline]) -> u64 {
    let count = |outline: &Outline| u64::try_from(outline.points.len()).unwrap_or(u64::MAX);
    outlines.iter().map(count).fold(1, u64::saturating_add)
}

fn all(shapes: &[Drawn]) -> u64 {
    let each = shapes.iter().map(|shape| points(&shape.outlines));
    each.fold(1, u64::saturating_add)
}

impl<'m> Canvas<'m> {
    /// Кадр у квадраті зі стороною `side`; менша сторона стікера — посередині.
    pub fn draw(model: &'m Model, frame: f32, side: u16) -> Result<Option<Pixmap>, TooMuch> {
        let area = u64::from(side).saturating_mul(side.into());
        let mut canvas = Self {
            model,
            side,
            left: area.saturating_mul(CANVASES).saturating_add(EXTRA),
        };
        let Some(mut on) = canvas.blank()? else {
            return Ok(None);
        };
        let [w, h] = model.size;
        let scale = f32::from(side) / w.max(h);
        let edge = |size: f32| size.mul_add(-scale, f32::from(side)) / 2.0;
        let onto = Onto {
            at: Transform::from_translate(edge(w), edge(h)).pre_scale(scale, scale),
            opacity: 1.0,
            clip: None,
        };
        if let Some(main) = model.scenes.last() {
            canvas.scene(main, frame, onto, &mut on, DEPTH)?;
        }
        Ok(Some(on))
    }

    fn spend(&mut self, units: u64) -> Done {
        self.left = self.left.checked_sub(units).ok_or(TooMuch)?;
        Ok(())
    }

    /// Краї такої висоти: чотири кроки на піксель, бо згладжування — четвертинками.
    fn climb(&mut self, high: f32) -> Done {
        const STEP: u16 = 256;
        // Число з комою — у ціле без перетворення: скільки кроків у нього вміщається.
        let steps = (0..u16::MAX).take_while(|step| f32::from(*step) * f32::from(STEP) < high);
        let steps = u64::try_from(steps.count()).unwrap_or(u64::MAX);
        self.spend(steps.saturating_mul(u64::from(STEP).saturating_mul(4)))
    }

    fn area(&self) -> u64 {
        u64::from(self.side).saturating_mul(self.side.into())
    }

    /// Чисте полотно: виділити, а потім накласти.
    fn blank(&mut self) -> Result<Option<Pixmap>, TooMuch> {
        self.spend(self.area().saturating_mul(2))?;
        Ok(Pixmap::new(self.side.into(), self.side.into()))
    }

    fn scene(
        &mut self,
        layers: &'m [Layer],
        frame: f32,
        onto: Onto<'_>,
        on: &mut Pixmap,
        depth: usize,
    ) -> Done {
        let depth = depth.checked_sub(1).ok_or(TooMuch)?;
        for (number, layer) in layers.iter().enumerate().rev() {
            self.spend(64)?;
            if layer.cover || !layer.lives(frame) {
                continue;
            }
            let Some(matte) = layer.matte else {
                self.layer(layers, layer, frame, onto, on, depth)?;
                continue;
            };
            let (Some(mut top), Some(mut under)) = (self.blank()?, self.blank()?) else {
                continue;
            };
            self.layer(layers, layer, frame, onto, &mut top, depth)?;
            let cover = number.checked_sub(1).and_then(|above| layers.get(above));
            if let Some(cover) = cover.filter(|cover| cover.lives(frame)) {
                let onto = Onto {
                    opacity: 1.0,
                    clip: None,
                    ..onto
                };
                self.layer(layers, cover, frame, onto, &mut under, depth)?;
            }
            let kind = if matte.luma {
                MaskType::Luminance
            } else {
                MaskType::Alpha
            };
            let mut mask = Mask::from_pixmap(under.as_ref(), kind);
            if matte.inverted {
                mask.invert();
            }
            top.apply_mask(&mask);
            lay(on, &top, 1.0);
        }
        Ok(())
    }

    fn layer(
        &mut self,
        layers: &'m [Layer],
        layer: &'m Layer,
        frame: f32,
        onto: Onto<'_>,
        on: &mut Pixmap,
        depth: usize,
    ) -> Done {
        if matches!(layer.what, What::Nothing) {
            return Ok(());
        }
        let Some(moved) = layer.motion.at(frame) else {
            return Ok(());
        };
        let opacity = onto.opacity * moved.opacity;
        // Менше за крок кольору.
        if opacity < 1.0 / 512.0 {
            return Ok(());
        }
        let mut at = matrix(&moved);
        let mut parent = layer.parent;
        // Шари, що тримаються один одного по колу, далі за їхню кількість не йдуть.
        for _ in layers {
            let Some(above) = parent.and_then(|parent| layers.get(parent)) else {
                break;
            };
            self.spend(64)?;
            let Some(moved) = above.motion.at(frame) else {
                break;
            };
            at = matrix(&moved).pre_concat(at);
            parent = above.parent;
        }
        let onto = Onto {
            at: onto.at.pre_concat(at),
            opacity,
            clip: onto.clip,
        };
        if !onto.at.is_finite() {
            return Ok(());
        }
        match &layer.what {
            What::Nothing => Ok(()),
            What::Shapes(items) => self.shapes(items, frame, onto, on),
            What::Scene { scene, size } => {
                let Some(inside) = self.model.scenes.get(*scene) else {
                    return Ok(());
                };
                let frame = (frame - layer.start) / layer.stretch;
                let clip = self.clip(*size, onto)?;
                let clip = clip.as_ref().or(onto.clip);
                let onto = Onto { clip, ..onto };
                if opacity > 511.0 / 512.0 {
                    return self.scene(inside, frame, onto, on, depth);
                }
                // Напівпрозора сцена — одним цілим: її шари один крізь одного не видно.
                let Some(mut whole) = self.blank()? else {
                    return Ok(());
                };
                let onto = Onto {
                    opacity: 1.0,
                    ..onto
                };
                self.scene(inside, frame, onto, &mut whole, depth)?;
                lay(on, &whole, opacity);
                Ok(())
            }
        }
    }

    /// Край вкладеної сцени; `None` — уся видима частина й так усередині.
    fn clip(&mut self, [w, h]: Spot, onto: Onto<'_>) -> Result<Option<Mask>, TooMuch> {
        let side = f32::from(self.side);
        let inside = |[x, y]: Spot| {
            let mut corner = Point::from_xy(x, y);
            let back = onto.at.invert()?;
            back.map_point(&mut corner);
            let near = |at: f32, end: f32| at >= -0.01 && at <= end + 0.01;
            Some(near(corner.x, w) && near(corner.y, h))
        };
        let corners = [[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]];
        if corners
            .into_iter()
            .all(|corner| inside(corner) == Some(true))
        {
            return Ok(None);
        }
        self.spend(self.area())?;
        let edge = Outline::rectangle([w / 2.0, h / 2.0], [w, h], 0.0);
        let mut builder = PathBuilder::new();
        let edge = add(&mut builder, &[edge], onto.at).and_then(|_| builder.finish());
        let Some(mut mask) = Mask::new(self.side.into(), self.side.into()) else {
            return Ok(None);
        };
        // Край не малюється — не видно нічого.
        if let Some(edge) = edge {
            if let Some(clip) = onto.clip {
                mask.clone_from(clip);
                mask.intersect_path(&edge, FillRule::Winding, true, Transform::identity());
            } else {
                mask.fill_path(&edge, FillRule::Winding, true, Transform::identity());
            }
        }
        Ok(Some(mask))
    }

    fn shapes(&mut self, items: &'m [Item], frame: f32, onto: Onto<'_>, on: &mut Pixmap) -> Done {
        let (mut shapes, mut brushes) = (Vec::new(), Vec::new());
        let here = (Transform::identity(), 1.0);
        self.gather(items, frame, here, &mut shapes, &mut brushes)?;
        // Перший у списку — найвищий.
        for brush in brushes.iter().rev() {
            let shapes = shapes.get(brush.from..brush.to).unwrap_or_default();
            self.spend(all(shapes).saturating_mul(16))?;
            self.paint(brush, shapes, frame, onto, on)?;
        }
        Ok(())
    }

    /// Збирає контури й пензлі групи. Обрізання й округлення міняють усе, що в списку вище, навіть
    /// уже призначене пензлю: так їх розуміє After Effects.
    fn gather(
        &mut self,
        items: &'m [Item],
        frame: f32,
        (at, opacity): (Transform, f32),
        shapes: &mut Vec<Drawn>,
        brushes: &mut Vec<Brush<'m>>,
    ) -> Done {
        let begin = shapes.len();
        for item in items {
            self.spend(64)?;
            match item {
                Item::Group(items, motion) => {
                    let Some(moved) = motion.at(frame) else {
                        continue;
                    };
                    let here = (at.pre_concat(matrix(&moved)), opacity * moved.opacity);
                    self.gather(items, frame, here, shapes, brushes)?;
                }
                Item::Shape(geometry, back) => {
                    let Some(mut outline) = outline(geometry, frame) else {
                        continue;
                    };
                    if *back {
                        outline.reverse();
                    }
                    let outlines = vec![outline];
                    self.spend(points(&outlines).saturating_mul(8))?;
                    shapes.push(Drawn { outlines, at });
                }
                Item::Paint(paint) => brushes.push(Brush {
                    paint,
                    from: begin,
                    to: shapes.len(),
                    at,
                    opacity,
                }),
                Item::Trim(cut) => {
                    let shapes = shapes.get_mut(begin..).unwrap_or_default();
                    self.spend(all(shapes).saturating_mul(512))?;
                    trim(shapes, cut, frame);
                }
                Item::Round(radius) => {
                    let shapes = shapes.get_mut(begin..).unwrap_or_default();
                    self.spend(all(shapes).saturating_mul(32))?;
                    let radius = radius.at(frame).unwrap_or(0.0);
                    for outline in shapes.iter_mut().flat_map(|shape| &mut shape.outlines) {
                        *outline = std::mem::take(outline).rounded(radius);
                    }
                }
            }
        }
        Ok(())
    }

    fn paint(
        &mut self,
        brush: &Brush<'_>,
        shapes: &[Drawn],
        frame: f32,
        onto: Onto<'_>,
        on: &mut Pixmap,
    ) -> Done {
        let own = brush.paint.opacity.at(frame).map_or(0.0, share);
        let opacity = onto.opacity * brush.opacity * own;
        if opacity < 1.0 / 512.0 {
            return Ok(());
        }
        let at = onto.at.pre_concat(brush.at);
        // Лінію товщає й розтягує група пензля, тож її контури — у координатах цієї групи, а
        // залиті — одразу на полотні.
        let stroked = matches!(brush.paint.how, How::Stroke(_));
        let base = if stroked {
            brush.at.invert()
        } else {
            Some(onto.at)
        };
        let Some(base) = base else {
            return Ok(());
        };
        let mut builder = PathBuilder::new();
        let mut high = 0.0;
        for shape in shapes {
            let at = base.pre_concat(shape.at);
            let Some(more) = add(&mut builder, &shape.outlines, at) else {
                return Ok(());
            };
            high += more;
        }
        let Some(path) = builder.finish() else {
            return Ok(());
        };
        let place = if stroked { Transform::identity() } else { at };
        let shader = match &brush.paint.colour {
            Colour::Plain(keys) => {
                let rgb = keys.at(frame);
                let colour = rgb.and_then(|rgb| colour(&rgb, opacity));
                colour.map(Shader::SolidColor)
            }
            Colour::Gradient(colours) => gradient(colours, frame, opacity, place),
        };
        let Some(shader) = shader else {
            return Ok(());
        };
        let paint = tiny_skia::Paint {
            shader,
            ..tiny_skia::Paint::default()
        };
        match &brush.paint.how {
            How::Fill { even } => {
                self.climb(high)?;
                self.spend(self.covered(&path, 0.0))?;
                let rule = if *even {
                    FillRule::EvenOdd
                } else {
                    FillRule::Winding
                };
                on.fill_path(&path, &paint, rule, Transform::identity(), onto.clip);
            }
            How::Stroke(line) => {
                let outlines = shapes.iter().flat_map(|shape| &shape.outlines);
                let long = if line.dash.is_empty() {
                    0.0
                } else {
                    outlines.map(Outline::long).sum()
                };
                let Some(stroke) = pen(line, frame, long) else {
                    return Ok(());
                };
                let seen = path.clone().transform(at);
                let Some(seen) = seen.filter(|_| stroke.width > 0.0) else {
                    return Ok(());
                };
                let (sx, sy) = at.get_scale();
                let wide = stroke.width * sx.max(sy) * stroke.miter_limit;
                let edge = seen.bounds();
                let far = [edge.left(), edge.top(), edge.right(), edge.bottom()];
                if wide > FAR || far.into_iter().any(|edge| edge.abs() > FAR) {
                    return Ok(());
                }
                // Країв у лінії два, а на поворотах і кінцях — ще й свої.
                self.climb(high * sx.max(sy) * 2.0)?;
                self.spend(all(shapes).saturating_mul(256))?;
                self.spend(self.covered(&seen, wide))?;
                on.stroke_path(&path, &paint, &stroke, at, onto.clip);
            }
        }
        Ok(())
    }

    /// Пікселів полотна в рамці контуру.
    fn covered(&self, path: &Path, wide: f32) -> u64 {
        let (edge, side) = (path.bounds(), f32::from(self.side));
        let long = |from: f32, to: f32| {
            let (from, to) = ((from - wide).max(0.0), (to + wide).min(side));
            let long = (0..self.side)
                .step_by(8)
                .take_while(|at| f32::from(*at) < to - from);
            u64::try_from(long.count()).map_or(0, |steps| steps.saturating_mul(8))
        };
        let area = long(edge.left(), edge.right()).saturating_mul(long(edge.top(), edge.bottom()));
        area.saturating_add(256)
    }
}

impl Layer {
    fn lives(&self, frame: f32) -> bool {
        frame >= self.first && frame < self.last
    }
}

fn lay(on: &mut Pixmap, what: &Pixmap, opacity: f32) {
    let paint = PixmapPaint {
        opacity,
        ..PixmapPaint::default()
    };
    on.draw_pixmap(0, 0, what.as_ref(), &paint, Transform::identity(), None);
}

fn outline(geometry: &Geometry, frame: f32) -> Option<Outline> {
    Some(match geometry {
        Geometry::Free(keys) => keys.at(frame)?,
        Geometry::Ellipse { center, size } => Outline::ellipse(center.at(frame)?, size.at(frame)?),
        Geometry::Rectangle {
            center,
            size,
            round,
        } => Outline::rectangle(center.at(frame)?, size.at(frame)?, round.at(frame)?),
    })
}
