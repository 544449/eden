//! Paragraphs and line breaking.

use super::{Break, Item, RunContent, RunInfo, SlotValue, TextRun, effect, width};

pub(super) fn trim_end(mut line: Vec<Item>) -> Vec<Item> {
    while line.last().is_some_and(|i| i.is_space()) {
        line.pop();
    }
    line
}

/// UTF-16 units a line may not start with, ascending (binary-searched).
pub(super) const NO_BREAK_BEFORE: [u16; 71] = [
    // ASCII and Latin-1
    0x21, 0x22, 0x25, 0x27, 0x29, 0x2c, 0x2e, 0x3a, 0x3b, 0x3f, 0x5d, 0x7d, 0xb0, 0xb7,
    // general punctuation
    0x2013, 0x2014, 0x2019, 0x201d, 0x2022, 0x2025, 0x2026, 0x2027, 0x2032, 0x2033,
    // CJK punctuation
    0x3001, 0x3002, 0x3009, 0x300b, 0x300d, 0x300f, 0x3011, 0x3015, 0x301e,
    // small hiragana
    0x3041, 0x3043, 0x3045, 0x3047, 0x3049, 0x3063, 0x3083, 0x3085, 0x3087, 0x308e,
    // small katakana, middle dot, long vowel mark
    0x30a1, 0x30a3, 0x30a5, 0x30a7, 0x30a9, 0x30c3, 0x30e3, 0x30e5, 0x30e7, 0x30ee, 0x30fb, 0x30fc,
    // full-width and half-width forms
    0xff01, 0xff05, 0xff09, 0xff0c, 0xff0e, 0xff1a, 0xff1b, 0xff1f, 0xff3d, 0xff5d, 0xff61, 0xff64,
    0xff70, 0xff9e, 0xff9f, 0xffe0,
];

/// UTF-16 units a line may not end with, ascending (binary-searched).
pub(super) const NO_BREAK_AFTER: [u16; 23] = [
    0x28, 0x5b, 0x5c, 0x7b, 0xa5, 0x2018, 0x2019, 0x201c, 0x2035, // ASCII .. punctuation
    0x3008, 0x300a, 0x300c, 0x300e, 0x3010, 0x3014, 0x301d, // CJK brackets
    0xff04, 0xff08, 0xff3b, 0xff5b, 0xffe1, 0xffe5, 0xffe6, // full-width forms
];

/// A unit the line-break test breaks around without a space: CJK symbols and
/// ideographs `3000–9FAF`, Hangul `AC00–D7A3`, compatibility ideographs
/// `F900–FAFF`, full-width forms `FF00–FFDC`.
pub(super) fn breaks_freely(c: char) -> bool {
    matches!(u32::from(c), 0x3000..=0x9faf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xff00..=0xffdc)
}

/// Whether a line may break before `c`, which follows `prev`. Between two units
/// that are neither below `0x21` nor [`breaks_freely`], never; otherwise unless
/// `c` is in [`NO_BREAK_BEFORE`] or `prev` in [`NO_BREAK_AFTER`].
pub(super) fn can_break_before(c: char, prev: char) -> bool {
    if u32::from(c) > 0x20 && !breaks_freely(c) && !breaks_freely(prev) {
        return false;
    }
    let listed = |table: &[u16], ch: char| {
        u16::try_from(u32::from(ch)).is_ok_and(|u| table.binary_search(&u).is_ok())
    };
    !listed(&NO_BREAK_BEFORE, c) && !listed(&NO_BREAK_AFTER, prev)
}

/// Greedy wrap of one paragraph at [`can_break_before`]'s break points, in
/// glyph pixels; the units below `0x21` a break leaves at a line's edge are
/// dropped. A word wider than `max` is split between characters, at least one
/// per line (the text-size calculation stops before the first glyph that passes the
/// limit); `split` is then set.
pub(super) fn wrap(
    items: &[Item],
    runs: &[RunInfo],
    max: Option<u32>,
    split: &mut bool,
) -> Vec<Vec<Item>> {
    let fits = |line: &[Item]| max.is_none_or(|m| width(line, runs) <= m);
    let mut lines = Vec::new();
    let mut cur: Vec<Item> = Vec::new();
    let mut rest = items;
    while !rest.is_empty() {
        let spaces = rest.iter().take_while(|i| i.is_space()).count();
        let word_len = rest
            .windows(2)
            .skip(spaces)
            .position(|w| matches!(w, [a, b] if can_break_before(b.ch, a.ch)))
            .map_or(rest.len().saturating_sub(spaces), |n| n.saturating_add(1));
        let (token, tail) = rest.split_at(spaces.saturating_add(word_len).min(rest.len()));
        rest = tail;
        let mut cand = cur.clone();
        cand.extend_from_slice(token);
        if fits(&cand) {
            cur = cand;
            continue;
        }
        if !cur.is_empty() {
            lines.push(trim_end(std::mem::take(&mut cur)));
        }
        let word = token.get(spaces..).unwrap_or_default();
        if fits(word) {
            cur = word.to_vec();
            continue;
        }
        for &item in word {
            cur.push(item);
            if cur.len() > 1 && !fits(&cur) {
                cur.pop();
                *split = true;
                lines.push(std::mem::take(&mut cur));
                cur.push(item);
            }
        }
    }
    lines.push(cur);
    lines
}

/// A forced-break paragraph: its items, the break before it, its indent, and
/// whether it opens with an `<li>` bullet.
pub(super) struct Paragraph {
    pub(super) items: Vec<Item>,
    pub(super) brk: Break,
    pub(super) indent: u8,
    pub(super) bullet: bool,
}

/// A run's characters: authored text, or its slot's value taken literally.
pub(super) fn run_chars(run: &TextRun, slots: &[SlotValue<'_>]) -> Vec<char> {
    match &run.content {
        RunContent::Text(chars) => chars.clone(),
        RunContent::Slot(n) => slots
            .get(usize::from(*n))
            .map_or_else(Vec::new, |v| v.literal().chars().collect()),
    }
}

impl Paragraph {
    /// An empty one.
    fn new(brk: Break, indent: u8) -> Self {
        Self {
            items: Vec::new(),
            brk,
            indent,
            bullet: false,
        }
    }
}

/// Splits the runs at `break_before` and at `'\n'`. A break before any content
/// is ignored. A `bullet` run marks the paragraph it opens.
///
/// In a run whose resolved effects carry [`effect::MNEMONIC`], the first `'_'`
/// is dropped and the next character underlined, so `"__"` is one plain
/// `'_'` (the client: the second `'_'`
/// clears the arm before it is drawn). The marker never spans runs, and a
/// slot is literal.
pub(super) fn paragraphs(
    runs: &[TextRun],
    infos: &[RunInfo],
    slots: &[SlotValue<'_>],
) -> Vec<Paragraph> {
    let mut out = vec![Paragraph::new(
        Break::None,
        runs.first().map_or(0, |r| r.indent),
    )];
    let mut seen = false;
    for (i, run) in runs.iter().enumerate() {
        if run.break_before != Break::None && seen {
            out.push(Paragraph::new(run.break_before, run.indent));
        }
        if run.bullet
            && let Some(p) = out.last_mut()
            && p.items.is_empty()
        {
            p.bullet = true;
        }
        let mnemonic = matches!(run.content, RunContent::Text(_))
            && infos
                .get(i)
                .is_some_and(|r| r.resolved.effects & effect::MNEMONIC != 0);
        let mut armed = false;
        for (at, ch) in run_chars(run, slots).into_iter().enumerate() {
            seen = true;
            if mnemonic && ch == '_' {
                if !armed {
                    armed = true;
                    continue;
                }
                // `"__"`: the second `'_'` is drawn and underlines nothing.
                armed = false;
            }
            let underline = std::mem::take(&mut armed);
            if ch == '\n' {
                // `None`: a newline steps the wrapped pitch, not a tag's.
                out.push(Paragraph::new(Break::None, run.indent));
            } else if let Some(p) = out.last_mut() {
                p.items.push(Item {
                    run: i,
                    at,
                    ch,
                    underline,
                });
            }
        }
    }
    out
}
