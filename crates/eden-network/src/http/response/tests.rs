//! The response grammar, byte for byte. No socket: every case is a byte
//! string pushed into a [`ResponseReader`], whole and split every way.

use super::{MAX_CHUNK_LINE_BYTES, MAX_HEAD_BYTES, ResponseReader};
use crate::http::NetworkError;

const CAP: usize = 64 * 1024;

/// `(status, body, reusable)`, or the refusal.
type Outcome = Result<(u16, Vec<u8>, bool), NetworkError>;

/// Pushes `bytes` in pieces of the given sizes (the last piece takes the
/// rest), then ends the stream.
fn run_split(bytes: &[u8], cap: usize, sizes: &[usize]) -> Outcome {
    let mut reader = ResponseReader::new(cap);
    let mut rest = bytes;
    let mut sizes = sizes.iter().copied();
    while !rest.is_empty() {
        let n = sizes.next().unwrap_or(rest.len()).clamp(1, rest.len());
        let (piece, tail) = rest.split_at(n);
        rest = tail;
        if let Some(done) = reader.push(piece)? {
            return Ok((done.response.status, done.response.body, done.reusable));
        }
    }
    let done = reader.finish()?;
    Ok((done.response.status, done.response.body, done.reusable))
}

fn run(bytes: &[u8]) -> Outcome {
    run_split(bytes, CAP, &[])
}

fn ok(bytes: &[u8]) -> (u16, Vec<u8>, bool) {
    run(bytes).expect("a well-formed response")
}

// --- well-formed -------------------------------------------------------------

#[test]
fn a_content_length_body_completes_without_waiting_for_the_close() {
    let mut reader = ResponseReader::new(CAP);
    let done = reader
        .push(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello")
        .expect("well-formed")
        .expect("complete at the fifth body byte");
    assert_eq!(done.response.status, 200);
    assert_eq!(done.response.body, b"hello");
    assert!(done.reusable);
}

#[test]
fn a_chunked_body_with_extensions_and_trailers_is_assembled_and_reusable() {
    let (status, body, reusable) = ok(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
          3;name=value\r\n<Re\r\n5 ;x\r\nply/>\r\n0\r\nX-Trailer: t\r\n\r\n");
    assert_eq!(status, 200);
    assert_eq!(body, b"<Reply/>");
    assert!(
        reusable,
        "the trailers were consumed, so the stream is in step"
    );
}

#[test]
fn a_body_with_no_length_runs_to_the_close_and_is_not_reused() {
    let (status, body, reusable) = ok(b"HTTP/1.1 200 OK\r\n\r\nto the end");
    assert_eq!(
        (status, body.as_slice(), reusable),
        (200, &b"to the end"[..], false)
    );
}

#[test]
fn no_content_and_not_modified_have_no_body_whatever_the_fields_say() {
    for status in [204, 304] {
        let head = format!("HTTP/1.1 {status} X\r\nContent-Length: 10\r\n\r\n");
        assert_eq!(ok(head.as_bytes()), (status, Vec::new(), true));
    }
}

#[test]
fn http_1_0_is_reused_only_when_it_asks_for_keep_alive() {
    let plain = b"HTTP/1.0 200 OK\r\nContent-Length: 1\r\n\r\nx";
    assert!(!ok(plain).2);
    let kept = b"HTTP/1.0 200 OK\r\nConnection: Keep-Alive\r\nContent-Length: 1\r\n\r\nx";
    assert!(ok(kept).2);
    let closed = b"HTTP/1.1 200 OK\r\nConnection: x, close\r\nContent-Length: 1\r\n\r\nx";
    assert!(!ok(closed).2);
}

#[test]
fn an_interim_response_is_skipped_and_the_final_one_returned() {
    let bytes = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: x\r\n\r\n\
                  HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx";
    assert_eq!(ok(bytes), (200, b"x".to_vec(), true));
}

#[test]
fn a_byte_past_the_message_forbids_reuse() {
    let (_, body, reusable) = ok(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nxHTTP/1.1");
    assert_eq!(body, b"x");
    assert!(!reusable, "the next response would start mid-stream");
}

// --- the choices this reader makes (module docs' table) ----------------------

/// Eden choice: a byte Eden never interprets is not Eden's to
/// refuse: one `0xFF` in the head is not `Io`.
#[test]
fn non_utf8_in_the_reason_phrase_and_an_ignored_field_is_accepted() {
    let bytes =
        b"HTTP/1.1 200 \xC9t\xE9\r\nX-Server: caf\xE9 \xFF\x80\r\nContent-Length: 2\r\n\r\nok";
    assert_eq!(ok(bytes), (200, b"ok".to_vec(), true));
}

/// ... and a field Eden acts on has an ASCII grammar, which such a byte fails.
#[test]
fn non_ascii_in_a_field_eden_acts_on_is_refused() {
    assert_eq!(
        run(b"HTTP/1.1 200 OK\r\nContent-Length: 2\xC2\xB2\r\n\r\nok"),
        Err(NetworkError::Io)
    );
}

/// RFC 9112 §5.2: a user agent MUST replace each `obs-fold` with SP before
/// interpreting the field.
#[test]
fn obs_fold_joins_the_previous_field_with_one_space() {
    let folded_te = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip,\r\n\tchunked\r\n\r\n\
                      1\r\nx\r\n0\r\n\r\n";
    assert_eq!(ok(folded_te), (200, b"x".to_vec(), true));
    let folded_close =
        b"HTTP/1.1 200 OK\r\nConnection: keep-alive,\r\n close\r\nContent-Length: 1\r\n\r\nx";
    assert!(!ok(folded_close).2, "the folded `close` counts");
}

/// RFC 9112 §2.2: whitespace before the first field is not a fold.
#[test]
fn obs_fold_before_the_first_field_is_refused() {
    assert_eq!(
        run(b"HTTP/1.1 200 OK\r\n Content-Length: 1\r\n\r\nx"),
        Err(NetworkError::Io)
    );
}

/// RFC 9112 §7.1. An earlier reader dropped the two bytes after chunk data
/// unread, so `abcXY` framed as `abc` + a chunk.
#[test]
fn chunk_data_must_be_followed_by_exactly_crlf() {
    for tail in [
        &b"XY0\r\n\r\n"[..],
        b"\n0\r\n\r\n",
        b"\r0\r\n\r\n",
        b" \r\n0\r\n\r\n",
    ] {
        let mut bytes = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc".to_vec();
        bytes.extend_from_slice(tail);
        assert_eq!(run(&bytes), Err(NetworkError::Io), "tail {tail:?}");
    }
}

#[test]
fn transfer_encoding_beats_content_length_and_forbids_reuse() {
    let bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 99\r\nTransfer-Encoding: chunked\r\n\r\n\
                  1\r\nx\r\n0\r\n\r\n";
    assert_eq!(ok(bytes), (200, b"x".to_vec(), false));
}

#[test]
fn a_final_coding_other_than_chunked_reads_to_the_close() {
    let bytes =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked, gzip\r\nContent-Length: 1\r\n\r\nabc";
    assert_eq!(ok(bytes), (200, b"abc".to_vec(), false));
}

// --- malformed input: every row refused, none a short `Ok` ----------------------

#[test]
fn malformed_responses_are_io_and_never_a_short_ok() {
    let cases: &[(&str, &[u8])] = &[
        ("empty stream", b""),
        ("no head end", b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n"),
        ("blank line first", b"\r\nHTTP/1.1 200 OK\r\n\r\n"),
        ("HTTP/2", b"HTTP/2 200 OK\r\n\r\n"),
        ("version suffix", b"HTTP/1.1x 200 OK\r\n\r\n"),
        ("lower-case version", b"http/1.1 200 OK\r\n\r\n"),
        ("two-digit status", b"HTTP/1.1 20 OK\r\n\r\n"),
        ("four-digit status", b"HTTP/1.1 2000 OK\r\n\r\n"),
        ("signed status", b"HTTP/1.1 +20 OK\r\n\r\n"),
        ("status below 100", b"HTTP/1.1 099 OK\r\n\r\n"),
        ("no status", b"HTTP/1.1\r\n\r\n"),
        ("switching protocols", b"HTTP/1.1 101 Upgrade\r\n\r\n"),
        (
            "bare LF line end",
            b"HTTP/1.1 200 OK\nContent-Length: 0\r\n\r\n",
        ),
        (
            "bare CR in a value",
            b"HTTP/1.1 200 OK\r\nX: a\rb\r\nContent-Length: 0\r\n\r\n",
        ),
        (
            "bare LF in a value",
            b"HTTP/1.1 200 OK\r\nX: a\nContent-Length: 9\r\nContent-Length: 0\r\n\r\n",
        ),
        (
            "space before colon",
            b"HTTP/1.1 200 OK\r\nContent-Length : 1\r\n\r\nx",
        ),
        ("empty name", b"HTTP/1.1 200 OK\r\n: 1\r\n\r\n"),
        ("no colon", b"HTTP/1.1 200 OK\r\nContent-Length 1\r\n\r\nx"),
        (
            "signed length",
            b"HTTP/1.1 200 OK\r\nContent-Length: +1\r\n\r\nx",
        ),
        (
            "negative length",
            b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\nx",
        ),
        (
            "hex length",
            b"HTTP/1.1 200 OK\r\nContent-Length: 0x1\r\n\r\nx",
        ),
        (
            "empty length",
            b"HTTP/1.1 200 OK\r\nContent-Length:\r\n\r\nx",
        ),
        (
            "length list",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1, 1\r\n\r\nx",
        ),
        (
            "inner space",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1 1\r\n\r\nx",
        ),
        (
            "conflicting lengths",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nxy",
        ),
        (
            "length overflow",
            b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999999\r\n\r\n",
        ),
        (
            "truncated length body",
            b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort",
        ),
    ];
    for (name, bytes) in cases {
        assert_eq!(run(bytes), Err(NetworkError::Io), "{name}");
    }
}

#[test]
fn malformed_chunked_bodies_are_io_and_never_a_short_ok() {
    let cases: &[(&str, &[u8])] = &[
        (
            "chunk size signed",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n+1\r\nx\r\n0\r\n\r\n",
        ),
        (
            "chunk size leading space",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n 1\r\nx\r\n0\r\n\r\n",
        ),
        (
            "chunk size not hex",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\ng\r\nx\r\n0\r\n\r\n",
        ),
        (
            "chunk size empty",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\r\nx\r\n0\r\n\r\n",
        ),
        (
            "chunk size overflow",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1ffffffffffffffff\r\n",
        ),
        (
            "truncated chunk",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab",
        ),
        (
            "no last chunk",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nx\r\n",
        ),
        (
            "unterminated trailers",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nX: y\r\n",
        ),
        (
            "bare LF in a trailer",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nX: y\nZ\r\n\r\n",
        ),
    ];
    for (name, bytes) in cases {
        assert_eq!(run(bytes), Err(NetworkError::Io), "{name}");
    }
}

#[test]
fn a_body_over_the_cap_is_refused_as_soon_as_it_is_known() {
    let cap = 4;
    let cases: &[(&str, &[u8])] = &[
        ("declared", b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n"),
        (
            "one chunk",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n",
        ),
        (
            "chunks summed",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\n",
        ),
        ("to the close", b"HTTP/1.1 200 OK\r\n\r\nabcde"),
    ];
    for (name, bytes) in cases {
        assert_eq!(
            run_split(bytes, cap, &[]),
            Err(NetworkError::BodyTooLarge { limit: cap }),
            "{name}"
        );
    }
    assert_eq!(
        run_split(
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd",
            cap,
            &[]
        ),
        Ok((200, b"abcd".to_vec(), true)),
        "exactly the cap"
    );
}

#[test]
fn the_size_limits_hold_at_their_boundaries() {
    // A head of exactly MAX_HEAD_BYTES, then one byte more.
    let fill = |extra: usize| {
        let prefix = b"HTTP/1.1 204 X\r\nX: ";
        let suffix = b"\r\n\r\n";
        let n = MAX_HEAD_BYTES - prefix.len() - suffix.len() + extra;
        [&prefix[..], &vec![b'a'; n], &suffix[..]].concat()
    };
    assert!(run(&fill(0)).is_ok());
    assert_eq!(run(&fill(1)), Err(NetworkError::Io));

    // A chunk-size line of exactly MAX_CHUNK_LINE_BYTES, then one more.
    let chunk_line = |len: usize| {
        let mut bytes = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1;".to_vec();
        bytes.extend(std::iter::repeat_n(b'e', len - 2));
        bytes.extend_from_slice(b"\r\nx\r\n0\r\n\r\n");
        bytes
    };
    assert!(run(&chunk_line(MAX_CHUNK_LINE_BYTES)).is_ok());
    assert_eq!(
        run(&chunk_line(MAX_CHUNK_LINE_BYTES + 1)),
        Err(NetworkError::Io)
    );
    // Including a split between the CR and the LF of that longest line.
    let longest = chunk_line(MAX_CHUNK_LINE_BYTES);
    for at in 1..longest.len() {
        check(&longest, CAP, &[at]);
    }

    // Trailers share the head's budget.
    let mut trailers = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n".to_vec();
    while trailers.len() <= MAX_HEAD_BYTES + 64 {
        trailers.extend_from_slice(b"X: 0123456789\r\n");
    }
    trailers.extend_from_slice(b"\r\n");
    assert_eq!(run(&trailers), Err(NetworkError::Io));
}

#[test]
fn a_push_after_completion_is_refused() {
    let mut reader = ResponseReader::new(CAP);
    assert!(
        reader
            .push(b"HTTP/1.1 204 X\r\n\r\n")
            .expect("well-formed")
            .is_some()
    );
    assert_eq!(reader.push(b"x").map(|_| ()), Err(NetworkError::Io));
    assert_eq!(reader.finish().map(|_| ()), Err(NetworkError::Io));
}

#[test]
fn debug_prints_no_byte_the_server_sent() {
    let mut reader = ResponseReader::new(CAP);
    let _ = reader.push(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nSECRETTOKE");
    assert!(!format!("{reader:?}").contains("SECRET"));
    let mut reader = ResponseReader::new(CAP);
    let done = reader
        .push(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nSECRET")
        .expect("well-formed")
        .expect("complete");
    assert!(!format!("{done:?}").contains("SECRET"));
}

/// A head that never ends is refused the moment it passes the cap, while
/// the reader is still WAITING — not at a terminator that may never come,
/// and not at end of stream (which refuses anything, so it proves nothing).
#[test]
fn an_unterminated_head_is_refused_as_soon_as_it_passes_the_cap() {
    let mut head = b"HTTP/1.1 200 OK\r\nX: ".to_vec();
    head.resize(MAX_HEAD_BYTES, b'a');
    for step in [1, 7, 4096, MAX_HEAD_BYTES] {
        let mut reader = ResponseReader::new(CAP);
        for piece in head.chunks(step) {
            assert!(
                matches!(reader.push(piece), Ok(None)),
                "at the cap is still waiting (step {step})"
            );
        }
        assert_eq!(
            reader.push(b"a").map(|_| ()),
            Err(NetworkError::Io),
            "one byte over, no terminator (step {step})"
        );
    }
}

/// `101` is refused even when a well-formed final response follows it; a
/// test ending the stream after the `101` cannot tell refusing it from
/// skipping it.
#[test]
fn switching_protocols_is_refused_even_with_a_final_response_behind_it() {
    let bytes =
        b"HTTP/1.1 101 Switching Protocols\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx";
    assert_eq!(run(bytes), Err(NetworkError::Io));
    // The contrast: any other 1xx in the same place is skipped.
    let bytes = b"HTTP/1.1 102 Processing\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx";
    assert_eq!(run(bytes), Ok((200, b"x".to_vec(), true)));
}

// --- split invariance, and the stable stand-in for the fuzz target ------------

/// Every case above, well-formed or not: the corpus the sweep mutates.
fn seeds() -> Vec<Vec<u8>> {
    let mut seeds: Vec<Vec<u8>> = [
        &b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"[..],
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3;n=v\r\n<Re\r\n5\r\nply/>\r\n0\r\nT: t\r\n\r\n",
        b"HTTP/1.1 200 OK\r\n\r\nto the end",
        b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx",
        b"HTTP/1.0 200 OK\r\nConnection: keep-alive\r\nContent-Length: 1\r\n\r\nx",
        b"HTTP/1.1 200 \xC9t\xE9\r\nX: caf\xE9\r\nContent-Length: 2\r\n\r\nok",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip,\r\n\tchunked\r\n\r\n1\r\nx\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabcXY0\r\n\r\n",
        b"HTTP/1.1 204 X\r\nContent-Length: 10\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nxHTTP/1.1 200 OK\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 99\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nx\r\n0\r\n\r\n",
    ]
    .iter()
    .map(|s| s.to_vec())
    .collect();
    seeds.push(b"HTTP/1.1 200 OK\r\n\r\n".repeat(3));
    seeds
}

/// The property the fuzz target asserts, over one input: however the bytes
/// are split, the status, body or refusal is the one the whole push gives;
/// a split can make a connection reusable only by leaving the extra bytes
/// unread. And no outcome is out of range.
fn check(bytes: &[u8], cap: usize, sizes: &[usize]) {
    let whole = run_split(bytes, cap, &[]);
    let split = run_split(bytes, cap, sizes);
    match (&whole, &split) {
        (Ok((ws, wb, wr)), Ok((ss, sb, sr))) => {
            assert_eq!((ws, wb), (ss, sb), "input {bytes:?} split {sizes:?}");
            assert!(!wr || *sr, "input {bytes:?} split {sizes:?}");
        }
        _ => assert_eq!(whole, split, "input {bytes:?} split {sizes:?}"),
    }
    match whole {
        Ok((status, body, _)) => {
            assert!((200..=999).contains(&status), "a 1xx is never returned");
            assert!(body.len() <= cap);
        }
        Err(NetworkError::Io) => {}
        Err(NetworkError::BodyTooLarge { limit }) => assert_eq!(limit, cap),
        Err(other) => panic!("the reader produced {other:?}"),
    }
}

#[test]
fn every_split_of_every_seed_gives_the_one_outcome() {
    for seed in seeds() {
        for step in 1..=seed.len() {
            check(&seed, CAP, &vec![step; seed.len()]);
            check(&seed, 3, &vec![step; seed.len()]);
        }
        // Every two-piece split: the boundary lands inside every token.
        for at in 1..seed.len() {
            check(&seed, CAP, &[at]);
        }
    }
}

/// Stable Rust has no libFuzzer, so the fuzz target's property also runs
/// here over deterministic mutations of the seeds: flips, inserts, deletes,
/// CR/LF/SP/`;`/`:` splices and irregular splits. xorshift64, fixed seed.
#[test]
fn a_deterministic_mutation_sweep_finds_no_panic_and_no_split_dependence() {
    let seeds = seeds();
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let interesting = b"\r\n \t;:,0123456789abcdefABCDEF\x00\xFF";
    for _ in 0..20_000 {
        let pick = usize::try_from(next() % seeds.len() as u64).expect("small");
        let mut bytes = seeds[pick].clone();
        for _ in 0..=(next() % 4) {
            let len = bytes.len().max(1);
            let at = usize::try_from(next() % len as u64).expect("small");
            let byte =
                interesting[usize::try_from(next() % interesting.len() as u64).expect("small")];
            match next() % 4 {
                0 if at < bytes.len() => bytes[at] ^= 1 << (next() % 8),
                1 => bytes.insert(at.min(bytes.len()), byte),
                2 if at < bytes.len() => {
                    bytes.remove(at);
                }
                _ if at < bytes.len() => bytes[at] = byte,
                _ => bytes.push(byte),
            }
        }
        let sizes: Vec<usize> = (0..8)
            .map(|_| usize::try_from(next() % 7).expect("small") + 1)
            .collect();
        let cap = if next() % 2 == 0 { CAP } else { 4 };
        check(&bytes, cap, &sizes);
    }
}
