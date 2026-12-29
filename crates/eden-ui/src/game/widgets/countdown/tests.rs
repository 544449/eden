#![allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "test fixtures: texels of small pictures"
)]

use std::collections::HashMap;
use std::sync::Arc;

use super::{EFFECT_PAD_PX, OverlayColours, StepCache, draw_effect};
use crate::game::scale::{ScaleInputs, UiScaleLevel};
use crate::game::{DeviceRect, DrawList, FrameId, FrameView, Rect, Resources, UiScale, WHITE};

/// The uploaded textures: their size and texels.
type Textures = HashMap<egui::TextureId, ([u32; 2], Arc<[u8]>)>;

/// The solid boxes `list` draws and the bounds of the texels its textures
/// show, device px without the centre bias.
fn boxes_and_ink(list: &DrawList, textures: &Textures) -> (Vec<DeviceRect>, Option<DeviceRect>) {
    let (mut boxes, mut ink) = (Vec::new(), None::<[f32; 4]>);
    for draw in list.draws() {
        for quad in draw.mesh.vertices.as_chunks::<4>().0 {
            let r = egui::Rect::from_points(&[quad[0].pos, quad[3].pos]);
            if draw.mesh.texture_id == WHITE.texture_id() {
                boxes.push(DeviceRect {
                    x: r.min.x - 0.5,
                    y: r.min.y - 0.5,
                    w: r.width(),
                    h: r.height(),
                });
                continue;
            }
            let ([w, h], rgba) = &textures[&draw.mesh.texture_id];
            for (i, _) in rgba.chunks(4).enumerate().filter(|(_, p)| p[3] > 0) {
                let i = u32::try_from(i).expect("a small band");
                let at = |cell: u32, of: u32, from: f32, long: f32| {
                    from + long * cell as f32 / of as f32
                };
                let [l, t] = [
                    at(i % w, *w, r.min.x, r.width()),
                    at(i / w, *h, r.min.y, r.height()),
                ];
                let [e, b] = [
                    at(i % w + 1, *w, r.min.x, r.width()),
                    at(i / w + 1, *h, r.min.y, r.height()),
                ];
                let o = ink.get_or_insert([l, t, e, b]);
                *o = [o[0].min(l), o[1].min(t), o[2].max(e), o[3].max(b)];
            }
        }
    }
    let ink = ink.map(|[l, t, r, b]| DeviceRect {
        x: l,
        y: t,
        w: r - l,
        h: b - t,
    });
    (boxes, ink)
}

/// Every label on an icon at `x`: the space left and right of its ink is the
/// same, and the box stays on the icon.
fn check(res: &mut Resources, level: UiScaleLevel, language: u32) {
    let mut inputs = ScaleInputs::desktop(level);
    inputs.language = language;
    let heights = res.heights(language);
    let scale = UiScale::new(inputs, &heights, [1920, 1080]);
    let colours = OverlayColours {
        text: [0xff; 4],
        shadow: [0; 4],
        background: [0, 0, 0, 0x80],
    };
    let mut textures = Textures::new();
    for label in ["4/201", "1/9", "12", "1:05"] {
        for x in [100.0, 101.4] {
            let icon = Rect::new(x, 100.3, 52.0, 52.0);
            let view = FrameView::new(FrameId(3), icon, &scale);
            let screen = Rect::new(0.0, 0.0, scale.screen[0], scale.screen[1]);
            let mut list = DrawList::new(scale.to_device(screen));
            let text = (label.to_owned(), 1);
            let cache = StepCache::default();
            draw_effect(
                &mut list,
                res,
                &view,
                icon,
                &text,
                18,
                Some(&colours),
                &cache,
            );
            let uploads = res.drain().0.into_iter();
            textures.extend(uploads.map(|u| (u.tex.texture_id(), (u.size, u.rgba))));
            let (boxes, ink) = boxes_and_ink(&list, &textures);
            let (back, ink) = (boxes[0], ink.expect("ink"));
            let said = format!("{label} at {x}, {level:?}, {language}: {back:?} {ink:?}");
            let left = ink.x - back.x;
            let right = back.x + back.w - ink.x - ink.w;
            assert!((left - right).abs() < 0.05, "{said}");
            assert!(left > EFFECT_PAD_PX - 0.05, "{said}");
            assert!(ink.y > back.y, "{said}");
            assert!(ink.y + ink.h < back.y + back.h + 0.05, "{said}");
            let k = scale.px_per_unit;
            assert!(back.x > icon.x * k - 0.05, "{said}");
            let gap = icon.right() * k - back.x - back.w;
            assert!((-0.05..1.05).contains(&gap), "{said}");
            let gap = icon.bottom() * k - back.y - back.h;
            assert!((-0.05..1.05).contains(&gap), "{said}");
        }
    }
}

/// The monitor's texts sit in their boxes with the same space on both sides,
/// at the icon's lower right corner and never past it.
///
/// Fails when the box is from `text::measure`.
#[test]
fn a_count_sits_in_the_middle_of_its_box() {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    check(&mut res, UiScaleLevel::Normal, 0);
}

/// The same with the client's own faces, English and German, at the smallest
/// and the largest interface size.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_counts_sit_in_the_middle_of_their_boxes() {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_GAME_DAT unset"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
        return;
    };
    let art = crate::game::ui_art::UiArt::open(&dat).expect("the archive");
    let mut res = Resources::new(art);
    for level in [UiScaleLevel::Normal, UiScaleLevel::Level4] {
        for language in [0, 3] {
            check(&mut res, level, language);
        }
    }
}
