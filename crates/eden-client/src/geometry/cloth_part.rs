//! A cloth piece as a drawable part: its rest vertices in the model's space,
//! each in a vertex group of its own, so the cloth simulation
//! (`crate::agent_model::cloth`) places every vertex by its own palette
//! matrix and no render path changes. The client writes the simulated
//! vertices into a dynamic buffer instead (the graphics cloth's output geometry).
//!
//!
//! Layout: position, group (`u32`), normal, UV sets 0..3 — `GR_FVF_POSITION
//! | GR_FVF_GROUP | GR_FVF_NORMAL | GR_FVF_TEXCOORD0..3` in ascending bit
//! order. All four sets, because a stage above the albedo samples its own
//! (Lion's Arch's sail decal reads a set > 0); a set the record lacks repeats
//! set 0.
//! A double-sided piece (record flags bit 0) carries a second vertex block with
//! the normals negated and every triangle reversed over it (`(i2, i1, i0) +
//! count`).

use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;
use eden_assets::model::cloth_record::ClothRecord;

use super::{BlendInputs, GeometryPart};

/// The geoset index a cloth part reports: none of the geoset array's.
pub(crate) const CLOTH_GEOSET: u32 = u32::MAX;

/// Record flags bit 0: double-sided.
pub(crate) const CLOTH_DOUBLE_SIDED: u8 = 0x1;

const POSITION_AT: u16 = 0;
const GROUP_AT: u16 = 12;
const NORMAL_AT: u16 = 16;
const UV_AT: u16 = 28;
/// UV sets each vertex carries: the client's cloth FVF's most
/// (`GR_FVF_TEXCOORD0..3`).
const UV_SETS: u16 = 4;
/// Bytes of one UV set.
const UV_LEN: u16 = 8;
const STRIDE: u16 = UV_AT + UV_SETS * UV_LEN;

/// The identity palette rows.
const IDENTITY: crate::props::animation::PaletteRows = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A piece's palette with no simulation (the
/// explorer's cloth switch, **OURS**). One matrix per vertex, in this
/// part's layout (vertex `i` is group `i`): the vertex's own record group,
/// as `ClothSim::output` skins a locked vertex. So the rest mesh is drawn
/// on the posed skeleton and never goes missing. A vertex without a group,
/// or with one past the palette, takes the part's first palette (the cloth's
/// anchor).
#[must_use]
pub(crate) fn rest_palette(
    record: &ClothRecord,
    palette: &[crate::props::animation::PaletteRows],
) -> Vec<crate::props::animation::PaletteRows> {
    let anchor = palette.first().copied().unwrap_or(IDENTITY);
    (0..record.positions.len())
        .map(|k| {
            record
                .groups
                .get(k)
                .and_then(|&g| palette.get(usize::try_from(g).ok()?))
                .copied()
                .unwrap_or(anchor)
        })
        .collect()
}

/// Face normals accumulated into each vertex (`cross(p1 - p0, p2 - p0)` per
/// triangle), normalised.
#[must_use]
pub(crate) fn normals(positions: &[[f32; 3]], indices: &[u16]) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0_f32; 3]; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let at = |k: usize| {
            tri.get(k)
                .and_then(|&i| positions.get(usize::from(i)))
                .copied()
        };
        let (Some(p0), Some(p1), Some(p2)) = (at(0), at(1), at(2)) else {
            continue;
        };
        let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        for &i in tri {
            if let Some(acc) = out.get_mut(usize::from(i)) {
                for (a, c) in acc.iter_mut().zip(n) {
                    *a += c;
                }
            }
        }
    }
    for n in &mut out {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 {
            for c in n.iter_mut() {
                *c /= len;
            }
        }
    }
    out
}

/// Whether `record` draws both sides.
#[must_use]
pub(crate) const fn double_sided(record: &ClothRecord) -> bool {
    record.flags & CLOTH_DOUBLE_SIDED != 0
}

/// `record` at rest as a part (the caller fills the fields its material
/// gives). `None` for an empty piece.
#[must_use]
pub(crate) fn part(record: &ClothRecord) -> Option<GeometryPart> {
    let count = record.positions.len();
    if count == 0 || record.indices.is_empty() {
        return None;
    }
    let rest_normals = normals(&record.positions, &record.indices);
    let sides: &[f32] = if double_sided(record) {
        &[1.0, -1.0]
    } else {
        &[1.0]
    };
    let mut vertices = Vec::with_capacity(
        count
            .saturating_mul(usize::from(STRIDE))
            .saturating_mul(sides.len()),
    );
    for &side in sides {
        for (i, (p, n)) in record.positions.iter().zip(&rest_normals).enumerate() {
            for c in p {
                vertices.extend_from_slice(&c.to_le_bytes());
            }
            vertices.extend_from_slice(&u32::try_from(i).unwrap_or(u32::MAX).to_le_bytes());
            for c in n {
                vertices.extend_from_slice(&(c * side).to_le_bytes());
            }
            for set in 0..usize::from(UV_SETS) {
                for c in record.uv(i, set) {
                    vertices.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
    }
    let mut indices: Vec<u16> = record.indices.clone();
    if double_sided(record) {
        let offset = u16::try_from(count).ok()?;
        for tri in record.indices.as_chunks::<3>().0 {
            for &i in tri.iter().rev() {
                indices.push(i.checked_add(offset)?);
            }
        }
    }
    let (min, max) = record.positions.iter().fold(
        ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
        |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
                [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
            )
        },
    );
    let index_bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    Some(GeometryPart {
        desc: MeshDesc {
            vertex_count: u32::try_from(count.saturating_mul(sides.len())).ok()?,
            stride: NonZeroU16::new(STRIDE)?,
            position_offset: POSITION_AT,
            group_offset: NonZeroU16::new(GROUP_AT),
            normal_offset: NonZeroU16::new(NORMAL_AT),
            texcoord0_offset: NonZeroU16::new(UV_AT),
            texcoord1_offset: NonZeroU16::new(UV_AT + UV_LEN),
            texcoord2_offset: NonZeroU16::new(UV_AT + 2 * UV_LEN),
            texcoord3_offset: NonZeroU16::new(UV_AT + 3 * UV_LEN),
            texcoord4_offset: None,
            texcoord5_offset: None,
            tangent_offset: None,
            bitangent_offset: None,
            index_count: u32::try_from(indices.len()).ok()?,
            index_width: 2,
        },
        geoset: CLOTH_GEOSET,
        palette: None,
        atlas_slot: None,
        base_texture: None,
        blend: BlendInputs::default(),
        stages: crate::part_stages::MaterialStages::default(),
        vertices,
        seams: Vec::new(),
        indices: index_bytes,
        lods: None,
        min,
        max,
    })
}

/// Appends `record`'s LOD 1 triangles (both sides for a double-sided piece)
/// after `part`'s, and sets its LOD windows: LOD 0 the record's, LOD 1 and
/// 2 the reduced ones (the client's far cloth is LOD 1 at both). Unchanged for
/// a record without a LOD 1.
pub(crate) fn add_lod(part: &mut GeometryPart, record: &ClothRecord) {
    let Some(lod) = record.lod.as_deref() else {
        return;
    };
    let Ok(offset) = u16::try_from(record.positions.len()) else {
        return;
    };
    let mut reduced = lod.indices.clone();
    if double_sided(record) {
        for tri in lod.indices.as_chunks::<3>().0 {
            for &i in tri.iter().rev() {
                let Some(back) = i.checked_add(offset) else {
                    return;
                };
                reduced.push(back);
            }
        }
    }
    let (Ok(first), Ok(count)) = (
        u32::try_from(part.indices.len() >> 1),
        u32::try_from(reduced.len()),
    ) else {
        return;
    };
    part.indices
        .extend(reduced.iter().flat_map(|i| i.to_le_bytes()));
    part.desc.index_count = first.saturating_add(count);
    part.lods = Some([(0, first), (first, count), (first, count)]);
}

#[cfg(test)]
mod tests;
