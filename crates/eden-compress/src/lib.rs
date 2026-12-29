//! The game's Huffman-plus-LZ codec — the one the legacy data format imposes.
//!
//! The same representation reaches Eden by two routes: records inside a retail
//! archive, and payloads on the wire from the file service. They are the same
//! bytes, so one decoder serves `eden-container`'s legacy reader and
//! `eden-network`. Those two crates may not name each other in either direction
//! — both edges are hard crate boundaries — which is why this is its own
//! crate rather than a module of either.
//!
//! This crate holds codecs the legacy format **imposes**. LZ4 — the codec Eden
//! **chose** for its own container — stays in `eden-container`. That question,
//! imposed or chosen, is the admission test for anything proposed for this crate.
//!
//! Decode-only: Eden writes back what it received, so nothing here compresses.
//!
//! # Sources
//!
//! Source: the Huffman-plus-LZ decoder is transcribed from Headquarter's `docs/compress.c` and
//! `tools/inflate.py` (MIT). The constant tables in `tables.rs` are built from RFC 1951 and
//! from OpenTyria's code-length histogram and record order (Unlicense; see that module).
//! Headquarter is MIT, so nothing here is restricted.
//!
//! Where Headquarter disagrees with the client, the client is followed.
//!
//! A long code's range records `last_index = count - 1` (Source: `compress.c`
//! and `inflate.py`).
//!
//! # The format, in one paragraph
//!
//! `compressed_len == output_len` means the payload was stored, not
//! compressed, and is copied. Otherwise a bit reader is primed over the input
//! and the top nibble of the first `u32` selects the format: `0` is the
//! Huffman-plus-LZ branch below, `1` is a delta against an existing local
//! copy, and anything else is corrupt. Nibble `0` then reads a 4-bit
//! stream-wide match-length bias, and thereafter repeats: a literal/length
//! tree, a distance tree, a 4-bit block size in units of 4096 decode steps,
//! and that many steps of LZ77 — each producing either one literal byte or a
//! back-reference copy — until the output is full.
//!
//! Nibble `1` is that same machinery plus **a third region of the
//! literal/length alphabet, a third tree, and a signed cursor into an older
//! copy of the same file** — and **two** 4-bit biases rather than one. It is
//! reached only when the caller supplies `old_source`; a delta with no base is
//! refused by name. `delta.rs`'s module documentation owns the detail.
//!
//! # The three parser questions
//!
//! **What is the minimum valid input?** The empty slice, decoded into an
//! empty destination — that is the stored case and it succeeds. For the
//! compressed path there is no minimum: the bit reader loads zero for
//! every word it cannot read, and a trailing partial word is dropped,
//! so a one-byte input primes a reader full of zeros rather than reading past
//! the end. It will produce wrong bytes, and terminate.
//!
//! **What is the maximum allocation it can be induced to make?** None. This
//! crate never allocates — not for the output, which the caller supplies as
//! `dst`, not for the delta base, which the caller supplies as `old_source`,
//! and not for the tree scratch, which is fixed-size stack state
//! ([`MAX_SYMBOL_COUNT`] symbols, about 13 KiB for nibble 0's two live trees
//! and 19 KiB for nibble 1's three, each tree carrying a 4 KiB decode table).
//! A declared alphabet over [`MAX_SYMBOL_COUNT`], from a 16-bit field a remote
//! peer chooses, is rejected. The output bound belongs to the caller and the
//! two callers derive it differently: `eden-container` from the MFT entry,
//! capped at `MAX_ASSET_BYTES`; `eden-network` from
//! `FileInfoResponse.outputBytes`, capped at `0x3f00000`. Those are two numbers
//! with two justifications, and they stay two.
//!
//! **What happens on truncation, unknown version, invalid offset?**
//!
//! - *Truncation.* Not an error, by design: the bit reader zero-fills past
//!   the end, and the decode terminates on the output
//!   cursor. The result is wrong bytes, which `eden-network`'s transfer CRC
//!   catches. What is guaranteed is termination and memory
//!   safety, and both are property-tested over every prefix of every input.
//! - *Unknown version.* The format nibble is a closed enum
//!   `0` and `1` are
//!   the two formats; anything above `1` is
//!   [`CompressError::UnknownFormat`]. Nibble `1` without an `old_source` is
//!   [`CompressError::DeltaBaseMissing`] — a distinct, diagnosable refusal
//!   rather than a decode against an implicit empty buffer.
//! - *Invalid offset.* An LZ back-reference pointing before the start of the
//!   output, or a copy running past its end, is
//!   [`CompressError::BackReferenceOutOfRange`]; the delta branch's
//!   equivalents are [`CompressError::DeltaSourceOutOfRange`], **bounded at
//!   both ends**, and [`CompressError::DeltaOutputOverrun`]. A symbol outside
//!   the literal/length, distance, delta-length or delta-offset alphabet is
//!   [`CompressError::SymbolOutOfAlphabet`].
//!
//! # Refusals
//!
//! A malformed tree is [`CompressError::MalformedTree`] rather than
//! plausible-looking garbage. **No compressed extent in the retail archive
//! reaches that case**, so refusing costs no compatibility.
//!
//! A compressed length above the output length is
//! [`CompressError::CompressedLongerThanOutput`].
//!
//! # Speed
//!
//! A 64-bit bit reservoir (`bits.rs`), a ten-bit decode table (`huffman.rs`),
//! and a sixteen-byte LZ copy step plus doubling copies for closer overlaps
//! (`cmp.rs`): together about **275 MiB/s** single thread. The code is safe,
//! allocation-free, and every lookup is checked.
//!
//! # Tests
//!
//! - `wire.rs` decodes real file-service payloads, the delta branch included;
//!   the expectations are committed, the payloads are not. **There is
//!   deliberately no encoder and no round trip in this crate:** a decoder
//!   checked against its own encoder would pass through any number of wrong
//!   conventions.
//! - The committed fixtures are synthetic (`.gitignore` forbids committing
//!   payloads lifted from the archive) and their expected output came from a
//!   Python reimplementation of Headquarter's `compress.c`.
//! - The retail archive holds **no nibble-1 record**, so the delta branch is a
//!   behaviour-compatibility requirement.

mod bits;
mod cmp;
mod delta;
mod error;
mod huffman;
mod tables;

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod hostile;

#[cfg(test)]
mod wire;

pub use cmp::{decompress_into, decompress_prefix_into};
pub use error::{Alphabet, CompressError};
pub use huffman::MAX_SYMBOL_COUNT;
