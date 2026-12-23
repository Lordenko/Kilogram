//! Зменшення: кожен новий піксель — середнє тих, які він накриває. Для зменшення цього досить, а
//! чужий крейт із SIMD заради нього не потрібен.

use crate::{PIXEL, Picture};

/// Частка пікселя: 1 — це 256.
const ONE: u64 = 256;

/// Скільки з кожного старого пікселя йде в новий: (перший старий, частки).
type Share = (usize, Vec<u64>);

fn shares(old: u32, new: u32) -> Vec<Share> {
    let (old, new) = (u64::from(old), u64::from(new.max(1)));
    let edge = |n: u64| n.saturating_mul(old).saturating_mul(ONE).checked_div(new);
    (0..new)
        .map(|n| {
            let (from, to) = (edge(n).unwrap_or(0), edge(n.saturating_add(1)).unwrap_or(0));
            let first = from / ONE;
            let parts = (first..to.div_ceil(ONE)).map(|pixel| {
                let start = pixel.saturating_mul(ONE);
                let end = start.saturating_add(ONE);
                end.min(to).saturating_sub(start.max(from))
            });
            (
                usize::try_from(first).unwrap_or(usize::MAX),
                parts.collect(),
            )
        })
        .collect()
}

/// Середнє з вагами. Кольори вже помножено на прозорість, тож усереднюються так само, як і вона.
fn blend<'a>(pixels: impl Iterator<Item = (&'a [u8; PIXEL], &'a u64)>) -> [u8; PIXEL] {
    let (mut sum, mut total) = ([0_u64; PIXEL], 0_u64);
    for (pixel, share) in pixels {
        for (sum, c) in sum.iter_mut().zip(pixel) {
            *sum = sum.saturating_add(share.saturating_mul((*c).into()));
        }
        total = total.saturating_add(*share);
    }
    sum.map(|sum| {
        let mean = sum.saturating_add(total / 2).checked_div(total);
        mean.and_then(|mean| mean.try_into().ok()).unwrap_or(255)
    })
}

pub(crate) fn fit(picture: Picture, side: u32) -> Picture {
    let (width, height) = (picture.width, picture.height);
    let long = width.max(height);
    if long <= side || side == 0 {
        return picture;
    }
    let scaled = |n: u32| {
        let half = u64::from(long) / 2;
        let n = u64::from(n)
            .saturating_mul(side.into())
            .saturating_add(half);
        let n = n.checked_div(long.into()).and_then(|n| n.try_into().ok());
        n.unwrap_or(side).max(1)
    };
    let (new_width, new_height) = (scaled(width), scaled(height));
    let columns = shares(width, new_width);
    // Спершу вздовж рядків: проміжне тоді менше за вихідне.
    let old = picture.rgba.as_chunks::<PIXEL>().0;
    let stride = usize::try_from(width).unwrap_or(usize::MAX);
    let mut narrow: Vec<[u8; PIXEL]> = Vec::with_capacity(old.len().min(1 << 26));
    for row in old.chunks_exact(stride) {
        narrow.extend(columns.iter().map(|(first, parts)| {
            let from = row.get(*first..).unwrap_or_default();
            blend(from.iter().zip(parts))
        }));
    }
    let stride = columns.len();
    let mut rgba = Vec::new();
    for (first, parts) in shares(height, new_height) {
        for x in 0..stride {
            let start = first.saturating_mul(stride).saturating_add(x);
            let column = narrow.get(start..).unwrap_or_default();
            rgba.extend(blend(column.iter().step_by(stride.max(1)).zip(&parts)));
        }
    }
    kg_secmem::wipe(narrow.as_flattened_mut());
    Picture {
        width: new_width,
        height: new_height,
        rgba,
    }
}
