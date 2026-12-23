//! Розбір JSON із місцем кожного значення: помилку мусить бути видно і людині, і нейронці.
//!
//! Власний, а не `serde_json`: той каже про перше, що не збіглось із типом, а тут потрібні всі
//! помилки одразу, повтори ключів і номер рядка. Поблажки — лише ті, які нейронки роблять
//! постійно: коментарі й кома перед дужкою.

use crate::problem::Problem;

/// Вкладеність: дерево віджетів бере по два рівні на вузол.
const DEPTH_MAX: usize = 64;
/// Членів в одному об'єкті чи списку: повтори ключів шукаємо перебором, і мільйон їх повісив би
/// вікно. У найбільшому законному — кольори однієї теми.
const MEMBERS_MAX: usize = 1000;

/// Значення з рядком, де воно починається.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub line: u32,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Node>),
    /// У порядку файла; ключі не повторюються.
    Map(Vec<(String, Node)>),
}

impl Node {
    /// Як назвати побачене в помилці.
    pub fn seen(&self) -> String {
        match &self.value {
            Value::Null => "null".to_owned(),
            Value::Bool(flag) => flag.to_string(),
            Value::Number(number) => number.to_string(),
            Value::Text(text) => format!("\"{}\"", shorten(text)),
            Value::List(items) => format!("a list of {}", items.len()),
            Value::Map(_) => "an object".to_owned(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        match &self.value {
            Value::Map(entries) => entries
                .iter()
                .find_map(|(name, node)| (name == key).then_some(node)),
            _ => None,
        }
    }
}

/// Показуване з чужого файла: коротке й без керівних символів — воно йде на екран і в чат.
pub fn shorten(text: &str) -> String {
    const SHOWN: usize = 40;
    let mut short: String = text
        .chars()
        .filter(|c| !is_hidden(*c))
        .take(SHOWN)
        .collect();
    if text.chars().count() > SHOWN {
        short.push('…');
    }
    short
}

/// Символи, які міняють сусідній текст або не мають вигляду.
pub const fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// Розбирає весь текст: одне значення й нічого після нього.
pub fn parse(text: &str) -> Result<Node, Problem> {
    let mut reader = Reader {
        rest: text.strip_prefix('\u{feff}').unwrap_or(text),
        line: 1,
    };
    let node = reader.value(0)?;
    reader.skip()?;
    match reader.rest.chars().next() {
        None => Ok(node),
        Some(c) => Err(reader.fail("the end of the file", c)),
    }
}

struct Reader<'a> {
    rest: &'a str,
    line: u32,
}

impl Reader<'_> {
    fn fail(&self, expected: &str, got: char) -> Problem {
        self.wrong(expected, &format!("`{}`", shorten(&got.to_string())))
    }

    fn wrong(&self, expected: &str, got: &str) -> Problem {
        Problem::error("", self.line, expected, got)
    }

    fn next(&mut self) -> Option<char> {
        let mut chars = self.rest.chars();
        let c = chars.next()?;
        self.rest = chars.as_str();
        if c == '\n' {
            self.line = self.line.saturating_add(1);
        }
        Some(c)
    }

    fn eat(&mut self, token: &str) -> bool {
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    /// Пробіли й коментарі.
    fn skip(&mut self) -> Result<(), Problem> {
        loop {
            if self.rest.starts_with([' ', '\t', '\r', '\n']) {
                self.next();
            } else if self.eat("//") {
                while !self.rest.is_empty() && !self.rest.starts_with('\n') {
                    self.next();
                }
            } else if self.eat("/*") {
                while !self.eat("*/") {
                    if self.next().is_none() {
                        return Err(self.wrong("`*/`", "the end of the file"));
                    }
                }
            } else {
                return Ok(());
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Node, Problem> {
        self.skip()?;
        if depth > DEPTH_MAX {
            return Err(self.wrong(&format!("at most {DEPTH_MAX} nested levels"), "more"));
        }
        let line = self.line;
        let value = match self.rest.chars().next() {
            Some('{') => self.map(depth)?,
            Some('[') => self.list(depth)?,
            Some('"') => Value::Text(self.text()?),
            Some('-' | '0'..='9') => self.number()?,
            _ if self.eat("true") => Value::Bool(true),
            _ if self.eat("false") => Value::Bool(false),
            _ if self.eat("null") => Value::Null,
            Some(c) => return Err(self.fail("a JSON value", c)),
            None => return Err(self.wrong("a JSON value", "the end of the file")),
        };
        Ok(Node { line, value })
    }

    fn list(&mut self, depth: usize) -> Result<Value, Problem> {
        self.next();
        let mut items = Vec::new();
        loop {
            self.skip()?;
            if self.eat("]") {
                return Ok(Value::List(items));
            }
            if items.len() >= MEMBERS_MAX {
                return Err(self.wrong(&format!("at most {MEMBERS_MAX} items"), "more"));
            }
            items.push(self.value(depth.saturating_add(1))?);
            self.skip()?;
            if !self.eat(",") && !self.rest.starts_with(']') {
                return Err(self.missing("`,` or `]`"));
            }
        }
    }

    fn map(&mut self, depth: usize) -> Result<Value, Problem> {
        self.next();
        let mut entries: Vec<(String, Node)> = Vec::new();
        loop {
            self.skip()?;
            if self.eat("}") {
                return Ok(Value::Map(entries));
            }
            if !self.rest.starts_with('"') {
                return Err(self.missing("a key in double quotes or `}`"));
            }
            if entries.len() >= MEMBERS_MAX {
                return Err(self.wrong(&format!("at most {MEMBERS_MAX} keys"), "more"));
            }
            let line = self.line;
            let key = self.text()?;
            if entries.iter().any(|(name, _)| *name == key) {
                let got = format!("\"{}\" again", shorten(&key));
                return Err(Problem::error("", line, "each key once", &got));
            }
            self.skip()?;
            if !self.eat(":") {
                return Err(self.missing("`:`"));
            }
            let node = self.value(depth.saturating_add(1))?;
            entries.push((key, node));
            self.skip()?;
            if !self.eat(",") && !self.rest.starts_with('}') {
                return Err(self.missing("`,` or `}`"));
            }
        }
    }

    fn missing(&self, expected: &str) -> Problem {
        match self.rest.chars().next() {
            Some(c) => self.fail(expected, c),
            None => self.wrong(expected, "the end of the file"),
        }
    }

    fn number(&mut self) -> Result<Value, Problem> {
        let end = self
            .rest
            .find(|c: char| !matches!(c, '0'..='9' | '-' | '+' | '.' | 'e' | 'E'))
            .unwrap_or(self.rest.len());
        let (digits, rest) = self.rest.split_at(end);
        // `f64` приймає й те, чого JSON не має: `1.`, `+1`, `01`.
        let body = digits.strip_prefix('-').unwrap_or(digits);
        let whole = body.split(['.', 'e', 'E']).next().unwrap_or_default();
        let strict = !whole.is_empty()
            && whole.bytes().all(|b| b.is_ascii_digit())
            && (whole == "0" || !whole.starts_with('0'))
            && !body.ends_with('.')
            && !body.contains(".e")
            && !body.contains(".E");
        match digits.parse::<f64>() {
            Ok(number) if strict && number.is_finite() => {
                self.rest = rest;
                Ok(Value::Number(number))
            }
            _ => Err(self.wrong("a number", &format!("`{}`", shorten(digits)))),
        }
    }

    fn text(&mut self) -> Result<String, Problem> {
        self.next();
        let mut text = String::new();
        loop {
            match self.next() {
                None => return Err(self.wrong("a closing `\"`", "the end of the file")),
                Some('"') => return Ok(text),
                Some('\\') => text.push(self.escape()?),
                Some(c) if c < ' ' => {
                    return Err(self.wrong("a closing `\"`", "a line break or a control character"));
                }
                Some(c) => text.push(c),
            }
        }
    }

    fn escape(&mut self) -> Result<char, Problem> {
        Ok(match self.next() {
            Some(c @ ('"' | '\\' | '/')) => c,
            Some('b') => '\u{8}',
            Some('f') => '\u{c}',
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('u') => {
                let first = self.hex()?;
                let code = match first {
                    0xd800..=0xdbff if self.eat("\\u") => {
                        let second = self.hex()?;
                        if !(0xdc00..=0xdfff).contains(&second) {
                            return Err(self.wrong("a surrogate pair", "half of it"));
                        }
                        0x1_0000_u32.wrapping_add((first & 0x3ff) << 10 | (second & 0x3ff))
                    }
                    _ => first,
                };
                char::from_u32(code)
                    .ok_or_else(|| self.wrong("a character code", &format!("{code:x}")))?
            }
            Some(c) => return Err(self.fail("an escape such as `\\n`", c)),
            None => return Err(self.wrong("an escape", "the end of the file")),
        })
    }

    fn hex(&mut self) -> Result<u32, Problem> {
        let mut code = 0;
        for _ in 0..4 {
            let digit = self.next().and_then(|c| c.to_digit(16));
            let Some(digit) = digit else {
                return Err(self.wrong("four hex digits", "something else"));
            };
            code = code << 4 | digit;
        }
        Ok(code)
    }
}
