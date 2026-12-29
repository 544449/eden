//! The tip's stats and its width rule.

#![allow(clippy::float_cmp, reason = "integer-valued units, compared exactly")]

use std::sync::Arc;

use eden_client::skillbar::SkillRow;
use eden_client::ui_art::{RichText, RunContent};
use eden_client::ui_strings::StringKey;

use super::*;
use crate::game::scale::{ScaleInputs, UiScaleLevel};
use crate::game::text::LabelText;

fn chars(r: &RichText) -> String {
    r.runs
        .iter()
        .filter_map(|run| match &run.content {
            RunContent::Text(c) => Some(c.iter().collect::<String>()),
            RunContent::Slot(_) => None,
        })
        .collect()
}

#[test]
fn mixed_numbers_render_in_quarters() {
    assert_eq!(chars(&mixed_number(0.75)), "\u{BE}");
    assert_eq!(chars(&mixed_number(1.5)), "1\u{BD}");
    assert_eq!(chars(&mixed_number(2.0)), "2");
    assert_eq!(
        chars(&mixed_number(0.1)),
        "\u{BC}",
        "under half a second shows a quarter"
    );
    assert_eq!(chars(&mixed_number(0.0)), "");
}

#[test]
fn stats_follow_the_rows_conditions() {
    let row = SkillRow {
        adrenaline: 130,
        sacrifice: 10,
        overcast: 5,
        flags: 0,
        recharge: 20,
        activation: 0.25,
        duration: 0x2_0000,
        ..SkillRow::default()
    };
    let s = stats_for(&row, 15);
    let kinds: Vec<StatType> = s.iter().map(|x| x.kind).collect();
    assert_eq!(
        kinds,
        [
            StatType::Adrenaline,
            StatType::Energy,
            StatType::Sacrifice,
            StatType::Recharge,
            StatType::Activation,
            StatType::Upkeep
        ],
        "overcast needs flags & 1"
    );
    assert_eq!(chars(&s[0].value), "6", "ceil(130 / 25) strikes");
    assert_eq!(chars(&s[2].value), "10%");
    let none = SkillRow {
        recharge: 0x7FFF_FFFF,
        ..SkillRow::default()
    };
    assert!(stats_for(&none, 0).is_empty());
}

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::heights(),
        [1280, 800],
    )
}

/// Every glyph 5 wide, spacing 1, cell 12, every face.
fn res() -> Resources {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces_at(&mut res, scale().text_step(), 12);
    res
}

fn land(res: &mut Resources, id: u32, text: &'static str) {
    let text = RichText::plain(text);
    crate::game::test_support::land(res.strings(), StringKey::Id(id), text);
}

#[test]
fn nothing_lays_out_until_the_name_lands() {
    let (mut res, s) = (res(), scale());
    let tip = SkillTip {
        name: LabelText::client(77),
        body: None,
        stats: Vec::new(),
    };
    let mut layer = SkillTipLayer::default();
    assert!(layer.layout(&tip, &mut res, &s).is_none());
    land(&mut res, 77, "Gale");
    assert!(layer.layout(&tip, &mut res, &s).is_some());
}

#[test]
fn the_header_decides_the_width_and_a_short_one_widens_to_the_body() {
    let (mut res, s) = (res(), scale());
    let long_body = "word word word word word word word word word word word word word word word \
        word word word word word word word word word word word word word word word";
    let tip = |stats| SkillTip {
        name: LabelText::from(RichText::plain("Name")),
        body: Some(LabelText::from(RichText::plain(long_body))),
        stats,
    };
    let mut layer = SkillTipLayer::default();
    let bare = layer
        .layout(&tip(Vec::new()), &mut res, &s)
        .expect("authored");
    assert!(
        bare.content[0] <= BODY_MIN_W && bare.content[0] > BODY_MIN_W - 20.0,
        "{bare:?}"
    );
    let many: Vec<Stat> = StatType::PLACEMENT
        .iter()
        .map(|&kind| Stat {
            kind,
            value: number(10),
        })
        .collect();
    let wide = layer.layout(&tip(many), &mut res, &s).expect("authored");
    // name + 7 × 35 + 2 > 200: the header alone sets the width.
    assert_eq!(
        wide.content[0],
        bare.name[0] + 7.0 * STAT_MIN_W + HEADER_PAD
    );
    assert!(
        wide.content[1] < bare.content[1],
        "wider tip, fewer body lines: {bare:?} {wide:?}"
    );
}

/// GWToolbox's hidden description empties the body (child `0xb`'s
/// text `\x101`): the tip is the header and the gap only, at the name's
/// width; showing it again restores the body.
#[test]
fn a_hidden_description_leaves_the_header_only() {
    let (mut res, s) = (res(), scale());
    let tip = SkillTip {
        name: LabelText::from(RichText::plain("Name")),
        body: Some(LabelText::from(RichText::plain("word word word word"))),
        stats: Vec::new(),
    };
    let mut layer = SkillTipLayer::default();
    let shown = layer.layout(&tip, &mut res, &s).expect("authored");
    layer.set_hide_body(true);
    let hidden = layer.layout(&tip, &mut res, &s).expect("authored");
    assert_eq!(hidden.content[1], hidden.header + BODY_GAP, "{hidden:?}");
    assert_eq!(hidden.content[0], hidden.name[0] + HEADER_PAD, "{hidden:?}");
    assert!(shown.content[1] > hidden.content[1], "{shown:?} {hidden:?}");
    layer.set_hide_body(false);
    assert_eq!(layer.layout(&tip, &mut res, &s), Some(shown));
}

/// The skill tip, painted by its slot, goes above a frame drawn after the
/// slot. Fails when `paint` draws straight into the list.
#[test]
fn the_skill_tip_draws_above_a_later_frame() {
    let (mut res, s) = (res(), scale());
    res.insert_image(crate::game::ui_art::UiImage {
        file_id: tooltip::SKIN,
        width: 32,
        height: 32,
        rgba: Arc::from([255_u8; 32 * 32 * 4].as_slice()),
    });
    let tip = SkillTip {
        name: LabelText::client(77),
        body: None,
        stats: Vec::new(),
    };
    let mut layer = SkillTipLayer::default();
    // Asked for, then landed, as a slot's first hover.
    assert!(layer.layout(&tip, &mut res, &s).is_none());
    land(&mut res, 77, "Gale");
    let screen = s.to_device(Rect::new(0.0, 0.0, s.screen[0], s.screen[1]));
    let owner = Rect::new(600.0, 700.0, 40.0, 40.0);
    let mut out = DrawList::new(screen);
    // The owner's window clips its draws (all but the bottom row).
    out.with_clip(
        s.to_device(Rect::new(0.0, 0.0, s.screen[0], s.screen[1] - 10.0)),
        |out| {
            layer.paint(&tip, owner, &TipPlacement::default(), out, &mut res, &s);
        },
    );
    let later_ink: [u8; 4] = [1, 2, 3, 4];
    out.push_quad(
        screen,
        [0.0; 4],
        crate::game::TextureRef(7),
        later_ink,
        Blend::Alpha,
    );
    let draws = out.into_draws();
    let later_at = draws
        .iter()
        .position(|d| {
            d.mesh
                .vertices
                .iter()
                .any(|v| v.color.to_array() == later_ink)
        })
        .expect("the later frame");
    assert_eq!(later_at, 0, "a tip draw went under the later frame");
    assert!(draws.len() > 1, "the tip is drawn");
    assert!(
        draws[1..].iter().all(|d| d.clip == screen),
        "the tip keeps the screen's clip"
    );
}
