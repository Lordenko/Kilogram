//! Пароль: нормалізація за профілем OpaqueString (RFC 8265 §4.2) і вимоги до нового.
//!
//! Не-ASCII пробіли стають U+0020, далі — NFC; ширина й регістр не змінюються. Так клавіатура, що
//! шле розкладені символи, не замикає користувача. Перевірка символів — лише для нового пароля й
//! не весь `FreeformClass` із RFC 8264: керівні, приватні й непризначені. NFC призначених символів
//! не змінюється між версіями Unicode, тож оновлення таблиць створеного пароля не зіпсує.
//!
//! Прохід NFC свій, на буфері в арені: ітератор бібліотеки тримає пароль на стеку й у купі. З
//! бібліотеки — лише таблиці.

use std::fmt;

use kg_crypto::{MAX_PASSWORD_LEN, wipe_call_stack};
use kg_platform::PepperKind;
use kg_secmem::{Arena, SecretArray, SecretBuf};
use unicode_normalization::char::{
    canonical_combining_class, compose, decompose_canonical, is_public_assigned,
};

use crate::PasswordError;

/// Символів у новому паролі, коли є апаратний ключ: перебір лише на цьому пристрої (рішення
/// власника 15/12/2026, як і наступне).
pub const MIN_CHARS: usize = 8;

/// Символів у новому паролі без апаратного ключа: образ диска перебирають де завгодно
/// (`SECURITY.md`, «Ліміт спроб»).
pub const MIN_CHARS_WITHOUT_PEPPER: usize = 12;

/// Найменша довжина нового пароля для сховища з перцем `pepper`.
#[must_use]
pub const fn min_chars(pepper: PepperKind) -> usize {
    match pepper {
        PepperKind::None => MIN_CHARS_WITHOUT_PEPPER,
        _ => MIN_CHARS,
    }
}

/// Розкладених символів. Байт UTF-8 дає їх щонайбільше півтора (U+0390), тож пароль у межах
/// [`MAX_PASSWORD_LEN`] влазить завжди.
const MAX_SCALARS: usize = 2 * MAX_PASSWORD_LEN;
const SCALARS_LEN: usize = 4 * MAX_SCALARS;

/// Нормалізований пароль у заблокованій пам'яті.
pub struct Password(SecretBuf);

/// Пароль, що пройшов вимоги до нового.
pub struct NewPassword {
    password: Password,
    chars: usize,
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(..)")
    }
}

impl fmt::Debug for NewPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NewPassword(..)")
    }
}

impl Password {
    /// Пароль для розблокування: без вимог до символів, щоб жодна версія не замкнула
    /// користувача. `input` стирає викликач.
    ///
    /// # Errors
    /// [`PasswordError::Empty`], [`PasswordError::TooLong`], [`PasswordError::SecMem`].
    pub fn new(arena: &Arena, input: &str) -> Result<Self, PasswordError> {
        let result = normalize(arena, input, false);
        wipe_call_stack();
        result.map(|(password, _)| password)
    }

    pub(crate) fn expose(&self) -> &[u8] {
        self.0.expose()
    }
}

impl NewPassword {
    /// Новий пароль для сховища з перцем `pepper`.
    ///
    /// # Errors
    /// Як [`Password::new`]; [`PasswordError::TooShort`]; [`PasswordError::Forbidden`].
    pub fn new(arena: &Arena, input: &str, pepper: PepperKind) -> Result<Self, PasswordError> {
        let result = normalize(arena, input, true);
        wipe_call_stack();
        let (password, chars) = result?;
        let new = Self { password, chars };
        new.fits(pepper)?;
        Ok(new)
    }

    /// Чи досить довгий для сховища з перцем `pepper`. Сховище питає ще раз: вид перцю, який
    /// назвав викликач, міг бути не його.
    pub(crate) const fn fits(&self, pepper: PepperKind) -> Result<(), PasswordError> {
        let min = min_chars(pepper);
        if self.chars < min {
            return Err(PasswordError::TooShort { min });
        }
        Ok(())
    }

    pub(crate) const fn get(&self) -> &Password {
        &self.password
    }
}

/// Нормалізований пароль і скільки в ньому символів. Окремий кадр: його й глибші накриває
/// стирання стека у викликача.
#[inline(never)]
fn normalize(arena: &Arena, input: &str, strict: bool) -> Result<(Password, usize), PasswordError> {
    if input.is_empty() {
        return Err(PasswordError::Empty);
    }
    let mut text = Scalars {
        chars: arena.array()?,
        len: 0,
    };
    for c in input.chars() {
        if strict && (c.is_control() || !is_public_assigned(c)) {
            return Err(PasswordError::Forbidden);
        }
        let mut fits = true;
        decompose_canonical(space(c), |d| fits &= text.push(d));
        if !fits {
            return Err(PasswordError::TooLong);
        }
    }
    text.reorder();
    text.compose();
    let mut out = arena.buf(MAX_PASSWORD_LEN)?;
    for i in 0..text.len {
        let mut utf8 = [0; 4];
        let bytes = text.get(i).encode_utf8(&mut utf8).as_bytes();
        out.extend_from_slice(bytes)
            .map_err(|_| PasswordError::TooLong)?;
    }
    Ok((Password(out), text.len))
}

/// Пробіли (категорія Zs) — у звичайний.
const fn space(c: char) -> char {
    match c {
        '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => {
            ' '
        }
        c => c,
    }
}

/// Символи пароля в арені, по 4 байти.
struct Scalars {
    chars: SecretArray<SCALARS_LEN>,
    len: usize,
}

impl Scalars {
    fn get(&self, i: usize) -> char {
        let (chars, _) = self.chars.expose().as_chunks::<4>();
        // Тут лише те, що поклав `set`, тож запасного значення не буває.
        chars
            .get(i)
            .and_then(|bytes| char::from_u32(u32::from_le_bytes(*bytes)))
            .unwrap_or(char::REPLACEMENT_CHARACTER)
    }

    fn set(&mut self, i: usize, c: char) -> bool {
        let (chars, _) = self.chars.expose_mut().as_chunks_mut::<4>();
        let place = chars.get_mut(i);
        place.is_some_and(|place| {
            *place = u32::from(c).to_le_bytes();
            true
        })
    }

    fn push(&mut self, c: char) -> bool {
        let fits = self.set(self.len, c);
        if fits {
            self.len = self.len.saturating_add(1);
        }
        fits
    }

    /// Канонічний порядок: знаки між стартерами — за зростанням класу, рівні — як були.
    fn reorder(&mut self) {
        for i in 1..self.len {
            let c = self.get(i);
            let class = canonical_combining_class(c);
            if class == 0 {
                continue;
            }
            let mut at = i;
            while let Some(before) = at.checked_sub(1) {
                let previous = self.get(before);
                if canonical_combining_class(previous) <= class {
                    break;
                }
                self.set(at, previous);
                at = before;
            }
            self.set(at, c);
        }
    }

    /// Канонічна композиція (UAX #15): символ зливається з останнім стартером, якщо між ними
    /// немає знака того самого чи вищого класу.
    fn compose(&mut self) {
        let mut starter: Option<usize> = None;
        let mut last_class = 0;
        let mut out = 0usize;
        for i in 0..self.len {
            let c = self.get(i);
            let class = canonical_combining_class(c);
            if let Some(at) = starter {
                let adjacent = at.saturating_add(1) == out;
                if (adjacent || last_class < class)
                    && let Some(composed) = compose(self.get(at), c)
                {
                    self.set(at, composed);
                    continue;
                }
            }
            if class == 0 {
                starter = Some(out);
            }
            last_class = class;
            self.set(out, c);
            out = out.saturating_add(1);
        }
        self.len = out;
    }
}

#[cfg(test)]
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use unicode_normalization::UnicodeNormalization;

    use super::*;

    fn arena() -> Arena {
        Arena::new(64 * 1024).unwrap()
    }

    fn bytes(arena: &Arena, input: &str) -> Vec<u8> {
        Password::new(arena, input).unwrap().expose().to_vec()
    }

    /// Точні байти: зміна будь-якого замкнула б користувача з таким паролем.
    #[test]
    fn frozen_vectors() {
        let arena = arena();
        for (input, expected) in [
            ("пароль і ключ", "пароль і ключ"),
            ("\u{438}\u{306}\u{456}\u{308}", "\u{439}\u{457}"),
            ("e\u{301}", "\u{e9}"),
            ("a\u{a0}b\u{3000}c\u{2009}d", "a b c d"),
            ("\u{1112}\u{1161}\u{11ab}", "\u{d55c}"),
            // Порядок знаків різного класу не важить.
            ("q\u{307}\u{323}", "q\u{323}\u{307}"),
            // Виняток композиції: лишається розкладеним.
            ("\u{958}", "\u{915}\u{93c}"),
            // Ширина й регістр — як є.
            ("\u{ff21}Aa", "\u{ff21}Aa"),
            ("\u{212b}", "\u{c5}"),
            ("👩\u{200d}💻", "👩\u{200d}💻"),
        ] {
            assert_eq!(bytes(&arena, input), expected.as_bytes(), "{input:?}");
        }
    }

    #[test]
    fn every_character_matches_the_library() {
        let arena = arena();
        // Решта символів проходить без змін; із них — кожен сорок перший.
        let changes = |c: &char| canonical_combining_class(*c) != 0 || !c.nfd().eq([*c]);
        for c in ('\0'..=char::MAX)
            .filter(|c| space(*c) == *c && (changes(c) || u32::from(*c).is_multiple_of(41)))
        {
            let mut utf8 = [0; 4];
            let expected: String = c.nfc().collect();
            assert_eq!(
                bytes(&arena, c.encode_utf8(&mut utf8)),
                expected.as_bytes(),
                "{c:?}"
            );
        }
    }

    /// Випадкові рядки із символів, що розкладаються, зливаються чи міняються місцями.
    #[test]
    fn random_strings_match_the_library() {
        let arena = arena();
        let mut pool: Vec<char> = ('\0'..=char::MAX)
            .filter(|c| canonical_combining_class(*c) != 0 || !c.nfd().eq([*c]))
            .filter(|c| !('\u{ac00}'..='\u{d7a3}').contains(c) && space(*c) == *c)
            .collect();
        let marks: Vec<char> = ('\u{300}'..'\u{370}').collect();
        pool.extend("aeiouAEиіІу".chars());
        let mut state = 7u64;
        let mut next = |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            usize::try_from(state >> 33).unwrap() % n
        };
        for _ in 0..40_000 {
            let mut input = String::new();
            for _ in 0..1 + next(12) {
                input.push(match next(6) {
                    0 | 1 => pool[next(pool.len())],
                    2 | 3 => marks[next(marks.len())],
                    4 => char::from_u32(0x1100 + u32::try_from(next(0x100)).unwrap()).unwrap(),
                    _ => char::from_u32(0xac00 + u32::try_from(next(11_172)).unwrap()).unwrap(),
                });
            }
            let expected: String = input.nfc().collect();
            assert_eq!(bytes(&arena, &input), expected.as_bytes(), "{input:?}");
        }
    }

    #[test]
    fn length_limits() {
        let arena = arena();
        assert_eq!(Password::new(&arena, "").unwrap_err(), PasswordError::Empty);
        // Найбільше розкладання на байт — і весь пароль на межі.
        for full in ["a".repeat(1024), "\u{390}".repeat(512)] {
            assert_eq!(bytes(&arena, &full), full.as_bytes());
            assert_eq!(
                Password::new(&arena, &(full + "a")).unwrap_err(),
                PasswordError::TooLong
            );
        }
        let marks = format!("a{}", "\u{301}".repeat(5000));
        assert_eq!(
            Password::new(&arena, &marks).unwrap_err(),
            PasswordError::TooLong
        );
        assert_eq!(arena.in_use(), 0);
    }

    #[test]
    fn new_password_is_stricter() {
        let arena = arena();
        let new = |input, pepper| NewPassword::new(&arena, input, pepper).map(|_| ());
        let short = |min| Err(PasswordError::TooShort { min });
        assert_eq!(new("парольпарол", PepperKind::None), short(12));
        assert_eq!(new("парольпароль", PepperKind::None), Ok(()));
        assert_eq!(new("парольп", PepperKind::Tpm2), short(8));
        assert_eq!(new("парольпа", PepperKind::Tpm2), Ok(()));
        // Рахуються символи після NFC, а не натискання.
        let marks = "e\u{301}".repeat(11);
        assert_eq!(new(&marks, PepperKind::None), short(12));
        for bad in ["tab\tinside-it", "\u{e000}aaaaaaaaaa", "\u{378}aaaaaaaaaa"] {
            assert_eq!(new(bad, PepperKind::None), Err(PasswordError::Forbidden));
            assert!(Password::new(&arena, bad).is_ok());
        }
        assert_eq!(
            format!("{:?}", Password::new(&arena, "x").unwrap()),
            "Password(..)"
        );
    }
}
