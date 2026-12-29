//! A bounded JSON reader for GWToolbox's build files (`builds.json`,
//! `herobuilds.json`, written by glaze `glz::write` with `prettify`).
//!
//! Input limits (untrusted input):
//! - **Minimum valid input**: one JSON value (`{}` for a build file).
//! - **Maximum allocation**: the caller reads at most [`MAX_INPUT`] bytes;
//!   every string, array and object holds parts of that input, so the tree
//!   is bounded by its length; nesting stops at [`MAX_DEPTH`].
//! - **Truncation, an unknown token, an invalid escape**: a [`JsonError`]
//!   with the byte offset; nothing partial is returned. Unknown keys are
//!   kept (the reader of the tree ignores them, glaze's
//!   `error_on_unknown_keys = false`).

/// The most bytes a build file is read to (OURS).
pub const MAX_INPUT: usize = 1 << 20;
/// The deepest nesting accepted (GWToolbox's files nest 4 deep).
pub const MAX_DEPTH: usize = 32;

/// One JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// A number.
    Number(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<Value>),
    /// An object's members, in file order.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// The member `key` of an object.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// A string's text.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// A boolean.
    #[must_use]
    pub const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// A number that is a whole `u32`.
    #[must_use]
    pub fn as_u32(&self) -> Option<u32> {
        match self {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "range-checked whole number"
            )]
            Self::Number(n) if n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n) => {
                Some(*n as u32)
            }
            _ => None,
        }
    }

    /// An array's items (empty for anything else).
    #[must_use]
    pub fn items(&self) -> &[Self] {
        match self {
            Self::Array(a) => a,
            _ => &[],
        }
    }
}

/// Why a file did not parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum JsonError {
    /// The input is longer than [`MAX_INPUT`].
    #[error("input longer than {MAX_INPUT} bytes")]
    TooLong,
    /// Nesting deeper than [`MAX_DEPTH`].
    #[error("nesting deeper than {MAX_DEPTH} at byte {0}")]
    TooDeep(usize),
    /// The input ended inside a value.
    #[error("truncated at byte {0}")]
    Truncated(usize),
    /// A byte that starts no value, or a bad escape or number.
    #[error("unexpected input at byte {0}")]
    Unexpected(usize),
    /// Text after the value.
    #[error("trailing input at byte {0}")]
    Trailing(usize),
}

struct Reader<'a> {
    s: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    /// Past `n` bytes already seen: the cursor stays at most `s.len`.
    fn skip(&mut self, n: usize) {
        self.at = self.at.saturating_add(n);
    }

    /// The byte before the cursor (one already consumed, so `at >= 1`).
    fn last(&self) -> usize {
        self.at.saturating_sub(1)
    }

    fn ws(&mut self) {
        while self.s.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.skip(1);
        }
    }

    fn peek(&self) -> Result<u8, JsonError> {
        self.s
            .get(self.at)
            .copied()
            .ok_or(JsonError::Truncated(self.at))
    }

    fn eat(&mut self, word: &[u8]) -> Result<(), JsonError> {
        let end = self.at.saturating_add(word.len());
        match self.s.get(self.at..end) {
            Some(w) if w == word => {
                self.at = end;
                Ok(())
            }
            Some(_) => Err(JsonError::Unexpected(self.at)),
            None => Err(JsonError::Truncated(self.at)),
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, JsonError> {
        if depth > MAX_DEPTH {
            return Err(JsonError::TooDeep(self.at));
        }
        self.ws();
        match self.peek()? {
            b'{' => self.object(depth),
            b'[' => self.array(depth),
            b'"' => self.string().map(Value::String),
            b't' => self.eat(b"true").map(|()| Value::Bool(true)),
            b'f' => self.eat(b"false").map(|()| Value::Bool(false)),
            b'n' => self.eat(b"null").map(|()| Value::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err(JsonError::Unexpected(self.at)),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, JsonError> {
        self.skip(1);
        let mut members = Vec::new();
        self.ws();
        if self.peek()? == b'}' {
            self.skip(1);
            return Ok(Value::Object(members));
        }
        loop {
            self.ws();
            if self.peek()? != b'"' {
                return Err(JsonError::Unexpected(self.at));
            }
            let key = self.string()?;
            self.ws();
            self.eat(b":")?;
            let v = self.value(depth.saturating_add(1))?;
            members.push((key, v));
            self.ws();
            match self.peek()? {
                b',' => self.skip(1),
                b'}' => {
                    self.skip(1);
                    return Ok(Value::Object(members));
                }
                _ => return Err(JsonError::Unexpected(self.at)),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, JsonError> {
        self.skip(1);
        let mut items = Vec::new();
        self.ws();
        if self.peek()? == b']' {
            self.skip(1);
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value(depth.saturating_add(1))?);
            self.ws();
            match self.peek()? {
                b',' => self.skip(1),
                b']' => {
                    self.skip(1);
                    return Ok(Value::Array(items));
                }
                _ => return Err(JsonError::Unexpected(self.at)),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let start = self.at;
        let digits = self
            .s
            .get(start..start.saturating_add(4))
            .ok_or(JsonError::Truncated(start))?;
        let text = std::str::from_utf8(digits).map_err(|_| JsonError::Unexpected(start))?;
        let v = u32::from_str_radix(text, 16).map_err(|_| JsonError::Unexpected(start))?;
        self.skip(4);
        Ok(v)
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.skip(1);
        let mut out: Vec<u8> = Vec::new();
        loop {
            let b = self.peek()?;
            self.skip(1);
            match b {
                b'"' => {
                    return String::from_utf8(out).map_err(|_| JsonError::Unexpected(self.at));
                }
                b'\\' => {
                    let e = self.peek()?;
                    self.skip(1);
                    let c = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hi = self.hex4()?;
                            let code = if (0xd800..0xdc00).contains(&hi) {
                                self.eat(b"\\u")?;
                                let lo = self.hex4()?;
                                if !(0xdc00..0xe000).contains(&lo) {
                                    return Err(JsonError::Unexpected(self.at));
                                }
                                // Both halves range-checked: at most 0x10_ffff.
                                0x1_0000_u32
                                    .saturating_add(hi.saturating_sub(0xd800) << 10)
                                    .saturating_add(lo.saturating_sub(0xdc00))
                            } else {
                                hi
                            };
                            char::from_u32(code).ok_or(JsonError::Unexpected(self.at))?
                        }
                        _ => return Err(JsonError::Unexpected(self.last())),
                    };
                    let mut buf = [0; 4];
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                0..0x20 => return Err(JsonError::Unexpected(self.last())),
                _ => out.push(b),
            }
        }
    }

    fn number(&mut self) -> Result<Value, JsonError> {
        let start = self.at;
        while self
            .s
            .get(self.at)
            .is_some_and(|b| matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
        {
            self.skip(1);
        }
        let digits = self
            .s
            .get(start..self.at)
            .ok_or(JsonError::Unexpected(start))?;
        let text = std::str::from_utf8(digits).map_err(|_| JsonError::Unexpected(start))?;
        text.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(Value::Number)
            .ok_or(JsonError::Unexpected(start))
    }
}

/// Parses one JSON document.
///
/// # Errors
///
/// [`JsonError`]: too long, too deep, truncated, unexpected input, or text
/// after the value.
pub fn parse(text: &str) -> Result<Value, JsonError> {
    if text.len() > MAX_INPUT {
        return Err(JsonError::TooLong);
    }
    let s = text.strip_prefix('\u{feff}').unwrap_or(text).as_bytes();
    let mut r = Reader { s, at: 0 };
    let v = r.value(0)?;
    r.ws();
    if r.at != s.len() {
        return Err(JsonError::Trailing(r.at));
    }
    Ok(v)
}
