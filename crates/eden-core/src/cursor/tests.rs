use super::{Cursor, CursorErrorKind};

#[test]
fn empty_input_is_empty_and_every_read_is_truncated() {
    let mut c = Cursor::new(&[]);
    assert!(c.is_empty());
    assert_eq!(c.remaining(), 0);
    let err = c.u8().unwrap_err();
    assert_eq!(err.at, 0);
    assert_eq!(
        err.kind,
        CursorErrorKind::Truncated {
            required: 1,
            available: 0
        }
    );
    // A failed read must not move the position.
    assert_eq!(c.position(), 0);
}

#[test]
fn one_byte_short_fails_with_exact_counts() {
    let mut c = Cursor::new(&[1, 2, 3]);
    let err = c.u32_le().unwrap_err();
    assert_eq!(
        err.kind,
        CursorErrorKind::Truncated {
            required: 4,
            available: 3
        }
    );
    assert_eq!(c.position(), 0, "failed read must not advance");
}

#[test]
fn exactly_enough_succeeds_and_leaves_cursor_empty() {
    let mut c = Cursor::new(&[0x01, 0x00, 0x00, 0x00]);
    assert_eq!(c.u32_le().unwrap(), 1);
    assert!(c.is_empty());
}

#[test]
fn require_rejects_n_that_would_overflow_the_position() {
    // `pos` must be non-zero, or `pos + n` cannot overflow and the size
    // filter rejects the read first, and the test passes without ever
    // reaching the `checked_add`.
    // With pos = 1, `1 + usize::MAX` wraps, so only `checked_add` catches
    // it: replace it with `+` and this test panics with an add overflow
    // in debug, or silently under-reports in release.
    let mut c = Cursor::new(&[1, 2]);
    c.skip(1).expect("one byte is available");
    assert_eq!(c.position(), 1, "precondition: pos must be non-zero");

    let err = c.take(usize::MAX).unwrap_err();
    assert_eq!(
        err.kind,
        CursorErrorKind::Truncated {
            required: u32::MAX,
            available: 1,
        }
    );
    assert_eq!(c.position(), 1, "failed read must not advance");
}

#[test]
fn length_field_larger_than_remaining_is_rejected_before_allocation() {
    let c = Cursor::new(&[0xAA; 10]);
    // Claims 1000 records of 4 bytes each; buffer only has 10 bytes.
    let err = c.bounded_count(1000, 4).unwrap_err();
    assert_eq!(
        err.kind,
        CursorErrorKind::ImplausibleCount {
            count: 1000,
            stride: 4,
            available: 10
        }
    );
}

#[test]
fn bounded_count_overflow_in_the_multiplication_itself_is_rejected() {
    let c = Cursor::new(&[0u8; 4]);
    let err = c.bounded_count(usize::MAX, 2).unwrap_err();
    assert_eq!(
        err.kind,
        CursorErrorKind::ImplausibleCount {
            count: u32::MAX,
            stride: 2,
            available: 4
        }
    );
}

#[test]
fn bounded_count_rejects_zero_stride_regardless_of_count() {
    let c = Cursor::new(&[0u8; 4]);
    // A zero-size record bounds nothing: count * 0 == 0 always fits, so
    // stride == 0 must be rejected outright rather than let any count
    // (including usize::MAX) through.
    let err = c.bounded_count(usize::MAX, 0).unwrap_err();
    assert_eq!(
        err.kind,
        CursorErrorKind::ImplausibleCount {
            count: u32::MAX,
            stride: 0,
            available: 4
        }
    );
}

#[test]
fn offset_that_would_overflow_when_added_to_a_base_is_rejected() {
    let c = Cursor::new(&[1, 2, 3, 4]);
    let err = c.window(usize::MAX, 10).unwrap_err();
    assert_eq!(
        err.kind,
        CursorErrorKind::BadWindow {
            offset: u32::MAX,
            len: 10,
            buf_len: 4,
        }
    );

    let err = c.at(usize::MAX).unwrap_err();
    assert_eq!(
        err.kind,
        CursorErrorKind::BadWindow {
            offset: u32::MAX,
            len: 0,
            buf_len: 4,
        }
    );
}

#[test]
fn le_scalars_round_trip() {
    let bytes = [0xAAu8, 0xBB, 0x01, 0x02, 0x03, 0x04, 0xFF];
    let mut c = Cursor::new(&bytes);
    assert_eq!(c.u8().unwrap(), 0xAA);
    assert_eq!(c.u8().unwrap(), 0xBB);
    assert_eq!(c.u32_le().unwrap(), 0x0403_0201);
    assert_eq!(c.i8().unwrap(), -1);
}

#[test]
fn f32_le_reads_bit_pattern_exactly() {
    let bytes = 1.5f32.to_le_bytes();
    let mut c = Cursor::new(&bytes);
    // Bit-pattern comparison, not value comparison: this proves the
    // cursor reproduces the exact bits, which is the whole point of not
    // filtering NaN/inf (see the method doc).
    assert_eq!(c.f32_le().unwrap().to_bits(), 1.5f32.to_bits());
}

#[test]
fn take_borrows_zero_copy_and_advances() {
    let bytes = [1u8, 2, 3, 4, 5];
    let mut c = Cursor::new(&bytes);
    let head = c.take(2).unwrap();
    assert_eq!(head, &[1, 2]);
    assert_eq!(c.remaining(), 3);
    assert_eq!(c.take(3).unwrap(), &[3, 4, 5]);
    assert!(c.is_empty());
}

#[test]
fn tag_matches_and_advances() {
    let mut c = Cursor::new(b"ATEXrest");
    c.tag(b"ATEX").unwrap();
    assert_eq!(c.take(4).unwrap(), b"rest");
}

#[test]
fn tag_mismatch_leaves_position_unchanged() {
    let mut c = Cursor::new(b"ATTXrest");
    let err = c.tag(b"ATEX").unwrap_err();
    assert_eq!(
        err.kind,
        CursorErrorKind::BadTag {
            expected: *b"ATEX",
            found: *b"ATTX",
        }
    );
    assert_eq!(c.position(), 0);
}

#[test]
fn skip_advances_without_returning_bytes() {
    let mut c = Cursor::new(&[1, 2, 3, 4]);
    c.skip(2).unwrap();
    assert_eq!(c.take(2).unwrap(), &[3, 4]);
}

#[test]
fn window_restricts_reads_to_the_chunk() {
    let bytes = [0u8, 1, 2, 3, 4, 5, 6, 7];
    let root = Cursor::new(&bytes);
    let mut chunk = root.window(2, 3).unwrap();
    assert_eq!(chunk.take(3).unwrap(), &[2, 3, 4]);
    // A lying inner length cannot escape into the sibling bytes.
    assert!(chunk.u8().is_err());
}

#[test]
fn at_returns_everything_from_offset_to_end() {
    let bytes = [0u8, 1, 2, 3, 4];
    let root = Cursor::new(&bytes);
    let mut tail = root.at(2).unwrap();
    assert_eq!(tail.take(3).unwrap(), &[2, 3, 4]);
    assert!(tail.is_empty());
}

#[test]
fn cursor_error_display_carries_offset_and_kind() {
    let mut c = Cursor::new(&[]);
    let err = c.u16_le().unwrap_err();
    assert_eq!(err.to_string(), "at offset 0x0: truncated: need 2, have 0");
}

#[test]
fn cursor_debug_shows_position_and_length_never_the_buffer() {
    let payload = b"super secret packet bytes";
    let mut c = Cursor::new(payload);
    c.skip(6).unwrap();
    let debug = format!("{c:?}");

    assert_eq!(debug, "Cursor { pos: 6, len: 25 }");
    assert!(!debug.contains("secret"));
}

// Property tests: the cursor is the chokepoint every parser reads through, so
// these check the module-doc invariants — no panic, no unbounded allocation, no
// out-of-bounds read, a structured error instead — against structured-random
// rather than hand-picked input. `quickcheck` shrinks any failing case to a
// minimal counterexample, which is what actually makes a failure debuggable.
mod properties {
    use super::{Cursor, CursorErrorKind};

    quickcheck::quickcheck! {
        /// A mixed sequence of reads, driven by the fuzz-style input
        /// itself, must never panic — the same invariant the eden-core
        /// fuzz target checks, expressed so it runs on stable in CI.
        fn qc_mixed_read_sequence_never_panics(bytes: Vec<u8>, ops: Vec<u8>) -> bool {
            let mut c = Cursor::new(&bytes);
            for op in ops {
                let n = usize::from(op);
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "the property under test is 'does not panic', not the Result"
                )]
                match op % 8 {
                    0 => { let _ = c.u8(); }
                    1 => { let _ = c.u32_le(); }
                    2 => { let _ = c.u64_le(); }
                    3 => { let _ = c.f32_le(); }
                    4 => { let _ = c.skip(n); }
                    5 => { let _ = c.take(n); }
                    6 => { let _ = c.tag(b"TEST"); }
                    _ => { let _ = c.bounded_count(n, n.max(1)); }
                }
            }
            true
        }

        /// `take(n)` either returns exactly `n` bytes (and `n` was in
        /// bounds), or fails — it never panics and never returns a
        /// slice of the wrong length.
        fn qc_take_returns_exactly_n_or_fails(bytes: Vec<u8>, n: usize) -> bool {
            #[allow(clippy::arithmetic_side_effects, reason = "bytes.len() + 16 cannot overflow usize for any Vec quickcheck generates")]
            let n = n % (bytes.len() + 16);
            let mut c = Cursor::new(&bytes);
            match c.take(n) {
                Ok(slice) => slice.len() == n && n <= bytes.len(),
                Err(_) => n > bytes.len(),
            }
        }

        /// `window(offset, len)` never panics for any offset/len, and on
        /// success the returned cursor covers exactly
        /// `[offset, offset + len)` of the original buffer.
        fn qc_window_never_panics_and_stays_in_bounds(bytes: Vec<u8>, offset: usize, len: usize) -> bool {
            let c = Cursor::new(&bytes);
            match c.window(offset, len) {
                Ok(w) => {
                    w.remaining() == len
                        && offset.checked_add(len).is_some_and(|end| end <= bytes.len())
                }
                Err(_) => true,
            }
        }

        /// The allocation guard: `bounded_count` never lets a caller
        /// size an allocation past what the buffer actually holds, and
        /// never panics on the multiplication regardless of magnitude.
        fn qc_bounded_count_never_overallocates(bytes: Vec<u8>, count: usize, stride: usize) -> bool {
            let c = Cursor::new(&bytes);
            match c.bounded_count(count, stride) {
                Ok(returned) => {
                    returned == count
                        && stride != 0
                        && count.checked_mul(stride).is_some_and(|b| b <= bytes.len())
                }
                Err(e) => {
                    matches!(e.kind, CursorErrorKind::ImplausibleCount { .. })
                        && (stride == 0
                            || count.checked_mul(stride).is_none_or(|b| b > bytes.len()))
                }
            }
        }
    }
}
