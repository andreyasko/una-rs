//! A reader for PHP's `serialize()` format, which UNA stores in several
//! columns (timeline event content, labels, settings). It reads values into
//! a tree and never instantiates anything: objects come back as their
//! class name and properties.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// PHP strings are bytes; most UNA strings are UTF-8.
    Str(Vec<u8>),
    /// Arrays keep their keys in order: PHP arrays are ordered maps.
    Array(Vec<(Key, Value)>),
    Object {
        class: String,
        properties: Vec<(Key, Value)>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Int(i64),
    Str(String),
}

impl Value {
    /// The value under string key `key`, for arrays and objects.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let entries = match self {
            Self::Array(entries)
            | Self::Object {
                properties: entries,
                ..
            } => entries,
            _ => return None,
        };
        entries
            .iter()
            .find(|(k, _)| matches!(k, Key::Str(s) if s == key))
            .map(|(_, v)| v)
    }

    pub fn as_str(&self) -> Option<String> {
        match self {
            Self::Str(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
            Self::Int(n) => Some(n.to_string()),
            _ => None,
        }
    }

    /// Integers, and strings holding one, as PHP compares them.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Str(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse().ok(),
            Self::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }

    /// Entries of an array as a map with string keys.
    pub fn to_map(&self) -> BTreeMap<String, Value> {
        match self {
            Self::Array(entries)
            | Self::Object {
                properties: entries,
                ..
            } => entries
                .iter()
                .map(|(k, v)| {
                    let key = match k {
                        Key::Int(n) => n.to_string(),
                        Key::Str(s) => s.clone(),
                    };
                    (key, v.clone())
                })
                .collect(),
            _ => BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub at: usize,
    pub message: &'static str,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at byte {}", self.message, self.at)
    }
}

impl std::error::Error for Error {}

/// Deepest nesting read; deeper input is refused rather than recursed into.
const MAX_DEPTH: usize = 64;

pub fn unserialize(input: &[u8]) -> Result<Value, Error> {
    let mut reader = Reader { input, at: 0 };
    let value = reader.value(0)?;
    if reader.at != input.len() {
        return Err(reader.error("trailing data"));
    }
    Ok(value)
}

struct Reader<'a> {
    input: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn error(&self, message: &'static str) -> Error {
        Error {
            at: self.at,
            message,
        }
    }

    fn byte(&mut self) -> Result<u8, Error> {
        let b = *self
            .input
            .get(self.at)
            .ok_or_else(|| self.error("unexpected end"))?;
        self.at += 1;
        Ok(b)
    }

    fn expect(&mut self, wanted: u8) -> Result<(), Error> {
        if self.byte()? == wanted {
            Ok(())
        } else {
            self.at -= 1;
            Err(self.error("unexpected character"))
        }
    }

    /// Bytes up to (not including) `end`, which is consumed.
    fn until(&mut self, end: u8) -> Result<&[u8], Error> {
        let start = self.at;
        let len = self.input[start..]
            .iter()
            .position(|b| *b == end)
            .ok_or_else(|| self.error("unterminated value"))?;
        self.at = start + len + 1;
        Ok(&self.input[start..start + len])
    }

    fn number<T: std::str::FromStr>(&mut self, end: u8) -> Result<T, Error> {
        let raw = self.until(end)?.to_vec();
        std::str::from_utf8(&raw)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| self.error("invalid number"))
    }

    /// `"<len bytes>"`, after the length and its colon were read.
    fn quoted(&mut self, len: usize) -> Result<Vec<u8>, Error> {
        self.expect(b'"')?;
        let end = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.input.len())
            .ok_or_else(|| self.error("string runs past the end"))?;
        let bytes = self.input[self.at..end].to_vec();
        self.at = end;
        self.expect(b'"')?;
        Ok(bytes)
    }

    fn entries(&mut self, depth: usize) -> Result<Vec<(Key, Value)>, Error> {
        let count: usize = self.number(b':')?;
        self.expect(b'{')?;
        let mut entries = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            let key = match self.value(depth + 1)? {
                Value::Int(n) => Key::Int(n),
                Value::Str(s) => Key::Str(String::from_utf8_lossy(&s).into_owned()),
                _ => return Err(self.error("invalid array key")),
            };
            let value = self.value(depth + 1)?;
            entries.push((key, value));
        }
        self.expect(b'}')?;
        Ok(entries)
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        if depth > MAX_DEPTH {
            return Err(self.error("nested too deeply"));
        }
        let tag = self.byte()?;
        match tag {
            b'N' => {
                self.expect(b';')?;
                Ok(Value::Null)
            }
            b'b' => {
                self.expect(b':')?;
                let n: u8 = self.number(b';')?;
                Ok(Value::Bool(n != 0))
            }
            b'i' => {
                self.expect(b':')?;
                Ok(Value::Int(self.number(b';')?))
            }
            b'd' => {
                self.expect(b':')?;
                let raw = self.until(b';')?.to_vec();
                let text = std::str::from_utf8(&raw).map_err(|_| self.error("invalid number"))?;
                let n = match text {
                    "INF" => f64::INFINITY,
                    "-INF" => f64::NEG_INFINITY,
                    "NAN" => f64::NAN,
                    _ => text.parse().map_err(|_| self.error("invalid number"))?,
                };
                Ok(Value::Float(n))
            }
            b's' => {
                self.expect(b':')?;
                let len: usize = self.number(b':')?;
                let bytes = self.quoted(len)?;
                self.expect(b';')?;
                Ok(Value::Str(bytes))
            }
            b'a' => {
                self.expect(b':')?;
                Ok(Value::Array(self.entries(depth)?))
            }
            b'O' => {
                self.expect(b':')?;
                let len: usize = self.number(b':')?;
                let class = String::from_utf8_lossy(&self.quoted(len)?).into_owned();
                self.expect(b':')?;
                Ok(Value::Object {
                    class,
                    properties: self.entries(depth)?,
                })
            }
            _ => {
                self.at -= 1;
                Err(self.error("unknown type"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_una_timeline_content() {
        let raw = br#"a:4:{s:6:"source";s:12:"bx_persons_1";s:10:"source_mac";s:14:"bx_persons_1_1";s:16:"object_author_id";i:1;s:12:"privacy_view";s:1:"3";}"#;
        let value = unserialize(raw).unwrap();
        assert_eq!(
            value.get("source").and_then(Value::as_str).as_deref(),
            Some("bx_persons_1")
        );
        assert_eq!(
            value.get("object_author_id").and_then(Value::as_i64),
            Some(1)
        );
        assert_eq!(value.get("privacy_view").and_then(Value::as_i64), Some(3));
    }

    #[test]
    fn counts_string_lengths_in_bytes() {
        // "Привет" is 12 bytes.
        let value = unserialize("a:1:{s:4:\"text\";s:12:\"Привет\";}".as_bytes()).unwrap();
        assert_eq!(
            value.get("text").and_then(Value::as_str).as_deref(),
            Some("Привет")
        );
        // A quote inside a string doesn't end it.
        let value = unserialize(br#"s:6:"a";b"c";"#);
        assert_eq!(value, Ok(Value::Str(br#"a";b"c"#.to_vec())));
    }

    #[test]
    fn reads_every_type() {
        let value = unserialize(br#"a:6:{i:0;N;i:1;b:1;i:2;d:0.5;i:3;a:0:{}s:1:"o";O:8:"stdClass":1:{s:1:"x";i:-2;}i:-4;s:0:"";}"#).unwrap();
        let Value::Array(entries) = &value else {
            panic!("{value:?}")
        };
        assert_eq!(entries.len(), 6);
        assert_eq!(entries[2].1, Value::Float(0.5));
        assert_eq!(
            value
                .get("o")
                .and_then(|o| o.get("x"))
                .and_then(Value::as_i64),
            Some(-2)
        );
        assert_eq!(entries[5].0, Key::Int(-4));
    }

    #[test]
    fn refuses_broken_input() {
        for raw in [
            &b"s:10:\"short\";"[..],
            b"a:2:{i:0;i:1;}",
            b"i:12",
            b"x:1;",
            b"i:1;extra",
            b"s:-1:\"\";",
        ] {
            assert!(
                unserialize(raw).is_err(),
                "{}",
                String::from_utf8_lossy(raw)
            );
        }
        let deep = "a:1:{i:0;".repeat(100) + "N;" + &"}".repeat(100);
        assert!(unserialize(deep.as_bytes()).is_err());
    }
}
