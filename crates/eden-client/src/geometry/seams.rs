//! **seam vertices** — how the client closes the cracks between a
//! character's body parts.
//!
//! A character is many model files (head, torso, arms, legs, …) pushed into
//! one composite model, and the client merges them into one geometry. Where two
//! parts meet, each file carries its own copy of the boundary vertices, and the
//! copies do not quite agree. The geoset's trailing `seam_count × 12`-byte
//! table names them: `{ u32 vertex index, u32 key_a, u32 key_b }`. Vertices
//! that share a key are one vertex on the body.
//!
//! In the client:
//!
//! - The combine walks the combined geometries in order, each one's geosets in
//!   order, and each geoset's vertices in order. A cursor walks the seam
//!   table beside them: a vertex whose index equals the current record's
//!   first word is a seam vertex, and the cursor then moves on one record.
//!   The table must therefore be sorted by vertex index; a record the cursor
//!   passes is never matched.
//! - A seam vertex is looked up by `(key_a, key_b)` in a hash table of seam
//!   vertices. **The first vertex with a key creates the entry and records its
//!   position and normal; later ones only join it.** Nothing averages.
//! - Every combined vertex that joined an entry is written with the **entry's**
//!   position and normal. So all copies end up bit-identical to the first: no gap,
//!   and no lighting line.
//! - A joining vertex whose texcoords match within the same combo set is also
//!   merged into one combined vertex. That changes only the index buffer, never
//!   the picture, and is not modelled.
//! - After the walk, every copy of a seam vertex is moved to one
//!   group, the union of its copies' transforms ([`regroup_seams`]). Without
//!   it the welded copies part under the pose: the see-through cracks.
//!
//! Every geoset entering a character combine carries `POSITION | GROUP |
//! NORMAL` (`MeshDesc::group_offset`'s docs); [`weld_seams`] uses the layout's
//! own offsets and skips a part without a normal.

use std::collections::HashMap;

use eden_assets::model::{GroupIndex, GroupTable, TransformId};

use super::GeometryPart;

/// Bytes per seam record: `{ vertex index, key_a, key_b }`.
pub(crate) const SEAM_RECORD_LEN: usize = 12;

/// Bytes of a position or a normal: three `f32`.
const VEC3_BYTES: usize = 12;

/// The geoset's seam table decoded: `[vertex index, key_a, key_b]` per
/// record, in file order. A trailing partial record is dropped (the
/// geoset parser has already bounded the table at `count × 12`).
#[must_use]
pub(crate) fn seam_records(bytes: &[u8]) -> Vec<[u32; 3]> {
    bytes
        .as_chunks::<SEAM_RECORD_LEN>()
        .0
        .iter()
        .map(|record| {
            let word = |i: usize| {
                let at = i.saturating_mul(4);
                record
                    .get(at..at.saturating_add(4))
                    .and_then(|w| <[u8; 4]>::try_from(w).ok())
                    .map_or(0, u32::from_le_bytes)
            };
            [word(0), word(1), word(2)]
        })
        .collect()
}

/// What [`weld_seams`] did, for a log line and a test.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SeamWeld {
    /// Distinct seam keys seen.
    pub(crate) keys: usize,
    /// Seam vertices matched by the cursor.
    pub(crate) vertices: usize,
    /// Of those, the ones that took another part's position or normal.
    pub(crate) moved: usize,
    /// The largest distance a position moved.
    pub(crate) max_shift: f32,
    /// The largest angle a normal turned, in degrees.
    pub(crate) max_turn: f32,
}

/// The combine and vertex creation on the seams of `parts`, in their order: every
/// seam vertex takes the position and normal of the first vertex with its
/// key (module docs). Moved parts get their boxes recomputed.
pub(crate) fn weld_seams(parts: &mut [GeometryPart]) -> SeamWeld {
    let mut first: HashMap<(u32, u32), ([u8; VEC3_BYTES], [u8; VEC3_BYTES])> = HashMap::new();
    let mut weld = SeamWeld::default();
    for part in parts.iter_mut() {
        if part.seams.is_empty() {
            continue;
        }
        let stride = usize::from(part.desc.stride.get());
        let at = usize::from(part.desc.position_offset);
        let Some(normal_at) = part.desc.normal_offset.map(|o| usize::from(o.get())) else {
            continue;
        };
        let mut cursor = part.seams.iter().peekable();
        let mut changed = false;
        for (index, vertex) in part.vertices.chunks_exact_mut(stride).enumerate() {
            let Some(&&[seam_vertex, key_a, key_b]) = cursor.peek() else {
                break;
            };
            if usize::try_from(seam_vertex).ok() != Some(index) {
                continue;
            }
            let _ = cursor.next();
            let (Some(position), Some(normal)) = (
                vertex
                    .get(at..at.saturating_add(VEC3_BYTES))
                    .and_then(|b| <[u8; VEC3_BYTES]>::try_from(b).ok()),
                vertex
                    .get(normal_at..normal_at.saturating_add(VEC3_BYTES))
                    .and_then(|b| <[u8; VEC3_BYTES]>::try_from(b).ok()),
            ) else {
                continue;
            };
            weld.vertices = weld.vertices.saturating_add(1);
            let entry = first.entry((key_a, key_b)).or_insert_with(|| {
                weld.keys = weld.keys.saturating_add(1);
                (position, normal)
            });
            if *entry != (position, normal) {
                weld.max_shift = weld.max_shift.max(distance(position, entry.0));
                weld.max_turn = weld.max_turn.max(angle(normal, entry.1));
                if let Some(slot) = vertex.get_mut(at..at.saturating_add(VEC3_BYTES)) {
                    slot.copy_from_slice(&entry.0);
                }
                if let Some(slot) = vertex.get_mut(normal_at..normal_at.saturating_add(VEC3_BYTES))
                {
                    slot.copy_from_slice(&entry.1);
                }
                weld.moved = weld.moved.saturating_add(1);
                changed = true;
            }
        }
        if changed && let Some((min, max)) = super::model::bounds(part.desc, &part.vertices) {
            part.min = min;
            part.max = max;
        }
    }
    weld
}

// The seam-group pass, which closes the body-part cracks.

/// The most transforms one group holds: the seam-group union stops there.
const MAX_SEAM_GROUP: usize = 4;

/// What [`regroup_seams`] did, for a log line and a test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SeamRegroup {
    /// Seam keys whose copies were given their union group.
    pub(crate) keys: usize,
    /// Seam vertices whose group changed.
    pub(crate) regrouped: usize,
    /// Groups appended to the parts' tables.
    pub(crate) added: usize,
    /// Keys whose union passed [`MAX_SEAM_GROUP`] transforms (the client drops
    /// the rest).
    pub(crate) overflowed: usize,
}

/// One seam vertex as the walk meets it: `(part, vertex, key, group)`.
type SeamCopy = (usize, usize, (u32, u32), u32);

/// The seam-group pass, after the vertex walk: every copy of a seam vertex is
/// skinned to **one** group, the union of the transforms all its copies' groups
/// name, so the copies stay together under any pose.
///
/// As in the client (the same order, `used` test, dedupe and cap of four):
///
/// - per seam vertex (Assumed: in the order the walk first meets them), its
///   copies in walk order and each copy's group's ids in order; an id joins the
///   union once, and only when the id is `used`, which at that point means
///   "named by a non-seam vertex's group" (the vertex walk marks each run's
///   group);
/// - past four the id is dropped;
/// - an empty union leaves the copies' groups as they are, and marks every
///   id those groups name `used` for the seam vertices after it;
/// - otherwise each copy's run moves to the group table's find-or-create
///   `(count, union)` of its output geometry (here: its part's table).
///
/// **Not modelled:** the walk's other `used` marks (cloth transforms and other
/// records): an id only those and seam vertices name is left out of the union
/// here. Whether a retail composite has one is not known.
pub(crate) fn regroup_seams(parts: &mut [GeometryPart], groups: &mut [GroupTable]) -> SeamRegroup {
    let mut out = SeamRegroup::default();
    if parts.len() != groups.len() {
        return out;
    }
    let (copies, mut used) = seam_copies(parts, groups);
    // The seam vertices in the order the walk first meets them, each with
    // its copies in walk order.
    let mut order: Vec<(u32, u32)> = Vec::new();
    let mut by_key: HashMap<(u32, u32), Vec<&SeamCopy>> = HashMap::new();
    for copy in &copies {
        by_key
            .entry(copy.2)
            .or_insert_with(|| {
                order.push(copy.2);
                Vec::new()
            })
            .push(copy);
    }
    let ids_of = |part: usize, group: u32| {
        groups
            .get(part)
            .and_then(|table| table.transforms_of(GroupIndex(group)))
            .unwrap_or_default()
    };
    // The union per key, one seam vertex after another.
    let mut unions: HashMap<(u32, u32), Vec<TransformId>> = HashMap::new();
    for key in order {
        let mut union = Vec::new();
        let mut overflow = false;
        let key_copies = by_key.get(&key).map_or(&[][..], Vec::as_slice);
        for &&(part, _, _, group) in key_copies {
            for &id in ids_of(part, group) {
                if !used.contains(&id) || union.contains(&id) {
                    continue;
                }
                if union.len() < MAX_SEAM_GROUP {
                    union.push(id);
                } else {
                    overflow = true;
                }
            }
        }
        if overflow {
            out.overflowed = out.overflowed.saturating_add(1);
        }
        // An empty union marks every id its copies'
        // groups name `used`, so a later seam vertex's union may take them.
        if union.is_empty() {
            for &&(part, _, _, group) in key_copies {
                used.extend(ids_of(part, group).iter().copied());
            }
        }
        unions.insert(key, union);
    }
    let mut tables: Vec<(Vec<u32>, Vec<u32>)> = groups
        .iter()
        .map(|t| {
            (
                t.transform_counts().iter().map(|&c| u32::from(c)).collect(),
                t.transform_ids().iter().map(|id| id.0).collect(),
            )
        })
        .collect();
    let mut keys = std::collections::HashSet::new();
    for &(part, vertex, key, group) in &copies {
        let Some(union) = unions.get(&key).filter(|u| !u.is_empty()) else {
            continue;
        };
        let wanted: Vec<u32> = union.iter().map(|id| id.0).collect();
        let (Some((counts, ids)), Some(p)) = (tables.get_mut(part), parts.get_mut(part)) else {
            continue;
        };
        let target = if let Some(g) = find_group(counts, ids, &wanted) {
            g
        } else {
            counts.push(u32::try_from(wanted.len()).unwrap_or(0));
            ids.extend_from_slice(&wanted);
            out.added = out.added.saturating_add(1);
            u32::try_from(counts.len().saturating_sub(1)).unwrap_or(u32::MAX)
        };
        keys.insert(key);
        if target != group && set_group(p, vertex, target) {
            out.regrouped = out.regrouped.saturating_add(1);
        }
    }
    out.keys = keys.len();
    for (table, (counts, ids)) in groups.iter_mut().zip(tables) {
        if let Some(rebuilt) = GroupTable::from_parts(&counts, &ids) {
            *table = rebuilt;
        }
    }
    out
}

/// The seam vertices of `parts` in walk order (the weld's cursor), and the
/// transform ids a non-seam vertex's group names (`used`).
fn seam_copies(
    parts: &[GeometryPart],
    groups: &[GroupTable],
) -> (Vec<SeamCopy>, std::collections::HashSet<TransformId>) {
    let mut copies = Vec::new();
    let mut used = std::collections::HashSet::new();
    for (index, (part, table)) in parts.iter().zip(groups).enumerate() {
        let Some(group_at) = part.desc.group_offset.map(|o| usize::from(o.get())) else {
            continue;
        };
        let stride = usize::from(part.desc.stride.get());
        let mut cursor = part.seams.iter().peekable();
        for (vertex, bytes) in part.vertices.chunks_exact(stride).enumerate() {
            let Some(group) = bytes
                .get(group_at..group_at.saturating_add(4))
                .and_then(|w| <[u8; 4]>::try_from(w).ok())
                .map(u32::from_le_bytes)
            else {
                continue;
            };
            match cursor.peek() {
                Some(&&[seam_vertex, key_a, key_b])
                    if usize::try_from(seam_vertex).ok() == Some(vertex) =>
                {
                    let _ = cursor.next();
                    copies.push((index, vertex, (key_a, key_b), group));
                }
                _ => used.extend(
                    table
                        .transforms_of(GroupIndex(group))
                        .unwrap_or_default()
                        .iter()
                        .copied(),
                ),
            }
        }
    }
    (copies, used)
}

/// The first group of a table (`counts`, flattened `ids`) whose ids are
/// exactly `wanted`, in order.
fn find_group(counts: &[u32], ids: &[u32], wanted: &[u32]) -> Option<u32> {
    let mut start = 0_usize;
    for (g, &count) in counts.iter().enumerate() {
        let end = start.saturating_add(usize::try_from(count).unwrap_or(0));
        if ids.get(start..end) == Some(wanted) {
            return u32::try_from(g).ok();
        }
        start = end;
    }
    None
}

/// Writes `group` into `part`'s vertex `vertex`; `false` when it has no
/// group word.
fn set_group(part: &mut GeometryPart, vertex: usize, group: u32) -> bool {
    let Some(group_at) = part.desc.group_offset.map(|o| usize::from(o.get())) else {
        return false;
    };
    let at = vertex
        .saturating_mul(usize::from(part.desc.stride.get()))
        .saturating_add(group_at);
    match part.vertices.get_mut(at..at.saturating_add(4)) {
        Some(slot) => {
            slot.copy_from_slice(&group.to_le_bytes());
            true
        }
        None => false,
    }
}

/// The angle between two little-endian `f32` triples, in degrees (0 when
/// either is zero).
fn angle(a: [u8; VEC3_BYTES], b: [u8; VEC3_BYTES]) -> f32 {
    let (a, b) = (vec3(a), vec3(b));
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let len = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
        * (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
    if len > 0.0 {
        (dot / len).clamp(-1.0, 1.0).acos().to_degrees()
    } else {
        0.0
    }
}

/// A little-endian `f32` triple.
fn vec3(v: [u8; VEC3_BYTES]) -> [f32; 3] {
    let read = |i: usize| {
        let at = i.saturating_mul(4);
        v.get(at..at.saturating_add(4))
            .and_then(|w| <[u8; 4]>::try_from(w).ok())
            .map_or(0.0, f32::from_le_bytes)
    };
    [read(0), read(1), read(2)]
}

/// Euclidean distance between two little-endian `f32` triples.
fn distance(a: [u8; VEC3_BYTES], b: [u8; VEC3_BYTES]) -> f32 {
    let (a, b) = (vec3(a), vec3(b));
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y) * (x - y))
        .sum::<f32>()
        .sqrt()
}

#[cfg(test)]
mod tests;
