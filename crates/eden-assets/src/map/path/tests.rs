// Fixture builders count bytes and cast small lengths into the `u16`/`u32`
// count fields the format uses; the payloads here are tens of bytes, so
// neither the casts nor the arithmetic can go anywhere. Float comparison
// is *exact* on purpose: every float below is a value this parser copies
// through unchanged, so a tolerance would let a field permutation that is
// wrong by one field pass unnoticed.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::float_cmp
)]

use eden_core::CursorErrorKind;

use super::{
    Counts, FAST_SAVE_SEQUENCE, HEADER_LEN, IndexKind, MIN_PAYLOAD_LEN, MIN_PLANE_LEN, NodeRef,
    OBSTACLE_CELL_DISK_LEN, OBSTACLE_DISK_LEN, Obstacle, ObstacleCell, PATH_MAGIC, PATH_VERSION,
    POLY_DECLARED_LEN, POLY_DISK_LEN, PORTAL_DISK_LEN, PORTAL_TRAPEZOID_DISK_LEN, PathChunk,
    PathError, Plane, Portal, SINK_NODE_DISK_LEN, SinkNode, TRAPEZOID_DISK_LEN, Trapezoid,
    VECTOR_DISK_LEN, X_NODE_DISK_LEN, XNode, Y_NODE_DISK_LEN, YNode, resolve_child,
};

/// One sub-record: tag byte, declared size, payload. `declared` is
/// separate from `payload.len()` because the two differ for tag 11 and
/// because a mismatch is a case worth building deliberately.
fn record(tag: u8, declared: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&declared.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// A sub-record whose declared size is its payload length — every record
/// in the format except tag 11.
fn exact(tag: u8, payload: &[u8]) -> Vec<u8> {
    record(tag, payload.len() as u32, payload)
}

fn le32(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

fn le16(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

/// A 44-byte trapezoid record. `floats` is in **disk** order:
/// `YT, YB, XTL, XTR, XBL, XBR`.
fn trapezoid_bytes(neighbours: [u32; 4], portals: [u16; 2], floats: [f32; 6]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in neighbours {
        out.extend_from_slice(&le32(n));
    }
    for p in portals {
        out.extend_from_slice(&le16(p));
    }
    for f in floats {
        out.extend_from_slice(&f.to_le_bytes());
    }
    assert_eq!(out.len(), TRAPEZOID_DISK_LEN);
    out
}

/// A 16-byte X-node record.
fn x_node_bytes(pos: u32, endpoint: u32, left: u32, right: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [pos, endpoint, left, right] {
        out.extend_from_slice(&le32(v));
    }
    out
}

/// A 12-byte Y-node record.
fn y_node_bytes(pos: u32, above: u32, below: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [pos, above, below] {
        out.extend_from_slice(&le32(v));
    }
    out
}

/// A 9-byte portal record.
fn portal_bytes(
    trapezoid_count: u16,
    trapezoid_start: u16,
    neighbour_plane: u16,
    shared_id: u16,
    flags: u8,
) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [trapezoid_count, trapezoid_start, neighbour_plane, shared_id] {
        out.extend_from_slice(&le16(v));
    }
    out.push(flags);
    assert_eq!(out.len(), PORTAL_DISK_LEN);
    out
}

/// One plane's ten records, built from raw arrays so a test can put a
/// hostile value in any of them.
#[derive(Default)]
struct PlaneSpec {
    polys: Vec<[u8; POLY_DISK_LEN]>,
    vectors: Vec<[f32; 2]>,
    trapezoids: Vec<Vec<u8>>,
    root: u8,
    x_nodes: Vec<Vec<u8>>,
    y_nodes: Vec<Vec<u8>>,
    sinks: Vec<u32>,
    portal_trapezoids: Vec<u32>,
    portals: Vec<Vec<u8>>,
    /// Overrides tag 11's declared size, which is the one record where
    /// the declared size is not the consumed length.
    poly_declared: Option<u32>,
    /// Replaces one of tag 0's eight counts, so a test can make a single
    /// count disagree with the array that follows it while every other
    /// record in the plane stays well formed.
    count_override: Option<(usize, u32)>,
}

impl PlaneSpec {
    /// The smallest self-consistent plane: one Y-node root over one sink
    /// naming the plane's single trapezoid.
    fn simple() -> Self {
        Self {
            vectors: vec![[1.0, 2.0]],
            trapezoids: vec![trapezoid_bytes(
                [u32::MAX; 4],
                [u16::MAX; 2],
                [8.0, 4.0, 0.0, 2.0, 1.0, 3.0],
            )],
            root: 1,
            y_nodes: vec![y_node_bytes(0, 0x8000_0000, u32::MAX)],
            sinks: vec![0],
            ..Self::default()
        }
    }

    fn counts(&self) -> [u32; 8] {
        let mut counts = [
            self.polys.len() as u32,
            self.vectors.len() as u32,
            self.trapezoids.len() as u32,
            self.x_nodes.len() as u32,
            self.y_nodes.len() as u32,
            self.sinks.len() as u32,
            self.portals.len() as u32,
            self.portal_trapezoids.len() as u32,
        ];
        if let Some((slot, value)) = self.count_override {
            *counts.get_mut(slot).unwrap() = value;
        }
        counts
    }

    fn bytes(&self) -> Vec<u8> {
        let mut header = Vec::new();
        for c in self.counts() {
            header.extend_from_slice(&le32(c));
        }
        let mut out = exact(super::TAG_PLANE_HEADER, &header);

        let mut polys = Vec::new();
        for p in &self.polys {
            polys.extend_from_slice(p);
        }
        let declared = self
            .poly_declared
            .unwrap_or((self.polys.len() * POLY_DECLARED_LEN) as u32);
        out.extend(record(super::TAG_POLYS, declared, &polys));

        let mut vectors = Vec::new();
        for v in &self.vectors {
            vectors.extend_from_slice(&v[0].to_le_bytes());
            vectors.extend_from_slice(&v[1].to_le_bytes());
        }
        out.extend(exact(super::TAG_VECTORS, &vectors));
        out.extend(exact(super::TAG_TRAPEZOIDS, &self.trapezoids.concat()));
        out.extend(exact(super::TAG_ROOT, &[self.root]));
        out.extend(exact(super::TAG_X_NODES, &self.x_nodes.concat()));
        out.extend(exact(super::TAG_Y_NODES, &self.y_nodes.concat()));
        let sinks: Vec<u8> = self.sinks.iter().flat_map(|s| le32(*s)).collect();
        out.extend(exact(super::TAG_SINK_NODES, &sinks));
        let table: Vec<u8> = self
            .portal_trapezoids
            .iter()
            .flat_map(|t| le32(*t))
            .collect();
        out.extend(exact(super::TAG_PORTAL_TRAPEZOIDS, &table));
        out.extend(exact(super::TAG_PORTALS, &self.portals.concat()));
        out
    }
}

/// The tag-13 obstacle record's contents.
#[derive(Default)]
struct ObstacleSpec {
    width: u16,
    height: u16,
    cells: Vec<(u8, u16)>,
    obstacles: Vec<[f32; 3]>,
}

impl ObstacleSpec {
    fn bytes(&self) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&le16(self.width));
        body.extend_from_slice(&le16(self.height));
        body.extend_from_slice(&le16(self.obstacles.len() as u16));
        for (count, first) in &self.cells {
            body.push(*count);
            body.extend_from_slice(&le16(*first));
        }
        for o in &self.obstacles {
            for f in o {
                body.extend_from_slice(&f.to_le_bytes());
            }
        }
        exact(super::TAG_OBSTACLES, &body)
    }
}

/// A whole chunk payload.
fn chunk(planes: &[PlaneSpec], props: &[u16], obstacles: &ObstacleSpec) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&le32(PATH_MAGIC));
    out.extend_from_slice(&le32(PATH_VERSION));
    out.extend_from_slice(&le32(1));
    out.extend(exact(super::TAG_PREAMBLE, &[]));

    let mut body = le32(planes.len() as u32).to_vec();
    for p in planes {
        body.extend(p.bytes());
    }
    out.extend(exact(super::TAG_PLANES, &body));

    let mut table = le16(props.len() as u16).to_vec();
    for p in props {
        table.extend_from_slice(&le16(*p));
    }
    out.extend(exact(super::TAG_PROP_INDICES, &table));

    out.extend(obstacles.bytes());

    let mut checksum = le32(0xDEAD_BEEF).to_vec();
    checksum.push(1);
    out.extend(exact(super::TAG_CHECKSUM, &checksum));
    out.extend(exact(super::TAG_END, &[]));
    out
}

/// The smallest payload the format admits: no planes, no props, no
/// obstacles.
fn minimal() -> Vec<u8> {
    chunk(&[], &[], &ObstacleSpec::default())
}

/// One plane, self-consistent, with nothing hostile in it.
fn one_plane() -> Vec<u8> {
    chunk(&[PlaneSpec::simple()], &[], &ObstacleSpec::default())
}

#[test]
fn minimum_valid_input_is_exactly_the_documented_length() {
    let buf = minimal();
    assert_eq!(
        buf.len(),
        MIN_PAYLOAD_LEN,
        "MIN_PAYLOAD_LEN must equal the smallest payload the format admits"
    );
    // Pinned as a literal so a framing regression cannot quietly move the
    // floor and the constant together: 12 header + 5 (tag 7) + 9 (tag 8,
    // plane_count = 0) + 7 (tag 12) + 11 (tag 13) + 10 (tag 14) + 5
    // (tag 0xFF).
    assert_eq!(MIN_PAYLOAD_LEN, 59);
    let chunk = PathChunk::parse(&buf).unwrap();
    assert_eq!(chunk.planes, []);
    assert_eq!(chunk.consumed_bytes, buf.len());
    // A chunk of just the 12-byte header is structurally well formed and
    // still not loadable -- it needs the preamble record.
    assert!(matches!(
        PathChunk::parse(buf.get(..HEADER_LEN).unwrap()),
        Err(PathError::Cursor(_))
    ));
}

#[test]
fn minimum_plane_length_is_what_bounds_the_plane_count() {
    let empty = PlaneSpec {
        root: 1,
        y_nodes: vec![y_node_bytes(0, u32::MAX, u32::MAX)],
        vectors: vec![[0.0, 0.0]],
        ..PlaneSpec::default()
    };
    // The floor itself: every array empty. Y-nodes and vectors are only
    // present above because a root must resolve, so subtract them back
    // out to get the constant's own case.
    let floor = PlaneSpec {
        root: 1,
        ..PlaneSpec::default()
    };
    assert_eq!(floor.bytes().len(), MIN_PLANE_LEN);
    assert_eq!(MIN_PLANE_LEN, 83);
    // ...and that floor is rejected, because its root names an empty
    // array. It is a *length* bound, not a validity claim.
    let buf = chunk(&[floor], &[], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::IndexOutOfRange {
            kind: IndexKind::Root,
            ..
        })
    ));
    let buf = chunk(&[empty], &[], &ObstacleSpec::default());
    let parsed = PathChunk::parse(&buf).unwrap();
    assert_eq!(parsed.planes.len(), 1);
}

#[test]
fn a_plane_count_no_buffer_could_satisfy_is_rejected_before_allocating() {
    // The headline allocation lever: `plane_count` is a u32 with no bound
    // in the format. 4 billion planes at 83 bytes each is ~356 GB of
    // input that does not exist.
    let mut out = Vec::new();
    out.extend_from_slice(&le32(PATH_MAGIC));
    out.extend_from_slice(&le32(PATH_VERSION));
    out.extend_from_slice(&le32(1));
    out.extend(exact(super::TAG_PREAMBLE, &[]));
    out.extend(exact(super::TAG_PLANES, &le32(u32::MAX)));
    let err = PathChunk::parse(&out).unwrap_err();
    let PathError::Cursor(e) = err else {
        panic!("expected a bounded cursor error, got {err:?}");
    };
    assert_eq!(
        e.kind,
        CursorErrorKind::ImplausibleCount {
            count: u32::MAX,
            stride: MIN_PLANE_LEN as u32,
            available: 0,
        },
        "the plane count must be rejected as a named, bounded error -- \
         not as some truncation several gigabytes later"
    );
}

#[test]
fn an_absurd_array_count_is_rejected_before_allocating() {
    // The second multiplicative layer: the tag-0 header's eight u32s.
    // Every one of them goes through `bounded_count` before a Vec is
    // sized, so each is rejected against the bytes actually left.
    let strides = [
        (0_usize, POLY_DISK_LEN),
        (1, VECTOR_DISK_LEN),
        (2, TRAPEZOID_DISK_LEN),
        (3, X_NODE_DISK_LEN),
        (4, Y_NODE_DISK_LEN),
        (5, SINK_NODE_DISK_LEN),
        (6, PORTAL_DISK_LEN),
        (7, PORTAL_TRAPEZOID_DISK_LEN),
    ];
    for (slot, stride) in strides {
        let spec = PlaneSpec {
            count_override: Some((slot, u32::MAX)),
            ..PlaneSpec::simple()
        };
        let buf = chunk(&[spec], &[], &ObstacleSpec::default());
        let err = PathChunk::parse(&buf).unwrap_err();
        let PathError::Cursor(e) = err else {
            panic!("count slot {slot}: expected a bounded cursor error, got {err:?}");
        };
        let CursorErrorKind::ImplausibleCount {
            count,
            stride: reported,
            available,
        } = e.kind
        else {
            panic!(
                "count slot {slot}: expected ImplausibleCount, got {:?}",
                e.kind
            );
        };
        assert_eq!(count, u32::MAX, "count slot {slot}");
        assert_eq!(
            usize::try_from(reported).unwrap(),
            stride,
            "count slot {slot} must be bounded against its own stride"
        );
        assert!(
            usize::try_from(available).unwrap() < buf.len(),
            "count slot {slot} must be bounded against the bytes actually left"
        );
    }
}

/// The maximum-allocation answer, pinned. The module docs' point 2 quotes
/// `3 * input.len()`; this is where that number comes from, and adding a
/// field to any record moves it here first.
#[test]
fn maximum_allocation_is_bounded_by_three_times_the_input() {
    // Layer 1: per-record expansion from disk to memory. Every array is
    // bounded by its own record length, so the heap it contributes is the
    // record's bytes times this ratio.
    let widths = [
        ("poly", POLY_DISK_LEN, size_of::<[u8; POLY_DISK_LEN]>()),
        ("trapezoid", TRAPEZOID_DISK_LEN, size_of::<Trapezoid>()),
        ("x-node", X_NODE_DISK_LEN, size_of::<XNode>()),
        ("y-node", Y_NODE_DISK_LEN, size_of::<YNode>()),
        ("sink node", SINK_NODE_DISK_LEN, size_of::<SinkNode>()),
        (
            "portal trapezoid",
            PORTAL_TRAPEZOID_DISK_LEN,
            size_of::<u32>(),
        ),
        ("portal", PORTAL_DISK_LEN, size_of::<Portal>()),
        ("obstacle", OBSTACLE_DISK_LEN, size_of::<Obstacle>()),
        (
            "obstacle cell",
            OBSTACLE_CELL_DISK_LEN,
            size_of::<ObstacleCell>(),
        ),
    ];
    for (what, disk, mem) in widths {
        // 2x, not the 3x of the whole-chunk bound: the docs say "the
        // widest expansion from disk to memory is 2x", which a record at
        // 2.5x would break while staying inside the chunk bound.
        assert!(
            mem <= disk.saturating_mul(2),
            "{what}: {mem} bytes in memory from {disk} on disk exceeds the \
             2x the module docs quote as the widest per-record expansion"
        );
    }
    // The trapezoid array is the format's largest, and it is exactly 1x. That
    // is why its sentinels are raw fields with accessors: `[Option<u32>; 4]`
    // alone would take it to 64 bytes.
    assert_eq!(size_of::<Trapezoid>(), TRAPEZOID_DISK_LEN);
    // The widest expansion in the chunk is 2x, at the two node records.
    assert_eq!(size_of::<XNode>(), X_NODE_DISK_LEN * 2);
    assert_eq!(size_of::<YNode>(), Y_NODE_DISK_LEN * 2);

    // Layer 2: the per-plane fixed overhead, against the 83 bytes a plane
    // costs even when every array in it is empty. This is the ratio that
    // bounds `Vec<Plane>` itself.
    // The docs quote "a ratio under 2.4", not the chunk's 3x: 2.4 as the
    // product 12/5, so no integer division rounds it. A 200-byte `Plane`
    // is inside 3x and outside the sentence the docs actually make.
    assert!(
        size_of::<Plane>().saturating_mul(5) <= MIN_PLANE_LEN.saturating_mul(12),
        "Plane is {} bytes against a {MIN_PLANE_LEN}-byte minimum plane, \
         past the 2.4 ratio the module docs quote",
        size_of::<Plane>()
    );

    // The tag-1 vector pool contributes nothing at all: it is borrowed
    // from the input and never retained.
    let mut spec = PlaneSpec::simple();
    spec.vectors = vec![[1.0, 2.0]; 64];
    spec.x_nodes = vec![x_node_bytes(0, 1, u32::MAX, u32::MAX)];
    let parsed = PathChunk::parse(&chunk(&[spec], &[], &ObstacleSpec::default())).unwrap();
    let plane = parsed.planes.first().unwrap();
    assert_eq!(plane.x_nodes.len(), 1);
    // Nothing on `Plane` holds the pool; the only trace of it is the
    // resolved coordinates inside the nodes.
    assert_eq!(plane.x_nodes.first().unwrap().pos, [1.0, 2.0]);
}

#[test]
fn tag_eleven_declares_twice_what_it_consumes() {
    // A record whose declared size is not its length. Declared is poly_count *
    // 16; consumed is poly_count * 8. A parser that skips by the declared size
    // lands 24 bytes into the vector record and desynchronises the whole plane.
    let mut spec = PlaneSpec::simple();
    spec.polys = vec![[1, 2, 3, 4, 5, 6, 7, 8], [9, 10, 11, 12, 13, 14, 15, 16]];
    spec.vectors = vec![[1.0, 2.0], [3.0, 4.0], [5.0, 6.0]];
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    let parsed = PathChunk::parse(&buf).unwrap();
    let plane = parsed.planes.first().unwrap();
    assert_eq!(plane.polys.len(), 2);
    assert_eq!(*plane.polys.first().unwrap(), [1, 2, 3, 4, 5, 6, 7, 8]);
    // The walk stayed in sync: everything after tag 11 parsed, and the
    // payload was consumed exactly.
    assert_eq!(plane.trapezoids.len(), 1);
    assert_eq!(parsed.consumed_bytes, buf.len());

    // And the equality is enforced in the direction that matters: a
    // record declaring `poly_count * 8` -- the *consumed* length -- is
    // rejected rather than followed.
    let mut spec = PlaneSpec::simple();
    spec.polys = vec![[0; POLY_DISK_LEN]];
    spec.poly_declared = Some(POLY_DISK_LEN as u32);
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::SizeMismatch {
            tag: 11,
            declared: 8,
            computed: 16,
        })
    ));
}

#[test]
fn a_declared_size_is_a_bound_and_is_checked_against_the_buffer() {
    // `cursor + declared <= end` is checked. Tag 11 is the case where that
    // check does real work even though the record consumes half of what it
    // declares.
    let mut spec = PlaneSpec::simple();
    spec.polys = vec![[0; POLY_DISK_LEN]];
    spec.poly_declared = Some(1_000_000);
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::DeclaredSizeOverruns {
            tag: 11,
            declared: 1_000_000,
            ..
        })
    ));
}

#[test]
fn the_disk_field_order_is_permuted_into_runtime_order() {
    // Disk order is YT, YB, XTL, XTR, XBL, XBR. Reading it straight
    // through into a struct laid out XTL, XTR, YT, XBL, XBR, YB
    // misaligns by one field and yields plausible floats -- so every one
    // of the six is checked against a distinct value.
    let mut spec = PlaneSpec::simple();
    spec.trapezoids = vec![trapezoid_bytes(
        [u32::MAX; 4],
        [u16::MAX; 2],
        [10.0, 20.0, 30.0, 40.0, 50.0, 60.0],
    )];
    let parsed = PathChunk::parse(&chunk(&[spec], &[], &ObstacleSpec::default())).unwrap();
    let t = *parsed.planes.first().unwrap().trapezoids.first().unwrap();
    assert_eq!(t.y_top, 10.0);
    assert_eq!(t.y_bottom, 20.0);
    assert_eq!(t.x_top_left, 30.0);
    assert_eq!(t.x_top_right, 40.0);
    assert_eq!(t.x_bottom_left, 50.0);
    assert_eq!(t.x_bottom_right, 60.0);
}

#[test]
fn the_four_neighbour_slots_are_two_above_then_two_below() {
    // Every link is reciprocated. The API says so, rather than leaving four
    // positional slots -- which is how OpenTyria ended up naming them
    // top_left/top_right.
    let t = Trapezoid {
        neighbours: [7, Trapezoid::NO_NEIGHBOUR, 9, 11],
        portals: [Trapezoid::NO_PORTAL, 3],
        x_top_left: 0.0,
        x_top_right: 0.0,
        y_top: 0.0,
        x_bottom_left: 0.0,
        x_bottom_right: 0.0,
        y_bottom: 0.0,
    };
    assert_eq!(t.above(), [Some(7), None]);
    assert_eq!(t.below(), [Some(9), Some(11)]);
    assert_eq!(t.left_portal(), None);
    assert_eq!(t.right_portal(), Some(3));
}

#[test]
fn x_node_direction_is_the_endpoint_minus_the_position() {
    // The file stores an absolute endpoint as a second pool index.
    // Copying it through gives a tree that still runs and partitions
    // space wrongly -- the "plausibly wrong" failure.
    let mut spec = PlaneSpec::simple();
    spec.vectors = vec![[10.0, 20.0], [13.0, 24.0]];
    spec.x_nodes = vec![x_node_bytes(0, 1, u32::MAX, u32::MAX)];
    let parsed = PathChunk::parse(&chunk(&[spec], &[], &ObstacleSpec::default())).unwrap();
    let x = *parsed.planes.first().unwrap().x_nodes.first().unwrap();
    assert_eq!(x.pos, [10.0, 20.0]);
    assert_eq!(x.dir, [3.0, 4.0], "dir must be endpoint - pos");
}

#[test]
fn child_indices_are_tagged_by_bit_thirty_one_alone_for_sinks() {
    // GWToolbox++ records the index as `raw & 0x3FFF_FFFF`, which agrees
    // for X and Y and is wrong for any sink index >= 0x4000_0000. No
    // retail sink reaches that, so the mask is benign on retail data and
    // wrong on the format.
    let counts = Counts {
        poly: 0,
        vector: 0,
        trapezoid: 0,
        x_node: 2,
        y_node: 2,
        sink_node: 0x5000_0000,
        portal: 0,
        portal_trapezoid: 0,
    };
    assert_eq!(resolve_child(u32::MAX, &counts).unwrap(), None);
    assert_eq!(resolve_child(1, &counts).unwrap(), Some(NodeRef::X(1)));
    assert_eq!(
        resolve_child(0x4000_0001, &counts).unwrap(),
        Some(NodeRef::Y(1))
    );
    // The divergent case: a sink index of 0x4000_0000. Under the tag
    // rule it is sink 0x4000_0000; under GWTB's mask it would be sink 0.
    assert_eq!(
        resolve_child(0xC000_0000, &counts).unwrap(),
        Some(NodeRef::Sink(0x4000_0000))
    );
}

#[test]
fn an_out_of_range_child_index_is_rejected() {
    let mut spec = PlaneSpec::simple();
    // The plane has one Y-node and one sink; this names sink 5.
    spec.y_nodes = vec![y_node_bytes(0, 0x8000_0005, u32::MAX)];
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::IndexOutOfRange {
            kind: IndexKind::Child,
            index: 5,
            count: 1,
        })
    ));
}

#[test]
fn an_out_of_range_vector_pool_index_is_rejected() {
    let mut spec = PlaneSpec::simple();
    spec.y_nodes = vec![y_node_bytes(9, 0x8000_0000, u32::MAX)];
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::IndexOutOfRange {
            kind: IndexKind::Vector,
            index: 9,
            count: 1,
        })
    ));
}

/// The two indices that are easy to leave unchecked: they go straight to an
/// array and retail data never trips them, so they need a test.
#[test]
fn the_two_indices_the_client_leaves_unchecked_are_checked_here() {
    let mut spec = PlaneSpec::simple();
    spec.sinks = vec![0xFFFF_FFF0];
    // The root selects the Y-node, whose child names sink 0, so the sink
    // array still has to be non-empty and in range as a *node*; what is
    // hostile is the trapezoid it points at.
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(
        matches!(
            PathChunk::parse(&buf),
            Err(PathError::IndexOutOfRange {
                kind: IndexKind::SinkTrapezoid,
                index: 0xFFFF_FFF0,
                count: 1,
            })
        ),
        "SinkNode.trapezoid is unchecked in the client and must not be here"
    );

    let mut spec = PlaneSpec::simple();
    spec.portal_trapezoids = vec![0xFFFF_FFF0];
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(
        matches!(
            PathChunk::parse(&buf),
            Err(PathError::IndexOutOfRange {
                kind: IndexKind::PortalTrapezoid,
                index: 0xFFFF_FFF0,
                count: 1,
            })
        ),
        "the tag-10 table is unchecked in the client and must not be here"
    );
}

#[test]
fn an_out_of_range_trapezoid_neighbour_is_rejected() {
    let mut spec = PlaneSpec::simple();
    spec.trapezoids = vec![trapezoid_bytes(
        [u32::MAX, 4, u32::MAX, u32::MAX],
        [u16::MAX; 2],
        [0.0; 6],
    )];
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::IndexOutOfRange {
            kind: IndexKind::Neighbour,
            index: 4,
            count: 1,
        })
    ));
}

#[test]
fn a_portal_run_past_the_end_of_the_table_is_rejected() {
    // `start + count <= portal_trapezoid_count`: the two disk fields are a
    // (count, offset) pair.
    let mut spec = PlaneSpec::simple();
    spec.portal_trapezoids = vec![0, 0];
    spec.portals = vec![portal_bytes(2, 1, 0, 7, 0)];
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::IndexOutOfRange {
            kind: IndexKind::PortalRun,
            index: 3,
            count: 2,
        })
    ));

    // And a run that fits resolves to the right slice.
    let mut spec = PlaneSpec::simple();
    spec.portal_trapezoids = vec![0, 0, 0];
    spec.portals = vec![portal_bytes(2, 1, 0, 7, 0)];
    let parsed = PathChunk::parse(&chunk(&[spec], &[], &ObstacleSpec::default())).unwrap();
    let plane = parsed.planes.first().unwrap();
    let portal = plane.portals.first().unwrap();
    assert_eq!(plane.portal_trapezoids(portal).unwrap().len(), 2);
    assert_eq!(
        portal.shared_id, 7,
        "shared_id is opaque and not decremented"
    );
    assert_eq!(portal.flags, 0);
}

/// A portal pairs on `(neighbour_plane, shared_id)` and the plane is not
/// bounded, so a portal naming a plane past the count loads, unpaired (the
/// bloat writes one, `read_portal`).
#[test]
fn a_portal_naming_a_plane_that_does_not_exist_loads_unbounded() {
    let mut spec = PlaneSpec::simple();
    spec.portals = vec![portal_bytes(0, 0, 3, 1, 0)];
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    let parsed = PathChunk::parse(&buf).expect("the client loads it");
    let portal = parsed.planes.first().and_then(|p| p.portals.first());
    assert_eq!(portal.map(|p| p.neighbour_plane), Some(3));
}

#[test]
fn the_root_selector_names_a_type_and_must_resolve() {
    // Retail uses 1 (y-node); 0 and 2 are allowed by the format.
    for (selector, expected) in [
        (0_u8, NodeRef::X(0)),
        (1, NodeRef::Y(0)),
        (2, NodeRef::Sink(0)),
    ] {
        let mut spec = PlaneSpec::simple();
        spec.root = selector;
        spec.x_nodes = vec![x_node_bytes(0, 0, u32::MAX, u32::MAX)];
        let parsed = PathChunk::parse(&chunk(&[spec], &[], &ObstacleSpec::default())).unwrap();
        assert_eq!(parsed.planes.first().unwrap().root, expected);
    }

    let mut spec = PlaneSpec::simple();
    spec.root = 3;
    assert!(matches!(
        PathChunk::parse(&chunk(&[spec], &[], &ObstacleSpec::default())),
        Err(PathError::BadRootSelector { found: 3 })
    ));

    // A root naming element 0 of an empty array would dangle. Eden rejects
    // it -- a residual risk stated in the module docs, since no retail plane
    // does this.
    let mut spec = PlaneSpec::simple();
    spec.root = 0;
    assert!(matches!(
        PathChunk::parse(&chunk(&[spec], &[], &ObstacleSpec::default())),
        Err(PathError::IndexOutOfRange {
            kind: IndexKind::Root,
            count: 0,
            ..
        })
    ));
}

#[test]
fn plane_layers_are_a_run_local_counter_not_the_plane_index() {
    // GWToolbox++ gives `zplane` as `i - 1`, which is right only when no
    // prop contributes two consecutive planes -- and many retail maps
    // contain such runs.
    let planes: Vec<PlaneSpec> = (0..5).map(|_| PlaneSpec::simple()).collect();
    // Entry [0] is a placeholder; then prop 4 contributes three planes and
    // prop 9 one.
    let buf = chunk(&planes, &[0, 4, 4, 4, 9], &ObstacleSpec::default());
    let parsed = PathChunk::parse(&buf).unwrap();
    let bindings: Vec<_> = parsed.planes.iter().map(|p| p.binding).collect();
    assert_eq!(
        bindings.first().unwrap().as_ref(),
        None,
        "plane 0 is ground"
    );
    let layers: Vec<_> = bindings
        .iter()
        .skip(1)
        .map(|b| {
            let b = b.unwrap();
            (b.prop, b.layer)
        })
        .collect();
    assert_eq!(layers, vec![(4, 0), (4, 1), (4, 2), (9, 0)]);
}

#[test]
fn a_prop_index_table_longer_than_the_plane_list_is_rejected() {
    // The table cannot name more planes than the chunk has.
    let buf = chunk(&[PlaneSpec::simple()], &[0, 1, 2], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::PropIndexCountExceedsPlanes {
            count: 3,
            plane_count: 1,
        })
    ));
}

#[test]
fn obstacles_decode_with_their_grid_and_their_runs_checked() {
    let spec = ObstacleSpec {
        width: 2,
        height: 1,
        cells: vec![(1, 0), (1, 1)],
        obstacles: vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
    };
    let parsed = PathChunk::parse(&chunk(&[], &[], &spec)).unwrap();
    let grid = &parsed.obstacles;
    assert_eq!((grid.width, grid.height), (2, 1));
    assert_eq!(grid.cells.len(), 2);
    assert_eq!(
        *grid.cells.first().unwrap(),
        ObstacleCell { first: 0, count: 1 }
    );
    assert_eq!(
        *grid.obstacles.last().unwrap(),
        Obstacle {
            x: 4.0,
            y: 5.0,
            radius: 6.0
        }
    );

    // A cell run past the end of the obstacle array.
    let spec = ObstacleSpec {
        width: 1,
        height: 1,
        cells: vec![(3, 0)],
        obstacles: vec![[1.0, 2.0, 3.0]],
    };
    assert!(matches!(
        PathChunk::parse(&chunk(&[], &[], &spec)),
        Err(PathError::IndexOutOfRange {
            kind: IndexKind::ObstacleRun,
            index: 3,
            count: 1,
        })
    ));
}

#[test]
fn an_obstacle_grid_larger_than_the_buffer_is_rejected_before_allocating() {
    // width * height is two u16s, so the cell count alone reaches 4.29 G
    // -- 12.9 GB of 3-byte cells claimed by a 6-byte header.
    let mut body = Vec::new();
    body.extend_from_slice(&le16(u16::MAX));
    body.extend_from_slice(&le16(u16::MAX));
    body.extend_from_slice(&le16(0));
    let mut out = Vec::new();
    out.extend_from_slice(&le32(PATH_MAGIC));
    out.extend_from_slice(&le32(PATH_VERSION));
    out.extend_from_slice(&le32(1));
    out.extend(exact(super::TAG_PREAMBLE, &[]));
    out.extend(exact(super::TAG_PLANES, &le32(0)));
    out.extend(exact(super::TAG_PROP_INDICES, &le16(0)));
    out.extend(exact(super::TAG_OBSTACLES, &body));
    let err = PathChunk::parse(&out).unwrap_err();
    let PathError::Cursor(e) = err else {
        panic!("expected a bounded cursor error, got {err:?}");
    };
    assert!(matches!(
        e.kind,
        CursorErrorKind::ImplausibleCount {
            stride: OBSTACLE_CELL_DISK_LEN_U32,
            ..
        }
    ));
}

const OBSTACLE_CELL_DISK_LEN_U32: u32 = OBSTACLE_CELL_DISK_LEN as u32;

#[test]
fn the_header_is_checked_before_anything_else() {
    let mut buf = minimal();
    buf.splice(..4, le32(0xDEAD_BEEF));
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::BadMagic { found: 0xDEAD_BEEF })
    ));

    let mut buf = minimal();
    buf.splice(4..8, le32(11));
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::UnsupportedVersion { found: 11 })
    ));
    // Not a minimum: a *newer* version is refused too, because an unknown
    // version would change strides silently.
    let mut buf = minimal();
    buf.splice(4..8, le32(13));
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::UnsupportedVersion { found: 13 })
    ));

    let mut buf = minimal();
    buf.splice(8..12, le32(FAST_SAVE_SEQUENCE));
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::FastSaveSequence)
    ));
}

#[test]
fn a_record_out_of_the_fixed_import_order_is_rejected() {
    // The records come in a fixed order.
    let mut buf = one_plane();
    let tag_seven = HEADER_LEN;
    assert_eq!(*buf.get(tag_seven).unwrap(), 7);
    *buf.get_mut(tag_seven).unwrap() = 6;
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::UnexpectedTag {
            expected: 7,
            found: 6
        })
    ));
}

#[test]
fn a_stage_one_chunk_is_rejected() {
    // Retail ships every map twice. The stage-1 copy has a `u8 version`
    // where stage 2 has a `u32` and carries no plane stream at all. It must
    // not accidentally parse as a truncated stage-2 chunk.
    let mut buf = le32(PATH_MAGIC).to_vec();
    buf.push(12);
    buf.extend_from_slice(&le32(1));
    buf.push(7);
    assert!(PathChunk::parse(&buf).is_err());
}

#[test]
fn truncation_at_every_length_fails_cleanly() {
    let full = one_plane();
    for n in 0..full.len() {
        let err = PathChunk::parse(full.get(..n).unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PathError::Cursor(_)
                    | PathError::UnexpectedTag { .. }
                    | PathError::SizeMismatch { .. }
                    | PathError::DeclaredSizeOverruns { .. }
            ),
            "a truncated payload must fail as truncation or as a framing \
             mismatch, not as bad data (len {n}): {err:?}"
        );
    }
}

#[test]
fn a_count_disagreeing_with_its_record_size_is_rejected() {
    // The equality that lets every allocation be sized from a record
    // length the walk has already bounded.
    // Two trapezoids claimed, one present. The claim is small enough that
    // the buffer could still hold it, so this reaches the equality check
    // rather than being stopped earlier as an implausible count -- which
    // is the case the equality exists for.
    let spec = PlaneSpec {
        count_override: Some((2, 2)),
        ..PlaneSpec::simple()
    };
    let buf = chunk(&[spec], &[], &ObstacleSpec::default());
    assert!(matches!(
        PathChunk::parse(&buf),
        Err(PathError::SizeMismatch {
            tag: 2,
            declared: 44,
            computed: 88,
        })
    ));
}

#[test]
fn a_well_formed_payload_is_consumed_exactly() {
    // Retail has no trailing bytes. Reported, not enforced.
    let buf = one_plane();
    let parsed = PathChunk::parse(&buf).unwrap();
    assert_eq!(parsed.consumed_bytes, buf.len());
    assert_eq!(parsed.checksum, 0xDEAD_BEEF);
    assert!(parsed.checksum_flag);

    let mut with_tail = buf.clone();
    with_tail.extend_from_slice(&[0xAA; 16]);
    let parsed = PathChunk::parse(&with_tail).unwrap();
    assert_eq!(
        parsed.consumed_bytes,
        buf.len(),
        "trailing bytes are reported, not consumed"
    );
}
