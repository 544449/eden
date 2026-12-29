//! A geoset's adjacency, as the reducer reads it: which vertices weld into one
//! position, and each triangle edge's neighbour across it.
//!
//! The weld visits vertices in order. A vertex joins the first earlier position
//! (in creation order) whose bucket key is the vertex's key minus one, the key,
//! or the key plus one, and whose stored squared distance is not above
//! [`super::WELD_EPSILON`] squared; else it starts a new position stored under
//! its key minus one. The key is the truncated `f64` `((x + y) + z) / bucket`,
//! `bucket = WELD_EPSILON * WELD_BUCKET_SCALE` stored. A position lists its
//! vertices newest first.

use std::collections::HashMap;

use super::{WELD_BUCKET_SCALE, WELD_EPSILON, store};

/// What the reducer's mesh build reads from the adjacency.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adjacency {
    /// Per triangle edge (`p0p1, p1p2, p2p0`), the first triangle holding the
    /// reverse edge by vertex index, or `-1`.
    pub by_vertex: Vec<i32>,
    /// The same by welded position.
    pub by_position: Vec<i32>,
    /// Every welded position with two or more vertices, in creation order,
    /// its vertices newest first.
    pub groups: Vec<Vec<u16>>,
}

/// One welded position.
struct Weld {
    /// The position of the vertex that created it.
    pos: [f32; 3],
    /// Its vertices, newest first.
    members: Vec<u16>,
}

/// The client's float-to-integer truncation, low 32 bits; out of range and
/// NaN give `0`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the client's truncation and its low word"
)]
fn truncate_low(x: f64) -> u32 {
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if x.abs() < LIMIT {
        (x as i64) as u32
    } else {
        0
    }
}

/// The weld: each vertex's position id, and the positions.
fn weld(positions: &[[f32; 3]]) -> (Vec<usize>, Vec<Weld>) {
    let bucket = f64::from(store(
        f64::from(WELD_EPSILON) * f64::from(WELD_BUCKET_SCALE),
    ));
    let eps_sq = store(f64::from(WELD_EPSILON) * f64::from(WELD_EPSILON));
    let mut welds: Vec<Weld> = Vec::new();
    let mut by_key: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut ids = Vec::with_capacity(positions.len());
    for (i, &p) in positions.iter().enumerate() {
        let [x, y, z] = p.map(f64::from);
        let first = truncate_low(((y + x) + z) / bucket).wrapping_sub(1);
        let near = |w: &Weld| {
            let d = [w.pos[0] - p[0], w.pos[1] - p[1], w.pos[2] - p[2]].map(f64::from);
            // Not farther than the epsilon (a NaN distance welds, as the client's compare).
            let dist = store((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]);
            eps_sq.partial_cmp(&dist) != Some(std::cmp::Ordering::Less)
        };
        let found = (0..3u32).find_map(|k| {
            let key = first.wrapping_add(k);
            by_key
                .get(&key)?
                .iter()
                .copied()
                .find(|&w| welds.get(w).is_some_and(near))
        });
        let index = u16::try_from(i).unwrap_or(u16::MAX);
        let id = if let Some(w) = found {
            if let Some(weld) = welds.get_mut(w) {
                weld.members.insert(0, index);
            }
            w
        } else {
            let id = welds.len();
            welds.push(Weld {
                pos: p,
                members: vec![index],
            });
            by_key.entry(first).or_default().push(id);
            id
        };
        ids.push(id);
    }
    (ids, welds)
}

/// The adjacency of `indices` (whole triangles) over `positions`; `None` when
/// an index is past the last position.
#[must_use]
pub fn adjacency(positions: &[[f32; 3]], indices: &[u16]) -> Option<Adjacency> {
    let (shared, welds) = weld(positions);
    let tris: Vec<[usize; 3]> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(usize::from))
        .collect();
    let pos_of = |v: usize| shared.get(v).copied();
    let mut first_by_position: HashMap<(usize, usize), i32> = HashMap::new();
    let mut first_by_vertex: HashMap<(usize, usize), i32> = HashMap::new();
    for (t, tri) in tris.iter().enumerate() {
        let t = i32::try_from(t).ok()?;
        let [p0, p1, p2] = *tri;
        for (a, b) in [(p0, p1), (p1, p2), (p2, p0)] {
            first_by_position
                .entry((pos_of(a)?, pos_of(b)?))
                .or_insert(t);
            first_by_vertex.entry((a, b)).or_insert(t);
        }
    }
    let mut out = Adjacency::default();
    for &[p0, p1, p2] in &tris {
        for (a, b) in [(p0, p1), (p1, p2), (p2, p0)] {
            let by_pos = first_by_position.get(&(pos_of(b)?, pos_of(a)?));
            out.by_position.push(by_pos.copied().unwrap_or(-1));
            out.by_vertex
                .push(first_by_vertex.get(&(b, a)).copied().unwrap_or(-1));
        }
    }
    out.groups = welds
        .into_iter()
        .filter(|w| w.members.len() >= 2)
        .map(|w| w.members)
        .collect();
    Some(out)
}
