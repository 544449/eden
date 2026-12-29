//! The world map's overlay models (the map view's detail, cloud-shadow and
//! cloud models): three continent-sized quads over
//! the tiles, each textured with a tiling, scrolling (or still) texture.
//!
//! | Rule | Status |
//! |---|---|
//! | Each model is one quad over the chunk grid, world-map `[0, cx·512] × [0, cy·512]`, UV `u = x / (cx·512)`, `v = y / (cx·512)` (so `v` ends at `cy / cx`) | |
//! | Detail: file 72168, op 15; texture transform `scale(min(cx, cy)·512 / 192)`, still; built always | |
//! | Cloud shadow: file 72304, op 15; built on the world map | |
//! | Clouds: files 78881 (stage 0) and 78880 (stage 1), op 7 each; built on the world map | |
//! | Animation, `T` the view's seconds: with `s = min(cx, cy)·512 / 6144`, clouds stage 0 `translate(−0.01T, 0.01T)·scale(s)`, stage 1 `translate(−0.005T, 0.005T)·scale(1.5s)`, shadow `translate(−0.01T, 0.01T)·scale(3s)` | |
//! | Colour per frame, `t` the zoom blend, `a` the view opacity: detail and shadow grey `t·a`; clouds white, alpha `a·clamp(1 − (t − 0.75)/0.2, 0, 1)` (full when zoomed out, gone past `t = 0.95`) | |
//! | Order: the tile passes, then detail, shadow, clouds; the tags and icon are above | One further model after the clouds is not built |
//! | Op 15's framebuffer blend is `ZERO / INVSRCCOLOR`: `dst · (1 − src)` | |
//! | The stage is a plain modulate with the model colour: `src = c·tex`, drawn `dst · (1 − c·tex)` (`eden_ui::game::Blend::Darken`) | |
//!
//! The texture transform is `uv' = uv·scale + translate`: the scroll is in
//! final texture units, not scaled.
//!
//! **Assumed / OURS:** the two cloud stages are drawn as two alpha passes (the
//! stage combine is not known); the view opacity is 1 (it is the frame's
//! opacity, `world_map/draw.rs`' table); `T` runs from the map's opening. The
//! UI pass samples clamped, so each tiling quad is cut into texture repeats
//! here.

use crate::maps::transform::{WorldMapPos, world_map_to_frame};
use crate::maps::world_map::WorldMapView;
use crate::maps::world_map::draw::CHUNK_SIDE;
use crate::maps::world_map::tables::MapTables;

/// The detail model's file.
pub const DETAIL_FILE: u32 = 72_168;
/// The cloud-shadow model's file.
pub const SHADOW_FILE: u32 = 72_304;
/// The cloud model's stage-0 file.
pub const CLOUD_FILE_0: u32 = 78_881;
/// The cloud model's stage-1 file.
pub const CLOUD_FILE_1: u32 = 78_880;
/// The detail model's scale divisor.
const DETAIL_DIVISOR: f32 = 192.0;
/// The cloud scale divisor.
const CLOUD_DIVISOR: f32 = 6144.0;
/// Cloud stage 0's and the shadow's scroll, final texture units a second
/// (`uv·scale + translate`).
const SCROLL_FAST: f32 = 0.01;
/// Cloud stage 1's scroll.
const SCROLL_SLOW: f32 = 0.005;
/// The clouds' fade: full below `t = 0.75`, gone at `0.95`.
const CLOUD_FADE_START: f32 = 0.75;
/// See [`CLOUD_FADE_START`].
const CLOUD_FADE_SPAN: f32 = 0.199_999_99;
/// The most quads one layer may emit (a guard on a tiny view scale).
const MAX_CELLS: usize = 4096;

/// How a layer meets the picture below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayBlend {
    /// Op 7: alpha blend, at the quad's alpha.
    Alpha,
    /// Op 15: `dst · (1 − strength · tex)` per channel (module docs).
    Darken,
}

/// One quad of an overlay layer: a single texture repeat, clipped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayQuad {
    /// The texture's file id.
    pub file: u32,
    /// The blend.
    pub blend: OverlayBlend,
    /// Alpha (op 7) or darkening strength (op 15), `0..=1`.
    pub strength: f32,
    /// `[x0, y0, x1, y1]`, frame units, y up (`y0` the bottom).
    pub frame: [f32; 4],
    /// `[u0, v0, u1, v1]` within `0..=1`, `v0` at the top edge.
    pub uv: [f32; 4],
}

/// One layer before it is cut: its texture transform and strength.
#[derive(Clone, Copy, Debug)]
struct Layer {
    file: u32,
    blend: OverlayBlend,
    strength: f32,
    scale: f32,
    offset: [f32; 2],
}

impl WorldMapView {
    /// The overlay models for this frame, in draw order (module docs), `time`
    /// the view's seconds. Empty without the world's row.
    #[must_use]
    pub fn overlay_quads(&self, tables: &MapTables, time: f32) -> Vec<OverlayQuad> {
        let Some(wd) = tables.world(self.world()) else {
            return Vec::new();
        };
        let [cx, cy] = wd.chunk;
        if cx == 0 || cy == 0 {
            return Vec::new();
        }
        let side = f(CHUNK_SIDE);
        let span = f(cx.min(cy)) * side;
        let t = self.blend();
        let grey = t;
        let cloud_alpha = (1.0 - (t - CLOUD_FADE_START) / CLOUD_FADE_SPAN).clamp(0.0, 1.0);
        let s = span / CLOUD_DIVISOR;
        let fast = [-SCROLL_FAST * time, SCROLL_FAST * time];
        let slow = [-SCROLL_SLOW * time, SCROLL_SLOW * time];
        let layers = [
            Layer {
                file: DETAIL_FILE,
                blend: OverlayBlend::Darken,
                strength: grey,
                scale: span / DETAIL_DIVISOR,
                offset: [0.0, 0.0],
            },
            Layer {
                file: SHADOW_FILE,
                blend: OverlayBlend::Darken,
                strength: grey,
                scale: 3.0 * s,
                offset: fast,
            },
            Layer {
                file: CLOUD_FILE_0,
                blend: OverlayBlend::Alpha,
                strength: cloud_alpha,
                scale: s,
                offset: fast,
            },
            Layer {
                file: CLOUD_FILE_1,
                blend: OverlayBlend::Alpha,
                strength: cloud_alpha,
                scale: 1.5 * s,
                offset: slow,
            },
        ];
        let width = f(cx) * side;
        let extent = [width, f(cy) * side];
        let mut out = Vec::new();
        for layer in layers.iter().filter(|l| l.strength > 0.0) {
            self.cut(layer, width, extent, &mut out);
        }
        out
    }

    /// One layer's visible texture repeats as quads.
    fn cut(&self, l: &Layer, width: f32, extent: [f32; 2], out: &mut Vec<OverlayQuad>) {
        let view = self.view_rect();
        let x0 = view.x0.max(0.0);
        let y0 = view.y0.max(0.0);
        let x1 = view.x1.min(extent[0]);
        let y1 = view.y1.min(extent[1]);
        if x1 <= x0 || y1 <= y0 || l.scale <= 0.0 {
            return;
        }
        // Texture coordinate of world-map x: (x / width) · scale + offset
        // (the offset is not scaled; module docs).
        let tex = |w: f32, o: f32| w / width * l.scale + o;
        let world = |c: f32, o: f32| (c - o) / l.scale * width;
        let (tu0, tu1) = (tex(x0, l.offset[0]), tex(x1, l.offset[0]));
        let (tv0, tv1) = (tex(y0, l.offset[1]), tex(y1, l.offset[1]));
        #[allow(
            clippy::cast_possible_truncation,
            reason = "cell indices of a clamped view"
        )]
        let cells = |a: f32, b: f32| (a.floor() as i64)..(b.ceil() as i64);
        let count = cells(tu0, tu1)
            .count()
            .saturating_mul(cells(tv0, tv1).count());
        if count > MAX_CELLS {
            return;
        }
        for j in cells(tv0, tv1) {
            for i in cells(tu0, tu1) {
                #[allow(clippy::cast_precision_loss, reason = "small cell indices")]
                let (fi, fj) = (i as f32, j as f32);
                let wx0 = world(fi, l.offset[0]).max(x0);
                let wx1 = world(fi + 1.0, l.offset[0]).min(x1);
                let wy0 = world(fj, l.offset[1]).max(y0);
                let wy1 = world(fj + 1.0, l.offset[1]).min(y1);
                if wx1 <= wx0 || wy1 <= wy0 {
                    continue;
                }
                let uv = [
                    tex(wx0, l.offset[0]) - fi,
                    tex(wy0, l.offset[1]) - fj,
                    tex(wx1, l.offset[0]) - fi,
                    tex(wy1, l.offset[1]) - fj,
                ];
                let (Some(a), Some(b)) = (
                    world_map_to_frame(view, self.frame_size(), WorldMapPos { x: wx0, y: wy0 }),
                    world_map_to_frame(view, self.frame_size(), WorldMapPos { x: wx1, y: wy1 }),
                ) else {
                    continue;
                };
                out.push(OverlayQuad {
                    file: l.file,
                    blend: l.blend,
                    strength: l.strength,
                    // World-map y grows down; frame y grows up.
                    frame: [a[0], b[1], b[0], a[1]],
                    uv: uv.map(|c| c.clamp(0.0, 1.0)),
                });
            }
        }
    }
}

#[allow(clippy::cast_precision_loss, reason = "world-map units")]
fn f(v: u32) -> f32 {
    v as f32
}
