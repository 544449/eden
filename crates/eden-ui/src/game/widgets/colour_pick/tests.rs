#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use super::*;
use crate::game::GameInput;

fn tree() -> Tree {
    tree_at([1280.0, 800.0])
}

/// A tree over a screen of `screen` units.
fn tree_at(screen: [f32; 2]) -> Tree {
    let mut scale = crate::game::test_support::unit_scale();
    scale.screen = screen;
    Tree::new(scale)
}

/// A press (and its release) at `at`; the notifies through [`route`].
fn click(t: &mut Tree, at: [f32; 2]) -> Vec<Notify> {
    let mut out = t.input(GameInput::PointerMoved(at));
    for pressed in [true, false] {
        out.extend(t.input(GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        }));
    }
    out.into_iter().filter_map(|n| route(t, n)).collect()
}

/// `ColorEdit4` → `ColorPicker4`: a click on the swatch opens the picker
/// under it; the square's top-right corner is the hue at full saturation
/// and value, its bottom black; the hue bar's top is red, a third down
/// green; the alpha bar's bottom is transparent; each pick reaches the
/// button and is passed on as its notify. Catches saturation and value swapped,
/// the bars upside down, or a pick that never reaches the button.
#[test]
fn the_picker_sets_the_buttons_colour() {
    let mut t = tree();
    let root = t.root();
    let b = t.add(
        root,
        FrameSpec::new(
            Rect::new(100.0, 100.0, 200.0, 30.0),
            Box::new(ColourButton::new(colour::rgb(0, 0, 255))),
        ),
    );
    assert!(
        click(&mut t, [110.0, 115.0]).is_empty(),
        "opening is consumed"
    );
    let open = t.popup_of(b).expect("the picker");
    let r = t.abs_rect(open).unwrap();
    assert!(r.y >= 130.0, "under the button");
    let [square, hue, alpha, _] = parts(r, t.scale());
    let value = |t: &mut Tree| t.control_mut::<ColourButton>(b).unwrap().value();
    // Blue's hue, the top-right corner: unchanged, no notify passed on.
    let corner = [square.right() - 0.01, square.y + 0.01];
    assert_eq!(click(&mut t, corner), []);
    assert_eq!(value(&mut t), colour::rgb(0, 0, 255));
    let bottom = [square.x + square.w / 2.0, square.bottom() - 0.01];
    assert_eq!(click(&mut t, bottom), [Notify::Activated(b)]);
    assert_eq!(value(&mut t), colour::rgb(0, 0, 0), "value 0 is black");
    let _ = click(&mut t, corner);
    let _ = click(&mut t, [hue.x + 1.0, hue.y + 0.01]);
    assert_eq!(value(&mut t), colour::rgb(255, 0, 0), "red at the top");
    let _ = click(&mut t, [hue.x + 1.0, hue.y + hue.h / 3.0]);
    assert_eq!(value(&mut t), colour::rgb(0, 255, 0), "green a third down");
    let _ = click(&mut t, [alpha.x + 1.0, alpha.bottom() - 0.01]);
    assert_eq!(
        value(&mut t),
        colour::argb(0, 0, 255, 0),
        "clear at the bottom"
    );
}

/// `ColorEdit4`'s hex input: Enter on a valid `#RRGGBBAA` sets the colour
/// (picker and button); an invalid text changes nothing. Catches the hex
/// ignored or the alpha dropped.
#[test]
fn the_hex_line_sets_the_colour() {
    let mut t = tree();
    let root = t.root();
    let b = t.add(
        root,
        FrameSpec::new(
            Rect::new(100.0, 100.0, 200.0, 30.0),
            Box::new(ColourButton::new(0)),
        ),
    );
    let _ = click(&mut t, [110.0, 115.0]);
    let open = t.popup_of(b).expect("the picker");
    let edit = t
        .control_mut::<ColourPopup>(open)
        .and_then(|p| p.edit)
        .expect("the hex line");
    let put = |t: &mut Tree, s: &str| {
        let _ = t
            .control_mut::<EditBox>(edit)
            .unwrap()
            .set_text(&s.encode_utf16().collect::<Vec<_>>());
        route(t, Notify::Activated(edit))
    };
    assert_eq!(put(&mut t, "#00FF0080"), Some(Notify::Activated(b)));
    assert_eq!(
        t.control_mut::<ColourButton>(b).unwrap().value(),
        0x8000_ff00
    );
    assert_eq!(
        t.control_mut::<ColourPopup>(open).unwrap().value(),
        0x8000_ff00
    );
    assert_eq!(put(&mut t, "#00FF"), None);
    assert_eq!(
        t.control_mut::<ColourButton>(b).unwrap().value(),
        0x8000_ff00
    );
}

/// Both hex spellings round-trip a colour, and reject a
/// short or non-hex text. Catches the word's bytes read as `#RRGGBBAA` or the
/// alpha dropped.
#[test]
fn colour_field_hex_round_trips() {
    for v in [0x8000_ff00_u32, 0xffff_8000, 0] {
        for f in [HexFormat::Css, HexFormat::Word] {
            assert_eq!(f.parse(&f.write(v)), Some(v), "{f:?} {v:08x}");
        }
    }
    assert_eq!(HexFormat::Word.write(0xffff_8000), "0xFFFF8000");
    assert_eq!(HexFormat::Css.write(0xffff_8000), "#FF8000FF");
    assert_eq!(HexFormat::Word.parse("0xFF80"), None);
    assert_eq!(HexFormat::Word.parse("0xGGFF8000"), None);
}

/// A field is [swatch][hex edit]: the edit sits right of
/// the row-high swatch; typing a valid colour in it sets the swatch and
/// reports the field; a swatch click opens the picker, and a pick sets the
/// swatch and rewrites the edit in the field's format; `set_field` rewrites
/// it on a new colour only. Catches the edit over the swatch, a typed colour
/// not reaching the swatch, or a pick leaving the edit stale.
#[test]
fn colour_field_swatch_and_hex_follow_each_other() {
    let mut t = tree();
    let root = t.root();
    let field = add_field(
        &mut t,
        root,
        Rect::new(100.0, 100.0, 200.0, 30.0),
        0xffff_0000,
        HexFormat::Word,
    );
    let (edit, _) = t
        .control_mut::<ColourButton>(field)
        .and_then(|b| b.hex())
        .expect("a hex edit");
    let er = t.abs_rect(edit).expect("the edit's rect");
    let form = crate::game::form::Form::at(t.scale());
    assert!(er.x >= 100.0 + form.row_h, "right of the swatch: {er:?}");
    assert!(
        (er.right() - 300.0).abs() < 1e-3,
        "to the field's end: {er:?}"
    );
    let text = |t: &mut Tree| edit_text(t, edit);
    assert_eq!(text(&mut t), "0xFFFF0000");
    set_edit_text(&mut t, edit, "0x8000FF00");
    assert_eq!(
        route(&mut t, Notify::EditChanged(edit)),
        Some(Notify::Activated(field))
    );
    let value = |t: &mut Tree| t.control_mut::<ColourButton>(field).unwrap().value();
    assert_eq!(value(&mut t), 0x8000_ff00);
    // A partial text keeps the colour, and still reports the field.
    set_edit_text(&mut t, edit, "0x80");
    assert_eq!(
        route(&mut t, Notify::EditChanged(edit)),
        Some(Notify::Activated(field))
    );
    assert_eq!(value(&mut t), 0x8000_ff00);
    // The swatch: a click opens the picker; its square's bottom is black.
    assert_eq!(click(&mut t, [105.0, 110.0]), []);
    let open = t.popup_of(field).expect("the picker");
    let r = t.abs_rect(open).unwrap();
    let [square, ..] = parts(r, t.scale());
    let bottom = [square.x + square.w / 2.0, square.bottom() - 0.01];
    assert_eq!(click(&mut t, bottom), [Notify::Activated(field)]);
    assert_eq!(value(&mut t) & 0x00ff_ffff, 0);
    assert_eq!(text(&mut t), HexFormat::Word.write(value(&mut t)));
    // `set_field` rewrites the edit on a new colour, and keeps a half-typed
    // text while the colour stays.
    set_field(&mut t, field, 0xff12_3456);
    assert_eq!(text(&mut t), "0xFF123456");
    set_edit_text(&mut t, edit, "0xFF1");
    set_field(&mut t, field, 0xff12_3456);
    assert_eq!(text(&mut t), "0xFF1");
}

/// `owned_by` claims a field's swatch, hex edit, open
/// picker and the picker's hex line for the window the field sits in, and
/// nothing for another window or a plain frame. Catches a second window's
/// `route` toggling the first's picker shut.
#[test]
fn owned_by_claims_a_fields_frames_for_its_window_only() {
    use crate::game::widgets::label::Label;
    let mut t = tree();
    let root = t.root();
    let plain = || {
        Box::new(Label::new(
            crate::game::text::LabelText::Authored(eden_client::ui_art::RichText::from_text("")),
            crate::game::TextSource::Runtime,
            u32::MAX,
            0,
            crate::game::text::LayoutFlags(0),
        ))
    };
    let mine = t.add(
        root,
        FrameSpec::new(Rect::new(0.0, 0.0, 600.0, 400.0), plain()),
    );
    let other = t.add(
        root,
        FrameSpec::new(Rect::new(600.0, 0.0, 600.0, 400.0), plain()),
    );
    let rect = Rect::new(10.0, 10.0, 200.0, 30.0);
    let field = add_field(&mut t, mine, rect, 0xff00_00ff, HexFormat::Word);
    let (edit, _) = t
        .control_mut::<ColourButton>(field)
        .and_then(|b| b.hex())
        .expect("a hex edit");
    assert_eq!(route(&mut t, Notify::Activated(field)), None, "opened");
    let popup = t.popup_of(field).expect("the picker");
    let line = t
        .control_mut::<ColourPopup>(popup)
        .and_then(|p| p.edit)
        .expect("its hex line");
    for n in [
        Notify::Activated(field),
        Notify::EditChanged(edit),
        Notify::Activated(popup),
        Notify::Activated(line),
    ] {
        assert!(owned_by(&mut t, n, mine), "{n:?}");
        assert!(!owned_by(&mut t, n, other), "{n:?}");
    }
    assert!(
        !owned_by(&mut t, Notify::Activated(mine), mine),
        "a plain frame"
    );
    assert!(
        !owned_by(&mut t, Notify::CheckedOn(field), mine),
        "not a colour notify"
    );
}

/// A field the picker fits neither under nor over
/// opens it beside the field (right, else left) at full size, or shrunk to
/// the side with the most room (here over it, as at s4 on 1280 x 800),
/// inside the screen (also for a field scrolled past the screen), its parts
/// and hex line inside it; it never covers the field. Catches the picker moved up over its own
/// field (the colour-field fallback), parts drawn at the full size in a shrunk popup, or the hex
/// line left at the unmoved rect.
#[test]
fn a_picker_with_no_room_under_or_over_opens_beside_its_field() {
    let full = popup_size(tree().scale());
    for (screen, field_rect, side) in [
        (
            [1280.0, 480.0],
            Rect::new(100.0, 200.0, 200.0, 30.0),
            "right",
        ),
        (
            [1280.0, 480.0],
            Rect::new(1080.0, 200.0, 190.0, 30.0),
            "left",
        ),
        ([600.0, 374.0], Rect::new(180.0, 200.0, 250.0, 30.0), "over"),
        (
            [1280.0, 480.0],
            Rect::new(100.0, 600.0, 200.0, 30.0),
            "past",
        ),
    ] {
        let mut t = tree_at(screen);
        let root = t.root();
        let field = add_field(&mut t, root, field_rect, 0xff00_00ff, HexFormat::Word);
        assert_eq!(route(&mut t, Notify::Activated(field)), None, "opened");
        let popup = t.popup_of(field).expect("the picker");
        let r = t.abs_rect(popup).unwrap();
        let fr = t.abs_rect(field).unwrap();
        let apart = r.x >= fr.right() - 1e-3
            || r.right() <= fr.x + 1e-3
            || r.y >= fr.bottom() - 1e-3
            || r.bottom() <= fr.y + 1e-3;
        assert!(apart, "{side}: covers the field: {r:?} {fr:?}");
        match side {
            "right" => assert!((r.x - fr.right()).abs() < 1e-3, "{r:?}"),
            "left" => assert!((r.right() - fr.x).abs() < 1e-3, "{r:?}"),
            "past" => {}
            _ => {
                assert!((r.bottom() - fr.y).abs() < 1e-3, "over: {r:?}");
                assert!(r.w < full[0], "shrunk: {r:?}");
            }
        }
        assert!(
            r.y >= 0.0 && r.bottom() <= screen[1] + 1e-3,
            "{side}: on screen: {r:?}"
        );
        assert!(
            r.x >= 0.0 && r.right() <= screen[0] + 1e-3,
            "{side}: on screen: {r:?}"
        );
        let line = t
            .control_mut::<ColourPopup>(popup)
            .and_then(|p| p.edit)
            .expect("its hex line");
        let lr = t.abs_rect(line).unwrap();
        for part in parts(r, t.scale()).into_iter().chain([lr]) {
            assert!(
                part.x >= r.x
                    && part.right() <= r.right() + 1e-3
                    && part.y >= r.y
                    && part.bottom() <= r.bottom() + 1e-3,
                "{side}: a part in the picker: {part:?} {r:?}"
            );
        }
    }
}

///A colour
/// field's idle swatch draws its frame on the rows its hex edit's frame
/// draws on (the edit art's clear row inside each end), so the swatch is
/// centred on the row against the edit, for rows up to a form row. Fails with
/// the row-high square swatch, 3 units past the edit's bottom.
#[test]
fn colour_field_swatch_spans_the_edit_rows() {
    use crate::game::screens::char_create::body::SWATCH_IDLE_SCALE;
    use crate::game::toolbox::EDIT_CLEAR;
    for row_h in [26.0, 29.0, 32.0] {
        let mut t = tree();
        let root = t.root();
        let row = Rect::new(100.0, 100.0, 300.0, row_h);
        let field = add_field(&mut t, root, row, 0xffff_0000, HexFormat::Word);
        let (edit, _) = t
            .control_mut::<ColourButton>(field)
            .and_then(|b| b.hex())
            .expect("a hex edit");
        let er = t.abs_rect(edit).expect("the edit's rect");
        let cell = field_swatch_cell(t.abs_rect(field).expect("the field"));
        let side = cell.w * SWATCH_IDLE_SCALE * SWATCH_DRAWN;
        let top = cell.y + (cell.h - side) * 0.5;
        let (edit_top, edit_bottom) = (er.y + EDIT_CLEAR[0], er.bottom() - EDIT_CLEAR[1]);
        assert!(
            (top - edit_top).abs() < 0.6 && (top + side - edit_bottom).abs() < 0.6,
            "{row_h}: swatch {top}..{} vs edit {edit_top}..{edit_bottom}",
            top + side
        );
        assert!(cell.right() <= er.x, "{row_h}: left of the edit");
    }
}
