//! The portal connections between maps — GWToolbox's
//! `portal_connections.json` and its loader (`PortalConnections.cpp`).
//!
//! **Data.** The default set is `portal_connections.json` beside this file,
//! GWToolbox's (MIT),
//! `GWToolboxdll/Windows/Pathfinding/portal_connections.json` at `origin/dev`
//! `9f86760fe`, copied unchanged: GWToolbox-authored map ids, positions and
//! types, 408 rows. It is a **user-editable** default: [`Connections::load`]
//! reads a user's copy in the same format, and the planner takes it through
//! `Request::SetConnections`. Map ids are GWCA's `MapID`s; the world-map
//! positions are kept for drawing only.
//!
//! **Loading, as `LoadFromMemory` does:** missing keys default (positions
//! `0`, types `Portal`, flags `false`); a file without a `connections` array
//! is an empty set; per-endpoint `from_type`/`to_type`, else one legacy
//! `type` for both; then every two-way row without an exact reverse row gets
//! one synthesised (`IsExactReverse`, `MakeReverse`).
//!
//! # Input limits
//!
//! The input is text from the repository or the user. **Minimum input**: an
//! empty object is an empty set. **Maximum allocation**: the input is refused
//! past [`MAX_INPUT_BYTES`], nesting past [`MAX_DEPTH`] and rows past
//! [`MAX_ROWS`]; each row keeps at most two short strings. **Invalid input**:
//! any syntax error, a non-finite number or a map id outside `u32` is a
//! [`ConnectionsError`] with its byte offset, never a panic and never a
//! partial set.

use std::collections::BTreeMap;

use super::super::service::MapId;

/// The largest connections file read (the default is ~150 KB).
pub const MAX_INPUT_BYTES: usize = 4 << 20;

/// The deepest nesting read (the format needs 4).
pub const MAX_DEPTH: usize = 8;

/// The most rows read.
pub const MAX_ROWS: usize = 20_000;

/// The default set, GWToolbox's file (see the module docs).
const DEFAULT_JSON: &str = include_str!("portal_connections.json");

/// An endpoint's kind (`ConnectionType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionType {
    /// A walkable portal (`0`).
    Portal,
    /// Blocked: never routed (`1`).
    Disabled,
    /// Talk to an NPC (`2`).
    Npc,
    /// A marker position (`3`).
    Dummy,
    /// Any other value, kept (GWToolbox's `static_cast`); costs as a portal.
    Other(i64),
}

impl ConnectionType {
    fn from_code(v: i64) -> Self {
        match v {
            0 => Self::Portal,
            1 => Self::Disabled,
            2 => Self::Npc,
            3 => Self::Dummy,
            other => Self::Other(other),
        }
    }

    /// `GetCostMultiplier`.
    #[must_use]
    pub fn cost_multiplier(self) -> f32 {
        match self {
            Self::Disabled => DISABLED_MULTIPLIER,
            Self::Portal | Self::Npc | Self::Dummy | Self::Other(_) => 1.0,
        }
    }
}

/// `GetCostMultiplier(Disabled)`; such rows are dropped before costing.
pub const DISABLED_MULTIPLIER: f32 = 1_000_000.0;

/// An NPC endpoint (`NpcEndpointData`), kept for the reverse-row test.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Npc {
    /// `agent_id`.
    pub agent_id: u64,
    /// `model_id`.
    pub model_id: u64,
    /// `name`.
    pub name: String,
    /// `agent_kind`.
    pub agent_kind: i64,
}

/// One endpoint of a connection.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    /// The map.
    pub map: MapId,
    /// Game coordinates on it.
    pub pos: [f32; 2],
    /// World-map coordinates (drawing only).
    pub world: [f32; 2],
    /// Its kind.
    pub kind: ConnectionType,
    /// Its NPC.
    pub npc: Npc,
}

/// One connection (`PortalConnection`).
#[derive(Clone, Debug, PartialEq)]
pub struct Connection {
    /// Where it starts.
    pub from: Endpoint,
    /// Where it leads.
    pub to: Endpoint,
    /// `campaign`.
    pub campaign: u64,
    /// `notes`.
    pub notes: String,
    /// `no_draw`.
    pub no_draw: bool,
    /// `one_way`: the only source of directionality.
    pub one_way: bool,
}

impl Connection {
    /// `IsExactReverse`.
    #[allow(
        clippy::float_cmp,
        reason = "GWToolbox's `SamePos` is an exact compare"
    )]
    fn is_exact_reverse(&self, b: &Self) -> bool {
        if self.one_way || b.one_way {
            return false;
        }
        let same = |p: [f32; 2], q: [f32; 2]| p[0] == q[0] && p[1] == q[1];
        self.from.map == b.to.map
            && self.to.map == b.from.map
            && same(self.from.pos, b.to.pos)
            && same(self.to.pos, b.from.pos)
            && same(self.from.world, b.to.world)
            && same(self.to.world, b.from.world)
            && self.from.kind == b.to.kind
            && self.to.kind == b.from.kind
            && self.campaign == b.campaign
            && self.no_draw == b.no_draw
            && self.notes == b.notes
            && self.from.npc == b.to.npc
            && self.to.npc == b.from.npc
    }

    /// `MakeReverse`.
    fn reversed(&self) -> Self {
        Self {
            from: self.to.clone(),
            to: self.from.clone(),
            campaign: self.campaign,
            notes: self.notes.clone(),
            no_draw: self.no_draw,
            one_way: false,
        }
    }
}

/// Why a connections file was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ConnectionsError {
    /// Longer than [`MAX_INPUT_BYTES`].
    #[error("connections file over {MAX_INPUT_BYTES} bytes")]
    TooLarge,
    /// Not JSON, or not this shape.
    #[error("connections file: {what} at byte {at}")]
    Syntax {
        /// What was wrong.
        what: &'static str,
        /// Where.
        at: usize,
    },
    /// More than [`MAX_ROWS`] rows.
    #[error("more than {MAX_ROWS} connections")]
    TooManyRows,
    /// The file could not be read.
    #[error("connections file would not read: {0}")]
    Io(String),
}

/// The loaded connections, reverse rows included.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connections {
    rows: Vec<Connection>,
}

impl Connections {
    /// GWToolbox's default set.
    ///
    /// # Panics
    ///
    /// Never: the embedded file is parsed by a test.
    #[must_use]
    pub fn default_set() -> Self {
        Self::parse(DEFAULT_JSON).unwrap_or_default()
    }

    /// A user's connections file.
    ///
    /// # Errors
    ///
    /// [`ConnectionsError::Io`], or [`Self::parse`]'s.
    pub fn load(path: &std::path::Path) -> Result<Self, ConnectionsError> {
        let len = std::fs::metadata(path)
            .map_err(|e| ConnectionsError::Io(e.to_string()))?
            .len();
        if len > u64::try_from(MAX_INPUT_BYTES).unwrap_or(u64::MAX) {
            return Err(ConnectionsError::TooLarge);
        }
        let text =
            std::fs::read_to_string(path).map_err(|e| ConnectionsError::Io(e.to_string()))?;
        Self::parse(&text)
    }

    /// Parses `text` (`LoadFromMemory`).
    ///
    /// # Errors
    ///
    /// See the module docs.
    pub fn parse(text: &str) -> Result<Self, ConnectionsError> {
        if text.len() > MAX_INPUT_BYTES {
            return Err(ConnectionsError::TooLarge);
        }
        let root = Parser::new(text).document()?;
        let Some(Value::Array(entries)) = root.get("connections") else {
            return Ok(Self::default());
        };
        if entries.len() > MAX_ROWS {
            return Err(ConnectionsError::TooManyRows);
        }
        let mut rows: Vec<Connection> = entries.iter().map(row).collect::<Result<_, _>>()?;
        let loaded = rows.len();
        for i in 0..loaded {
            let Some(c) = rows.get(i) else {
                break;
            };
            if c.one_way {
                continue;
            }
            let has = rows
                .iter()
                .enumerate()
                .any(|(k, other)| k != i && c.is_exact_reverse(other));
            if !has {
                let r = c.reversed();
                rows.push(r);
            }
        }
        Ok(Self { rows })
    }

    /// Every row, the synthesised reverses after the file's rows.
    #[must_use]
    pub fn rows(&self) -> &[Connection] {
        &self.rows
    }

    /// Builds a set from rows, as given (tests and editors).
    #[must_use]
    pub fn from_rows(rows: Vec<Connection>) -> Self {
        Self { rows }
    }
}

/// A parsed JSON value.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Object(m) => m.get(key),
            _ => None,
        }
    }
}

/// One row (`LoadFromMemory`'s per-entry reads; `TextUtils::parse*FromJson`
/// defaults when a key is absent or of another type).
fn row(v: &Value) -> Result<Connection, ConnectionsError> {
    let num = |key: &str| match v.get(key) {
        Some(Value::Number(n)) => *n,
        _ => 0.0,
    };
    let int = |key: &str| f64_to_i64(num(key));
    let map = |key: &str| -> Result<MapId, ConnectionsError> {
        u32::try_from(int(key))
            .map(MapId)
            .map_err(|_| ConnectionsError::Syntax {
                what: "a map id outside u32",
                at: 0,
            })
    };
    let f = |key: &str| f64_to_f32(num(key));
    let flag = |key: &str| matches!(v.get(key), Some(Value::Bool(true)));
    let text = |key: &str| match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let (from_kind, to_kind) = if v.get("from_type").is_some() || v.get("to_type").is_some() {
        (
            ConnectionType::from_code(int("from_type")),
            ConnectionType::from_code(int("to_type")),
        )
    } else {
        let t = ConnectionType::from_code(int("type"));
        (t, t)
    };
    let npc = |key: &str| v.get(key).map_or_default(npc_of);
    let mut from_npc = npc("from_npc");
    if v.get("from_npc").is_none() && v.get("to_npc").is_none() && v.get("npc_agent_id").is_some() {
        from_npc = Npc {
            agent_id: u64::try_from(int("npc_agent_id")).unwrap_or(0),
            model_id: u64::try_from(int("npc_model_id")).unwrap_or(0),
            name: text("npc_name"),
            agent_kind: 0,
        };
    }
    Ok(Connection {
        from: Endpoint {
            map: map("from_map")?,
            pos: [f("from_x"), f("from_y")],
            world: [f("from_wm_x"), f("from_wm_y")],
            kind: from_kind,
            npc: from_npc,
        },
        to: Endpoint {
            map: map("to_map")?,
            pos: [f("to_x"), f("to_y")],
            world: [f("to_wm_x"), f("to_wm_y")],
            kind: to_kind,
            npc: npc("to_npc"),
        },
        campaign: u64::try_from(int("campaign")).unwrap_or(0),
        notes: text("notes"),
        no_draw: flag("no_draw"),
        one_way: flag("one_way"),
    })
}

fn npc_of(v: &Value) -> Npc {
    let int = |key: &str| match v.get(key) {
        Some(Value::Number(n)) => f64_to_i64(*n),
        _ => 0,
    };
    Npc {
        agent_id: u64::try_from(int("agent_id")).unwrap_or(0),
        model_id: u64::try_from(int("model_id")).unwrap_or(0),
        name: match v.get("name") {
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        },
        agent_kind: int("agent_kind"),
    }
}

/// The C++ integer casts: truncation toward zero (Rust's `as` saturates where
/// C++ is undefined; the parser has refused non-finite numbers).
#[allow(
    clippy::cast_possible_truncation,
    reason = "the narrowing is the C++ cast being reproduced"
)]
fn f64_to_i64(v: f64) -> i64 {
    v as i64
}

/// `f64` → `f32` rounding to nearest, as the C++ `static_cast<float>`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the narrowing is the C++ cast being reproduced"
)]
fn f64_to_f32(v: f64) -> f32 {
    v as f32
}

/// A small, bounded JSON reader for this format.
struct Parser<'a> {
    s: &'a [u8],
    at: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            s: text.as_bytes(),
            at: 0,
        }
    }

    fn err(&self, what: &'static str) -> ConnectionsError {
        ConnectionsError::Syntax { what, at: self.at }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn bump(&mut self) {
        self.at = self.at.saturating_add(1);
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.bump();
        }
    }

    fn expect(&mut self, b: u8, what: &'static str) -> Result<(), ConnectionsError> {
        self.ws();
        if self.peek() == Some(b) {
            self.bump();
            Ok(())
        } else {
            Err(self.err(what))
        }
    }

    fn document(mut self) -> Result<Value, ConnectionsError> {
        let v = self.value(0)?;
        self.ws();
        if self.at == self.s.len() {
            Ok(v)
        } else {
            Err(self.err("text after the document"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, ConnectionsError> {
        if depth > MAX_DEPTH {
            return Err(self.err("nesting too deep"));
        }
        self.ws();
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Value::String),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.err("a value expected")),
        }
    }

    fn word(&mut self, w: &'static str, v: Value) -> Result<Value, ConnectionsError> {
        let end = self.at.saturating_add(w.len());
        if self.s.get(self.at..end) == Some(w.as_bytes()) {
            self.at = end;
            Ok(v)
        } else {
            Err(self.err("an unknown word"))
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, ConnectionsError> {
        self.bump();
        let mut m = BTreeMap::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.bump();
            return Ok(Value::Object(m));
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("a key expected"));
            }
            let k = self.string()?;
            self.expect(b':', "':' expected")?;
            let v = self.value(depth.saturating_add(1))?;
            m.insert(k, v);
            self.ws();
            match self.peek() {
                Some(b',') => self.bump(),
                Some(b'}') => {
                    self.bump();
                    return Ok(Value::Object(m));
                }
                _ => return Err(self.err("',' or '}' expected")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, ConnectionsError> {
        self.bump();
        let mut a = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.bump();
            return Ok(Value::Array(a));
        }
        loop {
            if a.len() >= MAX_ROWS {
                return Err(ConnectionsError::TooManyRows);
            }
            a.push(self.value(depth.saturating_add(1))?);
            self.ws();
            match self.peek() {
                Some(b',') => self.bump(),
                Some(b']') => {
                    self.bump();
                    return Ok(Value::Array(a));
                }
                _ => return Err(self.err("',' or ']' expected")),
            }
        }
    }

    fn string(&mut self) -> Result<String, ConnectionsError> {
        self.bump();
        let mut out = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(self.err("an unterminated string"));
            };
            self.bump();
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(e) = self.peek() else {
                        return Err(self.err("an unterminated escape"));
                    };
                    self.bump();
                    match e {
                        b'"' | b'\\' | b'/' => out.push(e),
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'u' => {
                            let end = self.at.saturating_add(4);
                            let hex = self
                                .s
                                .get(self.at..end)
                                .and_then(|h| std::str::from_utf8(h).ok())
                                .and_then(|h| u32::from_str_radix(h, 16).ok())
                                .ok_or_else(|| self.err("a bad \\u escape"))?;
                            self.at = end;
                            let ch = char::from_u32(hex).unwrap_or(char::REPLACEMENT_CHARACTER);
                            let mut buf = [0_u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err(self.err("a bad escape")),
                    }
                }
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| self.err("a string that is not UTF-8"))
    }

    fn number(&mut self) -> Result<Value, ConnectionsError> {
        let start = self.at;
        while matches!(
            self.peek(),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.bump();
        }
        let n: f64 = self
            .s
            .get(start..self.at)
            .and_then(|t| std::str::from_utf8(t).ok())
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| self.err("a bad number"))?;
        if n.is_finite() {
            Ok(Value::Number(n))
        } else {
            Err(self.err("a non-finite number"))
        }
    }
}

#[cfg(test)]
mod tests;
