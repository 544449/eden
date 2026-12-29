use super::*;
use crate::game::test_support::unit_scale;
use crate::game::widgets::label::Label;

/// Opening a dialog: the pin bit follows the `DialogPinning` preference, the
/// rest of the style stays.
#[test]
fn show_pin_sets_and_clears_only_the_pin_bit() {
    let base = style::CAPTION | style::BUTTON_AREA;
    let mut w = Window::new(LabelText::client(1), TextSource::Authored(1), base, [0; 4]);
    w.show_pin(true);
    assert_eq!(w.style(), base | style::PIN);
    assert!(pin_box(w.style(), 200.0).is_some());
    w.show_pin(false);
    assert_eq!(w.style(), base);
    assert!(pin_box(w.style(), 200.0).is_none());
}

/// Draws `control` in `rect` under `ancestors`, with a synthetic face in
/// which every printable ASCII glyph is a 5×8 block, and returns the text
/// draws (band textures, registered after the face) with their clips.
fn text_draws(
    control: &dyn Control,
    rect: Rect,
    ancestors: Rect,
    own_clip: Option<Rect>,
) -> Vec<crate::game::GameDraw> {
    use crate::game::{DeviceRect, FrameId};
    let scale = unit_scale();
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut out = DrawList::new(scale.to_device(ancestors));
    let view = FrameView {
        clip: ancestors,
        clips_self: own_clip.is_some(),
        own_clip,
        ..FrameView::new(FrameId(5), rect, &scale)
    };
    control.draw(&view, &mut out, &mut res);
    let _ = DeviceRect::default();
    out.into_draws()
        .into_iter()
        .filter(|d| !matches!(d.mesh.texture_id, egui::epaint::TextureId::User(0)))
        .collect()
}

fn within(inner: crate::game::DeviceRect, outer: Rect) -> bool {
    inner.x >= outer.x - 1.0
        && inner.y >= outer.y - 1.0
        && inner.x + inner.w <= outer.x + outer.w + 1.0
        && inner.y + inner.h <= outer.y + outer.h + 1.0
}

#[test]
// Exact compares on purpose: small integers, exactly representable.
fn the_client_border_follows_the_dialog_procs_message_0x15() {
    // Style 0 (the login window): {14, 16, 14, 10} y-up.
    assert_eq!(client_border(0), [14.0, 10.0, 14.0, 16.0]);
    // 0x20 drops the {5, 6, 5, 7} margin.
    assert_eq!(client_border(0x20), [9.0, 3.0, 9.0, 10.0]);
    // A caption adds 20 to the top, 38 with 0x200; 0x18 implies it.
    assert_eq!(client_border(style::CAPTION), [14.0, 30.0, 14.0, 16.0]);
    assert_eq!(
        client_border(style::CAPTION | style::TITLE_LARGE),
        [14.0, 48.0, 14.0, 16.0]
    );
    assert_eq!(client_border(style::BODY_08)[1], 30.0);
    // Captionless: 0x1 sets the top to 16 (24 with 0x200), 0x100 to 16.
    assert_eq!(client_border(style::BUTTON_AREA)[1], 16.0);
    assert_eq!(client_border(style::BUTTON_AREA | 0x200 | 0x20)[1], 24.0);
    assert_eq!(client_border(0x100 | 0x20)[1], 16.0);
    // The alternate-art preference: a caption goes large, and 0x100 is dropped.
    assert_eq!(client_border_with(style::CAPTION, true)[1], 48.0);
    assert_eq!(client_border_with(0x100 | 0x20, true)[1], 3.0);
    let w = Window::new(
        RichText::plain("x"),
        TextSource::None,
        style::CAPTION,
        [0; 4],
    );
    assert_eq!(
        Control::client_border(&w),
        Some(client_border(style::CAPTION))
    );
}

/// A plain text frame's client clip is its parent's,
/// so a long label runs on to
/// the window's edge; a style-`0x40` or view frame stops it at itself.
#[test]
fn text_clips_at_its_ancestors_unless_its_frame_clips_its_client() {
    let long = RichText::plain("Texture Quality: a very long label that runs on");
    let label = Label::new(
        long,
        TextSource::None,
        0,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
    );
    let rect = Rect::new(20.0, 30.0, 60.0, 20.0);
    let window = Rect::new(0.0, 0.0, 400.0, 300.0);
    let draws = text_draws(&label, rect, window, None);
    assert!(!draws.is_empty());
    for d in &draws {
        assert!(within(d.clip, window), "clip {:?}", d.clip);
        assert!(
            !within(d.clip, rect),
            "clip {:?} stops at the label",
            d.clip
        );
    }
    let draws = text_draws(&label, rect, window, Some(rect));
    assert!(!draws.is_empty());
    for d in &draws {
        assert!(
            within(d.clip, rect),
            "clip {:?} is wider than the label {rect:?}",
            d.clip
        );
    }
}

const FRAME: Rect = Rect {
    x: 120.0,
    y: 80.0,
    w: 400.0,
    h: 280.0,
};

/// A window keeps its parent's clip, captioned or not (the caption `0x40`
/// is not the clip-content bit; see
/// [`Window::clips_self`]); its title, on layer 3, is not clipped to the
/// client rect.
#[test]
fn a_window_keeps_its_parents_clip_and_its_title_is_not_clipped_to_its_client() {
    let window = Window::new(
        RichText::plain("Title"),
        TextSource::None,
        style::CAPTION,
        [0; 4],
    );
    assert!(!Control::clips_self(&window));
    assert!(!Control::clips_self(&Window::new(
        RichText::plain("Title"),
        TextSource::None,
        0,
        [0; 4]
    )));
    let [l, t, r, b] = client_border(style::CAPTION);
    let client = Rect::new(FRAME.x + l, FRAME.y + t, FRAME.w - l - r, FRAME.h - t - b);
    let screen = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let draws = text_draws(&window, FRAME, screen, Some(client));
    assert!(!draws.is_empty());
    for d in &draws {
        assert!(
            !within(d.clip, client),
            "title clipped to the client {:?}",
            d.clip
        );
    }
}

#[test]
fn the_demo_window_gets_strip_body_and_title() {
    let c = Chrome::new(FRAME, style::BODY_08 | style::BUTTON_AREA, [0; 4]);
    let skin = Rect {
        x: 117.0,
        y: 68.0,
        w: 406.0,
        h: 297.0,
    };
    assert_eq!(c.skin, skin);
    assert_eq!(c.strip, Some(Rect { h: 32.0, ..skin }));
    assert_eq!(
        c.body,
        (
            Rect {
                x: 117.0,
                y: 100.0,
                w: 406.0,
                h: 265.0
            },
            BODY_08
        )
    );
    assert_eq!(c.fill, None);
    // The text band is the frame's top 20 units, inside the strip, its
    // right edge `BUTTON_AREA_WIDTH` in.
    assert_eq!(
        c.title,
        Some((
            Rect {
                x: 136.0,
                y: 80.0,
                w: 338.0,
                h: 20.0
            },
            1
        ))
    );
}

/// The probe hook reports the same extent.
#[test]
fn the_skin_extent_is_the_frame_grown_3_12_3_5() {
    let w = Window::new(
        RichText::plain("t"),
        TextSource::None,
        style::CAPTION,
        [0; 4],
    );
    assert_eq!(
        w.skin_extent(FRAME),
        Rect {
            x: 117.0,
            y: 68.0,
            w: 406.0,
            h: 297.0
        }
    );
    assert_eq!(Control::skin_rect(&w, FRAME), Some(w.skin_extent(FRAME)));
}

#[test]
fn the_body_grip_art_follows_the_resizable_axes() {
    let art = |axes| {
        Chrome::new(FRAME, style::CAPTION | style::resizable(axes), [0; 4])
            .body
            .1
    };
    assert_eq!(art([true, true]), BODY_18, "both: the four-way grip");
    assert_eq!(art([true, false]), BODY_08, "width: ↔");
    assert_eq!(art([false, true]), BODY_10, "height: ↕");
    assert_eq!(art([false, false]), BODY_DEFAULT, "none");
    // With a fill colour the coloured body wins whenever it resizes.
    let c = Chrome::new(FRAME, style::resizable([true, true]), [1, 2, 3, 255]);
    assert_eq!(c.body.1, BODY_COLOURED);
    // A captionless style stays captionless: resizable() adds no caption bit.
    assert_eq!(style::resizable([false, false]) & style::CAPTION, 0);
}

#[test]
fn body_art_follows_the_style_bits() {
    let art = |s, a| Chrome::new(FRAME, s, [9, 9, 9, a]).body.1;
    assert_eq!(art(style::CAPTION, 0), BODY_DEFAULT);
    assert_eq!(art(style::CAPTION, 255), BODY_DEFAULT);
    assert_eq!(art(style::BODY_08, 255), BODY_COLOURED);
    assert_eq!(art(style::BODY_08, 0), BODY_08);
    assert_eq!(art(style::BODY_10, 0), BODY_10);
    assert_eq!(art(style::BODY_08 | style::BODY_10, 0), BODY_18);
    assert_eq!(art(0, 0), CAPTIONLESS);
}

#[test]
fn large_titles_and_captionless_windows() {
    let c = Chrome::new(FRAME, style::CAPTION | style::TITLE_LARGE, [0; 4]);
    assert_eq!(c.strip.map(|r| r.h), Some(48.0));
    assert_eq!(c.title.map(|t| (t.0.h, t.1)), Some((38.0, 8)));
    let c = Chrome::new(FRAME, style::TRANSLUCENT, [0; 4]);
    assert_eq!(c.strip, None);
    assert_eq!(c.title, None);
    assert_eq!(c.body, (c.skin, CAPTIONLESS));
    assert_eq!(c.body_colour, [0xff, 0xff, 0xff, 0x50]);
}

#[test]
fn a_fill_colour_adds_an_inset_solid_under_the_body() {
    let c = Chrome::new(FRAME, style::BODY_08, [10, 20, 30, 200]);
    assert_eq!(
        c.fill,
        Some(Rect {
            x: 127.0,
            y: 100.0,
            w: 386.0,
            h: 251.0
        })
    );
}

/// The client's close box rects, as top-down frame-local rects.
#[test]
fn the_close_box_follows_the_window_proc_hit_test() {
    let w = 400.0;
    let captioned = style::CAPTION | style::BUTTON_AREA;
    assert_eq!(
        close_box(captioned, w),
        Some(Rect::new(376.0, 2.0, 16.0, 16.0))
    );
    // 0x18 implies the caption.
    assert_eq!(
        close_box(style::BODY_08 | style::BUTTON_AREA, w),
        close_box(captioned, w)
    );
    // No caption: as the small caption's (the client's NPC dialog).
    assert_eq!(
        close_box(style::BUTTON_AREA, w),
        Some(Rect::new(376.0, 2.0, 16.0, 16.0))
    );
    assert_eq!(
        close_box(captioned | style::TITLE_LARGE, w),
        Some(Rect::new(360.0, -2.0, 40.0, 40.0))
    );
    assert_eq!(close_box(style::CAPTION, w), None);
    assert_eq!(
        close_art_rect(Rect::new(360.0, -2.0, 40.0, 40.0)),
        Rect::new(368.0, 6.0, 24.0, 24.0)
    );
}

/// The close box is the window's own: claimed before the caption, pressed
/// and released over it it closes; dragged off first, it does not.
#[test]
fn the_window_owns_its_close_box() {
    use crate::game::FrameId;
    let scale = unit_scale();
    let rect = Rect::new(100.0, 50.0, 400.0, 300.0);
    let mut window = Window::new(
        RichText::plain("Title"),
        TextSource::None,
        style::CAPTION | style::BUTTON_AREA,
        [0; 4],
    );
    assert!(window.claims_point([380.0, 10.0], [400.0, 300.0]));
    assert!(!window.claims_point([200.0, 10.0], [400.0, 300.0]));
    let mut view = FrameView::new(FrameId(5), rect, &scale);
    view.hovered = true;
    view.pointer = Some([480.0, 60.0]);
    assert_eq!(window.close_cell(&view), 1, "hover");
    assert_eq!(window.event(&view, FrameEvent::Press([380.0, 10.0])), None);
    assert_eq!(window.close_cell(&view), 2, "pressed");
    assert_eq!(
        window.event(&view, FrameEvent::Release { inside: true }),
        Some(Notify::CloseClicked(FrameId(5)))
    );
    assert_eq!(window.close_cell(&view), 1);

    window.event(&view, FrameEvent::Press([380.0, 10.0]));
    window.event(&view, FrameEvent::Drag([300.0, 200.0]));
    assert_eq!(window.close_cell(&view), 1, "held but off the box");
    assert_eq!(
        window.event(&view, FrameEvent::Release { inside: true }),
        None
    );
    // A press elsewhere in the window is not a close.
    window.event(&view, FrameEvent::Press([200.0, 100.0]));
    assert_eq!(
        window.event(&view, FrameEvent::Release { inside: true }),
        None
    );
    view.pointer = None;
    assert_eq!(window.close_cell(&view), 0);
}

/// A title wider than its band is cut to the characters that fit
/// (one line, no wrap), so its ink ends before the close
/// box; a short one is whole. Catches the whole title drawn past the band.
#[test]
fn a_long_title_is_cut_at_its_band() {
    let style = style::CAPTION | style::BUTTON_AREA;
    let frame = Rect::new(0.0, 60.0, 256.0, 256.0);
    let right = |title: &'static str| {
        let window = Window::new(RichText::plain(title), TextSource::None, style, [0; 4]);
        let screen = Rect::new(0.0, 0.0, 1280.0, 800.0);
        text_draws(&window, frame, screen, None)
            .iter()
            .flat_map(|d| d.mesh.vertices.iter().map(|v| v.pos.x))
            .fold(0.0_f32, f32::max)
    };
    let band_right = frame.right() - BUTTON_AREA_WIDTH;
    let long = right("Mission_Map_-_The_Underworld_and_the_Fissure_of_Woe");
    assert!(
        long > frame.x && long <= band_right + 1.0,
        "{long} > {band_right}"
    );
    let short = right("Map");
    assert!(short > frame.x + 16.0 && short < long, "{short}");
}
