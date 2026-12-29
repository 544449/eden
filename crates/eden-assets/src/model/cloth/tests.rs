// Test scaffolding only: the arithmetic below sizes synthetic records from
// literal counts, where an overflow would be a bug in the test.
#![allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]

use super::{
    CLOTH_PROLOGUE_LEN, CLOTH_RECORD_IN_LEN, CLOTH_RECORD_OUT_LEN, ClothError,
    FLAG_BLOCK_C_PER_VERTEX, FLAG_NO_REDUCTION, MAX_UV_SETS, expand_cloth, rest_length,
};

/// A unit quad as two triangles, four vertices, one UV set.
///
/// `(0,0) (1,0) (0,1) (1,1)`, triangles `(0,1,2)` and `(2,1,3)`, so the two
/// share the directed edge `1->2` / `2->1` and the bend pass has something
/// to find.
struct Quad {
    flags: u8,
    bend: u8,
    lock_count: u16,
    soft_locks: Vec<(u16, u8)>,
}

impl Quad {
    fn new() -> Self {
        Self {
            flags: 0,
            bend: 1,
            lock_count: 2,
            soft_locks: Vec::new(),
        }
    }

    fn positions() -> [[f32; 3]; 4] {
        [
            [0.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [0.0, 4.0, 0.0],
            [3.0, 4.0, 0.0],
        ]
    }

    fn record(&self) -> Vec<u8> {
        let indices: [u16; 6] = [0, 1, 2, 2, 1, 3];
        let mut r = Vec::new();
        r.extend_from_slice(&0u32.to_le_bytes()); // count_a
        r.extend_from_slice(&0u32.to_le_bytes()); // count_b
        r.extend_from_slice(&0xDEAD_BEEFu32.to_le_bytes()); // +0x08
        r.push(self.flags);
        r.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // +0x0D
        r.push(0xAB); // +0x11
        r.push(self.bend);
        r.push(1); // one UV set
        r.extend_from_slice(&4u16.to_le_bytes()); // vertex_count
        r.extend_from_slice(&6u32.to_le_bytes()); // index_count
        r.extend_from_slice(&self.lock_count.to_le_bytes());
        r.push(0); // obstacle_count
        let soft = u16::try_from(self.soft_locks.len()).expect("test fixture is small");
        r.extend_from_slice(&soft.to_le_bytes());
        assert_eq!(r.len(), CLOTH_RECORD_IN_LEN);

        // Block C: `lock_count` or `vertex_count` u32s.
        let block_c = if self.flags & FLAG_BLOCK_C_PER_VERTEX == 0 {
            self.lock_count
        } else {
            4
        };
        for i in 0..block_c {
            r.extend_from_slice(&u32::from(i).to_le_bytes());
        }
        for p in Self::positions() {
            for c in p {
                r.extend_from_slice(&c.to_le_bytes());
            }
            r.extend_from_slice(&[0u8; 8]); // the UV set
        }
        for i in indices {
            r.extend_from_slice(&i.to_le_bytes());
        }
        for &(v, w) in &self.soft_locks {
            r.extend_from_slice(&v.to_le_bytes());
            r.push(w);
        }
        r
    }

    fn block(&self) -> Vec<u8> {
        let rec = self.record();
        let mut b = Vec::new();
        let len = u32::try_from(rec.len()).expect("test fixture is small");
        b.extend_from_slice(&len.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&rec);
        b
    }
}

fn expand(block: &[u8]) -> Result<Vec<u8>, ClothError> {
    let mut out = Vec::new();
    let consumed = expand_cloth(block, &mut out)?;
    assert_eq!(consumed, block.len());
    Ok(out)
}

#[test]
fn expands_a_quad_and_back_patches_the_prologue() {
    let out = expand(&Quad::new().block()).expect("expands");
    let declared = u32::from_le_bytes(out[0..4].try_into().expect("4 bytes")) as usize;
    assert_eq!(
        declared,
        out.len() - CLOTH_PROLOGUE_LEN,
        "prologue[0] must be the expansion's own length, not the input's"
    );
    assert_eq!(
        u32::from_le_bytes(out[4..8].try_into().expect("4 bytes")),
        1,
        "prologue[1] is carried through untouched"
    );
}

#[test]
fn record_header_maps_field_for_field() {
    let out = expand(&Quad::new().block()).expect("expands");
    let r = &out[CLOTH_PROLOGUE_LEN..CLOTH_PROLOGUE_LEN + CLOTH_RECORD_OUT_LEN];
    assert_eq!(
        u32::from_le_bytes(r[0x08..0x0C].try_into().unwrap()),
        0xDEAD_BEEF
    );
    assert_eq!(
        r[0x0C], FLAG_NO_REDUCTION,
        "the no-reduction bit is forced on"
    );
    assert_eq!(
        u32::from_le_bytes(r[0x0D..0x11].try_into().unwrap()),
        0x1234_5678,
        "+0x0D is unaligned in both forms and copied verbatim"
    );
    assert_eq!(r[0x11], 0xAB);
    assert_eq!(r[0x13], 1, "uv_set_count");
    assert_eq!(u16::from_le_bytes(r[0x14..0x16].try_into().unwrap()), 4);
    assert_eq!(u32::from_le_bytes(r[0x16..0x1A].try_into().unwrap()), 6);
    assert_eq!(
        u32::from_le_bytes(r[0x1A..0x1E].try_into().unwrap()),
        2,
        "lock_count widens u16 -> u32"
    );
    assert_eq!(
        u32::from_le_bytes(r[0x1E..0x22].try_into().unwrap()),
        0,
        "obstacle_count widens u8 -> u32"
    );
    // The four reduction-derived counts are all zero on this path.
    assert_eq!(u16::from_le_bytes(r[0x26..0x28].try_into().unwrap()), 0);
    assert_eq!(u16::from_le_bytes(r[0x28..0x2A].try_into().unwrap()), 0);
    assert_eq!(u32::from_le_bytes(r[0x2A..0x2E].try_into().unwrap()), 0);
}

#[test]
fn payload_length_matches_the_clients_own_size_rule() {
    // The cloth skip / `chunk::table_2e_payload_len`, repeated here so the
    // producer and the consumer are checked against each other rather than
    // both against this module.
    for flags in [0u8, FLAG_BLOCK_C_PER_VERTEX] {
        let mut quad = Quad::new();
        quad.flags = flags;
        quad.soft_locks = vec![(2, 128), (3, 255)];
        let out = expand(&quad.block()).expect("expands");
        let r = &out[CLOTH_PROLOGUE_LEN..CLOTH_PROLOGUE_LEN + CLOTH_RECORD_OUT_LEN];
        let f00 = u32::from_le_bytes(r[0x00..0x04].try_into().unwrap()) as usize;
        let f04 = u32::from_le_bytes(r[0x04..0x08].try_into().unwrap()) as usize;
        let f0c = r[0x0C];
        let f13 = usize::from(r[0x13]);
        let n14 = usize::from(u16::from_le_bytes(r[0x14..0x16].try_into().unwrap()));
        let f16 = u32::from_le_bytes(r[0x16..0x1A].try_into().unwrap()) as usize;
        let f1a = u32::from_le_bytes(r[0x1A..0x1E].try_into().unwrap()) as usize;
        let f1e = u32::from_le_bytes(r[0x1E..0x22].try_into().unwrap()) as usize;
        let f22 = usize::from(u16::from_le_bytes(r[0x22..0x24].try_into().unwrap()));
        let f24 = usize::from(u16::from_le_bytes(r[0x24..0x26].try_into().unwrap()));
        let f26 = usize::from(u16::from_le_bytes(r[0x26..0x28].try_into().unwrap()));
        let f28 = usize::from(u16::from_le_bytes(r[0x28..0x2A].try_into().unwrap()));
        let f2a = u32::from_le_bytes(r[0x2A..0x2E].try_into().unwrap()) as usize;

        let d = if f0c & FLAG_NO_REDUCTION != 0 {
            0
        } else {
            n14 - f28
        };
        let v = if f0c & FLAG_BLOCK_C_PER_VERTEX != 0 {
            n14
        } else {
            f1a
        };
        let size = (f13 * 8 + 0xC) * n14
            + ((d + f1e * 2) * 9 + (f22 + (f26 + f24) * 2 + f04 + v + f00) * 2 + f2a + f16) * 2;

        assert_eq!(
            out.len() - CLOTH_PROLOGUE_LEN - CLOTH_RECORD_OUT_LEN,
            size,
            "flags {flags:#04x}: emitted payload disagrees with the cloth skip"
        );
    }
}

#[test]
fn structural_and_bend_edges_are_emitted_in_insertion_order() {
    let out = expand(&Quad::new().block()).expect("expands");
    let base = CLOTH_PROLOGUE_LEN + CLOTH_RECORD_OUT_LEN;
    let r = &out[CLOTH_PROLOGUE_LEN..base];
    let count = usize::from(u16::from_le_bytes(r[0x24..0x26].try_into().unwrap()));
    // Block C is 2 u32s, then 4 vertices of 20 bytes, then 6 u16 indices.
    let pairs_at = base + 2 * 4 + 4 * 20 + 6 * 2;
    let pairs: Vec<(u16, u16)> = (0..count)
        .map(|i| {
            let o = pairs_at + i * 4;
            (
                u16::from_le_bytes(out[o..o + 2].try_into().unwrap()),
                u16::from_le_bytes(out[o + 2..o + 4].try_into().unwrap()),
            )
        })
        .collect();
    // Triangle 0 = (0,1,2): structural (0,1) (1,2) (0,2), then its one bend
    // across the shared edge 1-2, joining opposite corners 0 and 3.
    // Triangle 1 = (2,1,3): structural (1,2) dup, (1,3), (2,3), bend dup.
    // `lock_count` is 2, so (0,1) is dropped: both endpoints are pinned.
    assert_eq!(pairs, vec![(1, 2), (0, 2), (0, 3), (1, 3), (2, 3)]);
}

#[test]
fn bend_edges_are_gated_on_the_record_byte() {
    let mut quad = Quad::new();
    quad.bend = 0;
    let out = expand(&quad.block()).expect("expands");
    let r = &out[CLOTH_PROLOGUE_LEN..CLOTH_PROLOGUE_LEN + CLOTH_RECORD_OUT_LEN];
    let count = u16::from_le_bytes(r[0x24..0x26].try_into().unwrap());
    assert_eq!(count, 4, "structural edges only: (1,2) (0,2) (1,3) (2,3)");
}

#[test]
fn soft_locks_expand_and_zero_fill() {
    let mut quad = Quad::new();
    quad.soft_locks = vec![(3, 255)];
    let out = expand(&quad.block()).expect("expands");
    let base = CLOTH_PROLOGUE_LEN + CLOTH_RECORD_OUT_LEN;
    let r = &out[CLOTH_PROLOGUE_LEN..base];
    assert_eq!(
        u16::from_le_bytes(r[0x22..0x24].try_into().unwrap()),
        2,
        "the array is vertex_count - lock_count long, not soft_lock_count"
    );
    let at = base + 2 * 4 + 4 * 20 + 6 * 2;
    let w0 = f32::from_le_bytes(out[at..at + 4].try_into().unwrap());
    let w1 = f32::from_le_bytes(out[at + 4..at + 8].try_into().unwrap());
    assert_eq!(w0.to_bits(), 0, "vertex 2 has no triplet, so it stays zero");
    assert_eq!(w1.to_bits(), 1.0f32.to_bits(), "255/255");
}

#[test]
fn rest_length_is_the_clients_arithmetic() {
    // 3-4-5. Exact in binary, so this pins the shape rather than the
    // rounding; the rounding is pinned against retail bytes by
    // `tests/real_model_cloth.rs`.
    assert_eq!(
        rest_length([0.0, 0.0, 0.0], [3.0, 4.0, 0.0]).to_bits(),
        5.0f32.to_bits(),
        "concrete distance"
    );
}

#[test]
fn zero_record_count_is_rejected() {
    let mut b = Quad::new().block();
    b[4..8].copy_from_slice(&0u32.to_le_bytes());
    assert!(matches!(expand(&b), Err(ClothError::ZeroRecordCount)));
}

#[test]
fn a_record_walk_that_undershoots_byte_size_is_rejected() {
    // The client does not check this.
    let quad = Quad::new();
    let rec = quad.record();
    let mut b = Vec::new();
    let len = u32::try_from(rec.len() + 16).expect("test fixture is small");
    b.extend_from_slice(&len.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&rec);
    b.extend_from_slice(&[0u8; 16]);
    assert!(matches!(
        expand(&b),
        Err(ClothError::RecordWalkLength { .. })
    ));
}

#[test]
fn too_many_uv_sets_is_rejected() {
    let quad = Quad::new();
    let mut b = quad.block();
    b[CLOTH_PROLOGUE_LEN + 0x13] = MAX_UV_SETS + 1;
    assert!(matches!(expand(&b), Err(ClothError::TooManyUvSets { .. })));
}

#[test]
fn lock_count_above_vertex_count_is_rejected() {
    let mut quad = Quad::new();
    quad.lock_count = 9;
    assert!(matches!(
        expand(&quad.block()),
        Err(ClothError::LockCountExceedsVertices { .. })
    ));
}

#[test]
fn an_index_count_that_is_not_triples_is_rejected() {
    let quad = Quad::new();
    let mut b = quad.block();
    b[CLOTH_PROLOGUE_LEN + 0x16..CLOTH_PROLOGUE_LEN + 0x1A].copy_from_slice(&4u32.to_le_bytes());
    assert!(matches!(
        expand(&b),
        Err(ClothError::IndexCountNotTriples { .. } | ClothError::RecordWalkLength { .. })
    ));
}

#[test]
fn an_out_of_range_index_is_rejected() {
    let quad = Quad::new();
    let mut b = quad.block();
    let indices_at = CLOTH_PROLOGUE_LEN + CLOTH_RECORD_IN_LEN + 2 * 4 + 4 * 20;
    b[indices_at..indices_at + 2].copy_from_slice(&9u16.to_le_bytes());
    assert!(matches!(
        expand(&b),
        Err(ClothError::IndexOutOfRange { index: 9, .. })
    ));
}

#[test]
fn an_out_of_range_soft_lock_is_rejected() {
    let mut quad = Quad::new();
    quad.soft_locks = vec![(0, 200)]; // below lock_count
    assert!(matches!(
        expand(&quad.block()),
        Err(ClothError::SoftLockOutOfRange { index: 0, .. })
    ));
}

#[test]
fn a_coincident_constraint_is_rejected_rather_than_aborting() {
    let quad = Quad::new();
    let mut b = quad.block();
    // Move vertex 3 onto vertex 2; the edge (2,3) then has zero length.
    let verts_at = CLOTH_PROLOGUE_LEN + CLOTH_RECORD_IN_LEN + 2 * 4;
    let v2 = verts_at + 2 * 20;
    let v3 = verts_at + 3 * 20;
    let copy: Vec<u8> = b[v2..v2 + 12].to_vec();
    b[v3..v3 + 12].copy_from_slice(&copy);
    assert!(matches!(
        expand(&b),
        Err(ClothError::DegenerateConstraint { .. })
    ));
}

#[test]
fn a_truncated_block_leaves_out_untouched() {
    let b = Quad::new().block();
    for cut in [0usize, 4, 7, CLOTH_PROLOGUE_LEN, b.len() - 1] {
        let mut out = vec![0xAAu8; 5];
        let err = expand_cloth(&b[..cut], &mut out);
        assert!(err.is_err(), "cut {cut} should not expand");
        assert_eq!(out, vec![0xAAu8; 5], "cut {cut} left partial output behind");
    }
}

#[test]
fn output_is_appended_after_whatever_the_caller_already_wrote() {
    let mut out = vec![0x5Au8; 3];
    let consumed = expand_cloth(&Quad::new().block(), &mut out).expect("expands");
    assert_eq!(consumed, Quad::new().block().len());
    assert_eq!(&out[..3], &[0x5A, 0x5A, 0x5A], "prefix preserved");
    let declared = u32::from_le_bytes(out[3..7].try_into().unwrap()) as usize;
    assert_eq!(
        declared,
        out.len() - 3 - CLOTH_PROLOGUE_LEN,
        "the back-patch is relative to where the prologue landed"
    );
}
