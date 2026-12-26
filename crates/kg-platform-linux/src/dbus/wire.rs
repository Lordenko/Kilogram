//! Кодек повідомлень D-Bus (специфікація D-Bus, «Message Protocol»): лише те, що потрібно
//! клієнтам logind і порталу, але розбір — повний і канонічний.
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

/// Найбільше повідомлення, яке ми розбираємо. logind шле сотні байтів; більше — з'єднання
/// пропускає, не розбираючи (`conn`), а не рветься: інакше будь-хто на шині міг би рвати
/// його знову й знову (`AUDIT.md` P8).
pub const MAX_MESSAGE: usize = 64 << 10;

/// Найбільше повідомлення за специфікацією (128 MiB). Більша довжина в заголовку — не
/// повідомлення D-Bus, а розсинхронізований потік.
pub const MAX_WIRE: usize = 1 << 27;

/// Глибина вкладення контейнерів (масиви, структури, записи словника, варіанти) — як у
/// специфікації: 64 разом. Лист глибини не додає.
const MAX_DEPTH: usize = 64;

/// Бюджет розбору — вузлів на байт входу. Кожне значення коштує вузол, а масив — ще й вузли
/// свого типу елемента: так порожній масив із довгим типом не роздує 4 байти дроту в
/// кілобайти купи (`AUDIT.md` P8).
const BUDGET_PER_BYTE: usize = 4;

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
    /// Повідомлення більше за [`MAX_MESSAGE`] чи розбір виходить за бюджет.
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
    /// Вузлів у типі — ціна копії типу в бюджеті розбору.
    fn nodes(&self) -> usize {
        match self {
            Self::Basic(_) | Self::Variant => 1,
            Self::Array(t) => t.nodes().saturating_add(1),
            Self::Struct(ts) => ts.iter().fold(1usize, |n, t| n.saturating_add(t.nodes())),
            Self::DictEntry(k, v) => k.nodes().saturating_add(v.nodes()).saturating_add(1),
        }
    }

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

/// Вид повідомлення. Невідомий вид специфікація велить пропускати, а не рвати з'єднання:
/// він розбирається як [`Kind::Other`], і логіка його ігнорує.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    MethodCall,
    MethodReturn,
    Error,
    Signal,
    Other(u8),
}

impl Kind {
    fn from_code(c: u8) -> Result<Self> {
        Ok(match c {
            0 => return Err(WireError::Malformed),
            1 => Self::MethodCall,
            2 => Self::MethodReturn,
            3 => Self::Error,
            4 => Self::Signal,
            c => Self::Other(c),
        })
    }

    fn code(self) -> u8 {
        match self {
            Self::MethodCall => 1,
            Self::MethodReturn => 2,
            Self::Error => 3,
            Self::Signal => 4,
            Self::Other(c) => c,
        }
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

    /// Відмова на `call`: лише назва помилки, без пояснень.
    pub fn error(call: &Message, name: &str) -> Self {
        let mut refusal = Self::method_return(call, Vec::new());
        refusal.kind = Kind::Error;
        let name = Value::Str(name.into());
        refusal.fields.push((field::ERROR_NAME, name));
        refusal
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
        w.buf.push(self.kind.code());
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

    /// Розбирає рівно одне повідомлення, не більше за [`MAX_MESSAGE`].
    pub fn decode(buf: &[u8]) -> Result<Self> {
        if buf.len() > MAX_MESSAGE {
            return Err(WireError::TooLarge);
        }
        let total = frame_len(buf)?.ok_or(WireError::Truncated)?;
        if total != buf.len() {
            return Err(WireError::Truncated);
        }
        let h = Header::decode(buf)?;
        if buf.len().checked_sub(h.body_start) != Some(h.body_len) {
            return Err(WireError::Truncated);
        }
        let sig = h
            .fields
            .iter()
            .find_map(|(c, v)| match (c, v) {
                (&field::SIGNATURE, Value::Signature(s)) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("");
        let types = parse_signature(sig)?;
        // Тіло вирівнюється від свого початку: він кратний 8, тож це те саме, що від початку
        // повідомлення.
        let mut b = Reader::new(
            buf.get(h.body_start..).ok_or(WireError::Truncated)?,
            h.big_endian,
        );
        let mut body = Vec::with_capacity(types.len());
        for t in &types {
            body.push(b.value(t, 0)?);
        }
        if b.pos != b.buf.len() {
            return Err(WireError::Malformed);
        }
        Ok(Self {
            big_endian: h.big_endian,
            kind: h.kind,
            flags: h.flags,
            serial: h.serial,
            fields: h.fields,
            body,
        })
    }
}

/// Заголовок без тіла: його досить, щоб знати, скільки дескрипторів іде з повідомленням,
/// яке ми не розбиратимемо.
struct Header {
    big_endian: bool,
    kind: Kind,
    flags: u8,
    serial: u32,
    body_len: usize,
    fields: Vec<(u8, Value)>,
    body_start: usize,
}

impl Header {
    fn decode(buf: &[u8]) -> Result<Self> {
        let big_endian = match buf.first() {
            Some(b'l') => false,
            Some(b'B') => true,
            _ => return Err(WireError::Malformed),
        };
        let mut r = Reader::new(buf, big_endian);
        r.pos = 1;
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
        Ok(Self {
            big_endian,
            kind,
            flags,
            serial,
            body_len,
            fields,
            body_start: r.pos,
        })
    }
}

/// Довжина заголовка (фіксована частина, поля, вирівнювання) повідомлення, що починається з
/// `buf`: `None` — ще не видно фіксованої частини.
pub fn header_len(buf: &[u8]) -> Result<Option<usize>> {
    let Some((_, fields)) = lengths(buf)? else {
        return Ok(None);
    };
    FIXED_HEADER
        .checked_add(fields)
        .and_then(|h| h.checked_next_multiple_of(8))
        .map(Some)
        .ok_or(WireError::TooLarge)
}

/// Скільки дескрипторів оголошує заголовок. `buf` — щонайменше [`header_len`] байтів.
/// Для повідомлення, яке ми пропускаємо, не розбираючи: його дескриптори треба закрити, а
/// не віддати наступному.
pub fn header_fds(buf: &[u8]) -> Result<u32> {
    let len = header_len(buf)?.ok_or(WireError::Truncated)?;
    let h = Header::decode(buf.get(..len).ok_or(WireError::Truncated)?)?;
    Ok(h.fields
        .iter()
        .find_map(|(c, v)| match (c, v) {
            (&field::UNIX_FDS, Value::U32(n)) => Some(*n),
            _ => None,
        })
        .unwrap_or(0))
}

/// Скільки байтів займає повідомлення, що починається з `buf`: `None` — ще не видно
/// фіксованої частини заголовка. Може бути більше за [`MAX_MESSAGE`] — таке з'єднання
/// пропускає; більше за [`MAX_WIRE`] — помилка.
pub fn frame_len(buf: &[u8]) -> Result<Option<usize>> {
    let Some((body, _)) = lengths(buf)? else {
        return Ok(None);
    };
    let header = header_len(buf)?.ok_or(WireError::Truncated)?;
    let total = header.checked_add(body).ok_or(WireError::TooLarge)?;
    if total > MAX_WIRE {
        return Err(WireError::TooLarge);
    }
    Ok(Some(total))
}

/// Довжини тіла й масиву полів із фіксованої частини заголовка.
fn lengths(buf: &[u8]) -> Result<Option<(usize, usize)>> {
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
    if body > MAX_WIRE || fields > MAX_WIRE {
        return Err(WireError::TooLarge);
    }
    Ok(Some((body, fields)))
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
        Kind::Other(_) => &[],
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
    budget: usize,
}

/// Наступний рівень вкладення контейнера.
fn deeper(depth: usize) -> Result<usize> {
    let depth = depth.checked_add(1).ok_or(WireError::Malformed)?;
    if depth > MAX_DEPTH {
        return Err(WireError::Malformed);
    }
    Ok(depth)
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8], be: bool) -> Self {
        Self {
            buf,
            pos: 0,
            be,
            budget: buf.len().saturating_mul(BUDGET_PER_BYTE).saturating_add(64),
        }
    }

    fn spend(&mut self, n: usize) -> Result<()> {
        self.budget = self.budget.checked_sub(n).ok_or(WireError::TooLarge)?;
        Ok(())
    }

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
        self.spend(1)?;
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
                let depth = deeper(depth)?;
                self.spend(elem.nodes())?;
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
                let depth = deeper(depth)?;
                self.align(8)?;
                let mut vs = Vec::with_capacity(fields.len());
                for f in fields {
                    vs.push(self.value(f, depth)?);
                }
                Value::Struct(vs)
            }
            Type::DictEntry(k, v) => {
                let depth = deeper(depth)?;
                self.align(8)?;
                let key = self.value(k, depth)?;
                let value = self.value(v, depth)?;
                Value::DictEntry(Box::new(key), Box::new(value))
            }
            Type::Variant => {
                let depth = deeper(depth)?;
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
        if self.buf.len() > MAX_MESSAGE {
            return Err(WireError::TooLarge);
        }
        let depth = match v {
            Value::Array(..) | Value::Struct(_) | Value::DictEntry(..) | Value::Variant(_) => {
                deeper(depth)?
            }
            _ => depth,
        };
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
        // Більше за MAX_MESSAGE, але в межах специфікації: довжину видно, розбору немає.
        let body = u32::try_from(MAX_MESSAGE).unwrap();
        head[4..8].copy_from_slice(&body.to_le_bytes());
        assert_eq!(frame_len(&head), Ok(Some(16 + MAX_MESSAGE)));
        assert_eq!(
            Message::decode(&vec![b'l'; MAX_MESSAGE + 1]),
            Err(WireError::TooLarge)
        );
        assert_eq!(frame_len(&head[..15]), Ok(None));
    }

    /// Сигнал із тілом — масивом `n` порожніх масивів структур із `width` байтів.
    fn empty_arrays(width: usize, n: usize) -> Vec<u8> {
        let st = Type::Struct(vec![Type::Basic(b'y'); width]);
        let inner = Value::Array(st.clone(), vec![]);
        let outer = Value::Array(Type::Array(Box::new(st)), vec![inner; n]);
        let mut m = Message::signal("/a", "b.c", "D", vec![outer]);
        m.serial = 1;
        m.encode().unwrap()
    }

    #[test]
    fn empty_arrays_with_a_long_type_run_out_of_budget() {
        // Кожен порожній внутрішній масив — 8 байтів дроту, але тип на ~240 вузлів: без
        // бюджету це кілобайти купи на кожні 8 байтів.
        assert_eq!(
            Message::decode(&empty_arrays(240, 1000)).unwrap_err(),
            WireError::TooLarge
        );
        // Той самий вигляд із коротким типом — у межах бюджету.
        assert!(Message::decode(&empty_arrays(1, 1000)).is_ok());
    }

    #[test]
    fn nesting_limit_is_64_containers() {
        let nest = |n: usize| {
            let mut v = Value::Byte(1);
            for _ in 0..n {
                v = Value::Variant(Box::new(v));
            }
            v
        };
        let mut m = Message::signal("/a", "b.c", "D", vec![nest(64)]);
        m.serial = 1;
        let bytes = m.encode().unwrap();
        assert_eq!(Message::decode(&bytes).unwrap().encode().unwrap(), bytes);
        let mut m = Message::signal("/a", "b.c", "D", vec![nest(65)]);
        m.serial = 1;
        assert_eq!(m.encode().unwrap_err(), WireError::Malformed);
    }

    #[test]
    fn unknown_message_kind_is_kept_not_refused() {
        let mut m = Message::signal("/a", "b.c", "D", vec![]);
        m.serial = 1;
        let mut bytes = m.encode().unwrap();
        bytes[1] = 9;
        let d = Message::decode(&bytes).unwrap();
        assert_eq!(d.kind, Kind::Other(9));
        assert_eq!(d.encode().unwrap(), bytes);
        bytes[1] = 0;
        assert_eq!(Message::decode(&bytes).unwrap_err(), WireError::Malformed);
    }

    #[test]
    fn header_helpers_see_fds_without_the_body() {
        let mut m = Message::signal("/a", "b.c", "D", vec![Value::Fd(0)]);
        m.serial = 1;
        m.fields.push((field::UNIX_FDS, Value::U32(3)));
        let bytes = m.encode().unwrap();
        let h = header_len(&bytes).unwrap().unwrap();
        assert!(h < bytes.len() && h.is_multiple_of(8));
        assert_eq!(header_fds(&bytes[..h]).unwrap(), 3);
        assert_eq!(frame_len(&bytes).unwrap(), Some(bytes.len()));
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
