//! GWToolbox's shorthand weapon ping (`GameSettings.h` 96
//! `shorthand_item_ping` **on**; `GameSettings.cpp` `OnPingWeaponSet`
//! 2158–2173, `PingItem` 1320–1349, `PendingChatMessage::Send` 1392–1425,
//! `SanitiseForSend` 1449–1454; `Utils/ToolboxUtils.cpp`
//! `ShorthandItemDescription` 1319–1568).
//!
//! With the switch on, the player's own weapon-set ping (`kSendPingWeaponSet`,
//! the client's `CtoS 37` call) is blocked and each of the set's two items
//! (lead, then off-hand) becomes one party chat message: the item's complete
//! coded name, `\x2\x102\x2`, then [`shorthand`] of its coded description. The
//! message is decoded, its `<…>` tags dropped and its lines (`\n`) sent as
//! [`send_chunks`] packs them.
//!
//! [`shorthand`] is the rewrite chain as written, over the coded units: each
//! `ctre` pattern is a [`Tok`] sequence (`.` matches any unit but `\n`,
//! `ctre`'s default), each `ctre_regex_replace*` replaces every
//! non-overlapping leftmost match, each `ctre::match` tests the whole string.
//!
//! Eden differs: the two armour appends print the one-or-two-unit capture only;
//! GWToolbox's `swprintf("%ls", capture.data)` prints from the capture to the end of
//! the info string (a `string_view` is not terminated). Armour is never pinged by the
//! item ping (weapon sets only), so this changes nothing the ping sends.
//!
//! Source: transcribed from GWToolbox++.

use crate::inventory::tools::item_type;

/// One pattern token.
#[derive(Clone, Copy, Debug)]
pub enum Tok {
    /// One literal unit.
    U(u16),
    /// `.`: any unit but `\n`.
    Any,
    /// `[…]`: one of these units.
    Set(&'static [u16]),
    /// `(…)?`: the group, or nothing.
    Opt(&'static [Tok]),
}

use Tok::{Any, Opt, Set, U};

/// `\n`, which `.` does not match.
const NEWLINE: u16 = 0x0a;
/// GWToolbox's line separator in a ping (`\x2\x102\x2`).
pub const SEPARATOR: [u16; 3] = [0x2, 0x102, 0x2];
/// The infused marker GWToolbox's `IsInfused` looks for in the info string.
const INFUSED: u16 = 0xac9;
/// `PendingChatMessage::Send`'s buffer (`wchar_t buf[120]`).
pub const SEND_BUFFER: usize = 120;

/// The end of a match of `seq` at `at`, if any.
fn match_seq(seq: &[Tok], s: &[u16], at: usize) -> Option<usize> {
    let Some((first, rest)) = seq.split_first() else {
        return Some(at);
    };
    match *first {
        Opt(group) => {
            let mut with: Vec<Tok> = group.to_vec();
            with.extend_from_slice(rest);
            match_seq(&with, s, at).or_else(|| match_seq(rest, s, at))
        }
        tok => {
            let &c = s.get(at)?;
            let hit = match tok {
                U(u) => c == u,
                Any => c != NEWLINE,
                Set(set) => set.contains(&c),
                Opt(_) => false,
            };
            if hit {
                match_seq(rest, s, at.checked_add(1)?)
            } else {
                None
            }
        }
    }
}

/// `ctre::match`: the whole string.
fn whole(pattern: &[Tok], s: &[u16]) -> bool {
    match_seq(pattern, s, 0) == Some(s.len())
}

/// `ctre::search`: anywhere.
fn search(pattern: &[Tok], s: &[u16]) -> bool {
    (0..s.len()).any(|at| match_seq(pattern, s, at).is_some())
}

/// `ctre_regex_replace_with_formatter`: every leftmost non-overlapping match
/// replaced by `with(match)`.
fn replace_with(s: &[u16], pattern: &[Tok], with: impl Fn(&[u16]) -> Vec<u16>) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len());
    let mut at = 0;
    while at < s.len() {
        if let Some(end) = match_seq(pattern, s, at).filter(|&end| end > at) {
            out.extend(with(s.get(at..end).unwrap_or_default()));
            at = end;
        } else {
            out.extend(s.get(at).copied());
            at = at.saturating_add(1);
        }
    }
    out
}

/// `ctre_regex_replace<Pattern, Replacement>`.
fn replace(s: &[u16], pattern: &[Tok], by: &[u16]) -> Vec<u16> {
    replace_with(s, pattern, |_| by.to_vec())
}

/// `str_replace_all` of one literal run.
fn replace_literal(s: &[u16], from: &[u16], to: &[u16]) -> Vec<u16> {
    let pattern: Vec<Tok> = from.iter().map(|&u| U(u)).collect();
    replace(s, &pattern, to)
}

/// The units of an ASCII literal.
fn w(text: &str) -> impl Iterator<Item = u16> + '_ {
    text.encode_utf16()
}

/// `%d` of a captured number unit (`unit - 0x100`).
fn num(unit: u16) -> Vec<u16> {
    i32::from(unit)
        .saturating_sub(0x100)
        .to_string()
        .encode_utf16()
        .collect()
}

/// Unit `k` of a match (the patterns fix its length).
fn at(found: &[u16], k: usize) -> u16 {
    found.get(k).copied().unwrap_or(0)
}

/// `\x108\x107` + `text` + `\x1`: a literal run as GWToolbox writes one.
fn literal(text: &[u16]) -> Vec<u16> {
    let mut out = vec![0x108, 0x107];
    out.extend_from_slice(text);
    out.push(0x1);
    out
}

/// The five armour types `ShorthandItemDescription` names in full.
const ARMOUR: [u8; 5] = [
    item_type::HEADPIECE,
    item_type::BOOTS,
    item_type::CHESTPIECE,
    item_type::GLOVES,
    item_type::LEGGINGS,
];

/// `ShorthandItemDescription(item)`: `info` the coded description
/// (the item's), `name` the complete coded name (used for armour), `item_type` the
/// item-type id, `customized` whether the item is customised. Empty for an empty
/// description.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one rewrite per GWToolbox step, in order"
)]
#[allow(
    clippy::items_after_statements,
    reason = "each step's pattern sits beside the step that matches it, in GWToolbox's order"
)]
pub fn shorthand(info: &[u16], name: &[u16], item_type: u8, customized: bool) -> Vec<u16> {
    if info.is_empty() {
        return Vec::new();
    }
    if ARMOUR.contains(&item_type) {
        let mut out = name.to_vec();
        const STACKING_HEAD: &[Tok] = &[U(0x2), Any, U(0x10a), U(0xa84), U(0x10a)];
        const STACKING_TAIL: &[Tok] = &[
            U(0x1),
            U(0x101),
            U(0x101),
            U(0x1),
            U(0x2),
            U(0xa3e),
            U(0x10a),
            U(0xaa8),
            U(0x10a),
            U(0xab1),
            U(0x1),
            U(0x1),
        ];
        // `(.{1,2})`, greedy: two units, then one.
        for len in [2usize, 1] {
            let mut pattern = STACKING_HEAD.to_vec();
            pattern.extend(std::iter::repeat_n(Any, len));
            pattern.extend_from_slice(STACKING_TAIL);
            if whole(&pattern, info) {
                let capture = info.get(5..len.saturating_add(5)).unwrap_or_default();
                out.extend([0x2, 0xaa8, 0x10a, 0xa84, 0x10a]);
                out.extend_from_slice(capture);
                out.extend([0x1, 0x101, 0x101, 0x1]);
                break;
            }
        }
        const ARMOUR_PATTERN: &[Tok] = &[
            U(0xa3b),
            U(0x10a),
            U(0xa86),
            U(0x10a),
            U(0xa44),
            U(0x1),
            U(0x101),
            Any,
            U(0x1),
            U(0x2),
        ];
        if whole(ARMOUR_PATTERN, info) {
            out.extend([0x2, 0x102, 0x2, 0xa86, 0x10a, 0xa44, 0x1, 0x101]);
            out.push(at(info, 7));
        }
        if info.contains(&INFUSED) {
            out.extend([0x2, 0x102, 0x2, INFUSED]);
        }
        return out;
    }

    let mut s = info.to_vec();
    // "Requires 9 Divine Favor" > "q9 Divine Favor"
    s = replace_with(
        &s,
        &[
            Any,
            U(0x10a),
            U(0xaa8),
            U(0x10a),
            U(0xaa9),
            U(0x10a),
            Any,
            U(0x1),
            U(0x101),
            Any,
            U(0x1),
            U(0x1),
        ],
        |f| {
            let mut out = vec![0x108, 0x107];
            out.extend(w(", q"));
            out.extend(num(at(f, 9)));
            out.extend(w(" "));
            out.extend([0x1, 0x2, at(f, 6)]);
            out
        },
    );
    // "Requires 9 Scythe Mastery" > "q9 Scythe Mastery"
    s = replace_with(
        &s,
        &[
            Any,
            U(0x10a),
            U(0xaa8),
            U(0x10a),
            U(0xaa9),
            U(0x10a),
            U(0x8101),
            Any,
            U(0x1),
            U(0x101),
            Any,
            U(0x1),
            U(0x1),
        ],
        |f| {
            let mut out = vec![0x108, 0x107];
            out.extend(w(", q"));
            out.extend(num(at(f, 10)));
            out.extend(w(" "));
            out.extend([0x1, 0x2, 0x8101, at(f, 7)]);
            out
        },
    );
    // "vs. Earth damage" > "Earth"
    s = replace_with(&s, &[Set(&[0xaac, 0xaaf]), U(0x10a), Any, U(0x1)], |f| {
        vec![at(f, 2)]
    });
    // "Lengthens ??? duration on foes by 33%" > "??? duration +33%"
    s = replace_with(&s, &[U(0xaa4), U(0x10a), Any, U(0x1)], |f| {
        let mut out = vec![at(f, 2), 0x2];
        out.extend(literal(&w(" +33%").collect::<Vec<_>>()));
        out
    });
    // "Reduces ??? duration on you by 20%" > "??? duration -20%"
    s = replace_with(&s, &[U(0xaa7), U(0x10a), Any, U(0x1)], |f| {
        let mut out = vec![at(f, 2), 0x2];
        out.extend(literal(&w(" -20%").collect::<Vec<_>>()));
        out
    });
    // " (while Health is above n)" > "^n"
    s = replace_with(
        &s,
        &[
            U(0xaa8),
            U(0x10a),
            U(0xabc),
            U(0x10a),
            U(0xa52),
            U(0x1),
            U(0x101),
            Any,
            U(0x1),
        ],
        |f| {
            let mut text: Vec<u16> = w("^").collect();
            text.extend(num(at(f, 7)));
            literal(&text)
        },
    );
    // "Enchantments last 20% longer" > "Enchantments +20%"
    s = replace_with(&s, &[U(0xaa2), U(0x101), Any], |f| {
        let mut text: Vec<u16> = w("Enchantments +").collect();
        text.extend(num(at(f, 2)));
        text.extend(w("%"));
        literal(&text)
    });
    // "(Chance: 18%)" > "(18%)"
    s = replace_with(
        &s,
        &[U(0xa87), U(0x10a), U(0xa48), U(0x1), U(0x101), Any],
        |f| {
            let mut text = num(at(f, 5));
            text.extend(w("%"));
            literal(&text)
        },
    );
    // "Halves skill recharge of <attribute> spells" > "HSR <attribute>"
    s = replace_with(
        &s,
        &[U(0xa81), U(0x10a), U(0xa58), U(0x1), U(0x10b), Any, U(0x1)],
        |f| {
            let mut out = vec![0x108, 0x107];
            out.extend(w("HSR "));
            out.extend([0x1, 0x2, at(f, 5)]);
            out
        },
    );
    // `Inscription: "Blah Blah"` > "Blah Blah"
    s = replace_with(
        &s,
        &[U(0x8101), U(0x5dc5), U(0x10a), Any, Any, U(0x1)],
        |f| vec![at(f, 3), at(f, 4)],
    );
    // "Halves casting time of <attribute> spells" > "HCT <attribute>"
    s = replace_with(
        &s,
        &[U(0xa81), U(0x10a), U(0xa47), U(0x1), U(0x10b), Any, U(0x1)],
        |f| {
            let mut out = vec![0x108, 0x107];
            out.extend(w("HCT "));
            out.extend([0x1, 0x2, at(f, 5)]);
            out
        },
    );
    // "Piercing Dmg: 11-22" > "Piercing: 11-22"
    s = replace_with(
        &s,
        &[
            U(0xa89),
            U(0x10a),
            U(0xa4e),
            U(0x1),
            U(0x10b),
            Any,
            U(0x1),
            U(0x101),
            Any,
            U(0x102),
            Any,
        ],
        |f| {
            let mut out = vec![at(f, 5), 0x2];
            let mut text: Vec<u16> = w(": ").collect();
            text.extend(num(at(f, 8)));
            text.extend(w("-"));
            text.extend(num(at(f, 10)));
            out.extend(literal(&text));
            out
        },
    );
    // "Life draining -3, Health regeneration -1" > "Vampiric"
    const VAMPIRIC: &[Tok] = &[
        U(0x2),
        U(0x102),
        U(0x2),
        Any,
        U(0x10a),
        U(0xa86),
        U(0x10a),
        U(0xa54),
        U(0x1),
        U(0x101),
        Any,
        U(0x1),
        U(0x2),
        U(0x102),
        U(0x2),
        Any,
        U(0x10a),
        U(0xa7e),
        U(0x10a),
        U(0xa53),
        U(0x1),
        U(0x101),
        Any,
        U(0x1),
    ];
    if whole(VAMPIRIC, &s) {
        s = replace(&s, VAMPIRIC, &[]);
        s.extend(SEPARATOR);
        s.extend(literal(&w("Vampiric").collect::<Vec<_>>()));
    }
    // "Energy gain on hit 1, Energy regeneration -1" > "Zealous"
    const ZEALOUS: &[Tok] = &[
        U(0x2),
        U(0x102),
        U(0x2),
        Any,
        U(0x10a),
        U(0xa86),
        U(0x10a),
        U(0xa50),
        U(0x1),
        U(0x101),
        Any,
        U(0x1),
        U(0x2),
        U(0x102),
        U(0x2),
        Any,
        U(0x10a),
        U(0xa7e),
        U(0x10a),
        U(0xa51),
        U(0x1),
        U(0x101),
        Any,
        U(0x1),
    ];
    if whole(ZEALOUS, &s) {
        s = replace(&s, ZEALOUS, &[]);
        s.extend(SEPARATOR);
        s.extend(literal(&w("Zealous").collect::<Vec<_>>()));
    }
    // "Damage" > "Dmg"
    s = replace_literal(&s, &[0xa4c], &[0xa4e]);
    // Bow "Two-Handed" > ""
    s = replace_literal(&s, &[0x8102, 0x1227], &[0xa3e]);
    // "Halves casting time of spells" > "HCT"
    s = replace_literal(
        &s,
        &[0xa80, 0x10a, 0xa47, 0x1],
        &literal(&w("HCT").collect::<Vec<_>>()),
    );
    // "Halves skill recharge of spells" > "HSR"
    s = replace_literal(
        &s,
        &[0xa80, 0x10a, 0xa58, 0x1],
        &literal(&w("HSR").collect::<Vec<_>>()),
    );
    // (Stacking) and (Non-stacking) removed
    s = replace(
        &s,
        &[
            U(0x2),
            Any,
            U(0x10a),
            U(0xaa8),
            U(0x10a),
            Set(&[0xab1, 0xab2]),
            U(0x1),
            U(0x1),
        ],
        &[],
    );
    // "(while affected by a(n) …)" > "(…)"
    s = replace_with(&s, &[U(0x8101), U(0x4d9c), U(0x10a), Any, U(0x1)], |f| {
        vec![at(f, 3)]
    });
    // "(while xxx)" > "(xxx)"
    for (code, text) in [
        (0xab4, "Attacking"),
        (0xab5, "Casting"),
        (0xab6, "Condition"),
    ] {
        s = replace_literal(&s, &[code], &literal(&w(text).collect::<Vec<_>>()));
    }
    const ENCHANTED: &[u16] = &[0xab7, 0x4b6];
    const HEXED: &[u16] = &[0xab8, 0x4b4];
    const STANCE: &[u16] = &[0xab9, 0xaba];
    for (set, text) in [
        (ENCHANTED, "Enchanted"),
        (HEXED, "Hexed"),
        (STANCE, "Stance"),
    ] {
        s = replace(&s, &[Set(set)], &literal(&w(text).collect::<Vec<_>>()));
    }
    // "Attribute +3, Attribute +1" > "Attribute +3 +1"
    s = replace_with(
        &s,
        &[
            Any,
            U(0x10a),
            U(0xa84),
            U(0x10a),
            Any,
            U(0x1),
            U(0x101),
            Any,
            U(0x1),
            U(0x2),
            U(0x102),
            U(0x2),
            Any,
            U(0x10a),
            U(0xa84),
            U(0x10a),
            Any,
            U(0x1),
            U(0x101),
            Any,
            U(0x1),
        ],
        |f| {
            if at(f, 4) != at(f, 16) {
                return f.to_vec();
            }
            vec![
                at(f, 0),
                0x10a,
                0xa84,
                0x10a,
                at(f, 4),
                0x1,
                0x101,
                at(f, 7),
                0x2,
                0xa84,
                0x101,
                at(f, 19),
                0x1,
            ]
        },
    );
    // "Value: 122 gold" removed
    s = replace(
        &s,
        &[
            U(0x2),
            U(0x102),
            U(0x2),
            U(0xa3e),
            U(0x10a),
            U(0xa8a),
            U(0x10a),
            U(0xa59),
            U(0x1),
            U(0x10b),
            Any,
            U(0x101),
            Any,
            Opt(&[U(0x102), Any]),
            U(0x1),
            U(0x1),
        ],
        &[],
    );
    // Other greyed terms ("Two-Handed", "Unidentified") removed
    s = replace(
        &s,
        &[U(0x2), U(0x102), U(0x2), U(0xa3e), U(0x10a), Any, U(0x1)],
        &[],
    );
    // "Necromancer Munne sometimes gives these to me in trade" removed
    s = replace(
        &s,
        &[
            U(0x2),
            U(0x102),
            U(0x2),
            Any,
            U(0x10a),
            U(0x8102),
            Any,
            U(0x1),
        ],
        &[],
    );
    // "Inscription: None" removed
    s = replace(
        &s,
        &[
            U(0x2),
            U(0x102),
            U(0x2),
            Any,
            U(0x10a),
            U(0x8101),
            U(0x5a1f),
            U(0x1),
        ],
        &[],
    );
    // "Crafted in tribute to an enduring legend." removed
    s = replace(
        &s,
        &[
            U(0x2),
            U(0x102),
            U(0x2),
            Any,
            U(0x10a),
            U(0x8103),
            Any,
            U(0x1),
        ],
        &[],
    );
    // "20% Additional damage during festival events" > "Dmg +20% (Festival)"
    let mut festival = vec![0xa85, 0x10a, 0xa4e, 0x1, 0x101, 0x114, 0x2, 0xaa8, 0x10a];
    festival.extend(literal(&w("Festival").collect::<Vec<_>>()));
    festival.push(0x1);
    s = replace(
        &s,
        &[
            Any,
            U(0x10a),
            U(0x108),
            U(0x10a),
            U(0x8103),
            U(0xb71),
            U(0x101),
            U(0x100),
            U(0x1),
            U(0x1),
        ],
        &festival,
    );
    // A customised item's "Damage +20%" > "Customized"
    const DMG_PLUS_20: &[Tok] = &[
        U(0x2),
        U(0x102),
        U(0x2),
        Any,
        U(0x10a),
        U(0xa85),
        U(0x10a),
        Set(&[0xa4c, 0xa4e]),
        U(0x1),
        U(0x101),
        U(0x114),
        U(0x1),
    ];
    if customized && search(DMG_PLUS_20, &s) {
        s = replace(&s, DMG_PLUS_20, &[]);
        s.extend(SEPARATOR);
        s.extend(literal(&w("Customized").collect::<Vec<_>>()));
    }
    s
}

/// `PingItem`'s `NAME` part (`GameSettings.h`).
pub const PART_NAME: u8 = 1;
/// … its `DESC` part.
pub const PART_DESC: u8 = 2;
/// Both, as the weapon ping asks.
pub const PART_BOTH: u8 = PART_NAME | PART_DESC;

/// `PingItem(item, parts)`'s message: with [`PART_NAME`] the complete name
/// (else the base name), then with [`PART_DESC`] the separator (when a name
/// precedes it) and [`shorthand`]. `None` with nothing.
#[must_use]
pub fn ping_message(
    parts: u8,
    complete_name: Option<&[u16]>,
    base_name: Option<&[u16]>,
    info: Option<&[u16]>,
    item_type: u8,
    customized: bool,
) -> Option<Vec<u16>> {
    let mut out = Vec::new();
    if parts & PART_NAME != 0
        && let Some(name) = complete_name.or(base_name)
    {
        out.extend_from_slice(name);
    }
    if parts & PART_DESC != 0
        && let Some(info) = info
    {
        if !out.is_empty() {
            out.extend(SEPARATOR);
        }
        out.extend(shorthand(
            info,
            complete_name.unwrap_or_default(),
            item_type,
            customized,
        ));
    }
    (!out.is_empty()).then_some(out)
}

/// `<[^>]+>` removed (a `<` with no `>` after at least one other unit
/// stays), then `\n` → `|`.
fn sanitise(decoded: &str) -> String {
    let chars: Vec<char> = decoded.chars().collect();
    let mut plain = String::with_capacity(decoded.len());
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        if c == '<'
            && let Some(close) = chars
                .get(i.saturating_add(1)..)
                .and_then(|r| r.iter().position(|&x| x == '>'))
            && close > 0
        {
            i = i.saturating_add(close).saturating_add(2);
            continue;
        }
        plain.push(if c == '\n' { '|' } else { c });
        i = i.saturating_add(1);
    }
    plain
}

/// [`ping_message`] for `item` from Eden's coded name (the item's coded name
/// flags `0xff`, the complete name; flags 0, the base name) and cached
/// description, kept sealed for the string service.
#[must_use]
pub fn ping_wire(
    item: &crate::inventory::Item,
    parts: u8,
    tables: &dyn crate::inventory::naming::ItemTables,
) -> Option<crate::ui_strings::WireText> {
    use crate::inventory::naming::{self, flag};
    let complete = naming::coded_name(item, flag::ALL, 0);
    let base = naming::coded_name(item, flag::NONE, 0);
    let info = naming::coded_description(item, flag::ALL, 0, 0, tables);
    let units = ping_message(
        parts,
        complete
            .as_ref()
            .map(super::super::ui_strings::WireText::units),
        base.as_ref().map(super::super::ui_strings::WireText::units),
        info.as_ref().map(super::super::ui_strings::WireText::units),
        item.data.item_type,
        item.customized,
    )?;
    Some(crate::ui_strings::WireText::from_wire(units))
}

/// `SanitiseForSend` + `Send`: the decoded message's `<…>` tags dropped, its
/// lines (`\n` → `|`, split) joined by `", "` into chat sends of at most
/// [`SEND_BUFFER`] units: a line that would take the buffer past
/// `120 - 3` flushes it first; empty lines are dropped. Eden differs: an empty
/// buffer is never sent (GWToolbox's first flush can send an unset one).
#[must_use]
pub fn send_chunks(decoded: &str) -> Vec<Vec<u16>> {
    let plain = sanitise(decoded);
    let mut out = Vec::new();
    let mut buf: Vec<u16> = Vec::new();
    // `TextUtils::Split` drops empty parts.
    for line in plain.split('|').filter(|l| !l.is_empty()) {
        let units: Vec<u16> = line.encode_utf16().collect();
        if buf.len().saturating_add(units.len()).saturating_add(3) > SEND_BUFFER && !buf.is_empty()
        {
            out.push(std::mem::take(&mut buf));
        }
        if !buf.is_empty() {
            buf.extend(w(", "));
        }
        buf.extend(units);
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

#[cfg(test)]
mod tests;
