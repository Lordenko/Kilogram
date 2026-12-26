//! Редактор фото: повернути, віддзеркалити, обрізати й накласти намальоване людиною. Пікселі за
//! рамкою далі не йдуть: з обрізаного складається нова картинка, а не прихована частина старої.

use crate::{MediaError, PIXEL, Picture, decode};

/// Що лишити від картинки, вже повернутої; пікселів.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Від лівого краю.
    pub left: u32,
    /// Від верхнього.
    pub top: u32,
    /// Завширшки.
    pub width: u32,
    /// Заввишки.
    pub height: u32,
}

impl Picture {
    /// Віддзеркалює зліва направо, якщо `flip`, а тоді повертає за годинниковою стрілкою на
    /// `quarters` чвертей.
    ///
    /// # Errors
    /// [`MediaError::TooLarge`] — забракло пам'яті.
    pub fn turned(self, flip: bool, quarters: u8) -> Result<Self, MediaError> {
        // Номери EXIF: 6 — чверть за стрілкою, 8 — проти; 5 і 7 — вони ж після дзеркала.
        decode::turned(
            self,
            match (flip, quarters % 4) {
                (false, 0) => 1,
                (false, 1) => 6,
                (false, 2) => 3,
                (false, _) => 8,
                (true, 0) => 2,
                (true, 1) => 7,
                (true, 2) => 4,
                (true, _) => 5,
            },
        )
    }

    /// Лише те, що в рамці.
    ///
    /// # Errors
    /// [`MediaError::Damaged`] — рамка порожня чи виходить за край.
    pub fn cropped(self, frame: Frame) -> Result<Self, MediaError> {
        let Frame {
            left,
            top,
            width,
            height,
        } = frame;
        let fits = |from: u32, side: u32, whole: u32| {
            side > 0 && from.checked_add(side).is_some_and(|end| end <= whole)
        };
        if !fits(left, width, self.width) || !fits(top, height, self.height) {
            return Err(MediaError::Damaged);
        }
        if (width, height) == (self.width, self.height) {
            return Ok(self);
        }
        let size = |n: u32| usize::try_from(n).map_err(|_| MediaError::TooLarge);
        let (stride, left, top) = (size(self.width)?, size(left)?, size(top)?);
        let (columns, lines) = (size(width)?, size(height)?);
        let area = columns.checked_mul(lines).ok_or(MediaError::TooLarge)?;
        let len = area.checked_mul(PIXEL).ok_or(MediaError::TooLarge)?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(len)
            .map_err(|_| MediaError::TooLarge)?;
        let rows = self.rgba.as_chunks::<PIXEL>().0.chunks_exact(stride);
        for row in rows.skip(top).take(lines) {
            let kept = row.iter().skip(left).take(columns);
            rgba.extend(kept.flatten());
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Накладає намальоване такого самого розміру; його кольори вже помножено на прозорість.
    /// `false` — розмір не той, і картинка лишилась, як була.
    #[must_use]
    pub fn inked(&mut self, ink: &[u8]) -> bool {
        if ink.len() != self.rgba.len() {
            return false;
        }
        let over = ink.as_chunks::<PIXEL>().0;
        for (pixel, [r, g, b, a]) in self.rgba.as_chunks_mut::<PIXEL>().0.iter_mut().zip(over) {
            if *a == 0 {
                continue;
            }
            let rest = u32::from(255_u8.saturating_sub(*a));
            let [old_r, old_g, old_b, _] = *pixel;
            let mix = |new: u8, old: u8| {
                let shines = u32::from(old).saturating_mul(rest).saturating_add(127) / 255;
                u8::try_from(shines.saturating_add(new.into())).unwrap_or(255)
            };
            *pixel = [mix(*r, old_r), mix(*g, old_g), mix(*b, old_b), 255];
        }
        true
    }
}
