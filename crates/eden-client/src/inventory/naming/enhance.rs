//! Whether an item's name is blue (`ItemEnhance`, `0x93f`): the composer's blue
//! bit, which **the statement finalize** sets when it finalises a non-empty
//! description statement whose colour is **2** — the colour every modifier line
//! ("+15% …") is written in. So an item is blue when its description has a
//! colour-2 statement; gold, purple and green win over it by the item's flags
//! (the name step's order).
//!
//! The statements come from three places, here as colours:
//! - the pre-process: item flags `0x80_0000` (`0x995`)
//!   and `(flags & 0xc00_0000) == 0x800_0000` (`0xd81f`) write colour 2 and
//!   finalise; flags `2 | 0x4000` with a type writes colour 1; flags
//!   `0x20_0000` (type ≠ 5) colour 0; type `0x11` skips the codes;
//! - the code processing (the `0x3ff00000` opcode switch):
//!   [`colour_of`] below, each statement's colour; a code with bit `0x80000`
//!   ends a group and the group's end finalises; codes with the top two bits
//!   set or bit `0x40000` are skipped; some opcodes finalise at once (their
//!   helpers and the rune arm);
//! - the post-process writes colours 0 and 8 only (never blue).
//!
//! **Assumed:** a lookup-table arm (`0x271`'s, the
//! `0x26e`/`0x26f`/`0x272`/`0x273` lists, the rune name) is taken to yield a
//! string; every arm that writes colour 2 under such a lookup is counted. **Not
//! modelled:** the statement *texts* (only whether one is pending, and its
//! colour).
//!
//! GWToolbox's `GetRarity` reads the same bit off the composed name.
//!
//! Untrusted input: the codes are the wire's (`MAX_CODES`); one pass over
//! them plus the look-ahead scans, no allocation.

/// A code's opcode (`code >> 20 & 0x3ff`).
const fn opcode(code: u32) -> u32 {
    code >> 20 & 0x3ff
}

/// `(code >> 8) & 0x3ff`.
const fn arg_hi(code: u32) -> u32 {
    code >> 8 & 0x3ff
}

/// `code & 0xff`.
const fn arg_lo(code: u32) -> u32 {
    code & 0xff
}

/// A code the code processing skips: top bits `11` or bit `0x40000`.
const fn skipped(code: u32) -> bool {
    code >> 30 == 3 || code & 0x4_0000 != 0
}

/// The group-end bit (`0x80000`).
const GROUP_END: u32 = 0x8_0000;

/// What a code does to the description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    /// No statement.
    None,
    /// A statement of this colour, finalised at the group's end.
    Statement(u8),
    /// A statement of this colour, finalised at once.
    Finalised(u8),
}

/// The composer's state the colours read.
#[derive(Debug)]
struct State {
    /// The pending statement's colour.
    colour: u8,
    /// A statement waits for its finalise.
    pending: bool,
    /// `0x24b` came after a prefix rune.
    bit2: bool,
    /// The damage type: `0x24b` sets it; `0xe` by default.
    attribute: u32,
    /// The flags of the `0x253` just before (one code's life).
    rune_flags: u32,
    /// The item's type.
    item_type: u8,
    /// Blue: a colour-2 statement was finalised.
    blue: bool,
}

impl State {
    fn finalise(&mut self) {
        if self.pending && self.colour == 2 {
            self.blue = true;
        }
        self.pending = false;
    }

    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Statement(c) => {
                self.colour = c;
                self.pending = true;
            }
            Effect::Finalised(c) => {
                self.colour = c;
                self.pending = true;
                self.finalise();
            }
        }
    }
}

/// Whether a later code (anywhere after `at`) has opcode `op`.
fn later(codes: &[u32], at: usize, op: u32) -> bool {
    codes
        .get(at.saturating_add(1)..)
        .unwrap_or_default()
        .iter()
        .any(|&c| opcode(c) == op)
}

/// The code processing's arm for the code at `at`, as a colour.
#[allow(
    clippy::match_same_arms,
    reason = "arms grouped by the client's switch cases and helpers, each commented"
)]
fn colour_of(s: &mut State, codes: &[u32], at: usize) -> Effect {
    use Effect::{Finalised, None, Statement};
    let Some(&code) = codes.get(at) else {
        return None;
    };
    match opcode(code) {
        // Opcode 6 writes a statement (colour 0, unless the top bits are `10`);
        // `0x201` ("Armor -n while attacking") writes one in colour 2.
        6 if code >> 30 != 2 => Statement(0),
        0x201 => Statement(2),
        // A rune affix: bit `0x20000` and not type 8 → colour 2, finalised
        // and a prefix sets rune flag 2.
        7 | 0x253 => {
            let flags = if code & 0x2_0000 != 0 {
                1
            } else if code & 1 == 0 {
                2
            } else {
                4
            };
            s.rune_flags |= flags;
            if flags == 1 && s.item_type != 8 {
                Finalised(2)
            } else {
                None
            }
        }
        0x202..=0x221
        | 0x223
        | 0x224
        | 0x225..=0x22b
        | 0x22d..=0x239
        | 0x23b
        | 0x23e
        | 0x23f
        | 0x241
        | 0x242
        | 0x246
        | 0x247
        | 0x251
        | 0x252
        | 0x254
        | 0x25a
        | 0x25f
        | 0x260
        | 0x265
        | 0x26b
        | 0x274
        | 0x27f
        | 0x280..=0x284
        | 0x289
        | 0x28a
        | 0x222 => Statement(2),
        // Written only when no later code has the same opcode.
        0x22c if !later(codes, at, 0x22c) => Statement(1),
        0x23c if !later(codes, at, 0x23c) => Statement(1),
        0x248 if !later(codes, at, 0x248) => {
            let c = if s.attribute == 0xe || !s.bit2 { 1 } else { 2 };
            s.bit2 = false;
            Statement(c)
        }
        0x23a => Statement(if arg_lo(code) == 1 { 1 } else { 2 }),
        0x23d | 0x244 | 0x262 | 0x267 => Statement(1),
        0x249 if arg_hi(code) > 100 => Statement(1),
        0x24b => {
            s.attribute = arg_hi(code);
            if s.rune_flags & 2 != 0 {
                s.bit2 = true;
            }
            if s.item_type == 8 { Statement(2) } else { None }
        }
        0x24d if arg_hi(code) == 1 => Statement(1),
        0x245 | 0x25b | 0x263 | 0x278 => Statement(0),
        0x261 if s.item_type == 5 => Statement(0),
        // `0x258` waits for a later `0x259`; both, and `0x27e`, run
        // as well: colour 2, finalised.
        600 if !later(codes, at, 0x259) => Finalised(2),
        0x259 | 0x27e => Finalised(2),
        0x26c | 0x26d | 0x26e | 0x26f | 0x270..=0x273 | 0x275 | 0x286 => Finalised(2),
        0x277 if arg_lo(code) != 9 && arg_hi(code) != 9 => {
            s.apply(Finalised(2));
            Statement(2)
        }
        0x285 if arg_hi(code) != 9 => Statement(2),
        // Colour 1, or 2 after a prefix rune's `0x24b`.
        0x27a => {
            let c = if s.attribute == 0xe || !s.bit2 { 1 } else { 2 };
            s.bit2 = false;
            Finalised(c)
        }
        0x27b | 0x27d => Statement(1),
        0x27c => Finalised(1),
        _ => None,
    }
}

/// Whether the composer sets the blue bit for an item of `item_type` with
/// `flags` and `codes` (the mod stream, terminator excluded).
#[must_use]
pub fn enhanced(item_type: u8, flags: u32, codes: &[u32]) -> bool {
    let mut s = State {
        colour: 1,
        pending: false,
        bit2: false,
        attribute: 0xe,
        rune_flags: 0,
        item_type,
        blue: false,
    };
    // The pre-process.
    if flags & 0x80_0000 != 0 {
        s.apply(Effect::Finalised(2));
    }
    if flags & 0xc00_0000 == 0x800_0000 {
        s.apply(Effect::Finalised(2));
    }
    if flags & 2 != 0 && item_type != 0 && flags & 0x4000 != 0 {
        s.apply(Effect::Finalised(1));
    }
    if flags & 0x20_0000 != 0 && item_type != 5 {
        s.apply(Effect::Finalised(0));
    }
    // Type `0x11`: the codes are not processed.
    if item_type == 0x11 {
        return s.blue;
    }
    // The code processing, group by group.
    let mut rune_life = 0u8;
    for (at, &code) in codes.iter().enumerate() {
        if !skipped(code) {
            let was_rune = matches!(opcode(code), 7 | 0x253);
            let effect = colour_of(&mut s, codes, at);
            s.apply(effect);
            // The rune flags live for the code after a `0x253`.
            if was_rune {
                rune_life = 1;
            } else if rune_life > 0 {
                rune_life = rune_life.saturating_sub(1);
                if rune_life == 0 {
                    s.rune_flags = 0;
                }
            } else {
                s.rune_flags = 0;
            }
        }
        if code & GROUP_END != 0 {
            // The group's end: the rune flags start over.
            s.finalise();
            s.rune_flags = 0;
            rune_life = 0;
        }
    }
    s.finalise();
    s.blue
}
