//! The map builder's export: one plane's ten records (the path chunk's layout).
//!
//! Precision: the only arithmetic is narrowing `f64` to `f32`
//! (round-to-nearest, Rust `as f32`).

use super::{Builder, FLAG_EXPORT_VISIT, Kind};
use crate::map::bloat::path::{PathBloatError, put_record};

/// The plane header record and its eight count words.
const TAG_HEADER: u8 = 0;
const HEADER_WORDS: usize = 8;
/// Flood points: declared 16 bytes each, written 8 (the client's bug).
const TAG_FLOODS: u8 = 11;
const FLOOD_DECLARED: u32 = 16;
const TAG_VERTICES: u8 = 1;
const TAG_TRAPEZOIDS: u8 = 2;
const TAG_ROOT: u8 = 3;
const TAG_X_NODES: u8 = 4;
const TAG_Y_NODES: u8 = 5;
const TAG_SINKS: u8 = 6;
const TAG_PORTAL_TRAPS: u8 = 10;
const TAG_PORTALS: u8 = 9;
/// Header word slots.
const WORD_FLOODS: usize = 0;
const WORD_VERTICES: usize = 1;
const WORD_TRAPEZOIDS: usize = 2;
const WORD_X: usize = 3;
const WORD_Y: usize = 4;
const WORD_SINKS: usize = 5;
const WORD_PORTALS: usize = 6;
const WORD_PORTAL_TRAPS: usize = 7;
/// The first typed index of each node kind.
const FIRST_X: u32 = 0;
const FIRST_Y: u32 = 0x4000_0000;
const FIRST_SINK: u32 = 0x8000_0000;
/// A missing neighbour or child.
const NONE: u32 = u32::MAX;
/// The most trapezoids one portal side may list (the client asserts past it).
const MAX_PORTAL_RUN: u16 = 0x3ff;
/// Bytes of one record's `u8 tag, u32 size` head.
const RECORD_HEAD: usize = 5;
/// Bytes of a `u32` word.
const WORD: usize = 4;
/// Bytes of one exported vertex, trapezoid, X node, Y node and portal.
const VERTEX_LEN: usize = 8;
const TRAPEZOID_LEN: usize = 44;
const X_LEN: usize = 16;
const Y_LEN: usize = 12;
const PORTAL_LEN: usize = 9;
/// A node's type byte in the root record.
const TYPE_X: u8 = 0;
const TYPE_Y: u8 = 1;
const TYPE_SINK: u8 = 2;

#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn f(v: f64) -> f32 {
    v as f32
}

fn u32_of(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The export walk (the root-node export): typed indices in DFS order, the
/// stack last in, first out, `left`/`above` pushed before `right`/`below`.
fn number_nodes(b: &mut Builder<'_>) -> Result<[Vec<usize>; 3], PathBloatError> {
    let mut lists: [Vec<usize>; 3] = Default::default();
    let mut next = [FIRST_X, FIRST_Y, FIRST_SINK];
    let mut stack = vec![b.root];
    while let Some(n) = stack.pop() {
        let node = b.nodes.get_mut(n).ok_or(PathBloatError::Build {
            reason: "a query node is missing",
        })?;
        if node.flags & FLAG_EXPORT_VISIT != 0 {
            continue;
        }
        let kind = match node.kind {
            Kind::X { left, right, .. } => {
                stack.extend(left);
                stack.extend(right);
                0
            }
            Kind::Y { above, below, .. } => {
                stack.extend(above);
                stack.extend(below);
                1
            }
            Kind::Sink { .. } => 2,
        };
        if let (Some(index), Some(list)) = (next.get_mut(kind), lists.get_mut(kind)) {
            node.index = *index;
            *index = index.wrapping_add(1);
            list.push(n);
        }
        node.flags |= FLAG_EXPORT_VISIT;
    }
    Ok(lists)
}

/// A child's typed index, or `NONE`.
fn child(b: &Builder<'_>, c: Option<usize>) -> u32 {
    c.and_then(|c| b.nodes.get(c)).map_or(NONE, |n| n.index)
}

/// A buffer for `n` records of `len` bytes.
fn buffer(n: usize, len: usize) -> Vec<u8> {
    Vec::with_capacity(n.saturating_mul(len))
}

/// The ten records of one plane, appended to `out`. Sets `b.failed` on an
/// infinite trapezoid bound, as the client does.
pub(in crate::map::bloat::path) fn export_plane(
    b: &mut Builder<'_>,
    out: &mut Vec<u8>,
) -> Result<(), PathBloatError> {
    let mut words = [0_u32; HEADER_WORDS];
    let header_at = out.len();
    put_record(out, TAG_HEADER, &[0; HEADER_WORDS * WORD]);

    // Floods.
    words[WORD_FLOODS] = u32_of(b.floods.len());
    out.push(TAG_FLOODS);
    out.extend_from_slice(
        &words[WORD_FLOODS]
            .wrapping_mul(FLOOD_DECLARED)
            .to_le_bytes(),
    );
    for p in &b.floods {
        out.extend_from_slice(&f(p[0]).to_le_bytes());
        out.extend_from_slice(&f(p[1]).to_le_bytes());
    }

    // Vertices.
    words[WORD_VERTICES] = u32_of(b.verts.list.len());
    let mut v = buffer(b.verts.list.len(), VERTEX_LEN);
    for p in &b.verts.list {
        v.extend_from_slice(&f(p[0]).to_le_bytes());
        v.extend_from_slice(&f(p[1]).to_le_bytes());
    }
    put_record(out, TAG_VERTICES, &v);

    words[WORD_TRAPEZOIDS] = export_trapezoids(b, out)?;
    let [x, y, sinks] = export_nodes(b, out)?;
    (words[WORD_X], words[WORD_Y], words[WORD_SINKS]) = (x, y, sinks);
    let [traps, portals] = export_portals(b, out)?;
    (words[WORD_PORTAL_TRAPS], words[WORD_PORTALS]) = (traps, portals);

    let words_at = header_at.saturating_add(RECORD_HEAD);
    for (i, w) in words.iter().enumerate() {
        let at = words_at.saturating_add(i.saturating_mul(WORD));
        if let Some(slot) = out.get_mut(at..at.saturating_add(WORD)) {
            slot.copy_from_slice(&w.to_le_bytes());
        }
    }
    Ok(())
}

/// The trapezoids, export indices first; returns their count.
fn export_trapezoids(b: &mut Builder<'_>, out: &mut Vec<u8>) -> Result<u32, PathBloatError> {
    let live = b.live_traps();
    for (i, &t) in live.iter().enumerate() {
        b.trap_mut(t)?.export = u32_of(i);
    }
    let mut v = buffer(live.len(), TRAPEZOID_LEN);
    for &t in &live {
        let tr = *b.trap(t)?;
        let idx = |n: Option<usize>| n.and_then(|n| b.traps.get(n)).map_or(NONE, |x| x.export);
        for n in tr.up.into_iter().chain(tr.lo) {
            v.extend_from_slice(&idx(n).to_le_bytes());
        }
        v.extend_from_slice(&tr.left_portal.to_le_bytes());
        v.extend_from_slice(&tr.right_portal.to_le_bytes());
        let (top, bottom) = (f(tr.top[1]), f(tr.bottom[1]));
        let (txl, txr) = (f(tr.top_x[0]), f(tr.top_x[1]));
        let (bxl, bxr) = (f(tr.bot_x[0]), f(tr.bot_x[1]));
        let txr2 = if txr < txl { txl } else { txr };
        let bxr2 = if bxr < bxl { bxl } else { bxr };
        let top2 = if top < bottom { bottom } else { top };
        for x in [top2, bottom, txl, txr2, bxl, bxr2] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        if txl == f32::NEG_INFINITY
            || txr2 == f32::INFINITY
            || bxl == f32::NEG_INFINITY
            || bxr2 == f32::INFINITY
            || top2 == f32::INFINITY
            || bottom == f32::NEG_INFINITY
        {
            b.failed = true;
        }
    }
    put_record(out, TAG_TRAPEZOIDS, &v);
    Ok(u32_of(live.len()))
}

/// The root, X, Y and sink records; returns the three counts.
fn export_nodes(b: &mut Builder<'_>, out: &mut Vec<u8>) -> Result<[u32; 3], PathBloatError> {
    let root_type = match b.nodes.get(b.root).map(|n| n.kind) {
        Some(Kind::X { .. }) => TYPE_X,
        Some(Kind::Y { .. }) => TYPE_Y,
        _ => TYPE_SINK,
    };
    put_record(out, TAG_ROOT, &[root_type]);
    let [xs, ys, sinks] = number_nodes(b)?;
    let mut v = buffer(xs.len(), X_LEN);
    for &n in &xs {
        let Some(Kind::X { seg, left, right }) = b.nodes.get(n).map(|m| m.kind) else {
            continue;
        };
        let a = b.verts.find(seg.a).ok_or(PathBloatError::Build {
            reason: "a segment start is not a vertex",
        })?;
        let e = b.verts.find(seg.b).ok_or(PathBloatError::Build {
            reason: "a segment end is not a vertex",
        })?;
        for w in [a, e, child(b, left), child(b, right)] {
            v.extend_from_slice(&w.to_le_bytes());
        }
    }
    put_record(out, TAG_X_NODES, &v);
    let mut v = buffer(ys.len(), Y_LEN);
    for &n in &ys {
        let Some(Kind::Y { p, above, below }) = b.nodes.get(n).map(|m| m.kind) else {
            continue;
        };
        let at = b.verts.find(p).ok_or(PathBloatError::Build {
            reason: "a Y node's point is not a vertex",
        })?;
        for w in [at, child(b, above), child(b, below)] {
            v.extend_from_slice(&w.to_le_bytes());
        }
    }
    put_record(out, TAG_Y_NODES, &v);
    let mut v = buffer(sinks.len(), WORD);
    for &n in &sinks {
        let Some(Kind::Sink { trap }) = b.nodes.get(n).map(|m| m.kind) else {
            continue;
        };
        v.extend_from_slice(&b.trap(trap)?.export.to_le_bytes());
    }
    put_record(out, TAG_SINKS, &v);
    Ok([u32_of(xs.len()), u32_of(ys.len()), u32_of(sinks.len())])
}

/// The portal trapezoids, then the portals; returns the two counts.
pub(super) fn export_portals(
    b: &Builder<'_>,
    out: &mut Vec<u8>,
) -> Result<[u32; 2], PathBloatError> {
    let mut v = buffer(b.portal_traps.len(), WORD);
    for &t in &b.portal_traps {
        v.extend_from_slice(&b.trap(t)?.export.to_le_bytes());
    }
    put_record(out, TAG_PORTAL_TRAPS, &v);
    let mut v = buffer(b.portals.len(), PORTAL_LEN);
    for p in &b.portals {
        let [n0, n1] = p.n;
        if n0 != 0 && n1 != 0 {
            return Err(PathBloatError::Build {
                reason: "a portal lists trapezoids on both sides",
            });
        }
        let (n, start) = if n0 != 0 {
            (n0, p.start[0])
        } else if n1 != 0 {
            (n1, p.start[1])
        } else {
            (0, 0)
        };
        // Compared before it is narrowed: the client stores the low word and
        // compares that, so a run of `0x1_0001`
        // passes there as 1. Eden refuses it; no retail plane comes near.
        let n = u16::try_from(n)
            .ok()
            .filter(|n| *n <= MAX_PORTAL_RUN)
            .ok_or(PathBloatError::Build {
                reason: "a portal's trapezoid run is too long",
            })?;
        let start = u16::try_from(start).map_err(|_| PathBloatError::FieldWidth { bits: 16 })?;
        v.extend_from_slice(&n.to_le_bytes());
        v.extend_from_slice(&start.to_le_bytes());
        v.extend_from_slice(&p.target.to_le_bytes());
        v.extend_from_slice(&p.id.to_le_bytes());
        v.push(p.side);
    }
    put_record(out, TAG_PORTALS, &v);
    Ok([u32_of(b.portal_traps.len()), u32_of(b.portals.len())])
}
