#![no_main]

use eden_container::format::codec::{Codec, decode_into, encode};
use eden_container::format::index::IndexSnapshot;
use eden_container::format::log::replay;
use eden_container::format::record::RecordHeader;
use eden_container::format::segment::{SegmentHeader, SegmentTrailer};
use eden_container::format::superblock::Superblock;
use eden_container::legacy::LegacyArchive;

use libfuzzer_sys::fuzz_target;

// Every parser in `eden-container` that reads bytes it did not write.
//
// The first input byte selects the entry point and the rest is the payload, so
// one libFuzzer binary drives all of them. That is a deliberate compromise:
// container parsers require a fuzz target, and one target per
// parser would each need a `[[bin]]` stanza in `fuzz/Cargo.toml`. The
// stanzas are left out instead, and
// splitting this file later is mechanical. The cost meanwhile is corpus
// dilution, not missed coverage: the dispatch byte is stable, so libFuzzer
// learns it in the first few thousand executions.
//
// **Seed the corpus rather than expecting synthesis.** A
// fuzzer will not invent a valid tree descriptor on its own, and the same is
// true here for a 512-byte superblock slot whose XXH3-64 must match: the
// checksum gate means random input never reaches the field parsing behind it.
// Seeds worth writing: a `SUPERBLOCK` file, an `.idx`, a `.log` and the first
// few kilobytes of a `.seg` from a container built by the round-trip tests,
// each prefixed with its dispatch byte.
//
// What is being looked for is a panic, an unbounded allocation, or a hang.
// None of these calls may do any of the three for any input:
//
// - `Superblock::choose` and `SegmentHeader::parse` are fixed-size reads
//   behind a checksum; a fault must be a typed rejection.
// - `IndexSnapshot::parse` sizes a `Vec` from an `entry_count` read out of the
//   input, and is the highest-value chokepoint in the modern format --
//   `Cursor::bounded_count` is what stands between a four-billion-entry claim
//   and a 128 GB reservation.
// - `replay` walks a self-framed record stream where a `body_len` decides how
//   far the cursor jumps. A partial or hostile tail must terminate replay, not
//   loop.
// - `decode_into` runs `lz4_flex` over attacker-shaped bytes into a
//   fixed-size destination. This is the one call whose safety rests on a
//   third-party decoder honouring its bounds, which is exactly why
//   `lz4_flex/unchecked-decode` must never be enabled anywhere in the
//   workspace: it removes those checks.
// - `LegacyArchive::open` is the retail archive reader, whose `entryCount` is
//   an attacker-controlled `u32` that directly sizes a `Vec<Option<MftEntry>>`.
// - `encode` is the ODD ONE OUT and is here for a different reason. It is not
//   a parser and its input is not attacker-shaped; it is driven because Eden
//   owns its encoder (`format::lz4hc`, vendored -- see its provenance note),
//   so the write side does not inherit upstream's testing. What is
//   being hunted is a panic in an index or an offset inside ~550 lines of
//   transcribed optimal-parse arithmetic, on some input length or match
//   pattern. The round-trip assertion below is a second net under `encode`'s
//   own encode-then-verify: verify only decides whether to STORE the block, so
//   on its own a defect shows up as silently worse compression and nothing
//   else.
fuzz_target!(|data: &[u8]| {
    let Some((selector, body)) = data.split_first() else {
        return;
    };

    match selector % 9 {
        0 => {
            let _ = LegacyArchive::open(std::io::Cursor::new(body));
        }
        1 => {
            let _ = Superblock::choose(body);
        }
        2 => {
            let _ = IndexSnapshot::parse(body);
        }
        3 => {
            // The generation is part of the attack surface too: recovery
            // compares it against a `gen_after` read from the log, and a
            // hostile log with a huge generation must not change the shape of
            // what replay does, only which commits it accepts.
            let generation = u64::from(u32::from_le_bytes([
                *body.first().unwrap_or(&0),
                *body.get(1).unwrap_or(&0),
                *body.get(2).unwrap_or(&0),
                *body.get(3).unwrap_or(&0),
            ]));
            let _ = replay(body, generation);
        }
        4 => {
            let _ = RecordHeader::from_bytes(body);
        }
        5 => {
            let _ = SegmentHeader::parse(body);
            let _ = SegmentTrailer::parse(body);
        }
        6 => {
            // A fixed destination, deliberately small: the interesting
            // question is whether a stream claiming to decode to more than the
            // destination holds is refused, not whether a large buffer can be
            // filled.
            let mut out = [0u8; 4096];
            let _ = decode_into(Codec::Lz4Block, body, &mut out);
            let _ = decode_into(Codec::None, body, &mut out);
        }
        7 => {
            // Arbitrary bytes as a PAYLOAD TO WRITE, not as a stream to read.
            // `encode` has no error path -- a payload that does not compress
            // or does not verify is stored verbatim -- so the property is a
            // total one: whatever it returns must decode back to the input
            // under the pinned upstream decoder, for every input.
            let (codec, stored) = encode(body);
            let mut out = vec![0u8; body.len()];
            assert!(
                decode_into(codec, &stored, &mut out).is_ok(),
                "encode produced bytes its own decoder rejects"
            );
            assert!(out == body, "encode round trip lost or altered bytes");
            if codec == Codec::None {
                assert!(stored == body, "Codec::None must store the input verbatim");
            } else {
                assert!(
                    stored.len() < body.len(),
                    "Lz4Block must never be chosen when it does not shrink the payload"
                );
            }
        }
        _ => {
            // A destination sized from the input, capped well under
            // `MAX_STORED_BYTES`. This is the shape a corrupt index produces:
            // a plain length that disagrees with what the stored bytes decode
            // to, in both directions.
            let want = usize::from(u16::from_le_bytes([
                *body.first().unwrap_or(&0),
                *body.get(1).unwrap_or(&0),
            ]));
            let mut out = vec![0u8; want];
            let _ = decode_into(Codec::Lz4Block, body, &mut out);
        }
    }
});
