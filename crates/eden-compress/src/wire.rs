//! Ground-truth compatibility check against real file-service payloads.
//!
//! These checks need real payloads, so they are built the way `.gitignore`
//! prescribes: **the expectations are committed, the payloads never are.**
//!
//! ```text
//! # Golden fixtures extracted from the archive are large and/or copyrighted
//! # Game content. Commit the *generator* and the expected hashes,
//! # never the payload.
//! ```
//!
//! A 6 MB blob does not belong in the tree, so every test here is
//! `#[ignore]`d and prints why it skipped when the file is absent. Nothing in
//! CI depends on it. Run it with:
//!
//! ```text
//! cargo test -p eden-compress --lib wire -- --ignored --nocapture
//! ```
//!
//! # What is checked
//!
//! `blobs/0005f0af.gwblob` is `0x5f0af`, a client executable as the file
//! service sends it. Decompressed it is 10,483,904 bytes, a whole retail game
//! executable: **6 MB of hostile-shaped bitstream must reproduce a known-good
//! 10 MB executable, byte for byte**.
//!
//! Two checks that cover different ground, both asserted:
//!
//! 1. **`crc`** — CRC32 over the *decompressed* bytes chained over the 4-byte
//!    file id. Catches content errors
//!    independently of any local file, and works for payloads that are not
//!    executables. This is also the check that belongs to
//!    `eden-network`; it is duplicated here only for the test.
//! 2. **The bytes** — compared against the retail executables on disk
//!    (`EDEN_GAME_EXE`, and every game executable in `EDEN_GAME_EXE_DIR`): one of them
//!    must be the decoded build. Catches anything a 32-bit checksum could
//!    collide through. The client patches on *launch*, so the install is not a stable
//!    identity for any particular build; an archived copy of that build is.
//!
//! The CRC-32 below is the standard reflected `0xEDB88320` algorithm.

use crate::decompress_into;
use crate::error::CompressError;
use std::path::{Path, PathBuf};

/// Where the blobs live. Outside the tree on purpose.
const BLOB_DIR: &str = "blobs";

/// What the file service declared for one payload, and what it must decode to.
///
/// Committed; the payload it describes is not.
struct WireCase {
    stem: &'static str,
    file_id: u32,
    compressed_bytes: usize,
    output_bytes: usize,
    /// CRC32 over the decompressed bytes, chained over the file id.
    crc: u32,
    /// The payload is a whole client executable, so a retail copy of that
    /// build on disk is its ground truth.
    executable: bool,
}

/// `0x5f0af`, a client executable.
const LATEST_EXE: WireCase = WireCase {
    stem: "0005f0af",
    file_id: 0x0005_F0AF,
    compressed_bytes: 6_248_656,
    output_bytes: 10_483_904,
    crc: 0x4E18_CFEC,
    executable: true,
};

/// `0x5f0b8`, the client executable of the build after `0x5f0af`.
const CURRENT_EXE: WireCase = WireCase {
    stem: "0005f0b8",
    file_id: 0x0005_F0B8,
    compressed_bytes: 6_249_228,
    output_bytes: 10_483_904,
    crc: 0xC275_652D,
    executable: true,
};

/// `0x5f0a4`, a second payload. No local ground truth, so the CRC is the whole
/// check — which is the situation `eden-network` will actually be in for every
/// asset it fetches.
const SECOND_PAYLOAD: WireCase = WireCase {
    stem: "0005f0a4",
    file_id: 0x0005_F0A4,
    compressed_bytes: 856_448,
    output_bytes: 2_585_776,
    crc: 0xA69B_C9FE,
    executable: false,
};

/// The retail executables a decode can be compared with: `EDEN_GAME_EXE`, and
/// every game executable in `EDEN_GAME_EXE_DIR`.
fn retail_executables() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::env::var_os("EDEN_GAME_EXE")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    let dir = std::env::var_os("EDEN_GAME_EXE_DIR");
    if let Some(entries) = dir.and_then(|d| std::fs::read_dir(d).ok()) {
        out.extend(
            entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    let exe = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"));
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    exe && name.starts_with("Gw")
                }),
        );
    }
    out
}

/// The retail executable whose bytes are `plain`, if one is on disk.
fn matching_executable(plain: &[u8]) -> Option<PathBuf> {
    let len = u64::try_from(plain.len()).ok()?;
    retail_executables().into_iter().find(|p| {
        std::fs::metadata(p).is_ok_and(|m| m.len() == len)
            && std::fs::read(p).is_ok_and(|bytes| bytes == plain)
    })
}

/// Announces a skipped byte comparison, or fails it under
/// `EDEN_REQUIRE_GAME_EXE=1`.
fn announce_skip(reason: &str) {
    let required = std::env::var_os("EDEN_REQUIRE_GAME_EXE").is_some_and(|v| v == "1");
    assert!(!required, "EDEN_REQUIRE_GAME_EXE=1 but {reason}");
    eprintln!("SKIPPED -- NOT A PASS: {reason}");
}

/// CRC-32 (IEEE/zlib), seeded, so the file service's file-id chaining
/// can be expressed directly.
fn crc32(seed: u32, data: &[u8]) -> u32 {
    let mut crc = !seed;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = crc.wrapping_shr(1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Locates a file in the blob directory, or explains why the test is skipping.
fn blob_file(name: &str) -> Option<PathBuf> {
    // `CARGO_MANIFEST_DIR` is `crates/eden-compress`; the blobs live at the
    // workspace root.
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(BLOB_DIR)
        .join(name);
    if path.is_file() {
        Some(path)
    } else {
        eprintln!(
            "skipping: {} not present (not committed, by design)",
            path.display()
        );
        None
    }
}

/// Locates the whole-file payload for a case, or explains the skip.
fn blob_path(stem: &str) -> Option<PathBuf> {
    blob_file(&format!("{stem}.gwblob"))
}

/// Decodes one case and asserts everything that can be asserted about it.
fn check(case: &WireCase) {
    let Some(path) = blob_path(case.stem) else {
        return;
    };
    let src = std::fs::read(&path).expect("read blob");
    assert_eq!(
        src.len(),
        case.compressed_bytes,
        "blob on disk does not match the declared compressed_bytes; the \
         payload or this expectation is stale"
    );

    let mut dst = vec![0u8; case.output_bytes];
    decompress_into(&src, &mut dst, None).expect("real wire payload must decode");

    // Check 1: CRC32 over the plaintext, chained over the 4-byte file id.
    let hash = crc32(crc32(0, &dst), &case.file_id.to_le_bytes());
    assert_eq!(
        hash,
        case.crc,
        "{}: CRC mismatch — the decoder produced {} bytes that are not what \
         the service checksummed",
        case.stem,
        dst.len()
    );

    // Check 2: the bytes themselves, when that build is on disk.
    if !case.executable {
        eprintln!(
            "{}: crc ok ({} bytes); no local ground truth",
            case.stem,
            dst.len()
        );
        return;
    }
    let Some(truth_path) = matching_executable(&dst) else {
        announce_skip(&format!(
            "{}: crc ok; no executable in EDEN_GAME_EXE / EDEN_GAME_EXE_DIR is this build",
            case.stem
        ));
        return;
    };
    eprintln!(
        "{}: {} bytes reproduce {} exactly",
        case.stem,
        dst.len(),
        truth_path.display()
    );
}

#[test]
#[ignore = "needs blobs/0005f0af, 0005f0b8 and 0005f0a4.gwblob (deliberately not committed)"]
fn real_wire_payloads_decode_to_what_the_service_declared() {
    for case in [&LATEST_EXE, &CURRENT_EXE, &SECOND_PAYLOAD] {
        check(case);
    }
}

/// The nibble-1 delta case.
///
/// `0x5f0af` and `0x5f0b8` are the **same executable at two builds**, both held
/// whole, so applying the delta to the first must reproduce the second byte for byte.
struct DeltaCase {
    /// The delta payload, as the file service sent it.
    payload: &'static str,
    /// The whole-file case supplying `old_source`.
    base: &'static WireCase,
    /// The whole-file case the delta must reproduce.
    expected: &'static WireCase,
    /// Bytes of `payload` on disk.
    compressed_bytes: usize,
}

/// `request { file_id: 0x5f0b8, version: 0x5f0af }`.
const EXE_DELTA: DeltaCase = DeltaCase {
    payload: "0005f0b8.delta-from-0005f0af.bin",
    base: &LATEST_EXE,
    expected: &CURRENT_EXE,
    compressed_bytes: 158_432,
};

/// Decodes one whole-file case and asserts its declared CRC, returning the
/// plaintext.
///
/// Separate from [`check`] because the delta check needs the *bytes*, and
/// needs to prove both ends are what they claim before comparing them: if
/// `old` is not really `0x5f0af`'s plaintext, a passing comparison proves
/// nothing and a failing one misleads.
fn decode_and_verify(case: &WireCase) -> Option<Vec<u8>> {
    let path = blob_path(case.stem)?;
    let src = std::fs::read(&path).expect("read blob");
    assert_eq!(
        src.len(),
        case.compressed_bytes,
        "{}: stale payload",
        case.stem
    );

    let mut dst = vec![0u8; case.output_bytes];
    decompress_into(&src, &mut dst, None).expect("whole-file payload must decode");
    let hash = crc32(crc32(0, &dst), &case.file_id.to_le_bytes());
    assert_eq!(
        hash, case.crc,
        "{}: CRC mismatch on the whole file",
        case.stem
    );
    Some(dst)
}

#[test]
#[ignore = "needs blobs/0005f0b8.delta-from-0005f0af.bin and both whole files (deliberately not committed)"]
fn the_delta_applied_to_the_old_build_reproduces_the_new_one_byte_for_byte() {
    let case = &EXE_DELTA;
    let Some(payload_path) = blob_file(case.payload) else {
        return;
    };
    let payload = std::fs::read(&payload_path).expect("read delta payload");
    assert_eq!(
        payload.len(),
        case.compressed_bytes,
        "delta payload on disk does not match the declared length"
    );

    // The header, read straight out of the payload: the one check here that is
    // independent of the decoder.
    //
    // The tree-1 alphabet is 256 literals, 29 window lengths and 29 delta
    // lengths, split at `0x11D`: 314 symbols. The first word of a nibble-1
    // stream, MSB first, is nibble `1`, then `biasWindow`, then `biasDelta`,
    // then the 16-bit alphabet size of the first tree.
    let head = u32::from_le_bytes(payload[..4].try_into().expect("four bytes"));
    assert_eq!(head >> 28, 1, "not a nibble-1 stream");
    assert_eq!((head >> 24) & 0xF, 2, "biasWindow");
    assert_eq!((head >> 20) & 0xF, 5, "biasDelta");
    assert_eq!(
        (head >> 4) & 0xFFFF,
        0x11D + 29,
        "tree-1 alphabet must be the three predicted regions"
    );

    // Both ends verified against the service's own CRCs before either is used
    // as the reference.
    let (Some(old), Some(expected)) = (
        decode_and_verify(case.base),
        decode_and_verify(case.expected),
    ) else {
        return;
    };

    let mut got = vec![0u8; case.expected.output_bytes];
    decompress_into(&payload, &mut got, Some(&old)).expect("the real delta must decode");

    if got != expected {
        let first = expected
            .iter()
            .zip(&got)
            .position(|(a, b)| a != b)
            .unwrap_or_default();
        let total = expected.iter().zip(&got).filter(|(a, b)| a != b).count();
        panic!(
            "delta decode differs: first differing byte at {first:#x}, {total} of {} bytes",
            expected.len()
        );
    }
    eprintln!(
        "{}: {} bytes of delta reproduce {} exactly ({} bytes)",
        case.payload,
        payload.len(),
        case.expected.stem,
        got.len()
    );
}

#[test]
#[ignore = "needs blobs/0005f0b8.delta-from-0005f0af.bin and blobs/0005f0af.gwblob"]
fn a_real_delta_against_a_damaged_base_is_refused_rather_than_misdecoded() {
    // The wrong-base case, built from real bytes rather than from an encoder.
    // Truncating the base drives a reference past its end; a base of the right
    // length with different content cannot be detected here, and the transfer
    // CRC is what catches that.
    let (Some(payload_path), Some(base_path)) =
        (blob_file(EXE_DELTA.payload), blob_path(EXE_DELTA.base.stem))
    else {
        return;
    };
    let payload = std::fs::read(&payload_path).expect("read delta payload");
    let base_src = std::fs::read(&base_path).expect("read base blob");
    let mut old = vec![0u8; EXE_DELTA.base.output_bytes];
    decompress_into(&base_src, &mut old, None).expect("base must decode");

    let mut dst = vec![0u8; EXE_DELTA.expected.output_bytes];

    // No base at all.
    assert_eq!(
        decompress_into(&payload, &mut dst, None).unwrap_err(),
        CompressError::DeltaBaseMissing
    );

    // A base too short to satisfy the references the stream makes.
    let err =
        decompress_into(&payload, &mut dst, Some(&old[..old.len().wrapping_div(2)])).unwrap_err();
    assert!(
        matches!(err, CompressError::DeltaSourceOutOfRange { .. }),
        "a truncated base must be refused, got {err}"
    );
    // An empty base fails on the stream's very first delta reference, and the
    // patch opens by taking 261 bytes from position 0 of the old build, which
    // is what two builds of one executable sharing a DOS header look like.
    assert_eq!(
        decompress_into(&payload, &mut dst, Some(&[])).unwrap_err(),
        CompressError::DeltaSourceOutOfRange {
            src_pos: 0,
            count: 261,
            source_len: 0,
        }
    );

    // A base of the right length but wrong content decodes — it must not, and
    // cannot, be detected here. Recorded so the limit is explicit rather than
    // assumed: this is why `eden-network` keeps the CRC.
    let zeroed = vec![0u8; old.len()];
    let outcome = decompress_into(&payload, &mut dst, Some(&zeroed));
    assert!(
        outcome.is_ok() || matches!(outcome, Err(CompressError::DeltaSourceOutOfRange { .. })),
        "a same-length wrong base must decode or be refused, never panic: {outcome:?}"
    );
}

/// Hands `decode` the damaged forms of `src`.
fn for_damaged_copies(src: &[u8], mut decode: impl FnMut(&[u8])) {
    // Truncations first: the shape a dropped connection produces.
    for cut in [
        0usize,
        1,
        3,
        4,
        7,
        8,
        64,
        4096,
        src.len().wrapping_div(2),
        src.len().saturating_sub(1),
    ] {
        decode(&src[..cut.min(src.len())]);
    }

    // Then single-byte corruptions, spread across the stream. Early offsets
    // hit the format nibble and the first tree descriptor; later ones land
    // mid-bitstream where a desynchronised code walks the tables.
    let mut corrupted = src.to_vec();
    let stride = src.len().wrapping_div(64);
    for i in 0usize..64 {
        let at = i.wrapping_mul(stride);
        let original = corrupted[at];
        corrupted[at] = original ^ 0xFF;
        decode(&corrupted);
        corrupted[at] = original;
    }
}

#[test]
#[ignore = "needs blobs/0005f0b8.delta-from-0005f0af.bin and blobs/0005f0af.gwblob"]
fn mutations_of_the_real_delta_are_refused_or_decoded_but_never_unsound() {
    // The same treatment the whole-file payload gets, on the branch that reads
    // out of a second buffer. A corrupted delta desynchronises the bitstream,
    // and a desynchronised delta stream is precisely how the cursor walks
    // somewhere it should not.
    let (Some(payload_path), Some(base_path)) =
        (blob_file(EXE_DELTA.payload), blob_path(EXE_DELTA.base.stem))
    else {
        return;
    };
    let src = std::fs::read(&payload_path).expect("read delta payload");
    let base_src = std::fs::read(&base_path).expect("read base blob");
    let mut old = vec![0u8; EXE_DELTA.base.output_bytes];
    decompress_into(&base_src, &mut old, None).expect("base must decode");
    let mut dst = vec![0u8; EXE_DELTA.expected.output_bytes];

    for_damaged_copies(&src, |damaged| {
        let _ = decompress_into(damaged, &mut dst, Some(&old));
    });

    // And the same stream against bases of every length, which is what drives
    // the old-source bound rather than the bitstream.
    for len in [
        0usize,
        1,
        4096,
        old.len().wrapping_div(3),
        old.len().saturating_sub(1),
        old.len(),
    ] {
        let _ = decompress_into(&src, &mut dst, Some(&old[..len]));
    }
}

#[test]
#[ignore = "needs blobs/0005f0af.gwblob (6 MB, deliberately not committed)"]
fn mutations_of_a_real_payload_are_refused_or_decoded_but_never_unsound() {
    // The blob came off a socket from a service with no authentication of any
    // kind, so it is untrusted input and so is anything derived from it. This
    // is the fuzz corpus's job done cheaply and deterministically: flip one
    // byte at a spread of offsets and require every outcome to be a decode or
    // a typed error, never a panic, a hang, or an out-of-bounds write.
    let Some(path) = blob_path(LATEST_EXE.stem) else {
        return;
    };
    let src = std::fs::read(&path).expect("read blob");
    let mut dst = vec![0u8; LATEST_EXE.output_bytes];

    for_damaged_copies(&src, |damaged| {
        let _ = decompress_into(damaged, &mut dst, None);
    });
}
