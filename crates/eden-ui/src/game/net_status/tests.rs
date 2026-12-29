//! The light's rect, cells, icon and tip corner.
#![allow(clippy::arithmetic_side_effects, reason = "fixture image sizes")]

use std::sync::Arc;

use super::*;
use crate::game::{ScaleInputs, UiImage, UiScale, UiScaleLevel};

fn tree(device: [u32; 2]) -> Tree {
    crate::game::test_support::stepped_tree(device)
}

/// `1020,722 0x0 br`: 4 in from the right, 46 up from the bottom, 16
/// square, at any screen size. Catches the form point taken as the frame's
/// top-left or the native size dropped.
#[test]
fn dnstat_sits_four_in_and_forty_six_up_from_the_corner() {
    assert_eq!(
        dnstat_rect(Rect::new(0.0, 0.0, 1024.0, 768.0)),
        Rect::new(1004.0, 706.0, 16.0, 16.0)
    );
    assert_eq!(
        dnstat_rect(Rect::new(0.0, 0.0, 1280.0, 800.0)),
        Rect::new(1260.0, 738.0, 16.0, 16.0)
    );
}

/// The tip's top-right corner is on the light's bottom-left. Fails when anchor
/// and pivot are swapped.
#[test]
fn the_tip_hangs_below_left_of_the_light() {
    let owner = Rect::new(1004.0, 706.0, 16.0, 16.0);
    let tip = tooltip::place(owner, [120.0, 60.0], &tip_placement());
    assert_eq!((tip.x + tip.w, tip.y), (owner.x, owner.y + owner.h));
}

fn image(file_id: u32, w: u32, h: u32) -> UiImage {
    UiImage {
        file_id,
        width: w,
        height: h,
        rgba: Arc::from(vec![255_u8; (w * h * 4) as usize]),
    }
}

/// The light draws its cell over the frame (none for no light), the
/// download icon centred over it only while shown. Catches the cell index off
/// by one, a light drawn with no ping, or the icon left up.
#[test]
fn the_light_draws_its_cell_and_the_icon_while_downloading() {
    let mut t = tree([1024, 768]);
    let mut res = crate::game::test_support::resources();
    res.insert_image(image(SHEET, SHEET_SIZE[0], SHEET_SIZE[1]));
    res.insert_image(image(DOWNLOAD_ICON, 16, 16));
    let root = t.root();
    let light = NetStatus::open(&mut t, root);
    let drawn = |t: &mut Tree, res: &mut Resources, file: u32| -> Vec<(Rect, f32)> {
        let frame = t.frame(res);
        let (tex, _) = res.image(file).expect("inserted");
        frame
            .draws
            .iter()
            .filter(|d| d.mesh.texture_id == tex.texture_id())
            .flat_map(|d| d.mesh.vertices.chunks(4))
            .map(|v| {
                let min = |f: fn(&egui::epaint::Vertex) -> f32| {
                    v.iter().map(f).fold(f32::INFINITY, f32::min)
                };
                let max = |f: fn(&egui::epaint::Vertex) -> f32| {
                    v.iter().map(f).fold(f32::NEG_INFINITY, f32::max)
                };
                let (x, y) = (min(|v| v.pos.x), min(|v| v.pos.y));
                let rect = Rect::new(x, y, max(|v| v.pos.x) - x, max(|v| v.pos.y) - y);
                (rect, min(|v| v.uv.x))
            })
            .collect()
    };
    assert!(drawn(&mut t, &mut res, SHEET).is_empty(), "no light yet");
    light.set(&mut t, Some(Light::Slow), false, Vec::new());
    let cells = drawn(&mut t, &mut res, SHEET);
    assert_eq!(cells.len(), 1, "{cells:?}");
    let (rect, u) = cells[0];
    // Device positions carry the D3D9 centre bias.
    let b = crate::game::scale::PIXEL_CENTRE_BIAS;
    assert_eq!(rect, Rect::new(1004.0 + b, 706.0 + b, 16.0, 16.0));
    assert!((u - 0.25).abs() < 1.0 / 64.0, "cell 1: u {u}");
    assert!(
        drawn(&mut t, &mut res, DOWNLOAD_ICON).is_empty(),
        "no download icon"
    );
    light.set(&mut t, Some(Light::Bad), true, Vec::new());
    let icons = drawn(&mut t, &mut res, DOWNLOAD_ICON);
    assert_eq!(icons.len(), 1);
    assert_eq!(icons[0].0, Rect::new(1004.0 + b, 706.0 + b, 16.0, 16.0));
    light.set(&mut t, None, false, Vec::new());
    assert!(
        drawn(&mut t, &mut res, SHEET).is_empty(),
        "no ping: no light"
    );
    assert!(
        drawn(&mut t, &mut res, DOWNLOAD_ICON).is_empty(),
        "no download icon"
    );
}

/// Across a tick that keeps
/// the state and one that changes the tip to strings not landed yet, every
/// frame draws the light and, hovered, the tip (the old text until the new
/// lands); the pointer on each corner of the drawn light hovers it, one unit
/// outside does not. Fails when the tip is drawn from the new strings only.
#[test]
fn a_tick_never_drops_the_light_or_its_tip() {
    use crate::game::GameInput;
    use eden_client::ui_strings::{Landed, UiText};
    let mut t = tree([1024, 768]);
    let mut res = crate::game::test_support::resources();
    res.insert_image(image(SHEET, SHEET_SIZE[0], SHEET_SIZE[1]));
    res.insert_image(image(tooltip::SKIN, 32, 32));
    let root = t.root();
    let light = NetStatus::open(&mut t, root);
    let old = StringKey::Id(0x7001);
    let _ = res.strings().get(old);
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: old,
        epoch,
        result: Ok(Arc::new(UiText::from_rich(RichText::plain("ping 40 ms")))),
    });
    let uses = |t: &mut Tree, res: &mut Resources, file: u32| {
        let frame = t.frame(res);
        let (tex, _) = res.image(file).expect("inserted");
        frame
            .draws
            .iter()
            .any(|d| d.mesh.texture_id == tex.texture_id())
    };
    let r = Rect::new(1004.0, 706.0, 16.0, 16.0);
    // The rect's hit test: `left <= x < right`, `top < y <= bottom` (y-down).
    for p in [
        [r.x, r.y + 0.5],
        [r.x + r.w - 0.5, r.y + 0.5],
        [r.x, r.y + r.h],
        [r.x + r.w - 0.5, r.y + r.h],
    ] {
        t.input(GameInput::PointerMoved(p));
        assert_eq!(t.hovered(), Some(light.frame), "{p:?}");
    }
    t.input(GameInput::PointerMoved([r.x - 1.0, r.y + 8.0]));
    assert_ne!(t.hovered(), Some(light.frame), "outside");
    t.input(GameInput::PointerMoved([r.x + 8.0, r.y + 8.0]));
    assert_eq!(t.hovered(), Some(light.frame));
    assert!(matches!(res.strings().get(old), StringState::Ready(_)));
    light.set(&mut t, Some(Light::Good), false, vec![TipLine::Key(old)]);
    for tick in 0..2 {
        light.set(&mut t, Some(Light::Good), false, vec![TipLine::Key(old)]);
        assert!(
            uses(&mut t, &mut res, SHEET),
            "unchanged tick {tick}: the light"
        );
        assert!(
            uses(&mut t, &mut res, tooltip::SKIN),
            "unchanged tick {tick}: the tip"
        );
    }
    let new = StringKey::Id(0x7002);
    light.set(&mut t, Some(Light::Slow), false, vec![TipLine::Key(new)]);
    assert!(uses(&mut t, &mut res, SHEET), "changed tick: the light");
    assert!(
        uses(&mut t, &mut res, tooltip::SKIN),
        "changed tick: the old tip until the new lands"
    );
}

/// At every interface size, with and without a DPI step, at
/// three screens, and after a re-scale from the size the light was opened
/// at, the pointer just inside each corner of the DRAWN light (device px)
/// hovers it and one unit outside does not.
#[test]
fn the_drawn_light_is_its_hover_zone_at_every_scale() {
    use crate::game::GameInput;
    let heights = crate::game::test_support::stepped_heights();
    let mut res = Resources::synthetic(heights.clone());
    res.insert_image(image(SHEET, SHEET_SIZE[0], SHEET_SIZE[1]));
    for level in UiScaleLevel::ALL {
        for dpi_step in [0, 1] {
            for device in [[1024, 768], [1920, 1080], [2560, 1440]] {
                for reopened in [false, true] {
                    let inputs = ScaleInputs {
                        dpi_step,
                        ..ScaleInputs::desktop(level)
                    };
                    let scale = UiScale::new(inputs, &heights, device);
                    let mut t = if reopened {
                        tree([1280, 800])
                    } else {
                        Tree::new(scale)
                    };
                    let root = t.root();
                    let light = NetStatus::open(&mut t, root);
                    light.set(&mut t, Some(Light::Good), false, Vec::new());
                    if reopened {
                        t.set_scale(scale);
                    }
                    let frame = t.frame(&mut res);
                    let (tex, _) = res.image(SHEET).expect("inserted");
                    // The vertices carry the D3D9 centre bias
                    // (they cover the pixels the unbiased rect does under
                    // Vulkan's centres); a pointer position has none.
                    let b = crate::game::scale::PIXEL_CENTRE_BIAS;
                    let v: Vec<[f32; 2]> = frame
                        .draws
                        .iter()
                        .filter(|d| d.mesh.texture_id == tex.texture_id())
                        .flat_map(|d| d.mesh.vertices.iter().map(|v| [v.pos.x - b, v.pos.y - b]))
                        .collect();
                    assert!(!v.is_empty(), "{level:?} {device:?}: drawn");
                    let x0 = v.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
                    let y0 = v.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
                    let x1 = v.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
                    let y1 = v.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
                    let k = t.scale().px_per_unit;
                    let at = format!("{level:?} dpi {dpi_step} {device:?} re-scaled {reopened}");
                    let inset = 0.25 * k;
                    for p in [
                        [x0 + inset, y0 + inset],
                        [x1 - inset, y0 + inset],
                        [x0 + inset, y1 - inset],
                        [x1 - inset, y1 - inset],
                    ] {
                        t.input(GameInput::PointerMoved(p));
                        assert_eq!(t.hovered(), Some(light.frame), "{at}: {p:?} inside");
                    }
                    for p in [
                        [x0 - k, f32::midpoint(y0, y1)],
                        [x1 + k, f32::midpoint(y0, y1)],
                        [f32::midpoint(x0, x1), y0 - k],
                        [f32::midpoint(x0, x1), y1 + k],
                    ] {
                        t.input(GameInput::PointerMoved(p));
                        assert_ne!(t.hovered(), Some(light.frame), "{at}: {p:?} outside");
                    }
                }
            }
        }
    }
}
