// Test scaffolding only: the `as f32` casts build synthetic coordinates
// from loop indices, and float comparisons are exact on purpose -- every
// value below is a literal that round-trips through the file bytes
// unchanged, so an epsilon would only hide a decode error.
#![allow(clippy::cast_precision_loss, clippy::float_cmp)]

use eden_core::CursorErrorKind;

use super::{
    FOOTPRINT_VERTEX_LEN, HEADER_LEN, MIN_PAYLOAD_LEN, PROP_RECORD_HEAD_LEN, PROPS_MAGIC,
    PROPS_SECTION_TAG, PROPS_VERSION, PROPS_VERSION_ALT, PropInstance, PropsChunk, PropsError,
};

/// Builds one instance record. Every argument lands in a different field,
/// so a transposed layout cannot pass any test that uses this.
fn record(
    filename_index: u16,
    position: [f32; 3],
    basis: [[f32; 3]; 2],
    scale: f32,
    unknown_2a: f32,
    flags_2e: u8,
    footprint: &[[f32; 2]],
) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&filename_index.to_le_bytes());
    for v in position {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for col in basis {
        for v in col {
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    b.extend_from_slice(&scale.to_le_bytes());
    b.extend_from_slice(&unknown_2a.to_le_bytes());
    b.push(flags_2e);
    b.push(u8::try_from(footprint.len()).unwrap());
    for v in footprint {
        b.extend_from_slice(&v[0].to_le_bytes());
        b.extend_from_slice(&v[1].to_le_bytes());
    }
    b
}

/// A record with everything neutral but the basis, for the orientation
/// tests.
fn basis_record(basis: [[f32; 3]; 2]) -> Vec<u8> {
    record(0, [0.0; 3], basis, 1.0, 0.0, 0, &[])
}

/// A whole payload: the 12-byte header plus `records`.
fn payload(count: u16, prop_array_size: u32, records: &[u8]) -> Vec<u8> {
    let mut b = PROPS_MAGIC.to_le_bytes().to_vec();
    b.push(PROPS_VERSION);
    b.push(PROPS_SECTION_TAG);
    b.extend_from_slice(&prop_array_size.to_le_bytes());
    b.extend_from_slice(&count.to_le_bytes());
    b.extend_from_slice(records);
    b
}

/// The identity basis: `A = +X`, `B = +Y`, so `A x B = +Z`.
const IDENTITY_BASIS: [[f32; 3]; 2] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

#[test]
fn a_header_only_payload_decodes_to_no_props() {
    let buf = payload(0, 0, &[]);
    assert_eq!(buf.len(), MIN_PAYLOAD_LEN);
    assert_eq!(MIN_PAYLOAD_LEN, 12);
    let c = PropsChunk::parse(&buf).unwrap();
    assert_eq!(c.props, []);
    assert_eq!(c.version, PROPS_VERSION);
    assert_eq!(c.consumed_bytes, HEADER_LEN);
}

/// Every field decoded from its own bytes, at the client's offsets. The values are all distinct so a field read one slot
/// early or late cannot pass.
#[test]
fn each_field_decodes_from_its_own_offset() {
    let rec = record(
        0x1234,
        [1.0, 2.0, 3.0],
        [[4.0, 5.0, 6.0], [7.0, 8.0, 9.0]],
        0.5,
        1234.0,
        0xA5,
        &[[10.0, 11.0], [12.0, 13.0]],
    );
    // The head is 48 bytes and the count byte is the last of them.
    assert_eq!(rec[0x2f], 2, "footprint count sits at +0x2f");
    assert_eq!(
        rec.len(),
        PROP_RECORD_HEAD_LEN + 2 * FOOTPRINT_VERTEX_LEN,
        "stride is 48 + n * 8"
    );

    let c = PropsChunk::parse(&payload(1, 0, &rec)).unwrap();
    let p = &c.props[0];
    assert_eq!(p.filename_index, 0x1234);
    assert_eq!(p.position, [1.0, 2.0, 3.0]);
    assert_eq!(p.basis, [[4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]);
    assert_eq!(p.scale, 0.5);
    assert_eq!(p.unknown_2a, 1234.0);
    assert_eq!(p.flags_2e, 0xA5);
    assert_eq!(p.footprint, vec![[10.0, 11.0], [12.0, 13.0]]);
    assert_eq!(c.consumed_bytes, HEADER_LEN + rec.len());
}

/// Variable-length records mean the walk has to be driven by each
/// record's own count, not by a fixed stride. Two records with different
/// footprints, read back to back, is what proves it.
#[test]
fn variable_length_records_are_read_back_to_back() {
    let mut recs = record(
        7,
        [100.0, 200.0, 300.0],
        IDENTITY_BASIS,
        1.5,
        999.0,
        1,
        &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
    );
    recs.extend(record(8, [-1.0; 3], IDENTITY_BASIS, 0.5, -999.0, 2, &[]));

    let c = PropsChunk::parse(&payload(2, 0, &recs)).unwrap();
    assert_eq!(c.props.len(), 2);
    assert_eq!(c.props[0].filename_index, 7);
    assert_eq!(c.props[0].footprint.len(), 3);
    assert_eq!(
        c.props[1].filename_index, 8,
        "the second record only lands here if the first was consumed in full"
    );
    assert_eq!(c.props[1].position, [-1.0, -1.0, -1.0]);
    assert_eq!(c.props[1].footprint, <[[f32; 2]; 0]>::default());
}

#[test]
fn a_footprint_of_the_maximum_two_hundred_and_fifty_five_vertices_decodes() {
    let verts: Vec<[f32; 2]> = (0..255).map(|i| [i as f32, 0.0]).collect();
    let rec = record(0, [0.0; 3], IDENTITY_BASIS, 1.0, 0.0, 0, &verts);
    let c = PropsChunk::parse(&payload(1, 0, &rec)).unwrap();
    assert_eq!(c.props[0].footprint.len(), 255);
}

/// The third basis column is `A x B` and is not in the file. Operand
/// order is load-bearing: `B x A` is the same axis negated, which mirrors
/// every prop.
///
/// The two floats at `+0x1A`/`+0x1E` are not a sine and a cosine: for a tilted
/// prop they are `B.x` and `B.y` of a basis whose third component is non-zero,
/// and a yaw rebuilt from them throws the tilt away.
#[test]
fn the_third_basis_vector_is_constructed_as_a_cross_b() {
    let c = PropsChunk::parse(&payload(1, 0, &basis_record(IDENTITY_BASIS))).unwrap();
    let p = &c.props[0];
    assert_eq!(p.basis_c(), [0.0, 0.0, 1.0], "+X x +Y is +Z, not -Z");
    assert_eq!(p.basis_error(), 0.0);

    // A quarter turn about Z: A = +Y, B = -X, and the third column is
    // still +Z -- a rotation, not a reflection.
    let turned = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
    let c = PropsChunk::parse(&payload(1, 0, &basis_record(turned))).unwrap();
    assert_eq!(c.props[0].basis_c(), [0.0, 0.0, 1.0]);
    assert_eq!(c.props[0].basis_error(), 0.0);

    // Tilted: a 90-degree roll about X. B = +Z, which no (sin, cos) pair
    // can express, and the third column has left +Z entirely.
    let tilted = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let chunk = PropsChunk::parse(&payload(1, 0, &basis_record(tilted))).unwrap();
    let p = &chunk.props[0];
    assert!(p.basis_error() < 1e-6, "a tilted basis is orthonormal too");
    assert_eq!(
        p.basis_c(),
        [0.0, -1.0, 0.0],
        "the third column is -Y here; a yaw-only reader would put it on +Z \
         and stand the prop upright"
    );
}

/// A hostile file is under no obligation to supply the orthonormality
/// that 297,916 retail instances do. Eden accepts the record -- the
/// client does not check either -- and reports the deviation rather than
/// panicking or silently building a skewed matrix.
#[test]
fn a_non_orthonormal_basis_is_accepted_and_reported_not_rejected() {
    // Not unit: |A| = 2.
    let scaled = [[2.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let c = PropsChunk::parse(&payload(1, 0, &basis_record(scaled))).unwrap();
    assert_eq!(c.props[0].basis_error(), 1.0, "|A| - 1 = 1");
    assert_eq!(c.props[0].basis_c(), [0.0, 0.0, 2.0]);

    // Not orthogonal: A . B = 1.
    let skew = [[1.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
    let c = PropsChunk::parse(&payload(1, 0, &basis_record(skew))).unwrap();
    assert_eq!(c.props[0].basis_error(), 1.0, "A . B = 1");
    assert_eq!(
        c.props[0].basis_c(),
        [0.0, 0.0, 0.0],
        "a degenerate basis gives a zero third column, not a panic"
    );

    // All zeros: the most degenerate record a file can carry.
    let zero = [[0.0; 3], [0.0; 3]];
    let c = PropsChunk::parse(&payload(1, 0, &basis_record(zero))).unwrap();
    assert_eq!(
        c.props[0].basis_error(),
        1.0,
        "|A| - 1 = 1 for a zero vector"
    );
    assert_eq!(c.props[0].basis_c(), [0.0; 3]);
}

/// Every non-finite float a file can encode reaches the struct unchanged
/// and makes nothing panic. `basis_error` must not report a NaN basis as
/// good, which is why it does not fold with `f32::max`.
#[test]
fn a_non_finite_basis_does_not_panic_and_is_not_reported_orthonormal() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let b = [[bad, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let c = PropsChunk::parse(&payload(1, 0, &basis_record(b))).unwrap();
        let p = &c.props[0];
        let _ = p.basis_c();
        assert!(
            !p.is_orthonormal(1e-3),
            "{bad} must not pass an orthonormality test"
        );
    }
    // A NaN in either column, wherever it sits, still fails the test.
    let b = [[1.0, 0.0, 0.0], [0.0, 1.0, f32::NAN]];
    let c = PropsChunk::parse(&payload(1, 0, &basis_record(b))).unwrap();
    assert!(c.props[0].basis_error().is_nan());
}

#[test]
fn a_bad_magic_is_rejected_before_anything_else() {
    let mut buf = payload(0, 0, &[]);
    buf.splice(0..4, 0xdead_beefu32.to_le_bytes());
    assert_eq!(
        PropsChunk::parse(&buf).unwrap_err(),
        PropsError::BadMagic { found: 0xdead_beef }
    );
}

/// The header as the client reads it: a `u8` version, `0x11` or `0x12` with one
/// layout, then section 0's `u8` tag. Anything else is refused by name.
#[test]
fn the_header_takes_both_client_versions_and_only_section_zero() {
    let rec = record(5, [1.0, 2.0, 3.0], IDENTITY_BASIS, 1.0, 0.0, 0, &[]);
    let mut alt = payload(1, 0, &rec);
    alt[4] = PROPS_VERSION_ALT;
    let c = PropsChunk::parse(&alt).unwrap();
    assert_eq!(c.version, PROPS_VERSION_ALT);
    assert_eq!(
        c.props,
        PropsChunk::parse(&payload(1, 0, &rec)).unwrap().props,
        "0x12 is read with the 0x11 layout"
    );

    for bad in [0x10_u8, 0x13, 0x0D, 0xFF] {
        let mut buf = payload(0, 0, &[]);
        buf[4] = bad;
        assert_eq!(
            PropsChunk::parse(&buf).unwrap_err(),
            PropsError::UnsupportedVersion { found: bad }
        );
    }

    let mut buf = payload(0, 0, &[]);
    buf[5] = 1;
    assert_eq!(
        PropsChunk::parse(&buf).unwrap_err(),
        PropsError::BadSectionTag { found: 1 }
    );
}

/// Section 0's size positions nothing, but must fit in the payload, as
/// the client requires. Any size that fits gives the same walk.
#[test]
fn the_section_size_must_fit_and_positions_nothing() {
    let rec = record(
        3,
        [1.0, 2.0, 3.0],
        IDENTITY_BASIS,
        1.0,
        0.0,
        0,
        &[[4.0, 5.0]],
    );
    // 2 count bytes + the 56-byte record follow the size.
    let exact = PropsChunk::parse(&payload(1, 58, &rec)).unwrap();
    let zero = PropsChunk::parse(&payload(1, 0, &rec)).unwrap();
    assert_eq!(exact.props, zero.props);
    assert_eq!(exact.consumed_bytes, zero.consumed_bytes);
    assert_eq!(exact.prop_array_size, 58);

    assert_eq!(
        PropsChunk::parse(&payload(1, 59, &rec)).unwrap_err(),
        PropsError::SectionOverrun {
            declared: 59,
            available: 58
        }
    );
    assert_eq!(
        PropsChunk::parse(&payload(1, u32::MAX, &rec)).unwrap_err(),
        PropsError::SectionOverrun {
            declared: u32::MAX,
            available: 58
        }
    );
}

/// The parser stops at the end of the array and says where. Trailing
/// bytes -- the vertex/index/link sections in a real map -- are neither
/// consumed nor an error.
#[test]
fn trailing_sections_are_left_alone_and_their_offset_is_reported() {
    let rec = record(0, [0.0; 3], IDENTITY_BASIS, 1.0, 0.0, 0, &[]);
    let mut buf = payload(1, 0, &rec);
    let end_of_array = buf.len();
    // Something that is emphatically not a valid record.
    buf.extend_from_slice(&[0xff; 64]);

    let c = PropsChunk::parse(&buf).unwrap();
    assert_eq!(c.props.len(), 1);
    assert_eq!(c.consumed_bytes, end_of_array);
    assert!(
        c.consumed_bytes < buf.len(),
        "a real map always has bytes after the array; that is not a short read"
    );
}

#[test]
fn a_truncated_payload_is_a_cursor_error_at_every_length() {
    let rec = record(
        1,
        [1.0, 2.0, 3.0],
        IDENTITY_BASIS,
        1.0,
        0.0,
        0,
        &[[1.0, 2.0], [3.0, 4.0]],
    );
    let full = payload(1, 0, &rec);
    for n in 0..full.len() {
        let err = PropsChunk::parse(full.get(..n).unwrap()).unwrap_err();
        assert!(
            matches!(err, PropsError::Cursor(_)),
            "a truncated payload must fail as truncation, not as bad data (len {n}): {err:?}"
        );
    }
    assert!(PropsChunk::parse(&full).is_ok());
}

/// The `u16` prop count is the format's primary allocation lever. It must
/// be refused against the payload *before* it sizes a `Vec`, and refused
/// as a named error rather than as some later truncation.
#[test]
fn an_implausible_prop_count_fails_before_allocating() {
    let err = match PropsChunk::parse(&payload(u16::MAX, 0, &[])) {
        Err(PropsError::Cursor(e)) => e.kind,
        other => panic!("expected a bounded cursor error, got {other:?}"),
    };
    assert_eq!(
        err,
        CursorErrorKind::ImplausibleCount {
            count: 65535,
            stride: 48,
            available: 0
        }
    );

    // One record's worth of bytes does not buy two records.
    let rec = record(0, [0.0; 3], IDENTITY_BASIS, 1.0, 0.0, 0, &[]);
    assert!(matches!(
        PropsChunk::parse(&payload(2, 0, &rec)),
        Err(PropsError::Cursor(_))
    ));
}

/// The second lever: a `u8` footprint count, on a record with no bytes
/// left to hold the vertices.
#[test]
fn an_implausible_footprint_count_fails_before_allocating() {
    let mut rec = record(0, [0.0; 3], IDENTITY_BASIS, 1.0, 0.0, 0, &[]);
    // Claim 255 vertices while supplying none.
    rec[0x2f] = 255;
    let err = match PropsChunk::parse(&payload(1, 0, &rec)) {
        Err(PropsError::Cursor(e)) => e.kind,
        other => panic!("expected a bounded cursor error, got {other:?}"),
    };
    assert_eq!(
        err,
        CursorErrorKind::ImplausibleCount {
            count: 255,
            stride: 8,
            available: 0
        }
    );
}

/// **The maximum-allocation answer, pinned.**
///
/// The decoded record is wider than its on-disk form, so quoting
/// `count * 48` understates the heap. The module docs quote three figures
/// -- 72 bytes, 1.5x for the instance array and a 2.5x peak -- and all
/// three are this one measurement. Each is asserted as the exact number
/// the docs state rather than as an envelope around it: a 2x envelope
/// admits an 80-byte record, which keeps this test green and makes all
/// three doc figures wrong. Adding a field to [`PropInstance`] moves the
/// bound here first.
#[test]
fn decoded_records_are_wider_than_their_on_disk_form() {
    let decoded = size_of::<PropInstance>();
    assert_eq!(
        decoded, 72,
        "the module docs quote 72 bytes; this is {decoded}, so the docs and \
         the two ratios below move with it or not at all"
    );
    // 1.5x, as a product so no integer division rounds the ratio away:
    // 48 on-disk bytes carry 72 decoded.
    assert_eq!(
        decoded * 2,
        PROP_RECORD_HEAD_LEN * 3,
        "the instance array is no longer the 1.5x of the payload the docs quote"
    );
    // A footprint vertex is 8 bytes on disk and 8 in memory, so the
    // polygon heap is bounded by the payload exactly rather than by a
    // multiple of it.
    assert_eq!(size_of::<[f32; 2]>(), FOOTPRINT_VERTEX_LEN);
    // Peak = the instance array's 1.5x plus the footprints' 1x, which is
    // the docs' 2.5x of the payload. It is the sum of the two lines above
    // rather than a fourth measurement.
    assert_eq!(
        (decoded + PROP_RECORD_HEAD_LEN) * 2,
        PROP_RECORD_HEAD_LEN * 5,
        "peak heap is no longer the 2.5x of the payload the docs quote"
    );
}

#[test]
fn a_filename_index_past_the_path_table_is_reported() {
    let mut recs = record(0, [0.0; 3], IDENTITY_BASIS, 1.0, 0.0, 0, &[]);
    recs.extend(record(9, [0.0; 3], IDENTITY_BASIS, 1.0, 0.0, 0, &[]));
    let c = PropsChunk::parse(&payload(2, 0, &recs)).unwrap();

    assert_eq!(c.check_filename_indices(10), Ok(()));
    assert_eq!(
        c.check_filename_indices(9).unwrap_err(),
        PropsError::FilenameIndexOutOfRange {
            instance: 1,
            index: 9,
            table_len: 9
        },
        "index 9 needs 10 entries"
    );
    assert_eq!(
        c.check_filename_indices(0).unwrap_err(),
        PropsError::FilenameIndexOutOfRange {
            instance: 0,
            index: 0,
            table_len: 0
        },
        "an empty table resolves nothing, index 0 included"
    );
    // parse itself never raises it -- it does not hold the table.
    assert!(PropsChunk::parse(&payload(2, 0, &recs)).is_ok());
}

mod properties {
    use super::{PROPS_MAGIC, PROPS_SECTION_TAG, PROPS_VERSION, PropsChunk};

    quickcheck::quickcheck! {
        /// No byte sequence makes `parse` panic.
        fn qc_parse_never_panics(bytes: Vec<u8>) -> bool {
            let _ = PropsChunk::parse(&bytes);
            true
        }

        /// A valid 12-byte header followed by arbitrary bytes reaches
        /// deep into the record walk -- the count, the footprint counts,
        /// every float -- and still never panics, and never yields more
        /// records than the payload could hold.
        fn qc_parse_never_panics_with_valid_header(count: u16, tail: Vec<u8>) -> bool {
            let mut buf = PROPS_MAGIC.to_le_bytes().to_vec();
            buf.push(PROPS_VERSION);
            buf.push(PROPS_SECTION_TAG);
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.extend_from_slice(&count.to_le_bytes());
            buf.extend(tail);
            let len = buf.len();
            match PropsChunk::parse(&buf) {
                Ok(c) => {
                    c.props.len() <= len
                        && c.consumed_bytes <= len
                        && c.props.iter().all(|p| p.footprint.len() <= len)
                }
                Err(_) => true,
            }
        }

        /// `basis_c` is total: any twenty-four bytes of basis produce a
        /// vector without panicking, and it is never silently better than
        /// the input (an orthonormal report implies a near-unit third
        /// column).
        fn qc_basis_c_is_total(a: (f32, f32, f32), b: (f32, f32, f32)) -> bool {
            let p = super::super::PropInstance {
                filename_index: 0,
                position: [0.0; 3],
                basis: [[a.0, a.1, a.2], [b.0, b.1, b.2]],
                scale: 1.0,
                unknown_2a: 0.0,
                flags_2e: 0,
                footprint: Vec::new(),
            };
            let c = p.basis_c();
            if !p.is_orthonormal(1e-4) {
                return true;
            }
            let len_sq = c[0] * c[0] + c[1] * c[1] + c[2] * c[2];
            (len_sq - 1.0).abs() < 1e-2
        }
    }
}
