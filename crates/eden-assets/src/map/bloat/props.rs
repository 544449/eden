//! Props (`baseId 4`): the stage-1 chunk to its stage-2 form.

//!
//! Output: the header, then sections `0, 1, 2, 3, 4, [6], FF`. Section 0
//! dequantises each prop instance; sections 1–3 are **built** from every prop
//! model's collision points (the gatherer); 4 and 6 are re-framed copies.
//!
//! `tests/real_map_bloat.rs` checks it byte for byte against stream 1 of the
//! archive's maps, the models read from stream 0 of the same archive.
//!
//! # The parser questions
//!
//! - **Minimum valid input:** 12 bytes — header, `00 0000`, `04 0000`, `FF`
//!   — bloating to 51.
//! - **Maximum allocation:** the instances, at most 2.4 × their input; the
//!   gathered points, capped at [`BloatLimits::max_path_points`] (the input
//!   does not bound them: every instance may name the largest model); the
//!   material map, one `u16` per material number, at most 255 per gathered
//!   model.
//! - **Truncation, unknown version, invalid offset:** a short header, another
//!   signature or a version other than `0x11`/`0x12`, a missing section tag,
//!   a record, footprint or list cut short, a name index past the path table,
//!   instances with no table, a light-map pad byte other than 0, and a portal
//!   on the last gathered point are each refused. There are no offsets.
//!
//! # Precision
//!
//! | step | where it rounds |
//! |---|---|
//! | instances | Euler `b · K` and scale `s · K + 1/128`: exact products, one `f32` store. Footprint `dx + x`: one op |
//! | orientation | `cos`/`sin` of `(f64) e`; each component's products and difference in f64, one `f32` store |
//! | radius | `+0x2A = scale · radius`: one op |
//! | point transform | `X = ((D.y·px + D.x·py)·s) + P.x`, `Y = ((D.y·py − D.x·px)·s) + P.y`, `Z = pz·s + P.z`: **each one tree**, one `f32` store (no inner stores). `X`, `Y` then float-to-int (round, truncate) and back to `f32`|
//! | merge | `ny`, `nx`: one op each; the inverse-sqrt argument `ny² + nx²`, `n·inv` products, both dot products: f64 trees, one store each; `dc − da`: one op |

use std::cmp::Ordering;

use eden_compat::table_math::table_inv_sqrt;
use thiserror::Error;

use super::model_collision::{CollisionPoint, ModelCollision};
use super::{BloatLimits, IntensityRounding, Records};
use crate::animation::merge::file_id_from_name;

/// The props chunk's signature.
const SIGNATURE: u32 = 0x3958_3392;
/// The versions the header accepts.
const VERSIONS_IN: [u8; 2] = [0x11, 0x12];
/// The version the header always writes.
const VERSION_OUT: u8 = 0x11;
/// Bytes of a `u32` signature.
const SIGNATURE_LEN: usize = 4;
/// Bytes of the header: the signature and the version.
const HEADER_LEN: usize = SIGNATURE_LEN + 1;
/// Bytes of one basis vector, `3 × f32`.
const BASIS_LEN: usize = 3 * size_of::<f32>();
/// The float-to-int range: `2^31`. A rounded value outside `±2^31` is
/// `i32::MIN`.
const I32_SPAN: f32 = 2_147_483_648.0;
/// The point transform's previous material before the first point (`0xFF`).
const NO_PREVIOUS_MATERIAL: u8 = u8::MAX;
/// The low half of a `u32` stored as `u16`.
const LOW_HALF: u32 = 0xFFFF;

/// Section 0: the prop instances.
const TAG_INSTANCES: u8 = 0x00;
/// Section 1: the gathered path points.
const TAG_PATH_POINTS: u8 = 0x01;
/// Section 2: the material → prop map.
const TAG_MAP_INDICES: u8 = 0x02;
/// Section 3: the portal points.
const TAG_PORTAL_POINTS: u8 = 0x03;
/// Section 4: the tags, copied.
const TAG_TAGS: u8 = 0x04;
/// Section 6: the light maps, re-framed; optional.
const TAG_LIGHT_MAPS: u8 = 0x06;
/// The terminator.
const TAG_END: u8 = 0xFF;

/// Bytes of a stage-1 instance record.
const RECORD_IN_LEN: usize = 20;
/// Bytes of a stage-2 instance record, before its footprint.
const RECORD_OUT_LEN: usize = 48;
/// Bytes of a stage-1 footprint vertex: `i16 dx, i16 dy`.
const FOOTPRINT_IN_LEN: usize = 4;
/// Bytes of a stage-2 footprint vertex: `f32 x, f32 y`.
const FOOTPRINT_OUT_LEN: usize = 8;
/// Bytes of a section 4 or 6 entry.
const PAIR_LEN: usize = 4;
/// Bytes of a `u16` count.
const COUNT_LEN: usize = 2;

/// Stage-1 record offsets.
mod rec_in {
    /// `u16` name index.
    pub(super) const NAME: usize = 0x00;
    /// `f32 x, y, z`.
    pub(super) const POSITION: usize = 0x02;
    /// The three Euler bytes.
    pub(super) const EULER: usize = 0x0E;
    /// The scale byte.
    pub(super) const SCALE: usize = 0x11;
    /// The flags byte.
    pub(super) const FLAGS: usize = 0x12;
    /// The footprint vertex count.
    pub(super) const VERTICES: usize = 0x13;
}

/// Stage-2 record offsets.
mod rec_out {
    /// `u16` name index.
    pub(super) const NAME: usize = 0x00;
    /// `f32 x, y, z`.
    pub(super) const POSITION: usize = 0x02;
    /// Basis vector A, `3 × f32`.
    pub(super) const BASIS_A: usize = 0x0E;
    /// Basis vector B, `3 × f32`; the gatherer's `D` is its `x, y`.
    pub(super) const BASIS_B: usize = 0x1A;
    /// `f32` uniform scale.
    pub(super) const SCALE: usize = 0x26;
    /// `f32` scale × model radius, filled by the gatherer.
    pub(super) const RADIUS: usize = 0x2A;
    /// `u8` flags.
    pub(super) const FLAGS: usize = 0x2E;
    /// `u8` footprint vertex count.
    pub(super) const VERTICES: usize = 0x2F;
}

/// The Euler step, `f32(2π) / 256` (`f32` bits `0x3CC90FDB`).
const EULER_STEP: f32 = f32::from_bits(0x3CC9_0FDB);
/// The scale step, `1.9921875 / 256 = 255 / 32768`.
const SCALE_STEP: f64 = 255.0 / 32768.0;
/// The scale offset, `1/128`.
const SCALE_OFFSET: f64 = 0.007_812_5;
/// An instance flag: the model's points are not gathered.
const FLAG_NO_COLLISION: u8 = 0x01;
/// A gathered point's flag: the last vertex of a footprint.
const POINT_FOOTPRINT_END: u32 = 0x02;
/// A gathered point's flag: it opens a portal pair.
const POINT_PORTAL: u32 = 0x04;
/// A collision point's flag bits that forbid merging.
const NO_MERGE_BITS: u8 = 0x03;
/// A collision point's flag bit that breaks a run.
const BREAK_BIT: u8 = 0x02;
/// The merge keeps a point at or beyond this distance from the line.
const MERGE_DISTANCE: f32 = 2.0;

/// Why the props chunk did not bloat.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum PropsBloatError {
    /// The header is short, or not `0x39583392` with version `0x11`/`0x12`.
    #[error("the props header is not 0x39583392 / 0x11 or 0x12")]
    Header,
    /// A required section tag was missing or different.
    #[error("expected props section {expected:#04x}, found {found:?}")]
    Tag {
        /// The section the step requires.
        expected: u8,
        /// The byte found, or `None` at the end of the chunk.
        found: Option<u8>,
    },
    /// A section runs past the chunk.
    #[error("props section {section:#04x} runs past the chunk")]
    Truncated {
        /// The section's tag.
        section: u8,
    },
    /// Instances but no path table to name their models.
    #[error("{count} prop instances and no path table")]
    NoPathTable {
        /// The instance count.
        count: u16,
    },
    /// An instance names a model past the path table.
    #[error("prop {prop} names model {index} of {names}")]
    NameIndex {
        /// The instance.
        prop: u16,
        /// Its name index.
        index: u16,
        /// The table's name count.
        names: usize,
    },
    /// Section 6's pad byte is not 0.
    #[error("the light-map pad byte is {found:#04x}")]
    LightMapPad {
        /// The byte.
        found: u8,
    },
    /// More gathered points than [`BloatLimits::max_path_points`].
    #[error("the props gather more than {cap} path points")]
    TooManyPoints {
        /// The cap.
        cap: usize,
    },
    /// A portal flag on the last gathered point: there is no second point for
    /// the pair.
    #[error("a portal opens on the last path point")]
    PortalAtEnd,
}

/// Serves one prop model's collision input by file id, or `None` when the
/// file does not exist.
pub type ModelSource<'a> = dyn FnMut(u32) -> Option<ModelCollision> + 'a;

/// The stage-1 bytes, read forward.
struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.at..).unwrap_or_default()
    }

    fn take(&mut self, n: usize, section: u8) -> Result<&'a [u8], PropsBloatError> {
        let end = self
            .at
            .checked_add(n)
            .ok_or(PropsBloatError::Truncated { section })?;
        let taken = self
            .bytes
            .get(self.at..end)
            .ok_or(PropsBloatError::Truncated { section })?;
        self.at = end;
        Ok(taken)
    }

    fn count(&mut self, section: u8) -> Result<u16, PropsBloatError> {
        let bytes = self.take(COUNT_LEN, section)?;
        Ok(u16::from_le_bytes(bytes.try_into().unwrap_or_default()))
    }

    /// The expected tag: the byte is consumed before the compare.
    fn tag(&mut self, expected: u8) -> Result<(), PropsBloatError> {
        let found = self.rest().first().copied();
        if found.is_some() {
            self.at = self.at.saturating_add(1);
        }
        if found == Some(expected) {
            Ok(())
        } else {
            Err(PropsBloatError::Tag { expected, found })
        }
    }
}

/// One gathered point (24 bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PathPoint {
    pub position: [f32; 3],
    /// The point's pathing plane (`+0x0C`, the path filter's map index).
    pub material: u32,
    pub flags: u32,
    /// The portal id (`+0x14`).
    pub portal: u16,
    /// The portal's other plane (`+0x16`).
    pub portal_material: u16,
}

impl PathPoint {
    /// A footprint vertex: `{x, y, 0}`, everything else zero.
    const fn footprint(x: f32, y: f32) -> Self {
        Self {
            position: [x, y, 0.0],
            material: 0,
            flags: 0,
            portal: 0,
            portal_material: 0,
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        for v in self.position {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.material.to_le_bytes());
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&self.portal.to_le_bytes());
        out.extend_from_slice(&self.portal_material.to_le_bytes());
    }
}

/// An f64 value stored as `f32`.
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn store(value: f64) -> f32 {
    value as f32
}

/// The prop orientation: the two basis vectors `(B, A)` of Euler angles `e`.
#[allow(clippy::many_single_char_names, reason = "the client's e, a, b, t")]
pub(super) fn orientation(e: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let [x, y, z] = e.map(f64::from);
    let (ca, sa) = (x.cos(), x.sin());
    let (cb, sb) = (y.cos(), y.sin());
    let (cc, sc) = (z.cos(), z.sin());
    let t = sa * cc;
    let b = [
        store(sc * cb - t * sb),
        store(ca * cc),
        store(-sc * sb - t * cb),
    ];
    let a = [store(-ca * sb), store(-sa), store(-ca * cb)];
    (b, a)
}

/// Float-to-int of `v` as `f32`: round under `rounding`, the 32-bit truncation
/// (out of range is `i32::MIN`), then back to `f32`.
pub(super) fn round_to_int(v: f32, rounding: IntensityRounding) -> f32 {
    let r = match rounding {
        IntensityRounding::HalfAway => v.round(),
        IntensityRounding::HalfEven => v.round_ties_even(),
    };
    let i = if (-I32_SPAN..I32_SPAN).contains(&r) {
        #[allow(clippy::cast_possible_truncation, reason = "in range, integral")]
        let i = r as i32;
        i
    } else {
        i32::MIN
    };
    #[allow(clippy::cast_precision_loss, reason = "the client's int → f32 store")]
    let f = i as f32;
    f
}

/// The collinear merge: drops a point within 2 of the line from
/// the run's anchor to the point after it, while the run's flags, material
/// and portal agree.
fn merge(points: &[CollisionPoint]) -> Vec<CollisionPoint> {
    let mut out = Vec::with_capacity(points.len());
    let mut p = 0;
    while let Some(&anchor) = points.get(p) {
        out.push(anchor);
        p = p.saturating_add(1);
        if anchor.flags & NO_MERGE_BITS != 0 {
            continue;
        }
        while let (Some(&c), Some(&next)) = (points.get(p), points.get(p.saturating_add(1))) {
            if c.flags & BREAK_BIT != 0
                || c.flags != anchor.flags
                || c.material != anchor.material
                || c.portal != anchor.portal
            {
                break;
            }
            let [ax, ay, _] = anchor.position;
            let [cx, cy, _] = c.position;
            let [bx, by, _] = next.position;
            // The line's direction turned a quarter (`ny`, `nx`), each stored.
            let ly = f64::from(store(f64::from(by) - f64::from(ay)));
            let lx = f64::from(store(f64::from(ax) - f64::from(bx)));
            let inv = f64::from(table_inv_sqrt(store(ly * ly + lx * lx)));
            let n_x = f64::from(store(lx * inv));
            let n_y = f64::from(store(ly * inv));
            let dc = store(f64::from(cx) * n_y + f64::from(cy) * n_x);
            let da = store(f64::from(ax) * n_y + f64::from(ay) * n_x);
            let d = store(f64::from(dc) - f64::from(da));
            // Merge only on `|d| < 2`: a NaN keeps the point.
            if d.abs().partial_cmp(&MERGE_DISTANCE) != Some(Ordering::Less) {
                break;
            }
            p = p.saturating_add(1);
        }
    }
    out
}

/// The gatherer's state: the two point lists, the material map
/// and its bases.
struct Gatherer {
    plain: Vec<PathPoint>,
    material: Vec<PathPoint>,
    map_indices: Vec<u16>,
    material_base: u32,
    portal_base: u32,
    cap: usize,
    rounding: IntensityRounding,
}

/// Where one instance sits: its stage-2 record's position and pose, as the
/// gatherer reads them.
struct Placement {
    position: [f32; 3],
    basis_xy: (f32, f32),
    scale: f32,
}

impl Gatherer {
    fn check_cap(&self) -> Result<(), PropsBloatError> {
        if self.plain.len().saturating_add(self.material.len()) > self.cap {
            Err(PropsBloatError::TooManyPoints { cap: self.cap })
        } else {
            Ok(())
        }
    }

    /// One model's merged points into map space, then the material map update.
    fn transform(
        &mut self,
        prop: u16,
        points: &[CollisionPoint],
        at: &Placement,
    ) -> Result<(), PropsBloatError> {
        let [px, py, pz] = at.position.map(f64::from);
        let (dx, dy) = (f64::from(at.basis_xy.0), f64::from(at.basis_xy.1));
        let s = f64::from(at.scale);
        let mut prev = [f32::INFINITY; 3];
        let mut prev_material = NO_PREVIOUS_MATERIAL;
        let mut prev_break = false;
        let (mut max_material, mut max_portal) = (0_u8, 0_u8);
        for q in merge(points) {
            let [qx, qy, qz] = q.position.map(f64::from);
            let x = round_to_int(store((dy * qx + dx * qy) * s + px), self.rounding);
            let y = round_to_int(store((dy * qy - dx * qx) * s + py), self.rounding);
            let z = store(qz * s + pz);
            #[allow(
                clippy::float_cmp,
                reason = "the client compares exactly; NaN is unequal"
            )]
            let moved = x != prev[0] || y != prev[1] || z != prev[2];
            if !(moved || q.material != prev_material || prev_break) {
                continue;
            }
            let mut point = PathPoint {
                position: [x, y, z],
                material: if q.material == 0 {
                    0
                } else {
                    u32::from(q.material).wrapping_add(self.material_base)
                },
                flags: u32::from(q.flags),
                portal: 0,
                portal_material: 0,
            };
            if q.portal != 0 {
                point.portal = truncate_u16(u32::from(q.portal).wrapping_add(self.portal_base));
                point.portal_material = if q.portal_material == 0 {
                    0
                } else {
                    truncate_u16(u32::from(q.portal_material).wrapping_add(self.material_base))
                };
                point.flags |= POINT_PORTAL;
                max_portal = max_portal.max(q.portal);
            }
            if q.material == 0 {
                self.plain.push(point);
            } else {
                self.material.push(point);
            }
            max_material = max_material.max(q.material);
            prev = [x, y, z];
            prev_material = q.material;
            prev_break = q.flags & BREAK_BIT != 0;
            self.check_cap()?;
        }
        self.portal_base = self.portal_base.wrapping_add(u32::from(max_portal));
        if max_material != 0 {
            let first = usize::try_from(self.material_base)
                .unwrap_or(usize::MAX)
                .saturating_add(1);
            let needed = first.saturating_add(usize::from(max_material));
            if self.map_indices.len() < needed {
                self.map_indices.resize(needed, 0);
            }
            for slot in self.map_indices.iter_mut().skip(first) {
                *slot = prop;
            }
            self.material_base = self.material_base.wrapping_add(u32::from(max_material));
        }
        Ok(())
    }

    /// Both lists end to end, the map, and a pair of points per portal flag in
    /// the first list.
    fn collect(self) -> Result<PropsPath, PropsBloatError> {
        let mut portals = Vec::new();
        for (i, point) in self.plain.iter().enumerate() {
            if point.flags & POINT_PORTAL != 0 {
                let pair = self
                    .plain
                    .get(i.saturating_add(1))
                    .ok_or(PropsBloatError::PortalAtEnd)?;
                portals.push([point.position[0], point.position[1]]);
                portals.push([pair.position[0], pair.position[1]]);
            }
        }
        let mut points = self.plain;
        points.extend(self.material);
        Ok(PropsPath {
            points,
            map_indices: self.map_indices,
            portals,
        })
    }
}

/// `x` as a `u16` store of a `u32`.
const fn truncate_u16(x: u32) -> u16 {
    (x & LOW_HALF) as u16
}

/// Sections 1–3's contents: what the path filter reads from the props.
#[derive(Default)]
pub(super) struct PropsPath {
    /// Section 1: every gathered point.
    pub points: Vec<PathPoint>,
    /// Section 2: the pathable props' map indices.
    pub map_indices: Vec<u16>,
    /// Section 3: the portal points, in pairs.
    pub portals: Vec<[f32; 2]>,
}

/// The names of a path table exported by the driver (signature, version,
/// then NUL-terminated `u16` strings).
pub(super) fn table_names(table: &[u8]) -> Vec<Vec<u16>> {
    let units: Vec<u16> = table
        .get(super::PATH_TABLE_HEADER_LEN..)
        .unwrap_or_default()
        .as_chunks::<{ super::WCHAR_LEN }>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    units
        .split(|&unit| unit == 0)
        .take_while(|name| !name.is_empty())
        .map(<[u16]>::to_vec)
        .collect()
}

/// A model's collision, cached by file id.
fn lookup<'c>(
    name: &[u16],
    models: &mut ModelSource<'_>,
    cache: &'c mut std::collections::HashMap<u32, ModelCollision>,
    missing: &mut Vec<u32>,
) -> Option<&'c ModelCollision> {
    // A name the path-to-id conversion cannot decode is a loose path; Eden has
    // none, so it gives no points.
    let id = file_id_from_name(name)?;
    Some(cache.entry(id).or_insert_with(|| {
        models(id).unwrap_or_else(|| {
            missing.push(id);
            ModelCollision::default()
        })
    }))
}

/// The stage-1 props `data` to its stage-2 form.
/// `table` is the props path table as the driver exported it. Returns
/// sections 1–3 for the path filter.
pub(super) fn bloat_props(
    data: &[u8],
    table: Option<&[u8]>,
    models: &mut ModelSource<'_>,
    limits: &BloatLimits,
    rounding: IntensityRounding,
    out: &mut Records,
    missing: &mut Vec<u32>,
) -> Result<PropsPath, PropsBloatError> {
    let mut input = Input { bytes: data, at: 0 };
    let header = input
        .take(HEADER_LEN, TAG_INSTANCES)
        .map_err(|_| PropsBloatError::Header)?;
    let (signature, version) = header.split_at(SIGNATURE_LEN);
    if signature != SIGNATURE.to_le_bytes()
        || !version.first().is_some_and(|v| VERSIONS_IN.contains(v))
    {
        return Err(PropsBloatError::Header);
    }
    out.raw(&SIGNATURE.to_le_bytes());
    out.raw(&[VERSION_OUT]);

    let (mut section, starts) = instances(&mut input)?;
    let gathered = if starts.is_empty() {
        PropsPath::default()
    } else {
        let table = table.ok_or(PropsBloatError::NoPathTable {
            count: u16::try_from(starts.len()).unwrap_or(u16::MAX),
        })?;
        gather(
            &mut section,
            &starts,
            &table_names(table),
            models,
            limits,
            rounding,
            missing,
        )?
    };
    out.record(TAG_INSTANCES, &section);

    let mut points = counted(gathered.points.len());
    for point in &gathered.points {
        point.write(&mut points);
    }
    out.record(TAG_PATH_POINTS, &points);
    let mut indices = counted(gathered.map_indices.len());
    for index in &gathered.map_indices {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    out.record(TAG_MAP_INDICES, &indices);
    let mut portals = counted(gathered.portals.len());
    for [x, y] in &gathered.portals {
        portals.extend_from_slice(&x.to_le_bytes());
        portals.extend_from_slice(&y.to_le_bytes());
    }
    out.record(TAG_PORTAL_POINTS, &portals);

    input.tag(TAG_TAGS)?;
    let n = input.count(TAG_TAGS)?;
    let body = input.take(usize::from(n).saturating_mul(PAIR_LEN), TAG_TAGS)?;
    out.record(TAG_TAGS, &[&n.to_le_bytes()[..], body].concat());

    if input.rest().first() == Some(&TAG_LIGHT_MAPS) {
        input.tag(TAG_LIGHT_MAPS)?;
        let pad = input.take(1, TAG_LIGHT_MAPS)?.first().copied().unwrap_or(0);
        if pad != 0 {
            return Err(PropsBloatError::LightMapPad { found: pad });
        }
        let n = input.count(TAG_LIGHT_MAPS)?;
        let body = input.take(usize::from(n).saturating_mul(PAIR_LEN), TAG_LIGHT_MAPS)?;
        out.record(
            TAG_LIGHT_MAPS,
            &[&[pad][..], &n.to_le_bytes(), body].concat(),
        );
    }
    input.tag(TAG_END)?;
    out.record(TAG_END, &[]);
    Ok(gathered)
}

/// A section 1–3 payload's leading `u32` count.
fn counted(n: usize) -> Vec<u8> {
    u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes().to_vec()
}

/// Section 0: the stage-2 payload, and where each
/// record starts in it.
#[allow(
    clippy::many_single_char_names,
    reason = "the client's basis b, a, position x, y and offset d"
)]
fn instances(input: &mut Input<'_>) -> Result<(Vec<u8>, Vec<usize>), PropsBloatError> {
    input.tag(TAG_INSTANCES)?;
    let count = input.count(TAG_INSTANCES)?;
    let mut section = count.to_le_bytes().to_vec();
    let mut starts = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let rec = input.take(RECORD_IN_LEN, TAG_INSTANCES)?;
        let byte = |at: usize| rec.get(at).copied().unwrap_or(0);
        let float = |at: usize| {
            f32::from_le_bytes(
                rec.get(at..at.saturating_add(size_of::<f32>()))
                    .and_then(|b| b.try_into().ok())
                    .unwrap_or_default(),
            )
        };
        let euler = [0, 1, 2].map(|i| {
            let b = f64::from(byte(rec_in::EULER.saturating_add(i)));
            store(b * f64::from(EULER_STEP))
        });
        let (b, a) = orientation(euler);
        let scale = store(f64::from(byte(rec_in::SCALE)) * SCALE_STEP + SCALE_OFFSET);
        let vertices = byte(rec_in::VERTICES);
        starts.push(section.len());
        let mut out = vec![0_u8; RECORD_OUT_LEN];
        let mut put = |at: usize, bytes: &[u8]| {
            if let Some(dst) = out.get_mut(at..at.saturating_add(bytes.len())) {
                dst.copy_from_slice(bytes);
            }
        };
        put(
            rec_out::NAME,
            rec.get(rec_in::NAME..rec_in::POSITION).unwrap_or_default(),
        );
        // Copied as bits: a float load and store would quiet a signalling NaN,
        // which retail never holds.
        put(
            rec_out::POSITION,
            rec.get(rec_in::POSITION..rec_in::EULER).unwrap_or_default(),
        );
        put(rec_out::BASIS_A, &floats(a));
        put(rec_out::BASIS_B, &floats(b));
        put(rec_out::SCALE, &scale.to_le_bytes());
        put(rec_out::FLAGS, &[byte(rec_in::FLAGS), vertices]);
        section.extend_from_slice(&out);
        let (x, y) = (
            float(rec_in::POSITION),
            float(rec_in::POSITION.saturating_add(size_of::<f32>())),
        );
        let footprint = input.take(
            usize::from(vertices).saturating_mul(FOOTPRINT_IN_LEN),
            TAG_INSTANCES,
        )?;
        for vertex in footprint.as_chunks::<FOOTPRINT_IN_LEN>().0 {
            let (dx, dy) = vertex.split_at(size_of::<i16>());
            let d = |b: &[u8]| f64::from(i16::from_le_bytes(b.try_into().unwrap_or_default()));
            section.extend_from_slice(&store(d(dx) + f64::from(x)).to_le_bytes());
            section.extend_from_slice(&store(d(dy) + f64::from(y)).to_le_bytes());
        }
    }
    Ok((section, starts))
}

/// Three `f32` as little-endian bytes.
fn floats(v: [f32; 3]) -> [u8; BASIS_LEN] {
    let mut out = [0_u8; BASIS_LEN];
    for (dst, value) in out
        .as_chunks_mut::<{ size_of::<f32>() }>()
        .0
        .iter_mut()
        .zip(v)
    {
        dst.copy_from_slice(&value.to_le_bytes());
    }
    out
}

/// The gatherer, over the stage-2
/// records in `section` starting at `starts`: fills each `+0x2A`, returns
/// sections 1–3.
fn gather(
    section: &mut [u8],
    starts: &[usize],
    names: &[Vec<u16>],
    models: &mut ModelSource<'_>,
    limits: &BloatLimits,
    rounding: IntensityRounding,
    missing: &mut Vec<u32>,
) -> Result<PropsPath, PropsBloatError> {
    let mut gatherer = Gatherer {
        plain: Vec::new(),
        material: Vec::new(),
        map_indices: Vec::new(),
        material_base: 0,
        portal_base: 0,
        cap: limits.max_path_points,
        rounding,
    };
    let mut cache = std::collections::HashMap::new();
    for (prop, &start) in starts.iter().enumerate() {
        let prop = u16::try_from(prop).unwrap_or(u16::MAX);
        let read = |section: &[u8], at: usize, len: usize| -> Vec<u8> {
            let at = start.saturating_add(at);
            section
                .get(at..at.saturating_add(len))
                .unwrap_or_default()
                .to_vec()
        };
        let float = |section: &[u8], at: usize| {
            f32::from_le_bytes(
                read(section, at, size_of::<f32>())
                    .try_into()
                    .unwrap_or_default(),
            )
        };
        let name = u16::from_le_bytes(
            read(section, rec_out::NAME, COUNT_LEN)
                .try_into()
                .unwrap_or_default(),
        );
        let entry = names
            .get(usize::from(name))
            .ok_or(PropsBloatError::NameIndex {
                prop,
                index: name,
                names: names.len(),
            })?;
        let collision = lookup(entry, models, &mut cache, missing);
        let flags = read(section, rec_out::FLAGS, 1)
            .first()
            .copied()
            .unwrap_or(0);
        let vertices = usize::from(
            read(section, rec_out::VERTICES, 1)
                .first()
                .copied()
                .unwrap_or(0),
        );
        let footprint = read(
            section,
            RECORD_OUT_LEN,
            vertices.saturating_mul(FOOTPRINT_OUT_LEN),
        );
        for vertex in footprint.as_chunks::<FOOTPRINT_OUT_LEN>().0 {
            let (x, y) = vertex.split_at(size_of::<f32>());
            let f = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap_or_default());
            gatherer.plain.push(PathPoint::footprint(f(x), f(y)));
        }
        if vertices != 0
            && let Some(last) = gatherer.plain.last_mut()
        {
            last.flags = POINT_FOOTPRINT_END;
        }
        gatherer.check_cap()?;
        let scale = float(section, rec_out::SCALE);
        let radius = collision.map_or(0.0, ModelCollision::radius);
        let product = store(f64::from(scale) * f64::from(radius));
        let at = start.saturating_add(rec_out::RADIUS);
        if let Some(dst) = section.get_mut(at..at.saturating_add(size_of::<f32>())) {
            dst.copy_from_slice(&product.to_le_bytes());
        }
        if let Some(model) = collision
            && !model.points.is_empty()
            && flags & FLAG_NO_COLLISION == 0
        {
            let position = [0_usize, 1, 2].map(|i| {
                float(
                    section,
                    rec_out::POSITION.saturating_add(i.saturating_mul(size_of::<f32>())),
                )
            });
            let basis_xy = (
                float(section, rec_out::BASIS_B),
                float(section, rec_out::BASIS_B.saturating_add(size_of::<f32>())),
            );
            let points = model.points.clone();
            gatherer.transform(
                prop,
                &points,
                &Placement {
                    position,
                    basis_xy,
                    scale,
                },
            )?;
        }
    }
    gatherer.collect()
}

#[cfg(test)]
pub(super) mod tests;
