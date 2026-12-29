use super::{Action, CompletedTransfer, FileSession, MAX_INTEGRITY_ATTEMPTS, State, file_crc};
use crate::error::{IntegrityError, ProtocolError};
use crate::file::wire::{
    CONNECT_PAYLOAD, HEADER_BYTES, INITIAL_BATCH_ID, MAX_DECLARED_BYTES, MAX_MESSAGE_BYTES,
};
use eden_core::error::{Category, Classify, Retry};

/// Frames one server message: `{batch, kind, u16 length}` plus body.
fn msg(batch: u8, kind: u8, body: &[u8]) -> Vec<u8> {
    let length = u16::try_from(body.len().saturating_add(4)).expect("test message fits");
    let mut v = vec![batch, kind];
    v.extend_from_slice(&length.to_le_bytes());
    v.extend_from_slice(body);
    v
}

fn build_file_ids(manifest: u32, latest: u32, fallback: u32) -> Vec<u8> {
    let mut body = vec![0u8; 0x1c];
    body[0..4].copy_from_slice(&manifest.to_le_bytes());
    body[4..8].copy_from_slice(&0xBBBB_BBBBu32.to_le_bytes());
    body[8..12].copy_from_slice(&fallback.to_le_bytes());
    body[0x18..0x1c].copy_from_slice(&latest.to_le_bytes());
    msg(INITIAL_BATCH_ID, 2, &body)
}

fn file_info(file_id: u32, output: u32, compressed: u32, crc: u32) -> Vec<u8> {
    file_info_at(INITIAL_BATCH_ID, file_id, output, compressed, crc)
}

fn file_info_at(batch: u8, file_id: u32, output: u32, compressed: u32, crc: u32) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&file_id.to_le_bytes());
    body.extend_from_slice(&output.to_le_bytes());
    body.extend_from_slice(&compressed.to_le_bytes());
    body.extend_from_slice(&crc.to_le_bytes());
    msg(batch, 5, &body)
}

fn drain(s: &mut FileSession) -> Vec<Action> {
    let mut v = Vec::new();
    while let Some(a) = s.next_action() {
        v.push(a);
    }
    v
}

/// A session taken through connect and handshake, with `ids` requested.
fn ready_session(ids: &[u32]) -> FileSession {
    let mut s = FileSession::new();
    s.on_connected();
    s.request_files(ids);
    s.on_data(&build_file_ids(0x10, 0x20, 0x30))
        .expect("handshake");
    assert_eq!(s.state(), State::Ready);
    let _ = drain(&mut s);
    s
}

#[test]
fn connecting_emits_the_twenty_one_byte_blob_and_nothing_else() {
    let mut s = FileSession::new();
    assert_eq!(s.state(), State::Disconnected);
    s.on_connected();
    assert_eq!(s.state(), State::Handshaking);
    assert_eq!(drain(&mut s), vec![Action::Send(CONNECT_PAYLOAD.to_vec())]);
}

#[test]
fn requests_wait_for_the_handshake_then_go_out_with_no_window_message() {
    let mut s = FileSession::new();
    s.on_connected();
    s.request_files(&[0x1234]);
    // Nothing but the connect blob so far: the server has not identified
    // itself, so there is nothing to request against.
    assert_eq!(drain(&mut s), vec![Action::Send(CONNECT_PAYLOAD.to_vec())]);

    s.on_data(&build_file_ids(0x10, 0x20, 0x30))
        .expect("handshake");
    let actions = drain(&mut s);
    assert_eq!(
        actions[0],
        Action::ServerIds {
            manifest_id: 0x10,
            latest_exe_id: 0x20,
            depend_table_id: 0xBBBB_BBBB,
        }
    );
    // No window message: the initial window is already the announced one.
    // The request goes out in the next epoch, GWToolbox's split: `MainManifest
    // = 0x2F1` followed by `Request = 0x3F2`.
    assert_eq!(
        actions.len(),
        2,
        "server ids, then the request: {actions:?}"
    );
    assert_eq!(
        actions[1],
        Action::Send(vec![0xF2, 3, 12, 0, 0x34, 0x12, 0, 0, 0, 0, 0, 0])
    );
}

#[test]
fn the_exe_id_falls_back_to_plus_0x0c_when_plus_0x1c_is_zero() {
    // Headquarter and GWToolbox each read one of these
    // two fields as the exe id.
    let mut s = FileSession::new();
    s.on_connected();
    s.on_data(&build_file_ids(1, 0, 0xFEED)).expect("handshake");
    let ids = drain(&mut s);
    assert!(ids.contains(&Action::ServerIds {
        manifest_id: 1,
        latest_exe_id: 0xFEED,
        depend_table_id: 0xBBBB_BBBB,
    }));
}

/// A real, decodable payload in the archive's Huffman+LZ representation:
/// 36 compressed bytes that expand to `b"ABCDDCBA"` eight times.
///
/// Synthetic, not lifted from the archive. Checked against
/// Headquarter's `compress.c`, as `eden-compress`'s own fixtures are.
const DECODABLE: &[u8] = &[
    0x0b, 0x45, 0x00, 0x00, 0x10, 0xda, 0x40, 0x83, 0x44, 0x08, 0x21, 0x84, 0x52, 0xc8, 0x00, 0x80,
    0x5d, 0x80, 0x74, 0x01, 0x05, 0x48, 0x17, 0x20, 0x80, 0x74, 0x01, 0xd2, 0x48, 0x17, 0x20, 0x5d,
    0x00, 0x00, 0x80, 0x05,
];
/// What [`DECODABLE`] expands to: 64 bytes.
const DECODED_LEN: u32 = 64;
/// `crc32(crc32(0, plain), 7u32.to_le_bytes())` for file id 7.
const DECODED_CRC: u32 = 0x775B_991C;

fn decoded_plain() -> Vec<u8> {
    b"ABCDDCBA".repeat(8)
}

#[test]
fn a_whole_transfer_arrives_decodes_and_completes() {
    let mut s = ready_session(&[7]);
    let compressed_bytes = u32::try_from(DECODABLE.len()).expect("fixture fits");
    s.on_data(&file_info(7, DECODED_LEN, compressed_bytes, DECODED_CRC))
        .expect("info");
    assert_eq!(
        drain(&mut s),
        vec![Action::TransferStarted {
            file_id: 7,
            compressed_bytes,
            output_bytes: DECODED_LEN,
        }]
    );

    let (head, tail) = DECODABLE.split_at(10);
    s.on_data(&msg(INITIAL_BATCH_ID, 6, head))
        .expect("first half");
    assert_eq!(s.progress().expect("in flight").received, 10);
    assert!(
        drain(&mut s).is_empty(),
        "no action until the transfer ends"
    );

    s.on_data(&msg(INITIAL_BATCH_ID, 6, tail))
        .expect("second half");
    assert_eq!(
        drain(&mut s),
        vec![
            // The last file: the remainder is acknowledged at once.
            Action::Send(vec![0xF2, 7, 8, 0, 36, 0, 0, 0]),
            Action::TransferComplete(CompletedTransfer {
                file_id: 7,
                plain: decoded_plain(),
                compressed: DECODABLE.to_vec(),
                output_bytes: DECODED_LEN,
                crc: DECODED_CRC,
            })
        ]
    );
    assert!(s.is_idle());
    assert_eq!(s.received_total(), compressed_bytes.into());
}

/// The `u32` at `at` in a sent message.
fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*bytes[at..].first_chunk::<4>().expect("a word"))
}

/// The decode failure's reason for a nibble-1 payload sent as file 7.
fn nibble_one_reason(s: &mut FileSession) -> &'static str {
    let body = [0x00u8, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00];
    s.on_data(&file_info(7, 64, 8, 0xDEAD_BEEF)).expect("info");
    s.on_data(&msg(INITIAL_BATCH_ID, 6, &body))
        .expect("payload");
    match drain(s).pop() {
        Some(Action::TransferFailed(IntegrityError::DecompressionFailed { reason, .. })) => reason,
        Some(Action::TransferFailed(IntegrityError::ChecksumMismatch { .. })) => "checksum",
        other => panic!("expected a failed transfer, got {other:?}"),
    }
}

/// The version goes on the wire after the id, and the base
/// reaches the decoder: a nibble-1 payload is refused as "no base" only
/// when none was given.
#[test]
fn a_delta_request_sends_its_version_and_decodes_against_its_base() {
    let mut s = FileSession::new();
    s.on_connected();
    s.request_versions(vec![(7, Some((5, std::sync::Arc::from(vec![0u8; 16]))))]);
    s.on_data(&build_file_ids(0x10, 0x20, 0x30))
        .expect("handshake");
    let sent = drain(&mut s);
    let Some(Action::Send(request)) = sent.last() else {
        panic!("expected the request, got {sent:?}");
    };
    assert_eq!((word(request, 4), word(request, 8)), (7, 5));
    assert_ne!(nibble_one_reason(&mut s), "delta base not supplied");

    let mut whole = ready_session(&[7]);
    assert_eq!(nibble_one_reason(&mut whole), "delta base not supplied");
}

/// A delta base does not survive a reconnect: the id is asked again whole.
#[test]
fn a_delta_outstanding_at_a_disconnect_is_requested_again_whole() {
    let mut s = FileSession::new();
    s.on_connected();
    s.on_data(&build_file_ids(0x10, 0x20, 0x30))
        .expect("handshake");
    s.request_versions(vec![(7, Some((5, std::sync::Arc::from(vec![0u8; 16]))))]);
    s.on_disconnected();
    s.on_connected();
    s.on_data(&build_file_ids(0x10, 0x20, 0x30))
        .expect("handshake again");
    let sent = drain(&mut s);
    let Some(Action::Send(request)) = sent.last() else {
        panic!("expected the request, got {sent:?}");
    };
    assert_eq!((word(request, 4), word(request, 8)), (7, 0));
    assert_eq!(nibble_one_reason(&mut s), "delta base not supplied");
}

#[test]
fn a_payload_that_does_not_decode_fails_the_transfer_without_disconnecting() {
    // Format nibble 2: not the Huffman+LZ branch and not the delta
    // branch, so the decompressor calls it corrupt data. Retail's remedy
    // is to drop and re-request, never to drop the connection — the
    // session must stay usable.
    let mut s = ready_session(&[7]);
    let body = [0x00u8, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00];
    s.on_data(&file_info(7, 64, 8, 0xDEAD_BEEF)).expect("info");
    let _ = drain(&mut s);
    s.on_data(&msg(INITIAL_BATCH_ID, 6, &body))
        .expect("payload");

    assert_eq!(
        drain(&mut s),
        vec![
            Action::Send(vec![0xF2, 7, 8, 0, 8, 0, 0, 0]),
            Action::TransferFailed(IntegrityError::DecompressionFailed {
                file_id: 7,
                // The decoder cannot place a format-nibble rejection in the
                // output, so `offset` is 0 -- see `output_offset`.
                offset: 0,
                reason: "unknown format nibble",
            })
        ],
        "a bad payload must not produce a Disconnect"
    );
    assert!(s.is_idle(), "the session survives a failed transfer");
    assert_eq!(s.state(), State::Ready);
}

#[test]
fn a_checksum_mismatch_fails_the_transfer_without_disconnecting() {
    // The payload decodes cleanly; the declared CRC is simply wrong.
    // Retail drops the buffer and re-requests. Not fatal.
    let mut s = ready_session(&[7]);
    let compressed_bytes = u32::try_from(DECODABLE.len()).expect("fixture fits");
    s.on_data(&file_info(7, DECODED_LEN, compressed_bytes, 0x0BAD_0BAD))
        .expect("info");
    let _ = drain(&mut s);
    s.on_data(&msg(INITIAL_BATCH_ID, 6, DECODABLE))
        .expect("payload");

    assert_eq!(
        drain(&mut s),
        vec![
            Action::Send(vec![0xF2, 7, 8, 0, 36, 0, 0, 0]),
            Action::TransferFailed(IntegrityError::ChecksumMismatch {
                file_id: 7,
                expected: 0x0BAD_0BAD,
                actual: DECODED_CRC,
                bytes: DECODED_LEN,
            })
        ]
    );
    assert!(s.is_idle());
    assert_eq!(s.state(), State::Ready);
}

#[test]
fn risk_one_is_refused_at_parse_before_any_buffer_exists() {
    // `compressedBytes > outputBytes` must never size a buffer.
    //
    // Eden refuses it two layers earlier than the decoder, at message
    // parse, so `CompressError::CompressedLongerThanOutput` is
    // unreachable from the session and no buffer is ever sized. That is
    // why the recoverable error here is a `ProtocolError`, not a
    // `NetworkError::Decompress`: the shape never reaches the decode.
    let mut s = ready_session(&[7]);
    let err = s
        .on_data(&file_info(7, 64, 65, 0))
        .expect_err("compressed > output must be refused");
    assert_eq!(
        err,
        ProtocolError::CompressedExceedsOutput {
            compressed: 65,
            output: 64,
        }
    );
}

/// The end-to-end proof: a real wire payload, fed through the real session in
/// real-sized data messages, decoding to the real executable.
///
/// `#[ignore]`d and skipping with a printed reason, because `blobs/` is
/// deliberately not committed — a 6 MB payload does not belong in the
/// tree, and `.gitignore` says to commit the expectations and never the
/// bytes. The declared sizes and CRC below are the committed part.
///
/// Run with:
/// `cargo test -p eden-network --lib real_wire -- --ignored --nocapture`
#[test]
#[ignore = "needs blobs/0005f0af.gwblob (6 MB, deliberately not committed)"]
fn a_real_wire_payload_decodes_through_the_session_to_the_client_executable() {
    const FILE_ID: u32 = 0x0005_F0AF;
    const COMPRESSED: u32 = 6_248_656;
    const OUTPUT: u32 = 10_483_904;
    const CRC: u32 = 0x4E18_CFEC;

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("blobs")
        .join("0005f0af.gwblob");
    let Ok(blob) = std::fs::read(&path) else {
        eprintln!("skipping: {} not present", path.display());
        return;
    };
    assert_eq!(
        u32::try_from(blob.len()).expect("fits"),
        COMPRESSED,
        "the blob no longer matches the committed expectation"
    );

    let mut s = ready_session(&[FILE_ID]);
    s.on_data(&file_info(FILE_ID, OUTPUT, COMPRESSED, CRC))
        .expect("file info");
    let _ = drain(&mut s);

    // Real-sized data messages: the wire caps one at MAX_MESSAGE_BYTES
    // including its 4-byte header, so ~191 of them carry this payload.
    // Driving it in one giant call would skip the reassembly path, which
    // is precisely the part a decoder fed from a buffer depends on.
    let chunk = usize::from(MAX_MESSAGE_BYTES) - HEADER_BYTES;
    let mut completed = None;
    for part in blob.chunks(chunk) {
        s.on_data(&msg(INITIAL_BATCH_ID, 6, part))
            .expect("data message");
        for action in drain(&mut s) {
            assert_ne!(
                action,
                Action::Disconnect,
                "a valid transfer must never disconnect"
            );
            if let Action::TransferComplete(t) = action {
                completed = Some(t);
            }
        }
    }

    let done = completed.expect("the transfer must complete");
    assert_eq!(done.file_id, FILE_ID);
    assert_eq!(done.output_bytes, OUTPUT);
    assert_eq!(
        u32::try_from(done.plain.len()).expect("fits"),
        OUTPUT,
        "decoded length"
    );
    assert_eq!(done.compressed.len(), blob.len(), "the wire bytes are kept");

    // The CRC was already checked by `finish` -- reaching
    // `TransferComplete` at all is that assertion. This re-states it so
    // the test fails loudly rather than silently if `finish` ever stops
    // checking.
    let computed = file_crc(&done.plain, FILE_ID);
    assert_eq!(computed, CRC, "declared CRC");

    // Ground truth, when an archived copy of that build is on disk
    // (`EDEN_GAME_EXE`, or a game executable in `EDEN_GAME_EXE_DIR`): these bytes are a
    // whole retail executable, so the decode is checkable against a
    // known-good file rather than only against a 32-bit checksum. Not the
    // live install by default: it patches on launch, so it is no stable
    // identity for this build. The same lookup as `eden-compress`'s `wire`
    // tests, duplicated because those are private to that crate.
    if let Some(exe) = matching_executable(&done.plain) {
        eprintln!("{OUTPUT} bytes reproduce {} exactly", exe.display());
    } else {
        let required = std::env::var_os("EDEN_REQUIRE_GAME_EXE").is_some_and(|v| v == "1");
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_EXE=1 but no executable in EDEN_GAME_EXE / EDEN_GAME_EXE_DIR \
             is this build"
        );
        eprintln!(
            "SKIPPED -- NOT A PASS: crc ok; no executable in EDEN_GAME_EXE / \
             EDEN_GAME_EXE_DIR is this build for a byte comparison"
        );
    }
}

/// The retail executable whose bytes are `plain`, if one is on disk:
/// `EDEN_GAME_EXE`, then every game executable in `EDEN_GAME_EXE_DIR`.
fn matching_executable(plain: &[u8]) -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = std::env::var_os("EDEN_GAME_EXE")
        .map(std::path::PathBuf::from)
        .into_iter()
        .collect();
    let dir = std::env::var_os("EDEN_GAME_EXE_DIR");
    if let Some(entries) = dir.and_then(|d| std::fs::read_dir(d).ok()) {
        candidates.extend(
            entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    let exe = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"));
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    exe && name.starts_with("Gw")
                }),
        );
    }
    let len = u64::try_from(plain.len()).ok()?;
    candidates.into_iter().find(|p| {
        std::fs::metadata(p).is_ok_and(|m| m.len() == len)
            && std::fs::read(p).is_ok_and(|bytes| bytes == plain)
    })
}

#[test]
fn integrity_failures_classify_as_integrity_and_carry_no_leaked_payload() {
    // The decoder's error never crosses
    // this boundary -- not as a field, not as a `#[source]`, not as a
    // string. `reason` comes from a closed literal set.
    let e = IntegrityError::DecompressionFailed {
        file_id: 0x5F0AF,
        offset: 0,
        reason: "malformed huffman tree",
    };
    assert_eq!(e.code(), "EDEN-2101");
    assert_eq!(e.category(), Category::Integrity);
    assert!(std::error::Error::source(&e).is_none(), "nothing to leak");

    let e = IntegrityError::ChecksumMismatch {
        file_id: 0x5F0AF,
        expected: 1,
        actual: 2,
        bytes: 64,
    };
    assert_eq!(e.code(), "EDEN-2102");
    assert_eq!(e.category(), Category::Integrity);
    assert!(std::error::Error::source(&e).is_none());

    // The retry bound is the driver's, because `Classify` is a pure function of
    // the variant and has nowhere to count.
    assert_eq!(MAX_INTEGRITY_ATTEMPTS, 3);
    assert!(matches!(e.retry(), Retry::Automatic { .. }));
}

#[test]
fn a_message_split_across_every_possible_boundary_still_parses() {
    // The framing loop's whole job: a segment boundary may fall anywhere,
    // including inside the 4-byte header.
    //
    // The payload is the real decodable fixture, so this now also proves
    // the decode happens exactly once and lands on the same bytes however
    // the stream was chopped up — a decoder fed from a reassembly buffer
    // is exactly where a segmentation bug would show as corrupt output
    // rather than as a parse failure.
    let compressed_bytes = u32::try_from(DECODABLE.len()).expect("fixture fits");
    let info = file_info(7, DECODED_LEN, compressed_bytes, DECODED_CRC);
    let data = msg(INITIAL_BATCH_ID, 6, DECODABLE);
    let mut stream = info.clone();
    stream.extend_from_slice(&data);

    for split in 1..stream.len() {
        let mut s = ready_session(&[7]);
        let (a, b) = stream.split_at(split);
        s.on_data(a).expect("first segment");
        s.on_data(b).expect("second segment");
        let completed: Vec<_> = drain(&mut s)
            .into_iter()
            .filter_map(|a| match a {
                Action::TransferComplete(t) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(completed.len(), 1, "split at {split} lost the transfer");
        assert_eq!(
            completed[0].plain,
            decoded_plain(),
            "split at {split} decoded to the wrong bytes"
        );
    }
}

#[test]
fn two_messages_in_one_segment_are_both_handled() {
    let mut s = ready_session(&[7]);
    let mut stream = file_info(7, 100, 4, 1);
    stream.extend_from_slice(&msg(INITIAL_BATCH_ID, 6, &[1, 2, 3, 4]));
    s.on_data(&stream).expect("both");
    assert!(s.is_idle());
}

#[test]
fn data_without_a_file_info_is_refused() {
    let mut s = ready_session(&[7]);
    assert_eq!(
        s.on_data(&msg(INITIAL_BATCH_ID, 6, &[1])),
        Err(ProtocolError::DataWithoutInfo)
    );
    assert_eq!(s.state(), State::Failed);
    assert!(drain(&mut s).contains(&Action::Disconnect));
}

#[test]
fn a_second_file_info_mid_transfer_is_refused() {
    let mut s = ready_session(&[7, 8]);
    s.on_data(&file_info(7, 100, 8, 1)).expect("info");
    assert_eq!(
        s.on_data(&file_info(8, 100, 8, 1)),
        Err(ProtocolError::TransferAlreadyInProgress {
            file_id: 8,
            in_flight: 7,
        })
    );
}

#[test]
fn an_unsolicited_file_info_is_refused() {
    // A file id nobody asked for must not open a transfer.
    let mut s = ready_session(&[7]);
    assert_eq!(
        s.on_data(&file_info(999, 100, 8, 1)),
        Err(ProtocolError::UnsolicitedFile { file_id: 999 })
    );
}

#[test]
fn payload_beyond_the_declared_size_is_refused() {
    // The last byte is the one that would overrun.
    let mut s = ready_session(&[7]);
    s.on_data(&file_info(7, 100, 4, 1)).expect("info");
    assert_eq!(
        s.on_data(&msg(INITIAL_BATCH_ID, 6, &[1, 2, 3, 4, 5])),
        Err(ProtocolError::PayloadExceedsDeclared {
            extra: 5,
            declared: 4,
        })
    );
}

#[test]
fn a_declared_size_over_the_cap_never_reaches_an_allocation() {
    // The point of the cap is that `Vec::with_capacity` is never called with an
    // attacker's number. `MAX_DECLARED_BYTES + 1` is rejected in `wire`, before
    // this session sees a transfer at all.
    let mut s = ready_session(&[7]);
    let err = s
        .on_data(&file_info(7, MAX_DECLARED_BYTES + 1, 8, 1))
        .expect_err("over cap");
    assert!(matches!(err, ProtocolError::DeclaredSizeOutOfRange { .. }));
    assert!(s.progress().is_none());
}

#[test]
fn a_batch_epoch_out_of_sequence_disconnects() {
    // Current or next, nothing else.
    let mut s = ready_session(&[7]);
    assert_eq!(
        s.on_data(&msg(INITIAL_BATCH_ID.wrapping_add(2), 9, &[])),
        Err(ProtocolError::BatchOutOfSequence {
            found: INITIAL_BATCH_ID.wrapping_add(2),
            expected: INITIAL_BATCH_ID,
        })
    );
}

#[test]
fn the_next_batch_epoch_is_accepted_and_becomes_current() {
    let mut s = ready_session(&[7]);
    let next = INITIAL_BATCH_ID.wrapping_add(1);
    s.on_data(&msg(next, 9, &[]))
        .expect("epoch may advance by one");
    // ...and now the old one is out of sequence, since it is neither the
    // current epoch nor its successor.
    assert!(s.on_data(&msg(INITIAL_BATCH_ID, 9, &[])).is_err());
}

#[test]
fn an_unassigned_message_type_disconnects() {
    // At the session level: type 7 server-to-client is not a message, whatever
    // GWToolbox's `FStoC_Complete` suggests.
    let mut s = ready_session(&[7]);
    assert_eq!(
        s.on_data(&msg(INITIAL_BATCH_ID, 7, &[0, 0, 0, 0])),
        Err(ProtocolError::UnknownMessageType { kind: 7 })
    );
    assert_eq!(s.state(), State::Failed);
}

#[test]
fn file_not_found_names_the_id_when_exactly_one_was_outstanding() {
    // The message carries no id; with a single outstanding request it can only
    // mean that one.
    let mut s = ready_session(&[0xABC]);
    assert_eq!(
        s.on_data(&msg(INITIAL_BATCH_ID, 4, &[])),
        Err(ProtocolError::FileNotFound {
            file_id: Some(0xABC)
        })
    );
    // And it must not go back on the queue: that is the reconnect loop.
    assert!(s.is_idle());
}

#[test]
fn file_not_found_names_no_id_when_several_were_outstanding() {
    // Three ids outstanding, and the wire says only "one of them is
    // absent". The protocol does not say which, so the error names none.
    let mut s = ready_session(&[0xABC, 0xDEF, 0x123]);
    let err = s.on_data(&msg(INITIAL_BATCH_ID, 4, &[]));
    assert_eq!(err, Err(ProtocolError::FileNotFound { file_id: None }));
    // Specifically: not the oldest, which is what a `pop_front` would
    // have named, and not either of the others. Asserted on the one
    // error the session produced, not by feeding it more input — a
    // second message would be refused for being sent to a failed
    // session, which would prove nothing about attribution.
    for id in [0xABC_u32, 0xDEF, 0x123] {
        assert_ne!(err, Err(ProtocolError::FileNotFound { file_id: Some(id) }));
    }
    assert_eq!(s.state(), State::Failed);
    // The candidate set is not silently thinned either: nothing was
    // removed, so a driver that re-requests still has all three.
    assert!(!s.is_idle());
}

#[test]
fn file_not_found_names_no_id_when_nothing_was_outstanding() {
    // The unsolicited case: a hostile peer sends type 4 with no request
    // pending at all. No id is reported: `0` is a file id.
    let mut s = ready_session(&[]);
    assert_eq!(
        s.on_data(&msg(INITIAL_BATCH_ID, 4, &[])),
        Err(ProtocolError::FileNotFound { file_id: None })
    );
}

#[test]
fn a_cancel_is_sent_and_its_response_accepted_exactly_once() {
    let mut s = ready_session(&[7]);
    s.cancel();
    let sends: Vec<Vec<u8>> = drain(&mut s)
        .into_iter()
        .filter_map(|a| match a {
            Action::Send(b) => Some(b),
            _ => None,
        })
        .collect();
    assert_eq!(sends.len(), 1);
    assert_eq!(
        sends[0],
        vec![INITIAL_BATCH_ID.wrapping_add(1), 0x0F, 0x04, 0x00]
    );

    s.on_data(&msg(INITIAL_BATCH_ID, 15, &[0, 0, 0, 0]))
        .expect("the cancel we sent may be answered");
    // ...but only once: a second answer has nothing outstanding to answer.
    assert!(
        s.on_data(&msg(INITIAL_BATCH_ID, 15, &[0, 0, 0, 0]))
            .is_err()
    );
}

#[test]
fn a_ping_is_a_bare_four_byte_message_and_its_response_is_ignored() {
    // Type 8, four bytes, no payload. Retail's timer fires every
    // 300000 ms; owning that clock is the driver's job, not the session's.
    let mut s = ready_session(&[]);
    s.ping();
    assert_eq!(
        drain(&mut s),
        vec![Action::Send(vec![INITIAL_BATCH_ID, 0x08, 0x04, 0x00])]
    );
    s.on_data(&msg(INITIAL_BATCH_ID, 9, &[]))
        .expect("ping response");
    assert_eq!(drain(&mut s), []);
}

#[test]
fn an_unrequested_cancel_response_is_refused() {
    let mut s = ready_session(&[7]);
    let err = s
        .on_data(&msg(INITIAL_BATCH_ID, 15, &[0, 0, 0, 0]))
        .expect_err("nothing was cancelled");
    assert!(matches!(
        err,
        ProtocolError::UnexpectedMessage { kind: 15, .. }
    ));
}

#[test]
fn a_full_window_is_acknowledged_with_a_delta_and_a_bumped_epoch() {
    // Flow control: the number sent is bytes
    // since the last acknowledgement, not a cumulative offset.
    // The server answers the `0xF2` request in `0xF2`, so the send epoch has
    // caught up and the first acknowledgement advances it to `0xF3`:
    // GWToolbox's `RequestMore = 0x7F3`. The second finds the server still in
    // `0xF2` and stays in `0xF3`.
    let mut s = ready_session(&[7]);
    s.on_data(&file_info_at(0xF2, 7, 0x9000, 0x9000, 1))
        .expect("info");
    let _ = drain(&mut s);

    // 0x8000 bytes in 0x2000-byte messages fill exactly two windows.
    for _ in 0..4 {
        s.on_data(&msg(0xF2, 6, &[0xAA; 0x2000])).expect("data");
    }
    let sends: Vec<Action> = drain(&mut s);
    assert_eq!(
        sends,
        vec![
            Action::Send(vec![0xF3, 7, 8, 0, 0x00, 0x40, 0, 0]),
            Action::Send(vec![0xF3, 7, 8, 0, 0x00, 0x40, 0, 0]),
        ],
        "each acknowledgement reports one window, not a running total"
    );
}

#[test]
fn a_finished_file_with_nothing_else_requested_is_acknowledged_at_once() {
    // At the end of the last file the client acknowledges the remainder
    // without waiting for a full window, in the epoch as it stands.
    let mut s = ready_session(&[7]);
    s.on_data(&file_info_at(0xF2, 7, 0x100, 0x100, 1))
        .expect("info");
    let _ = drain(&mut s);
    s.on_data(&msg(0xF2, 6, &[0xAA; 0x100])).expect("data");
    let sends: Vec<Action> = drain(&mut s)
        .into_iter()
        .filter(|a| matches!(a, Action::Send(_)))
        .collect();
    assert_eq!(
        sends,
        vec![Action::Send(vec![0xF2, 7, 8, 0, 0x00, 0x01, 0, 0])]
    );
}

#[test]
fn a_finished_file_with_more_requested_waits_for_the_window() {
    let mut s = ready_session(&[7, 8]);
    s.on_data(&file_info_at(0xF2, 7, 0x100, 0x100, 1))
        .expect("info");
    let _ = drain(&mut s);
    s.on_data(&msg(0xF2, 6, &[0xAA; 0x100])).expect("data");
    assert!(
        !drain(&mut s).iter().any(|a| matches!(a, Action::Send(_))),
        "id 8 is still outstanding, so 0x100 bytes stay unacknowledged"
    );
}

/// Ids carried by the type-3 messages among `actions`, one list per
/// message, walking past an acknowledgement sent in front of one.
fn requested(actions: &[Action]) -> Vec<Vec<u32>> {
    let mut out = Vec::new();
    for a in actions {
        let Action::Send(mut b) = a.clone() else {
            continue;
        };
        while b.len() >= 4 {
            let len = usize::from(u16::from_le_bytes([b[2], b[3]]));
            if b[1] == 3 {
                out.push(
                    b[4..len]
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .collect(),
                );
            }
            b.drain(..len);
        }
    }
    out
}

#[test]
fn requests_go_sixteen_per_message_with_at_most_thirty_two_in_flight() {
    let ids: Vec<u32> = (1..=40).collect();
    let mut s = ready_session(&[]);
    s.request_files(&ids);
    let actions = drain(&mut s);
    let sent = requested(&actions);
    assert_eq!(
        sent,
        vec![(1..=16).collect::<Vec<_>>(), (17..=32).collect()]
    );
    // Each message is its own send, header `{epoch, 3, u16 4 + 16 * 8}`.
    let Action::Send(first) = &actions[0] else {
        panic!("expected a send, got {:?}", actions[0]);
    };
    assert_eq!(first[..4], [0xF2, 3, 132, 0]);
    assert_eq!(first.len(), 132);
}

#[test]
fn a_finished_file_refills_only_once_sixteen_or_fewer_are_in_flight() {
    let ids: Vec<u32> = (1..=40).collect();
    let mut s = ready_session(&[]);
    s.request_files(&ids);
    let _ = drain(&mut s);
    // Finish files 1..=15: in flight falls from 32 to 17, still no refill.
    for id in 1..=15u32 {
        s.on_data(&file_info_at(0xF2, id, 4, 4, 1)).expect("info");
        s.on_data(&msg(0xF2, 6, &[0; 4])).expect("data");
    }
    assert_eq!(requested(&drain(&mut s)), Vec::<Vec<u32>>::new());
    // The sixteenth leaves 16 in flight: the last 8 ids go out together.
    s.on_data(&file_info_at(0xF2, 16, 4, 4, 1)).expect("info");
    s.on_data(&msg(0xF2, 6, &[0; 4])).expect("data");
    let actions = drain(&mut s);
    assert_eq!(requested(&actions), vec![(33..=40).collect::<Vec<_>>()]);
    // The 64 bytes not yet acknowledged ride in front of the request, both
    // in the epoch the request advanced to.
    let send = actions.iter().find_map(|a| match a {
        Action::Send(b) => Some(b),
        _ => None,
    });
    assert_eq!(
        send.map(|b| &b[..12]),
        Some(&[0xF3, 7, 8, 0, 64, 0, 0, 0, 0xF3, 3, 68, 0][..])
    );
}

/// Server message in `batch` with no effect but the epoch: a ping response.
fn epoch(batch: u8) -> Vec<u8> {
    msg(batch, 9, &[])
}

#[test]
fn four_fast_epochs_double_the_window_and_announce_it() {
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    let mut s = ready_session(&[]);
    s.set_test_now(t0);
    // Each round: Eden's request advances its epoch, the server answers in
    // the next one within 10 s. Eden's epochs are F2.. and the server's
    // follow one behind.
    for round in 0..4u32 {
        s.request_files(&[100 + round]);
        let server = INITIAL_BATCH_ID.wrapping_add(u8::try_from(round + 1).expect("small"));
        s.set_test_now(t0 + Duration::from_millis(u64::from(round) * 20_000 + 9_000));
        s.on_data(&epoch(server)).expect("epoch");
        s.set_test_now(t0 + Duration::from_millis(u64::from(round + 1) * 20_000));
        let windows: Vec<Action> = drain(&mut s)
            .into_iter()
            .filter(|a| matches!(a, Action::Send(b) if b[1] == 0x10))
            .collect();
        if round < 3 {
            assert!(windows.is_empty(), "round {round}: {windows:?}");
        } else {
            // `{epoch, 0x10, u16 12, u32 4, u32 0x8000}`, in Eden's current
            // epoch.
            assert_eq!(
                windows,
                vec![Action::Send(vec![
                    0xF5, 0x10, 12, 0, 4, 0, 0, 0, 0, 0x80, 0, 0
                ])]
            );
        }
    }
}

/// The window messages a ready session sends over four epochs, each 20 s
/// slow.
fn window_messages_over_four_slow_epochs(mut s: FileSession) -> Vec<Action> {
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    s.set_test_now(t0);
    let mut sent = Vec::new();
    let mut now = t0;
    for (file, batch) in (100..104).zip(1..) {
        s.set_test_now(now);
        s.request_files(&[file]);
        let server = INITIAL_BATCH_ID.wrapping_add(batch);
        s.set_test_now(now.checked_add(Duration::from_secs(20)).expect("a time"));
        now = now.checked_add(Duration::from_secs(100)).expect("a time");
        s.on_data(&epoch(server)).expect("epoch");
        sent.extend(
            drain(&mut s)
                .into_iter()
                .filter(|a| matches!(a, Action::Send(b) if b[1] == 0x10)),
        );
    }
    sent
}

#[test]
fn four_slow_epochs_halve_the_window() {
    assert_eq!(
        window_messages_over_four_slow_epochs(ready_session(&[])),
        vec![Action::Send(vec![
            0xF5, 0x10, 12, 0, 4, 0, 0, 0, 0, 0x20, 0, 0
        ])]
    );
}

#[test]
fn a_disconnect_requeues_outstanding_ids_and_drops_the_partial_transfer() {
    let mut s = ready_session(&[7, 8]);
    s.on_data(&file_info(7, 100, 8, 1)).expect("info");
    s.on_data(&msg(INITIAL_BATCH_ID, 6, &[1, 2, 3]))
        .expect("partial");
    let _ = drain(&mut s);

    s.on_disconnected();
    assert_eq!(s.state(), State::Disconnected);
    assert!(s.progress().is_none(), "the partial transfer is discarded");
    assert!(!s.is_idle(), "the file in flight is still owed");

    // Reconnecting re-requests what was in flight: the file whose transfer
    // was cut off first, then the id that had not been answered.
    s.on_connected();
    let _ = drain(&mut s);
    s.on_data(&build_file_ids(1, 2, 3)).expect("handshake");
    assert_eq!(s.state(), State::Ready);
    assert_eq!(requested(&drain(&mut s)), vec![vec![7, 8]]);
}

#[test]
fn requesting_the_same_id_twice_asks_once() {
    let mut s = ready_session(&[]);
    s.request_files(&[5, 5, 5]);
    let sends: Vec<Vec<u8>> = drain(&mut s)
        .into_iter()
        .filter_map(|a| match a {
            Action::Send(b) if b[1] == 3 => Some(b),
            _ => None,
        })
        .collect();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].len(), 12, "one 8-byte entry, not three");
}

#[test]
fn more_than_sixteen_ids_are_split_across_messages() {
    let ids: Vec<u32> = (1..=20).collect();
    let mut s = ready_session(&[]);
    s.request_files(&ids);
    // Two sends, one type-3 message each: 16 ids, then the other 4, both
    // in `0xF2` (the second finds the epoch already ahead of the server's).
    let actions = drain(&mut s);
    assert_eq!(
        requested(&actions),
        vec![(1..=16).collect::<Vec<_>>(), (17..=20).collect()]
    );
    let Action::Send(second) = &actions[1] else {
        panic!("expected a send, got {:?}", actions[1]);
    };
    assert_eq!(second[..4], [0xF2, 3, 4 + 4 * 8, 0]);
}

/// The acknowledgements a session sends for `0x10000` bytes of one
/// `0x11000`-byte file, in `0x2000`-byte messages.
fn acks_for_64_kib(s: &mut FileSession) -> Vec<Action> {
    s.on_data(&file_info_at(0xF2, 7, 0x11000, 0x11000, 1))
        .expect("info");
    let _ = drain(s);
    for _ in 0..8 {
        s.on_data(&msg(0xF2, 6, &[0xAA; 0x2000])).expect("data");
    }
    drain(s)
}

/// GWToolbox's Download Speed: off (the default) the window starts at
/// 16 KiB, unannounced; on, the session announces 32 KiB on becoming
/// ready, in the epoch as it stands and in front of the request, and
/// acknowledges every 32 KiB.
#[test]
fn the_max_window_switch_starts_at_32_kib_and_announces_it() {
    let ack = |bytes: u32| {
        let mut v = vec![0xF3, 7, 8, 0];
        v.extend_from_slice(&bytes.to_le_bytes());
        Action::Send(v)
    };
    let mut off = ready_session(&[7]);
    assert_eq!(acks_for_64_kib(&mut off), vec![ack(0x4000); 4]);

    let mut on = FileSession::new().with_max_window(true);
    on.on_connected();
    on.request_files(&[7]);
    on.on_data(&build_file_ids(0x10, 0x20, 0x30))
        .expect("handshake");
    let sends: Vec<Action> = drain(&mut on)
        .into_iter()
        .filter(|a| matches!(a, Action::Send(_)))
        .collect();
    assert_eq!(
        sends,
        vec![
            Action::Send(CONNECT_PAYLOAD.to_vec()),
            Action::Send(vec![0xF1, 0x10, 12, 0, 4, 0, 0, 0, 0, 0x80, 0, 0]),
            Action::Send(vec![0xF2, 3, 12, 0, 7, 0, 0, 0, 0, 0, 0, 0]),
        ]
    );
    assert_eq!(acks_for_64_kib(&mut on), vec![ack(0x8000); 2]);
}

/// With the window held at 32 KiB, four slow epochs leave it there: no
/// window message, where the client's would halve it.
#[test]
fn the_max_window_switch_never_shrinks_the_window() {
    let mut s = FileSession::new().with_max_window(true);
    s.on_connected();
    s.on_data(&build_file_ids(0x10, 0x20, 0x30))
        .expect("handshake");
    let _ = drain(&mut s);
    assert_eq!(
        window_messages_over_four_slow_epochs(s),
        Vec::<Action>::new()
    );
}
