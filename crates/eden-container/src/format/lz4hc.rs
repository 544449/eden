//! LZ4 hash-chain high-compression encoder — the container's write side.
//!
//! # Source
//!
//! Transcribed from `lz4_flex`'s `src/block/ultra/lz4hc.rs` at commit `e5e10d9`
//! of `github.com/richarddd/lz4_flex`, branch `feature/ultra-mode` — the
//! **unmerged** upstream PR `PSeitz/lz4_flex#226`.
//!
//! **Taken:** the hash-chain match finder, the chain-swap step and the
//! price-based parse (the whole `HcCompressor`), verbatim below the helper
//! block; plus the token-writing helpers (`push_byte`, `push_u16`,
//! `write_integer`, `token_from_literal_and_match_length`), `get_batch`,
//! `varlen_extra_bytes`, `get_maximum_output_size`, the `SliceSink` surface
//! they write through, and the five constants they read.
//!
//! **NOT taken:** the suffix-array path (`sais.rs`, `matchfinder.rs`,
//! `optimize.rs`). Eden uses `Hc`, not `Ultra`: `Ultra` compresses slightly
//! worse on Eden's data, is several times slower and needs far more memory. Do
//! not "upgrade" this to the suffix-array parser.
//!
//! **Changes made in transcription**, and they are the only ones:
//! `alloc::` paths dropped (Eden is `std`); the four `crate::`/`super::`
//! imports replaced by the local definitions in this file; `&mut impl Sink`
//! narrowed to the concrete `&mut SliceSink<'_>` (Eden needs one sink and no
//! trait); `pub(crate)` narrowed to `pub(super)`; and three infallible
//! `try_into().unwrap()`s removed — `read64` fills a `[u8; 8]` the way
//! `get_batch` already fills a `[u8; 4]`, and `HcCompressor`'s two tables are
//! `Box<[u32]>` / `Box<[u16]>` rather than boxed fixed-size arrays. Indexing
//! and behaviour are identical; Eden forbids `unwrap()` on production
//! paths and this is one. And `get_batch` reads little-endian where upstream
//! reads native — see its own note, and note it is the only departure that
//! touches a value the parser reads. **No line of the encoder's logic was
//! altered.**
//!
//! # The control on that claim, and it is not a unit test
//!
//! The output is byte for byte upstream's. Compare again over many records
//! before touching anything below; a unit test here can only prove the encoder
//! round-trips, never that it still matches upstream.
//!
//! # Lints
//!
//! The `allow` block below is wide and is a deliberate trade. This is a
//! transcription of an optimal parser written in index-and-offset arithmetic;
//! rewriting it into checked accessors to satisfy `indexing_slicing` and
//! `arithmetic_side_effects` would destroy the one property that makes it
//! reviewable — that it is diffable against upstream — and is itself the
//! change most likely to introduce the off-by-one those lints exist to catch.
//! The allows are scoped to this file and nothing else in the crate relaxes
//! them.
//!
//! What stands in for them: the differential above, `codec::encode`'s
//! encode-then-verify on **every** block written, and the `lz4hc_round_trip`
//! fuzz target. Note what the lints would buy here even if satisfied — in
//! safe Rust a bad index or a wrapped offset **panics**; it cannot corrupt a
//! record or read out of bounds. A panic in ingest is a bug, and the fuzz
//! target is the thing that hunts it.
//!
//! # Licence
//!
//! MIT, Copyright (c) 2020 Pascal Seitz. MIT permits distribution and asks
//! only that the copyright and permission notice travel with the code; the
//! notice is reproduced verbatim in `NOTICE`.
//!
//! # The decoder is deliberately NOT vendored
//!
//! [`super::codec::decode_into`] stays on the published `lz4_flex` 1.0 from
//! crates.io, unmodified. The
//! side that reads attacker-shaped bytes out of the archive keeps its upstream,
//! advisory-patched (RUSTSEC-2026-0041) implementation, and
//! only the **write** side is Eden's. That asymmetry is the entire reason this
//! route was chosen over a version bump or a git dependency: it buys ratio
//! without moving the decoder.
//!
//! # Output format
//!
//! Standard LZ4 blocks, byte-identical in format to
//! `lz4_flex::block::compress`. **The codec set stays closed at
//! `{ None, Lz4Block }`** — this is an encoder-side change and adds no
//! variant. If that ever stops being true, the format has changed and this
//! module is where the change starts.

// Vendored transcription -- see "# Lints" above. Do not widen this list to
// other files, and do not add to it without re-running the differential.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::integer_division,
    clippy::too_many_lines,
    clippy::unused_self
)]

/// Maximum back-distance an LZ4 offset can express.
const MAX_DISTANCE: usize = (1 << 16) - 1;
/// Shortest match the format can encode.
const MIN_MATCH_SIZE: i32 = 4;
/// A block's final sequence is literals-only and at least this long.
const LAST_LITERALS: usize = 5;
/// The last match must start at least this far before the end of the block.
const MFLIMIT: usize = 12;
/// Run length at which a token nibble saturates and spills into extra bytes.
const LITERALS_RUN_LEN: usize = 15;

/// Upper bound on the encoded size of `input_len` bytes.
///
/// An optimal parse never does worse than emitting every byte as a literal, so
/// a buffer of this size cannot overflow — which is why [`compress_hc`] can
/// treat [`CompressError`] as unreachable rather than plumbing it outward.
const fn get_maximum_output_size(input_len: usize) -> usize {
    16 + 4 + (input_len as u64 * 110 / 100) as usize
}

/// Extra continuation bytes an encoded length needs beyond the token nibble.
fn varlen_extra_bytes(encoded_len: usize) -> usize {
    if encoded_len >= LITERALS_RUN_LEN {
        (encoded_len - LITERALS_RUN_LEN) / 255 + 1
    } else {
        0
    }
}

/// Reads a 4-byte batch. Bounds-checked: Eden builds the equivalent of
/// upstream's `safe-encode`, never the raw-pointer variant.
///
/// **Little-endian where upstream is native-endian**, which is a deliberate
/// departure and the only one that touches a value the encoder reads. The
/// batch is used for two things and neither cares which end it came from: a
/// multiply-shift hash, and an equality test against another batch read the
/// same way. On a little-endian target the two forms are the same
/// instruction, so this changes nothing Eden currently builds — the
/// differential is byte-identical with it in place. On a big-endian target it
/// makes the encoder produce the *same block* as everywhere else instead of a
/// differently-hashed one. The sibling readers here were already `_le`.
#[inline]
fn get_batch(input: &[u8], n: usize) -> u32 {
    let mut batch = [0u8; 4];
    batch.copy_from_slice(&input[n..n + 4]);
    u32::from_le_bytes(batch)
}

/// The one thing that can go wrong in the encoder.
///
/// Deliberately not a `FormatError` variant: it is unreachable given a
/// correctly sized buffer, and [`compress_hc`] converts it into "this payload
/// does not compress" rather than into a container error.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum CompressError {
    /// The pre-sized output buffer was not large enough.
    OutputTooSmall,
}

/// A bounds-checked append-only cursor over a pre-sized output buffer.
///
/// This is the whole of upstream's `Sink` that the encoder actually uses. The
/// trait, its raw-pointer half and the decode-side methods are not vendored:
/// Eden has one sink and no need for polymorphism, and the unsafe half is
/// not needed either.
pub(super) struct SliceSink<'a> {
    output: &'a mut [u8],
    pos: usize,
}

impl<'a> SliceSink<'a> {
    fn new(output: &'a mut [u8]) -> Self {
        Self { output, pos: 0 }
    }

    #[inline]
    fn pos(&self) -> usize {
        self.pos
    }

    #[inline]
    fn capacity(&self) -> usize {
        self.output.len()
    }

    #[inline]
    fn push(&mut self, byte: u8) {
        self.output[self.pos] = byte;
        self.pos += 1;
    }

    #[inline]
    fn extend_from_slice(&mut self, data: &[u8]) {
        self.output[self.pos..self.pos + data.len()].copy_from_slice(data);
        self.pos += data.len();
    }
}

#[inline]
fn push_byte(output: &mut SliceSink<'_>, el: u8) {
    output.push(el);
}

#[inline]
fn push_u16(output: &mut SliceSink<'_>, el: u16) {
    output.extend_from_slice(&el.to_le_bytes());
}

/// Writes a length in LZ4's 255-continuation encoding.
#[inline]
fn write_integer(output: &mut SliceSink<'_>, mut n: usize) {
    while n >= 0xFF {
        n -= 0xFF;
        push_byte(output, 0xFF);
    }
    push_byte(output, n as u8);
}

#[inline]
fn token_from_literal_and_match_length(lit_len: usize, duplicate_length: usize) -> u8 {
    let mut token = if lit_len < 0xF {
        (lit_len as u8) << 4
    } else {
        0xF0
    };

    token |= if duplicate_length < 0xF {
        duplicate_length as u8
    } else {
        0xF
    };

    token
}

/// Compresses `input` into a standard LZ4 block with the hash-chain optimal
/// parser.
///
/// Returns `None` when the encoder cannot produce a block — which, given a
/// buffer sized by [`get_maximum_output_size`], it never should. `None` is not
/// an error path callers must handle: [`super::codec::encode`] treats it
/// exactly as it treats an incompressible payload and stores the bytes
/// verbatim, so a defect here costs disk and never correctness.
#[must_use]
pub(super) fn compress_hc(input: &[u8]) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; get_maximum_output_size(input.len())];
    let written = {
        let mut sink = SliceSink::new(&mut buf);
        // `favor_dec_speed = false` is `CompressionMode::Hc`'s own setting
        // upstream (`Favor::Ratio`); `prefix_len = 0` is the no-dictionary
        // case, which is the only one Eden uses.
        HcCompressor::new()
            .compress(input, 0, false, &mut sink)
            .ok()?
    };
    buf.truncate(written);
    Some(buf)
}

const HASH_LOG: u32 = 15;
const HASH_SIZE: usize = 1 << HASH_LOG; // 32768
const CHAIN_SIZE: usize = 1 << 16; // 65536, indexed by (pos as u16)
const BASE: u32 = 1 << 16; // index offset so an empty hash slot (0) reads as "too far"
const DISTANCE_MAX: u32 = MAX_DISTANCE as u32;

const LZ4_OPT_NUM: usize = 1 << 12; // 4096
const TRAILING_LITERALS: usize = 3;
const OPT_SIZE: usize = LZ4_OPT_NUM + TRAILING_LITERALS;

// Max-effort search depth and the match length past which we stop looking for a better one.
const NB_SEARCHES: i32 = 16384;
const SUFFICIENT_LEN: i32 = (LZ4_OPT_NUM - 1) as i32;

#[inline]
fn read16(w: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([w[i], w[i + 1]])
}
#[inline]
fn read32(w: &[u8], i: usize) -> u32 {
    // Only used for hashing and equality checks, so endianness doesn't affect the result -- see
    // `get_batch`, which reads little-endian where upstream reads native.
    get_batch(w, i)
}
#[inline]
fn read64(w: &[u8], i: usize) -> u64 {
    let mut batch = [0u8; 8];
    batch.copy_from_slice(&w[i..i + 8]);
    u64::from_le_bytes(batch)
}
#[inline]
fn hash4(w: &[u8], i: usize) -> usize {
    (read32(w, i).wrapping_mul(2_654_435_761) >> (32 - HASH_LOG)) as usize
}

/// Common-prefix length of `w[a..]` and `w[b..]`, where `a` (the "in" side) may not reach `a_limit`.
#[inline]
fn count(w: &[u8], mut a: usize, mut b: usize, a_limit: usize) -> usize {
    let start = a;
    while a + 8 <= a_limit {
        let d = read64(w, a) ^ read64(w, b);
        if d != 0 {
            return a - start + (d.trailing_zeros() / 8) as usize;
        }
        a += 8;
        b += 8;
    }
    while a < a_limit && w[a] == w[b] {
        a += 1;
        b += 1;
    }
    a - start
}

#[derive(Clone, Copy)]
struct Opt {
    price: i32,
    off: i32,
    mlen: i32,
    litlen: i32,
}

/// Reusable hash-chain compressor state.
pub(super) struct HcCompressor {
    hash: Box<[u32]>,
    chain: Box<[u16]>,
    opt: Vec<Opt>,
}

#[inline]
fn literals_price(litlen: i32) -> i32 {
    litlen + varlen_extra_bytes(litlen as usize) as i32
}

#[inline]
fn sequence_price(litlen: i32, mlen: i32) -> i32 {
    // token + 16-bit offset + literals + the match length's varlen bytes (encoded = mlen - MIN_MATCH_SIZE).
    1 + 2 + literals_price(litlen) + varlen_extra_bytes((mlen - MIN_MATCH_SIZE) as usize) as i32
}

impl HcCompressor {
    pub(super) fn new() -> Self {
        let hash = vec![0u32; HASH_SIZE].into_boxed_slice();
        let chain = vec![0xFFFFu16; CHAIN_SIZE].into_boxed_slice();
        HcCompressor {
            hash,
            chain,
            opt: Vec::new(),
        }
    }

    fn reset(&mut self) {
        self.hash.fill(0);
        self.chain.fill(0xFFFF);
        if self.opt.len() != OPT_SIZE {
            self.opt = vec![
                Opt {
                    price: 0,
                    off: 0,
                    mlen: 0,
                    litlen: 0
                };
                OPT_SIZE
            ];
        }
    }

    /// Insert hash-chain entries for all positions in `[next..target)` (positions are absolute
    /// indices = window offset + BASE). `next_to_update` tracks how far we've inserted.
    #[inline]
    fn insert(&mut self, w: &[u8], next_to_update: &mut u32, target_idx: u32) {
        let mut idx = *next_to_update;
        while idx < target_idx {
            let pos = (idx - BASE) as usize;
            let h = hash4(w, pos);
            let mut delta = idx - self.hash[h];
            if delta > DISTANCE_MAX {
                delta = DISTANCE_MAX;
            }
            self.chain[idx as u16 as usize] = delta as u16;
            self.hash[h] = idx;
            idx += 1;
        }
        *next_to_update = target_idx;
    }

    /// Find the longest match at `ip_pos`, returning `(length, offset)` with `length <= min_len`
    /// meaning "no better match". `matchlimit = n - LAST_LITERALS`.
    fn find_match(
        &mut self,
        w: &[u8],
        next_to_update: &mut u32,
        ip_pos: usize,
        min_len: i32,
        matchlimit: usize,
        favor_dec_speed: bool,
    ) -> (i32, i32) {
        let ip_index = ip_pos as u32 + BASE;
        let lowest = if BASE + DISTANCE_MAX + 1 > ip_index {
            BASE
        } else {
            ip_index - DISTANCE_MAX
        };
        let pattern = read32(w, ip_pos);
        let mut longest = min_len;
        let mut offset = 0i32;
        let mut match_chain_pos: u32 = 0;
        let max_possible = (matchlimit - ip_pos) as i32;

        self.insert(w, next_to_update, ip_index);
        let mut match_index = self.hash[hash4(w, ip_pos)];
        let mut nb = NB_SEARCHES;

        while match_index >= lowest && nb > 0 {
            nb -= 1;
            let mut match_length = 0i32;
            let m_pos = (match_index - BASE) as usize;

            // When favouring decompression speed, skip matches with offset < 8: such matches force
            // the decoder's slow overlapping-copy path, so trading them away speeds decompression.
            // 2-byte filter at `longest-1`, then confirm 4-byte pattern.
            if !(favor_dec_speed && ip_index - match_index < 8)
                && read16(w, ip_pos + longest as usize - 1)
                    == read16(w, m_pos + longest as usize - 1)
                && read32(w, m_pos) == pattern
            {
                match_length = MIN_MATCH_SIZE + count(w, ip_pos + 4, m_pos + 4, matchlimit) as i32;
                if match_length > longest {
                    longest = match_length;
                    offset = (ip_index - match_index) as i32;
                    if longest >= max_possible {
                        break; // maximal match — already optimal (handles runs)
                    }
                }
            }

            // chain-swap: when a candidate ties the current best, jump along the match to the chain
            // link with the largest stride, skipping redundant inside-match candidates.
            if match_length == longest && match_index + longest as u32 <= ip_index {
                const K_TRIGGER: i32 = 4;
                let mut dist_to_next_match: u32 = 1;
                let end = longest - MIN_MATCH_SIZE + 1;
                let mut accel = 1i32 << K_TRIGGER;
                let mut pos = 0i32;
                while pos < end {
                    let candidate_dist =
                        self.chain[(match_index + pos as u32) as u16 as usize] as u32;
                    let step = accel >> K_TRIGGER;
                    accel += 1;
                    if candidate_dist > dist_to_next_match {
                        dist_to_next_match = candidate_dist;
                        match_chain_pos = pos as u32;
                        accel = 1 << K_TRIGGER;
                    }
                    pos += step;
                }
                if dist_to_next_match > 1 {
                    if dist_to_next_match > match_index {
                        break; // avoid overflow
                    }
                    match_index -= dist_to_next_match;
                    continue;
                }
            }

            match_index -= self.chain[(match_index + match_chain_pos) as u16 as usize] as u32;
        }

        (longest, offset)
    }

    /// Returns `(0,0)` unless there's a match strictly longer than `min_len`.
    #[inline]
    fn find_longer_match(
        &mut self,
        w: &[u8],
        next_to_update: &mut u32,
        ip_pos: usize,
        min_len: i32,
        matchlimit: usize,
        favor_dec_speed: bool,
    ) -> (i32, i32) {
        let (len, off) = self.find_match(
            w,
            next_to_update,
            ip_pos,
            min_len,
            matchlimit,
            favor_dec_speed,
        );
        if len <= min_len {
            return (0, 0);
        }
        // When favouring decompression speed, a match just over the fast-path threshold is shortened
        // back to 18 so the decoder stays on its branchless fast copy.
        if favor_dec_speed && len > 18 && len <= 36 {
            return (18, off);
        }
        (len, off)
    }

    /// Optimally compress `w[prefix_len..]` (using `w[..prefix_len]` as lookback) into `out`,
    /// emitting a standard LZ4 block. `favor_dec_speed` trades a little ratio for a decode-optimised
    /// stream. Returns the number of bytes written.
    pub(super) fn compress(
        &mut self,
        w: &[u8],
        prefix_len: usize,
        favor_dec_speed: bool,
        out: &mut SliceSink<'_>,
    ) -> Result<usize, CompressError> {
        let n = w.len();
        let start_op = out.pos();
        self.reset();
        let mut next_to_update = BASE;

        let mut ip = prefix_len;
        let mut anchor = prefix_len; // start of the pending literal run

        if n > MFLIMIT {
            let mflimit = n - MFLIMIT; // last position a match may start at (inclusive: ip <= mflimit)
            let matchlimit = n - LAST_LITERALS;

            while ip <= mflimit {
                let llen = (ip - anchor) as i32;
                let (first_len, first_off) = self.find_longer_match(
                    w,
                    &mut next_to_update,
                    ip,
                    MIN_MATCH_SIZE - 1,
                    matchlimit,
                    favor_dec_speed,
                );
                if first_len == 0 {
                    ip += 1;
                    continue;
                }

                if first_len > SUFFICIENT_LEN {
                    self.encode_sequence(out, w, &mut ip, &mut anchor, first_len, first_off)?;
                    continue;
                }

                let mut last_match_pos = first_len as usize;
                let best_mlen;
                let best_off;

                for (r_pos, slot) in self
                    .opt
                    .iter_mut()
                    .enumerate()
                    .take(MIN_MATCH_SIZE as usize)
                {
                    let cost = literals_price(llen + r_pos as i32);
                    *slot = Opt {
                        mlen: 1,
                        off: 0,
                        litlen: llen + r_pos as i32,
                        price: cost,
                    };
                }
                for (mlen, slot) in self
                    .opt
                    .iter_mut()
                    .enumerate()
                    .take(first_len as usize + 1)
                    .skip(MIN_MATCH_SIZE as usize)
                {
                    let cost = sequence_price(llen, mlen as i32);
                    *slot = Opt {
                        mlen: mlen as i32,
                        off: first_off,
                        litlen: llen,
                        price: cost,
                    };
                }
                for add_lit in 1..=TRAILING_LITERALS {
                    self.opt[last_match_pos + add_lit] = Opt {
                        mlen: 1,
                        off: 0,
                        litlen: add_lit as i32,
                        price: self.opt[last_match_pos].price + literals_price(add_lit as i32),
                    };
                }

                let mut cur = 1usize;
                let mut goto_encode = false;
                let mut imm_best_mlen = 0i32;
                let mut imm_best_off = 0i32;
                let mut imm_last_match_pos = 0usize;

                while cur < last_match_pos {
                    let cur_ptr = ip + cur;
                    if cur_ptr > mflimit {
                        break;
                    }
                    // skip test: this position can't improve on the path so far
                    if self.opt[cur + 1].price <= self.opt[cur].price
                        && self.opt[cur + MIN_MATCH_SIZE as usize].price < self.opt[cur].price + 3
                    {
                        cur += 1;
                        continue;
                    }

                    let (new_len, new_off) = self.find_longer_match(
                        w,
                        &mut next_to_update,
                        cur_ptr,
                        MIN_MATCH_SIZE - 1,
                        matchlimit,
                        favor_dec_speed,
                    );
                    if new_len == 0 {
                        cur += 1;
                        continue;
                    }

                    if new_len > SUFFICIENT_LEN || new_len as usize + cur >= LZ4_OPT_NUM {
                        imm_best_mlen = new_len;
                        imm_best_off = new_off;
                        imm_last_match_pos = cur + 1;
                        goto_encode = true;
                        break;
                    }

                    let base_litlen = self.opt[cur].litlen;
                    for litlen in 1..MIN_MATCH_SIZE as usize {
                        let price = self.opt[cur].price - literals_price(base_litlen)
                            + literals_price(base_litlen + litlen as i32);
                        let pos = cur + litlen;
                        if price < self.opt[pos].price {
                            self.opt[pos] = Opt {
                                mlen: 1,
                                off: 0,
                                litlen: base_litlen + litlen as i32,
                                price,
                            };
                        }
                    }

                    let match_ml = new_len;
                    for ml in MIN_MATCH_SIZE..=match_ml {
                        let pos = cur + ml as usize;
                        let (ll, price);
                        if self.opt[cur].mlen == 1 {
                            ll = self.opt[cur].litlen;
                            let base = if cur > ll as usize {
                                self.opt[cur - ll as usize].price
                            } else {
                                0
                            };
                            price = base + sequence_price(ll, ml);
                        } else {
                            ll = 0;
                            price = self.opt[cur].price + sequence_price(0, ml);
                        }
                        let favor_bias = favor_dec_speed as i32;
                        if pos > last_match_pos + TRAILING_LITERALS
                            || price <= self.opt[pos].price - favor_bias
                        {
                            if ml == match_ml && last_match_pos < pos {
                                last_match_pos = pos;
                            }
                            self.opt[pos] = Opt {
                                mlen: ml,
                                off: new_off,
                                litlen: ll,
                                price,
                            };
                        }
                    }
                    for add_lit in 1..=TRAILING_LITERALS {
                        self.opt[last_match_pos + add_lit] = Opt {
                            mlen: 1,
                            off: 0,
                            litlen: add_lit as i32,
                            price: self.opt[last_match_pos].price + literals_price(add_lit as i32),
                        };
                    }
                    cur += 1;
                }

                // `cur_back` is where the reverse traversal starts. For an immediate encode it is the
                // loop position `cur` (the match is recorded there); otherwise it is the start of the
                // final match, `last_match_pos - best_mlen`.
                let cur_back;
                if goto_encode {
                    best_mlen = imm_best_mlen;
                    best_off = imm_best_off;
                    last_match_pos = imm_last_match_pos;
                    cur_back = cur as i32;
                } else {
                    best_mlen = self.opt[last_match_pos].mlen;
                    best_off = self.opt[last_match_pos].off;
                    cur_back = last_match_pos as i32 - best_mlen;
                }

                // reverse traversal to recover the shortest path
                {
                    let mut candidate_pos = cur_back;
                    let mut selected_matchlength = best_mlen;
                    let mut selected_offset = best_off;
                    loop {
                        let next_matchlength = self.opt[candidate_pos as usize].mlen;
                        let next_offset = self.opt[candidate_pos as usize].off;
                        self.opt[candidate_pos as usize].mlen = selected_matchlength;
                        self.opt[candidate_pos as usize].off = selected_offset;
                        selected_matchlength = next_matchlength;
                        selected_offset = next_offset;
                        if next_matchlength > candidate_pos {
                            break;
                        }
                        candidate_pos -= next_matchlength;
                    }
                }

                let mut r_pos = 0usize;
                while r_pos < last_match_pos {
                    let ml = self.opt[r_pos].mlen;
                    let off = self.opt[r_pos].off;
                    if ml == 1 {
                        ip += 1;
                        r_pos += 1;
                        continue;
                    }
                    r_pos += ml as usize;
                    self.encode_sequence(out, w, &mut ip, &mut anchor, ml, off)?;
                }
            }
        }

        self.encode_last_literals(out, w, anchor, n)?;
        Ok(out.pos() - start_op)
    }

    /// Emit one (literals, match) sequence and advance `ip`/`anchor`.
    #[inline]
    fn encode_sequence(
        &self,
        out: &mut SliceSink<'_>,
        w: &[u8],
        ip: &mut usize,
        anchor: &mut usize,
        match_length: i32,
        offset: i32,
    ) -> Result<(), CompressError> {
        let lit_len = *ip - *anchor;
        let ml_code = (match_length - MIN_MATCH_SIZE) as usize;

        let bytes = 1 + varlen_extra_bytes(lit_len) + lit_len + 2 + varlen_extra_bytes(ml_code);
        if out.pos() + bytes > out.capacity() {
            return Err(CompressError::OutputTooSmall);
        }

        push_byte(out, token_from_literal_and_match_length(lit_len, ml_code));
        if lit_len >= 15 {
            write_integer(out, lit_len - 15);
        }
        out.extend_from_slice(&w[*anchor..*anchor + lit_len]);
        push_u16(out, offset as u16);
        if ml_code >= 15 {
            write_integer(out, ml_code - 15);
        }

        *ip += match_length as usize;
        *anchor = *ip;
        Ok(())
    }

    #[inline]
    fn encode_last_literals(
        &self,
        out: &mut SliceSink<'_>,
        w: &[u8],
        anchor: usize,
        n: usize,
    ) -> Result<(), CompressError> {
        let lit_len = n - anchor;
        let bytes = 1 + varlen_extra_bytes(lit_len) + lit_len;
        if out.pos() + bytes > out.capacity() {
            return Err(CompressError::OutputTooSmall);
        }
        push_byte(out, token_from_literal_and_match_length(lit_len, 0));
        if lit_len >= 15 {
            write_integer(out, lit_len - 15);
        }
        out.extend_from_slice(&w[anchor..n]);
        Ok(())
    }
}
