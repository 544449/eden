#![allow(clippy::assert_is_empty, reason = "test fixtures")]

use eden_text::{CONCAT_CODED, TERM_FINAL, encode_u32};

use super::{Colours, RECAP_GREY, Sections, lines};
use crate::qol::account_recap::RecapLine;
use crate::qol::lines::literal_body;
use crate::qol::salvage_info::SalvageInfo;
use crate::qol::trader_quotes::currency_units;

const COMMON: [u32; 2] = [0x9df, 0xa01];
const RARE: u32 = 0x1234;
const COLOURS: Colours = Colours {
    salvage: 0xFF00_0001,
    price: 0xFF00_0002,
    nicholas: 0xFF00_0003,
};

fn lit(s: &str) -> Vec<u16> {
    literal_body(s).expect("a literal")
}

fn account(text: &str, grey: bool) -> RecapLine {
    RecapLine {
        text: text.to_owned(),
        grey,
    }
}

/// `pieces` joined as one coded text.
fn coded(pieces: Vec<Vec<u16>>) -> Vec<u16> {
    let mut want = Vec::new();
    for piece in pieces {
        if !want.is_empty() {
            want.push(CONCAT_CODED);
        }
        want.extend(piece);
    }
    want.push(TERM_FINAL);
    want
}

/// Every section, in GWToolbox's order (salvage, prices, Nicholas,
/// account), a line each in its section's colour: a material name is its
/// own string id between literal runs, joined by `", "`; a price line is its
/// subject, `": "` and the client's money string; the recap's character
/// lines are grey; a price above the threshold is the client's rare gold.
/// Fails when the names are written as one literal, the prices come after
/// Nicholas, a recap line loses its grey or the threshold is not read.
#[test]
fn the_sections_are_title_lines_in_their_colours() {
    let info = SalvageInfo {
        common: COMMON.to_vec(),
        rare: vec![RARE],
    };
    let recap = [
        account("Account quantity: 2 (Storage: 1)", false),
        account("  - A: 1", true),
    ];
    let prices = [("Rune of Vitae", 1500), ("Trader Value", 40)];
    let sections = Sections {
        salvage: Some((&info, ["Common Materials: ", "Rare Materials: "])),
        prices: &prices,
        high_price: 1000,
        nicholas: Some("Nick"),
        account: &recap,
    };
    let price = |subject: &str, gold| coded(vec![lit(subject), currency_units(gold)]);
    // Above `high_price_threshold`: the money string inside the client's
    // `<c=@ItemRare>%str1%</c>` (string `0x940`).
    let mut rare = encode_u32(0x940);
    rare.push(eden_text::PARAM_SEGMENT_FIRST);
    rare.extend(currency_units(1500));
    rare.push(eden_text::TERM_INTERMEDIATE);
    let high = coded(vec![lit("Rune of Vitae: "), rare]);
    let want = [
        (
            coded(vec![
                lit("Common Materials: "),
                encode_u32(COMMON[0]),
                lit(", "),
                encode_u32(COMMON[1]),
            ]),
            COLOURS.salvage,
        ),
        (
            coded(vec![lit("Rare Materials: "), encode_u32(RARE)]),
            COLOURS.salvage,
        ),
        (high, COLOURS.price),
        (price("Trader Value: ", 40), COLOURS.price),
        (coded(vec![lit("Nick")]), COLOURS.nicholas),
        (
            coded(vec![lit("Account quantity: 2 (Storage: 1)")]),
            COLOURS.price,
        ),
        (coded(vec![lit("  - A: 1")]), RECAP_GREY),
    ];
    let got: Vec<(Vec<u16>, u32)> = lines(&sections, COLOURS)
        .into_iter()
        .map(|(t, c)| (t.units().to_vec(), c))
        .collect();
    assert_eq!(got, want);
    assert!(got.iter().all(|(u, _)| crate::chat::line::valid(u)));
}

/// Nothing to show: no line. A salvage list without rare materials has no
/// rare line. Fails when an empty rare label is written.
#[test]
fn an_empty_section_adds_nothing() {
    assert!(lines(&Sections::default(), COLOURS).is_empty());
    let info = SalvageInfo {
        common: vec![COMMON[0]],
        rare: Vec::new(),
    };
    let salvage = Sections {
        salvage: Some((&info, ["C: ", "R: "])),
        ..Sections::default()
    };
    let got = lines(&salvage, COLOURS);
    assert_eq!(got.len(), 1);
    assert_eq!(
        got[0].0.units(),
        &coded(vec![lit("C: "), encode_u32(COMMON[0])])[..]
    );
}
