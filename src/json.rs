use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

pub fn object<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

impl Json {
    pub fn get(&self, key: &str) -> &Json {
        static NULL: Json = Json::Null;
        match self {
            Self::Object(map) => map.get(key).unwrap_or(&NULL),
            _ => &NULL,
        }
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).as_str()
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Vec<Json>> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }
    pub fn bool(&self, key: &str, default: bool) -> bool {
        match self.get(key) {
            Self::Bool(b) => *b,
            _ => default,
        }
    }
    pub fn number(&self, key: &str, default: u64) -> u64 {
        self.get(key)
            .as_f64()
            .filter(|n| *n >= 0.0)
            .map(|n| n as u64)
            .unwrap_or(default)
    }
    pub fn text(&self, key: &str, default: &str) -> String {
        self.str(key).unwrap_or(default).to_owned()
    }
    pub fn string(&self, key: &str) -> Result<String, String> {
        self.str(key)
            .map(str::to_owned)
            .ok_or_else(|| format!("Поле «{key}» должно быть строкой"))
    }
    pub fn required(&self, key: &str) -> Result<String, String> {
        let value = self.string(key)?;
        if value.trim().is_empty() {
            return Err(format!("Заполните поле «{key}»"));
        }
        Ok(value)
    }
    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
            Self::Number(v) if v.is_finite() => {
                if v.fract() == 0.0 && v.abs() < 9e15 {
                    let _ = write!(out, "{}", *v as i64);
                } else {
                    let _ = write!(out, "{v}");
                }
            }
            Self::Number(_) => out.push_str("null"),
            Self::String(s) => write_string(s, out),
            Self::Array(a) => {
                out.push('[');
                for (i, value) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    value.write(out);
                }
                out.push(']');
            }
            Self::Object(map) => {
                out.push('{');
                for (i, (key, value)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(key, out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
    pub fn parse(input: &str) -> Result<Self, String> {
        let mut parser = Parser {
            input: input.as_bytes(),
            pos: 0,
        };
        parser.whitespace();
        let value = parser.value(0)?;
        parser.whitespace();
        if parser.pos != parser.input.len() {
            return Err("Лишние данные после JSON".into());
        }
        Ok(value)
    }
}

impl std::fmt::Display for Json {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = String::new();
        self.write(&mut out);
        formatter.write_str(&out)
    }
}

fn write_string(value: &str, out: &mut String) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if c < '\u{20}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl From<&str> for Json {
    fn from(v: &str) -> Self {
        Self::String(v.to_owned())
    }
}
impl From<String> for Json {
    fn from(v: String) -> Self {
        Self::String(v)
    }
}
impl From<bool> for Json {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<usize> for Json {
    fn from(v: usize) -> Self {
        Self::Number(v as f64)
    }
}
impl From<u64> for Json {
    fn from(v: u64) -> Self {
        Self::Number(v as f64)
    }
}
impl From<i64> for Json {
    fn from(v: i64) -> Self {
        Self::Number(v as f64)
    }
}
impl From<u16> for Json {
    fn from(v: u16) -> Self {
        Self::Number(v as f64)
    }
}
impl From<u32> for Json {
    fn from(v: u32) -> Self {
        Self::Number(v as f64)
    }
}
impl From<i32> for Json {
    fn from(v: i32) -> Self {
        Self::Number(v as f64)
    }
}
impl From<f64> for Json {
    fn from(v: f64) -> Self {
        Self::Number(v)
    }
}
impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(v: Option<T>) -> Self {
        v.map(Into::into).unwrap_or(Self::Null)
    }
}
impl<T: Into<Json>> From<Vec<T>> for Json {
    fn from(v: Vec<T>) -> Self {
        Self::Array(v.into_iter().map(Into::into).collect())
    }
}

struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
}
impl Parser<'_> {
    fn whitespace(&mut self) {
        while self.pos < self.input.len() && self.input[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }
    fn take(&mut self, expected: u8) -> Result<(), String> {
        if self.peek() != Some(expected) {
            return Err(format!("Ожидался символ '{}'", expected as char));
        }
        self.pos += 1;
        Ok(())
    }
    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > 64 {
            return Err("Слишком глубокий JSON".into());
        }
        match self.peek().ok_or("Неожиданный конец JSON")? {
            b'n' => self.literal("null", Json::Null),
            b't' => self.literal("true", Json::Bool(true)),
            b'f' => self.literal("false", Json::Bool(false)),
            b'"' => Ok(Json::String(self.string()?)),
            b'[' => {
                self.pos += 1;
                let mut values = Vec::new();
                self.whitespace();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(Json::Array(values));
                }
                loop {
                    self.whitespace();
                    values.push(self.value(depth + 1)?);
                    self.whitespace();
                    if self.peek() == Some(b']') {
                        self.pos += 1;
                        break;
                    }
                    self.take(b',')?;
                }
                Ok(Json::Array(values))
            }
            b'{' => {
                self.pos += 1;
                let mut values = BTreeMap::new();
                self.whitespace();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(Json::Object(values));
                }
                loop {
                    self.whitespace();
                    let key = self.string()?;
                    self.whitespace();
                    self.take(b':')?;
                    self.whitespace();
                    let value = self.value(depth + 1)?;
                    if values.insert(key, value).is_some() {
                        return Err("Повторяющийся ключ JSON".into());
                    }
                    self.whitespace();
                    if self.peek() == Some(b'}') {
                        self.pos += 1;
                        break;
                    }
                    self.take(b',')?;
                }
                Ok(Json::Object(values))
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err("Некорректный JSON".into()),
        }
    }
    fn literal(&mut self, text: &str, value: Json) -> Result<Json, String> {
        if !self.input[self.pos..].starts_with(text.as_bytes()) {
            return Err("Некорректный JSON".into());
        }
        self.pos += text.len();
        Ok(value)
    }
    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        if !matches!(self.peek(), Some(b'0'..=b'9')) {
            return Err("Некорректное число".into());
        }
        if self.peek() == Some(b'0') {
            self.pos += 1;
        } else {
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let at = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if at == self.pos {
                return Err("Некорректное число".into());
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let at = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if at == self.pos {
                return Err("Некорректное число".into());
            }
        }
        let text =
            std::str::from_utf8(&self.input[start..self.pos]).map_err(|_| "Некорректное число")?;
        text.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(Json::Number)
            .ok_or_else(|| "Число вне диапазона".into())
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let bytes = self
            .input
            .get(self.pos..self.pos + 4)
            .ok_or("Неполный Unicode escape")?;
        let text = std::str::from_utf8(bytes).map_err(|_| "Некорректный Unicode")?;
        let value = u32::from_str_radix(text, 16).map_err(|_| "Некорректный Unicode")?;
        self.pos += 4;
        Ok(value)
    }
    fn string(&mut self) -> Result<String, String> {
        self.take(b'"')?;
        let mut out = String::new();
        loop {
            let byte = self.peek().ok_or("Незавершённая строка")?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escaped = self.peek().ok_or("Незавершённая строка")?;
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'u' => {
                            let mut code = self.hex4()?;
                            if (0xd800..=0xdbff).contains(&code) {
                                self.take(b'\\')?;
                                self.take(b'u')?;
                                let low = self.hex4()?;
                                if !(0xdc00..=0xdfff).contains(&low) {
                                    return Err("Некорректная пара Unicode".into());
                                }
                                code = 0x10000 + ((code - 0xd800) << 10) + low - 0xdc00;
                            }
                            out.push(char::from_u32(code).ok_or("Некорректный Unicode")?);
                        }
                        _ => return Err("Некорректное экранирование".into()),
                    }
                }
                0..=0x1f => return Err("Управляющий символ в строке".into()),
                _ => {
                    let start = self.pos - 1;
                    while self
                        .peek()
                        .is_some_and(|b| b != b'"' && b != b'\\' && b >= 0x20)
                    {
                        self.pos += 1;
                    }
                    out.push_str(
                        std::str::from_utf8(&self.input[start..self.pos])
                            .map_err(|_| "Некорректный UTF-8")?,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_unicode_and_numbers() {
        let value = object([
            ("name", "Привет \"мир\" 🧪\n".into()),
            ("n", (-12.5).into()),
            ("ok", true.into()),
            ("list", vec![1usize, 2].into()),
        ]);
        assert_eq!(Json::parse(&value.to_string()).unwrap(), value);
        assert_eq!(
            Json::parse(r#""\ud83e\uddea""#).unwrap().as_str(),
            Some("🧪")
        );
    }
    #[test]
    fn rejects_invalid_json() {
        for input in [
            "{",
            "{\"a\":1,}",
            "[1,]",
            "01",
            "1e",
            "true false",
            "\"\n\"",
            r#""\ud800""#,
            r#"{"a":1,"a":2}"#,
            "1e999",
        ] {
            assert!(Json::parse(input).is_err(), "accepted {input}");
        }
        assert!(Json::parse(&format!("{}{}", "[".repeat(70), "]".repeat(70))).is_err());
    }
}
