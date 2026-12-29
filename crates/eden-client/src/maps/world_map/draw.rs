//! What the world map draws for one frame: the detail chunks, the parchment and
//! satellite tiles, as quads in the frame's y-up units, from the view ([`WorldMapView`]) and
//! the exe's tables ([`MapTables`]).
//!
//! | Rule |
//! |---|
//! | Detail chunk `(x, y)` covers world-map `[512x, 512x + 512) × [512y, 512y + 512)`, 1 texel per unit, drawn while the blend `t > 0` |
//! | Satellite and parchment tiles are squares `chunkCX·512 / gridCX` from the grid's top; UVs inset half a texel |
//! | Satellite texture `(chunkCX << 6) / satCX` texels; parchment 512 (archive sizes) |
//! | The zoomed-out draw `(w)`: parchment only at `w == 1`, then the satellite at alpha `floor(w·opacity·255)`; `opacity` is the world map frame's own: 1 here, and the frame's open/close fade reaches the draws through the frame's opacity |
//! | A missing parchment cell is solid `0xff000000`; a missing satellite cell keeps an alpha-only texture |
//! | The map view's render: zoomed-in `(t^¼)` when the blend `t ≠ 0`, then zoomed-out `(1 − t)` when `t < 1` (`t = 0`: zoomed-out `(1)` alone); zoomed-in `(p)` pushes the parchment, then each loaded chunk at alpha `floor(p·opacity·k·255)`, `k = 1 − 4·fade` while the chunk fades in; `k` is [`ChunkFades`] (0.25 s from the chunk's touch), applied by the host |
//!
//! **OURS — the fog.** The satellite's alpha and the chunks' alpha grids are
//! the exploration bits, which Eden does not have yet:
//! everything is drawn as explored.

use crate::maps::transform::{WorldMapPos, world_map_to_frame};

use super::tables::MapTables;
use super::{WorldMapView, ZoneMapData};

/// A detail chunk's side, world-map units.
pub const CHUNK_SIDE: u32 = 512;
/// The parchment textures' side, texels (the archive's).
pub const PARCHMENT_TEXELS: u32 = 512;

/// Which pass a quad belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileLayer {
    /// The detail chunks.
    Detail,
    /// The parchment tiles.
    Parchment,
    /// The satellite tiles.
    Satellite,
}

/// One textured quad of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileQuad {
    /// The pass.
    pub layer: TileLayer,
    /// The texture's file id; `None`: solid black (a missing parchment).
    pub file: Option<u32>,
    /// `[x0, y0, x1, y1]`, world-map units (`y0` the top): what the fog grid
    /// is taken over.
    pub wm: [f32; 4],
    /// `[x0, y0, x1, y1]`, frame units, **y up** (`y0` the bottom).
    pub frame: [f32; 4],
    /// `[u0, v0, u1, v1]`, `v0` the texture's top row.
    pub uv: [f32; 4],
    /// Opacity `0..=1`.
    pub alpha: f32,
}

/// The per-chunk fade-in: a touch gives a chunk 0.25 s, each frame takes `dt` off it, and the
/// zoomed-in draw draws the chunk at `alpha · (1 − 4·t)` while `t > 0`. Eden's chunk starts its
/// fade the first frame it is drawn (the client's starts at the touch).
#[derive(Clone, Debug, Default)]
pub struct ChunkFades {
    left: std::collections::BTreeMap<[u32; 2], f32>,
}

impl ChunkFades {
    /// A touch's `0.25`.
    pub const SECONDS: f32 = 0.25;

    /// One frame of `dt` seconds.
    pub fn advance(&mut self, dt: f32) {
        for t in self.left.values_mut() {
            if *t > 0.0 {
                *t -= dt;
            }
        }
    }

    /// The fade factor `k` for chunk `chunk` (its first call starts it).
    pub fn factor(&mut self, chunk: [u32; 2]) -> f32 {
        let t = *self.left.entry(chunk).or_insert(Self::SECONDS);
        if t <= 0.0 { 1.0 } else { t * -4.0 + 1.0 }
    }

    /// A detail quad's chunk, from its world-map rect.
    #[must_use]
    pub fn chunk_of(q: &TileQuad) -> Option<[u32; 2]> {
        if q.layer != TileLayer::Detail {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a chunk origin: a non-negative multiple of 512"
        )]
        let cell = |v: f32| (v / f(CHUNK_SIDE)) as u32;
        Some([cell(q.wm[0]), cell(q.wm[1])])
    }
}

/// One location tag's placement and art
/// (the layers `super::icons::icon_layers`).
///
/// | Rule |
/// |---|
/// | The icon exists when the tag flags of `m` `& 2`, or for a type-2 zone with mission flag `0x10000000` in hard mode |
/// | The name label (layer 1) exists when bit 2: the mission's name string, text style `7 + (bit 1 != 0)` |
/// | Label colour `0xff00ff00` when the selected challenge mission is `m`, or `m == 0x11` with `0x345` selected; else 0 (the style's) |
/// | The label shows in detail style, hides in overview style |
/// | The tag's native size: `max(icon.w, label.w)` × `icon.h + 2·label.h`, the label's size without an icon; centred on the location |
/// | The label, then the icon, each at its native size, stacked up from the bottom and centred across: the label in the tag's bottom band, centred under the icon; the icon on the location; the top band empty (`eden_ui::game::world_map::label_rect`) |
/// | The icon's tooltip: once the icon exists and `(flags & 6) == 2` (an icon, no label), a plain text tip `0xb50` with the mission's name string on the icon, at the default placement — the icon's top-right corner, the tip's bottom-left on it |
#[derive(Clone, Debug, PartialEq)]
pub struct TagDraw {
    /// The mission.
    pub mission: u32,
    /// The icon's rect `[x0, y0, x1, y1]`, frame units, y up: centred on
    /// `world_to_frame(mission_icon_position(m))`, its native size the largest layer per axis
    /// (`max(cell − margins)` over the layers, the margins the image list's geometry row,
    /// [`super::icons::ImageGeometry`]). The hit area and the tip's owner; each layer draws at its
    /// own cell ([`Self::layer_rect`]). The label measures in the frame, which grows the tag about
    /// this centre.
    pub frame: [f32; 4],
    /// The layers, bottom first; empty when the icon does not exist.
    pub layers: Vec<super::icons::ImageToken>,
    /// The layers with no pointer over the icon: what the art cross-fade
    /// compares (`super::art_fade`), so a hover never fades.
    pub art: Vec<super::icons::ImageToken>,
    /// Enabled (view states 2, 3, 6).
    pub enabled: bool,
    /// The icon takes the pointer. It takes none for a displayed type 2, and in overview style only
    /// for a landmark (`0x10000`) or an alias (`0x08000000`), so a press on any other marker zooms
    /// the map in.
    pub hittable: bool,
    /// The name label, when it exists and the style shows it.
    pub label: Option<TagLabel>,
    /// The icon's tooltip, the name string (see the table).
    pub tip: Option<u32>,
}

impl TagDraw {
    /// `layer`'s rect (y up): its cell with its anchor on the icon's centre, so a 32-texel marker
    /// stays 32 on a 128-texel icon. The icon's frame for a list with no art.
    #[must_use]
    pub fn layer_rect(&self, layer: &super::icons::ImageToken) -> [f32; 4] {
        let [x0, y0, x1, y1] = self.frame;
        let centre = [f32::midpoint(x0, x1), f32::midpoint(y0, y1)];
        layer.rect(centre).unwrap_or(self.frame)
    }
}

/// A location tag's name label (see [`TagDraw`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagLabel {
    /// The mission's name string.
    pub name: u32,
    /// Text style 7 or 8.
    pub style: u32,
    /// The selected quest's map: drawn `0xff00ff00`.
    pub green: bool,
}

/// The label's text style without bit 1 (Header1); with it, 8 (Header2).
const LABEL_STYLE: u32 = 7;
/// The mission flags' hard-mode icon bit for type-2 zones.
const FLAG_HARD_ICON: u32 = 0x1000_0000;
/// The type whose icon hard mode keeps.
const KIND_HARD_ICON: u32 = 2;
/// The mission flag bits that keep a marker hittable in overview style:
/// landmark `0x10000`, alias `0x08000000`.
const HIT_IN_OVERVIEW: u32 = 0x0801_0000;
/// The displayed type whose icon never takes the pointer (an explorable
/// area's hard-mode vanquish banner).
const KIND_NO_HIT: u32 = 2;
/// `0x11` is green also when `0x345` is the selected mission.
const GREEN_PAIR: (u32, u32) = (0x11, 0x345);

impl WorldMapView {
    /// The tags that exist, placed, with their layers. `hover` is the frame
    /// position under the pointer (y up), for the mouse-over frames; `ctx`
    /// the tag flags' inputs (its `selected` greens a label); `name` a
    /// mission's name string; `faction` its controlling faction (the Cantha
    /// fill). In overview style every icon is its small location marker
    /// (`super::icons::IconInputs::marker`).
    #[must_use]
    #[allow(clippy::too_many_arguments, reason = "the client's inputs, each named")]
    pub fn tag_draws(
        &self,
        zones: &[ZoneMapData],
        bits: &super::icons::MissionBits,
        mission_map: u32,
        hover: Option<[f32; 2]>,
        hard: bool,
        ctx: &super::TagContext<'_>,
        name: &dyn Fn(u32) -> Option<u32>,
        faction: &dyn Fn(u32) -> u32,
    ) -> Vec<TagDraw> {
        let view = self.view_rect();
        self.tags()
            .into_iter()
            .filter_map(|tag| {
                let md = zones.get(usize::try_from(tag.mission).ok()?)?;
                let flags = super::mission_tag_flags(zones, tag.mission, ctx).unwrap_or(0);
                let icon = flags & 2 != 0
                    || (md.kind == KIND_HARD_ICON && md.flags & FLAG_HARD_ICON != 0 && hard);
                let selected = ctx.selected;
                let label = (flags & 4 != 0 && !tag.overview_style)
                    .then(|| name(tag.mission))
                    .flatten()
                    .map(|name| TagLabel {
                        name,
                        style: LABEL_STYLE.saturating_add(u32::from(flags & 2 != 0)),
                        green: selected
                            .is_some_and(|s| s == tag.mission || (tag.mission, s) == GREEN_PAIR),
                    });
                let wm = super::mission_icon_position(zones, tag.mission, mission_map)?;
                let c = world_map_to_frame(view, self.frame_size, wm)?;
                let mut inputs = super::icons::IconInputs {
                    mission: tag.mission,
                    md,
                    marker: tag.overview_style,
                    hover: false,
                    hard,
                    bits,
                    faction: faction(tag.mission),
                };
                // The icon's size: the largest `cell − margins`, per axis.
                let size = |layers: &[super::icons::ImageToken]| {
                    layers
                        .iter()
                        .filter_map(super::icons::ImageToken::extent)
                        .fold([0.0f32, 0.0], |s, e| [s[0].max(e[0]), s[1].max(e[1])])
                };
                let resting = super::icons::icon_layers(&inputs);
                let s = size(&resting);
                let frame = [
                    c[0] - s[0] * 0.5,
                    c[1] - s[1] * 0.5,
                    c[0] + s[0] * 0.5,
                    c[1] + s[1] * 0.5,
                ];
                let hittable = super::icons::displayed_type(tag.mission, md, bits) != KIND_NO_HIT
                    && (!tag.overview_style || md.flags & HIT_IN_OVERVIEW != 0);
                inputs.hover = hover.is_some_and(|p| {
                    tag.enabled
                        && hittable
                        && (frame[0]..frame[2]).contains(&p[0])
                        && (frame[1]..frame[3]).contains(&p[1])
                });
                Some(TagDraw {
                    mission: tag.mission,
                    frame,
                    layers: if icon {
                        super::icons::icon_layers(&inputs)
                    } else {
                        Vec::new()
                    },
                    art: if icon { resting } else { Vec::new() },
                    enabled: tag.enabled,
                    hittable,
                    label,
                    tip: (icon && flags & 6 == 2)
                        .then(|| name(tag.mission))
                        .flatten(),
                })
            })
            .collect()
    }
}

impl WorldMapView {
    /// World to frame: frame units, y up;
    /// `None` on an invalid view rect.
    #[must_use]
    pub fn world_to_frame(&self, p: WorldMapPos) -> Option<[f32; 2]> {
        world_map_to_frame(self.view_rect(), self.frame_size, p)
    }
}

#[allow(clippy::cast_precision_loss, reason = "world-map units")]
fn f(v: u32) -> f32 {
    v as f32
}

impl WorldMapView {
    /// This frame's tiles in draw order (module docs). Empty on an invalid
    /// view rect or a world with no table row.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "the client's two render passes, in order"
    )]
    pub fn tile_quads(&self, tables: &MapTables) -> Vec<TileQuad> {
        let Some(wd) = tables.world(self.world) else {
            return Vec::new();
        };
        let view = self.view_rect();
        let frame_wh = self.frame_size;
        let place = |x0: f32, y0: f32, x1: f32, y1: f32| -> Option<[f32; 4]> {
            let a = world_map_to_frame(view, frame_wh, WorldMapPos { x: x0, y: y0 })?;
            let b = world_map_to_frame(view, frame_wh, WorldMapPos { x: x1, y: y1 })?;
            // World-map y grows down; frame y grows up.
            Some([a[0], b[1], b[0], a[1]])
        };
        let visible =
            |r: &[f32; 4]| r[2] > 0.0 && r[0] < frame_wh[0] && r[3] > 0.0 && r[1] < frame_wh[1];
        let mut out = Vec::new();
        let t = self.blend;
        let w = 1.0 - t;
        let width = f(wd.chunk[0]) * f(CHUNK_SIDE);
        let grid = |out: &mut Vec<TileQuad>, layer: TileLayer, cells: [u32; 2], texels: u32| {
            if cells[0] == 0 {
                return;
            }
            let side = width / f(cells[0]);
            let inset = 0.5 / f(texels.max(1));
            for y in 0..cells[1] {
                for x in 0..cells[0] {
                    let file = match layer {
                        TileLayer::Parchment => tables.parchment_file(self.world, [x, y]),
                        _ => tables.satellite_file(self.world, [x, y]),
                    };
                    if layer == TileLayer::Satellite && file.is_none() {
                        continue;
                    }
                    let (x0, y0) = (f(x) * side, f(y) * side);
                    let Some(frame) = place(x0, y0, x0 + side, y0 + side) else {
                        continue;
                    };
                    if !visible(&frame) {
                        continue;
                    }
                    out.push(TileQuad {
                        layer,
                        file,
                        wm: [x0, y0, x0 + side, y0 + side],
                        frame,
                        uv: [inset, inset, 1.0 - inset, 1.0 - inset],
                        alpha: if layer == TileLayer::Satellite {
                            w
                        } else {
                            1.0
                        },
                    });
                }
            }
        };
        if t > 0.0 {
            // The zoomed-in draw `(t^¼)`: the parchment first, then the chunks.
            grid(
                &mut out,
                TileLayer::Parchment,
                wd.parchment,
                PARCHMENT_TEXELS,
            );
            let detail_alpha = t.sqrt().sqrt();
            let side = f(CHUNK_SIDE);
            let range = |lo: f32, hi: f32, n: u32| {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "clamped to the grid"
                )]
                let clamp = |v: f32| v.max(0.0).min(f(n)) as u32;
                clamp((lo / side).floor())..clamp((hi / side).ceil())
            };
            for y in range(view.y0, view.y1, wd.chunk[1]) {
                for x in range(view.x0, view.x1, wd.chunk[0]) {
                    let Some(file) = tables.chunk_file(self.world, [x, y]) else {
                        continue;
                    };
                    let (x0, y0) = (f(x) * side, f(y) * side);
                    if let Some(frame) = place(x0, y0, x0 + side, y0 + side) {
                        out.push(TileQuad {
                            layer: TileLayer::Detail,
                            file: Some(file),
                            wm: [x0, y0, x0 + side, y0 + side],
                            frame,
                            uv: [0.0, 0.0, 1.0, 1.0],
                            alpha: detail_alpha,
                        });
                    }
                }
            }
        }
        // The zoomed-out draw `(1 − t)` while `t < 1`.
        #[allow(clippy::float_cmp, reason = "the client's `w == 1.0f`")]
        if w == 1.0 {
            grid(
                &mut out,
                TileLayer::Parchment,
                wd.parchment,
                PARCHMENT_TEXELS,
            );
        }
        if w > 0.0 {
            let texels = (wd.chunk[0] << 6).checked_div(wd.satellite[0]).unwrap_or(0);
            grid(&mut out, TileLayer::Satellite, wd.satellite, texels);
        }
        out
    }
}
