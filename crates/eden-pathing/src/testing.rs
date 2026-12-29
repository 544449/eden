//! The synthetic navmesh builder other crates' tests share: cells, planes with
//! their point-location DAG and portals, and a map over them.
//!
//! Compiled for this crate's tests and, behind the `test-support` feature, for
//! the tests of a crate that turns it on in its `[dev-dependencies]`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::missing_panics_doc
)]
#![allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    clippy::unnecessary_wraps,
    reason = "the fixture builder halves small, non-empty index ranges"
)]
#![allow(
    clippy::float_cmp,
    reason = "the fixture writes its edges exactly and matches them exactly"
)]
#![allow(
    missing_docs,
    missing_debug_implementations,
    reason = "a hidden test builder, not API"
)]

use eden_assets::map::metadata::{
    MAP_PARAMETERS_MAGIC, MAP_PARAMETERS_STAMP_KEY, MAP_PARAMETERS_VERSION,
};
use eden_assets::map::path::{PATH_MAGIC, PATH_VERSION};
use eden_assets::map::{
    ChunkId, ChunkTag, NodeRef, ObstacleGrid, PathChunk, Plane, Portal, SinkNode, Trapezoid,
    WorldRect, XNode, YNode, write_container,
};

use crate::PathMap;

/// An axis-aligned or sloped cell: `(xbl, xbr, yb, xtl, xtr, yt)`.
pub type Cell = (f32, f32, f32, f32, f32, f32);

pub fn rect(x0: f32, x1: f32, y0: f32, y1: f32) -> Cell {
    (x0, x1, y0, x0, x1, y1)
}

/// A portal spec: which cells carry it on which side, and where it leads.
pub struct PortalSpec {
    pub cells: Vec<u32>,
    pub right: bool,
    pub run: Vec<u32>,
    pub neighbour_plane: u16,
    pub shared_id: u16,
    pub flags: u8,
}

/// Builds a plane: neighbour links from shared horizontal edges, and a
/// point-location DAG of Y-slabs split by X-nodes on each cell's sloped sides,
/// with null children outside every cell (as the client's DAG has).
pub fn plane(cells: &[Cell], portals: &[PortalSpec]) -> Plane {
    let mut traps: Vec<Trapezoid> = cells
        .iter()
        .map(|&(xbl, xbr, yb, xtl, xtr, yt)| Trapezoid {
            neighbours: [Trapezoid::NO_NEIGHBOUR; 4],
            portals: [Trapezoid::NO_PORTAL; 2],
            x_top_left: xtl,
            x_top_right: xtr,
            y_top: yt,
            x_bottom_left: xbl,
            x_bottom_right: xbr,
            y_bottom: yb,
        })
        .collect();
    for i in 0..traps.len() {
        for j in 0..traps.len() {
            let (a, b) = (traps[i], traps[j]);
            // b above a: b's bottom edge on a's top edge, overlapping.
            if b.y_bottom == a.y_top
                && b.x_bottom_left.max(a.x_top_left) < b.x_bottom_right.min(a.x_top_right)
            {
                let slot = usize::from(traps[i].neighbours[0] != Trapezoid::NO_NEIGHBOUR);
                traps[i].neighbours[slot] = u32::try_from(j).unwrap();
                let slot = 2 + usize::from(traps[j].neighbours[2] != Trapezoid::NO_NEIGHBOUR);
                traps[j].neighbours[slot] = u32::try_from(i).unwrap();
            }
        }
    }
    let mut table = Vec::new();
    let mut records = Vec::new();
    for (k, spec) in portals.iter().enumerate() {
        let k = u16::try_from(k).unwrap();
        for &c in &spec.cells {
            traps[c as usize].portals[usize::from(spec.right)] = k;
        }
        records.push(Portal {
            trapezoid_start: u16::try_from(table.len()).unwrap(),
            trapezoid_count: u16::try_from(spec.run.len()).unwrap(),
            neighbour_plane: spec.neighbour_plane,
            shared_id: spec.shared_id,
            flags: spec.flags,
        });
        table.extend_from_slice(&spec.run);
    }
    let mut dag = Dag::default();
    let root = dag.build(&traps);
    Plane {
        binding: None,
        root: root.unwrap_or(NodeRef::Sink(0)),
        polys: Vec::new(),
        trapezoids: traps,
        x_nodes: dag.x,
        y_nodes: dag.y,
        sink_nodes: dag.sink,
        portal_trapezoids: table,
        portals: records,
    }
}

#[derive(Default)]
struct Dag {
    x: Vec<XNode>,
    y: Vec<YNode>,
    sink: Vec<SinkNode>,
}

impl Dag {
    fn build(&mut self, traps: &[Trapezoid]) -> Option<NodeRef> {
        let mut slabs: Vec<(f32, f32)> = traps.iter().map(|t| (t.y_bottom, t.y_top)).collect();
        slabs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        slabs.dedup();
        let lo = slabs.first()?.0;
        let hi = slabs.last()?.1;
        let inner = self.slabs(traps, &slabs);
        // Nothing below the lowest edge or above the highest.
        let top = self.ynode(hi, None, inner);
        self.ynode(lo, top, None)
    }

    fn slabs(&mut self, traps: &[Trapezoid], slabs: &[(f32, f32)]) -> Option<NodeRef> {
        if slabs.len() == 1 {
            let (yb, yt) = slabs[0];
            let mut cells: Vec<u32> = (0..traps.len())
                .filter(|&i| traps[i].y_bottom == yb && traps[i].y_top == yt)
                .map(|i| u32::try_from(i).unwrap())
                .collect();
            cells.sort_by(|&a, &b| {
                traps[a as usize]
                    .x_bottom_left
                    .partial_cmp(&traps[b as usize].x_bottom_left)
                    .unwrap()
            });
            return self.cells(traps, &cells);
        }
        let mid = slabs.len() / 2;
        let split = slabs[mid].0;
        let below = self.slabs(traps, &slabs[..mid]);
        let above = self.slabs(traps, &slabs[mid..]);
        self.ynode(split, above, below)
    }

    /// Cells of one slab, sorted by x; `c < 0` (right of an upward edge) is
    /// the X-node's `left` child.
    fn cells(&mut self, traps: &[Trapezoid], cells: &[u32]) -> Option<NodeRef> {
        if cells.len() == 1 {
            let t = traps[cells[0] as usize];
            self.sink.push(SinkNode {
                trapezoid: cells[0],
            });
            let sink = NodeRef::Sink(u32::try_from(self.sink.len() - 1).unwrap());
            let right_edge = self.xnode(
                [t.x_bottom_right, t.y_bottom],
                [t.x_top_right, t.y_top],
                None,
                Some(sink),
            );
            return self.xnode(
                [t.x_bottom_left, t.y_bottom],
                [t.x_top_left, t.y_top],
                right_edge,
                None,
            );
        }
        let k = cells.len() / 2;
        let t = traps[cells[k] as usize];
        let right_of = self.cells(traps, &cells[k..]);
        let left_of = self.cells(traps, &cells[..k]);
        self.xnode(
            [t.x_bottom_left, t.y_bottom],
            [t.x_top_left, t.y_top],
            right_of,
            left_of,
        )
    }

    fn xnode(
        &mut self,
        from: [f32; 2],
        to: [f32; 2],
        right_of: Option<NodeRef>,
        left_of: Option<NodeRef>,
    ) -> Option<NodeRef> {
        self.x.push(XNode {
            pos: from,
            dir: [to[0] - from[0], to[1] - from[1]],
            left: right_of,
            right: left_of,
        });
        Some(NodeRef::X(u32::try_from(self.x.len() - 1).unwrap()))
    }

    fn ynode(&mut self, y: f32, above: Option<NodeRef>, below: Option<NodeRef>) -> Option<NodeRef> {
        // x = -inf: a point on the line goes above (the lexicographic rule).
        self.y.push(YNode {
            pos: [f32::NEG_INFINITY, y],
            above,
            below,
        });
        Some(NodeRef::Y(u32::try_from(self.y.len() - 1).unwrap()))
    }
}

pub fn map(planes: Vec<Plane>) -> PathMap {
    PathMap::new(PathChunk {
        sequence: 0,
        planes,
        obstacles: ObstacleGrid::default(),
        checksum: 0,
        checksum_flag: false,
        consumed_bytes: 0,
    })
    .unwrap()
}

/// Plane 0 x 0..100 with a right portal into plane 1 x 100..200.
pub fn two_planes(flags: u8) -> PathMap {
    map(vec![
        plane(
            &[rect(0.0, 100.0, 0.0, 100.0)],
            &[PortalSpec {
                cells: vec![0],
                right: true,
                run: vec![0],
                neighbour_plane: 1,
                shared_id: 7,
                flags,
            }],
        ),
        plane(
            &[rect(100.0, 200.0, 0.0, 100.0)],
            &[PortalSpec {
                cells: vec![0],
                right: false,
                run: vec![0],
                neighbour_plane: 0,
                shared_id: 7,
                flags: 0,
            }],
        ),
    ])
}

// ---- map containers ----------------------------------------------------------

/// `eden_assets::map::path`'s record tags (private there): the preamble,
/// the planes, the prop indices, the obstacles, the checksum, the end.
const TAG_PREAMBLE: u8 = 7;
const TAG_PLANES: u8 = 8;
const TAG_PROP_INDICES: u8 = 12;
const TAG_OBSTACLES: u8 = 13;
const TAG_CHECKSUM: u8 = 14;
const TAG_END: u8 = 0xFF;

/// A tagged record: tag, `u32` length, payload.
pub fn record(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&u32::try_from(payload.len()).expect("small").to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// The smallest `Path` payload the format admits — no planes, no props, no
/// obstacles — carrying `sequence` in its header, so a test can tell two
/// records apart.
pub fn empty_path(sequence: u32) -> Vec<u8> {
    path_payload(sequence, &[], &[])
}

/// A `Path` payload carrying `sequence`, `planes` (each [`one_cell_plane`]'s
/// records) and the prop-index table `props`; no obstacles.
pub fn path_payload(sequence: u32, planes: &[Vec<u8>], props: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    for word in [PATH_MAGIC, PATH_VERSION, sequence] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend(record(TAG_PREAMBLE, &[]));
    let mut body = u32::try_from(planes.len())
        .expect("small")
        .to_le_bytes()
        .to_vec();
    body.extend(planes.concat());
    out.extend(record(TAG_PLANES, &body));
    let mut table = u16::try_from(props.len())
        .expect("small")
        .to_le_bytes()
        .to_vec();
    table.extend(props.iter().flat_map(|p| p.to_le_bytes()));
    out.extend(record(TAG_PROP_INDICES, &table));
    // Width, height and obstacle count, all zero.
    out.extend(record(TAG_OBSTACLES, &[0; 6]));
    let mut checksum = 0_u32.to_le_bytes().to_vec();
    checksum.push(1);
    out.extend(record(TAG_CHECKSUM, &checksum));
    out.extend(record(TAG_END, &[]));
    out
}

/// `eden_assets::map::path`'s per-plane record tags (private there).
const TAG_PLANE_HEADER: u8 = 0;
const TAG_VECTORS: u8 = 1;
const TAG_TRAPEZOIDS: u8 = 2;
const TAG_ROOT: u8 = 3;
const TAG_X_NODES: u8 = 4;
const TAG_Y_NODES: u8 = 5;
const TAG_SINK_NODES: u8 = 6;
const TAG_PORTALS: u8 = 9;
const TAG_PORTAL_TRAPEZOIDS: u8 = 10;
const TAG_POLYS: u8 = 11;

/// The smallest self-consistent plane: one Y-node root over one sink naming
/// the plane's single trapezoid (`eden_assets`' `PlaneSpec::simple`).
pub fn one_cell_plane() -> Vec<u8> {
    let words = |w: &[u32]| w.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    // Polys, vectors, trapezoids, X-nodes, Y-nodes, sinks, portals, portal
    // trapezoids.
    let mut out = record(TAG_PLANE_HEADER, &words(&[0, 1, 1, 0, 1, 1, 0, 0]));
    out.extend(record(TAG_POLYS, &[]));
    out.extend(record(
        TAG_VECTORS,
        &words(&[1.0_f32.to_bits(), 2.0_f32.to_bits()]),
    ));
    // No neighbours, both portal halves `0xFFFF`, then `YT, YB, XTL, XTR,
    // XBL, XBR`.
    let mut cell = words(&[u32::MAX; 5]);
    cell.extend(words(&[8.0, 4.0, 0.0, 2.0, 1.0, 3.0].map(f32::to_bits)));
    out.extend(record(TAG_TRAPEZOIDS, &cell));
    // Root selector 1: Y-node 0, above it sink 0, nothing below.
    out.extend(record(TAG_ROOT, &[1]));
    out.extend(record(TAG_X_NODES, &[]));
    out.extend(record(TAG_Y_NODES, &words(&[0, 0x8000_0000, u32::MAX])));
    out.extend(record(TAG_SINK_NODES, &words(&[0])));
    out.extend(record(TAG_PORTAL_TRAPEZOIDS, &[]));
    out.extend(record(TAG_PORTALS, &[]));
    out
}

/// Two one-cell planes, plane 1 bound to prop 7 (the table's entry `[0]` is
/// the placeholder the loader skips): the one binding the pick reads.
pub fn bound_path(sequence: u32) -> Vec<u8> {
    path_payload(sequence, &[one_cell_plane(), one_cell_plane()], &[0, 7])
}

/// A Map Parameters payload with `rect` (flags and stamp zero).
pub fn parameters(rect: WorldRect) -> Vec<u8> {
    let mut out = MAP_PARAMETERS_MAGIC.to_le_bytes().to_vec();
    out.push(MAP_PARAMETERS_VERSION);
    for v in [rect.min_x, rect.min_y, rect.max_x, rect.max_y] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&0_u32.to_le_bytes());
    for _ in 0..4 {
        out.extend_from_slice(&MAP_PARAMETERS_STAMP_KEY.to_le_bytes());
    }
    out
}

pub fn tag_id(base: ChunkTag) -> ChunkId {
    ChunkId {
        base,
        variant: 0,
        stage: 0,
    }
}

/// The type byte retail map containers carry (`MapChunks::container_type`).
const MAP_CONTAINER_TYPE: u8 = 3;

/// The variant bit that marks a chunk's path-table sibling
/// (`ChunkId::is_path_table`).
pub const PATH_TABLE_VARIANT: u8 = 1;

pub fn container(chunks: &[(ChunkId, &[u8])]) -> Vec<u8> {
    write_container(MAP_CONTAINER_TYPE, chunks).expect("small chunks")
}

pub fn path_id(variant: u8) -> ChunkId {
    ChunkId {
        base: ChunkTag::Path,
        variant,
        stage: 0,
    }
}
