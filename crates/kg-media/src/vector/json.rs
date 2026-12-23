//! Найменший розбір JSON для векторних стікерів: межі глибини й кількості — під час розбору, рядки
//! лише позичені, числа лише скінченні. Повноти `serde_json` тут не треба, а довіри — ніякої.

/// Глибше справжні стікери не вкладають.
const DEPTH: usize = 64;
/// Вузлів у всьому файлі: у найбільших стікерів — десятки тисяч.
const NODES: usize = 400_000;
/// Більшого числа в стікері на 512 пікселів не буває, а з меншими не переповнюється жодна дія далі.
const BIGGEST: f32 = 1e6;

/// Значення. Рядки — як у файлі, з екрануванням: порівнюють їх лише між собою.
pub enum Json<'a> {
    Nothing,
    Flag(bool),
    Number(f32),
    Text(&'a [u8]),
    List(Vec<Self>),
    Map(Vec<(&'a [u8], Self)>),
}

impl<'a> Json<'a> {
    /// Розбирає весь файл; зайве після значення — теж помилка.
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut reader = Reader {
            rest: bytes,
            nodes: NODES,
        };
        let value = reader.value(DEPTH)?;
        reader.peek().is_none().then_some(value)
    }

    /// Поле за назвою. Перше з однакових: справжні файли таких не мають.
    pub fn get(&self, name: &str) -> Option<&Self> {
        let Self::Map(fields) = self else {
            return None;
        };
        let mut fields = fields.iter();
        let found = fields.find(|(key, _)| *key == name.as_bytes());
        found.map(|(_, value)| value)
    }

    pub fn list(&self) -> Option<&[Self]> {
        match self {
            Self::List(list) => Some(list),
            _ => None,
        }
    }

    pub const fn text(&self) -> Option<&'a [u8]> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Число; список з одного числа — теж воно: так пишуть і так, і так.
    pub fn number(&self) -> Option<f32> {
        match self {
            Self::Number(number) => Some(*number),
            Self::List(list) => match list.first() {
                Some(Self::Number(number)) => Some(*number),
                _ => None,
            },
            _ => None,
        }
    }

    /// Число з поля.
    pub fn number_in(&self, name: &str) -> Option<f32> {
        self.get(name)?.number()
    }

    /// Чи ввімкнено: `true` або не нуль.
    pub fn is_set(&self, name: &str) -> bool {
        match self.get(name) {
            Some(Self::Flag(flag)) => *flag,
            Some(Self::Number(number)) => *number != 0.0,
            _ => false,
        }
    }
}

struct Reader<'a> {
    rest: &'a [u8],
    nodes: usize,
}

impl<'a> Reader<'a> {
    /// Наступний значущий байт; його не з'їдає.
    fn peek(&mut self) -> Option<u8> {
        self.rest = self.rest.trim_ascii_start();
        self.rest.first().copied()
    }

    fn skip(&mut self) -> Option<()> {
        self.rest = self.rest.get(1..)?;
        Some(())
    }

    fn take(&mut self, byte: u8) -> Option<()> {
        (self.peek()? == byte).then_some(())?;
        self.skip()
    }

    fn word(&mut self, word: &str, value: Json<'a>) -> Option<Json<'a>> {
        self.rest = self.rest.strip_prefix(word.as_bytes())?;
        Some(value)
    }

    fn value(&mut self, depth: usize) -> Option<Json<'a>> {
        let depth = depth.checked_sub(1)?;
        self.nodes = self.nodes.checked_sub(1)?;
        match self.peek()? {
            b'{' => self.map(depth),
            b'[' => self.list(depth),
            b'"' => self.text().map(Json::Text),
            b't' => self.word("true", Json::Flag(true)),
            b'f' => self.word("false", Json::Flag(false)),
            b'n' => self.word("null", Json::Nothing),
            _ => self.number(),
        }
    }

    /// Після елемента: `true` — буде ще один, `false` — кінець.
    fn more(&mut self, end: u8) -> Option<bool> {
        let next = self.peek()?;
        self.skip()?;
        (next == b',' || next == end).then_some(next == b',')
    }

    fn map(&mut self, depth: usize) -> Option<Json<'a>> {
        self.skip()?;
        let mut fields = Vec::new();
        if self.peek()? == b'}' {
            self.skip()?;
            return Some(Json::Map(fields));
        }
        loop {
            self.peek()?;
            let name = self.text()?;
            self.take(b':')?;
            fields.push((name, self.value(depth)?));
            if !self.more(b'}')? {
                return Some(Json::Map(fields));
            }
        }
    }

    fn list(&mut self, depth: usize) -> Option<Json<'a>> {
        self.skip()?;
        let mut list = Vec::new();
        if self.peek()? == b']' {
            self.skip()?;
            return Some(Json::List(list));
        }
        loop {
            list.push(self.value(depth)?);
            if !self.more(b']')? {
                return Some(Json::List(list));
            }
        }
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let body = self.rest.strip_prefix(b"\"")?;
        let mut escaped = false;
        let end = body.iter().position(|byte| {
            let end = *byte == b'"' && !escaped;
            escaped = *byte == b'\\' && !escaped;
            end
        })?;
        let (text, rest) = body.split_at_checked(end)?;
        self.rest = rest;
        self.skip()?;
        Some(text)
    }

    fn number(&mut self) -> Option<Json<'a>> {
        let inside = |byte: &u8| matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E');
        let end = self.rest.iter().position(|byte| !inside(byte));
        let (number, rest) = self.rest.split_at_checked(end.unwrap_or(self.rest.len()))?;
        self.rest = rest;
        let number: f32 = std::str::from_utf8(number).ok()?.parse().ok()?;
        (number.abs() <= BIGGEST).then_some(Json::Number(number))
    }
}
