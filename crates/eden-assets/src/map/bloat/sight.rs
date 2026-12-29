//! The map bloat's Sight filter (base 17). Stage 1 is a 9-byte stub; the
//! whole stage-2 chunk is built from the props, the zone scatter (mips
//! 4..1) and each placed model's `0xFAB` sight solids.
//!
//! # Precision
//!
//! | step | here |
//! |---|---|
//! | the three-plane intersect, the 3x4 inverse, the model transform | `f64` with `f32` stores (`mf`: two exact products, one `f64` difference, one store) |
//! | the inside test | `((z·nz + ny·y) + nx·x) + d` in `f64`, stored; outside only when `> 0.01f` (NaN inside) |
//! | the bounds | the rows applied in `f64`, compared unrounded with the stored `f32` bound, stored |
//! | insert | each area `f32((max − min) · (max − min))`; the leaf takes it unless `area ≤ node · 0.25` (NaN pushes down) |
//! | split | `f32((a + b) · 0.5)` |
//! | the exports | verbatim `f32` bits |
//!
//! # The parser questions
//!
//! - **Minimum valid input:** the stub `"THGS"`, `u32 2`, `0xFF` (9 bytes);
//!   output at least 44 bytes (the header, three empty records but the
//!   root node, the terminator).
//! - **Maximum allocation:** one placement per prop instance and zone
//!   record, one model per distinct name, vertices `O(planes³)` per solid
//!   (the planes are capped at [`MAX_SOLID_PLANES`]), BSP nodes linear in the
//!   placements times [`MAX_DEPTH`].
//! - **Truncation, unknown version, invalid offset:** a stub that is not
//!   exact refuses ([`SightBloatError::Stub`]); an unordered box, a solid kind
//!   past 4, a solid of fewer than two planes and five or more placements on
//!   one point refuse with their own error, and so does a solid past Eden's
//!   plane cap.

use std::cmp::Ordering;
use std::collections::HashMap;

use thiserror::Error;

use super::Records;
use super::model_collision::SightSolid;
use super::props::ModelSource;
use super::scatter::ZonePlacement;
use crate::animation::merge::file_id_from_name;
use crate::map::WorldRect;

/// The version header: `"THGS"`.
const SIGNATURE: u32 = 0x5347_4854;
/// The only version.
const VERSION: u32 = 2;
/// The end-of-data tag.
const TAG_END: u8 = 0xFF;
/// Output record tags.
const TAG_NODES: u8 = 0;
/// See [`TAG_NODES`].
const TAG_PLACEMENTS: u8 = 1;
/// See [`TAG_NODES`].
const TAG_MODELS: u8 = 2;
/// Bytes of an exported placement.
const PLACEMENT_LEN: usize = 0x38;
/// A leaf splits when it holds this many and one more arrives.
const LEAF_MAX: usize = 5;
/// Eden's recursion cap (retail depth ≤ 19; five placements on one point would
/// recurse without end).
pub(super) const MAX_DEPTH: u32 = 64;
/// Eden's cap on one solid's planes: the vertex search runs `planes⁴` steps,
/// so a corrupt solid that fills its chunk would stall the bloat. The
/// largest retail solid has 125 planes.
const MAX_SOLID_PLANES: usize = 256;
/// The inside test's tolerance and the three-plane intersect's determinant floor.
const EPSILON: f32 = 0.01;
/// The 3x4 inverse's determinant floor.
const DET_MIN: f32 = 1e-8;
/// A prop instance's flag: not gathered.
const PROP_SKIP: u8 = 0x80;
/// No tag.
const NO_TAG: u32 = u32::MAX;

/// Stage-2 props framing (`props.rs`): the header, then `u8 tag, u32 size`
/// records.
const PROPS_HEADER_LEN: usize = 5;
/// Section 0: the instances.
const PROPS_INSTANCES: u8 = 0;
/// Section 4: `{u16 tag, u16 prop}` pairs.
const PROPS_TAGS: u8 = 4;
/// Bytes of a stage-2 instance before its footprint.
const PROP_RECORD_LEN: usize = 48;

/// Why the Sight chunk did not bloat.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum SightBloatError {
    /// The stub is not `"THGS"`, version 2, `0xFF`.
    #[error("the stage-1 sight stub is not THGS v2")]
    Stub,
    /// No props chunk was imported.
    #[error("sight needs the props")]
    NoProps,
    /// The stage-2 props would not walk.
    #[error("the stage-2 props are malformed")]
    Props,
    /// A solid's kind is past 4.
    #[error("a sight solid's kind {0} is unknown")]
    SolidKind(u32),
    /// A solid of fewer than two planes.
    #[error("a sight solid has fewer than two planes")]
    SolidPlanes,
    /// A solid of more than `MAX_SOLID_PLANES` planes, refused before its
    /// vertex search.
    #[error("a sight solid has {0} planes, above the {MAX_SOLID_PLANES} cap")]
    SolidTooLarge(usize),
    /// A box with `max < min`.
    #[error("a sight box is unordered")]
    Unordered,
    /// The tree passed `MAX_DEPTH`.
    #[error("the sight tree is deeper than {MAX_DEPTH}")]
    Depth,
}

/// What the filter reads besides its stub.
pub(super) struct SightInputs<'a> {
    /// The map rect.
    pub rect: WorldRect,
    /// The stage-2 props chunk the props filter wrote.
    pub props: Option<&'a [u8]>,
    /// The props path table's names.
    pub prop_names: &'a [Vec<u16>],
    /// The zone scatter's records at mips 4..1.
    pub zones: &'a [ZonePlacement],
    /// The zones path table's names.
    pub zone_names: &'a [Vec<u16>],
}

/// A model: its solids, its cached vertices, its export offset.
struct Model {
    file: Option<u32>,
    solids: Vec<SightSolid>,
    /// `None` until computed; `Some(None)`: it never places.
    #[allow(
        clippy::option_option,
        reason = "the bounds cache: not yet read, never places, or the vertices"
    )]
    vertices: Option<Option<Vec<[f32; 3]>>>,
    offset: Option<u32>,
}

/// A placement.
struct Placement {
    model: usize,
    pos: [f32; 3],
    v1: [f32; 3],
    v2: [f32; 3],
    scale: f32,
    tag: u32,
    index: Option<u32>,
}

/// A node: its children, split, box and placements.
struct Node {
    children: Option<[usize; 2]>,
    split: f32,
    bounds: [f32; 4],
    items: Vec<usize>,
    offset: u32,
}

/// An `f64` stored as `f32`.
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn st(v: f64) -> f32 {
    v as f32
}

/// `f64` of an `f32`.
fn w(v: f32) -> f64 {
    f64::from(v)
}

/// `mf(p, q, r, t) = f32(p·q − r·t)`: two exact products, one `f64`
/// difference, one store.
fn mf(p: f32, q: f32, r: f32, t: f32) -> f32 {
    st(w(p) * w(q) - w(r) * w(t))
}

/// A plane's `(nx, ny, nz, d)`.
fn plane(bits: [u32; 4]) -> [f32; 4] {
    bits.map(f32::from_bits)
}

/// The point on three planes, `None` when the determinant is within `±0.01`.
fn intersect3(a: [f32; 4], b: [f32; 4], c: [f32; 4]) -> Option<[f32; 3]> {
    let [ax, ay, az, ad] = a;
    let [bx, by, bz, bd] = b;
    let [cx, cy, cz, cd] = c;
    let m1 = mf(cz, by, cy, bz);
    let m2 = mf(cx, bz, bx, cz);
    let m3 = mf(bx, cy, cx, by);
    let det = st((w(m1) * w(ax) + w(m2) * w(ay)) + w(m3) * w(az));
    if -EPSILON < det && det < EPSILON {
        return None;
    }
    let coord = |m: f32, mb: f32, mc: f32| {
        let first = st(w(st(w(-ad) * w(m))) - w(st(w(mb) * w(bd))));
        st(w(st(w(first) - w(st(w(mc) * w(cd))))) / w(det))
    };
    Some([
        coord(m1, mf(cy, az, cz, ay), mf(bz, ay, by, az)),
        coord(m2, mf(ax, cz, cx, az), mf(bx, az, bz, ax)),
        coord(m3, mf(cx, ay, cy, ax), mf(by, ax, bx, ay)),
    ])
}

/// The model's transform: rows `r0, r1, r2`, each `(x, y, z, w)`.
fn transform(pos: [f32; 3], v1: [f32; 3], v2: [f32; 3], s: f32) -> [[f32; 4]; 3] {
    let sc = |v: f32| st(w(v) * w(s));
    [
        [
            -sc(mf(v2[2], v1[1], v2[1], v1[2])),
            sc(mf(v2[0], v1[2], v1[0], v2[2])),
            -sc(mf(v1[0], v2[1], v2[0], v1[1])),
            pos[0],
        ],
        [-sc(v1[0]), sc(v1[1]), -sc(v1[2]), pos[1]],
        [-sc(v2[0]), sc(v2[1]), -sc(v2[2]), pos[2]],
    ]
}

/// The 3x4 inverse: rows unchanged when the determinant is
/// `≤ 1e-8` (a NaN determinant proceeds).
#[allow(
    clippy::similar_names,
    reason = "the cofactors f14, f15, f19 and the rows' components"
)]
fn inverse(m: [[f32; 4]; 3]) -> [[f32; 4]; 3] {
    let [
        [r0x, r0y, r0z, r0w],
        [r1x, r1y, r1z, r1w],
        [r2x, r2y, r2z, r2w],
    ] = m;
    let a = mf(r0x, r1y, r1x, r0y);
    let b = mf(r2y, r0x, r2x, r0y);
    let c = mf(r1x, r2y, r2x, r1y);
    let det = st((w(a) * w(r2z) - w(b) * w(r1z)) + w(c) * w(r0z));
    if det <= DET_MIN {
        return m;
    }
    let f19 = mf(r2w, r0z, r2z, r0w);
    let f14 = mf(r2w, r1z, r2z, r1w);
    let f15 = mf(r1w, r0z, r1z, r0w);
    let inv = st(1.0 / w(det));
    let by = |v: f32| st(w(v) * w(inv));
    [
        [
            by(mf(r2z, r1y, r2y, r1z)),
            by(mf(r0z, r2y, r2z, r0y)),
            by(mf(r1z, r0y, r0z, r1y)),
            by(st((w(r1y) * w(f19) - w(r0y) * w(f14)) - w(r2y) * w(f15))),
        ],
        [
            by(mf(r1z, r2x, r2z, r1x)),
            by(mf(r2z, r0x, r0z, r2x)),
            by(mf(r0z, r1x, r1z, r0x)),
            by(st((w(r0x) * w(f14) - w(r1x) * w(f19)) + w(r2x) * w(f15))),
        ],
        [
            st(w(inv) * w(c)),
            st(w(-b) * w(inv)),
            st(w(inv) * w(a)),
            st(w(inv) * w(st((w(b) * w(r1w) - w(r0w) * w(c)) - w(a) * w(r2w)))),
        ],
    ]
}

/// A model's vertices (cached per model): every solid's plane-triple points
/// inside all its planes, duplicates kept; `None` when a solid has none.
#[allow(
    clippy::many_single_char_names,
    reason = "the client's plane count n, planes a, b, c, point p and distance v"
)]
fn vertices(solids: &[SightSolid]) -> Result<Option<Vec<[f32; 3]>>, SightBloatError> {
    let mut all = Vec::new();
    for solid in solids {
        if solid.planes.len() < 2 {
            return Err(SightBloatError::SolidPlanes);
        }
        if solid.planes.len() > MAX_SOLID_PLANES {
            return Err(SightBloatError::SolidTooLarge(solid.planes.len()));
        }
        let planes: Vec<[f32; 4]> = solid.planes.iter().map(|&p| plane(p)).collect();
        let n = planes.len();
        let mut found = Vec::new();
        for i in 0..n {
            for j in i.saturating_add(1)..n {
                for k in j.saturating_add(1)..n {
                    let (Some(&a), Some(&b), Some(&c)) =
                        (planes.get(i), planes.get(j), planes.get(k))
                    else {
                        continue;
                    };
                    let Some(p) = intersect3(a, b, c) else {
                        continue;
                    };
                    let inside = planes.iter().all(|q| {
                        let v = st(
                            ((w(p[2]) * w(q[2]) + w(q[1]) * w(p[1])) + w(q[0]) * w(p[0])) + w(q[3]),
                        );
                        // `> 0.01` is outside; NaN counts as inside.
                        v.partial_cmp(&EPSILON) != Some(Ordering::Greater)
                    });
                    if inside {
                        found.push(p);
                    }
                }
            }
        }
        if found.is_empty() {
            return Ok(None);
        }
        all.extend(found);
    }
    Ok(Some(all))
}

/// The box of the transformed vertices; `None` when the model never places.
fn bounds(m: &[[f32; 4]; 3], verts: &[[f32; 3]]) -> [f32; 4] {
    let [r0, r1, _] = m;
    let mut b = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for v in verts {
        let x = ((w(r0[3]) + w(r0[2]) * w(v[2])) + w(r0[1]) * w(v[1])) + w(r0[0]) * w(v[0]);
        let y = ((w(r1[0]) * w(v[0]) + w(r1[1]) * w(v[1])) + w(r1[2]) * w(v[2])) + w(r1[3]);
        if x < w(b[0]) {
            b[0] = st(x);
        }
        if x > w(b[2]) {
            b[2] = st(x);
        }
        if y < w(b[1]) {
            b[1] = st(y);
        }
        if y > w(b[3]) {
            b[3] = st(y);
        }
    }
    b
}

/// A solid kind's flags.
const fn solid_flags(kind: u32) -> Option<u32> {
    match kind {
        0 => Some(0xC),
        1 => Some(0xD),
        2 => Some(0xE),
        3 => Some(0x4),
        4 => Some(0x8),
        _ => None,
    }
}

/// The node tree, and each placement's box.
struct Tree {
    nodes: Vec<Node>,
    boxes: Vec<[f32; 4]>,
}

impl Tree {
    /// `Insert`.
    fn insert(&mut self, p: usize, n: usize, axis: u32, depth: u32) -> Result<(), SightBloatError> {
        if depth > MAX_DEPTH {
            return Err(SightBloatError::Depth);
        }
        let pb = self.boxes.get(p).copied().ok_or(SightBloatError::Depth)?;
        let node = self.nodes.get(n).ok_or(SightBloatError::Depth)?;
        let nb = node.bounds;
        let ordered = |b: [f32; 4]| b[2] >= b[0] && b[3] >= b[1];
        if !ordered(nb) || !ordered(pb) {
            return Err(SightBloatError::Unordered);
        }
        let node_area = st((w(nb[2]) - w(nb[0])) * (w(nb[3]) - w(nb[1])));
        let p_area = st((w(pb[3]) - w(pb[1])) * (w(pb[2]) - w(pb[0])));
        let full = node.children.is_some() || node.items.len() >= LEAF_MAX;
        // `node · 0.25` compared with the placement's: pushed down when
        // not `node · 0.25 < placement` (equal or NaN included).
        if full && (w(node_area) * 0.25).partial_cmp(&w(p_area)) != Some(Ordering::Less) {
            if node.children.is_none() {
                self.split(n, axis, depth)?;
            }
            return self.reinsert(p, n, axis, depth);
        }
        if let Some(node) = self.nodes.get_mut(n) {
            node.items.push(p);
        }
        Ok(())
    }

    /// `Split`: two children across `axis`, the node's
    /// placements re-inserted.
    fn split(&mut self, n: usize, axis: u32, depth: u32) -> Result<(), SightBloatError> {
        let (b, split, items) = {
            let node = self.nodes.get_mut(n).ok_or(SightBloatError::Depth)?;
            (node.bounds, node.split, std::mem::take(&mut node.items))
        };
        let [x0, y0, x1, y1] = b;
        let (c0, c1, child_split) = if axis == 1 {
            (
                [x0, y0, split, y1],
                [split, y0, x1, y1],
                st(f64::midpoint(w(y0), w(y1))),
            )
        } else {
            (
                [x0, y0, x1, split],
                [x0, split, x1, y1],
                st(f64::midpoint(w(x0), w(x1))),
            )
        };
        let first = self.nodes.len();
        for bounds in [c0, c1] {
            self.nodes.push(Node {
                children: None,
                split: child_split,
                bounds,
                items: Vec::new(),
                offset: 0,
            });
        }
        if let Some(node) = self.nodes.get_mut(n) {
            node.children = Some([first, first.saturating_add(1)]);
        }
        for q in items {
            self.reinsert(q, n, axis, depth)?;
        }
        Ok(())
    }

    /// The re-insert.
    fn reinsert(
        &mut self,
        p: usize,
        n: usize,
        axis: u32,
        depth: u32,
    ) -> Result<(), SightBloatError> {
        let pb = self.boxes.get(p).copied().ok_or(SightBloatError::Depth)?;
        let node = self.nodes.get(n).ok_or(SightBloatError::Depth)?;
        let [c0, c1] = node.children.ok_or(SightBloatError::Depth)?;
        let split = node.split;
        let (lo, hi) = if axis == 1 {
            (pb[0], pb[2])
        } else {
            (pb[1], pb[3])
        };
        let next = axis ^ 1;
        if lo < split {
            self.insert(p, c0, next, depth.saturating_add(1))?;
        }
        if hi <= split {
            return Ok(());
        }
        self.insert(p, c1, next, depth.saturating_add(1))
    }

    /// The node iterator: the node, then child 1's subtree, then child 0's.
    fn walk(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut stack = vec![0_usize];
        while let Some(n) = stack.pop() {
            order.push(n);
            if let Some([c0, c1]) = self.nodes.get(n).and_then(|node| node.children) {
                stack.push(c0);
                stack.push(c1);
            }
        }
        order
    }
}

/// The stage-2 props' instances and tags: per instance `(name index, pos,
/// A, B, scale, flags)`, and the tag pairs.
type PropRecord = (u16, [f32; 3], [f32; 3], [f32; 3], f32, u8);
/// The instances and the `{tag, prop}` pairs.
type PropsRead = (Vec<PropRecord>, Vec<(u16, u16)>);

/// Walks the stage-2 props chunk (`props.rs`'s writer).
fn props(chunk: &[u8]) -> Result<PropsRead, SightBloatError> {
    let bad = || SightBloatError::Props;
    let mut at = PROPS_HEADER_LEN;
    let mut instances = Vec::new();
    let mut tags = Vec::new();
    while let Some(&tag) = chunk.get(at) {
        let size = chunk
            .get(at.saturating_add(1)..at.saturating_add(5))
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or_else(bad)?;
        let start = at.saturating_add(5);
        let end = start
            .checked_add(usize::try_from(size).map_err(|_| bad())?)
            .ok_or_else(bad)?;
        let body = chunk.get(start..end).ok_or_else(bad)?;
        at = end;
        let u16_at = |b: &[u8], i: usize| {
            b.get(i..i.saturating_add(2))
                .and_then(|x| x.try_into().ok())
                .map(u16::from_le_bytes)
        };
        let f32_at = |b: &[u8], i: usize| {
            b.get(i..i.saturating_add(4))
                .and_then(|x| x.try_into().ok())
                .map_or_default(f32::from_le_bytes)
        };
        match tag {
            PROPS_INSTANCES => {
                let count = u16_at(body, 0).ok_or_else(bad)?;
                let mut p = 2_usize;
                for _ in 0..count {
                    let r = body
                        .get(p..p.saturating_add(PROP_RECORD_LEN))
                        .ok_or_else(bad)?;
                    let v3 = |i: usize| {
                        [
                            f32_at(r, i),
                            f32_at(r, i.saturating_add(4)),
                            f32_at(r, i.saturating_add(8)),
                        ]
                    };
                    let verts = usize::from(r.get(0x2F).copied().unwrap_or(0));
                    instances.push((
                        u16_at(r, 0).unwrap_or(0),
                        v3(0x02),
                        v3(0x0E),
                        v3(0x1A),
                        f32_at(r, 0x26),
                        r.get(0x2E).copied().unwrap_or(0),
                    ));
                    p = p
                        .saturating_add(PROP_RECORD_LEN)
                        .saturating_add(verts.saturating_mul(8));
                }
            }
            PROPS_TAGS => {
                let n = u16_at(body, 0).ok_or_else(bad)?;
                for i in 0..usize::from(n) {
                    let at = i.saturating_mul(4).saturating_add(2);
                    tags.push((
                        u16_at(body, at).ok_or_else(bad)?,
                        u16_at(body, at.saturating_add(2)).ok_or_else(bad)?,
                    ));
                }
            }
            TAG_END => break,
            _ => {}
        }
    }
    Ok((instances, tags))
}

/// A name's model key: ASCII letters folded to lower case.
fn key(name: &[u16]) -> Vec<u16> {
    name.iter()
        .map(|&u| {
            if (u16::from(b'A')..=u16::from(b'Z')).contains(&u) {
                u.wrapping_add(32)
            } else {
                u
            }
        })
        .collect()
}

/// The Sight data bloat: the stage-1 stub to the stage-2 chunk in `out`.
pub(super) fn bloat_sight(
    stub: &[u8],
    inputs: &SightInputs<'_>,
    models: &mut ModelSource<'_>,
    missing: &mut Vec<u32>,
    out: &mut Records,
) -> Result<(), SightBloatError> {
    let word = |i: usize| {
        stub.get(i..i.saturating_add(4))
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    };
    if word(0) != Some(SIGNATURE) || word(4) != Some(VERSION) || stub.get(8) != Some(&TAG_END) {
        return Err(SightBloatError::Stub);
    }
    let props_chunk = inputs.props.ok_or(SightBloatError::NoProps)?;
    let (instances, tags) = props(props_chunk)?;
    let (mut placements, mut model_list) = gather(inputs, &instances, &tags);
    load_solids(&mut model_list, models, missing)?;
    let mut tree = build_tree(inputs.rect, &placements, &mut model_list)?;
    let order = tree.walk();
    let model_bytes = store_models(&order, &tree, &placements, &mut model_list);
    let placement_bytes = store_placements(&order, &tree, &mut placements, &model_list);
    let node_bytes = store_nodes(&order, &mut tree, &placements);
    out.raw(&SIGNATURE.to_le_bytes());
    out.raw(&VERSION.to_le_bytes());
    out.record(TAG_NODES, &node_bytes);
    out.record(TAG_PLACEMENTS, &placement_bytes);
    out.record(TAG_MODELS, &model_bytes);
    out.record(TAG_END, &[]);
    Ok(())
}

/// The props and zones gathered: the models by name, the placements in order.
fn gather(
    inputs: &SightInputs<'_>,
    instances: &[PropRecord],
    tags: &[(u16, u16)],
) -> (Vec<Placement>, Vec<Model>) {
    let mut model_list: Vec<Model> = Vec::new();
    let mut by_name: HashMap<Vec<u16>, usize> = HashMap::new();
    let mut model_of = |name: Option<&Vec<u16>>, list: &mut Vec<Model>| -> usize {
        let name = name.map_or_else(Vec::new, |n| key(n));
        *by_name.entry(name.clone()).or_insert_with(|| {
            list.push(Model {
                file: file_id_from_name(&name),
                solids: Vec::new(),
                vertices: None,
                offset: None,
            });
            list.len().saturating_sub(1)
        })
    };
    // Each instance's tag, built once: a later pair for the same instance
    // wins. A lookup per instance in the pair list would cost instances times
    // pairs, up to 65,535² on a corrupt chunk.
    let mut tag_of: HashMap<u16, u32> = HashMap::with_capacity(tags.len());
    for &(t, prop) in tags {
        tag_of.insert(prop, u32::from(t));
    }
    let mut placements = Vec::new();
    for (i, &(name, pos, a, b, scale, flags)) in instances.iter().enumerate() {
        if flags & PROP_SKIP != 0 {
            continue;
        }
        let tag = u16::try_from(i)
            .ok()
            .and_then(|i| tag_of.get(&i).copied())
            .unwrap_or(NO_TAG);
        let model = model_of(inputs.prop_names.get(usize::from(name)), &mut model_list);
        placements.push(Placement {
            model,
            pos,
            v1: b,
            v2: a,
            scale,
            tag,
            index: None,
        });
    }
    for z in inputs.zones {
        let model = model_of(inputs.zone_names.get(z.name), &mut model_list);
        placements.push(Placement {
            model,
            pos: [z.x, z.y, z.z],
            v1: [0.0, 1.0, 0.0],
            v2: z.b,
            scale: z.scale,
            tag: NO_TAG,
            index: None,
        });
    }
    (placements, model_list)
}

/// The solids load, in model order.
fn load_solids(
    model_list: &mut [Model],
    models: &mut ModelSource<'_>,
    missing: &mut Vec<u32>,
) -> Result<(), SightBloatError> {
    for model in model_list {
        if let Some(id) = model.file {
            match models(id) {
                Some(c) => model.solids = c.solids,
                None => missing.push(id),
            }
            for solid in &model.solids {
                solid_flags(solid.kind).ok_or(SightBloatError::SolidKind(solid.kind))?;
            }
        }
    }
    Ok(())
}

/// The root over `rect`, then every placement with a placing model inserted in
/// order.
fn build_tree(
    rect: WorldRect,
    placements: &[Placement],
    model_list: &mut [Model],
) -> Result<Tree, SightBloatError> {
    let mut tree = Tree {
        nodes: vec![Node {
            children: None,
            split: st(f64::midpoint(w(rect.max_x), w(rect.min_x))),
            bounds: [rect.min_x, rect.min_y, rect.max_x, rect.max_y],
            items: Vec::new(),
            offset: 0,
        }],
        boxes: vec![[0.0; 4]; placements.len()],
    };
    for (p, placement) in placements.iter().enumerate() {
        let Some(model) = model_list.get_mut(placement.model) else {
            continue;
        };
        if model.solids.is_empty() {
            continue;
        }
        if model.vertices.is_none() {
            model.vertices = Some(vertices(&model.solids)?);
        }
        let Some(Some(verts)) = &model.vertices else {
            continue;
        };
        let m = transform(placement.pos, placement.v1, placement.v2, placement.scale);
        if let Some(slot) = tree.boxes.get_mut(p) {
            *slot = bounds(&m, verts);
        }
        tree.insert(p, 0, 1, 0)?;
    }
    Ok(tree)
}

/// Writes `v` at `at` (a slot reserved earlier).
fn patch(bytes: &mut [u8], at: usize, v: u32) {
    if let Some(slot) = bytes.get_mut(at..at.saturating_add(4)) {
        slot.copy_from_slice(&v.to_le_bytes());
    }
}

/// The model store (tag 2): each model once, at its first placement in the
/// walk.
fn store_models(
    order: &[usize],
    tree: &Tree,
    placements: &[Placement],
    model_list: &mut [Model],
) -> Vec<u8> {
    let mut model_bytes = Vec::new();
    for &n in order {
        for &p in tree.nodes.get(n).map_or(&[][..], |node| &node.items) {
            let Some(model) = placements
                .get(p)
                .and_then(|pl| model_list.get_mut(pl.model))
            else {
                continue;
            };
            if model.offset.is_some() {
                continue;
            }
            model.offset = Some(u32::try_from(model_bytes.len()).unwrap_or(u32::MAX));
            let count = model.solids.len();
            model_bytes.extend_from_slice(&u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
            let table = model_bytes.len();
            model_bytes.resize(table.saturating_add(count.saturating_mul(4)), 0);
            for (i, solid) in model.solids.iter().enumerate() {
                let off = u32::try_from(model_bytes.len()).unwrap_or(u32::MAX);
                patch(
                    &mut model_bytes,
                    table.saturating_add(i.saturating_mul(4)),
                    off,
                );
                let flags = solid_flags(solid.kind).unwrap_or(0) & 0xF;
                model_bytes.extend_from_slice(&flags.to_le_bytes());
                model_bytes.extend_from_slice(
                    &u32::try_from(solid.planes.len())
                        .unwrap_or(u32::MAX)
                        .to_le_bytes(),
                );
                for plane in &solid.planes {
                    for word in plane {
                        model_bytes.extend_from_slice(&word.to_le_bytes());
                    }
                }
            }
        }
    }
    model_bytes
}

/// The placement store (tag 1): each placement once, at its first node in the
/// walk, as its inverted transform; its index is `len / 0x38`.
fn store_placements(
    order: &[usize],
    tree: &Tree,
    placements: &mut [Placement],
    model_list: &[Model],
) -> Vec<u8> {
    let mut placement_bytes = Vec::new();
    for &n in order {
        for &p in tree.nodes.get(n).map_or(&[][..], |node| &node.items) {
            let Some(placement) = placements.get_mut(p) else {
                continue;
            };
            if placement.index.is_some() {
                continue;
            }
            let index = placement_bytes
                .len()
                .checked_div(PLACEMENT_LEN)
                .unwrap_or(0);
            placement.index = Some(u32::try_from(index).unwrap_or(u32::MAX));
            let offset = model_list
                .get(placement.model)
                .and_then(|m| m.offset)
                .unwrap_or(u32::MAX);
            placement_bytes.extend_from_slice(&offset.to_le_bytes());
            let m = inverse(transform(
                placement.pos,
                placement.v1,
                placement.v2,
                placement.scale,
            ));
            for row in m {
                for v in row {
                    placement_bytes.extend_from_slice(&v.to_le_bytes());
                }
            }
            placement_bytes.extend_from_slice(&placement.tag.to_le_bytes());
        }
    }
    placement_bytes
}

/// The node store (tag 0), then the child offsets patched in a second walk.
fn store_nodes(order: &[usize], tree: &mut Tree, placements: &[Placement]) -> Vec<u8> {
    let mut node_bytes = Vec::new();
    for &n in order {
        let offset = u32::try_from(node_bytes.len()).unwrap_or(u32::MAX);
        let Some(node) = tree.nodes.get_mut(n) else {
            continue;
        };
        node.offset = offset;
        node_bytes.extend_from_slice(&[0; 8]);
        node_bytes.extend_from_slice(&node.split.to_le_bytes());
        node_bytes.extend_from_slice(
            &u32::try_from(node.items.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        for &p in &node.items {
            let index = placements
                .get(p)
                .and_then(|pl| pl.index)
                .unwrap_or(u32::MAX);
            node_bytes.extend_from_slice(&index.to_le_bytes());
        }
    }
    for &n in order {
        let Some(node) = tree.nodes.get(n) else {
            continue;
        };
        let at = usize::try_from(node.offset).unwrap_or(usize::MAX);
        let children = node.children.map_or([0, 0], |[c0, c1]| {
            [c0, c1].map(|c| tree.nodes.get(c).map_or(0, |child| child.offset))
        });
        for (i, child) in children.into_iter().enumerate() {
            patch(
                &mut node_bytes,
                at.saturating_add(i.saturating_mul(4)),
                child,
            );
        }
    }
    node_bytes
}

#[cfg(test)]
mod tests;
