#![allow(clippy::float_cmp)] // integer-valued units, compared exactly

use std::sync::Arc;

use super::*;
use crate::game::tree::{input::GameInput, spec::FrameSpec};
use crate::game::ui_art::{FaceHeights, UiGlyph, UiGlyphFace, UiImage};
use crate::game::{ScaleInputs, UiScaleLevel};

const OWNER: Rect = Rect::new(100.0, 200.0, 40.0, 20.0);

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

/// Face 0: every printable glyph 5 texels wide, 12 tall; a 32 × 32 skin.
fn resources() -> Resources {
    let mut res = Resources::synthetic(heights());
    let glyphs = ('!'..='~')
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
    let face = UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 12,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [8, 2],
        coverage: Arc::from([255_u8; 16].as_slice()),
        glyphs,
    };
    res.insert_face(0, 0, 0, Arc::new(face));
    res.insert_image(UiImage {
        file_id: SKIN,
        width: 32,
        height: 32,
        rgba: Arc::from([255_u8; 32 * 32 * 4].as_slice()),
    });
    res
}

const LONG: &str = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll \
    mmmm nnnn oooo pppp qqqq rrrr ssss tttt uuuu vvvv wwww xxxx yyyy zzzz \
    aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll mmmm nnnn";

#[derive(Debug)]
struct Plain;

impl Control for Plain {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// A tree with a panel at `OWNER` holding one child in its top-left.
fn tree() -> (Tree, FrameId, FrameId) {
    let mut t = Tree::new(scale());
    let panel = t.add(t.root(), FrameSpec::new(OWNER, Box::new(Plain)));
    let child = t.add(
        panel,
        FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), Box::new(Plain)),
    );
    (t, panel, child)
}

/// Moves the pointer to a frame-unit point.
fn move_to(t: &mut Tree, p: [Unit; 2]) {
    let k = t.scale().px_per_unit;
    let _ = t.input(GameInput::PointerMoved([p[0] * k, p[1] * k]));
}

/// A tip running off the right and the top flips to the owner's left
/// and below; one too big for either side is pushed in; one that fits
/// is left where `place` put it.
#[test]
fn a_tip_off_screen_flips_then_is_pushed_in() {
    let p = TipPlacement::default();
    // One pixel to a unit.
    let screen = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights(),
        [1000, 800],
    );
    let fits = place_on_screen(OWNER, [80.0, 30.0], &p, &screen);
    assert_eq!(fits, place(OWNER, [80.0, 30.0], &p));
    // Owner at the top-right corner: above-right does not fit.
    let corner = Rect::new(950.0, 0.0, 40.0, 40.0);
    let r = place_on_screen(corner, [80.0, 30.0], &p, &screen);
    assert_eq!((r.x, r.y), (870.0, 40.0), "left of the owner, below it");
    let huge = place_on_screen(corner, [1200.0, 30.0], &p, &screen);
    assert_eq!(huge.x, 0.0, "wider than the screen: its left edge stays");
}

/// **A tip's border is as sharp wherever its owner is**: all four edges lie on
/// whole device pixels, inside the screen, with the text as far from the
/// border as ever, for owners at odd places and window sizes at every
/// interface size.
///
/// Fails when `on_pixels` is left out or does not round the size.
#[test]
fn a_tips_edges_lie_on_whole_pixels() {
    let mut res = resources();
    let face = res.face(0, 0, 0).expect("inserted");
    for step in -1..=4 {
        res.insert_face(0, step, 0, Arc::clone(&face));
    }
    let (skin, _) = res.image(SKIN).expect("inserted");
    let bias = crate::game::scale::PIXEL_CENTRE_BIAS;
    let whole = |v: f32| (v - bias - (v - bias).round()).abs() < 2e-3;
    let mut insets = BTreeMap::new();
    let mut checked = 0;
    for level in UiScaleLevel::ALL {
        for device in [[1280, 800], [1279, 799], [1023, 767]] {
            let s = UiScale::new(ScaleInputs::desktop(level), &heights(), device);
            let [w, h] = s.screen;
            let screen = s.to_device(Rect::new(0.0, 0.0, w, h));
            for (x, y) in [(0.0, 0.0), (0.31, 0.47), (0.62, 0.9), (1.0, 1.0)] {
                let owner = Rect::new(x * (w - 33.3), y * (h - 17.7), 33.3, 17.7);
                for p in [
                    TipPlacement::default(),
                    TipPlacement::beside(owner, w),
                    TipPlacement {
                        anchor: side::TOP,
                        pivot: side::BOTTOM,
                        offset: [0.3, 2.6],
                    },
                ] {
                    let mut out = DrawList::new(screen);
                    let text = RichText::plain("hello there");
                    draw_text_tip(&mut out, &mut res, &s, owner, &p, &text, &[], FrameId(9), 0);
                    let draws = out.into_draws();
                    let edges = |mesh: &egui::epaint::Mesh| {
                        let mut e = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                        for v in &mesh.vertices {
                            e = [
                                e[0].min(v.pos.x),
                                e[1].min(v.pos.y),
                                e[2].max(v.pos.x),
                                e[3].max(v.pos.y),
                            ];
                        }
                        e
                    };
                    let (border, words): (Vec<_>, Vec<_>) = draws
                        .iter()
                        .partition(|d| d.mesh.texture_id == skin.texture_id());
                    let what = format!("{level:?} {device:?} {owner:?} {p:?}");
                    let b = edges(&border[0].mesh);
                    assert!(b.into_iter().all(whole), "{what}: {b:?}");
                    let far = [screen.x + screen.w, screen.y + screen.h];
                    assert!(
                        b[0] >= screen.x && b[1] >= screen.y,
                        "{what}: {b:?} off the screen"
                    );
                    assert!(
                        b[2] <= far[0] + 0.01 && b[3] <= far[1] + 0.01,
                        "{what}: {b:?} off the screen"
                    );
                    let inset = edges(&words[0].mesh)[0] - b[0] - BORDER[0] * s.px_per_unit;
                    let first = *insets.entry(format!("{level:?}")).or_insert(inset);
                    assert!((inset - first).abs() <= 1.0, "{what}: {inset}, {first}");
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 6 * 3 * 4 * 3);
}

/// **So do those of the other boxes in the skin**, their fill as well; one
/// that hangs over the screen's edge stays there.
///
/// Fails when `draw_box` takes the box as it comes, and at the screen's edge
/// when it uses a tip's `on_pixels`.
#[test]
fn the_other_boxes_edges_lie_on_whole_pixels() {
    let mut res = resources();
    let bias = crate::game::scale::PIXEL_CENTRE_BIAS;
    let whole = |v: f32| (v - bias - (v - bias).round()).abs() < 2e-3;
    for level in UiScaleLevel::ALL {
        let s = UiScale::new(ScaleInputs::desktop(level), &heights(), [1279, 799]);
        for (x, y) in [(10.0, 20.0), (33.31, 47.77), (-20.4, -7.7)] {
            let rect = Rect::new(x, y, 81.3, 40.6);
            let mut out = DrawList::new(s.to_device(Rect::new(0.0, 0.0, 900.0, 700.0)));
            let at = draw_box(&mut out, &mut res, rect, &s, [0xff; 4], Some([1, 2, 3, 4]));
            let half = 0.5 / s.px_per_unit + 1e-3;
            assert!(
                (at.x - x).abs() <= half && (at.y - y).abs() <= half,
                "{at:?}"
            );
            assert!(at.w > rect.w - 0.02 && at.h > rect.h - 0.02, "{at:?}");
            let draws = out.into_draws();
            assert_eq!(draws.len(), 2, "the fill and the skin");
            for axis in [|v: egui::Pos2| v.x, |v: egui::Pos2| v.y] {
                let along = draws[1].mesh.vertices.iter().map(|v| axis(v.pos));
                let (least, most) = along.fold((f32::MAX, f32::MIN), |(least, most), v| {
                    (least.min(v), most.max(v))
                });
                assert!(
                    whole(least) && whole(most),
                    "{level:?} {rect:?}: {least} {most}"
                );
            }
        }
    }
}

#[test]
fn placement_centres_an_axis_with_no_bit_and_offsets_y_up() {
    let p = TipPlacement {
        anchor: side::BOTTOM,
        pivot: side::TOP,
        offset: [3.0, 4.0],
    };
    let r = place(OWNER, [80.0, 30.0], &p);
    // x: owner centre 120, tip centred -> 80; y: tip top on the owner's
    // bottom (220), then 4 up.
    assert_eq!(r, Rect::new(80.0 + 3.0, 216.0, 80.0, 30.0));
}

#[test]
fn beside_flips_to_the_left_right_of_the_screen_centre() {
    let size = [80.0, 30.0];
    let left_owner = OWNER;
    let r = place(left_owner, size, &TipPlacement::beside(left_owner, 1280.0));
    assert_eq!(
        r,
        Rect::new(140.0, 200.0, 80.0, 30.0),
        "right of the owner, tops level"
    );
    let right_owner = Rect::new(1000.0, 200.0, 40.0, 20.0);
    let r = place(
        right_owner,
        size,
        &TipPlacement::beside(right_owner, 1280.0),
    );
    assert_eq!(
        r,
        Rect::new(920.0, 200.0, 80.0, 30.0),
        "left of the owner, tops level"
    );
}

#[test]
fn nothing_clamps_a_tip_to_the_screen() {
    let corner = Rect::new(1260.0, 0.0, 20.0, 20.0);
    let r = place(corner, [80.0, 30.0], &TipPlacement::default());
    assert_eq!(r, Rect::new(1280.0, -30.0, 80.0, 30.0));
}

/// 400, 200 or 600 wide by style; with both bits 0x1000 is tested first.
#[test]
fn long_text_wraps_inside_the_style_width() {
    let mut res = resources();
    let s = scale();
    for (st, max) in [
        (0, 400.0),
        (style::NARROW, 200.0),
        (style::WIDE, 600.0),
        (style::NARROW | style::WIDE, 200.0),
    ] {
        assert_eq!(max_width(st), max, "style {st:#x}");
        let mut tips = TipLayer::default();
        tips.register(FrameId(3), Tip::text(RichText::plain(LONG)).with_style(st));
        let r = tips
            .tip_rect(FrameId(3), OWNER, &mut res, &s)
            .expect("registered");
        let text_w = r.w - BORDER[0] - BORDER[2];
        assert!(text_w <= max, "style {st:#x}: {text_w} > {max}");
        assert!(
            text_w > max - 40.0,
            "style {st:#x}: lines fill the width ({text_w})"
        );
        assert!(
            r.h - BORDER[1] - BORDER[3] > 12.0,
            "style {st:#x}: more than one line"
        );
    }
}

#[test]
fn hover_shows_the_tip_at_once_and_leaving_hides_it() {
    let (mut t, panel, _) = tree();
    let mut tips = TipLayer::default();
    tips.register(panel, Tip::text(RichText::plain("x")));
    move_to(&mut t, [5.0, 5.0]);
    tips.update(&t);
    assert_eq!(tips.shown(), None, "not over the owner");
    move_to(&mut t, [130.0, 215.0]);
    tips.update(&t);
    assert_eq!(
        tips.shown(),
        Some(panel),
        "shown on the first move, no delay"
    );
    move_to(&mut t, [5.0, 5.0]);
    tips.update(&t);
    assert_eq!(tips.shown(), None, "leaving drops the tip at once");
}

#[test]
fn a_child_without_a_tip_shows_none_not_its_ancestors() {
    // The tip owner is the frame under the pointer, its
    // own tip only, no ancestor walk.
    let (mut t, panel, child) = tree();
    let mut tips = TipLayer::default();
    tips.register(panel, Tip::text(RichText::plain("x")));
    move_to(&mut t, [OWNER.x + 5.0, OWNER.y + 5.0]);
    assert_eq!(t.hovered(), Some(child));
    tips.update(&t);
    assert_eq!(tips.shown(), None, "the panel's tip is not inherited");
    tips.register(child, Tip::text(RichText::plain("y")));
    tips.update(&t);
    assert_eq!(tips.shown(), Some(child), "the child's own tip");
    assert!(tips.unregister(child));
    tips.update(&t);
    assert_eq!(tips.shown(), None);
}

#[test]
fn paint_draws_the_skin_over_the_placed_rect_only_while_shown() {
    let (mut t, panel, _) = tree();
    let mut res = resources();
    let mut tips = TipLayer::default();
    tips.register(panel, Tip::text(RichText::plain("hello")));
    let s = *t.scale();
    let screen = s.to_device(Rect::new(0.0, 0.0, s.screen[0], s.screen[1]));

    let mut out = DrawList::new(screen);
    tips.update(&t);
    tips.paint(&t, &mut out, &mut res);
    assert!(out.draws().is_empty(), "nothing hovered, nothing drawn");

    move_to(&mut t, [130.0, 215.0]);
    tips.update(&t);
    let mut out = DrawList::new(screen);
    tips.paint(&t, &mut out, &mut res);
    let want = s.to_device(
        tips.tip_rect(panel, OWNER, &mut res, &s)
            .expect("registered"),
    );
    let skin = out.draws().first().expect("the skin is drawn first");
    let xs = skin.mesh.vertices.iter().map(|v| v.pos.x);
    let ys = skin.mesh.vertices.iter().map(|v| v.pos.y);
    let lo = [
        xs.clone().fold(f32::MAX, f32::min),
        ys.clone().fold(f32::MAX, f32::min),
    ];
    let hi = [xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max)];
    assert_eq!(lo, [want.x, want.y]);
    assert_eq!(hi, [want.x + want.w, want.y + want.h]);
    assert!(out.draws().len() > 1, "the text follows the skin");

    t.set_visible(panel, false);
    let mut out = DrawList::new(screen);
    tips.paint(&t, &mut out, &mut res);
    assert!(out.draws().is_empty(), "a hidden owner shows no tip");
}

#[test]
fn the_tip_uploads_in_the_frame_that_first_draws_it() {
    let (mut t, panel, _) = tree();
    let mut res = resources();
    let mut tips = TipLayer::default();
    tips.register(panel, Tip::text(RichText::plain("hello")));
    let _ = t.frame(&mut res); // the tree's own uploads
    move_to(&mut t, [130.0, 215.0]);
    tips.update(&t);
    let f = t.frame_with(&mut res, |t, out, res| tips.paint(t, out, res));
    assert!(!f.draws.is_empty(), "the tip is drawn");
    assert!(
        f.uploads.len() >= 2,
        "the skin and the text band upload with it, not a frame late"
    );
}

#[test]
fn a_placement_set_before_registering_is_kept() {
    let mut tips = TipLayer::default();
    let p = TipPlacement::beside(OWNER, 1280.0);
    tips.set_position(FrameId(5), p);
    tips.register(FrameId(5), Tip::text(RichText::plain("x")));
    assert_eq!(tips.placement(FrameId(5)), p);
    assert_eq!(tips.placement(FrameId(6)), TipPlacement::default());
}

/// An owner-drawn tip goes above a frame drawn after its owner, at the
/// list's whole clip, not the owner's. Fails when `on_top` runs `f` straight
/// into the list.
#[test]
fn an_owner_drawn_tip_is_drawn_after_every_later_frame() {
    let s = scale();
    let mut res = resources();
    let screen = s.to_device(Rect::new(0.0, 0.0, s.screen[0], s.screen[1]));
    let mut out = DrawList::new(screen);
    let owner_clip = s.to_device(OWNER);
    out.with_clip(owner_clip, |out| {
        draw_label_tip_in(
            out,
            &mut res,
            &s,
            OWNER,
            &TipPlacement::default(),
            Rect::new(0.0, 0.0, s.screen[0], s.screen[1]),
            &[text::LabelText::Authored(RichText::plain("hello"))],
        );
    });
    // A window drawn later, over the whole screen.
    let later_ink: [u8; 4] = [1, 2, 3, 4];
    out.push_quad(
        screen,
        [0.0; 4],
        crate::game::TextureRef(7),
        later_ink,
        Blend::Alpha,
    );
    let (skin, _) = res.image(SKIN).expect("inserted");
    let draws = out.into_draws();
    let later = draws
        .iter()
        .position(|d| {
            d.mesh
                .vertices
                .iter()
                .any(|v| v.color.to_array() == later_ink)
        })
        .expect("the later window");
    let tip = draws
        .iter()
        .position(|d| d.mesh.texture_id == skin.texture_id())
        .expect("the tip's skin");
    assert!(
        tip > later,
        "the tip ({tip}) drew under the later window ({later})"
    );
    assert_eq!(draws[tip].clip, screen, "the tip keeps the screen's clip");
    assert!(draws.len() > tip + 1, "the text follows the skin");
}

/// A line's literal (a name in a coded string) is measured and drawn in its
/// place. **Fails if** the tip leaves its slots empty.
#[test]
fn a_line_tip_draws_its_lines_literals() {
    use eden_client::ui_art::{Template, rich_text};
    let s = scale();
    let mut res = resources();
    let line = rich_text(&Template::from_static(&[0x61, 0x62]).with_slot(0));
    let mut glyphs = |name: &'static str| {
        let screen = s.to_device(Rect::new(0.0, 0.0, s.screen[0], s.screen[1]));
        let mut out = DrawList::new(screen);
        let lines = [TipLine {
            text: &line,
            slots: vec![text::SlotValue::Authored(name)],
            generation: 0,
            colour: None,
        }];
        let bounds = Rect::new(0.0, 0.0, s.screen[0], s.screen[1]);
        let at = TipPlacement::default();
        paint_lines(&mut out, &mut res, &s, OWNER, &at, bounds, &lines);
        let size = text::measure(&mut res, &lines[0].request(bounds), &s);
        (size[0], out.into_draws().len())
    };
    let (short, _) = glyphs("a");
    let (long, draws) = glyphs("aaaaaaaa");
    assert!(long > short, "{long} > {short}");
    assert!(draws > 1, "the skin and the text");
}
