//! The creation screen's shared art: the pregame panel, the fading pick header
//! and the animated selection ring.
//!
//! | Here | Client |
//! |---|---|
//! | [`pregame_panel`] | `fileId 164437` as a 128² nine-slice over the frame, with margins |
//! | [`face_panel`] | the same template, at the frame's opacity |
//! | [`pick_header`] | `fileId 164439` whole (`{256, 64}`), the frame's rect 5 wider on the left and 8 higher |
//! | [`selection_ring`] | `fileId 164397`, additive, a ring 0.1299 of the frame wide, two bands (`v` 0.5–1, 0–0.5), `u` scrolling 0.5 per second |

use egui::epaint::{Mesh, Pos2, Vertex};

use super::super::super::skin;
use super::super::super::{Blend, DrawList, Rect, Resources, UiScale, Unit};

/// The pregame panel's template (`fileId 164437`, 128²).
pub const PANEL_ART: u32 = 164_437;
/// The pregame panel's margins: `[left, top, right, bottom]` in Eden's y-down
/// order.
pub const PANEL_MARGINS: [Unit; 4] = [8.0, 10.0, 16.0, 14.0];
/// The pick header's art (`fileId 164439`, 256 × 64).
pub const HEADER_ART: u32 = 164_439;
/// The header reaches this far left of its frame.
pub const HEADER_LEFT: Unit = 5.0;
/// The header sits this far above its frame.
pub const HEADER_RISE: Unit = 8.0;
/// The selection ring's art (`fileId 164397`, 256 × 64).
pub const RING_ART: u32 = 164_397;
/// The ring's width, a share of the frame's.
pub const RING_BAND: f32 = 0.129_870_13;
/// The ring's scroll, texture `u` per second.
pub const RING_SCROLL: f32 = 0.5;

/// [`PANEL_ART`] over `rect`, faded by `alpha`.
pub fn pregame_panel(
    out: &mut DrawList,
    res: &mut Resources,
    rect: Rect,
    scale: &UiScale,
    alpha: u8,
) {
    skin::nine_slice(
        out,
        res,
        PANEL_ART,
        rect,
        scale,
        [255, 255, 255, alpha],
        Blend::Alpha,
    );
}

/// The same template at a frame opacity of `alpha`.
pub fn face_panel(out: &mut DrawList, res: &mut Resources, rect: Rect, scale: &UiScale, alpha: u8) {
    pregame_panel(out, res, rect, scale, alpha);
}

/// `rect` inside [`PANEL_MARGINS`].
pub fn panel_client(rect: Rect) -> Rect {
    let [l, t, r, b] = PANEL_MARGINS;
    Rect::new(
        rect.x + l,
        rect.y + t,
        (rect.w - l - r).max(0.0),
        (rect.h - t - b).max(0.0),
    )
}

/// `rect` grown by [`PANEL_MARGINS`]: the panel around content at `rect`.
pub fn panel_around(rect: Rect) -> Rect {
    let [l, t, r, b] = PANEL_MARGINS;
    Rect::new(rect.x - l, rect.y - t, rect.w + l + r, rect.h + t + b)
}

/// [`HEADER_ART`] behind a header frame at `rect`.
pub fn pick_header(
    out: &mut DrawList,
    res: &mut Resources,
    rect: Rect,
    scale: &UiScale,
    alpha: u8,
) {
    let r = Rect::new(
        rect.x - HEADER_LEFT,
        rect.y - HEADER_RISE,
        rect.w + HEADER_LEFT,
        rect.h,
    );
    skin::image(
        out,
        res,
        HEADER_ART,
        None,
        r,
        scale,
        [255, 255, 255, alpha],
        Blend::Alpha,
    );
}

/// The selection ring's two bands inside `rect`, `u` running 0 → 1 clockwise
/// from the top-left corner shifted by `−phase`, additive. The UI sampler
/// clamps, so the strip is split where `u − phase` wraps.
pub fn selection_ring(
    out: &mut DrawList,
    res: &mut Resources,
    rect: Rect,
    scale: &UiScale,
    phase: f32,
    alpha: u8,
) {
    let Some((tex, _)) = res.image(RING_ART) else {
        return;
    };
    let d = scale.to_device(rect);
    let (bx, by) = (d.w * RING_BAND, d.h * RING_BAND);
    let ring =
        |x0: f32, y0: f32, x1: f32, y1: f32| [[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]];
    let outer = ring(d.x, d.y, d.x + d.w, d.y + d.h);
    let inner = ring(d.x + bx, d.y + by, d.x + d.w - bx, d.y + d.h - by);
    let at = |r: &[[f32; 2]; 5], along: f32| {
        let quarter = (along * 4.0).clamp(0.0, 4.0);
        // `quarter` is in 0..=4: the edge index.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "see above"
        )]
        let edge = (quarter.floor() as usize).min(3);
        let frac = quarter - (quarter.floor()).min(3.0);
        let (from, to) = (
            r.get(edge).copied().unwrap_or_default(),
            r.get(edge.saturating_add(1)).copied().unwrap_or_default(),
        );
        Pos2::new(
            from[0] + (to[0] - from[0]) * frac,
            from[1] + (to[1] - from[1]) * frac,
        )
    };
    let phase = phase.rem_euclid(1.0);
    let mut cuts = vec![0.0, 0.25, 0.5, 0.75, 1.0, phase];
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    let colour = skin::colour32([255, 255, 255, alpha]);
    let mut mesh = Mesh::with_texture(tex.texture_id());
    for [v_edge, v_in] in [[0.5, 1.0], [0.0, 0.5]] {
        for (&a, &b) in cuts.iter().zip(cuts.iter().skip(1)) {
            let wrap = if f32::midpoint(a, b) < phase {
                1.0
            } else {
                0.0
            };
            let (ua, ub) = (a - phase + wrap, b - phase + wrap);
            let base = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
            for (pos, u, v) in [
                (at(&outer, a), ua, v_edge),
                (at(&outer, b), ub, v_edge),
                (at(&inner, b), ub, v_in),
                (at(&inner, a), ua, v_in),
            ] {
                mesh.vertices.push(Vertex {
                    pos,
                    uv: Pos2::new(u, v),
                    color: colour,
                });
            }
            mesh.indices
                .extend([0, 1, 2, 0, 2, 3].map(|k| base.saturating_add(k)));
        }
    }
    out.push_mesh(mesh, Blend::AddAlpha);
}

/// The ring's phase after `dt` seconds.
pub fn ring_phase(phase: f32, dt: f32) -> f32 {
    let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
    (phase + dt * RING_SCROLL).rem_euclid(1.0)
}
