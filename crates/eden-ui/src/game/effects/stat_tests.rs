#![allow(clippy::expect_used, reason = "test fixtures")]

use std::sync::Arc;

use super::{
    EffectListFrame, EffectMonitor, HoveredEffect, ICON_OVERLAYS, MINION_ART, MINION_TIP,
    MORALE_ART, MORALE_TIP,
};
use crate::game::{Control, DrawList, FrameId, FrameView, GameInput, Rect, Resources};
use eden_client::ui_art::UiImage;
use eden_client::ui_strings::StringKey;

/// The part of each file a frame with `morale` and `minions` draws, in order,
/// as texels `[left, top, right, bottom]`, and how many texts.
fn draw(morale: Option<u32>, minions: u32) -> (Vec<(u32, [u32; 4])>, usize) {
    let mut res: Resources = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let files = [
        (MORALE_ART[0], 64_u16, 64_u16),
        (MORALE_ART[1], 64, 64),
        (MINION_ART, 64, 64),
        (ICON_OVERLAYS, 256, 128),
    ];
    for (file_id, w, h) in files {
        let bytes = usize::from(w).saturating_mul(h.into()).saturating_mul(4);
        res.insert_image(UiImage {
            file_id,
            width: u32::from(w),
            height: u32::from(h),
            rgba: Arc::from(vec![0xff_u8; bytes]),
        });
    }
    let frame = EffectListFrame {
        morale,
        minions,
        ..EffectListFrame::default()
    };
    let scale = *crate::game::test_support::tree([1600, 900]).scale();
    let at = Rect::new(0.0, 0.0, 312.0, 104.0);
    let view = FrameView::new(FrameId(1), at, &scale);
    let mut list = DrawList::recording(scale.to_device(at));
    frame.draw(&view, &mut list, &mut res);
    let texts = list.take_text_inks().len();
    let mut drawn = Vec::new();
    for d in list.draws() {
        for (file, w, h) in files {
            let art = res.image(file).expect("the picture").0;
            if d.mesh.texture_id != art.texture_id() {
                continue;
            }
            for quad in d.mesh.vertices.as_chunks::<4>().0 {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "texels of a small sheet"
                )]
                let texel = |uv: f32, size: u16| (uv * f32::from(size)).round() as u32;
                let (from, to) = (quad[0].uv, quad[3].uv);
                // Half a texel in from each edge.
                let half = 0.5_f32;
                let (l, t) = (from.x - half / f32::from(w), from.y - half / f32::from(h));
                let (r, b) = (to.x + half / f32::from(w), to.y + half / f32::from(h));
                drawn.push((file, [texel(l, w), texel(t, h), texel(r, w), texel(b, h)]));
            }
        }
    }
    (drawn, texts)
}

/// The morale and minion icons are the 56 texels their files hold, each under
/// the plain skill border, with one text; no minions, no icon.
///
/// Fails if the whole file is drawn, the border is missing, or the minion icon
/// shows at 0.
#[test]
fn the_stat_icons_are_a_picture_a_border_and_a_text() {
    const CELL: [u32; 4] = [0, 0, 56, 56];
    let border = (ICON_OVERLAYS, CELL);
    assert_eq!(draw(None, 7), (vec![(MINION_ART, CELL), border], 1));
    let (drawn, texts) = draw(Some(85), 7);
    let both = [(MORALE_ART[1], CELL), border, (MINION_ART, CELL), border];
    assert_eq!((drawn.as_slice(), texts), (&both[..], 2));
    assert_eq!(
        draw(Some(110), 0),
        (vec![(MORALE_ART[0], CELL), border], 1),
        "no minions"
    );
}

/// The tips of the monitor's stat icons: the morale's text, then the minion
/// icon's with the count.
///
/// Fails if the minion icon is before the morale icon.
#[test]
fn the_minion_icon_has_a_tip_with_the_count() {
    let mut tree = crate::game::test_support::tree([1600, 900]);
    let monitor = EffectMonitor::open(&mut tree);
    let frame = tree
        .control_mut::<EffectListFrame>(monitor.frame)
        .expect("the list");
    frame.morale = Some(110);
    frame.minions = 12;
    let r = tree.abs_rect(monitor.frame).expect("placed");
    let k = tree.scale().px_per_unit;
    let mut tip = |column: f32| {
        let x = r.x + super::CELL * (column + 0.5);
        let at = GameInput::PointerMoved([x * k, (r.y + super::CELL * 0.5) * k]);
        let _ = tree.input(at);
        match monitor.hovered(&mut tree, false) {
            Some(HoveredEffect::Stat { text, .. }) => Some(text),
            _ => None,
        }
    };
    assert_eq!(tip(0.0), Some(StringKey::Id(MORALE_TIP[0])));
    assert_eq!(tip(1.0), StringKey::numbered(MINION_TIP, &[12]));
    assert_eq!(tip(2.0), None);
}
