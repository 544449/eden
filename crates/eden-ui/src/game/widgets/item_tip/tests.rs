#![allow(clippy::float_cmp)] // integer-valued units, compared exactly

use std::sync::Arc;

use super::*;
use crate::game::ui_art::{FaceHeights, UiGlyph, UiGlyphFace};
use crate::game::{ScaleInputs, UiScaleLevel};

fn heights() -> FaceHeights {
    crate::game::test_support::heights()
}

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights(),
        [1280, 800],
    )
}

/// Every face: each printable glyph 5 texels wide, 12 tall.
fn resources() -> Resources {
    let mut res = Resources::synthetic(heights());
    let glyphs: Vec<_> = ('!'..='~')
        .map(|ch| {
            let g = UiGlyph {
                atlas: [0, 0, 5, 2],
                bearing_y: 3,
                advance: 5,
                kern_left: [0; 4],
                kern_width: [5; 4],
                kerned: false,
            };
            (ch, g)
        })
        .collect();
    for face in 0..8 {
        let f = UiGlyphFace {
            language: 0,
            size_step: 0,
            face,
            extra_scale: 1.0,
            cell_height: 12,
            letter_spacing: 1,
            space_gap: 3,
            atlas_size: [8, 2],
            coverage: Arc::from([255_u8; 16].as_slice()),
            glyphs: glyphs.iter().copied().collect(),
        };
        res.insert_face(0, 0, face, Arc::new(f));
    }
    res
}

fn tip(name: &'static str, desc: Option<&'static str>) -> ItemTip {
    ItemTip {
        name: RichText::plain(name).into(),
        description: desc.map(|d| RichText::plain(d).into()),
        salvage: Vec::new(),
        prices: Vec::new(),
        nicholas: None,
        account: Vec::new(),
    }
}

#[test]
fn the_image_style_places_or_suppresses_the_tip() {
    assert_eq!(placement(0), Some(TipPlacement::default()));
    assert_eq!(placement(0x8), None);
    assert_eq!(placement(0x400), None);
    let beside = placement(STYLE_TIP_BESIDE).expect("a tip");
    assert_eq!((beside.anchor, beside.pivot), (10, 5));
}

/// Two items: the off-hand item below the lead, half a default line
/// apart; the 5 under an empty description is placed but not sized.
#[test]
fn two_items_stack_half_a_line_apart() {
    let mut res = resources();
    let s = scale();
    let mut layer = ItemTipLayer::default();
    let one = layer
        .layout(&[tip("Sword", Some("Damage"))], &mut res, &s)
        .expect("laid out");
    let a = one.blocks[0].expect("the item");
    assert_eq!(one.blocks[1], None);
    assert_eq!(a.top, 0.0);
    assert!(a.name_h > 0.0 && a.desc_h > 0.0, "measured: {a:?}");
    assert_eq!(one.content[1], a.name_h + NAME_GAP + a.desc_h);

    let gap = text_height(u32::MAX, &s) * DUAL_GAP_LINES;
    assert!(gap > 0.0);
    let two = layer
        .layout(
            &[tip("Sword", None), tip("Shield", Some("Armor"))],
            &mut res,
            &s,
        )
        .expect("laid out");
    let [Some(lead), Some(off)] = two.blocks else {
        panic!("two items: {two:?}");
    };
    assert_eq!(lead.desc_h, 0.0);
    assert_eq!(off.top, lead.name_h + NAME_GAP + gap, "the 5 is trimmed");
    assert_eq!(
        two.content[1],
        lead.name_h + gap + off.name_h + NAME_GAP + off.desc_h,
        "the size query leaves it out"
    );
}

#[test]
fn no_items_and_a_third_item() {
    let mut res = resources();
    let s = scale();
    let mut layer = ItemTipLayer::default();
    assert_eq!(layer.layout(&[], &mut res, &s), None);
    let three = [tip("a", None), tip("b", None), tip("c", None)];
    let l = layer.layout(&three, &mut res, &s).expect("laid out");
    assert!(l.blocks.iter().all(Option::is_some), "two of three");
}

/// A hidden description lays out as an empty one (the name
/// only), and showing it again restores it.
#[test]
fn a_hidden_description_is_the_empty_child() {
    let mut res = resources();
    let s = scale();
    let mut layer = ItemTipLayer::default();
    let tips = [tip("Sword", Some("Damage"))];
    let shown = layer.layout(&tips, &mut res, &s).expect("laid out");
    layer.set_hide_description(true);
    let hidden = layer.layout(&tips, &mut res, &s).expect("laid out");
    let b = hidden.blocks[0].expect("the item");
    assert_eq!(b.desc_h, 0.0);
    assert_eq!(hidden.content[1], b.name_h);
    layer.set_hide_description(false);
    assert_eq!(layer.layout(&tips, &mut res, &s), Some(shown));
}

fn line(label: &'static str, names: &[&'static str]) -> SalvageLine {
    SalvageLine {
        label: RichText::plain(label).into(),
        names: names.iter().map(|n| RichText::plain(n).into()).collect(),
        values: Vec::new(),
    }
}

fn salvaged(desc: Option<&'static str>) -> ItemTip {
    ItemTip {
        salvage: vec![
            line("Common Materials: ", &["Wood", "Iron"]),
            line("Rare Materials: ", &["Ruby"]),
        ],
        ..tip("Sword", desc)
    }
}

/// Each run's text, break and colour.
fn runs(text: &Filled) -> Vec<(String, Break, Option<[u8; 4]>)> {
    text.text
        .runs
        .iter()
        .map(|r| {
            let s = match &r.content {
                crate::game::ui_art::RunContent::Text(c) => c.iter().collect(),
                crate::game::ui_art::RunContent::Slot(n) => format!("#{n}"),
            };
            (s, r.break_before, r.style.colour)
        })
        .collect()
}

/// `AppendSalvageInfo` 165–174: the description, a
/// `<brx>`, "Common Materials: " and the names joined by ", ", a new
/// line, "Rare Materials: " and its names, the section in
/// `ColorItemBasic`. Catches a lost break, separator or colour, or the section
/// before the description.
#[test]
fn the_salvage_section_follows_the_description() {
    let mut res = resources();
    let layer = ItemTipLayer::default();
    let text = layer
        .description(&salvaged(Some("Damage")), &mut res)
        .expect("a description");
    let white = Some(SALVAGE_COLOUR);
    assert_eq!(
        runs(&text),
        vec![
            ("Damage".to_owned(), Break::None, None),
            ("Common Materials: ".to_owned(), Break::LineAndHalf, white),
            ("Wood".to_owned(), Break::None, white),
            (", ".to_owned(), Break::None, white),
            ("Iron".to_owned(), Break::None, white),
            ("Rare Materials: ".to_owned(), Break::Line, white),
            ("Ruby".to_owned(), Break::None, white),
        ]
    );
    let alone = layer
        .description(&salvaged(None), &mut res)
        .expect("the section alone");
    assert_eq!(runs(&alone).len(), 6);
    let without = layer
        .description(&tip("Sword", Some("Damage")), &mut res)
        .expect("a description");
    assert_eq!(runs(&without).len(), 1);
}

/// `AppendPriceInfo` 258–282 after the salvage section: a new
/// paragraph, "Rune of Vitae" ": " and the money string, a new line,
/// "Trader Value: " and a high price in `ColorItemRare`, the section in
/// `price_color` (here red). **Fails if** the section is missing, out of
/// order, loses a break, or the high price is not highlighted.
#[test]
fn the_price_section_follows_the_salvage_section() {
    let mut res = resources();
    let mut layer = ItemTipLayer::default();
    let red = [0xff, 0, 0, 0xff];
    layer.set_price_colour(red);
    let tip = ItemTip {
        prices: vec![
            PriceLine {
                subject: "Rune of Vitae".to_owned(),
                currency: RichText::plain("750 Gold").into(),
                high: false,
            },
            PriceLine {
                subject: "Trader Value".to_owned(),
                currency: RichText::plain("2 Platinum").into(),
                high: true,
            },
        ],
        ..salvaged(Some("Damage"))
    };
    let text = layer.description(&tip, &mut res).expect("a description");
    let r = runs(&text);
    let tail: Vec<_> = r[r.len() - 6..].to_vec();
    assert_eq!(
        tail,
        vec![
            ("Rune of Vitae".to_owned(), Break::LineAndHalf, Some(red)),
            (": ".to_owned(), Break::None, Some(red)),
            ("750 Gold".to_owned(), Break::None, Some(red)),
            ("Trader Value".to_owned(), Break::Line, Some(red)),
            (": ".to_owned(), Break::None, Some(red)),
            (
                "2 Platinum".to_owned(),
                Break::None,
                Some(HIGH_PRICE_COLOUR)
            ),
        ]
    );
    assert_eq!(r[1].0, "Common Materials: ", "after the salvage section");
}

/// The account recap follows the prices — a new paragraph,
/// the total in the price colour, each character's line grey on its own
/// line — and hides with the description. Fails when the section is left out of
/// the description or the grey is ignored.
#[test]
fn the_account_recap_follows_the_prices() {
    let mut res = resources();
    let mut layer = ItemTipLayer::default();
    let red = [0xff, 0, 0, 0xff];
    layer.set_price_colour(red);
    let line = |text: &str, grey| AccountLine {
        text: text.to_owned(),
        grey,
    };
    let tip = ItemTip {
        prices: vec![PriceLine {
            subject: "Trader Value".to_owned(),
            currency: RichText::plain("75 Gold").into(),
            high: false,
        }],
        account: vec![
            line("Account quantity: 5 (Storage: 2)", false),
            line("  - Alpha: 3", true),
        ],
        ..tip("Sword", Some("Damage"))
    };
    let text = layer.description(&tip, &mut res).expect("a description");
    let r = runs(&text);
    assert_eq!(
        r[r.len() - 2..].to_vec(),
        vec![
            (
                "Account quantity: 5 (Storage: 2)".to_owned(),
                Break::LineAndHalf,
                Some(red)
            ),
            ("  - Alpha: 3".to_owned(), Break::Line, Some(ACCOUNT_GREY)),
        ]
    );
    assert_eq!(r[r.len() - 3].0, "75 Gold", "after the prices");
    layer.set_hide_description(true);
    assert!(layer.description(&tip, &mut res).is_none());
}

/// The section takes `salvage_color` (the names
/// and labels; a high price keeps its own), and a new colour rebuilds
/// the band. Catches the colour ignored or a stale band.
#[test]
fn the_salvage_section_takes_its_colour() {
    let mut res = resources();
    let mut layer = ItemTipLayer::default();
    let before = layer.generation;
    let red = [0xff, 0, 0, 0xff];
    layer.set_salvage_colour(red);
    assert_ne!(layer.generation, before);
    let text = layer
        .description(&salvaged(None), &mut res)
        .expect("the section");
    assert!(
        runs(&text).iter().all(|r| r.2 == Some(red)),
        "{:?}",
        runs(&text)
    );
}

/// The switch off drops the section; a hidden description hides it too; the
/// section waits for a pending name. Its height reaches the layout.
/// Catches each one ignored.
#[test]
fn the_salvage_section_switches_hides_and_waits() {
    let mut res = resources();
    let s = scale();
    let mut layer = ItemTipLayer::default();
    let tips = [salvaged(Some("Damage"))];
    let with = layer.layout(&tips, &mut res, &s).expect("laid out");
    layer.set_show_salvage(false);
    let off = layer.layout(&tips, &mut res, &s).expect("laid out");
    let (a, b) = (with.blocks[0].expect("item"), off.blocks[0].expect("item"));
    assert!(a.desc_h > b.desc_h, "{a:?} / {b:?}");
    let only = layer
        .description(&tips[0], &mut res)
        .expect("a description");
    assert_eq!(runs(&only).len(), 1);
    layer.set_show_salvage(true);
    assert_eq!(layer.layout(&tips, &mut res, &s), Some(with));
    layer.set_hide_description(true);
    assert!(layer.description(&tips[0], &mut res).is_none());
    layer.set_hide_description(false);

    let mut pending = salvaged(Some("Damage"));
    pending.salvage[1].names.push(LabelText::client(0x217));
    let waiting = layer
        .description(&pending, &mut res)
        .expect("a description");
    assert_eq!(runs(&waiting).len(), 1, "the section waits");
}

/// "Value: %slot0% gold" with its slot filled.
fn valued(slots: &[&str]) -> Filled {
    let run = |content| crate::game::ui_art::TextRun {
        content,
        style: crate::game::ui_art::RunStyle::default(),
        break_before: Break::None,
        indent: 0,
        bullet: false,
    };
    Filled {
        text: RichText {
            runs: vec![
                run(RunContent::Text("Value: ".chars().collect())),
                run(RunContent::Slot(0)),
                run(RunContent::Text(" gold".chars().collect())),
            ],
            anchors: Vec::new(),
        },
        slots: slots.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// A coded description's parameters (`strings::slot_values`, e.g. the value's
/// number) are drawn and measured, as every other label's. Fails when `request`
/// passes `&[]`.
#[test]
fn a_descriptions_parameters_fill_its_slots() {
    let mut res = resources();
    let s = scale();
    let layer = ItemTipLayer::default();
    let frame = FRAMES[0].1;
    let filled = layer.measure(&valued(&["12345"]), u32::MAX, frame, &mut res, &s);
    let blank = layer.measure(&valued(&[]), u32::MAX, frame, &mut res, &s);
    assert!(filled[0] > blank[0], "{filled:?} vs {blank:?}");
}

/// Appended texts keep their own parameters: the second text's slots
/// are renumbered after the first's. Fails without the renumbering.
#[test]
fn an_appended_texts_slots_follow_the_first() {
    let mut both = valued(&["7"]);
    append(&mut both, valued(&["8"]));
    let slots: Vec<u8> = both
        .text
        .runs
        .iter()
        .filter_map(|r| match r.content {
            RunContent::Slot(n) => Some(n),
            RunContent::Text(_) => None,
        })
        .collect();
    assert_eq!(slots, [0, 1]);
    assert_eq!(both.slots, ["7", "8"]);
}

/// `AppendSalvageInfo` 153–157: a name with a
/// trader value is followed by " (", the price (`ColorItemRare` above
/// the threshold, else the section's colour) and ")"; a name without
/// one by nothing; a value that lands moves the band generation. Catches the
/// value on the wrong name, the parentheses coloured, a high price uncoloured,
/// or a stale band.
#[test]
fn a_trader_value_follows_its_material() {
    let mut res = resources();
    let s = scale();
    let mut layer = ItemTipLayer::default();
    let mut tips = [salvaged(None)];
    let _ = layer.layout(&tips, &mut res, &s).expect("laid out");
    let before = layer.generation;
    tips[0].salvage[0].values = vec![
        None,
        Some(SalvageValue {
            text: "1.2k".to_owned(),
            high: true,
        }),
    ];
    tips[0].salvage[1].values = vec![Some(SalvageValue {
        text: "40g".to_owned(),
        high: false,
    })];
    let _ = layer.layout(&tips, &mut res, &s).expect("laid out");
    assert_ne!(layer.generation, before, "the band is rebuilt");
    let white = Some(SALVAGE_COLOUR);
    let text = layer.description(&tips[0], &mut res).expect("a section");
    assert_eq!(
        runs(&text),
        vec![
            ("Common Materials: ".to_owned(), Break::LineAndHalf, white),
            ("Wood".to_owned(), Break::None, white),
            (", ".to_owned(), Break::None, white),
            ("Iron".to_owned(), Break::None, white),
            (VALUE_OPEN.to_owned(), Break::None, white),
            ("1.2k".to_owned(), Break::None, Some(HIGH_PRICE_COLOUR)),
            (VALUE_CLOSE.to_owned(), Break::None, white),
            ("Rare Materials: ".to_owned(), Break::Line, white),
            ("Ruby".to_owned(), Break::None, white),
            (VALUE_OPEN.to_owned(), Break::None, white),
            ("40g".to_owned(), Break::None, white),
            (VALUE_CLOSE.to_owned(), Break::None, white),
        ]
    );
}

/// The weapon slot's tip must not flicker, the name alone first: every
/// item's name and description are asked for on the
/// first layout, and nothing is laid out until all have landed. Catches the
/// name drawn alone, or the description asked for only after the name.
#[test]
fn the_tip_waits_for_every_text() {
    use eden_client::ui_strings::{Landed, UiText};
    let mut res = resources();
    let s = scale();
    let mut layer = ItemTipLayer::default();
    let (lead, lead_desc, off) = (0x217, 0x218, 0x219);
    let tips = [
        ItemTip {
            name: LabelText::client(lead),
            description: Some(LabelText::client(lead_desc)),
            salvage: Vec::new(),
            prices: Vec::new(),
            nicholas: None,
            account: Vec::new(),
        },
        ItemTip {
            name: LabelText::client(off),
            description: None,
            salvage: Vec::new(),
            prices: Vec::new(),
            nicholas: None,
            account: Vec::new(),
        },
    ];
    assert_eq!(layer.layout(&tips, &mut res, &s), None);
    let mut asked = res.strings().drain_requests();
    asked.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(
        asked,
        [lead, lead_desc, off].map(StringKey::Id),
        "all asked at once"
    );
    let land = |res: &mut Resources, id, text: &'static str| {
        let epoch = res.strings().epoch();
        res.strings().land(Landed {
            key: StringKey::Id(id),
            epoch,
            result: Ok(Arc::new(UiText::from_rich(RichText::plain(text)))),
        });
    };
    land(&mut res, lead, "Sword");
    land(&mut res, off, "Shield");
    assert_eq!(
        layer.layout(&tips, &mut res, &s),
        None,
        "the names alone draw nothing"
    );
    land(&mut res, lead_desc, "Damage");
    let l = layer.layout(&tips, &mut res, &s).expect("laid out");
    assert!(l.blocks[0].is_some_and(|b| b.desc_h > 0.0), "{l:?}");
}

/// The section colours GWCA names (`ColorItemBasic`, `ColorItemUnique`,
/// `ColorItemRare`) are the client's `@Item*` colours, through the
/// eden-client values `client_ids` pins to the client's table. Catches a drift
/// between the two crates.
#[test]
fn the_section_colours_are_the_client_s() {
    use eden_client::options::EdenPref;
    use eden_client::qol::colour::{default_of, rgba};
    assert_eq!(SALVAGE_COLOUR, rgba(default_of(EdenPref::SalvageColour)));
    assert_eq!(PRICE_COLOUR, rgba(default_of(EdenPref::PriceColour)));
    assert_eq!(NICHOLAS_COLOUR, rgba(default_of(EdenPref::NicholasColour)));
    assert_eq!(
        HIGH_PRICE_COLOUR,
        eden_client::qol::drops::Rarity::Gold.colour()
    );
}
