//! Zones (`baseId 3`): the stage-1 chunk to its stage-2 form.

//!
//! Output: the header, then tag 1 (the zone definitions, names dropped), the
//! stage-1 tag-2 record verbatim, tag 3 (each zone with its `place`
//! dequantised, its bitmap offset and cell rect; the record's size field
//! covers only the count), tag 4 (every zone's 2-bit coverage bitmap), and the
//! terminator verbatim. Each bitmap is **built**: the zone's polygon goes into
//! a BSP of its edges (shuffled with a fixed seed), and each 192-unit cell of
//! the zone's clamped bounds is classified outside / partial / inside.
//!
//! # Precision
//!
//! | step | what is computed in `f64`, and where it rounds |
//! |---|---|
//! | place | `place = q · 0.762939453125 − 25000`: `f64` multiply, `f64` subtract, one rounding to `f32` |
//! | point and segment containment, BSP node insert, split | the cross product: `rx`, `ry` each one subtraction rounded to `f32`; `rx·dy − ry·dx` in `f64`, one rounding to `f32` before the compare. Everything else rounds after each operation |
//! | the line intersect | [`eden_compat::line_math::intersect_lines_f64`] |
//! | the bitmap | `c / 192` and each `+ 192`, `x0 · 192`: rounded after each operation; `floor`/`ceil`: `f64` floor of the `f32`, rounded to `f32`, then truncated to `i32` |
//!
//! A single operation rounded once to `f32` from its exact value is the same
//! at either precision, so those are plain `f32` arithmetic here.
//!
//! # The parser questions
//!
//! - **Minimum valid input:** the 5-byte header, `01` with two `u32`s, a
//!   5-byte record, `03` with two `u32`s, a 5-byte terminator — 33 bytes.
//! - **Maximum allocation:** definitions and zones are bounded by the input
//!   they copy (a zone grows by 22 bytes); the BSPs by the edges squared per
//!   zone; the bitmaps by [`BloatLimits::max_zone_cells`] cells over the whole
//!   chunk, a quarter byte each. [`zone_coverage`]
//!   (one zone's bitmap for a caller outside the bloat) is bounded by the
//!   cell budget it is given, a quarter byte a cell.
//! - **Truncation, unknown version, invalid offset:** a short or wrong header,
//!   a missing tag 1 or 3, any read past the end, a definition payload that
//!   reaches the end, a zone of fewer than 3 vertices, a cell rect of negative
//!   extent and a split of two parallel lines are refused. There are no
//!   offsets.
//!
//! The output is not checked against the loader here: Eden's own loader parses
//! it later and reports its own errors.

use std::cmp::Ordering;

use eden_compat::client_random::ClientRandom;
use eden_compat::line_math::intersect_lines_f64;
use eden_compat::table_math::table_inv;
use thiserror::Error;

use super::{BloatLimits, Records};
use crate::map::WorldRect;

/// The chunk's signature.
const SIGNATURE: u32 = 0x5922_0320;
/// The stage-1 version byte; written back as a `u32`.
const VERSION: u8 = 10;
/// The zone definitions.
const TAG_DEFS: u8 = 1;
/// The zones.
const TAG_ZONES: u8 = 3;
/// The coverage bitmaps.
const TAG_BITMAPS: u8 = 4;
/// Bytes per layer in a definition's payload.
const DEF_LAYER_LEN: u32 = 25;
/// Bytes per model in a definition's payload.
const DEF_MODEL_LEN: u32 = 8;
/// What the tag-3 size field declares: the zone count alone.
const ZONES_DECLARED_SIZE: u32 = 4;
/// `place = q · PLACE_STEP − PLACE_OFFSET` (`25000 / 32768`).
const PLACE_STEP: f64 = 0.762_939_453_125;
/// See [`PLACE_STEP`].
const PLACE_OFFSET: f64 = 25_000.0;
/// The fewest vertices a zone may have.
const MIN_VERTICES: u32 = 3;
/// The seed of every zone's edge shuffle.
const SHUFFLE_SEED: u32 = 0;
/// An edge is split only strictly inside `(SPLIT_MIN, SPLIT_MAX)` of itself
/// (`f32` constants, widened).
const SPLIT_MIN: f32 = 0.0001;
/// See [`SPLIT_MIN`].
const SPLIT_MAX: f32 = 0.9999;
/// The midpoint factor.
const HALF: f32 = 0.5;
/// A bitmap cell's side, in world units.
const CELL: f32 = 192.0;
/// Bitmap cells per byte (2 bits each), and the row-width multiple.
const CELLS_PER_BYTE: i64 = 4;
/// What rounds a row's cell count up to [`CELLS_PER_BYTE`].
const ROW_PAD: i64 = 3;
/// Bits per cell.
const BITS_PER_CELL: u32 = 2;
/// The shift of a byte's first cell.
const FIRST_SHIFT: u32 = 6;
/// A cell the zone does not touch.
const CELL_OUTSIDE: u8 = 0;
/// A cell the zone's edge crosses.
const CELL_PARTIAL: u8 = 1;
/// A cell wholly inside the zone.
const CELL_INSIDE: u8 = 3;
/// Bytes of a `u32`.
const WORD: usize = 4;
/// Bytes of one stage-1 vertex, `f32 x, y`.
const VERTEX_LEN: usize = 8;

/// Why the zones chunk did not bloat.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum ZonesBloatError {
    /// The 5-byte header is short or not `0x59220320` with version 10.
    #[error("the zones header is not 0x59220320 / 10")]
    Header,
    /// A required tag was missing or different.
    #[error("expected zones tag {expected:#04x}, found {found:?}")]
    Tag {
        /// The tag the step requires.
        expected: u8,
        /// The byte found, or `None` at the end of the chunk.
        found: Option<u8>,
    },
    /// A read ran past the chunk.
    #[error("the zones chunk ends early")]
    Truncated,
    /// A definition's payload reaches or passes the end (the end must lie
    /// strictly past it).
    #[error("zone definition {def}'s payload reaches the end of the chunk")]
    DefPayload {
        /// The definition.
        def: u32,
    },
    /// A zone with fewer than 3 vertices.
    #[error("zone {zone} has {vertices} vertices")]
    TooFewVertices {
        /// The zone.
        zone: u32,
        /// Its vertex count.
        vertices: u32,
    },
    /// A zone with more vertices than [`BloatLimits::max_zone_vertices`].
    #[error("zone {zone} has {vertices} vertices, more than {cap}")]
    TooManyVertices {
        /// The zone.
        zone: u32,
        /// Its vertex count.
        vertices: u32,
        /// The cap.
        cap: u32,
    },
    /// A zone whose clamped cell rect has a negative extent.
    #[error("zone {zone}'s cell rect has a negative extent")]
    Extent {
        /// The zone.
        zone: u32,
    },
    /// More bitmap cells than [`BloatLimits::max_zone_cells`].
    #[error("the zones need more than {cap} bitmap cells")]
    TooManyCells {
        /// The cap.
        cap: usize,
    },
    /// A split met two parallel lines.
    #[error("a zone edge split met parallel lines")]
    ParallelSplit,
}

/// The stage-1 bytes, read forward.
struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ZonesBloatError> {
        let end = self.at.checked_add(n).ok_or(ZonesBloatError::Truncated)?;
        let taken = self
            .bytes
            .get(self.at..end)
            .ok_or(ZonesBloatError::Truncated)?;
        self.at = end;
        Ok(taken)
    }

    fn word(&mut self) -> Result<u32, ZonesBloatError> {
        let b = self.take(WORD)?;
        Ok(u32::from_le_bytes(b.try_into().unwrap_or_default()))
    }

    /// The expected-tag check: the byte is consumed before the compare.
    fn tag(&mut self, expected: u8) -> Result<(), ZonesBloatError> {
        let found = self.bytes.get(self.at).copied();
        if found.is_some() {
            self.at = self.at.saturating_add(1);
        }
        if found == Some(expected) {
            Ok(())
        } else {
            Err(ZonesBloatError::Tag { expected, found })
        }
    }

    /// The string parse: past a NUL-terminated `u16` string, or —
    /// with no NUL before the end — nowhere at all.
    fn skip_string(&mut self) {
        let mut at = self.at;
        while let Some(unit) = self.bytes.get(at..at.saturating_add(size_of::<u16>())) {
            at = at.saturating_add(size_of::<u16>());
            if unit == [0, 0] {
                self.at = at;
                return;
            }
        }
    }

    /// The chunk copy: a tag of any value, a `u32` size and that many
    /// bytes, copied as they are.
    fn copy_record(&mut self, out: &mut Records) -> Result<(), ZonesBloatError> {
        let tag = self.take(1)?;
        let size = self.word()?;
        let body = self.take(usize::try_from(size).unwrap_or(usize::MAX))?;
        out.raw(tag);
        out.raw(&size.to_le_bytes());
        out.raw(body);
        Ok(())
    }
}

/// A directed segment: start and extent.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seg {
    p: [f32; 2],
    d: [f32; 2],
}

/// A BSP node: its splitting edge and children.
#[derive(Clone, Copy, Debug)]
struct Node {
    seg: Seg,
    front: Option<usize>,
    back: Option<usize>,
}

/// An f64 value stored as `f32`.
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn store(value: f64) -> f32 {
    value as f32
}

/// The side of `q` against `nd`'s line: `rx·dy − ry·dx`, the offsets rounded to
/// `f32` first, the products and difference in `f64`.
fn cross(q: [f32; 2], nd: &Seg) -> f32 {
    let rx = f64::from(q[0] - nd.p[0]);
    let ry = f64::from(q[1] - nd.p[1]);
    store(rx * f64::from(nd.d[1]) - ry * f64::from(nd.d[0]))
}

/// The split of `s` at its parameter `t` against `nd`:
/// `(front, back)`. The piece at `s`'s start is the front one unless `s`
/// starts behind `nd` (an ordered `< 0`; a NaN keeps it in front).
fn split(s: &Seg, nd: &Seg, t: f32) -> (Seg, Seg) {
    let h = [s.d[0] * t, t * s.d[1]];
    let first = Seg { p: s.p, d: h };
    let second = Seg {
        p: [h[0] + s.p[0], s.p[1] + h[1]],
        d: [s.d[0] - h[0], s.d[1] - h[1]],
    };
    if cross(s.p, nd) < 0.0 {
        (second, first)
    } else {
        (first, second)
    }
}

/// Whether `c` sends a point to the front: `0 < c`, or a NaN.
fn in_front(c: f32) -> bool {
    !matches!(c.partial_cmp(&0.0), Some(Ordering::Less | Ordering::Equal))
}

/// One zone's BSP over its edges.
pub(super) struct Bsp {
    nodes: Vec<Node>,
}

/// One zone as the filter wrote it, for the zone scatter's import.
pub(super) struct BuiltZone {
    /// The zone-definition id.
    pub def: u32,
    /// The scatter seed byte.
    pub seed: u8,
    /// `place` as written (`f32`), before the import's float-to-int.
    pub place: f32,
    /// The polygon.
    pub vertices: Vec<[f32; 2]>,
    /// The edge BSP (the import builds the same one).
    pub bsp: Bsp,
    /// The coverage bitmap's offset in [`BuiltZones::bitmap`].
    pub mask_offset: u32,
    /// The bitmap's cell rect `x0, y0, x0 + w, y1` (192-unit cells).
    pub mask_rect: [i32; 4],
}

/// The zones chunk's stage-2 content as the scatter imports it.
pub(super) struct BuiltZones {
    /// The zones in file order.
    pub zones: Vec<BuiltZone>,
    /// Tag 4: every zone's 2-bit coverage bitmap.
    pub bitmap: Vec<u8>,
}

impl Bsp {
    fn alloc(&mut self, seg: Seg) -> usize {
        self.nodes.push(Node {
            seg,
            front: None,
            back: None,
        });
        self.nodes.len().saturating_sub(1)
    }

    /// The BSP build: the `n − 1` chained edges shuffled by a random draw
    /// seeded 0, the first as the root, the rest inserted in order, then the
    /// closing edge.
    pub(super) fn build(vertices: &[[f32; 2]]) -> Self {
        let edge = |i: usize, j: usize| {
            let (a, b) = (vertices.get(i), vertices.get(j));
            let (a, b) = (
                a.copied().unwrap_or_default(),
                b.copied().unwrap_or_default(),
            );
            Seg {
                p: a,
                d: [b[0] - a[0], b[1] - a[1]],
            }
        };
        let chained = vertices.len().saturating_sub(1);
        let mut order: Vec<usize> = (0..chained).collect();
        let mut rng = ClientRandom::new(SHUFFLE_SEED);
        let modulus = u32::try_from(chained).unwrap_or(u32::MAX).max(1);
        for i in 0..chained {
            let j = rng.next_u32().checked_rem(modulus).unwrap_or(0);
            let j = usize::try_from(j).unwrap_or(0);
            order.swap(i, j);
        }
        let mut bsp = Self { nodes: Vec::new() };
        let mut edges = order.iter().map(|&i| edge(i, i.saturating_add(1)));
        if let Some(root) = edges.next() {
            bsp.alloc(root);
        }
        for seg in edges {
            bsp.insert(seg);
        }
        bsp.insert(edge(chained, 0));
        bsp
    }

    /// The BSP node insert: an explicit LIFO stack; a segment the
    /// node's line crosses strictly inside `(0.0001, 0.9999)` is split, and
    /// each piece goes on to its child (front pushed first); otherwise its
    /// midpoint picks the side.
    fn insert(&mut self, seg: Seg) {
        let mut stack = vec![(0_usize, seg)];
        while let Some((mut node, s)) = stack.pop() {
            while let Some(&nd) = self.nodes.get(node) {
                if let Some((t, _)) = intersect_lines_f64(s.p, s.d, nd.seg.p, nd.seg.d)
                    && t > SPLIT_MIN
                    && t < SPLIT_MAX
                {
                    let (front, back) = split(&s, &nd.seg, t);
                    match nd.front {
                        None => self.link(node, true, front),
                        Some(child) => stack.push((child, front)),
                    }
                    match nd.back {
                        None => self.link(node, false, back),
                        Some(child) => stack.push((child, back)),
                    }
                    break;
                }
                let mid = [s.p[0] + HALF * s.d[0], s.d[1] * HALF + s.p[1]];
                let front = in_front(cross(mid, &nd.seg));
                if let Some(child) = if front { nd.front } else { nd.back } {
                    node = child;
                } else {
                    self.link(node, front, s);
                    break;
                }
            }
        }
    }

    /// A new node for `seg` as `node`'s front or back child.
    fn link(&mut self, node: usize, front: bool, seg: Seg) {
        let child = self.alloc(seg);
        if let Some(parent) = self.nodes.get_mut(node) {
            if front {
                parent.front = Some(child);
            } else {
                parent.back = Some(child);
            }
        }
    }

    /// The zone point test: front to a missing child is inside,
    /// back to a missing child outside.
    fn contains_point(&self, p: [f32; 2]) -> bool {
        let mut node = 0;
        while let Some(nd) = self.nodes.get(node) {
            let front = in_front(cross(p, &nd.seg));
            match if front { nd.front } else { nd.back } {
                Some(child) => node = child,
                None => return front,
            }
        }
        false
    }

    /// The zone circle test: whether the circle of radius `r`
    /// about `p` lies inside the zone. A node whose line passes nearer than
    /// `r` (squared, the foot of the perpendicular through the inverse table) needs
    /// both children and sends the circle down both; otherwise `p`'s side
    /// picks one, front to a missing child being inside and back to a
    /// missing child outside.
    pub(super) fn contains_circle(&self, p: [f32; 2], r: f32) -> bool {
        let r2 = f64::from(store(f64::from(r) * f64::from(r)));
        let mut stack = vec![0_usize];
        while let Some(mut node) = stack.pop() {
            while let Some(nd) = self.nodes.get(node) {
                let [nx, ny] = nd.seg.p.map(f64::from);
                let (dx, dy) = (f64::from(nd.seg.d[0]), f64::from(nd.seg.d[1]));
                let rx = store(f64::from(p[0]) - nx);
                let ry = store(f64::from(p[1]) - ny);
                let inv = f64::from(table_inv(store(dx * dx + dy * dy)));
                let t = f64::from(store(
                    f64::from(store(f64::from(ry) * dy + dx * f64::from(rx))) * inv,
                ));
                let wy = store(f64::from(ry) - f64::from(store(dy * t)));
                let wx = store(f64::from(rx) - f64::from(store(t * dx)));
                let (wx, wy) = (f64::from(wx), f64::from(wy));
                if f64::from(store(wx * wx + wy * wy)) < r2 {
                    let (Some(front), Some(back)) = (nd.front, nd.back) else {
                        return false;
                    };
                    stack.push(front);
                    stack.push(back);
                    break;
                }
                if in_front(cross(p, &nd.seg)) {
                    match nd.front {
                        Some(child) => node = child,
                        None => break,
                    }
                } else {
                    match nd.back {
                        Some(child) => node = child,
                        None => return false,
                    }
                }
            }
        }
        true
    }

    /// The zone segment test: `(hit, inside)` — whether any
    /// piece of `seg` reaches a missing front child, and whether none
    /// reaches a missing back child. A segment whose ends lie strictly on
    /// both sides is split; otherwise its start picks the side (on the line
    /// is back).
    fn contains_segment(&self, seg: Seg) -> Result<(bool, bool), ZonesBloatError> {
        let (mut hit, mut inside) = (false, true);
        let mut stack = vec![(0_usize, seg)];
        while let Some((mut node, s)) = stack.pop() {
            while let Some(&nd) = self.nodes.get(node) {
                let end = [s.p[0] + s.d[0], s.p[1] + s.d[1]];
                let (s0, s1) = (cross(s.p, &nd.seg), cross(end, &nd.seg));
                if (s0 < 0.0 && s1 > 0.0) || (s1 < 0.0 && s0 > 0.0) {
                    let (t, _) = intersect_lines_f64(s.p, s.d, nd.seg.p, nd.seg.d)
                        .ok_or(ZonesBloatError::ParallelSplit)?;
                    let (front, back) = split(&s, &nd.seg, t);
                    match nd.front {
                        None => hit = true,
                        Some(child) => stack.push((child, front)),
                    }
                    match nd.back {
                        None => inside = false,
                        Some(child) => stack.push((child, back)),
                    }
                    break;
                }
                let front = in_front(s0);
                if let Some(child) = if front { nd.front } else { nd.back } {
                    node = child;
                } else {
                    if front {
                        hit = true;
                    } else {
                        inside = false;
                    }
                    break;
                }
            }
        }
        Ok((hit, inside))
    }

    /// The cell at `(x, y)`: partial as soon as an edge of it both enters
    /// and leaves the zone, inside if every edge stays inside, else by its
    /// corner.
    fn classify(&self, x: f32, y: f32) -> Result<u8, ZonesBloatError> {
        let top = y + CELL;
        let edges = [
            Seg {
                p: [x, y],
                d: [CELL, 0.0],
            },
            Seg {
                p: [x, top],
                d: [CELL, 0.0],
            },
            Seg {
                p: [x, top],
                d: [0.0, -CELL],
            },
            Seg {
                p: [x + CELL, top],
                d: [0.0, -CELL],
            },
        ];
        let mut all_inside = true;
        for edge in edges {
            let (hit, inside) = self.contains_segment(edge)?;
            if hit && !inside {
                return Ok(CELL_PARTIAL);
            }
            all_inside &= inside;
        }
        Ok(if all_inside {
            CELL_INSIDE
        } else if self.contains_point([x, y]) {
            CELL_PARTIAL
        } else {
            CELL_OUTSIDE
        })
    }
}

/// An `f32` to `i32`: truncation, `i32::MIN` out of range or for a NaN.
fn truncate_to_i32(v: f32) -> i32 {
    const SPAN: f32 = 2_147_483_648.0;
    if (-SPAN..SPAN).contains(&v) {
        #[allow(clippy::cast_possible_truncation, reason = "in range")]
        let i = v as i32;
        i
    } else {
        i32::MIN
    }
}

/// `floor` of the widened `f32`, rounded to `f32`,
/// truncated.
fn floor_to_int(v: f32) -> i32 {
    truncate_to_i32(store(f64::from(v).floor()))
}

/// As [`floor_to_int`] with `ceil`.
fn ceil_to_int(v: f32) -> i32 {
    truncate_to_i32(store(f64::from(v).ceil()))
}

/// One zone's 2-bit coverage bitmap and its cell rect (`x0, y0, x0 + w, y1` in
/// 192-unit cells), built exactly as the zones bloat builds it: the polygon's
/// edge BSP, then each cell of its bounds clamped to `map` classified outside /
/// partial / inside. For a caller that classifies chunks itself
/// (`scatter::intersects` reads the result at offset 0). At most `max_cells`
/// cells (the bloat's [`BloatLimits::max_zone_cells`]).
///
/// # Errors
///
/// [`ZonesBloatError`] as the bloat refuses the zone (fewer than 3 vertices,
/// a negative extent, more than `max_cells` cells); its zone index is 0.
pub fn zone_coverage(
    vertices: &[[f32; 2]],
    map: WorldRect,
    max_cells: usize,
) -> Result<(Vec<u8>, [i32; 4]), ZonesBloatError> {
    let count = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
    if count < MIN_VERTICES {
        return Err(ZonesBloatError::TooFewVertices {
            zone: 0,
            vertices: count,
        });
    }
    let bsp = Bsp::build(vertices);
    let mut bitmap = Vec::new();
    let mut cells_left = max_cells;
    let mask = compute_bitmap(
        map,
        0,
        &bsp,
        bounds(vertices),
        &mut bitmap,
        &mut cells_left,
        max_cells,
    )?;
    Ok((bitmap, mask.rect))
}

fn bounds(vertices: &[[f32; 2]]) -> WorldRect {
    let [x, y] = vertices.first().copied().unwrap_or_default();
    let mut r = WorldRect {
        min_x: x,
        min_y: y,
        max_x: x,
        max_y: y,
    };
    for &[x, y] in vertices.iter().skip(1) {
        r.min_x = if x <= r.min_x { x } else { r.min_x };
        r.max_x = if x < r.max_x { r.max_x } else { x };
        r.max_y = if r.max_y <= y { y } else { r.max_y };
        r.min_y = if r.min_y < y { r.min_y } else { y };
    }
    r
}

/// A zone's bitmap placement: its offset in the bitmap record and its cell
/// rect `x0, y0, x0 + w, y1`.
struct Mask {
    offset: u32,
    rect: [i32; 4],
}

/// The bitmap compute: the zone's bounds clamped to the map rect,
/// in 192-unit cells, the width padded to a multiple of 4; each cell
/// classified into 2 bits, high bits first.
fn compute_bitmap(
    map: WorldRect,
    zone: u32,
    bsp: &Bsp,
    r: WorldRect,
    bitmap: &mut Vec<u8>,
    cells_left: &mut usize,
    cap: usize,
) -> Result<Mask, ZonesBloatError> {
    let cx0 = if map.min_x < r.min_x {
        r.min_x
    } else {
        map.min_x
    };
    let cy0 = if map.min_y < r.min_y {
        r.min_y
    } else {
        map.min_y
    };
    let cx1 = if r.max_x < map.max_x {
        r.max_x
    } else {
        map.max_x
    };
    let cy1 = if r.max_y < map.max_y {
        r.max_y
    } else {
        map.max_y
    };
    let (x0, y0) = (floor_to_int(cx0 / CELL), floor_to_int(cy0 / CELL));
    let (x1, y1) = (ceil_to_int(cx1 / CELL), ceil_to_int(cy1 / CELL));
    // `((x1 − x0 + 3) / 4) · 4`, the division truncating.
    let span = i64::from(x1)
        .saturating_sub(i64::from(x0))
        .saturating_add(ROW_PAD);
    let w = span
        .checked_div(CELLS_PER_BYTE)
        .unwrap_or(0)
        .saturating_mul(CELLS_PER_BYTE);
    let rows = i64::from(y1).saturating_sub(i64::from(y0));
    let x1w = i64::from(x0).saturating_add(w);
    let (Ok(x1w), true, true) = (i32::try_from(x1w), w >= 0, rows >= 0) else {
        return Err(ZonesBloatError::Extent { zone });
    };
    let cells = usize::try_from(rows.saturating_mul(w)).unwrap_or(usize::MAX);
    *cells_left = cells_left
        .checked_sub(cells)
        .ok_or(ZonesBloatError::TooManyCells { cap })?;
    let offset = u32::try_from(bitmap.len()).map_err(|_| ZonesBloatError::TooManyCells { cap })?;
    let start = bitmap.len();
    let bytes = cells
        .checked_div(usize::try_from(CELLS_PER_BYTE).unwrap_or(1))
        .unwrap_or(0);
    bitmap.resize(start.saturating_add(bytes), 0);
    #[allow(clippy::cast_precision_loss, reason = "the client's int → f32 store")]
    let (x_start, mut y) = ((x0 as f32) * CELL, (y0 as f32) * CELL);
    let (mut at, mut shift) = (start, FIRST_SHIFT);
    for _ in 0..rows {
        let mut x = x_start;
        for _ in 0..w {
            let class = bsp.classify(x, y)?;
            if let Some(byte) = bitmap.get_mut(at) {
                *byte |= class << shift;
            }
            if shift == 0 {
                at = at.saturating_add(1);
                shift = FIRST_SHIFT;
            } else {
                shift = shift.saturating_sub(BITS_PER_CELL);
            }
            x += CELL;
        }
        y += CELL;
    }
    Ok(Mask {
        offset,
        rect: [x0, y0, x1w, y1],
    })
}

/// Bloats the stage-1 zones `data` to its stage-2 form, the bitmaps clamped to
/// `map` (the `MapParameters` rect). Returns the zones and bitmaps written, for
/// the scatter.
pub(super) fn bloat_zones(
    data: &[u8],
    map: WorldRect,
    limits: &BloatLimits,
    out: &mut Records,
) -> Result<BuiltZones, ZonesBloatError> {
    let mut input = Input { bytes: data, at: 0 };
    // The version header.
    let header = input.take(WORD + 1).map_err(|_| ZonesBloatError::Header)?;
    if header.get(..WORD) != Some(&SIGNATURE.to_le_bytes()[..])
        || header.get(WORD) != Some(&VERSION)
    {
        return Err(ZonesBloatError::Header);
    }
    out.raw(&SIGNATURE.to_le_bytes());
    out.raw(&u32::from(VERSION).to_le_bytes());
    zone_defs(&mut input, out)?;
    input.copy_record(out)?;
    let built = zones(&mut input, map, limits, out)?;
    input.copy_record(out)?;
    Ok(built)
}

/// The zone definitions: each definition's id, counts and payload; its
/// name and the record's leading `u32` are dropped.
fn zone_defs(input: &mut Input<'_>, out: &mut Records) -> Result<(), ZonesBloatError> {
    input.tag(TAG_DEFS)?;
    input.take(WORD)?;
    let count = input.word()?;
    let mut payload = count.to_le_bytes().to_vec();
    for def in 0..count {
        let a = input.take(WORD)?;
        input.skip_string();
        let b = input.word()?;
        let c = input.word()?;
        let n = b
            .wrapping_mul(DEF_LAYER_LEN)
            .wrapping_add(c.wrapping_mul(DEF_MODEL_LEN));
        let n = usize::try_from(n).unwrap_or(usize::MAX);
        // Strict: a payload that ends exactly at the end is refused.
        if input.at.saturating_add(n) >= input.bytes.len() {
            return Err(ZonesBloatError::DefPayload { def });
        }
        let body = input.take(n)?;
        payload.extend_from_slice(a);
        payload.extend_from_slice(&b.to_le_bytes());
        payload.extend_from_slice(&c.to_le_bytes());
        payload.extend_from_slice(body);
    }
    out.record(TAG_DEFS, &payload);
    Ok(())
}

/// A zone's `place` from its `u16`: `f64` multiply and subtract, both exact,
/// one rounding to `f32`.
fn place(q: u16) -> f32 {
    store(f64::from(q) * PLACE_STEP - PLACE_OFFSET)
}

/// The zones bloat and the zone bitmaps.
fn zones(
    input: &mut Input<'_>,
    map: WorldRect,
    limits: &BloatLimits,
    out: &mut Records,
) -> Result<BuiltZones, ZonesBloatError> {
    input.tag(TAG_ZONES)?;
    input.take(WORD)?;
    let count = input.word()?;
    out.raw(&[TAG_ZONES]);
    out.raw(&ZONES_DECLARED_SIZE.to_le_bytes());
    out.raw(&count.to_le_bytes());
    let mut bitmap = Vec::new();
    let mut built = Vec::new();
    let mut cells_left = limits.max_zone_cells;
    for zone in 0..count {
        let def = input.take(WORD)?;
        let seed = input.take(1)?;
        let q = input.take(size_of::<u16>())?;
        let place = place(u16::from_le_bytes(q.try_into().unwrap_or_default()));
        let n = input.word()?;
        if n > limits.max_zone_vertices {
            return Err(ZonesBloatError::TooManyVertices {
                zone,
                vertices: n,
                cap: limits.max_zone_vertices,
            });
        }
        let xy = input.take(
            usize::try_from(n)
                .unwrap_or(usize::MAX)
                .saturating_mul(VERTEX_LEN),
        )?;
        if n < MIN_VERTICES {
            return Err(ZonesBloatError::TooFewVertices { zone, vertices: n });
        }
        let vertices: Vec<[f32; 2]> = xy
            .as_chunks::<VERTEX_LEN>()
            .0
            .iter()
            .map(|v| {
                let f = |at: usize| {
                    f32::from_le_bytes(
                        v.get(at..at.saturating_add(WORD))
                            .and_then(|b| b.try_into().ok())
                            .unwrap_or_default(),
                    )
                };
                [f(0), f(WORD)]
            })
            .collect();
        let bsp = Bsp::build(&vertices);
        let mask = compute_bitmap(
            map,
            zone,
            &bsp,
            bounds(&vertices),
            &mut bitmap,
            &mut cells_left,
            limits.max_zone_cells,
        )?;
        out.raw(def);
        out.raw(seed);
        out.raw(&place.to_le_bytes());
        out.raw(&n.to_le_bytes());
        out.raw(xy);
        out.raw(&mask.offset.to_le_bytes());
        for v in mask.rect {
            out.raw(&v.to_le_bytes());
        }
        built.push(BuiltZone {
            def: u32::from_le_bytes(def.try_into().unwrap_or_default()),
            seed: seed.first().copied().unwrap_or_default(),
            place,
            vertices,
            bsp,
            mask_offset: mask.offset,
            mask_rect: mask.rect,
        });
    }
    out.record(TAG_BITMAPS, &bitmap);
    Ok(BuiltZones {
        zones: built,
        bitmap,
    })
}

#[cfg(test)]
pub(super) mod tests;
