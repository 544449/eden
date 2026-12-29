//! The UI forms file: default placement for every form-placed frame.
//!
//! The forms file is the archive **fileId 96337**. It is a plain INI: one
//! section per form (`[GmView]`, `[GmView-Dialog]`, `[UiCharSelect]`, …), a
//! `DefSize` key (the form's design size), an optional `ScaleMode = contain`,
//! and one key per control:
//!
//! ```text
//! Name = PosX, PosY, SizeX, SizeY, Locks, SizeMinX, SizeMinY
//! ```
//!
//! [`FormsFile::parse`] reads it in two stages: the INI grammar, then the
//! fields. Placement math (the form's position and size) is not here: it needs
//! the parent's size and lives with the frame tree (`eden_ui::game::forms`).
//!
//! # The INI grammar
//!
//! A five-state machine over the text, with whitespace ` \t\r\n` and line ends
//! `\r\n`:
//!
//! * **Line start**: whitespace is skipped; `[` opens a section; `;` opens a
//!   comment **only when the previous character is whitespace** (or the file
//!   start); anything else, `;` and `=` included, starts a key.
//! * **Section**: every character up to `]` or a line end is the name, not
//!   trimmed; either one closes it (so `[A` at a line end is section `A`).
//!   Text after `]` is back at line start. A header cut off by the end of the
//!   input is dropped.
//! * **Key**: up to `=`, a line end, or a `;` after whitespace; trailing
//!   whitespace is trimmed. A key with no `=` is still a key.
//! * **Value**: fields split on `,`; leading whitespace skipped, trailing
//!   trimmed; `"` toggles quoting, and a quoted run keeps `,`, `;` and line
//!   feeds (it drops `\r`). A `,` always emits a field, even an empty one; a
//!   line end or a `;` after whitespace emits the pending field only if it is
//!   non-empty.
//!
//! **Names are case-insensitive and a repeated section or key merges into the
//! first**, one field at a time (a later line's field `i` replaces field `i`).
//! Retail has one repeat, `[GmView-Dialog]` `PetCommanderHero2`, on two
//! identical lines.
//!
//! # Fields
//!
//! # Fields, as the form load reads them
//!
//! `DefSize` fields 0 and 1 are read unsigned; `ScaleMode` field 0 is compared
//! case-insensitively with `contain`; every other key is a control: fields 0, 1
//! signed (stored `s16`), 2, 3, 5, 6 unsigned (stored `u16`), field 4 a string
//! of lock letters ([`locks`]). Every read defaults to 0 (or `""`): a missing
//! field, a missing key, or a field with no leading digits.
//!
//! The string-to-int with radix 0: C `isspace` skipped, an optional `+`/`-`,
//! radix 16 after `0x`/`0X` and **10 otherwise (no octal)**, accumulated in 32
//! bits with wrap. Assumed: the unsigned read is the same walk; the low 16 bits
//! kept are the same either way. Retail has no `0x`, its only leading zeros are
//! `000`, and its negatives are all in the signed fields 0 and 1.
//!
//! A key before the first header has no section, so it is refused
//! ([`FormsError::KeyBeforeSection`]).
//!
//! # What is refused or dropped
//!
//! * Input must be ASCII. The retail file is (74 847 bytes, no BOM, CRLF,
//!   checked by the retail test); anything else is refused.
//! * A NUL ends the text.
//! * Only fields 0–6 are kept; no others are read.
//! * Two distinct form names with equal case-insensitive hashes are both kept;
//!   the hash lives in `eden_ui::game::frame_name_hash`, which this crate may
//!   not name.
//!
//! # Parsing limits
//!
//! * **Minimum valid input**: empty — zero forms.
//! * **Maximum allocation**: linear in the input, which is capped at
//!   [`MAX_FORMS_LEN`] (retail: 74 847 bytes). Each name is a copy of input
//!   bytes; each key holds at most [`FIELDS`] fields; lookups are hashed.
//! * **Truncation**: a cut-off file yields the forms up to the cut. The only
//!   grammar error is a key before any header.
//! * **Unknown version / invalid offset**: the format has neither.
//!
//! No game data is in this file; the forms are read from the player's archive at runtime.

use std::collections::HashMap;

/// The largest forms file accepted: 1 MiB, fourteen times retail's 74 847
/// bytes.
pub const MAX_FORMS_LEN: usize = 1 << 20;

/// Fields kept per key: fields 0–6 are read.
pub const FIELDS: usize = 7;

/// Why a forms file was refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FormsError {
    /// Longer than [`MAX_FORMS_LEN`].
    #[error("forms file is {len} bytes; the cap is {MAX_FORMS_LEN}")]
    TooLarge {
        /// The input length.
        len: usize,
    },
    /// A byte outside ASCII (see "What is refused or dropped").
    #[error("forms file: byte {offset} is not ASCII")]
    NotAscii {
        /// Its offset.
        offset: usize,
    },
    /// A key before the first `[section]`.
    #[error("forms file: the key at byte {offset} is outside any section")]
    KeyBeforeSection {
        /// The offset of the key's first character.
        offset: usize,
    },
}

/// The lock bits of field 4. Letters are case-insensitive; any other character
/// is skipped and clears the "previous edge" a `z` reads. **Not** the frame's
/// anchor bits: `b1 l2 r4 t8` here, `l2 b4 r8 t10` on a frame.
pub mod locks {
    /// `b`: keep the distance to the bottom edge.
    pub const BOTTOM: u32 = 0x01;
    /// `l`: keep the distance to the left edge.
    pub const LEFT: u32 = 0x02;
    /// `r`: keep the distance to the right edge.
    pub const RIGHT: u32 = 0x04;
    /// `t`: keep the distance to the top edge.
    pub const TOP: u32 = 0x08;
    /// `s`: size and place relative to the screen, not the parent.
    pub const SCREEN: u32 = 0x10;
    /// `h`: centre horizontally; `PosX` is an offset from that.
    pub const H_CENTRE: u32 = 0x20;
    /// `v`: centre vertically; `PosY` is an offset from that.
    pub const V_CENTRE: u32 = 0x40;
    /// `bz`: inset the bottom edge by the safe zone.
    pub const BOTTOM_SAFE: u32 = BOTTOM << 7;
    /// `lz`: inset the left edge by the safe zone.
    pub const LEFT_SAFE: u32 = LEFT << 7;
    /// `rz`: inset the right edge by the safe zone.
    pub const RIGHT_SAFE: u32 = RIGHT << 7;
    /// `tz`: inset the top edge by the safe zone.
    pub const TOP_SAFE: u32 = TOP << 7;
}

/// One control key: `Name = PosX, PosY, SizeX, SizeY, Locks, MinX, MinY`.
/// Design-space units, top-down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlSpec {
    /// The key, as written (matching is case-insensitive).
    pub name: String,
    /// Fields 0, 1.
    pub pos: [i16; 2],
    /// Fields 2, 3; 0 means "the frame's own size".
    pub size: [u16; 2],
    /// Field 4, as [`locks`] bits.
    pub locks: u32,
    /// Fields 5, 6.
    pub min: [u16; 2],
}

/// One section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    /// The section name, as written (matching is case-insensitive).
    pub name: String,
    /// `DefSize`: the design size the control fields are written against.
    pub def_size: [u16; 2],
    /// `ScaleMode = contain`.
    pub contain: bool,
    /// The controls, in order of first appearance.
    pub controls: Vec<ControlSpec>,
}

impl Form {
    /// The control named `name`, compared case-insensitively (ASCII).
    pub fn control(&self, name: &str) -> Option<&ControlSpec> {
        self.controls
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }
}

/// The parsed forms file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormsFile {
    /// The forms, in order of first appearance.
    pub forms: Vec<Form>,
}

impl FormsFile {
    /// Parses the forms file's bytes (see the module docs).
    ///
    /// # Errors
    ///
    /// [`FormsError::TooLarge`] past [`MAX_FORMS_LEN`];
    /// [`FormsError::NotAscii`] for a byte `>= 0x80` before the first NUL;
    /// [`FormsError::KeyBeforeSection`] for a key before the first header.
    pub fn parse(bytes: &[u8]) -> Result<Self, FormsError> {
        if bytes.len() > MAX_FORMS_LEN {
            return Err(FormsError::TooLarge { len: bytes.len() });
        }
        let text = bytes.split(|b| *b == 0).next().unwrap_or_default();
        if let Some(offset) = text.iter().position(|b| !b.is_ascii()) {
            return Err(FormsError::NotAscii { offset });
        }
        let profile = Profile::parse(text)?;
        Ok(Self {
            forms: profile.sections.iter().map(Form::load).collect(),
        })
    }

    /// The form named `name`, compared case-insensitively (ASCII).
    pub fn form(&self, name: &str) -> Option<&Form> {
        self.forms
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
    }
}

// ---- stage 1: the INI reader ------------------------------------------------

/// One key's fields; `None` is a field never written.
#[derive(Debug, Default)]
struct Key {
    name: String,
    fields: [Option<String>; FIELDS],
}

#[derive(Debug, Default)]
struct Section {
    name: String,
    keys: Vec<Key>,
    index: HashMap<String, usize>,
}

impl Section {
    /// The key named `name` (case-insensitive), added if new.
    fn key_index(&mut self, name: String) -> usize {
        let folded = name.to_ascii_lowercase();
        if let Some(&i) = self.index.get(&folded) {
            return i;
        }
        let i = self.keys.len();
        self.index.insert(folded, i);
        self.keys.push(Key {
            name,
            ..Key::default()
        });
        i
    }

    fn key(&self, name: &str) -> Option<&Key> {
        self.index
            .get(&name.to_ascii_lowercase())
            .and_then(|&i| self.keys.get(i))
    }

    /// The string read; `""` when absent.
    fn string(&self, key: &str, field: usize) -> &str {
        self.key(key)
            .and_then(|k| k.fields.get(field)?.as_deref())
            .unwrap_or("")
    }
}

#[derive(Debug, Default)]
struct Profile {
    sections: Vec<Section>,
    index: HashMap<String, usize>,
}

/// `Parse`'s states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    LineStart,
    Comment,
    Section,
    Key,
    Value,
}

const fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n')
}

const fn is_eol(c: u8) -> bool {
    matches!(c, b'\r' | b'\n')
}

/// ASCII bytes to a `String` (the caller has checked they are ASCII).
fn text(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

impl Profile {
    /// The section named `name`, added if new.
    fn section_index(&mut self, name: String) -> usize {
        let folded = name.to_ascii_lowercase();
        if let Some(&i) = self.index.get(&folded) {
            return i;
        }
        let i = self.sections.len();
        self.index.insert(folded, i);
        self.sections.push(Section {
            name,
            ..Section::default()
        });
        i
    }

    /// The whole text, see the module docs.
    fn parse(src: &[u8]) -> Result<Self, FormsError> {
        let mut r = Reader::default();
        // The start counts as "after whitespace" for a `;`; a line end stands
        // in for it.
        let mut prev = b'\n';
        for (offset, &c) in src.iter().enumerate() {
            r.step(offset, c, prev)?;
            prev = c;
        }
        r.finish();
        Ok(r.profile)
    }
}

/// `Parse`'s working state. Positions, not names, so a long name is hashed
/// once, not once per field.
#[derive(Debug, Default)]
struct Reader {
    profile: Profile,
    state: State,
    /// `None` until the first header.
    section: Option<usize>,
    /// The current key, in the current section.
    key: usize,
    buf: Vec<u8>,
    /// Trailing unquoted whitespace in `buf`, trimmed when it is emitted.
    trail: usize,
    field: usize,
    quoted: bool,
}

impl Reader {
    fn step(&mut self, offset: usize, c: u8, prev: u8) -> Result<(), FormsError> {
        // A `;` opens a comment only after whitespace or at the start.
        let comment = c == b';' && is_space(prev);
        match self.state {
            State::LineStart => {
                if comment {
                    self.state = State::Comment;
                } else if c == b'[' {
                    self.buf.clear();
                    self.state = State::Section;
                } else if !is_space(c) {
                    if self.section.is_none() {
                        return Err(FormsError::KeyBeforeSection { offset });
                    }
                    self.buf.clear();
                    self.push(c);
                    self.state = State::Key;
                }
            }
            State::Comment => {
                if is_eol(c) {
                    self.state = State::LineStart;
                }
            }
            State::Section => {
                if c == b']' || is_eol(c) {
                    let name = text(&self.buf);
                    self.section = Some(self.profile.section_index(name));
                    self.state = State::LineStart;
                } else {
                    self.buf.push(c);
                }
            }
            State::Key => {
                if comment || is_eol(c) || c == b'=' {
                    self.end_key();
                    self.state = match c {
                        b'=' => State::Value,
                        b';' => State::Comment,
                        _ => State::LineStart,
                    };
                } else {
                    self.push(c);
                }
            }
            State::Value => self.value(c, comment),
        }
        Ok(())
    }

    fn value(&mut self, c: u8, comment: bool) {
        if c == b'"' {
            self.quoted = !self.quoted;
        } else if self.quoted {
            self.trail = 0;
            if c != b'\r' {
                self.buf.push(c);
            }
        } else if comment || is_eol(c) || c == b',' {
            if c == b',' || !self.buf.is_empty() {
                self.end_field();
            }
            self.buf.clear();
            self.trail = 0;
            self.state = match c {
                b',' => State::Value,
                b';' => State::Comment,
                _ => State::LineStart,
            };
        } else if !(is_space(c) && self.buf.is_empty()) {
            self.push(c);
        }
    }

    /// Appends an unquoted character, counting trailing whitespace.
    fn push(&mut self, c: u8) {
        self.buf.push(c);
        self.trail = if is_space(c) {
            self.trail.saturating_add(1)
        } else {
            0
        };
    }

    /// `buf` with its trailing whitespace trimmed, emptied.
    fn take(&mut self) -> String {
        self.buf.truncate(self.buf.len().saturating_sub(self.trail));
        self.trail = 0;
        let s = text(&self.buf);
        self.buf.clear();
        s
    }

    /// Adds the key without a value: it exists from here on.
    fn end_key(&mut self) {
        let name = self.take();
        if let Some(section) = self.section.and_then(|s| self.profile.sections.get_mut(s)) {
            self.key = section.key_index(name);
        }
        self.field = 0;
        self.quoted = false;
    }

    /// Stores one field; fields past [`FIELDS`] are never read and are not
    /// kept.
    fn end_field(&mut self) {
        let value = self.take();
        let slot = self
            .section
            .and_then(|s| self.profile.sections.get_mut(s))
            .and_then(|s| s.keys.get_mut(self.key))
            .and_then(|k| k.fields.get_mut(self.field));
        if let Some(slot) = slot {
            *slot = Some(value);
        }
        self.field = self.field.saturating_add(1);
    }

    /// The end of the text: a pending key or non-empty field is emitted.
    fn finish(&mut self) {
        match self.state {
            State::Key => self.end_key(),
            State::Value if !self.buf.is_empty() => self.end_field(),
            _ => {}
        }
    }
}

// ---- stage 2: the fields -----------------------------------------------------

/// The string-to-int at radix 0: C `isspace` skipped, an optional sign, radix
/// 16 after `0x`/`0X` and 10 otherwise (no octal), accumulated in 32 bits with
/// wrap. No digits reads 0, which is also every field's default.
fn str_to_int(s: &str) -> i32 {
    let mut b = s.as_bytes();
    while let [b' ' | b'\t'..=b'\r', rest @ ..] = b {
        b = rest;
    }
    let neg = b.first() == Some(&b'-');
    if let [b'-' | b'+', rest @ ..] = b {
        b = rest;
    }
    let radix = match b {
        [b'0', b'x' | b'X', rest @ ..] => {
            b = rest;
            16
        }
        _ => 10,
    };
    let mut v = 0i32;
    for &c in b {
        let Some(d) = char::from(c).to_digit(radix) else {
            break;
        };
        // Both are below 17: the casts are lossless.
        v = v
            .wrapping_mul(radix.cast_signed())
            .wrapping_add(d.cast_signed());
    }
    if neg { v.wrapping_neg() } else { v }
}

/// A signed read, stored as `s16` (posX/posY).
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client stores the 32-bit result in 16 bits"
)]
fn int16(section: &Section, key: &str, field: usize) -> i16 {
    str_to_int(section.string(key, field)) as i16
}

/// An unsigned read, stored as `u16`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client stores the 32-bit result in 16 bits"
)]
fn uint16(section: &Section, key: &str, field: usize) -> u16 {
    str_to_int(section.string(key, field)).cast_unsigned() as u16
}

/// Field 4's lock letters.
fn parse_locks(s: &str) -> u32 {
    let mut bits = 0;
    let mut edge = 0;
    for c in s.bytes() {
        let this = match c.to_ascii_lowercase() {
            b'b' => locks::BOTTOM,
            b'l' => locks::LEFT,
            b'r' => locks::RIGHT,
            b't' => locks::TOP,
            b's' => {
                bits |= locks::SCREEN;
                0
            }
            b'h' => {
                bits |= locks::H_CENTRE;
                0
            }
            b'v' => {
                bits |= locks::V_CENTRE;
                0
            }
            b'z' => {
                bits |= edge << 7;
                0
            }
            _ => 0,
        };
        bits |= this;
        edge = this;
    }
    bits
}

impl Form {
    fn load(section: &Section) -> Self {
        let controls = section
            .keys
            .iter()
            .filter(|k| {
                !k.name.eq_ignore_ascii_case("DefSize") && !k.name.eq_ignore_ascii_case("ScaleMode")
            })
            .map(|k| ControlSpec {
                name: k.name.clone(),
                pos: [int16(section, &k.name, 0), int16(section, &k.name, 1)],
                size: [uint16(section, &k.name, 2), uint16(section, &k.name, 3)],
                locks: parse_locks(section.string(&k.name, 4)),
                min: [uint16(section, &k.name, 5), uint16(section, &k.name, 6)],
            })
            .collect();
        Self {
            name: section.name.clone(),
            def_size: [uint16(section, "DefSize", 0), uint16(section, "DefSize", 1)],
            contain: section
                .string("ScaleMode", 0)
                .eq_ignore_ascii_case("contain"),
            controls,
        }
    }
}

#[cfg(test)]
mod tests;
