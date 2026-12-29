//! Frame content: textured geometry a frame adds as models,
//! for the map surfaces: a 16-segment disc, quads, triangle lists, each with
//! a per-pass texture transform, drawn by content layer.
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | A frame's content is per-layer append-only arrays, layer < 10; a higher layer draws on top | | |
//! | Within a layer: add order | | Assumed: the batch is submitted in that order |
//! | A material whose layers each end their own group draws one pass per layer, each pass blended by its own op | ops 7 and 14 are in neither the repeatable nor the commutative table | Assumed for the UI materials ([`Item::passes`]) |
//! | A texture transform: `uv = (U·(s·p) + U₃, V·(s·p) + V₃)` over the model's texture input `p` | texture-transform slot `3` | Assumed: the order (scale before the rows) and the input frame (centred, y-up, unit radius) are the ones under which the client's own "north-up" matrix draws the rose upright and the terrain transform reaches 4500 units at the disc rim |
//!
//! Positions are frame units (absolute, top-down); a [`Canvas`] places
//! model space (centred, y-up, one unit = the canvas side) in it, as the
//! compass's models are translated to the canvas and scaled by its side.

use egui::epaint::{Mesh, Pos2, Vertex};

use super::scale::{Rect, UiScale, Unit};
use super::{Blend, DrawList, TextureRef, skin};

/// Content layers a frame has (the client allows layers below 10).
pub const LAYERS: u8 = 10;

/// A texture-coordinate transform (texture-transform slot `3`): two basis rows and a
/// uniform scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TexTransform {
    /// Row `U`: `u = U₀·x + U₁·y + U₃` (`U₂` multiplies `z`, always 0 here).
    pub u: [f32; 4],
    /// Row `V`.
    pub v: [f32; 4],
    /// The scale applied to the input first.
    pub scale: f32,
}

impl TexTransform {
    /// The texture coordinate for texture input `p` (module docs).
    #[must_use]
    pub fn apply(&self, p: [f32; 2]) -> [f32; 2] {
        let x = p[0] * self.scale;
        let y = p[1] * self.scale;
        [
            self.u[0] * x + self.u[1] * y + self.u[3],
            self.v[0] * x + self.v[1] * y + self.v[3],
        ]
    }
}

/// Model space in frame units: centred on `centre`, y up, one model unit
/// = `side` frame units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    /// The canvas centre, absolute frame units (top-down).
    pub centre: [Unit; 2],
    /// The canvas side, frame units.
    pub side: Unit,
}

impl Canvas {
    /// The square `rect` (its width is the side; the client scales every
    /// compass model by one dimension).
    #[must_use]
    pub fn of_square(rect: Rect) -> Self {
        Self {
            centre: [rect.x + rect.w * 0.5, rect.y + rect.h * 0.5],
            side: rect.w,
        }
    }

    /// Model point (centred, y up) → absolute frame units.
    #[must_use]
    pub fn to_frame(&self, p: [f32; 2]) -> [Unit; 2] {
        [
            self.centre[0] + p[0] * self.side,
            self.centre[1] - p[1] * self.side,
        ]
    }

    /// A normalised canvas position (`u, v` in `0..1`, `v` up, the client's
    /// `CompassCanvas`) → absolute frame units.
    #[must_use]
    pub fn from_unit(&self, uv: [f32; 2]) -> [Unit; 2] {
        self.to_frame([uv[0] - 0.5, uv[1] - 0.5])
    }
}

/// Triangles in absolute frame units with a texture input per vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    /// Positions, absolute frame units.
    pub positions: Vec<[Unit; 2]>,
    /// Each vertex's texture input: the model's own coordinate a
    /// [`TexTransform`] reads, or the UV itself when a pass has none.
    pub tex_in: Vec<[f32; 2]>,
    /// Triangle list.
    pub indices: Vec<u32>,
    /// Per-vertex colours (straight RGBA, the client's diffuse); empty: the
    /// pass colour.
    pub colours: Vec<[u8; 4]>,
}

impl Geometry {
    /// Appends `other`'s triangles, coloured `colour` (one model per agent
    /// in the client; one batch here, in the same order).
    pub fn append(&mut self, other: &Self, colour: [u8; 4]) {
        let base = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
        self.positions.extend_from_slice(&other.positions);
        self.tex_in.extend_from_slice(&other.tex_in);
        self.colours
            .extend(std::iter::repeat_n(colour, other.positions.len()));
        self.indices
            .extend(other.indices.iter().map(|&i| i.saturating_add(base)));
    }

    /// A circle placed by `canvas`: a fan of `segments` triangles around the
    /// centre. The texture input is the unit circle (`(0, 0)` at the centre,
    /// radius 1 at the rim, y up).
    #[must_use]
    pub fn disc(canvas: &Canvas, centre: [f32; 2], radius: f32, segments: u16) -> Self {
        let count = segments.max(3);
        let mut disc = Self::default();
        disc.positions.push(canvas.to_frame(centre));
        disc.tex_in.push([0.0, 0.0]);
        let step = std::f32::consts::TAU / f32::from(count);
        for k in 0..count {
            let (sin, cos) = (step * f32::from(k)).sin_cos();
            disc.positions
                .push(canvas.to_frame([centre[0] + cos * radius, centre[1] + sin * radius]));
            disc.tex_in.push([cos, sin]);
        }
        let rim = u32::from(count);
        for k in 1..=rim {
            let next = if k == rim { 1 } else { k.saturating_add(1) };
            disc.indices.extend([0, k, next]);
        }
        disc
    }

    /// A quad from four corners (`[tl, tr, bl, br]`, absolute frame units)
    /// and their texture inputs, indexed `0,1,2, 2,1,3`, as the client's arrow
    /// is.
    #[must_use]
    pub fn quad(corners: [[Unit; 2]; 4], tex_in: [[f32; 2]; 4]) -> Self {
        Self {
            positions: corners.to_vec(),
            tex_in: tex_in.to_vec(),
            indices: vec![0, 1, 2, 2, 1, 3],
            colours: Vec::new(),
        }
    }

    /// The canvas square as a quad; texture input `(−1, −1)..(1, 1)`, y up.
    #[must_use]
    pub fn canvas_quad(canvas: &Canvas) -> Self {
        let corner = |x: f32, y: f32| canvas.to_frame([x * 0.5, y * 0.5]);
        Self::quad(
            [
                corner(-1.0, 1.0),
                corner(1.0, 1.0),
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
            ],
            [[-1.0, 1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]],
        )
    }

    /// A line through `points` (absolute frame units), `width` wide: one
    /// quad per segment, unjoined, as GWToolbox draws a path (a line per
    /// segment). Texture input `(0, 0)` throughout (a solid pass).
    #[must_use]
    pub fn polyline(points: &[[Unit; 2]], width: Unit) -> Self {
        let mut out = Self::default();
        let h = width * 0.5;
        for w in points.windows(2) {
            let &[a, b] = w else {
                continue;
            };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            if len.is_nan() || len <= 0.0 {
                continue;
            }
            let (nx, ny) = (-dy / len * h, dx / len * h);
            let quad = Self::quad(
                [
                    [a[0] + nx, a[1] + ny],
                    [b[0] + nx, b[1] + ny],
                    [a[0] - nx, a[1] - ny],
                    [b[0] - nx, b[1] - ny],
                ],
                [[0.0, 0.0]; 4],
            );
            let base = u32::try_from(out.positions.len()).unwrap_or(u32::MAX);
            out.positions.extend_from_slice(&quad.positions);
            out.tex_in.extend_from_slice(&quad.tex_in);
            out.indices
                .extend(quad.indices.iter().map(|&i| i.saturating_add(base)));
        }
        out
    }
}

/// One pass of a material: its texture, its transform (`None`: the
/// texture input is the UV), and the blend its op selects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    /// The texture.
    pub texture: TextureRef,
    /// Its texture transform.
    pub transform: Option<TexTransform>,
    /// The pass's blend (`Blend::from_tex_op`).
    pub blend: Blend,
    /// The model colour, straight RGBA.
    pub colour: [u8; 4],
}

/// One content item: geometry drawn once per pass, on `layer`.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The content layer (`< LAYERS`).
    pub layer: u8,
    /// The geometry.
    pub geometry: Geometry,
    /// The passes, in order: a material whose layers each end their own
    /// group (every op 7 or 14 layer does) is one pass per layer (module
    /// docs).
    pub passes: Vec<Pass>,
}

/// A frame's content for one draw: items by layer, then add order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    items: Vec<Item>,
}

impl Content {
    /// An empty list.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `item` to its layer. A layer `>= LAYERS` is refused, as the
    /// client refuses it.
    pub fn add(&mut self, item: Item) -> bool {
        if item.layer >= LAYERS || item.geometry.indices.is_empty() {
            return false;
        }
        self.items.push(item);
        true
    }

    /// The items in draw order: by layer, add order within one.
    pub fn ordered(&self) -> impl Iterator<Item = &Item> {
        let mut order: Vec<&Item> = self.items.iter().collect();
        order.sort_by_key(|item| item.layer);
        order.into_iter()
    }

    /// Every pass of every item into `out`, in [`Self::ordered`] order.
    pub fn draw(&self, out: &mut DrawList, scale: &UiScale) {
        for item in self.ordered() {
            for pass in &item.passes {
                out.push_mesh(mesh(&item.geometry, pass, scale), pass.blend);
            }
        }
    }
}

/// One pass of `g` as a device-pixel mesh.
fn mesh(g: &Geometry, pass: &Pass, scale: &UiScale) -> Mesh {
    let colour = skin::colour32(pass.colour);
    let mut mesh = Mesh::with_texture(pass.texture.texture_id());
    for (i, (&p, &t)) in g.positions.iter().zip(&g.tex_in).enumerate() {
        let d = scale.to_device(Rect::new(p[0], p[1], 0.0, 0.0));
        let [u, v] = pass.transform.map_or(t, |m| m.apply(t));
        mesh.vertices.push(Vertex {
            pos: Pos2::new(d.x, d.y),
            uv: Pos2::new(u, v),
            color: g.colours.get(i).map_or(colour, |&c| skin::colour32(c)),
        });
    }
    let n = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
    // Whole triangles only: one out-of-range index drops its triangle.
    for tri in g.indices.as_chunks::<3>().0 {
        if tri.iter().all(|&i| i < n) {
            mesh.indices.extend_from_slice(tri);
        }
    }
    mesh
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exact in f32: halves and units")]
mod tests {
    use super::*;

    /// The client's north-up rose matrix draws the art upright: the canvas
    /// top maps to the texture's top row, its right to the right column.
    #[test]
    fn north_up_transform_is_upright() {
        let m = TexTransform {
            u: [1.0, 0.0, 0.0, 0.5],
            v: [0.0, -1.0, 0.0, 0.5],
            scale: 0.5,
        };
        assert_eq!(m.apply([0.0, 1.0]), [0.5, 0.0]);
        assert_eq!(m.apply([1.0, 0.0]), [1.0, 0.5]);
        assert_eq!(m.apply([-1.0, -1.0]), [0.0, 1.0]);
    }

    #[test]
    fn layers_draw_in_order_then_add_order() {
        let canvas = Canvas {
            centre: [0.0, 0.0],
            side: 1.0,
        };
        let g = Geometry::canvas_quad(&canvas);
        let item = |layer| Item {
            layer,
            geometry: g.clone(),
            passes: Vec::new(),
        };
        let mut c = Content::new();
        assert!(c.add(item(8)));
        assert!(c.add(item(4)));
        assert!(c.add(item(5)));
        assert!(c.add(item(4)));
        assert!(!c.add(item(LAYERS)));
        let order: Vec<u8> = c.ordered().map(|i| i.layer).collect();
        assert_eq!(order, [4, 4, 5, 8]);
    }

    #[test]
    fn disc_is_a_fan() {
        let canvas = Canvas {
            centre: [10.0, 10.0],
            side: 100.0,
        };
        let g = Geometry::disc(&canvas, [0.0, 0.0], 0.406_25, 16);
        assert_eq!(g.positions.len(), 17);
        assert_eq!(g.indices.len(), 48);
        // Vertex 1 is at angle 0: right of the centre by r·side.
        assert!((g.positions[1][0] - 50.625).abs() < 1e-3);
        assert!((g.positions[1][1] - 10.0).abs() < 1e-3);
    }
}
