//! The compass frame: its canvas and its content models, drawn from a per-frame
//! [`CompassModel`] the host builds with `eden_client::maps::compass`.
//!
//! - Default rect `779,0 245×269 tr` ([`HUD_RECT`]).
//! - Canvas `{0, h − side, h/1.1, h}` with `side = min(w, h/1.1)`, in the client's y-up frame
//!   space: the **top** `side` of the frame.
//! - Layer 4: the terrain disc, a 16-gon of radius `0.40625`, opaque, sampling the terrain image
//!   through its transform ([`CompassModel::terrain`]); opaque black without one: the black disc
//!   without terrain data is OURS (the client always has a buffer).
//! - Layer 5: the rose, one canvas quad, three passes 143016 / 143015 / 143017.
//! - 143015 (the N/E/S/W letters) turns with the view; 143016 (bezel) and 143017 (sphere) stay
//!   north-up.
//! - Layer 8: the facing arrow, vertices `(±16, 20.5)`, `(±16, −11.5)`, rows `U`, `V` from the raw
//!   facing.
//! - Clicks: inside the disc the compass takes them: the frame takes a press in the disc
//!   (`r² < 0.16503906`) or on a shown hero-command button ([`Control::hit_test`]); every other
//!   point reaches the world.
//! - The hero-command buttons (`eden_client::maps::compass::flags`): the background 256680 over the
//!   frame's square on layer 4, the four flag buttons on layer 5 and the cancel on layer 2, cells
//!   of 256681; under the disc and the rose within their layers: the background is upright, the
//!   whole image, over `side × side`, `side = min(w, h/1.1)`.
//! - Flag icons: cells of 256682 at the slot's canvas point on layer 8, side `min(w, h)·32/256`.
//! - With `EdenPref::CompassFlagRow` on the compass shows none of these buttons: Eden's row under
//!   it takes their place (`super::hero_flags`): **OURS**; off, the client's.
//! - Input: presses, releases and moves queue as [`CompassInput`] for the host (`crate`'s caller
//!   owns the flagging rules): OURS.
//! - The pathing map ([`CompassModel::pathing`], `eden_client::maps::compass::pathing`): on layer 4
//!   over the disc, under the dots; shadow, fill, the upper planes' borders (GWToolbox's minimap
//!   `PmapRenderer`): **OURS** (a GWToolbox mod).

use eden_client::maps::canvas::{
    PING_DOT, PING_DOT_SCALE, PING_RING, PingDraw, RibbonMesh, STROKE_OP, STROKE_RGB,
    STROKE_TEXTURE,
};
use eden_client::maps::compass::flags::{
    BUTTON_BACKGROUND, BUTTON_SHEET, ButtonCell, ButtonHit, FLAG_ICON_SCALE, FLAG_SHEET, FlagDraw,
    button_at, button_rect, button_uv, flag_uv,
};
use eden_client::maps::compass::{
    CompassCanvas, FacingArrow, ROSE_LAYERS, ROSE_NORTH_UP, RoseTransform,
};
use eden_client::maps::dots::{
    DOT_HALF, DOT_OP, DOT_TEXTURE, DOT_V, Dot, RING_COLOUR, RING_MODEL_HALF, RING_OP, RING_SCALE,
    RING_TEXTURE, STYLE_ALT, TargetRing,
};
use eden_client::maps::overlay::{SurfaceFill, SurfaceLine};
use eden_client::maps::pathing_overlay::draw::PathingDraw;

use super::content::{Canvas, Content, Geometry, Item, Pass, TexTransform};
use super::layout::frame_flags;
use super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect,
    Resources, TextureRef, Tree, UiScale, UiSound, Unit,
};

/// The compass's HUD window: `779,0 245×269`, locked `tr`, at 1024 × 768.
pub const HUD_RECT: Rect = Rect::new(779.0, 0.0, 245.0, 269.0);
/// The width the default rect is measured against (`[GmView]` `DefSize`).
const LAYOUT_WIDTH: Unit = 1024.0;
/// Height over width.
pub const ASPECT: f32 = 1.1;
/// The terrain disc's radius in canvas units (`COMPASS_RIM`).
pub const DISC_RADIUS: f32 = 0.406_25;
/// The rose bezel's (143016) lowest visible edge below the canvas centre, canvas sides: the art's
/// last opaque row, 110 units below the centre of a 244.5-unit canvas, `115 / 256`.
pub const BEZEL_BOTTOM: f32 = 115.0 / 256.0;

/// Where the bezel's bottom is in `frame`'s parent: the canvas's centre x
/// and the bezel's lowest y ([`BEZEL_BOTTOM`]), top-down.
#[must_use]
pub fn bezel_bottom(frame: Rect) -> [Unit; 2] {
    let c = canvas_of(canvas_rect(frame));
    [c.centre[0], c.centre[1] + c.side * BEZEL_BOTTOM]
}

/// The disc's segment count.
pub const DISC_SEGMENTS: u16 = eden_client::maps::compass::pathing::DISC_SEGMENTS;
/// The disc's colour, `0xFF000000`.
const DISC_COLOUR: [u8; 4] = [0, 0, 0, 0xff];

/// Content layers.
pub mod layer {
    /// Strokes, the terrain disc, dots, the target ring.
    pub const MAP: u8 = 4;
    /// The rose.
    pub const ROSE: u8 = 5;
    /// Pings, flags, the quest locator, the facing arrow.
    pub const OVERLAY: u8 = 8;
    /// The hero-command cancel button.
    pub const BUTTON_CANCEL: u8 = 2;
    /// Markers; the quest effect over everything else.
    pub const MARKERS: u8 = 9;
}

/// What the compass draws this frame. Positions are the client's
/// normalised canvas (`u, v` in `0..1`, `v` up).
#[derive(Clone, Debug, PartialEq)]
pub struct CompassModel {
    /// The rose's slot 0: `rose_transform(basis)`.
    pub rose: RoseTransform,
    /// The facing arrow, when shown.
    pub arrow: Option<FacingArrow>,
    /// The terrain disc's texture (the host registers each refill) and its
    /// transform (`eden_client::maps::compass::terrain`); `None`: the opaque
    /// black disc.
    pub terrain: Option<(TextureRef, TexTransform)>,
    /// The agent dots in draw order (`eden_client::maps::dots::gather`).
    pub dots: Vec<Dot>,
    /// The agent appearance rules' markers in place of the dots, as
    /// triangles on the normalised canvas, cut at the disc
    /// (`eden_client::maps::compass::markers`). **OURS** (a GWToolbox mod).
    pub markers: eden_client::maps::compass::symbols::Triangles,
    /// The target ring.
    pub ring: Option<TargetRing>,
    /// Others' strokes (`eden_client::maps::canvas`), canvas units.
    pub ribbons: RibbonMesh,
    /// Live pings.
    pub pings: Vec<PingDraw>,
    /// The hero-command buttons' cells, while hero commands exist and the client's buttons are
    /// chosen (`EdenPref::CompassFlagRow` off).
    pub buttons: Option<Vec<ButtonCell>>,
    /// The placed flags: slot, cell on `FLAG_SHEET` and canvas position.
    pub flags: Vec<FlagDraw>,
    /// (**OURS**, `EdenPref::HeroFlagNumbers`): heroes
    /// 4–7 wear their own number ([`super::flag_numbers`]), not hero 1's.
    pub numbered_flags: bool,
    /// Map-mod lines (`eden_client::maps::overlay::on_compass`, the
    /// quest path): normalised canvas points, already cut at the disc.
    /// **OURS** (a GWToolbox mod; the client draws none).
    pub lines: Vec<SurfaceLine>,
    /// Map-mod fills (`eden_client::maps::overlay::fills_on_compass`, the
    /// playbooks' filled drawings): triangles on the normalised canvas, cut
    /// to the disc, drawn under the lines. **OURS** (a GWToolbox mod).
    pub fills: Vec<SurfaceFill>,
    /// The quest locator.
    pub locator: Option<eden_client::maps::compass::locator::QuestLocator>,
    /// The stars on the locator after its point was set.
    pub quest_effect: Option<eden_client::maps::compass::quest_effect::QuestEffect>,
    /// The pathing map, cut at the disc (**OURS**, off by default), and its
    /// ground's ramp image when the height gradient is on.
    pub pathing: Option<(PathingDraw, Option<TextureRef>)>,
    /// The Vanquish overlay, cut at the disc: its static layer with the fog
    /// image, then its markers (**OURS**, off by default; drawn under the
    /// pathing map).
    pub vanquish: Option<(PathingDraw, Option<TextureRef>, PathingDraw)>,
    /// GWToolbox's minimap symbols (quest stars, edge
    /// arrows, north arrow) as triangles on the normalised canvas, cut at
    /// the disc (`eden_client::maps::compass::symbols::on_compass`). **OURS** (a
    /// GWToolbox layer; off by default).
    pub symbols: eden_client::maps::compass::symbols::Triangles,
    /// The disc's colour without terrain (RGBA;
    /// `None`: opaque black). GWToolbox's minimap "Background"
    /// (`color_mapbackground`) where the pathing map replaces the terrain.
    pub disc_colour: Option<[u8; 4]>,
}

impl Default for CompassModel {
    fn default() -> Self {
        Self {
            rose: ROSE_NORTH_UP,
            arrow: None,
            terrain: None,
            dots: Vec::new(),
            markers: eden_client::maps::compass::symbols::Triangles::default(),
            ring: None,
            ribbons: RibbonMesh::default(),
            pings: Vec::new(),
            buttons: None,
            flags: Vec::new(),
            numbered_flags: false,
            lines: Vec::new(),
            fills: Vec::new(),
            locator: None,
            quest_effect: None,
            pathing: None,
            vanquish: None,
            symbols: eden_client::maps::compass::symbols::Triangles::default(),
            disc_colour: None,
        }
    }
}

/// A mouse event on the compass, frame-local (top-down) units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CompassInput {
    /// A button went down.
    Down {
        /// The button's number (0 the primary).
        button: u32,
        /// Where.
        pos: [Unit; 2],
        /// The second press of a double click.
        double: bool,
    },
    /// A button went up.
    Up {
        /// The button's number.
        button: u32,
        /// Where.
        pos: [Unit; 2],
        /// Over the frame.
        inside: bool,
    },
    /// The pointer moved (held or not).
    Move([Unit; 2]),
    /// The pointer left the frame.
    Leave,
}

/// The normalised point (`pos / size − 0.5`, y up from the frame's bottom) of a frame-local,
/// top-down point; `size` the frame's size.
#[must_use]
#[allow(clippy::similar_names, reason = "`side` is derived from `size`")]
pub fn ai_point(local: [Unit; 2], size: [Unit; 2]) -> [f32; 2] {
    let side = size[0].min(size[1] / ASPECT).max(1.0);
    [local[0] / side - 0.5, (size[1] - local[1]) / side - 0.5]
}

/// The normalised canvas point (`u, v`, `v` up) of a frame-local, top-down
/// point; `size` the frame's size.
#[must_use]
#[allow(clippy::similar_names, reason = "`side` is derived from `size`")]
pub fn canvas_point(local: [Unit; 2], size: [Unit; 2]) -> CompassCanvas {
    let c = canvas_of(canvas_rect(Rect::new(0.0, 0.0, size[0], size[1])));
    let side = c.side.max(1.0);
    CompassCanvas {
        u: (local[0] - c.centre[0]) / side + 0.5,
        v: (c.centre[1] - local[1]) / side + 0.5,
    }
}

/// The hero-command art: the background, the buttons and the flag icons.
fn ai_items(model: &CompassModel, frame: Rect, canvas: &Canvas, res: &mut Resources) -> Vec<Item> {
    let mut items = Vec::new();
    let side = frame.w.min(frame.h / ASPECT);
    let bottom = frame.y + frame.h;
    // A y-up rect from the frame's bottom-left → a top-down quad.
    let quad = |[x0, y0, x1, y1]: [f32; 4], uv: [f32; 4]| {
        let (l, r, t, b) = (frame.x + x0, frame.x + x1, bottom - y1, bottom - y0);
        Geometry::quad(
            [[l, t], [r, t], [l, b], [r, b]],
            [
                [uv[0], uv[1]],
                [uv[2], uv[1]],
                [uv[0], uv[3]],
                [uv[2], uv[3]],
            ],
        )
    };
    let pass = |texture: TextureRef| Pass {
        texture,
        transform: None,
        blend: Blend::Alpha,
        colour: [0xff; 4],
    };
    if let Some(cells) = &model.buttons {
        if let Some((texture, _)) = res.image(BUTTON_BACKGROUND) {
            items.push(Item {
                layer: layer::MAP,
                geometry: quad([0.0, 0.0, side, side], [0.0, 0.0, 1.0, 1.0]),
                passes: vec![pass(texture)],
            });
        }
        if let Some((texture, _)) = res.image(BUTTON_SHEET) {
            for c in cells {
                let layer = match c.button {
                    ButtonHit::Cancel => layer::BUTTON_CANCEL,
                    ButtonHit::Flag(_) => layer::ROSE,
                };
                items.push(Item {
                    layer,
                    geometry: quad(button_rect(c.button, side), button_uv(c.cell)),
                    passes: vec![pass(texture)],
                });
            }
        }
    }
    if !model.flags.is_empty()
        && let Some((texture, _)) = res.image(FLAG_SHEET)
    {
        let half = canvas.side * FLAG_ICON_SCALE * 0.5;
        for f in &model.flags {
            let own = (model.numbered_flags && f.slot >= 4)
                .then(|| res.numbered_flag(f.slot, f.cell >= 4))
                .flatten();
            let (tex, uv) = own.map_or((texture, flag_uv(f.cell)), |(t, _)| {
                (t, [0.0, 0.0, 1.0, 1.0])
            });
            items.push(Item {
                layer: layer::OVERLAY,
                geometry: sprite(canvas, f.pos, half, uv),
                passes: vec![pass(tex)],
            });
        }
    }
    items
}

/// The canvas for a frame rect, top-down: `x0 = 0`,
/// width `h/1.1`, height `side`, at the frame's top.
#[must_use]
pub fn canvas_rect(frame: Rect) -> Rect {
    let side = frame.w.min(frame.h / ASPECT);
    Rect::new(frame.x, frame.y, frame.h / ASPECT, side)
}

/// The model space of `canvas` (its side the smaller dimension, as the
/// models scale by `min(w, h)`).
#[must_use]
pub fn canvas_of(canvas: Rect) -> Canvas {
    Canvas {
        centre: [canvas.x + canvas.w * 0.5, canvas.y + canvas.h * 0.5],
        side: canvas.w.min(canvas.h),
    }
}

fn tex(t: RoseTransform) -> TexTransform {
    TexTransform {
        u: t.u,
        v: t.v,
        scale: t.scale,
    }
}

/// The frame's content for `model` in `frame` (absolute frame units).
/// Textures that fail to load drop their pass.
pub fn content(model: &CompassModel, frame: Rect, scale: &UiScale, res: &mut Resources) -> Content {
    let canvas = canvas_of(canvas_rect(frame));
    let mut out = Content::new();
    // The hero-command models are added first, then the others: within a layer the buttons are
    // under the disc and the rose. Its flag icons keep their place on layer 8.
    let (flag_icons, buttons): (Vec<Item>, Vec<Item>) = ai_items(model, frame, &canvas, res)
        .into_iter()
        .partition(|item| item.layer == layer::OVERLAY);
    for item in buttons {
        out.add(item);
    }
    out.add(Item {
        layer: layer::MAP,
        geometry: Geometry::disc(&canvas, [0.0, 0.0], DISC_RADIUS, DISC_SEGMENTS),
        passes: vec![if let Some((texture, transform)) = model.terrain {
            Pass {
                texture,
                transform: Some(transform),
                blend: Blend::Opaque,
                colour: [0xff; 4],
            }
        } else {
            let colour = model.disc_colour.unwrap_or(DISC_COLOUR);
            Pass {
                texture: res.white(),
                transform: None,
                blend: if colour[3] == u8::MAX {
                    Blend::Opaque
                } else {
                    Blend::Alpha
                },
                colour,
            }
        }],
    });
    if let Some((fixed, image, live)) = &model.vanquish {
        let at = |q: [f32; 2]| canvas.from_unit(q);
        for item in super::pathing::items(fixed, layer::MAP, &at, *image, res) {
            out.add(item);
        }
        for item in super::pathing::items(live, layer::MAP, &at, None, res) {
            out.add(item);
        }
    }
    if let Some((p, ramp)) = &model.pathing {
        for item in super::pathing::items(p, layer::MAP, &|q| canvas.from_unit(q), *ramp, res) {
            out.add(item);
        }
    }
    for item in dot_items(model, &canvas, res) {
        out.add(item);
    }
    for item in canvas_items(model, &canvas, scale, res) {
        out.add(item);
    }
    let slots = [tex(model.rose), tex(ROSE_NORTH_UP)];
    let passes = ROSE_LAYERS
        .iter()
        .filter_map(|layer| {
            Some(Pass {
                texture: res.image(layer.file)?.0,
                transform: Some(*slots.get(layer.slot)?),
                blend: Blend::from_tex_op(layer.tex_op)?,
                colour: [0xff; 4],
            })
        })
        .collect();
    out.add(Item {
        layer: layer::ROSE,
        geometry: Geometry::canvas_quad(&canvas),
        passes,
    });
    // Over the rose: the flags, the quest locator, the facing arrow.
    for item in flag_icons {
        out.add(item);
    }
    let locator = model.locator.as_ref();
    if let Some(item) = locator.and_then(|l| locator_item(l, &canvas, res)) {
        out.add(item);
    }
    if let Some(item) = model.arrow.and_then(|a| arrow_item(&a, &canvas, res)) {
        out.add(item);
    }
    for item in effect_items(model, &canvas, res) {
        out.add(item);
    }
    out
}

/// An axis-aligned quad of half-size `half` (frame units) at canvas `pos`,
/// UVs `uv` = `[u0, v0, u1, v1]` (`v0` at the top).
fn sprite(canvas: &Canvas, pos: CompassCanvas, half: Unit, uv: [f32; 4]) -> Geometry {
    let [x, y] = canvas.from_unit([pos.u, pos.v]);
    Geometry::quad(
        [
            [x - half, y - half],
            [x + half, y - half],
            [x - half, y + half],
            [x + half, y + half],
        ],
        [
            [uv[0], uv[1]],
            [uv[2], uv[1]],
            [uv[0], uv[3]],
            [uv[2], uv[3]],
        ],
    )
}

/// `0xAARRGGBB` → straight RGBA bytes.
fn rgba(argb: u32) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a]
}

/// Layer 4's dots (one batch, in gather order) and the target ring.
fn dot_items(model: &CompassModel, canvas: &Canvas, res: &mut Resources) -> Vec<Item> {
    let half = canvas.side * DOT_HALF;
    let u0 = |style: u32| if style & STYLE_ALT != 0 { 0.5 } else { 0.0 };
    let mut items = Vec::new();
    // The appearance markers, where the dots draw (vertex colours).
    let markers = &model.markers;
    if !markers.positions.is_empty() {
        let count = u32::try_from(markers.positions.len()).unwrap_or(0);
        items.push(Item {
            layer: layer::MAP,
            geometry: Geometry {
                positions: markers
                    .positions
                    .iter()
                    .map(|&p| canvas.from_unit(p))
                    .collect(),
                tex_in: vec![[0.0, 0.0]; markers.positions.len()],
                indices: (0..count).collect(),
                colours: markers.colours.iter().map(|&c| rgba(c)).collect(),
            },
            passes: vec![Pass {
                texture: res.white(),
                transform: None,
                blend: Blend::Alpha,
                colour: [0xff; 4],
            }],
        });
    }
    if !model.dots.is_empty()
        && let (Some((texture, _)), Some(blend)) =
            (res.image(DOT_TEXTURE), Blend::from_tex_op(DOT_OP))
    {
        let mut geometry = Geometry::default();
        for d in &model.dots {
            let u = u0(d.style);
            geometry.append(
                &sprite(canvas, d.pos, half, [u, 0.0, u + 0.5, DOT_V]),
                rgba(d.colour),
            );
        }
        items.push(Item {
            layer: layer::MAP,
            geometry,
            passes: vec![Pass {
                texture,
                transform: None,
                blend,
                colour: [0xff; 4],
            }],
        });
    }
    if let (Some(ring), Some((texture, _)), Some(blend)) = (
        model.ring,
        res.image(RING_TEXTURE),
        Blend::from_tex_op(RING_OP),
    ) {
        let u = u0(ring.style);
        items.push(Item {
            layer: layer::MAP,
            geometry: sprite(
                canvas,
                ring.pos,
                half * RING_SCALE * RING_MODEL_HALF,
                [u, 0.0, u + 0.5, 0.5],
            ),
            passes: vec![Pass {
                texture,
                transform: None,
                blend,
                // The ring model's own colour (yellow).
                colour: rgba(RING_COLOUR),
            }],
        });
    }
    items
}

/// The quest locator as one rotated quad: the sheet's left half
/// (the marker) or right half (the arrow), `rotate(angle, (0, 0,
/// −1))` about its centre, white at its alpha.
fn locator_item(
    l: &eden_client::maps::compass::locator::QuestLocator,
    canvas: &Canvas,
    res: &mut Resources,
) -> Option<Item> {
    use eden_client::maps::compass::locator::{LOCATOR_OP, LOCATOR_TEXTURE};
    let (texture, _) = res.image(LOCATOR_TEXTURE)?;
    let blend = Blend::from_tex_op(LOCATOR_OP)?;
    let u = if l.arrow { 0.5 } else { 0.0 };
    // About −z: clockwise in the canvas's v-up space.
    let (sin, cos) = (-l.angle).sin_cos();
    let h = l.half;
    let corner = |x: f32, y: f32| {
        canvas.from_unit([l.pos.u + x * cos - y * sin, l.pos.v + x * sin + y * cos])
    };
    let geometry = Geometry::quad(
        [corner(-h, h), corner(h, h), corner(-h, -h), corner(h, -h)],
        [[u, 0.0], [u + 0.5, 0.0], [u, 1.0], [u + 0.5, 1.0]],
    );
    Some(Item {
        layer: layer::OVERLAY,
        geometry,
        passes: vec![Pass {
            texture,
            transform: None,
            blend,
            colour: [0xff, 0xff, 0xff, l.alpha],
        }],
    })
}

/// The quest effect's stars centred on the locator, over the whole compass
/// and not cut at its frame.
fn effect_items(model: &CompassModel, canvas: &Canvas, res: &mut Resources) -> Vec<Item> {
    use eden_client::maps::compass::quest_effect::{EFFECT_OP, EFFECT_RGB, EFFECT_TEXTURE};
    let (Some(effect), Some(at)) = (model.quest_effect, model.locator) else {
        return Vec::new();
    };
    let (Some((texture, _)), Some(blend)) =
        (res.image(EFFECT_TEXTURE), Blend::from_tex_op(EFFECT_OP))
    else {
        return Vec::new();
    };
    let [x, y] = canvas.from_unit([at.pos.u, at.pos.v]);
    let [red, green, blue] = EFFECT_RGB;
    effect
        .stars()
        .into_iter()
        .map(|star| {
            // Clockwise on the screen; frame units are top-down.
            let (sin, cos) = star.angle.sin_cos();
            let h = star.half;
            let corner = |cx: f32, cy: f32| [x + cx * cos - cy * sin, y + cx * sin + cy * cos];
            Item {
                layer: layer::MARKERS,
                geometry: Geometry::quad(
                    [corner(-h, -h), corner(h, -h), corner(-h, h), corner(h, h)],
                    [[0.0, 1.0], [1.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
                ),
                passes: vec![Pass {
                    texture,
                    transform: None,
                    blend,
                    colour: [red, green, blue, effect.alpha()],
                }],
            }
        })
        .collect()
}

/// Others' strokes on layer 4 — drawn **after** the terrain disc — and the pings on layer 8, ring
/// then dot. The strokes are drawn over the disc, as retail shows.
#[expect(
    clippy::too_many_lines,
    reason = "one block per compass layer, in draw order"
)]
fn canvas_items(
    model: &CompassModel,
    canvas: &Canvas,
    scale: &UiScale,
    res: &mut Resources,
) -> Vec<Item> {
    let mut items = Vec::new();
    let model_of =
        |p: [f32; 2]| canvas.to_frame([p[0] / canvas.side - 0.5, p[1] / canvas.side - 0.5]);
    let mesh = &model.ribbons;
    if !mesh.indices.is_empty()
        && let (Some((texture, _)), Some(blend)) =
            (res.image(STROKE_TEXTURE), Blend::from_tex_op(STROKE_OP))
    {
        let [cr, cg, cb] = STROKE_RGB;
        items.push(Item {
            layer: layer::MAP,
            geometry: Geometry {
                positions: mesh.positions.iter().map(|&p| model_of(p)).collect(),
                tex_in: mesh.uvs.clone(),
                indices: mesh.indices.clone(),
                colours: mesh.alpha.iter().map(|&a| [cr, cg, cb, a]).collect(),
            },
            passes: vec![Pass {
                texture,
                transform: None,
                blend,
                colour: [0xff; 4],
            }],
        });
    }
    // Map-mod fills under their lines (GWToolbox's playbook triangles).
    for fill in &model.fills {
        let count = u32::try_from(fill.triangles.len()).unwrap_or(0);
        items.push(Item {
            layer: layer::MAP,
            geometry: Geometry {
                positions: fill
                    .triangles
                    .iter()
                    .map(|&p| canvas.from_unit(p))
                    .collect(),
                tex_in: vec![[0.0, 0.0]; fill.triangles.len()],
                indices: (0..count).collect(),
                colours: Vec::new(),
            },
            passes: vec![Pass {
                texture: res.white(),
                transform: None,
                blend: Blend::Alpha,
                colour: rgba(fill.rgba),
            }],
        });
    }
    // Map-mod lines over the strokes, under the pings (OURS: GWToolbox's
    // minimap custom lines draw over its own terrain).
    for line in &model.lines {
        let points: Vec<[Unit; 2]> = line.points.iter().map(|&p| canvas.from_unit(p)).collect();
        items.push(Item {
            layer: layer::MAP,
            geometry: Geometry::polyline(&points, scale.at_least_a_pixel(line.width_px)),
            passes: vec![Pass {
                texture: res.white(),
                transform: None,
                blend: Blend::Alpha,
                colour: rgba(line.rgba),
            }],
        });
    }
    // The symbols over the lines, under the pings
    // (GWToolbox draws them after its custom lines and pings; Assumed order
    // against the client's pings).
    let symbols = &model.symbols;
    if !symbols.positions.is_empty() {
        let count = u32::try_from(symbols.positions.len()).unwrap_or(0);
        items.push(Item {
            layer: layer::OVERLAY,
            geometry: Geometry {
                positions: symbols
                    .positions
                    .iter()
                    .map(|&p| canvas.from_unit(p))
                    .collect(),
                tex_in: vec![[0.0, 0.0]; symbols.positions.len()],
                indices: (0..count).collect(),
                colours: symbols.colours.iter().map(|&c| rgba(c)).collect(),
            },
            passes: vec![Pass {
                texture: res.white(),
                transform: None,
                blend: Blend::Alpha,
                colour: [0xff; 4],
            }],
        });
    }
    let byte = |a: f32| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=255"
        )]
        let b = (a.clamp(0.0, 1.0) * 255.0).floor() as u8;
        b
    };
    let Some(blend) = Blend::from_tex_op(STROKE_OP) else {
        return items;
    };
    let diameter = 2.0 * DISC_RADIUS;
    for p in &model.pings {
        let [red, green, blue, _] = rgba(p.colour);
        let at = [p.at[0] / canvas.side - 0.5, p.at[1] / canvas.side - 0.5];
        if let Some((texture, _)) = res.image(PING_RING) {
            // The ring texture centred on the unclamped ping, one texture
            // across the disc's diameter at scale 1.
            let ring = [
                p.ring_at[0] / canvas.side - 0.5,
                p.ring_at[1] / canvas.side - 0.5,
            ];
            let k = p.ring_scale / diameter;
            items.push(Item {
                layer: layer::OVERLAY,
                geometry: Geometry::disc(canvas, [0.0, 0.0], DISC_RADIUS, DISC_SEGMENTS),
                passes: vec![Pass {
                    texture,
                    transform: Some(TexTransform {
                        u: [1.0, 0.0, 0.0, 0.5 - ring[0] * k],
                        v: [0.0, -1.0, 0.0, 0.5 + ring[1] * k],
                        scale: DISC_RADIUS * k,
                    }),
                    blend,
                    colour: [red, green, blue, byte(p.ring_alpha)],
                }],
            });
        }
        if let Some((texture, _)) = res.image(PING_DOT) {
            let half = PING_DOT_SCALE * 0.5;
            let [x, y] = canvas.to_frame(at);
            items.push(Item {
                layer: layer::OVERLAY,
                geometry: Geometry::quad(
                    [
                        [x - half, y - half],
                        [x + half, y - half],
                        [x - half, y + half],
                        [x + half, y + half],
                    ],
                    [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
                ),
                passes: vec![Pass {
                    texture,
                    transform: None,
                    blend,
                    colour: [red, green, blue, byte(p.dot_alpha)],
                }],
            });
        }
    }
    items
}

/// The facing arrow: the client's four vertices through
/// rows `U`, `V` and the scale, at the agent's canvas position.
fn arrow_item(a: &FacingArrow, canvas: &Canvas, res: &mut Resources) -> Option<Item> {
    use eden_client::maps::compass::{ARROW_UVS, ARROW_VERTICES};
    let pos = a.position?;
    let at = canvas.from_unit([pos.u, pos.v]);
    let corner = |[x, y]: [f32; 2]| {
        let dx = (a.u[0] * x + a.u[1] * y) * a.scale;
        let dy = (a.v[0] * x + a.v[1] * y) * a.scale;
        // Frame units are top-down; the arrow's are y-up.
        [at[0] + dx, at[1] - dy]
    };
    let texture = res.image(a.texture)?.0;
    Some(Item {
        layer: layer::OVERLAY,
        geometry: Geometry::quad(ARROW_VERTICES.map(corner), ARROW_UVS),
        passes: vec![Pass {
            texture,
            transform: None,
            blend: Blend::Alpha,
            colour: [0xff; 4],
        }],
    })
}

/// The compass frame's control.
#[derive(Debug, Default)]
pub struct CompassFrame {
    model: CompassModel,
    /// Events since the host last took them.
    inputs: Vec<CompassInput>,
    /// The pointer between presses, frame-local.
    pointer: Option<[Unit; 2]>,
    /// Sounds the tree has not taken yet.
    sounds: Vec<UiSound>,
}

impl Control for CompassFrame {
    fn kind(&self) -> &'static str {
        "compass"
    }

    /// The height held at [`ASPECT`] × the width, the longer side cut to it.
    fn size_query(&self, [w, h]: [Unit; 2]) -> Option<[Unit; 2]> {
        Some(if h < w * ASPECT {
            [h / ASPECT, h]
        } else {
            [w, w * ASPECT]
        })
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        content(&self.model, view.rect, view.scale, res).draw(out, view.scale);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            // A move only where the pointer moved: the tree re-sends the capture's position ahead
            // of every input (the release too), and a stand-still release taken as a move made the
            // click's third knot — a stroke where the client pings. Assumed: the client sees a move
            // only when the pointer moves, with no stand-still repeat.
            FrameEvent::Drag(abs) => {
                let pos = [abs[0] - view.rect.x, abs[1] - view.rect.y];
                if self.pointer != Some(pos) {
                    self.pointer = Some(pos);
                    self.inputs.push(CompassInput::Move(pos));
                }
            }
            FrameEvent::Leave => self.inputs.push(CompassInput::Leave),
            _ => {}
        }
        None
    }

    fn button(&mut self, _view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        let button = u32::try_from(ev.button.index()).unwrap_or(0);
        // The press's point is where the pointer is (a move to it in the
        // same frame came before the press).
        self.pointer = Some(ev.pos);
        self.inputs.push(if ev.pressed {
            CompassInput::Down {
                button,
                pos: ev.pos,
                double: ev.double,
            }
        } else {
            CompassInput::Up {
                button,
                pos: ev.pos,
                inside: ev.inside,
            }
        });
        None
    }

    /// The hover between presses (the tree sends moves only to a capture).
    fn advance(&mut self, view: &FrameView<'_>, _dt: f32) -> Option<Notify> {
        let p = view
            .pointer
            .map(|p| [p[0] - view.rect.x, p[1] - view.rect.y]);
        if p != self.pointer {
            self.pointer = p;
            if let Some(pos) = p {
                self.inputs.push(CompassInput::Move(pos));
            }
        }
        None
    }

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }

    /// The disc, and the shown buttons.
    fn hit_test(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        let c = canvas_point(local, size);
        let (u, v) = (c.u - 0.5, c.v - 0.5);
        u * u + v * v < DISC_RADIUS * DISC_RADIUS
            || (self.model.buttons.is_some() && button_at(ai_point(local, size)).is_some())
    }
}

/// The open compass.
#[derive(Debug)]
pub struct Compass {
    /// Its frame.
    pub frame: FrameId,
}

impl Compass {
    /// Opens the compass at its HUD rect under the root, kept to the
    /// top-right corner; it takes the mouse where [`Control::hit_test`]
    /// says (module docs).
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let rect = Rect::new(
            screen.w - (LAYOUT_WIDTH - HUD_RECT.x),
            HUD_RECT.y,
            HUD_RECT.w,
            HUD_RECT.h,
        );
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(rect, Box::new(CompassFrame::default())),
            frame_flags::RIGHT | frame_flags::TOP,
        );
        tree.set_identity(frame, None, Some("Compass"));
        // Its saved row, `0x07`.
        tree.set_hud_key(frame, super::layout::hud::COMPASS);
        Self { frame }
    }

    /// The mouse events since the last call.
    pub fn take_inputs(&self, tree: &mut Tree) -> Vec<CompassInput> {
        tree.control_mut::<CompassFrame>(self.frame)
            .map_or_default(|c| std::mem::take(&mut c.inputs))
    }

    /// Whether the frame is still this compass's (a tree rebuilt under it
    /// may have reused the id).
    pub fn is_live(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<CompassFrame>(self.frame).is_some()
    }

    /// This frame's model.
    pub fn set_model(&self, tree: &mut Tree, model: CompassModel) {
        if let Some(c) = tree.control_mut::<CompassFrame>(self.frame) {
            c.model = model;
        }
    }

    /// Plays `sound` with the next frame.
    pub fn play(&self, tree: &mut Tree, sound: UiSound) {
        if let Some(c) = tree.control_mut::<CompassFrame>(self.frame) {
            c.sounds.push(sound);
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quest arrow at the disc's rim lies under the bezel's ring.
    /// **Fails if** the locator is drawn before the rose.
    #[test]
    fn the_quest_locator_is_over_the_rose() {
        use eden_client::maps::compass::locator::{LOCATOR_TEXTURE, QuestLocator};
        let mut res = crate::game::test_support::resources();
        for file_id in [LOCATOR_TEXTURE]
            .into_iter()
            .chain(ROSE_LAYERS.iter().map(|l| l.file))
        {
            res.insert_image(eden_client::ui_art::UiImage {
                file_id,
                width: 1,
                height: 1,
                rgba: std::sync::Arc::from(vec![0xff_u8; 4]),
            });
        }
        let (locator, _) = res.image(LOCATOR_TEXTURE).expect("the sheet");
        let model = CompassModel {
            locator: Some(QuestLocator {
                pos: CompassCanvas { u: 0.406, v: 0.0 },
                half: 0.05,
                angle: 0.0,
                alpha: 0xff,
                arrow: true,
            }),
            ..CompassModel::default()
        };
        let scale = UiScale::new(
            crate::game::ScaleInputs::desktop(crate::game::UiScaleLevel::Normal),
            &crate::game::test_support::heights(),
            [1280, 800],
        );
        let content = content(&model, Rect::new(0.0, 0.0, 245.0, 269.0), &scale, &mut res);
        let order: Vec<&Item> = content.ordered().collect();
        let arrow = order
            .iter()
            .position(|i| i.passes.iter().any(|p| p.texture == locator));
        let rose = order
            .iter()
            .position(|i| i.layer == layer::ROSE && !i.passes.is_empty());
        assert!(rose.is_some() && arrow > rose, "{rose:?} {arrow:?}");
    }

    /// The target ring is drawn in the ring model's yellow,
    /// not white. **Fails if** the ring pass goes back to a white tint.
    #[test]
    fn the_target_ring_is_yellow() {
        let mut res = crate::game::test_support::resources();
        res.insert_image(eden_client::ui_art::UiImage {
            file_id: RING_TEXTURE,
            width: 1,
            height: 1,
            rgba: std::sync::Arc::from(vec![0xff_u8; 4]),
        });
        let model = CompassModel {
            ring: Some(TargetRing {
                pos: CompassCanvas { u: 0.5, v: 0.5 },
                style: 0,
            }),
            ..CompassModel::default()
        };
        let canvas = Canvas {
            centre: [100.0, 100.0],
            side: 200.0,
        };
        let items = dot_items(&model, &canvas, &mut res);
        let colours: Vec<[u8; 4]> = items
            .iter()
            .flat_map(|i| i.passes.iter().map(|p| p.colour))
            .collect();
        assert_eq!(colours, [[0xff, 0xff, 0x00, 0xff]]);
    }

    /// A map-mod line is at least one device pixel wide at the Small
    /// interface size, where a frame unit is less. **Fails if** it is drawn
    /// one unit wide.
    #[test]
    fn a_line_is_never_thinner_than_a_pixel() {
        let mut res = crate::game::test_support::resources();
        let scale = UiScale::new(
            crate::game::ScaleInputs::desktop(crate::game::UiScaleLevel::Small),
            &crate::game::test_support::heights(),
            [1600, 1200],
        );
        assert!(scale.px_per_unit < 1.0);
        let model = CompassModel {
            lines: vec![SurfaceLine {
                points: vec![[0.25, 0.5], [0.75, 0.5]],
                width_px: 1.0,
                rgba: 0xFF12_3456,
            }],
            ..CompassModel::default()
        };
        let canvas = Canvas {
            centre: [100.0, 100.0],
            side: 200.0,
        };
        let items = canvas_items(&model, &canvas, &scale, &mut res);
        let line = items
            .iter()
            .find(|i| {
                i.passes
                    .iter()
                    .any(|p| p.colour == [0x12, 0x34, 0x56, 0xff])
            })
            .unwrap();
        let ys = line.geometry.positions.iter().map(|p| p[1]);
        let thick = ys.clone().fold(f32::MIN, f32::max) - ys.fold(f32::MAX, f32::min);
        assert!((thick * scale.px_per_unit - 1.0).abs() < 1e-3, "{thick}");
    }

    #[test]
    fn canvas_is_the_top_square_under_the_aspect() {
        let c = canvas_rect(Rect::new(10.0, 0.0, 245.0, 269.5));
        assert!((c.w - 245.0).abs() < 1e-3);
        assert!((c.h - 245.0).abs() < 1e-3);
        assert!((c.y - 0.0).abs() < 1e-6);
    }

    /// Slot 0 (the rotating one) is the letters' (143015); the bezel and the
    /// sphere keep north-up.
    #[test]
    fn only_the_first_rose_slot_rotates() {
        let rotating: Vec<u32> = ROSE_LAYERS
            .iter()
            .filter(|l| l.slot == 0)
            .map(|l| l.file)
            .collect();
        assert_eq!(rotating, [143_015]);
    }
}
