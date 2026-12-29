use super::*;
use crate::game::scale::{ScaleInputs, UiScale, UiScaleLevel};
use crate::game::test_support::unit_scale as big_scale;
use crate::game::widgets::tab::{TAB_CHECKED, TAB_UNCHECKED, Tab, tab_label_rect};
use crate::game::widgets::text_button::{BULLET, LINK_GOLD, TextButton, bullet_rect};
use crate::game::{DeviceRect, FrameId, Tree, UiImage};
use std::sync::Arc;

const TAB: Rect = Rect {
    x: 12.0,
    y: 26.0,
    w: 63.0,
    h: 24.0,
};

#[test]
fn tab_label_insets_follow_the_page_button_border() {
    // The page tab's client border: {16, 4, 16, 12} checked, {16, 2, 16, 14}
    // unchecked, y-up {l, b, r, t}: the unchecked label sits 2 units lower.
    assert_eq!(
        tab_label_rect(TAB, true),
        Rect {
            x: 28.0,
            y: 38.0,
            w: 31.0,
            h: 8.0
        }
    );
    assert_eq!(
        tab_label_rect(TAB, false),
        Rect {
            x: 28.0,
            y: 40.0,
            w: 31.0,
            h: 8.0
        }
    );
}

#[test]
fn both_tab_states_draw_their_art_over_the_same_frame_rect() {
    let mut res = crate::game::test_support::resources();
    for file_id in [TAB_CHECKED, TAB_UNCHECKED] {
        res.insert_image(UiImage {
            file_id,
            width: 32,
            height: 32,
            rgba: Arc::from(vec![255_u8; 32 * 32 * 4]),
        });
    }
    let scale = UiScale {
        inputs: ScaleInputs {
            level: UiScaleLevel::Large,
            text_adjust: 0,
            dpi_step: 0,
            language: 0,
        },
        chrome: 14.0 / 12.0,
        px_per_unit: 14.0 / 12.0,
        font_unit: 12.0 / 14.0,
        screen: [1097.0, 686.0],
        device: [1280, 800],
    };
    let mut bounds = |checked: bool| {
        let view = FrameView::new(FrameId(3), TAB, &scale);
        let mut out = DrawList::new(DeviceRect {
            x: 0.0,
            y: 0.0,
            w: 1280.0,
            h: 800.0,
        });
        Tab::new(RichText::plain("Roster"), TextSource::None, checked)
            .draw(&view, &mut out, &mut res);
        let art = &out.draws()[0].mesh;
        let ys: Vec<f32> = art.vertices.iter().map(|v| v.pos.y).collect();
        (
            ys.iter().copied().fold(f32::MAX, f32::min),
            ys.iter().copied().fold(f32::MIN, f32::max),
        )
    };
    assert_eq!(bounds(true), bounds(false));
    let (top, bottom) = bounds(false);
    // Device positions carry the D3D9 centre bias.
    let b = crate::game::scale::PIXEL_CENTRE_BIAS;
    assert!((top - (TAB.y * 14.0 / 12.0 + b)).abs() < 1e-4);
    assert!((bottom - ((TAB.y + TAB.h) * 14.0 / 12.0 + b)).abs() < 1e-4);
}

const RELEASE_IN: FrameEvent = FrameEvent::Release { inside: true };
const RELEASE_OUT: FrameEvent = FrameEvent::Release { inside: false };
const PRESS: FrameEvent = FrameEvent::Press([5.0, 5.0]);

fn run(events: &[FrameEvent], enabled: bool) -> (ButtonState, Vec<bool>) {
    let mut s = ButtonState::default();
    let clicks = events.iter().map(|&e| s.on(e, enabled)).collect();
    (s, clicks)
}

#[test]
fn press_drawn_down_only_while_inside() {
    let mut s = ButtonState::default();
    s.on(FrameEvent::Enter, true);
    assert!(!s.down() && s.hovered);
    s.on(PRESS, true);
    assert!(s.down());
    s.on(FrameEvent::Leave, true);
    assert!(!s.down() && !s.hovered);
    assert_eq!(s.press, Press::DownOutside);
    s.on(FrameEvent::Enter, true);
    assert!(s.down());
}

#[test]
fn a_click_fires_only_on_a_release_inside_after_a_press_while_enabled() {
    use FrameEvent::{Enter, Leave};
    type Row<'a> = (
        &'a str,
        &'a [FrameEvent],
        bool,
        Option<usize>,
        Option<ButtonState>,
    );
    let idle = ButtonState::default();
    let hovered = ButtonState {
        hovered: true,
        press: Press::Up,
    };
    // (name, events, enabled, the event that clicks, end state where checked)
    let rows: [Row<'_>; 5] = [
        (
            "release inside",
            &[Enter, PRESS, RELEASE_IN],
            true,
            Some(2),
            Some(hovered),
        ),
        (
            "off and released outside",
            &[Enter, PRESS, Leave, RELEASE_OUT],
            true,
            None,
            Some(idle),
        ),
        (
            "back on and released",
            &[PRESS, Leave, Enter, RELEASE_IN],
            true,
            Some(3),
            None,
        ),
        (
            "release without a press",
            &[Enter, RELEASE_IN],
            true,
            None,
            None,
        ),
        (
            "disabled",
            &[Enter, PRESS, RELEASE_IN],
            false,
            None,
            Some(idle),
        ),
    ];
    for (name, events, enabled, click, end) in rows {
        let (s, clicks) = run(events, enabled);
        let want: Vec<bool> = (0..events.len()).map(|i| Some(i) == click).collect();
        assert_eq!(clicks, want, "{name}");
        if let Some(end) = end {
            assert_eq!(s, end, "{name}");
        }
    }
}

#[test]
fn skin_art_follows_the_state_table() {
    use ButtonSkin::*;
    assert_eq!(Primary.art(true, false), 134_702);
    assert_eq!(Primary.art(true, true), 195_338);
    assert_eq!(Variant.art(true, true), 382_137);
    assert_eq!(Standard.art(true, false), 134_705);
    assert_eq!(Standard.art(true, true), 134_704);
    for skin in [Primary, Variant, Standard] {
        assert_eq!(skin.art(false, true), BODY_DISABLED);
    }
}

#[test]
fn a_style_word_selects_the_screen_skins() {
    // Play green, the rest blue.
    let cases = [
        (0xc4_0000, ButtonSkin::Primary, 134_702), // Play, create with no character
        (0x44_0000, ButtonSkin::Standard, 134_705), // create, play with no character, edit account
        (0x44_0002, ButtonSkin::Standard, 134_705), // delete, rename
        (0x44_2000, ButtonSkin::Standard, 134_705), // logout, cancel
        (0x44_4002, ButtonSkin::Primary, 134_702), // log in
        (0x4_8000, ButtonSkin::Variant, 382_135),
    ];
    for (word, skin, idle) in cases {
        assert_eq!(ButtonSkin::of_style(word), skin, "{word:#x}");
        assert_eq!(skin.art(true, false), idle, "{word:#x}");
        assert_eq!(skin.art(false, false), BODY_DISABLED, "{word:#x}");
    }
}

fn solid_image(file_id: u32, v: u8) -> UiImage {
    UiImage {
        file_id,
        width: 32,
        height: 32,
        rgba: Arc::from(vec![v; 32 * 32 * 4]),
    }
}

fn device() -> DeviceRect {
    DeviceRect {
        x: 0.0,
        y: 0.0,
        w: 1280.0,
        h: 800.0,
    }
}

#[test]
fn a_disabled_button_draws_the_shared_grey_body_and_a_grey_label() {
    let mut res = crate::game::test_support::resources();
    res.insert_image(solid_image(134_702, 1));
    res.insert_image(solid_image(BODY_DISABLED, 2));
    let scale = big_scale();
    let rect = Rect::new(10.0, 10.0, 120.0, 32.0);
    let body = |res: &mut Resources, enabled: bool| {
        let mut view = FrameView::new(FrameId(4), rect, &scale);
        view.enabled = enabled;
        let mut out = DrawList::new(device());
        let b = Button::new(
            RichText::plain("Create"),
            TextSource::None,
            ButtonSkin::of_style(0xc4_0000),
        );
        b.draw(&view, &mut out, res);
        out.draws()[0].mesh.texture_id
    };
    let tex = |res: &mut Resources, id| res.image(id).map(|(t, _)| t.0).unwrap();
    let disabled = tex(&mut res, BODY_DISABLED);
    let green = tex(&mut res, 134_702);
    assert_eq!(body(&mut res, true), egui::TextureId::User(green));
    assert_eq!(body(&mut res, false), egui::TextureId::User(disabled));
    let label = RichText::plain("Create");
    assert_eq!(
        label_request(&label, FrameId(4), rect, false).colour,
        Some(LABEL_DISABLED)
    );
}

#[test]
fn a_text_button_is_a_coloured_link_with_an_optional_bullet() {
    let mut b = TextButton::new(LabelText::client(0xae), TextSource::Authored(0xae))
        .with_colours(LINK_GOLD)
        .with_bullet();
    assert_eq!(b.colour(true), LINK_GOLD[0]);
    // The text button has no disabled colour.
    assert_eq!(b.colour(false), LINK_GOLD[0]);
    let scale = big_scale();
    let rect = Rect::new(100.0, 50.0, 120.0, 16.0);
    let view = FrameView::new(FrameId(9), rect, &scale);
    assert_eq!(b.event(&view, FrameEvent::Enter), None);
    assert_eq!(b.colour(true), LINK_GOLD[1], "mouse-over");
    assert_eq!(b.event(&view, PRESS), None);
    assert_eq!(
        b.event(&view, RELEASE_IN),
        Some(Notify::Activated(FrameId(9)))
    );
    assert_eq!(bullet_rect(rect), Rect::new(84.0, 46.0, 16.0, 16.0));
    // It draws the bullet, and asks for its string (pending: no text yet).
    let mut res = crate::game::test_support::resources();
    res.insert_image(solid_image(BULLET, 3));
    let mut out = DrawList::new(device());
    b.draw(&view, &mut out, &mut res);
    assert_eq!(out.draws().len(), 1, "the bullet alone while pending");
    assert_eq!(
        res.strings().drain_requests(),
        vec![eden_client::ui_strings::StringKey::Id(0xae)]
    );
}

#[test]
fn button_and_tab_labels_pass_the_mnemonic_flag() {
    let label = RichText::plain("_Play");
    for enabled in [true, false] {
        let req = label_request(&label, FrameId(1), TAB, enabled);
        assert_eq!(
            req.extra_effects,
            effect::SOFT_SHADOW | effect::MNEMONIC,
            "enabled {enabled}"
        );
    }
}

#[test]
fn label_inset_and_press_shift() {
    let r = Rect {
        x: 100.0,
        y: 50.0,
        w: 100.0,
        h: 24.0,
    };
    assert_eq!(
        label_rect(r, false),
        Rect {
            x: 110.0,
            y: 59.0,
            w: 80.0,
            h: 4.0
        }
    );
    // One unit right and one down, same size.
    assert_eq!(
        label_rect(r, true),
        Rect {
            x: 111.0,
            y: 60.0,
            w: 80.0,
            h: 4.0
        }
    );
}

/// Every glyph 5 wide plus spacing 1, for every face at `scale`.
fn glyph_res(scale: &UiScale) -> Resources {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces_at(&mut res, scale.text_step(), 12);
    res
}

fn add_button(tree: &mut Tree, rect: Rect, label: &'static str) -> FrameId {
    let root = tree.root();
    tree.add(
        root,
        crate::game::FrameSpec::new(
            rect,
            Box::new(Button::new(
                RichText::plain(label),
                TextSource::None,
                ButtonSkin::Standard,
            )),
        ),
    )
}

#[test]
fn a_word_wider_than_its_button_grows_the_button_away_from_its_neighbour() {
    let scale = big_scale();
    let mut res = glyph_res(&scale);
    let mut tree = Tree::new(scale);
    // A 16-letter word in a 60-wide button (label 40), Cancel on its right.
    let long = add_button(
        &mut tree,
        Rect::new(100.0, 100.0, 60.0, 32.0),
        "Wiederverwertenx",
    );
    let cancel = add_button(&mut tree, Rect::new(160.0, 100.0, 60.0, 32.0), "Ab");
    // Two words that each fit: they wrap, the button keeps its size.
    let words = add_button(
        &mut tree,
        Rect::new(100.0, 200.0, 60.0, 32.0),
        "abc def ghi",
    );
    grow_split_labels(&mut tree, &mut res);
    let r = tree.rect(long).expect("the button");
    assert!(r.w > 60.0, "it grew: {r:?}");
    assert!(
        (r.x + r.w - 160.0).abs() < 1e-3,
        "its right edge kept: {r:?}"
    );
    assert_eq!(tree.rect(cancel), Some(Rect::new(160.0, 100.0, 60.0, 32.0)));
    assert_eq!(tree.rect(words), Some(Rect::new(100.0, 200.0, 60.0, 32.0)));
    // Grown, its label no longer cuts the word: a second pass keeps it.
    grow_split_labels(&mut tree, &mut res);
    assert_eq!(tree.rect(long), Some(r));
}
