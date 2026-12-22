//! Кадр: `len: u32 LE`, `kind: u16 LE`, тіло на `len` байтів.

use std::fmt;
use std::io::{self, Read};

use crate::WireError;

/// Заголовок кадру.
pub const HEADER_LEN: usize = 6;

/// Стеля тіла будь-якого виду.
pub const MAX_BODY: usize = 1024 * 1024;

/// Чому з'єднання далі читати не можна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FrameError {
    /// Невідомий вид чи задовге тіло.
    Wire(WireError),
    /// Інший бік зник посеред кадру.
    Truncated,
    /// Немає місця під тіло.
    Buffer,
    /// Помилка читання; код `errno`.
    Io(i32),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wire(e) => e.fmt(f),
            Self::Truncated => f.write_str("ipc peer closed in the middle of a frame"),
            Self::Buffer => f.write_str("no buffer for an ipc frame"),
            Self::Io(code) => write!(f, "ipc read failed (errno {code})"),
        }
    }
}

impl std::error::Error for FrameError {}

/// Куди класти тіло. Ядро дає для пароля заблоковану пам'ять: байти йдуть туди просто з сокета.
pub trait Buffers {
    /// Буфер рівно на тіло.
    type Buf: AsRef<[u8]> + AsMut<[u8]>;

    /// Ліміт тіла цього виду; `None` — виду немає.
    fn limit(&self, kind: u16) -> Option<usize>;

    /// Буфер на `len` байтів; `None` — місця немає.
    fn take(&mut self, kind: u16, len: usize) -> Option<Self::Buf>;
}

/// Звичайна купа, з лімітами одного напрямку.
#[derive(Clone, Copy, Debug)]
pub struct Heap(pub fn(u16) -> Option<usize>);

impl Buffers for Heap {
    type Buf = Vec<u8>;

    fn limit(&self, kind: u16) -> Option<usize> {
        (self.0)(kind)
    }

    fn take(&mut self, _kind: u16, len: usize) -> Option<Vec<u8>> {
        Some(vec![0; len])
    }
}

/// Що дало читання.
pub enum Step<T> {
    /// Цілий кадр: вид і тіло.
    Frame(u16, T),
    /// Байтів поки немає — лише на неблокувальному сокеті.
    Pending,
    /// Інший бік закрив з'єднання між кадрами.
    Closed,
}

/// Збирає кадри з потоку, хоч би якими шматками він ішов.
///
/// Читає рівно заголовок, а потім рівно тіло: байти пароля не проходять через спільний буфер.
pub struct Receiver<B: Buffers> {
    buffers: B,
    head: [u8; HEADER_LEN],
    /// Скільки прочитано поточної частини — заголовка чи тіла.
    have: usize,
    body: Option<(u16, B::Buf)>,
}

impl<B: Buffers> Receiver<B> {
    /// Початок з'єднання.
    pub const fn new(buffers: B) -> Self {
        Self {
            buffers,
            head: [0; HEADER_LEN],
            have: 0,
            body: None,
        }
    }

    /// Читає до цілого кадру. Після помилки з'єднання непридатне.
    ///
    /// # Errors
    /// [`FrameError`].
    pub fn read(&mut self, from: &mut impl Read) -> Result<Step<B::Buf>, FrameError> {
        loop {
            let part = match &mut self.body {
                Some((_, body)) => body.as_mut(),
                None => &mut self.head[..],
            };
            let rest = part.get_mut(self.have..).unwrap_or_default();
            if !rest.is_empty() {
                match from.read(rest) {
                    Ok(0) if self.have == 0 && self.body.is_none() => return Ok(Step::Closed),
                    Ok(0) => return Err(FrameError::Truncated),
                    Ok(n) => self.have = self.have.saturating_add(n),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(Step::Pending),
                    Err(e) => return Err(FrameError::Io(e.raw_os_error().unwrap_or(0))),
                }
                continue;
            }
            self.have = 0;
            if let Some((kind, body)) = self.body.take() {
                return Ok(Step::Frame(kind, body));
            }
            self.body = Some(self.start_body()?);
        }
    }

    /// Заголовок прочитано: перевірити його до того, як виділяти пам'ять.
    fn start_body(&mut self) -> Result<(u16, B::Buf), FrameError> {
        let [l0, l1, l2, l3, k0, k1] = self.head;
        let kind = u16::from_le_bytes([k0, k1]);
        let limit = self.buffers.limit(kind);
        let limit = limit.ok_or(FrameError::Wire(WireError::Kind))?;
        let len = usize::try_from(u32::from_le_bytes([l0, l1, l2, l3]))
            .ok()
            .filter(|len| *len <= limit.min(MAX_BODY))
            .ok_or(FrameError::Wire(WireError::Length))?;
        let body = self.buffers.take(kind, len).ok_or(FrameError::Buffer)?;
        Ok((kind, body))
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    /// Віддає байти шматками, а між ними — `WouldBlock`.
    struct Drip<'a>(&'a [u8], usize, bool);

    impl Read for Drip<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.2 = !self.2;
            if self.2 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let n = self.1.min(out.len()).min(self.0.len());
            out[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    fn limit(kind: u16) -> Option<usize> {
        (kind == 7).then_some(5)
    }

    fn receiver() -> Receiver<Heap> {
        Receiver::new(Heap(limit))
    }

    #[test]
    fn frames_survive_any_split() {
        let stream = [3, 0, 0, 0, 7, 0, b'a', b'b', b'c', 0, 0, 0, 0, 7, 0];
        for chunk in 1..=stream.len() {
            let mut from = Drip(&stream, chunk, false);
            let mut rx = receiver();
            let mut frames = Vec::new();
            loop {
                match rx.read(&mut from).unwrap() {
                    Step::Frame(kind, body) => frames.push((kind, body)),
                    Step::Pending => {}
                    Step::Closed => break,
                }
            }
            assert_eq!(frames, [(7, b"abc".to_vec()), (7, Vec::new())], "{chunk}");
        }
    }

    #[test]
    fn bad_headers_are_refused_before_the_body() {
        let error = |mut bytes: &[u8]| receiver().read(&mut bytes).err();
        let wire = |e| Some(FrameError::Wire(e));
        assert_eq!(error(&[6, 0, 0, 0, 7, 0]), wire(WireError::Length));
        assert_eq!(error(&[255; 6]), wire(WireError::Kind));
        assert_eq!(error(&[1, 0, 0, 0, 8, 0]), wire(WireError::Kind));
        assert_eq!(error(&[1, 0, 0, 0, 7, 0]), Some(FrameError::Truncated));
        assert_eq!(error(&[1, 0]), Some(FrameError::Truncated));
    }
}
