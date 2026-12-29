//! Ground footprints: the boot prints a walking character leaves on soft
//! ground, as the client builds them.
//!
//! The values are the client's:
//! * **Add**: refused when the print's reach (`7 x scale`) leaves the map
//!   rect, when it is within 3 units of the previous accepted print (the
//!   last position starts at 0 and moves even when a later gate refuses),
//!   off the ground plane, or on land types 8, 12, 28 and 40. The print
//!   lives in chunk `floor(x / 3072), floor(y / 3072)`; at most 256 chunks
//!   (the oldest evicted) and 512 vertices a chunk (the oldest prints
//!   retired). No fade.
//! * **Geometry**: a quad on the ground normal `N` (default `(0, 0, -1)`),
//!   half-length `7 x scale` along the facing, half-width `3.5 x scale`
//!   along the side `N x` the facing; each corner at the ground height
//!   `- 1` (up is `-Z`). `u` picks one of four columns (one `Rand` a print:
//!   `0.25 x (Rand & 1)`, plus `0.5` for feet 0 and 1); feet 1 and 3 take
//!   their column mirrored with the side negated. `v` is the half the land
//!   variant names. The quad is cut on the terrain's 96-unit cells and
//!   their diagonal, each new vertex set on the ground, and fanned into
//!   triangles.
//! * **Vertex** (the high tier's 56-byte vertex): position, the normal,
//!   tangent `= +-half-width`, binormal `= -half-length`, both scaled by the
//!   land table's factor, and `uv`. Eden adds the style's texture-array layer
//!   and relief (64 bytes); per-agent prints are Eden's ([`FootprintStyle`]).

use std::collections::{HashMap, VecDeque};

use eden_math::v3::{add, cross, dot, normalize, scale as mul, sub};

use crate::map_content::foliage::FoliageTerrain;

/// The chunk side: a print is in chunk `floor(x / 3072)`.
const CHUNK_SIDE: f32 = 3072.0;
/// At most this many live chunks; the oldest is evicted first.
const MAX_CHUNKS: usize = 0x100;
/// At most this many vertices a chunk.
const MAX_CHUNK_VERTICES: usize = 0x200;
/// The reach a print needs inside the map rect, per unit of scale.
const REACH_PER_SCALE: f32 = 7.0;
/// The half-width per unit of scale.
const HALF_WIDTH_PER_SCALE: f32 = 3.5;
/// The half-length per unit of scale.
const HALF_LENGTH_PER_SCALE: f32 = 7.0;
/// The squared spacing below which a new print is refused (3 units).
const MIN_SPACING_SQ: f32 = 9.0;
/// Land types (the ground kind under the foot) that take no print.
const REFUSED_LAND: [u32; 4] = [8, 12, 28, 40];
/// The ground lift: a vertex sits at the ground height `- 1` (up is `-Z`).
const GROUND_LIFT: f32 = 1.0;
/// The terrain cell the print is cut on.
const CELL: f32 = 96.0;
/// `cos 45`, the diagonal planes' normal.
const DIAGONAL: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// One `u` column of the print atlas.
const U_COLUMN: f32 = 0.25;
/// The `u` offset of the kind 0 / 1 prints.
const U_LEFT: f32 = 0.5;
/// The two `v` halves.
const V_HALF: f32 = 0.5;

/// The land table, by `land >> 2`: the tangent frame's scale and the `v`
/// variant on the high tier. A land past it keeps `(1.0, 0)`.
const LAND_TABLE: [(f32, u32); 13] = [
    (0.0, 0),
    (1.0, 0),
    (1.0, 0),
    (4.0, 0),
    (4.0, 0),
    (1.0, 0),
    (0.1, 0),
    (4.0, 0),
    (1.0, 0),
    (1.0, 0),
    (2.0, 0),
    (0.15, 0),
    (4.0, 1),
];

/// The footprint: which foot, and which pair of columns
/// (`agent flags & 0x200 ? (left ? 1 : 0) : (left ? 3 : 2)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FootprintKind(pub u8);

impl FootprintKind {
    /// The `u` columns at `0.5` (kinds 0 and 1) rather than `0`.
    const fn right_half(self) -> bool {
        self.0 < 2
    }
    /// Mirrored (kinds 1 and 3): `u` reversed, the tangent negated.
    const fn mirrored(self) -> bool {
        self.0 == 1 || self.0 == 3
    }
}

/// The ground a print is laid on (the rect, the height,
/// the normal, the land type).
pub trait FootprintGround {
    /// `[min x, min y, max x, max y]`.
    fn rect(&self) -> [f32; 4];
    /// The ground height at a point.
    fn height(&self, point: [f32; 2]) -> Option<f32>;
    /// The ground normal at a point.
    fn normal(&self, point: [f32; 2]) -> Option<[f32; 3]>;
    /// The land type at a point.
    fn land_type(&self, point: [f32; 2]) -> Option<u32>;
}

impl FootprintGround for FoliageTerrain {
    fn rect(&self) -> [f32; 4] {
        let r = FoliageTerrain::rect(self);
        [r.min_x, r.min_y, r.max_x, r.max_y]
    }
    fn height(&self, point: [f32; 2]) -> Option<f32> {
        self.altitude(point)
    }
    fn normal(&self, point: [f32; 2]) -> Option<[f32; 3]> {
        self.geometry_normal(point)
    }
    fn land_type(&self, point: [f32; 2]) -> Option<u32> {
        FoliageTerrain::land_type(self, point)
    }
}

/// One footprint vertex, the client's FVF `0x135` (56 bytes).
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct FootVertex {
    /// World position.
    pub position: [f32; 3],
    /// The ground normal at the print's centre.
    pub normal: [f32; 3],
    /// `+-` the half-width, times the land factor.
    pub tangent: [f32; 3],
    /// `-` the half-length, times the land factor.
    pub binormal: [f32; 3],
    /// The print atlas coordinate.
    pub uv: [f32; 2],
    /// The style's layer in the footprint texture array
    /// ([`FootprintStyle::layer`]; 0 = the client's own print).
    pub layer: f32,
    /// The normal map's relief scale: `1` for the client's print, the depth
    /// ([`FootprintStyle::depth`]) for a generated one.
    pub strength: f32,
}

/// One walker's print style (per-agent footprints). The
/// client draws everyone with its one texture; Eden picks a texture-array
/// layer, a cell in it and a size per foot (a model's generated sole, one cell
/// per foot bone). [`FootprintStyle::CLIENT`] is the client's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootprintStyle {
    /// The layer of the footprint texture array.
    pub layer: u16,
    /// The print's `[u0, v0, u1, v1]` in that layer, toe edge at `v0`; `None`
    /// for the client's atlas (four random-paired columns, the land variant's
    /// half, kinds 1 and 3 mirrored).
    pub cell: Option<[f32; 4]>,
    /// Multipliers on the client's half-width and half-length.
    pub size: [f32; 2],
    /// The "sense of weight" (`crate::footprint_style`): the print's
    /// relief is `min(MAX_STRENGTH, land factor x scale x depth)`, and land
    /// factor 0 takes no print. `None`: the client's print, relief 1.
    pub depth: Option<f32>,
}

impl FootprintStyle {
    /// The client's print: its texture, its size.
    pub const CLIENT: Self = Self {
        layer: 0,
        cell: None,
        size: [1.0, 1.0],
        depth: None,
    };
}

/// A generated print's deepest relief (`z_max`).
pub const MAX_STRENGTH: f32 = 2.0;
/// The least land factor a generated print takes: the
/// client's 0.1 / 0.15 grounds leave an unreadable sole otherwise. Never a
/// print where the client makes none.
pub const GENERATED_FACTOR_FLOOR: f32 = 0.5;

/// `vertices` as the renderer's vertex stream: every field little-endian, in
/// declaration order (64 bytes a vertex).
#[must_use]
pub fn vertex_bytes(vertices: &[FootVertex]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vertices.len().saturating_mul(FOOT_VERTEX_BYTES));
    for v in vertices {
        let floats = v
            .position
            .iter()
            .chain(&v.normal)
            .chain(&v.tangent)
            .chain(&v.binormal)
            .chain(&v.uv)
            .chain([&v.layer, &v.strength]);
        for f in floats {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    out
}

/// [`vertex_bytes`]' stride.
pub const FOOT_VERTEX_BYTES: usize = 64;

/// One print: its vertices and its triangles (indices into them).
#[derive(Debug, Clone)]
struct Print {
    vertices: Vec<FootVertex>,
    indices: Vec<u16>,
}

/// A chunk's prints, oldest first.
#[derive(Debug, Clone, Default)]
struct Chunk {
    prints: VecDeque<Print>,
    vertices: usize,
}

/// The client's Marsaglia multiply-with-carry `Rand`.
#[derive(Debug, Clone, Copy)]
pub struct Rand {
    z: u32,
    w: u32,
}

impl Default for Rand {
    fn default() -> Self {
        Self {
            z: Self::SEED_Z,
            w: Self::SEED_W,
        }
    }
}

impl Rand {
    /// The client's own reseed values for a zero half.
    const SEED_Z: u32 = 0x159a_55e5;
    const SEED_W: u32 = 0x1f12_3bb5;

    /// The next value (`Rand`).
    #[allow(
        clippy::should_implement_trait,
        reason = "the client's Rand(): an endless generator, not an Iterator"
    )]
    pub fn next(&mut self) -> u32 {
        self.z = (self.z & 0xffff)
            .wrapping_mul(0x9069)
            .wrapping_add(self.z >> 16);
        if self.z == 0 {
            self.z = Self::SEED_Z;
        }
        self.w = (self.w & 0xffff)
            .wrapping_mul(18000)
            .wrapping_add(self.w >> 16);
        if self.w == 0 {
            self.w = Self::SEED_W;
        }
        self.w.wrapping_add(self.z.wrapping_mul(0x10000))
    }
}

/// The map's footprints.
#[derive(Debug, Clone)]
pub struct Footprints {
    chunks: HashMap<(i32, i32), Chunk>,
    /// Chunks in creation order, for the eviction.
    order: VecDeque<(i32, i32)>,
    /// The last accepted print's position (it starts at 0).
    last: [f32; 3],
    rand: Rand,
    /// Bumped whenever a print lands, so a caller re-uploads only then.
    revision: u64,
}

impl Default for Footprints {
    fn default() -> Self {
        Self {
            chunks: HashMap::new(),
            order: VecDeque::new(),
            last: [0.0; 3],
            rand: Rand {
                z: Rand::SEED_Z,
                w: Rand::SEED_W,
            },
            revision: 0,
        }
    }
}

impl Footprints {
    /// How many prints have landed since the map loaded (a change counter).
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Adds a print at the foot's `position`, for a walker standing at map point
    /// `walker` on ground plane `plane`, facing `facing`, at model scale `scale`,
    /// in `style`. Returns whether it landed.
    pub fn add(
        &mut self,
        ground: &dyn FootprintGround,
        (walker, plane): ([f32; 2], u32),
        (position, facing): ([f32; 3], [f32; 2]),
        (scale, kind, style): (f32, FootprintKind, FootprintStyle),
    ) -> bool {
        let [x0, y0, x1, y1] = ground.rect();
        let reach = scale * REACH_PER_SCALE * style.size[0].max(style.size[1]);
        let [px, py, pz] = position;
        if !(px - reach >= x0 && px + reach <= x1 && y0 <= py - reach && py + reach <= y1) {
            return false;
        }
        let spacing = sub(position, self.last);
        if dot(spacing, spacing) < MIN_SPACING_SQ {
            return false;
        }
        self.last = position;
        if plane != 0 {
            return false;
        }
        // The walker's map point answers the land and the normal; the foot's
        // point places the print.
        let land = ground.land_type(walker).unwrap_or(0);
        if REFUSED_LAND.contains(&land) {
            return false;
        }
        let (factor, variant) = usize::try_from(land >> 2)
            .ok()
            .and_then(|k| LAND_TABLE.get(k).copied())
            .unwrap_or((1.0, 0));
        let strength = match style.depth {
            None => 1.0,
            // Land factor 0 is "no print" for a generated one.
            Some(_) if factor <= 0.0 => return false,
            // The floor only lifts a print the client's gates already took
            // (refused land returned above, factor 0 just now).
            Some(depth) => (factor.max(GENERATED_FACTOR_FLOOR) * scale * depth).min(MAX_STRENGTH),
        };
        let normal = ground.normal(walker).unwrap_or([0.0, 0.0, -1.0]);
        let dir = [facing[0], facing[1], 0.0];
        let along = normalize(cross(normal, cross(dir, normal)));
        let Some(print) = self.geometry(
            ground,
            ([px, py, pz], along, normal),
            (scale, kind, variant, factor),
            (style, strength),
        ) else {
            return false;
        };
        if print.vertices.len() > MAX_CHUNK_VERTICES {
            return false;
        }
        let key = (floor_div(px, CHUNK_SIDE), floor_div(py, CHUNK_SIDE));
        if !self.chunks.contains_key(&key) {
            if self.chunks.len() >= MAX_CHUNKS
                && let Some(old) = self.order.pop_front()
            {
                self.chunks.remove(&old);
            }
            self.order.push_back(key);
        }
        let chunk = self.chunks.entry(key).or_default();
        while chunk.vertices.saturating_add(print.vertices.len()) > MAX_CHUNK_VERTICES {
            let Some(old) = chunk.prints.pop_front() else {
                break;
            };
            chunk.vertices = chunk.vertices.saturating_sub(old.vertices.len());
        }
        chunk.vertices = chunk.vertices.saturating_add(print.vertices.len());
        chunk.prints.push_back(print);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// What to draw: the prints of the 3 x 3 chunks around `centre`, as one
    /// vertex list and its triangle list.
    #[must_use]
    pub fn mesh_near(&self, centre: [f32; 2]) -> (Vec<FootVertex>, Vec<u32>) {
        let (cx, cy) = (
            floor_div(centre[0], CHUNK_SIDE),
            floor_div(centre[1], CHUNK_SIDE),
        );
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                let Some(chunk) = self
                    .chunks
                    .get(&(cx.saturating_add(dx), cy.saturating_add(dy)))
                else {
                    continue;
                };
                for print in &chunk.prints {
                    let base = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
                    vertices.extend_from_slice(&print.vertices);
                    indices.extend(
                        print
                            .indices
                            .iter()
                            .map(|&i| base.saturating_add(u32::from(i))),
                    );
                }
            }
        }
        (vertices, indices)
    }

    /// The footprint geometry for one print.
    fn geometry(
        &mut self,
        ground: &dyn FootprintGround,
        (centre, along, normal): ([f32; 3], [f32; 3], [f32; 3]),
        (scale, kind, variant, factor): (f32, FootprintKind, u32, f32),
        (style, strength): (FootprintStyle, f32),
    ) -> Option<Print> {
        let [width, long] = style.size;
        let side = mul(cross(normal, along), scale * HALF_WIDTH_PER_SCALE * width);
        let length = mul(along, scale * HALF_LENGTH_PER_SCALE * long);
        // The client's draw happens even for a styled print: one `Rand` a
        // print keeps the sequence the client's.
        let pick = f32::from(u8::from(self.rand.next() & 1 != 0)) * U_COLUMN;
        let (u0, u1, v0, v1, tangent) = if let Some([cu0, cv0, cu1, cv1]) = style.cell {
            (cu0, cu1, cv0, cv1, side)
        } else {
            let base = pick + if kind.right_half() { U_LEFT } else { 0.0 };
            let (u0, u1, tangent) = if kind.mirrored() {
                (base + U_COLUMN, base, mul(side, -1.0))
            } else {
                (base, base + U_COLUMN, side)
            };
            let (v0, v1) = if variant == 0 {
                (0.0, V_HALF)
            } else {
                (V_HALF, 1.0)
            };
            (u0, u1, v0, v1, tangent)
        };
        let layer = f32::from(style.layer);
        let frame = FootVertex {
            position: [0.0; 3],
            normal,
            tangent: mul(tangent, factor),
            binormal: mul(length, -factor),
            uv: [0.0; 2],
            layer,
            strength,
        };
        let corner = |p: [f32; 3], uv: [f32; 2]| -> Option<FootVertex> {
            Some(FootVertex {
                position: [p[0], p[1], ground.height([p[0], p[1]])? - GROUND_LIFT],
                uv,
                ..frame
            })
        };
        let quad = vec![
            corner(add(sub(centre, side), length), [u0, v0])?,
            corner(add(add(centre, side), length), [u1, v0])?,
            corner(sub(add(centre, side), length), [u1, v1])?,
            corner(sub(sub(centre, side), length), [u0, v1])?,
        ];
        let polygons = clip_to_grid(ground, quad, frame)?;
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for polygon in polygons {
            let first = u16::try_from(vertices.len()).ok()?;
            for k in 1..polygon.len().saturating_sub(1) {
                let (a, b) = (
                    u16::try_from(k).ok()?,
                    u16::try_from(k.saturating_add(1)).ok()?,
                );
                indices.extend([first, first.checked_add(a)?, first.checked_add(b)?]);
            }
            vertices.extend(polygon);
        }
        Some(Print { vertices, indices })
    }
}

/// A clip plane `n . p + d`.
type Plane = ([f32; 3], f32);

/// The quad cut on the terrain grid: under 2 cells both ways, the one diagonal
/// through its first cell corner; else every grid line it spans and the
/// diagonals across it.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "axis < 2 into [f32; 2]; map-sized cell indices, as the client's int maths"
)]
fn clip_to_grid(
    ground: &dyn FootprintGround,
    quad: Vec<FootVertex>,
    frame: FootVertex,
) -> Option<Vec<Vec<FootVertex>>> {
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for v in &quad {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(v.position[axis]);
            hi[axis] = hi[axis].max(v.position[axis]);
        }
    }
    let cell = |v: f32, up: bool| -> Option<i32> {
        let c = if up {
            (v / CELL).ceil()
        } else {
            (v / CELL).floor()
        };
        c.is_finite().then(|| {
            #[expect(clippy::cast_possible_truncation, reason = "a map-sized cell index")]
            let index = c as i32;
            index
        })
    };
    let (x0, y0) = (cell(lo[0], false)?, cell(lo[1], false)?);
    let (x1, y1) = (cell(hi[0], true)?, cell(hi[1], true)?);
    let diagonal = |k: i32| -> Plane {
        (
            [-DIAGONAL, DIAGONAL, 0.0],
            -((y0 as f32) * CELL * DIAGONAL - (k as f32) * CELL * DIAGONAL),
        )
    };
    let mut planes: Vec<Plane> = Vec::new();
    if x1 - x0 < 2 && y1 - y0 < 2 {
        planes.push(diagonal(x0));
    } else {
        planes.extend((x0..=x1).map(|i| ([1.0, 0.0, 0.0], -(i as f32) * CELL)));
        planes.extend((y0..=y1).map(|j| ([0.0, 1.0, 0.0], -(j as f32) * CELL)));
        let (dx, dy) = (x1 - x0, y1 - y0);
        planes.extend((x0 - dy..x0 - dy + dx + dy).map(diagonal));
    }
    let mut polygons = vec![quad];
    for plane in planes {
        let mut next = Vec::with_capacity(polygons.len());
        for polygon in polygons {
            match split(ground, &polygon, plane, frame) {
                Some((front, back)) => {
                    next.push(front);
                    next.push(back);
                }
                None => next.push(polygon),
            }
        }
        polygons = next;
    }
    Some(polygons)
}

/// The clip polygon: `polygon` cut by `plane` into its two sides,
/// each new vertex interpolated and re-snapped to the ground; `None` when the
/// plane does not cross it.
#[allow(
    clippy::many_single_char_names,
    reason = "n, d, a, b, t, p: the plane-clip formula's names"
)]
fn split(
    ground: &dyn FootprintGround,
    polygon: &[FootVertex],
    (n, d): Plane,
    frame: FootVertex,
) -> Option<(Vec<FootVertex>, Vec<FootVertex>)> {
    let side = |v: &FootVertex| dot(n, v.position) + d;
    let any_front = polygon.iter().any(|v| side(v) > 0.0);
    let any_back = polygon.iter().any(|v| side(v) < 0.0);
    if !(any_front && any_back) {
        return None;
    }
    let (mut front, mut back) = (Vec::new(), Vec::new());
    for (k, a) in polygon.iter().enumerate() {
        let b = polygon.get(k.saturating_add(1).checked_rem(polygon.len())?)?;
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            front.push(*a);
        }
        if sa <= 0.0 {
            back.push(*a);
        }
        if (sa > 0.0 && sb < 0.0) || (sa < 0.0 && sb > 0.0) {
            let t = sa / (sa - sb);
            let p = add(a.position, mul(sub(b.position, a.position), t));
            let uv = [
                a.uv[0] + (b.uv[0] - a.uv[0]) * t,
                a.uv[1] + (b.uv[1] - a.uv[1]) * t,
            ];
            let cut = FootVertex {
                position: [p[0], p[1], ground.height([p[0], p[1]])? - GROUND_LIFT],
                uv,
                ..frame
            };
            front.push(cut);
            back.push(cut);
        }
    }
    (front.len() >= 3 && back.len() >= 3).then_some((front, back))
}

fn floor_div(v: f32, side: f32) -> i32 {
    let c = (v / side).floor();
    if c.is_finite() {
        #[expect(clippy::cast_possible_truncation, reason = "a map-sized chunk index")]
        let index = c as i32;
        index
    } else {
        0
    }
}
