// SPDX-License-Identifier: MIT OR Apache-2.0

//! A tiny JSON writer for the command-line tool's output.
//!
//! The tool only writes JSON, never reads it, so a few lines of escaping
//! replace a full JSON library.

/// Appends `text` to `out` as a quoted JSON string.
///
/// Quotes, backslashes and control characters (below U+0020) are escaped.
/// Everything else, including non-ASCII text, is written as it is.
///
/// # Arguments
/// * `out` (`&mut String`): the buffer to append to.
/// * `text` (`&str`): the text to quote.
///
/// # Returns
/// `()`: `out` now ends with the quoted string.
pub fn push_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Builds one JSON object on a single line.
pub struct Object {
    text: String,
    empty: bool,
}

impl Object {
    /// Starts an empty object.
    ///
    /// # Returns
    /// `Object`: ready for fields.
    pub fn new() -> Object {
        Object {
            text: String::from("{"),
            empty: true,
        }
    }

    /// Writes a key and returns the buffer positioned for its value.
    ///
    /// # Arguments
    /// * `key` (`&str`): the field name.
    ///
    /// # Returns
    /// `&mut String`: the buffer to append the value to.
    fn key(&mut self, key: &str) -> &mut String {
        if !self.empty {
            self.text.push(',');
        }
        self.empty = false;
        push_string(&mut self.text, key);
        self.text.push(':');
        &mut self.text
    }

    /// Adds a string field.
    ///
    /// # Arguments
    /// * `key` (`&str`): the field name.
    /// * `value` (`&str`): the value.
    ///
    /// # Returns
    /// `&mut Object`: this object, for chaining.
    pub fn string(&mut self, key: &str, value: &str) -> &mut Object {
        push_string(self.key(key), value);
        self
    }

    /// Adds a field that is a string or `null`.
    ///
    /// # Arguments
    /// * `key` (`&str`): the field name.
    /// * `value` (`Option<&str>`): the value, or `None` for `null`.
    ///
    /// # Returns
    /// `&mut Object`: this object, for chaining.
    pub fn opt_string(&mut self, key: &str, value: Option<&str>) -> &mut Object {
        match value {
            Some(value) => push_string(self.key(key), value),
            None => self.key(key).push_str("null"),
        }
        self
    }

    /// Adds a whole-number field.
    ///
    /// # Arguments
    /// * `key` (`&str`): the field name.
    /// * `value` (`u64`): the value.
    ///
    /// # Returns
    /// `&mut Object`: this object, for chaining.
    pub fn number(&mut self, key: &str, value: u64) -> &mut Object {
        self.key(key).push_str(&value.to_string());
        self
    }

    /// Adds a true or false field.
    ///
    /// # Arguments
    /// * `key` (`&str`): the field name.
    /// * `value` (`bool`): the value.
    ///
    /// # Returns
    /// `&mut Object`: this object, for chaining.
    pub fn boolean(&mut self, key: &str, value: bool) -> &mut Object {
        self.key(key).push_str(if value { "true" } else { "false" });
        self
    }

    /// Adds a field that is an array of strings.
    ///
    /// # Arguments
    /// * `key` (`&str`): the field name.
    /// * `values` (`&[String]`): the items, in order.
    ///
    /// # Returns
    /// `&mut Object`: this object, for chaining.
    pub fn strings(&mut self, key: &str, values: &[String]) -> &mut Object {
        let text = self.key(key);
        text.push('[');
        for (index, value) in values.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            push_string(text, value);
        }
        text.push(']');
        self
    }

    /// Closes the object.
    ///
    /// # Returns
    /// `String`: the object as one line of JSON, without a newline.
    pub fn finish(mut self) -> String {
        self.text.push('}');
        self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quotes the text and returns the result.
    ///
    /// # Arguments
    /// * `text` (`&str`): the text to quote.
    ///
    /// # Returns
    /// `String`: the JSON string literal.
    fn quoted(text: &str) -> String {
        let mut out = String::new();
        push_string(&mut out, text);
        out
    }

    /// Quotes, backslashes and the named control characters are escaped.
    #[test]
    fn escapes_quotes_backslashes_and_named_controls() {
        assert_eq!(quoted(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(quoted("a\nb\rc\td"), r#""a\nb\rc\td""#);
    }

    /// Other control characters use \u escapes; DEL and non-ASCII pass through.
    #[test]
    fn other_controls_use_unicode_escapes() {
        assert_eq!(quoted("\u{0}\u{1f}"), r#""\u0000\u001f""#);
        assert_eq!(quoted("\u{7f}é日本語🙂"), "\"\u{7f}é日本語🙂\"");
        assert_eq!(quoted(""), "\"\"");
    }

    /// Fields come out in order, separated by commas, with `null` for none.
    #[test]
    fn object_fields() {
        let mut object = Object::new();
        object
            .string("type", "entry")
            .number("depth", 3)
            .opt_string("digest", None)
            .opt_string("path", Some("a\"b"));
        assert_eq!(
            object.finish(),
            r#"{"type":"entry","depth":3,"digest":null,"path":"a\"b"}"#
        );
        assert_eq!(Object::new().finish(), "{}");
    }

    /// Booleans and string arrays, including an empty array and escaped items.
    #[test]
    fn booleans_and_string_arrays() {
        let mut object = Object::new();
        object
            .boolean("a", true)
            .boolean("b", false)
            .strings("c", &["x".to_string(), "y\"z".to_string()])
            .strings("d", &[]);
        assert_eq!(
            object.finish(),
            r#"{"a":true,"b":false,"c":["x","y\"z"],"d":[]}"#
        );
    }
}
