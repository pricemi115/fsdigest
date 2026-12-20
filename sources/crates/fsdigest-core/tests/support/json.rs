// SPDX-License-Identifier: MIT OR Apache-2.0

//! A minimal JSON reader, just enough for the golden files.
//!
//! The library itself never parses JSON, so the tests carry their own reader
//! instead of adding a dependency. It accepts standard JSON and reports the
//! byte offset of the first problem.

/// A parsed JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// Any number.
    Number(f64),
    /// A string, with escapes decoded.
    String(String),
    /// An array.
    Array(Vec<Value>),
    /// An object, keeping key order.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// Looks a key up in an object.
    ///
    /// # Arguments
    /// * `key` (`&str`): the key to find.
    ///
    /// # Returns
    /// `Option<&Value>`: the value, or `None` if this is not an object or the
    /// key is absent.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Returns the text of a string value.
    ///
    /// # Returns
    /// `Option<&str>`: the text, or `None` if this is not a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    /// Returns the elements of an array value.
    ///
    /// # Returns
    /// `Option<&[Value]>`: the elements, or `None` if this is not an array.
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns the pairs of an object value.
    ///
    /// # Returns
    /// `Option<&[(String, Value)]>`: the pairs, or `None` if this is not an object.
    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(pairs) => Some(pairs),
            _ => None,
        }
    }

    /// Returns a whole-number value.
    ///
    /// # Returns
    /// `Option<u64>`: the number, or `None` if this is not a non-negative integer.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Number(n) if *n >= 0.0 && n.fract() == 0.0 => Some(*n as u64),
            _ => None,
        }
    }
}

/// Parses a complete JSON document.
///
/// # Arguments
/// * `text` (`&str`): the JSON text.
///
/// # Returns
/// `Result<Value, String>`: the value.
///
/// # Errors
/// A message with the byte offset of the first syntax error, or of trailing
/// text after the value.
pub fn parse(text: &str) -> Result<Value, String> {
    let mut reader = Reader {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = reader.value()?;
    reader.skip_space();
    if reader.at != reader.bytes.len() {
        return Err(reader.fail("trailing text"));
    }
    Ok(value)
}

/// The reading position over the input bytes.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    /// Builds an error message at the current position.
    ///
    /// # Arguments
    /// * `message` (`&str`): what went wrong.
    ///
    /// # Returns
    /// `String`: the message with the byte offset.
    fn fail(&self, message: &str) -> String {
        format!("{message} at byte {}", self.at)
    }

    /// Skips JSON whitespace.
    ///
    /// # Returns
    /// `()`: the position is at the next non-space byte.
    fn skip_space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }

    /// Consumes one expected byte.
    ///
    /// # Arguments
    /// * `byte` (`u8`): the byte that must come next.
    ///
    /// # Returns
    /// `Result<(), String>`: `Ok` if it matched.
    ///
    /// # Errors
    /// A message if the next byte differs or the input ended.
    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.bytes.get(self.at) == Some(&byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.fail(&format!("expected '{}'", byte as char)))
        }
    }

    /// Reads any value.
    ///
    /// # Returns
    /// `Result<Value, String>`: the value.
    ///
    /// # Errors
    /// A message describing the syntax error.
    fn value(&mut self) -> Result<Value, String> {
        self.skip_space();
        match self.bytes.get(self.at) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.fail("unexpected input")),
        }
    }

    /// Reads a fixed word such as `true`.
    ///
    /// # Arguments
    /// * `word` (`&str`): the literal text.
    /// * `value` (`Value`): what it stands for.
    ///
    /// # Returns
    /// `Result<Value, String>`: `value` if the word matched.
    ///
    /// # Errors
    /// A message if the input does not match `word`.
    fn word(&mut self, word: &str, value: Value) -> Result<Value, String> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.fail("unexpected word"))
        }
    }

    /// Reads a number.
    ///
    /// # Returns
    /// `Result<Value, String>`: `Value::Number`.
    ///
    /// # Errors
    /// A message if the text is not a valid number.
    fn number(&mut self) -> Result<Value, String> {
        let start = self.at;
        while matches!(
            self.bytes.get(self.at),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.at += 1;
        }
        std::str::from_utf8(&self.bytes[start..self.at])
            .ok()
            .and_then(|text| text.parse::<f64>().ok())
            .map(Value::Number)
            .ok_or_else(|| self.fail("bad number"))
    }

    /// Reads a string and decodes its escapes, including surrogate pairs.
    ///
    /// # Returns
    /// `Result<String, String>`: the decoded text.
    ///
    /// # Errors
    /// A message for an unterminated string, a bad escape or invalid UTF-8.
    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let byte = *self
                .bytes
                .get(self.at)
                .ok_or_else(|| self.fail("unterminated string"))?;
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let escape = *self
                        .bytes
                        .get(self.at)
                        .ok_or_else(|| self.fail("bad escape"))?;
                    self.at += 1;
                    let ch = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode_escape()?,
                        _ => return Err(self.fail("bad escape")),
                    };
                    let mut buffer = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
                }
                other => out.push(other),
            }
        }
        String::from_utf8(out).map_err(|_| self.fail("invalid UTF-8"))
    }

    /// Reads the four hex digits after `\u`, combining a surrogate pair.
    ///
    /// # Returns
    /// `Result<char, String>`: the character.
    ///
    /// # Errors
    /// A message for bad digits or an unpaired surrogate.
    fn unicode_escape(&mut self) -> Result<char, String> {
        let high = self.hex4()?;
        let code = if (0xD800..0xDC00).contains(&high) {
            if self.bytes[self.at..].starts_with(b"\\u") {
                self.at += 2;
                let low = self.hex4()?;
                if !(0xDC00..0xE000).contains(&low) {
                    return Err(self.fail("bad surrogate pair"));
                }
                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
            } else {
                return Err(self.fail("unpaired surrogate"));
            }
        } else {
            high
        };
        char::from_u32(code).ok_or_else(|| self.fail("bad code point"))
    }

    /// Reads four hex digits.
    ///
    /// # Returns
    /// `Result<u32, String>`: their value.
    ///
    /// # Errors
    /// A message if fewer than four hex digits follow.
    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .ok_or_else(|| self.fail("short escape"))?;
        let text = std::str::from_utf8(digits).map_err(|_| self.fail("bad escape"))?;
        let value = u32::from_str_radix(text, 16).map_err(|_| self.fail("bad escape"))?;
        self.at += 4;
        Ok(value)
    }

    /// Reads an array.
    ///
    /// # Returns
    /// `Result<Value, String>`: `Value::Array`.
    ///
    /// # Errors
    /// A message describing the syntax error.
    fn array(&mut self) -> Result<Value, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_space();
        if self.bytes.get(self.at) == Some(&b']') {
            self.at += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_space();
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(self.fail("expected ',' or ']'")),
            }
        }
    }

    /// Reads an object.
    ///
    /// # Returns
    /// `Result<Value, String>`: `Value::Object`.
    ///
    /// # Errors
    /// A message describing the syntax error.
    fn object(&mut self) -> Result<Value, String> {
        self.expect(b'{')?;
        let mut pairs = Vec::new();
        self.skip_space();
        if self.bytes.get(self.at) == Some(&b'}') {
            self.at += 1;
            return Ok(Value::Object(pairs));
        }
        loop {
            self.skip_space();
            let key = self.string()?;
            self.skip_space();
            self.expect(b':')?;
            pairs.push((key, self.value()?));
            self.skip_space();
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Value::Object(pairs));
                }
                _ => return Err(self.fail("expected ',' or '}'")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scalars, nesting and whitespace parse.
    #[test]
    fn parses_scalars_and_nesting() {
        let value = parse(" {\"a\": [1, 2.5, true, null, \"x\"], \"b\": {}} ").unwrap();
        let a = value.get("a").unwrap().as_array().unwrap();
        assert_eq!(a[0].as_u64(), Some(1));
        assert_eq!(a[1], Value::Number(2.5));
        assert_eq!(a[2], Value::Bool(true));
        assert_eq!(a[3], Value::Null);
        assert_eq!(a[4].as_str(), Some("x"));
        assert_eq!(value.get("b").unwrap().as_object().unwrap().len(), 0);
    }

    /// Escapes, raw non-ASCII text and surrogate pairs decode.
    #[test]
    fn decodes_strings() {
        assert_eq!(
            parse(r#""a\"b\\c\n\u00e9""#).unwrap().as_str(),
            Some("a\"b\\c\né")
        );
        assert_eq!(parse("\"日本語 🙂\"").unwrap().as_str(), Some("日本語 🙂"));
        assert_eq!(parse(r#""\ud83d\ude42""#).unwrap().as_str(), Some("🙂"));
    }

    /// Bad input is rejected with an offset.
    #[test]
    fn rejects_bad_input() {
        for bad in [
            "",
            "{",
            "[1,]",
            "{\"a\" 1}",
            "\"abc",
            "tru",
            "1 2",
            r#""\ud83d""#,
            "\"\\q\"",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should fail");
        }
    }

    /// Object lookup is by key and keeps duplicates' first match.
    #[test]
    fn get_finds_keys() {
        let value = parse(r#"{"x":1,"y":null}"#).unwrap();
        assert_eq!(value.get("x").unwrap().as_u64(), Some(1));
        assert_eq!(value.get("y"), Some(&Value::Null));
        assert_eq!(value.get("z"), None);
        assert_eq!(Value::Null.get("x"), None);
    }
}
