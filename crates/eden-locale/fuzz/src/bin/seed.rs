//! Regenerates the seed corpus for the `text_table` fuzz target.
//!
//! ```text
//! cargo run --manifest-path crates/eden-locale/fuzz/Cargo.toml \
//!     --bin seed -- crates/eden-locale/fuzz
//! ```
//!
//! `corpus/` is gitignored, so a clone starts with nothing to mutate from -- and
//! these five seeds are not conveniences. The format has no magic and no header:
//! a text file is a bare concatenation of exactly 1024 `StringHeader` records.
//! Two of the seeds encode the hostile inputs the parser exists to refuse, and
//! losing them loses the regression guard, not just some speed.
//!
//! Each payload produces the outcome its name claims, against the
//! parser itself rather than assembled to look right. They are written here as
//! literal bytes with the field breakdown beside them, because a seed whose
//! meaning is only in a filename is a seed nobody can check.
//!
//! Run this before fuzzing.
//!
//! Record layout:
//!
//! ```text
//! +0x00  u16  size        total record length in bytes, INCLUDING this header
//! +0x02  u16  baseChar    added to each decoded symbol
//! +0x04  u8   bitsPerChar 0x10 = raw UTF-16, otherwise bit-packed
//! +0x05  u8   flags       zero in all 101,376 language-0 records; unread
//! +0x06  ..   payload
//! ```
//!
//! THE TWO HOSTILE SEEDS:
//!
//! - `bits-per-char-zero`: `bitsPerChar == 0` would be a DIVIDE BY ZERO in
//!   decoding. Eden refuses it, the same posture as `eden-text`'s
//!   `MAX_NESTING_DEPTH`.
//! - `size-zero`: `size == 0` never advances the walk, so it would produce 1024
//!   OVERLAPPING records off one position. `size-below-header` is the same
//!   defect one byte up: any `size < 6` cannot contain its own header.
//!
//! The other three are the minimum inputs that PARSE, one per decode path, so the
//! fuzzer starts inside the parser body instead of spending its budget
//! rediscovering a valid record shape:
//!
//! - `minimal-raw-utf16`: `bitsPerChar == 0x10`, the path every pregame id uses.
//! - `minimal-bit-packed`: `bitsPerChar == 7`, the path 65% of retail records
//!   use -- and which NO retail record can seed, because bit-packed and
//!   RC4-encrypted coincide exactly in the game's data. This seed is therefore
//!   the only bit-packed plaintext the fuzzer will ever see, which is why it is
//!   constructed rather than extracted.
//! - `size-below-header`: also parses as a rejection, see above.

use std::path::PathBuf;

/// Name and payload of each seed.
///
/// Kept as VERBATIM BYTES rather than assembled from field values. The point of
/// a seed is that it produces a named outcome; rebuilding it from
/// a struct definition here would mean a later edit to that definition silently
/// changes what is being seeded, and the filename would go on claiming the old
/// outcome.
const SEEDS: [(&str, &str); 5] = [
    ("bits-per-char-zero", "01080041000000ffff0000"),
    ("minimal-bit-packed", "0110004100070026e094b8a120120a01050000"),
    ("minimal-raw-utf16", "0108000000100041000000"),
    ("size-below-header", "010500410007000000"),
    ("size-zero", "010000410007000000"),
];

/// `text`'s bytes, two hex digits each.
fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            let digits = std::str::from_utf8(pair).expect("ASCII hex");
            u8::from_str_radix(digits, 16).expect("a hex byte")
        })
        .collect()
}

fn main() -> std::io::Result<()> {
    let root = std::env::args().nth(1).map_or_else(|| PathBuf::from("."), PathBuf::from);
    let out = root.join("corpus").join("text_table");
    std::fs::create_dir_all(&out)?;
    for (name, payload) in SEEDS {
        std::fs::write(out.join(name), hex(payload))?;
    }
    println!("wrote {} seeds to {}", SEEDS.len(), out.display());
    Ok(())
}
