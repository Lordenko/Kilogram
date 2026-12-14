//! Кодек повідомлень D-Bus (специфікація D-Bus, «Message Protocol»): лише те, що потрібно
//! клієнту logind, але розбір — повний і канонічний.
//!
//! Байти приходять із сокета шини, тож це розбір недовірених даних (інваріант 10): без
//! індексації й неперевіреної арифметики (лінти модуля, `AUDIT.md` D21), з межами розміру й
//! глибини. Канонічність — вирівнювання лише нулями, `bool` лише 0 чи 1, рядки без NUL і в
//! UTF-8 — дає одне значення — одні байти, і фазинг звіряє `encode(decode(x)) == x`.

#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::fmt;

/// Найбільше повідомлення, яке ми приймаємо. Специфікація дозволяє 128 MiB, але logind шле
/// сотні байтів, а більший ліміт лише дав би комусь на шині змусити ядро виділити пам'ять.
pub const MAX_MESSAGE: usize = 1 << 20;

/// Глибина вкладення контейнерів і варіантів разом: специфікація дає по 32 масиви й 32
/// структури; варіанти рахуємо туди ж, щоб стек розбору був обмежений.
const MAX_DEPTH: usize = 64;

/// Найдовший підпис за специфікацією.
const MAX_SIGNATURE: usize = 255;

/// Найдовший масив за специфікацією.
const MAX_ARRAY: usize = 1 << 26;

/// Байти фіксованої частини заголовка до масиву полів.
const FIXED_HEADER: usize = 16;

/// Помилка кодека. Без вмісту повідомлення: воно могло б потрапити в журнал (інваріант 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WireError {
    /// Байтів менше, ніж каже довжина, чи забагато після повідомлення.
    Truncated,
    /// Повідомлення більше за [`MAX_MESSAGE`].
    TooLarge,
    /// Порушено формат: підпис, вирівнювання, рядок, поле заголовка.
    Malformed,
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Truncated => "d-bus message truncated",
            Self::TooLarge => "d-bus message too large",
            Self::Malformed => "malformed d-bus message",
        })
    }
}

impl std::error::Error for WireError {}

type Result<T> = std::result::Result<T, WireError>;

/// Тип зі підпису.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    /// Базовий тип: код із підпису (`y b n q i u x t d s o g h`).
    Basic(u8),
    /// `a…`
    Array(Box<Type>),
    /// `(…)`
    Struct(Vec<Type>),
    /// `{kv}` — лише як елемент масиву.
    DictEntry(Box<Type>, Box<Type>),
    /// `v`
    Variant,
}

impl Type {
    fn align(&self) -> usize {
        match self {
            Self::Basic(b'y' | b'g') | Self::Variant => 1,
            Self::Basic(b'n' | b'q') => 2,
            Self::Basic(b'x' | b't' | b'd') | Self::Struct(_) | Self::DictEntry(..) => 8,
            Self::Basic(_) | Self::Array(_) => 4,
        }
    }

    fn write_signature(&self, out: &mut String) {
        match self {
            Self::Basic(c) => out.push(char::from(*c)),
            Self::Array(t) => {
                out.push('a');
                t.write_signature(out);
            }
            Self::Struct(ts) => {
                out.push('(');
                for t in ts {
                    t.write_signature(out);
                }
                out.push(')');
            }
            Self::DictEntry(k, v) => {
                out.push('{');
                k.write_signature(out);
                v.write_signature(out);
                out.push('}');
            }
            Self::Variant => out.push('v'),
        }
    }
}

const BASIC: &[u8] = b"ybnqiuxtdsogh";

/// Розбирає підпис на повні типи. Межі — як у специфікації: до 255 байтів, до 32 масивів і
/// 32 структур углиб, структура не порожня, запис словника — лише в масиві й з базовим ключем.
pub fn parse_signature(sig: &str) -> Result<Vec<Type>> {
    if sig.len() > MAX_SIGNATURE {
        return Err(WireError::Malformed);
    }
    let mut p = SigParser {
        s: sig.as_bytes(),
        pos: 0,
    };
    let mut types = Vec::new();
    while p.pos < p.s.len() {
        types.push(p.one(0, 0, false)?);
    }
    Ok(types)
}

struct SigParser<'a> {
    s: &'a [u8],
    pos: usize,
}

impl SigParser<'_> {
    fn next(&mut self) -> Result<u8> {
        let c = *self.s.get(self.pos).ok_or(WireError::Malformed)?;
        self.pos = self.pos.checked_add(1).ok_or(WireError::Malformed)?;
        Ok(c)
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn one(&mut self, arrays: usize, structs: usize, in_array: bool) -> Result<Type> {
        match self.next()? {
            c if BASIC.contains(&c) => Ok(Type::Basic(c)),
            b'v' => Ok(Type::Variant),
            b'a' => {
                let arrays = arrays.checked_add(1).ok_or(WireError::Malformed)?;
                if arrays > 32 {
                    return Err(WireError::Malformed);
                }
                Ok(Type::Array(Box::new(self.one(arrays, structs, true)?)))
            }
            b'(' => {
                let structs = structs.checked_add(1).ok_or(WireError::Malformed)?;
                if structs > 32 {
                    return Err(WireError::Malformed);
                }
                let mut fields = Vec::new();
                while self.peek() != Some(b')') {
                    fields.push(self.one(arrays, structs, false)?);
                }
                self.next()?;
                if fields.is_empty() {
                    return Err(WireError::Malformed);
                }
                Ok(Type::Struct(fields))
            }
            b'{' if in_array => {
                let structs = structs.checked_add(1).ok_or(WireError::Malformed)?;
                if structs > 32 {
                    return Err(WireError::Malformed);
                }
                let key = self.one(arrays, structs, false)?;
                if !matches!(key, Type::Basic(_)) {
                    return Err(WireError::Malformed);
                }
                let value = self.one(arrays, structs, false)?;
                if self.next()? != b'}' {
                    return Err(WireError::Malformed);
                }
                Ok(Type::DictEntry(Box::new(key), Box::new(value)))
            }
            _ => Err(WireError::Malformed),
        }
    }
}

/// Значення D-Bus. `Double` — сирі біти: обчислень з ним немає, а канонічність `f64` через
/// NaN не тримається.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    Double(u64),
    Str(String),
    Path(String),
    Signature(String),
    /// Індекс дескриптора серед переданих із повідомленням.
    Fd(u32),
    /// Масив зі типом елемента: він потрібен і порожньому масиву.
    Array(Type, Vec<Value>),
    Struct(Vec<Value>),
    DictEntry(Box<Value>, Box<Value>),
    Variant(Box<Value>),
}

impl Value {
    /// Тип значення. Для масиву — збережений тип елемента.
    pub fn ty(&self) -> Type {
        match self {
            Self::Byte(_) => Type::Basic(b'y'),
            Self::Bool(_) => Type::Basic(b'b'),
            Self::I16(_) => Type::Basic(b'n'),
            Self::U16(_) => Type::Basic(b'q'),
            Self::I32(_) => Type::Basic(b'i'),
            Self::U32(_) => Type::Basic(b'u'),
            Self::I64(_) => Type::Basic(b'x'),
            Self::U64(_) => Type::Basic(b't'),
            Self::Double(_) => Type::Basic(b'd'),
            Self::Str(_) => Type::Basic(b's'),
            Self::Path(_) => Type::Basic(b'o'),
            Self::Signature(_) => Type::Basic(b'g'),
            Self::Fd(_) => Type::Basic(b'h'),
            Self::Array(t, _) => Type::Array(Box::new(t.clone())),
            Self::Struct(vs) => Type::Struct(vs.iter().map(Value::ty).collect()),
            Self::DictEntry(k, v) => Type::DictEntry(Box::new(k.ty()), Box::new(v.ty())),
            Self::Variant(_) => Type::Variant,
        }
    }
}

/// Підпис послідовності значень.
pub fn signature_of(values: &[Value]) -> String {
    let mut s = String::new();
    for v in values {
        v.ty().write_signature(&mut s);
    }
    s
}

/// Коди полів заголовка (специфікація, «Header Fields»).
pub mod field {
    pub const PATH: u8 = 1;
    pub const INTERFACE: u8 = 2;
    pub const MEMBER: u8 = 3;
    pub const ERROR_NAME: u8 = 4;
    pub const REPLY_SERIAL: u8 = 5;
    pub const DESTINATION: u8 = 6;
    pub const SENDER: u8 = 7;
    pub const SIGNATURE: u8 = 8;
    pub const UNIX_FDS: u8 = 9;
}

/// Вид повідомлення.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    MethodCall = 1,
    MethodReturn = 2,
    Error = 3,
    Signal = 4,
}

impl Kind {
    fn from_code(c: u8) -> Result<Self> {
        Ok(match c {
            1 => Self::MethodCall,
            2 => Self::MethodReturn,
            3 => Self::Error,
            4 => Self::Signal,
            _ => return Err(WireError::Malformed),
        })
    }
}

/// Повідомлення D-Bus. Поля заголовка зберігаються в порядку з дроту: так кодування
/// розібраного дає ті самі байти.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub big_endian: bool,
    pub kind: Kind,
    pub flags: u8,
    pub serial: u32,
    pub fields: Vec<(u8, Value)>,
    pub body: Vec<Value>,
}

/// Прапорець «відповідь не потрібна».
pub const NO_REPLY_EXPECTED: u8 = 0x1;

impl Message {
    fn new(kind: Kind, fields: Vec<(u8, Value)>, body: Vec<Value>) -> Self {
        let mut fields = fields;
        if !body.is_empty() {
            fields.push((field::SIGNATURE, Value::Signature(signature_of(&body))));
        }
        Self {
            big_endian: false,
            kind,
            flags: 0,
            serial: 0,
            fields,
            body,
        }
    }

    /// Виклик методу; `serial` ставить з'єднання при надсиланні.
    pub fn method_call(
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        body: Vec<Value>,
    ) -> Self {
        Self::new(
            Kind::MethodCall,
            vec![
                (field::PATH, Value::Path(path.into())),
                (field::INTERFACE, Value::Str(interface.into())),
                (field::MEMBER, Value::Str(member.into())),
                (field::DESTINATION, Value::Str(destination.into())),
            ],
            body,
        )
    }

    /// Сигнал.
    pub fn signal(path: &str, interface: &str, member: &str, body: Vec<Value>) -> Self {
        Self::new(
            Kind::Signal,
            vec![
                (field::PATH, Value::Path(path.into())),
                (field::INTERFACE, Value::Str(interface.into())),
                (field::MEMBER, Value::Str(member.into())),
            ],
            body,
        )
    }

    /// Відповідь на `call`.
    pub fn method_return(call: &Message, body: Vec<Value>) -> Self {
        let mut fields = vec![(field::REPLY_SERIAL, Value::U32(call.serial))];
        if let Some(sender) = call.sender() {
            fields.push((field::DESTINATION, Value::Str(sender.into())));
        }
        Self::new(Kind::MethodReturn, fields, body)
    }

    fn field(&self, code: u8) -> Option<&Value> {
        self.fields.iter().find(|(c, _)| *c == code).map(|(_, v)| v)
    }

    fn str_field(&self, code: u8) -> Option<&str> {
        match self.field(code) {
            Some(Value::Str(s) | Value::Path(s) | Value::Signature(s)) => Some(s),
            _ => None,
        }
    }

    pub fn path(&self) -> Option<&str> {
        self.str_field(field::PATH)
    }

    pub fn interface(&self) -> Option<&str> {
        self.str_field(field::INTERFACE)
    }

    pub fn member(&self) -> Option<&str> {
        self.str_field(field::MEMBER)
    }

    pub fn error_name(&self) -> Option<&str> {
        self.str_field(field::ERROR_NAME)
    }

    pub fn sender(&self) -> Option<&str> {
        self.str_field(field::SENDER)
    }

    pub fn reply_serial(&self) -> Option<u32> {
        match self.field(field::REPLY_SERIAL) {
            Some(Value::U32(s)) => Some(*s),
            _ => None,
        }
    }

    /// Скільки дескрипторів іде з повідомленням.
    pub fn unix_fds(&self) -> u32 {
        match self.field(field::UNIX_FDS) {
            Some(Value::U32(n)) => *n,
            _ => 0,
        }
    }

    /// Кодує повідомлення. Помилка — якщо значення недійсні (рядок з NUL, шлях не за
    /// граматикою) чи результат більший за [`MAX_MESSAGE`].
    pub fn encode(&self) -> Result<Vec<u8>> {
        check_header(self.kind, self.serial, &self.fields)?;
        let sig = self.str_field(field::SIGNATURE).unwrap_or("");
        if sig != signature_of(&self.body) {
            return Err(WireError::Malformed);
        }
        let mut body = Writer::new(self.big_endian);
        for v in &self.body {
            body.value(v, 0)?;
        }
        let body = body.buf;

        let mut w = Writer::new(self.big_endian);
        w.buf
            .extend_from_slice(&[if self.big_endian { b'B' } else { b'l' }]);
        w.buf.push(self.kind as u8);
        w.buf.push(self.flags);
        w.buf.push(1);
        w.u32(u32::try_from(body.len()).map_err(|_| WireError::TooLarge)?);
        w.u32(self.serial);
        let header_fields = Value::Array(
            Type::Struct(vec![Type::Basic(b'y'), Type::Variant]),
            self.fields
                .iter()
                .map(|(c, v)| {
                    Value::Struct(vec![Value::Byte(*c), Value::Variant(Box::new(v.clone()))])
                })
                .collect(),
        );
        w.value(&header_fields, 0)?;
        w.pad(8);
        w.buf.extend_from_slice(&body);
        if w.buf.len() > MAX_MESSAGE {
            return Err(WireError::TooLarge);
        }
        Ok(w.buf)
    }

    /// Розбирає рівно одне повідомлення.
    pub fn decode(buf: &[u8]) -> Result<Self> {
        let total = frame_len(buf)?.ok_or(WireError::Truncated)?;
        if total != buf.len() {
            return Err(WireError::Truncated);
        }
        let big_endian = match buf.first() {
            Some(b'l') => false,
            Some(b'B') => true,
            _ => return Err(WireError::Malformed),
        };
        let mut r = Reader {
            buf,
            pos: 1,
            be: big_endian,
        };
        let kind = Kind::from_code(r.byte()?)?;
        let flags = r.byte()?;
        if r.byte()? != 1 {
            return Err(WireError::Malformed);
        }
        let body_len = usize::try_from(r.u32()?).map_err(|_| WireError::TooLarge)?;
        let serial = r.u32()?;
        let header_ty = Type::Array(Box::new(Type::Struct(vec![
            Type::Basic(b'y'),
            Type::Variant,
        ])));
        let Value::Array(_, raw) = r.value(&header_ty, 0)? else {
            return Err(WireError::Malformed);
        };
        let mut fields = Vec::with_capacity(raw.len());
        for item in raw {
            let Value::Struct(mut pair) = item else {
                return Err(WireError::Malformed);
            };
            let (Some(Value::Variant(v)), Some(Value::Byte(code)), None) =
                (pair.pop(), pair.pop(), pair.pop())
            else {
                return Err(WireError::Malformed);
            };
            fields.push((code, *v));
        }
        check_header(kind, serial, &fields)?;
        r.align(8)?;

        let body_start = r.pos;
        if buf.len().checked_sub(body_start) != Some(body_len) {
            return Err(WireError::Truncated);
        }
        let sig = fields
            .iter()
            .find_map(|(c, v)| match (c, v) {
                (&field::SIGNATURE, Value::Signature(s)) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("");
        let types = parse_signature(sig)?;
        // Тіло вирівнюється від свого початку: він кратний 8, тож це те саме, що від початку
        // повідомлення.
        let mut b = Reader {
            buf: buf.get(body_start..).ok_or(WireError::Truncated)?,
            pos: 0,
            be: big_endian,
        };
        let mut body = Vec::with_capacity(types.len());
        for t in &types {
            body.push(b.value(t, 0)?);
        }
        if b.pos != b.buf.len() {
            return Err(WireError::Malformed);
        }
        Ok(Self {
            big_endian,
            kind,
            flags,
            serial,
            fields,
            body,
        })
    }
}

/// Скільки байтів займає повідомлення, що починається з `buf`: `None` — ще не видно
/// фіксованої частини заголовка.
pub fn frame_len(buf: &[u8]) -> Result<Option<usize>> {
    let Some(fixed) = buf.get(..FIXED_HEADER) else {
        return Ok(None);
    };
    let be = match fixed.first() {
        Some(b'l') => false,
        Some(b'B') => true,
        _ => return Err(WireError::Malformed),
    };
    let word = |at: usize| -> Result<usize> {
        let b: [u8; 4] = fixed
            .get(at..at.checked_add(4).ok_or(WireError::Malformed)?)
            .and_then(|s| s.try_into().ok())
            .ok_or(WireError::Malformed)?;
        let v = if be {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        };
        usize::try_from(v).map_err(|_| WireError::TooLarge)
    };
    let body = word(4)?;
    let fields = word(12)?;
    if body > MAX_MESSAGE || fields > MAX_MESSAGE {
        return Err(WireError::TooLarge);
    }
    // 16 + поля, вирівняні до 8, + тіло; усе менше за 3 MiB, тож без переповнення.
    let header = FIXED_HEADER
        .checked_add(fields)
        .and_then(|h| h.checked_next_multiple_of(8))
        .ok_or(WireError::TooLarge)?;
    let total = header.checked_add(body).ok_or(WireError::TooLarge)?;
    if total > MAX_MESSAGE {
        return Err(WireError::TooLarge);
    }
    Ok(Some(total))
}

/// Поля заголовка: відомі — свого типу й без повторів, обов'язкові для виду — на місці.
fn check_header(kind: Kind, serial: u32, fields: &[(u8, Value)]) -> Result<()> {
    if serial == 0 {
        return Err(WireError::Malformed);
    }
    let mut seen = 0u16;
    for (code, v) in fields {
        let ok = match code {
            &field::PATH => matches!(v, Value::Path(_)),
            &field::INTERFACE
            | &field::MEMBER
            | &field::ERROR_NAME
            | &field::DESTINATION
            | &field::SENDER => matches!(v, Value::Str(_)),
            &field::REPLY_SERIAL | &field::UNIX_FDS => matches!(v, Value::U32(_)),
            &field::SIGNATURE => matches!(v, Value::Signature(_)),
            // Невідомі поля специфікація велить пропускати.
            _ => true,
        };
        if !ok {
            return Err(WireError::Malformed);
        }
        if let Some(bit) = 1u16.checked_shl(u32::from(*code)) {
            if *code <= field::UNIX_FDS && seen & bit != 0 {
                return Err(WireError::Malformed);
            }
            seen |= bit;
        }
    }
    let has = |c: u8| fields.iter().any(|(code, _)| *code == c);
    let required: &[u8] = match kind {
        Kind::MethodCall => &[field::PATH, field::MEMBER],
        Kind::MethodReturn => &[field::REPLY_SERIAL],
        Kind::Error => &[field::ERROR_NAME, field::REPLY_SERIAL],
        Kind::Signal => &[field::PATH, field::INTERFACE, field::MEMBER],
    };
    if required.iter().all(|c| has(*c)) {
        Ok(())
    } else {
        Err(WireError::Malformed)
    }
}

/// Граматика шляху об'єкта: `/` чи `/a/b_c` без порожніх і кінцевого `/`.
fn valid_path(p: &str) -> bool {
    if p == "/" {
        return true;
    }
    let Some(rest) = p.strip_prefix('/') else {
        return false;
    };
    rest.split('/')
        .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    be: bool,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(WireError::Truncated)?;
        let s = self.buf.get(self.pos..end).ok_or(WireError::Truncated)?;
        self.pos = end;
        Ok(s)
    }

    /// Вирівнювання: пропущені байти мусять бути нулями.
    fn align(&mut self, n: usize) -> Result<()> {
        let target = self
            .pos
            .checked_next_multiple_of(n)
            .ok_or(WireError::Truncated)?;
        let gap = target.checked_sub(self.pos).ok_or(WireError::Truncated)?;
        if self.take(gap)?.iter().any(|b| *b != 0) {
            return Err(WireError::Malformed);
        }
        Ok(())
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.align(N)?;
        self.take(N)?.try_into().map_err(|_| WireError::Truncated)
    }

    fn byte(&mut self) -> Result<u8> {
        let [b] = self.array::<1>()?;
        Ok(b)
    }

    fn u16(&mut self) -> Result<u16> {
        let b = self.array::<2>()?;
        Ok(if self.be {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.array::<4>()?;
        Ok(if self.be {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    }

    fn u64(&mut self) -> Result<u64> {
        let b = self.array::<8>()?;
        Ok(if self.be {
            u64::from_be_bytes(b)
        } else {
            u64::from_le_bytes(b)
        })
    }

    /// Рядок довжиною `len` і NUL після нього; без NUL усередині й лише UTF-8.
    fn text(&mut self, len: usize) -> Result<String> {
        let bytes = self.take(len)?;
        if self.take(1)? != [0] || bytes.contains(&0) {
            return Err(WireError::Malformed);
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| WireError::Malformed)
    }

    fn value(&mut self, ty: &Type, depth: usize) -> Result<Value> {
        let depth = depth.checked_add(1).ok_or(WireError::Malformed)?;
        if depth > MAX_DEPTH {
            return Err(WireError::Malformed);
        }
        Ok(match ty {
            Type::Basic(b'y') => Value::Byte(self.byte()?),
            Type::Basic(b'b') => match self.u32()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(WireError::Malformed),
            },
            Type::Basic(b'n') => Value::I16(i16::from_ne_bytes(self.u16()?.to_ne_bytes())),
            Type::Basic(b'q') => Value::U16(self.u16()?),
            Type::Basic(b'i') => Value::I32(i32::from_ne_bytes(self.u32()?.to_ne_bytes())),
            Type::Basic(b'u') => Value::U32(self.u32()?),
            Type::Basic(b'x') => Value::I64(i64::from_ne_bytes(self.u64()?.to_ne_bytes())),
            Type::Basic(b't') => Value::U64(self.u64()?),
            Type::Basic(b'd') => Value::Double(self.u64()?),
            Type::Basic(b'h') => Value::Fd(self.u32()?),
            Type::Basic(b's') => {
                let len = usize::try_from(self.u32()?).map_err(|_| WireError::TooLarge)?;
                Value::Str(self.text(len)?)
            }
            Type::Basic(b'o') => {
                let len = usize::try_from(self.u32()?).map_err(|_| WireError::TooLarge)?;
                let p = self.text(len)?;
                if !valid_path(&p) {
                    return Err(WireError::Malformed);
                }
                Value::Path(p)
            }
            Type::Basic(b'g') => {
                let len = usize::from(self.byte()?);
                let s = self.text(len)?;
                parse_signature(&s)?;
                Value::Signature(s)
            }
            Type::Basic(_) => return Err(WireError::Malformed),
            Type::Array(elem) => {
                let len = usize::try_from(self.u32()?).map_err(|_| WireError::TooLarge)?;
                if len > MAX_ARRAY {
                    return Err(WireError::TooLarge);
                }
                self.align(elem.align())?;
                let end = self.pos.checked_add(len).ok_or(WireError::Truncated)?;
                if end > self.buf.len() {
                    return Err(WireError::Truncated);
                }
                let mut items = Vec::new();
                while self.pos < end {
                    items.push(self.value(elem, depth)?);
                }
                if self.pos != end {
                    return Err(WireError::Malformed);
                }
                Value::Array((**elem).clone(), items)
            }
            Type::Struct(fields) => {
                self.align(8)?;
                let mut vs = Vec::with_capacity(fields.len());
                for f in fields {
                    vs.push(self.value(f, depth)?);
                }
                Value::Struct(vs)
            }
            Type::DictEntry(k, v) => {
                self.align(8)?;
                let key = self.value(k, depth)?;
                let value = self.value(v, depth)?;
                Value::DictEntry(Box::new(key), Box::new(value))
            }
            Type::Variant => {
                let len = usize::from(self.byte()?);
                let sig = self.text(len)?;
                let mut types = parse_signature(&sig)?;
                let (Some(t), true) = (types.pop(), types.is_empty()) else {
                    return Err(WireError::Malformed);
                };
                Value::Variant(Box::new(self.value(&t, depth)?))
            }
        })
    }
}

struct Writer {
    buf: Vec<u8>,
    be: bool,
}

impl Writer {
    fn new(be: bool) -> Self {
        Self {
            buf: Vec::new(),
            be,
        }
    }

    fn pad(&mut self, n: usize) {
        while !self.buf.len().is_multiple_of(n) {
            self.buf.push(0);
        }
    }

    fn u16(&mut self, v: u16) {
        self.pad(2);
        let b = if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }

    fn u32(&mut self, v: u32) {
        self.pad(4);
        let b = if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }

    fn u64(&mut self, v: u64) {
        self.pad(8);
        let b = if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }

    fn text_u32(&mut self, s: &str) -> Result<()> {
        if s.contains('\0') {
            return Err(WireError::Malformed);
        }
        self.u32(u32::try_from(s.len()).map_err(|_| WireError::TooLarge)?);
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
        Ok(())
    }

    fn text_u8(&mut self, s: &str) -> Result<()> {
        parse_signature(s)?;
        self.buf
            .push(u8::try_from(s.len()).map_err(|_| WireError::Malformed)?);
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
        Ok(())
    }

    fn value(&mut self, v: &Value, depth: usize) -> Result<()> {
        let depth = depth.checked_add(1).ok_or(WireError::Malformed)?;
        if depth > MAX_DEPTH || self.buf.len() > MAX_MESSAGE {
            return Err(WireError::TooLarge);
        }
        match v {
            Value::Byte(b) => self.buf.push(*b),
            Value::Bool(b) => self.u32(u32::from(*b)),
            Value::I16(n) => self.u16(u16::from_ne_bytes(n.to_ne_bytes())),
            Value::U16(n) => self.u16(*n),
            Value::I32(n) => self.u32(u32::from_ne_bytes(n.to_ne_bytes())),
            Value::U32(n) | Value::Fd(n) => self.u32(*n),
            Value::I64(n) => self.u64(u64::from_ne_bytes(n.to_ne_bytes())),
            Value::U64(n) | Value::Double(n) => self.u64(*n),
            Value::Str(s) => self.text_u32(s)?,
            Value::Path(p) => {
                if !valid_path(p) {
                    return Err(WireError::Malformed);
                }
                self.text_u32(p)?;
            }
            Value::Signature(s) => self.text_u8(s)?,
            Value::Array(elem, items) => {
                self.u32(0);
                let len_at = self.buf.len().checked_sub(4).ok_or(WireError::Malformed)?;
                self.pad(elem.align());
                let start = self.buf.len();
                for item in items {
                    if item.ty() != *elem {
                        return Err(WireError::Malformed);
                    }
                    self.value(item, depth)?;
                }
                let len = self
                    .buf
                    .len()
                    .checked_sub(start)
                    .ok_or(WireError::Malformed)?;
                let len = u32::try_from(len).map_err(|_| WireError::TooLarge)?;
                let b = if self.be {
                    len.to_be_bytes()
                } else {
                    len.to_le_bytes()
                };
                let len_end = len_at.checked_add(4).ok_or(WireError::Malformed)?;
                self.buf
                    .get_mut(len_at..len_end)
                    .ok_or(WireError::Malformed)?
                    .copy_from_slice(&b);
            }
            Value::Struct(vs) => {
                if vs.is_empty() {
                    return Err(WireError::Malformed);
                }
                self.pad(8);
                for v in vs {
                    self.value(v, depth)?;
                }
            }
            Value::DictEntry(k, val) => {
                if !matches!(k.ty(), Type::Basic(_)) {
                    return Err(WireError::Malformed);
                }
                self.pad(8);
                self.value(k, depth)?;
                self.value(val, depth)?;
            }
            Value::Variant(inner) => {
                let mut sig = String::new();
                inner.ty().write_signature(&mut sig);
                self.text_u8(&sig)?;
                self.value(inner, depth)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    #[test]
    fn method_call_round_trips() {
        let mut m = Message::method_call(
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "Inhibit",
            vec![
                Value::Str("sleep".into()),
                Value::Str("Kilogram".into()),
                Value::Str("Lock before sleep".into()),
                Value::Str("delay".into()),
            ],
        );
        m.serial = 7;
        let bytes = m.encode().unwrap();
        assert_eq!(frame_len(&bytes).unwrap(), Some(bytes.len()));
        let back = Message::decode(&bytes).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.member(), Some("Inhibit"));
        assert_eq!(back.encode().unwrap(), bytes);
    }

    #[test]
    fn known_bytes_from_the_spec_layout() {
        // Сигнал без тіла, зібраний вручну за специфікацією: заголовок 16 Б, масив полів,
        // вирівнювання до 8.
        let mut m = Message::signal("/a", "b.c", "D", vec![]);
        m.serial = 1;
        let bytes = m.encode().unwrap();
        assert_eq!(&bytes[..4], b"l\x04\x00\x01");
        assert_eq!(&bytes[4..8], &0u32.to_le_bytes());
        assert_eq!(&bytes[8..12], &1u32.to_le_bytes());
        assert_eq!(bytes.len() % 8, 0);
        // Поле PATH: код 1, підпис "o", довжина 2, "/a\0".
        assert_eq!(&bytes[16..28], b"\x01\x01o\x00\x02\x00\x00\x00/a\x00\x00");
    }

    #[test]
    fn big_endian_and_containers_round_trip() {
        let mut m = Message::signal(
            "/x",
            "i.f",
            "M",
            vec![
                Value::Array(
                    Type::DictEntry(Box::new(Type::Basic(b's')), Box::new(Type::Variant)),
                    vec![Value::DictEntry(
                        Box::new(Value::Str("k".into())),
                        Box::new(Value::Variant(Box::new(Value::U64(5)))),
                    )],
                ),
                Value::Array(Type::Basic(b't'), vec![]),
                Value::Struct(vec![Value::Bool(true), Value::Byte(3), Value::I16(-2)]),
                Value::Fd(0),
            ],
        );
        m.big_endian = true;
        m.serial = 9;
        let bytes = m.encode().unwrap();
        assert_eq!(Message::decode(&bytes).unwrap(), m);
    }

    #[test]
    fn rejects_non_canonical_and_malformed() {
        let mut m = Message::signal("/a", "b.c", "D", vec![Value::Bool(true)]);
        m.serial = 1;
        let good = m.encode().unwrap();
        // bool = 2
        let mut bad = good.clone();
        let at = bad.len() - 4;
        bad[at] = 2;
        assert_eq!(Message::decode(&bad), Err(WireError::Malformed));
        // ненульове вирівнювання між заголовком і тілом
        let mut bad = good.clone();
        let fields_len = u32::from_le_bytes(bad[12..16].try_into().unwrap()) as usize;
        if !(16 + fields_len).is_multiple_of(8) {
            bad[16 + fields_len] = 1;
            assert_eq!(Message::decode(&bad), Err(WireError::Malformed));
        }
        // обрізане
        assert_eq!(
            Message::decode(&good[..good.len() - 1]),
            Err(WireError::Truncated)
        );
        // serial 0
        let mut bad = good.clone();
        bad[8..12].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(Message::decode(&bad), Err(WireError::Malformed));
        // сигнал без MEMBER
        let mut s = Message::signal("/a", "b.c", "D", vec![]);
        s.serial = 1;
        s.fields.retain(|(c, _)| *c != field::MEMBER);
        assert_eq!(s.encode(), Err(WireError::Malformed));
    }

    #[test]
    fn oversized_frame_is_refused_before_reading() {
        let mut head = [0u8; 16];
        head[0] = b'l';
        head[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(frame_len(&head), Err(WireError::TooLarge));
        assert_eq!(frame_len(&head[..15]), Ok(None));
    }

    #[test]
    fn signature_limits() {
        assert!(parse_signature("a{sv}").is_ok());
        assert!(parse_signature("{sv}").is_err());
        assert!(parse_signature("a{vs}").is_err());
        assert!(parse_signature("()").is_err());
        assert!(parse_signature("(i").is_err());
        assert!(
            parse_signature(
                &"a".repeat(33)
                    .chars()
                    .chain("y".chars())
                    .collect::<String>()
            )
            .is_err()
        );
        assert!(
            parse_signature(
                &"a".repeat(32)
                    .chars()
                    .chain("y".chars())
                    .collect::<String>()
            )
            .is_ok()
        );
        assert!(parse_signature(&"y".repeat(256)).is_err());
    }

    #[test]
    fn path_grammar() {
        for ok in ["/", "/a", "/org/freedesktop/login1/session/_31"] {
            assert!(valid_path(ok), "{ok}");
        }
        for bad in ["", "a", "/a/", "//", "/a-b", "/a/./b"] {
            assert!(!valid_path(bad), "{bad}");
        }
    }
}
