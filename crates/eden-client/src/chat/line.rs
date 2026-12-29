//! A received line as the client's chat log composes it: the finalize's text
//! wrapped in the client's own template, as **coded units** (the string encoder),
//! never as text.
//!
//! | Finalize | Line |
//! |---|---|
//! | `94` | the text, no wrapper; chat channel 13 prefixed with `0xe188` (`<quote>`) |
//! | `95` | `0x66b(10 name, 11 text)` — the name is a coded segment |
//! | `96` | tag ? `0x66b(10 0x813(7 name, 8 tag), 11 text)` : `0x66b(7 name, 11 text)` |
//! | `97` | `0x66b` / `0x66c` (observing, chat channel 11) / `0x8dd0` (chat channel 1) of `(7 name, 11 text)` |
//!
//! The string encoder's parameter numbers are the wire's: `7`–`9` literal
//! (`0x107`–`0x109`), `10`–`12` a nested segment (`0x10A`–`0x10C`), both
//! filling `%str1%`–`%str3%`. A segment is closed by
//! `TERM_INTERMEDIATE`, as is a literal; the encoding concatenation pops the first
//! string's terminator and writes `CONCAT_CODED`.
//!
//! **Every input is validated before it is composed, and the composition
//! after** (the coded-text validation on every inbound edge): a string that
//! fails is dropped whole, and the reason is a [`Part`], never a unit of it.

use eden_text::{CONCAT_CODED, TERM_FINAL, TERM_INTERMEDIATE, encode_u32};

use super::channel::CommType;
use super::units::ChatUnits;

/// The client's chat templates.
pub mod template {
    /// `<a=1>%str1%</a>: <quote>%str2%`.
    pub const PLAYER: u32 = 0x66b;
    /// `<a=1>%str1%</a> (Observer): <quote>%str2%`.
    pub const OBSERVER: u32 = 0x66c;
    /// `<a=1>%str1%</a> (Ally): <quote>%str2%`.
    pub const ALLY: u32 = 0x8dd0;
    /// `%str1% [lbracket]%str2%[rbracket]`: `Name [TAG]`.
    pub const NAME_TAG: u32 = 0x813;
    /// `<quote>%str1%`, prefixed bare to every chat channel 13 line.
    pub const QUOTE: u32 = 0xe188;
}

/// The string encoder's parameter numbers.
mod param {
    /// `%str1%`, literal.
    pub(super) const STR1_LITERAL: u16 = 0x107;
    /// `%str2%`, literal.
    pub(super) const STR2_LITERAL: u16 = 0x108;
    /// `%str2%`, a nested segment.
    pub(super) const STR2_SEGMENT: u16 = 0x10B;
}

/// Which part of a line failed validation. A category, never content
/// (an Eden deviation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The message body.
    Body,
    /// The sender's name (`95`'s coded name).
    Name,
    /// The line as composed: a name or tag the grammar refuses in a literal.
    Composed,
}

/// Who a finalize names (the receive side of `eden_network`'s
/// `ChatSender`, copied by the composition root).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sender {
    /// `94` with slot `0`: the system.
    System,
    /// `94` with a player slot.
    Slot(u16),
    /// `95`: an agent's coded name (`wstr[8]`).
    Agent {
        /// The name, a coded string.
        name: ChatUnits,
    },
    /// `96`: a sender outside the instance.
    External {
        /// The name, literal (`wstr[32]`).
        name: ChatUnits,
        /// The guild tag, literal (`wstr[6]`); empty when none.
        guild_tag: ChatUnits,
    },
    /// `97`: a player slot.
    PlayerSlot(u16),
}

/// The template a `97` line uses: `0x8dd0` on
/// Chat channel 1, `0x66c` on chat channel 11 while observing, else `0x66b`.
pub const fn player_template(comm: CommType, observing: bool) -> u32 {
    match comm {
        CommType::Allies => template::ALLY,
        CommType::Group if observing => template::OBSERVER,
        _ => template::PLAYER,
    }
}

/// The units of `text` + a terminator, if the grammar accepts them.
fn validated(text: &[u16]) -> Option<Vec<u16>> {
    let mut units = Vec::with_capacity(text.len().saturating_add(1));
    units.extend_from_slice(text);
    units.push(TERM_FINAL);
    valid(&units).then_some(units)
}

/// The coded-text validation: `eden_text::parse` over the units (depth-capped).
pub(crate) fn valid(units: &[u16]) -> bool {
    let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    eden_text::parse(&bytes).is_ok()
}

/// A coded-string builder: the client's encoder in miniature.
struct Encoder(Vec<u16>);

impl Encoder {
    fn new(id: u32) -> Self {
        Self(encode_u32(id))
    }

    /// A literal parameter: `param`, the units, `TERM_INTERMEDIATE`.
    fn literal(mut self, param: u16, units: &[u16]) -> Self {
        self.0.push(param);
        self.0.extend_from_slice(units);
        self.0.push(TERM_INTERMEDIATE);
        self
    }

    /// A segment parameter: `param`, the coded units without their
    /// terminator, `TERM_INTERMEDIATE`.
    fn segment(mut self, param: u16, coded: &[u16]) -> Self {
        self.0.push(param);
        self.0.extend_from_slice(unterminated(coded));
        self.0.push(TERM_INTERMEDIATE);
        self
    }

    /// The string, terminated.
    fn finish(mut self) -> Vec<u16> {
        self.0.push(TERM_FINAL);
        self.0
    }
}

/// `coded` without its final `TERM_FINAL`.
fn unterminated(coded: &[u16]) -> &[u16] {
    match coded.split_last() {
        Some((&TERM_FINAL, rest)) => rest,
        _ => coded,
    }
}

/// The encoding concatenation `(a, b)`: `a` without its terminator, `CONCAT_CODED`, `b`.
fn cat(a: &[u16], b: &[u16]) -> Vec<u16> {
    let mut out = unterminated(a).to_vec();
    out.push(CONCAT_CODED);
    out.extend_from_slice(b);
    out
}

/// The line the client's chat log would show for this finalize, as terminated coded
/// units. `name` is the player-table name for a slot sender (`97`), when
/// known.
///
/// # Errors
///
/// The [`Part`] that failed validation.
pub fn compose(
    comm: CommType,
    sender: &Sender,
    text: &ChatUnits,
    player_name: Option<&ChatUnits>,
    observing: bool,
) -> Result<Vec<u16>, Part> {
    let body = validated(text.units()).ok_or(Part::Body)?;
    let line = match sender {
        Sender::System | Sender::Slot(_) => {
            if comm == CommType::Advisory {
                cat(&Encoder::new(template::QUOTE).finish(), &body)
            } else {
                body
            }
        }
        Sender::Agent { name } => {
            let name = validated(name.units()).ok_or(Part::Name)?;
            Encoder::new(template::PLAYER)
                .segment(eden_text::PARAM_SEGMENT_FIRST, &name)
                .segment(param::STR2_SEGMENT, &body)
                .finish()
        }
        Sender::External { name, guild_tag } if !guild_tag.units().is_empty() => {
            let sender = Encoder::new(template::NAME_TAG)
                .literal(param::STR1_LITERAL, name.units())
                .literal(param::STR2_LITERAL, guild_tag.units())
                .finish();
            Encoder::new(template::PLAYER)
                .segment(eden_text::PARAM_SEGMENT_FIRST, &sender)
                .segment(param::STR2_SEGMENT, &body)
                .finish()
        }
        Sender::External { name, .. } => Encoder::new(template::PLAYER)
            .literal(param::STR1_LITERAL, name.units())
            .segment(param::STR2_SEGMENT, &body)
            .finish(),
        Sender::PlayerSlot(_) => {
            let name = player_name.map_or_default(ChatUnits::units);
            Encoder::new(player_template(comm, observing))
                .literal(param::STR1_LITERAL, name)
                .segment(param::STR2_SEGMENT, &body)
                .finish()
        }
    };
    if valid(&line) {
        Ok(line)
    } else {
        Err(Part::Composed)
    }
}
