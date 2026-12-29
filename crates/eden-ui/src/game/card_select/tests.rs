//! Tests of the carousel's own rules (the ring's are in `card_ring.rs`).

use super::*;
use crate::game::ui_art::{UiGlyph, UiGlyphFace};
use crate::game::{FaceHeights, FrameId, ScaleInputs, UiScale, UiScaleLevel};
use eden_client::ui_strings::{Landed, StringKey, UiText};

fn heights() -> FaceHeights {
    crate::game::test_support::heights()
}

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights(),
        [1024, 768],
    )
}

/// The card pixels are the FACE rect at `z = depth1`: for the ring in a 1024-wide frame,
/// `1024/2 · 0.4 · 0.875 / ((1 + 1.3032) · tan 37.5°)`.
#[test]
fn card_pixels_are_the_face_at_the_far_depth() {
    let camera = SelectCamera::new([1024.0, 288.0], &CardSelectParams::RING);
    let [w, h] = card_pixels(1024.0, &camera, 1.0);
    let want = 512.0 * 0.4 * 0.875 / ((1.0 - EYE_Z) * camera.tan_half);
    assert!(
        (w - want).abs() < 1e-3 && (h - want).abs() < 1e-3,
        "{w} {h}"
    );
    let [half, _] = card_pixels(1024.0, &camera, 2.0);
    assert!((half - want / 2.0).abs() < 1e-3, "the divisor divides");
    // The type picker's middle is at depth 0: nearer, so more pixels.
    let near = SelectCamera::new([1024.0, 768.0], &CardSelectParams::TYPE_PICKER);
    let [pw, _] = card_pixels(1024.0, &near, 1.0);
    assert!(pw > want * 1.5 * 0.6 / 0.4 * 0.9, "{pw}");
}

/// The greying `(0, 1, 0, 0.3, 0.8)`: grey stays grey at 0.8, a colour keeps 0.3 of its distance
/// from grey; alpha is kept.
#[test]
fn a_disabled_card_is_greyed_by_the_clients_hsl_stage() {
    let out = greyed_texels(&[100, 100, 100, 7, 200, 50, 50, 255]);
    assert_eq!(&out[..4], &[80, 80, 80, 7]);
    // grey 100: 80 + 0.3·(200 − 100) = 110; 80 + 0.3·(50 − 100) = 65.
    assert_eq!(&out[4..], &[110, 65, 65, 255]);
    assert!(greyed_texels(&[1, 2, 3]).is_empty(), "no whole texel");
}

/// A card's greyed art is one texture for every carousel that shows it (a
/// revisit of the page builds a new one). Fails if each carousel registers
/// its own copy: the copies are never freed.
#[test]
fn greyed_art_is_shared_across_carousels() {
    let mut r = crate::game::test_support::resources();
    r.insert_image(eden_client::ui_art::UiImage {
        file_id: 9,
        width: 1,
        height: 1,
        rgba: Arc::from([200_u8, 50, 50, 255].as_slice()),
    });
    let first = greyed_image(&mut r, 9).expect("greyed");
    assert_eq!(greyed_image(&mut r, 9), Some(first), "the next visit");
    assert_eq!(
        r.pixels(GREYED_IMAGE_BASE.saturating_add(9))
            .map(|i| i.rgba.to_vec()),
        Some(vec![110, 65, 65, 255])
    );
}

/// A hollow card grows but leaves no selection; a programmatic select of
/// one clears.
#[test]
fn hollow_cards_leave_no_selection() {
    let mut sel = CardSelect::new(CardSelectParams::RING, 4);
    sel.set_hollow_from(3);
    assert!(sel.is_hollow(3) && !sel.is_hollow(2) && !sel.is_hollow(4));
    sel.select(1, false);
    assert_eq!(sel.selected(), Some(1));
    sel.select(3, false);
    assert_eq!(sel.selected(), None);
    assert_eq!(sel.step(1), Some(0), "Next from no selection: the first");
    assert_eq!(sel.step(-1), Some(3), "a key onto a hollow card");
    assert_eq!((sel.selected(), sel.grown()), (None, Some(3)));
}

/// A face for every face id, so card text bakes bands.
fn with_faces(res: &mut Resources) {
    let glyph = UiGlyph {
        atlas: [0, 0, 5, 8],
        bearing_y: 2,
        advance: 5,
        kern_left: [0; 4],
        kern_width: [5; 4],
        kerned: false,
    };
    let face = Arc::new(UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 12,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [8, 8],
        coverage: Arc::from(vec![255_u8; 64]),
        glyphs: ('!'..='~').map(|c| (c, glyph)).collect(),
    });
    for f in 0..8 {
        res.insert_face(0, 0, f, Arc::clone(&face));
    }
}

/// The card's text lands on the card: every text vertex inside the card's
/// projected rect, in its lower half (horizontal text sits `0.46875` of the
/// face below the centre), and a vertical label runs up the right half.
#[test]
fn card_text_is_drawn_on_the_card() {
    let s = scale();
    let mut res = Resources::synthetic(heights());
    with_faces(&mut res);
    let key = StringKey::Id(0x17c);
    // Asked for first, as a draw does; then landed.
    assert!(LabelText::client(0x17c).resolve(&mut res).is_none());
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key,
        epoch,
        result: Ok(Arc::new(UiText::from_rich(
            crate::game::ui_art::RichText::plain("Abc"),
        ))),
    });
    let frame = Rect::new(0.0, 0.0, 1024.0, 768.0);
    let view = FrameView::new(FrameId(3), frame, &s);
    for vertical in [false, true] {
        let mut sel = CardSelect::new(CardSelectParams::TYPE_PICKER, 1);
        sel.set_label(
            0,
            Some(CardLabel {
                text: LabelText::client(0x17c),
                vertical,
            }),
        );
        sel.finish_intro();
        let places = sel.places(frame);
        let card = places.first().map(|p| p.rect).expect("one card");
        let mut out = DrawList::new(s.to_device(frame));
        sel.paint(&view, &mut out, &mut res, &places, &mut |_, _| {
            FaceArt::Solid
        });
        let dev = s.to_device(card);
        let text: Vec<_> = out
            .draws()
            .iter()
            .filter(|d| d.blend == Blend::Alpha)
            .flat_map(|d| d.mesh.vertices.iter().map(|v| v.pos))
            .collect();
        assert!(!text.is_empty(), "vertical {vertical}: text drawn");
        let (cx, cy) = (dev.x + dev.w * 0.5, dev.y + dev.h * 0.5);
        for p in &text {
            assert!(
                p.x >= dev.x && p.x <= dev.x + dev.w && p.y >= dev.y && p.y <= dev.y + dev.h,
                "vertical {vertical}: {p:?} outside {dev:?}"
            );
            assert!(p.y > cy - 1.0, "vertical {vertical}: below the centre");
            if vertical {
                assert!(p.x > cx, "vertical: the right half");
            }
        }
    }
}
