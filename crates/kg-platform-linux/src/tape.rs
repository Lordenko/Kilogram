//! Вхід кодувальника кружечка ([`Decode::Round`](crate::Decode::Round)): AVI з нестиснутими кадрами й
//! звуком, який складає ядро. Кадри й звук — різні пристрої, а канал у FFmpeg один, і AVI — найпростіше,
//! що тримає обидва: заголовок, а далі шматки з довжиною. Скільки їх буде, наперед не відомо, тож
//! довжини цілого в ньому немає.

use crate::ring::{Picture, SOUND_RATE};

/// Кадрів за секунду.
pub const TAPE_RATE: u32 = 25;
/// Байтів звуку на один кадр: моно, 16 біт, [`SOUND_RATE`].
pub const TAPE_SOUND: usize = (SOUND_RATE / TAPE_RATE) as usize * 2;

/// Довжини немає: кінець — там, де скінчився канал.
const ENDLESS: [u8; 4] = [0xff; 4];

fn piece(kind: [u8; 4], content: &[u8]) -> Vec<u8> {
    [&head(kind, content.len()), content].concat()
}

fn head(kind: [u8; 4], len: usize) -> [u8; 8] {
    let len = u32::try_from(len).unwrap_or(u32::MAX).to_le_bytes();
    let mut head = [0; 8];
    for (to, from) in head.iter_mut().zip(kind.into_iter().chain(len)) {
        *to = from;
    }
    head
}

fn list(kind: [u8; 4], content: &[u8]) -> Vec<u8> {
    piece(*b"LIST", &[&kind, content].concat())
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// Початок AVI з кадрами розміру `picture`. `None` — кадр із непарною стороною: у ньому шматок
/// не став би на парне місце, а камери таких не дають.
#[must_use]
pub fn tape_head(picture: Picture) -> Option<Vec<u8>> {
    let Picture { width, height, .. } = picture;
    let even = |side: u32| side > 0 && side.is_multiple_of(2);
    if !even(width) || !even(height) {
        return None;
    }
    let size = width.checked_mul(height)?.checked_mul(3)? / 2;
    let i420 = u32::from_le_bytes(*b"I420");
    let sides = height.checked_shl(16)? | width;
    let sound = u32::try_from(TAPE_SOUND).ok()?;
    let main = words(&[
        1_000_000 / TAPE_RATE,
        0,
        0,
        // Кадри й звук упереміш.
        0x100,
        0,
        0,
        2,
        0,
        width,
        height,
        0,
        0,
        0,
        0,
    ]);
    let video = list(
        *b"strl",
        &[
            piece(
                *b"strh",
                &[
                    b"vids",
                    &*words(&[
                        i420,
                        0,
                        0,
                        0,
                        1,
                        TAPE_RATE,
                        0,
                        0,
                        size,
                        u32::MAX,
                        0,
                        0,
                        sides,
                    ]),
                ]
                .concat(),
            ),
            // Одна площина, 12 бітів на точку.
            piece(
                *b"strf",
                &words(&[40, width, height, 1 | 12 << 16, i420, size, 0, 0, 0, 0]),
            ),
        ]
        .concat(),
    );
    let bytes = SOUND_RATE.checked_mul(2)?;
    let audio = list(
        *b"strl",
        &[
            piece(
                *b"strh",
                &[
                    b"auds",
                    &*words(&[0, 0, 0, 0, 2, bytes, 0, 0, sound, u32::MAX, 2, 0, 0]),
                ]
                .concat(),
            ),
            // PCM, моно; 2 байти на семпл, 16 бітів.
            piece(
                *b"strf",
                &words(&[1 | 1 << 16, SOUND_RATE, bytes, 2 | 16 << 16]),
            ),
        ]
        .concat(),
    );
    let index = list(*b"hdrl", &[piece(*b"avih", &main), video, audio].concat());
    let mut out = b"RIFF".to_vec();
    out.extend(ENDLESS);
    out.extend(b"AVI ");
    out.extend(index);
    out.extend(b"LIST");
    out.extend(ENDLESS);
    out.extend(b"movi");
    Some(out)
}

/// Що стоїть перед кадром I420 із `len` байтів.
#[must_use]
pub fn tape_frame(len: usize) -> [u8; 8] {
    head(*b"00dc", len)
}

/// Що стоїть перед [`TAPE_SOUND`] байтами звуку.
#[must_use]
pub fn tape_sound() -> [u8; 8] {
    head(*b"01wb", TAPE_SOUND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tape_says_how_big_its_frames_are() {
        let picture = |width, height| Picture {
            width,
            height,
            turn: 0,
        };
        let head = tape_head(picture(640, 480)).unwrap();
        assert!(head.starts_with(b"RIFF\xff\xff\xff\xffAVI LIST") && head.ends_with(b"movi"));
        // Список заголовків кінчається рівно там, де починаються кадри.
        let len = u32::from_le_bytes(head[16..20].try_into().unwrap());
        assert_eq!(20 + len as usize + 12, head.len());
        assert_eq!(tape_frame(460_800), *b"00dc\x00\x08\x07\x00");
        assert_eq!(tape_sound(), *b"01wb\x00\x0f\x00\x00");
        assert!(tape_head(picture(641, 480)).is_none());
        assert!(tape_head(picture(0, 480)).is_none());
        assert!(tape_head(picture(u32::MAX - 1, 480)).is_none());
    }
}
