//! The layout file's round trip and its malformed lines.

use std::fmt::Write as _;

use super::{MAX_ENTRIES, MAX_LINE, WidgetLayout};
use crate::options::PLACE_MAX_PX;

/// A saved layout reads back as written; a later line for a name wins.
/// Catches the fields read out of order or a name's last line lost.
#[test]
fn a_layout_round_trips() {
    let mut l = WidgetLayout::default();
    assert!(l.put("QolHealth", [10, 20, 150, 54]));
    assert!(!l.put("QolHealth", [10, 20, 150, 54]), "unchanged");
    assert!(l.put("EdenClock", [60, 60, 250, 90]));
    let back = WidgetLayout::parse(&l.to_text());
    assert_eq!(back, l);
    assert_eq!(
        WidgetLayout::parse("A 1 2 3 4\nA 5 6 7 8\n").get("A"),
        Some([5, 6, 7, 8])
    );
}

/// Malformed lines are skipped, never fatal: a bad name, too few or bad
/// numbers, a value past the bound, an over-long line; past the entry cap
/// nothing more is read.
#[test]
fn malformed_lines_are_skipped() {
    let past = PLACE_MAX_PX + 1;
    let long = format!("L {}", "1 ".repeat(MAX_LINE));
    let text = format!(
        "bad-name 1 2 3 4\nShort 1 2 3\nNan 1 x 3 4\nBig 1 2 3 {past}\n{long}\nOk 1 2 3 4\n"
    );
    let l = WidgetLayout::parse(&text);
    assert_eq!(l.get("Ok"), Some([1, 2, 3, 4]));
    for name in ["bad-name", "Short", "Nan", "Big", "L"] {
        assert_eq!(l.get(name), None, "{name}");
    }
    let many = (0..MAX_ENTRIES + 5).fold(String::new(), |mut out, i| {
        let _ = writeln!(out, "W{i} 1 2 3 4");
        out
    });
    assert_eq!(
        WidgetLayout::parse(&many).to_text().lines().count(),
        MAX_ENTRIES
    );
    let mut l = WidgetLayout::default();
    assert!(!l.put("Big", [0, 0, past, 1]));
    assert!(!l.put("no space", [0, 0, 1, 1]));
}
