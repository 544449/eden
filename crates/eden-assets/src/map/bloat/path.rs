//! Path (`baseId 8`): the map's path filter → the path data bloat → the
//! client bloat. The
//! stage-1 chunk carries only the start points and the server's checksum;
//! the client **rebuilds** the pathing planes from the terrain and the props
//! and the obstacle grid from the zone scatter.
//!
//! # Precision
//!
//! | routine | where it rounds |
//! |---|---|
//! | start points | float-to-int ([`IntensityRounding`]), integer `/ 4` toward zero, `* 4`, then `f32` and `f64`: exact |
//! | the segment builder | `f32`s widened to `f64`; `dx`, `dy` one `f64` subtraction each |
//! | the checksum | integer (zlib CRC-32) |
//!
//! The sub-modules carry their own tables.
//!
//! # The parser questions
//!
//! - **Minimum valid input:** the 9-byte header, tag 7 with one start point,
//!   tag 14 with its checksum and pad byte, the terminator — 27 bytes; the
//!   start point must flood at least one boundary segment.
//! - **Maximum allocation:** the start points are bounded by the input
//!   (`u16` count, 8 bytes each); everything else by the terrain and props
//!   the earlier filters accepted: two flood triangles per terrain cell plus
//!   a ring, the segments (a pool of twice the plane's), the trapezoids and
//!   nodes they create, and at most [`BloatLimits::max_obstacle_cells`]
//!   obstacle cells and circle copies. The client caps none of it.
//! - **Truncation, unknown version, invalid offset:** a short or wrong header,
//!   the fast-save sequence word (Eden's: the Path parser refuses it, so the
//!   output would not read back), a missing tag 7, 14 or `0xFF`, and a truncated start list are refused
//!   (the client copies from a null pointer on the last); every client
//!   assert the build can reach is a typed error. There are no offsets.

use thiserror::Error;

use super::props::PropsPath;
use super::{BloatLimits, IntensityRounding, Records};
use crate::map::WorldRect;
use crate::map::path::FAST_SAVE_SEQUENCE;

mod bsp;
mod builder;
mod flood;
mod obstacles;

pub(super) use obstacles::Placement;

/// No portal on a segment or trapezoid side.
pub(super) const NO_PORTAL: u16 = u16::MAX;
/// The stage-1 header's magic.
const MAGIC: u32 = 0xEEFE_704C;
/// The header's version byte, written back as a `u32`.
const VERSION: u8 = 12;
/// Bytes of the stage-1 header: magic, version, sequence.
const HEADER_LEN: usize = 9;
/// Bytes of the magic.
const MAGIC_LEN: usize = 4;
/// The version byte's offset; the sequence follows it.
const VERSION_AT: usize = 4;
/// The sequence's offset.
const SEQUENCE_AT: usize = 5;
/// Bytes of a `u16` count.
const COUNT_LEN: usize = 2;
/// Bytes of an `f32` or `u32`.
const WORD_LEN: usize = 4;
/// Bytes of the plane count word.
const PLANE_COUNT_LEN: usize = 4;
/// The level's shift in the map parameters' `flags`.
const LEVEL_SHIFT: u32 = 24;
/// The map parameters' `flags`: at or below the zero plane is walkable.
const FLAG_WATER: u32 = 1;
/// The pad byte after the stage-1 checksum.
const CHECKSUM_PAD: usize = 1;
/// The start points.
const TAG_STARTS: u8 = 7;
/// The pathing planes.
const TAG_PLANES: u8 = 8;
/// The map indices of the pathable props.
const TAG_PROP_MAPS: u8 = 12;
/// The obstacle grid.
const TAG_OBSTACLES: u8 = 13;
/// The checksum and its flag.
const TAG_CHECKSUM: u8 = 14;
/// The terminator.
const TAG_END: u8 = 0xFF;
/// Bytes of one start point.
const START_LEN: usize = 8;
/// Start points must lie strictly inside this (the client asserts otherwise).
const START_LIMIT: f32 = 131_071.0;
/// Start points are quantised to this grid.
const START_GRID: i32 = 4;
/// Prop point bit: a flood seed, not a wall.
const POINT_FLOOD: u32 = 0x01;
/// Prop point bit: no segment to the next point.
const POINT_BREAK: u32 = 0x02;
/// Prop point bit: the segment to the next point is a portal.
const POINT_PORTAL: u32 = 0x04;
/// Prop point bit: the portal's left side.
const POINT_PORTAL_LEFT: u32 = 0x08;
/// Prop point bit: the portal's right side.
const POINT_PORTAL_RIGHT: u32 = 0x10;

/// Why the path chunk did not bloat (the client's `return 0`, or a state it
/// asserts on).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum PathBloatError {
    /// The header is short, or not `0xEEFE704C` / 12.
    #[error("the path header is not 0xEEFE704C / 12")]
    Header,
    /// The sequence word is the fast-save sentinel, which the bloat would
    /// copy into a stage-2 header the Path parser refuses
    /// ([`crate::map::PathError::FastSaveSequence`]).
    #[error("the path sequence is the fast-save sentinel {FAST_SAVE_SEQUENCE:#010x}")]
    FastSaveSequence,
    /// A required tag was missing or different.
    #[error("expected path tag {expected:#04x}, found {found:?}")]
    Tag {
        /// The tag the step requires.
        expected: u8,
        /// The byte found, or `None` at the end of the chunk.
        found: Option<u8>,
    },
    /// A read ran past the chunk.
    #[error("the path chunk ends early")]
    Truncated,
    /// The terrain or the props did not load.
    #[error("the path needs the terrain and the props")]
    Inputs,
    /// The terrain heights are not a `dim_x · dim_y` grid of at least 2×2.
    #[error("the terrain heights do not fit the flood grid")]
    Heights,
    /// A start point outside `±131071` or NaN (a client assertion).
    #[error("a start point lies outside the map")]
    StartRange,
    /// A start point left of or above the flood grid.
    #[error("a start point lies outside the flood grid")]
    StartOutside,
    /// The flood walked off its grid.
    #[error("the flood left its grid")]
    FloodOutside,
    /// An odd number of portal points (the client asserts).
    #[error("an odd number of portal points")]
    OddPortalPoints,
    /// The edge trace lost its way (a client assertion).
    #[error("the flood boundary trace failed")]
    Trace,
    /// A zero-length flood segment (the client asserts).
    #[error("a zero-length flood segment")]
    ZeroFloodSegment,
    /// The flood produced no segment (the client asserts).
    #[error("the flood found no boundary")]
    NoSegments,
    /// A prop point asks for a segment to a next point that does not exist.
    #[error("the last prop point has no next point")]
    PropPointAtEnd,
    /// A plane's segments are not consecutive (the client asserts).
    #[error("the prop segments skip a plane")]
    PlaneOrder,
    /// A plane did not build; `reason` says which check failed.
    #[error("a path plane did not build: {reason}")]
    Build {
        /// Which check failed.
        reason: &'static str,
    },
    /// A plane failed (an infinite trapezoid or a dual-sided portal
    /// singleton), or fewer planes than pathable props.
    #[error("the path planes failed")]
    Planes,
    /// A plane has more segments than [`BloatLimits::max_path_segments`].
    #[error("a path plane has more than {cap} segments")]
    TooManySegments {
        /// The cap.
        cap: usize,
    },
    /// An obstacle with a negative or NaN radius, or an inverted box
    /// (the client asserts).
    #[error("an obstacle circle is malformed")]
    Obstacle,
    /// More obstacle cells than [`BloatLimits::max_obstacle_cells`], or more
    /// circle copies than that or the `u16` the record stores them in.
    #[error("the obstacle grid needs more than {cap} cells")]
    TooManyObstacles {
        /// The cap.
        cap: usize,
    },
    /// A count or index wider than the field the exported chunk stores it
    /// in: a tag-13 cell's `u8` circle count, the grid's `u16` width or
    /// height, a portal run's `u16` start. The client exports them unchecked
    /// (the obstacle map's export copies its byte and `u16`s; the
    /// portal exporter stores the low word); retail never comes
    /// near either width.
    #[error("an exported path count overflows its {bits}-bit field")]
    FieldWidth {
        /// The field's width.
        bits: u32,
    },
}

/// A build segment: `A` is the higher point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Segment {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub d: [f64; 2],
    pub map: u16,
    pub portal: u16,
}

impl Segment {
    /// `A → B` with `d = B − A`.
    pub(super) fn between(a: [f64; 2], b: [f64; 2], map: u16, portal: u16) -> Self {
        Self {
            a,
            b,
            d: [b[0] - a[0], b[1] - a[1]],
            map,
            portal,
        }
    }
}

/// A flood seed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Flood {
    p: [f64; 2],
    map: u16,
}

/// A portal record.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PortalBuild {
    map: u16,
    other: u16,
    id: u16,
    side: u8,
}

/// What the path filter reads from the earlier filters.
pub(super) struct PathInputs<'a> {
    pub rect: WorldRect,
    /// The map parameters' `flags` (normalised).
    pub flags: u32,
    /// Terrain `(dim_x, dim_y)` and its heights, row-major.
    pub terrain: Option<((u32, u32), Vec<f32>)>,
    pub props: Option<&'a PropsPath>,
    /// The zone scatter's placements, mips 4..2.
    pub places: &'a [Placement],
}

/// The terrain height-map copy over the stage-2 terrain the terrain
/// filter wrote: `(dim_x, dim_y)` and the heights row-major, row 0 at the
/// map's top. `None` when it does not import.
pub(super) fn terrain_heights(stage2: &[u8]) -> Option<((u32, u32), Vec<f32>)> {
    let t = crate::map::TerrainChunk::parse(stage2).ok()?;
    let (dx, dy) = (t.dim_x.get(), t.dim_y.get());
    let mut h = Vec::with_capacity(
        usize::try_from(dx)
            .ok()?
            .checked_mul(usize::try_from(dy).ok()?)?,
    );
    for y in 0..dy {
        for x in 0..dx {
            h.push(t.height(x, y)?);
        }
    }
    Some(((dx, dy), h))
}

/// `u8 tag, u32 size, payload` appended to `out`.
pub(super) fn put_record(out: &mut Vec<u8>, tag: u8, payload: &[u8]) {
    out.push(tag);
    out.extend_from_slice(
        &u32::try_from(payload.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend_from_slice(payload);
}

/// zlib CRC-32 (`crc32fast`), the same values as the client's.
fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

/// The stage-1 bytes, read forward.
struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], PathBloatError> {
        let end = self.at.checked_add(n).ok_or(PathBloatError::Truncated)?;
        let taken = self
            .bytes
            .get(self.at..end)
            .ok_or(PathBloatError::Truncated)?;
        self.at = end;
        Ok(taken)
    }

    /// The tag-1 parse: one tag byte, consumed before the compare.
    fn tag(&mut self, expected: u8) -> Result<(), PathBloatError> {
        let found = self.bytes.get(self.at).copied();
        if found.is_some() {
            self.at = self.at.saturating_add(1);
        }
        if found == Some(expected) {
            Ok(())
        } else {
            Err(PathBloatError::Tag { expected, found })
        }
    }
}

/// The start points' plane-0 flood seeds: each coordinate
/// rounded, divided by 4 toward zero, truncated to `i16`, times 4.
fn start_flood(start: [f32; 2], rounding: IntensityRounding) -> Result<Flood, PathBloatError> {
    let quantise = |v: f32| -> Result<f64, PathBloatError> {
        if !(v < START_LIMIT && -START_LIMIT < v) {
            return Err(PathBloatError::StartRange);
        }
        let rounded = super::props::round_to_int(v, rounding);
        #[allow(clippy::cast_possible_truncation, reason = "in range, integral")]
        let whole = rounded as i32;
        // C's `/` truncates toward zero, as `wrapping_div` does.
        #[allow(clippy::cast_possible_truncation, reason = "the client's i16 store")]
        let cell = i32::from(whole.wrapping_div(START_GRID) as i16);
        #[allow(clippy::cast_precision_loss, reason = "the client's int → f32 store")]
        let grid = cell.wrapping_mul(START_GRID) as f32;
        Ok(f64::from(grid))
    };
    Ok(Flood {
        p: [quantise(start[0])?, quantise(start[1])?],
        map: 0,
    })
}

/// The segment create: prop walls, portals and
/// flood seeds, in point order.
fn create_segments(
    pts: &[super::props::PathPoint],
    segs: &mut Vec<Segment>,
    portals: &mut Vec<PortalBuild>,
    floods: &mut Vec<Flood>,
) -> Result<(), PathBloatError> {
    let mut last_map = u32::from(NO_PORTAL);
    let mut base = 0_usize;
    for (i, p) in pts.iter().enumerate() {
        if p.material != last_map {
            base = portals.len();
            last_map = p.material;
        }
        #[allow(clippy::cast_possible_truncation, reason = "the client's u16 store")]
        let map = p.material as u16;
        if p.flags & POINT_FLOOD != 0 {
            floods.push(Flood {
                p: [f64::from(p.position[0]), f64::from(p.position[1])],
                map,
            });
            continue;
        }
        if p.flags & POINT_BREAK != 0 {
            continue;
        }
        let q = pts
            .get(i.saturating_add(1))
            .ok_or(PathBloatError::PropPointAtEnd)?;
        let (ax, ay) = (p.position[0], p.position[1]);
        let (bx, by) = (q.position[0], q.position[1]);
        let up = ay <= by && (ay < by || ax <= bx);
        let (a, b) = if up {
            ((bx, by), (ax, ay))
        } else {
            ((ax, ay), (bx, by))
        };
        let a = [f64::from(a.0), f64::from(a.1)];
        let b = [f64::from(b.0), f64::from(b.1)];
        let mut seg = Segment::between(a, b, map, NO_PORTAL);
        #[allow(clippy::float_cmp, reason = "the client's exact compare with 0")]
        if seg.d == [0.0, 0.0] {
            // A degenerate segment is dropped.
            continue;
        }
        if p.flags & POINT_PORTAL != 0 {
            #[allow(clippy::cast_possible_truncation, reason = "the client's u16 index")]
            let local = portals.len().wrapping_sub(base) as u16;
            seg.portal = local;
            let mut side = 0_u8;
            if p.flags & POINT_PORTAL_LEFT != 0 {
                side = if up { 2 } else { 1 };
            }
            if p.flags & POINT_PORTAL_RIGHT != 0 {
                side |= if up { 1 } else { 2 };
            }
            portals.push(PortalBuild {
                map,
                other: p.portal_material,
                id: p.portal,
                side,
            });
        }
        segs.push(seg);
    }
    Ok(())
}

/// The path build of one plane: builds and, when it holds,
/// exports. `false` when the plane failed.
fn build_plane(
    map: u16,
    segs: &[Segment],
    portals: &[PortalBuild],
    floods: &[Flood],
    state: &mut builder::BuildState,
    out: &mut Vec<u8>,
) -> Result<bool, PathBloatError> {
    let mut b = builder::Builder::new(map, state, segs.len());
    b.build_segments(segs)?;
    b.floods = floods.iter().map(|f| f.p).collect();
    while b.prune_slivers()? {}
    b.mark_trapezoids()?;
    b.mark_query_nodes()?;
    b.prune_marked_nodes()?;
    b.portals = portals
        .iter()
        .map(|p| builder::new_portal(p.other, p.id, p.side))
        .collect();
    b.connect_portals()?;
    if b.failed {
        return Ok(false);
    }
    builder::export_plane(&mut b, out)?;
    Ok(!b.failed)
}

/// The length of the run of `items` at the start whose map is `map`.
fn run<T>(items: &[T], map: u16, of: impl Fn(&T) -> u16) -> usize {
    items.iter().take_while(|x| of(x) == map).count()
}

/// The map build: `u32` plane count, then each plane.
fn build_maps(
    segs: &[Segment],
    portals: &[PortalBuild],
    floods: &[Flood],
    prop_maps: usize,
    limits: &BloatLimits,
) -> Result<Vec<u8>, PathBloatError> {
    let mut out = vec![0; PLANE_COUNT_LEN];
    let mut state = builder::BuildState::default();
    let (mut s, mut p, mut f) = (segs, portals, floods);
    let mut planes = 0_u32;
    let mut map = 0_u16;
    loop {
        let ns = run(s, map, |x| x.map);
        let np = run(p, map, |x| x.map);
        let nf = run(f, map, |x| x.map);
        if ns > limits.max_path_segments {
            return Err(PathBloatError::TooManySegments {
                cap: limits.max_path_segments,
            });
        }
        let (plane, rest) = s.split_at(ns);
        if !build_plane(
            map,
            plane,
            p.get(..np).unwrap_or_default(),
            f.get(..nf).unwrap_or_default(),
            &mut state,
            &mut out,
        )? {
            return Err(PathBloatError::Planes);
        }
        planes = planes.saturating_add(1);
        if rest.is_empty() {
            break;
        }
        map = map.wrapping_add(1);
        if rest.first().map(|x| x.map) != Some(map) {
            return Err(PathBloatError::PlaneOrder);
        }
        s = rest;
        p = p.get(np..).unwrap_or_default();
        f = f.get(nf..).unwrap_or_default();
    }
    if let Some(head) = out.get_mut(..PLANE_COUNT_LEN) {
        head.copy_from_slice(&planes.to_le_bytes());
    }
    if usize::try_from(planes).unwrap_or(usize::MAX) < prop_maps {
        return Err(PathBloatError::Planes);
    }
    Ok(out)
}

/// The path data bloat: the stage-1 path `data` to its stage-2 form.
pub(super) fn bloat_path(
    data: &[u8],
    inputs: &PathInputs<'_>,
    limits: &BloatLimits,
    rounding: IntensityRounding,
    out: &mut Records,
) -> Result<(), PathBloatError> {
    let mut input = Input { bytes: data, at: 0 };
    // Step 1.
    let header = input.take(HEADER_LEN).map_err(|_| PathBloatError::Header)?;
    if header.get(..MAGIC_LEN) != Some(&MAGIC.to_le_bytes()[..])
        || header.get(VERSION_AT) != Some(&VERSION)
    {
        return Err(PathBloatError::Header);
    }
    let sequence = header.get(SEQUENCE_AT..).unwrap_or_default();
    if sequence == FAST_SAVE_SEQUENCE.to_le_bytes() {
        return Err(PathBloatError::FastSaveSequence);
    }
    out.raw(&MAGIC.to_le_bytes());
    out.raw(&u32::from(VERSION).to_le_bytes());
    out.raw(sequence);
    // Step 2.
    input.tag(TAG_STARTS)?;
    let n = input.take(COUNT_LEN)?;
    let count = u16::from_le_bytes(n.try_into().unwrap_or_default());
    let body = input.take(usize::from(count).saturating_mul(START_LEN))?;
    out.record(TAG_STARTS, &[n, body].concat());
    let starts: Vec<[f32; 2]> = body
        .as_chunks::<START_LEN>()
        .0
        .iter()
        .map(|c| {
            let (x, y) = c.split_at(WORD_LEN);
            let f = |w: &[u8]| f32::from_le_bytes(w.try_into().unwrap_or_default());
            [f(x), f(y)]
        })
        .collect();
    // Step 3.
    let (Some((dims, heights)), Some(props)) = (&inputs.terrain, inputs.props) else {
        return Err(PathBloatError::Inputs);
    };
    let level = inputs.flags >> LEVEL_SHIFT;
    let water = inputs.flags & FLAG_WATER != 0;
    let r = inputs.rect;
    // The client asserts the range after the flood; refusing first is the
    // same refusal.
    let mut floods = Vec::with_capacity(starts.len());
    for &s in &starts {
        floods.push(start_flood(s, rounding)?);
    }
    let flood_input = flood::FloodInput {
        level,
        water,
        dims: *dims,
        heights,
        origin: [r.min_x, r.max_y],
        starts: &starts,
        portals: &props.portals,
    };
    let mut segs = flood::flood_segments(&flood_input, rounding, limits.max_path_segments)?;
    if segs.is_empty() {
        return Err(PathBloatError::NoSegments);
    }
    let mut portals = Vec::new();
    create_segments(&props.points, &mut segs, &mut portals, &mut floods)?;
    let planes = build_maps(&segs, &portals, &floods, props.map_indices.len(), limits)?;
    let mut crc = crc32(&planes);
    out.record(TAG_PLANES, &planes);
    // Step 4.
    #[allow(clippy::cast_possible_truncation, reason = "the client's u16 count")]
    let k = props.map_indices.len() as u16;
    let mut maps = k.to_le_bytes().to_vec();
    for m in props.map_indices.iter().take(usize::from(k)) {
        maps.extend_from_slice(&m.to_le_bytes());
    }
    out.record(TAG_PROP_MAPS, &maps);
    // Step 5.
    let rect = [r.min_x, r.min_y, r.max_x, r.max_y];
    let grid = obstacles::obstacle_map(rect, inputs.places, limits.max_obstacle_cells)?;
    crc ^= crc32(&grid);
    out.record(TAG_OBSTACLES, &grid);
    // Step 6: the cursor still sits on stage-1 tag 14.
    input.tag(TAG_CHECKSUM)?;
    let server = input.take(WORD_LEN)?;
    input.take(CHECKSUM_PAD)?;
    let server = u32::from_le_bytes(server.try_into().unwrap_or_default());
    let mut sum = server.to_le_bytes().to_vec();
    sum.push(u8::from(crc != server));
    out.record(TAG_CHECKSUM, &sum);
    // Step 7.
    input.tag(TAG_END)?;
    out.record(TAG_END, &[]);
    Ok(())
}

#[cfg(test)]
mod tests;
