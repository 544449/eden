//! ATEX/ATTX texture containers: the on-disk format, and the renderer-neutral
//! data a decoded level becomes.
//!
//! An archive record reaching the texture path is dispatched on its first four
//! bytes: `ATEX` or `ATTX` is the container this module owns, `ffna` is a model
//! file whose texture is an inline chunk, and anything else is plain DDS. Only
//! the first route is implemented here; the other two are not refused by this
//! module, they are simply not its business, and a caller must not assume an
//! unrecognised leading word means DDS.
//!
//! [`AtexImage::parse`] walks the container — header, then a self-delimiting
//! chain of per-mip records — without decoding or copying anything.
//! [`AtexImage::decode_level_into`] then decodes one level into a
//! caller-supplied slice. The two phases are separate on purpose: sizing has
//! to happen before allocating, and a fused API forces every level to be
//! decompressed just to look at the header.
//!
//! Nothing here reaches a graphics API. [`TextureDesc`] is the type that
//! crosses to `eden-render`: plain `Copy` data, no lifetime, no vulkano. There
//! is deliberately no `From<TextureFormat>` for a graphics format anywhere in
//! `eden-assets`.
//!
//! # What is implemented, and what is refused
//!
//! **All eight formats parse.** [`TextureFormat`] distinguishes every one, and
//! [`TextureDesc`] sizes every one correctly.
//!
//! **All five payload sub-code stages are implemented** in [`subcode`]: `0x01`
//! (transparent-black runs), `0x02` and `0x04` (constant-alpha runs), `0x08`
//! (solid-colour runs), and `0x10` (the terrain atlas's mirrored border). Each
//! is gated on the *format* as well as on `flags`, which is why `flags` alone
//! does not determine what the bit stream contains.
//!
//! `0x10` is the odd one and the only one that reads no bits: it claims a
//! two-block mirrored gutter before the other stages run and reconstructs it
//! from the interior after the literal fill, so the border costs the file
//! nothing. Its gate is `DXT2`/`DXT3` at exactly 256x256, on the **level's**
//! dimensions, and a `0x10` bit whose gate is closed is ignored exactly as
//! retail ignores it. See [`terrain_gate_is_live`].
//!
//! **There is no sub-code refusal**: every sub-code is implemented, and
//! `AtexError` has no variant no input reaches.
//!
//! ## How a wrong decode would be caught
//!
//! The stages share one bit stream and the format carries no checksum, no
//! per-block length and no terminator, so a desynchronised decode produces
//! plausible blocks rather than an error. What catches it is the payload
//! budget: the encoder sizes each payload to exactly the literal words the
//! stages leave unclaimed. [`AtexImage::decode_level_into`] therefore returns
//! a [`PayloadUse`]; a test over the archive asserts [`PayloadUse::is_exact`].
//!
//! # The three parser questions
//!
//! 1. **Minimum valid input.** [`MIN_INPUT_LEN`] = **20 bytes**, the client's
//!    own first guard (`bytes < 0x14 ⇒ refuse`): the 12-byte header plus one
//!    level record's 8-byte prologue. The smallest input that actually *parses*
//!    is 21 bytes, because a record must declare `size >= 9`. Note the
//!    degenerate case retail accepts and this module does not: `width == 0 &&
//!    height == 0` terminates the level loop immediately and returns success
//!    with zero levels. A zero-level texture is not a texture, so
//!    [`AtexError::DegenerateDimensions`] refuses it.
//!
//! 2. **Maximum allocation.** Two answers, because there are two phases, and
//!    conflating them is how this question gets answered wrongly.
//!
//!    *Parsing* allocates one `Vec<AtexLevel>` and nothing else, bounded at
//!    **[`MAX_LEVELS`] = 16 entries** — a few hundred bytes, **independent of
//!    input length**. The bound is structural, not a policy limit: dimensions
//!    are `u16` and the walk stops once both `width >> n` and `height >> n`
//!    are zero, so `n` cannot exceed 16. A 4 GB input still yields at most 16
//!    records. No payload is copied; each record's bytes are borrowed.
//!
//!    *Decoding* writes into a caller-supplied slice, so the pixels are not
//!    an allocation this module can be induced to make. It allocates one
//!    thing, and only for a level that carries sub-codes: the two per-block
//!    bitmaps, as a single `Vec<u32>` of `2 * blocks.div_ceil(32)` words. That
//!    is at most **`dst.len() / 32 + 8` bytes** — `blocks == dst.len() /
//!    block_bytes` and the smallest block is 8 bytes, so
//!    `8 * (blocks / 32 + 1) <= dst.len() / 32 + 8`. It is bounded by the
//!    destination the caller has *already* allocated, never by anything the
//!    file declares on its own, and a `flags == 0` level allocates nothing at
//!    all. At [`DEFAULT_DIMENSION_CAP`] that is at most 2 MiB beside a 64 MiB
//!    level. `subcode`'s "Allocation" states the same bound.
//!
//!    What the caller must bound is the slice it supplies, and **that size is
//!    not a function of the input length at all.** A 21-byte file can declare
//!    8192x8192 `DXT5` and therefore a 64 MiB level: an expansion ratio over
//!    three million to one, pinned by
//!    `the_decoded_size_is_unbounded_by_the_input_size`. Citing the on-disk
//!    size as the bound would be wrong by that whole factor.
//!
//!    So the real bound is the **declared dimensions**, and they are validated
//!    against `cap` at header parse, before any buffer exists. At
//!    [`DEFAULT_DIMENSION_CAP`] (8192) the whole chain is **89,478,512 bytes**
//!    and one level at most 64 MiB; at the widest the format can express
//!    (65535x65535 `DXT5`) it is **5,726,623,072 bytes**. Both are pinned by
//!    tests. Every size is computed in `u64` so the second number *fits*
//!    rather than wrapping into a small one — that is the entire reason for
//!    the width.
//!
//! 3. **Truncation, unknown version, invalid offset.**
//!
//!    *Truncation* is a hard [`AtexError`], never a partial result: a
//!    prologue that does not fit or a record that runs past the end is
//!    [`AtexError::Cursor`], as the client refuses it. One case is
//!    deliberately *not* truncation: a record chain ending exactly at the end
//!    of the input succeeds with fewer levels than the dimensions imply,
//!    because the client accepts it.
//!    *Unknown version:* there is no version field. The discriminator is the
//!    subformat `FourCC` and the set is closed at eight, so an unrecognised one
//!    is [`AtexError::UnknownSubformat`] carrying the raw bytes. This is the
//!    opposite of [`ChunkTag::Unknown`](crate::map::ChunkTag::Unknown), which
//!    carries an unrecognised id forward; the rule reconciling them is **carry
//!    forward where retail carries forward, refuse where retail refuses.**
//!
//!    *Invalid offset:* the format has none. `AtexLevel.size` is a length
//!    relative to the cursor's own position, never a file-absolute offset, so
//!    a record cannot lie about anything beyond its own extent — and
//!    [`eden_core::Cursor::take`] validates that. Nothing here trusts a
//!    declared size: the length is checked against the bytes remaining before
//!    any borrow is taken.
//!
//! # Attacker model
//!
//! From the archive the dimensions are local and a corrupt file is a robustness
//! problem. But the same records reach Eden from the publisher's file service,
//! and **on that route the ATEX header is
//! attacker-controlled** — every number above becomes a remote
//! resource-exhaustion primitive. That is why `cap` is a required parameter
//! rather than a constant, why sizing happens before allocation, and why this
//! parser has a fuzz target (`fuzz/fuzz_targets/atex.rs`).
//!
//! # Easy things to get wrong
//!
//! 1. **The ATEX bloat is not a decompressor.** It builds a mip chain from a
//!    source image and writes an ATEX (see [`bloat`]).
//! 2. **The level count is not always the derived count.** The client's walk
//!    also exits successfully on `offset == bytes`, so a valid file may carry
//!    fewer. [`TextureDesc::levels`] counts records present;
//!    [`full_level_count`] is the derived number, and they are allowed to
//!    differ.
//! 3. **The parse allocation bound is 16 entries**, independent of input
//!    length, for the structural reason above (not `input.len() / 8`).
//! 4. **Sub-code gating.** Each bit is conditioned on the format class as well
//!    as on `flags`, so `flags` alone does not determine which stages run.
//! 5. **The dimension gate.** The dimension-gated stage is the single bit
//!    **`0x10`**, run only when `width == 256 && height == 256 && (format ==
//!    0x10 || format == 0x11)`. Bit `0x01` is `DXT1`-only and has no dimension
//!    gate at all.
//! 6. **`0x10` is found** only in `ATTX` records, on level 0.
//! 7. **The sub-codes** are [`subcode`].
//!
//! What the leading block half means for [`TextureFormat::Dxtl`] and
//! [`TextureFormat::Dxtn`] is in [`rgba`].

pub mod atex;
pub mod atex_write;
pub mod attx_bloat;
pub mod bloat;
pub mod dds;
pub mod dxt_encode;
pub mod format;
pub mod rgba;
pub mod subcode;

pub use atex::{
    ATEX_MAGIC, ATTX_MAGIC, AtexError, AtexImage, AtexLevel, AtexMagic, DEFAULT_DIMENSION_CAP,
    HEADER_LEN, LEVEL_PROLOGUE_LEN, MAX_LEVEL_FLAGS, MAX_LEVELS, MIN_INPUT_LEN, MIN_LEVEL_SIZE,
    PayloadUse,
};
pub use format::{
    BLOCK_DIM, BlockLayout, TextureDesc, TextureFormat, WORD_BYTES, full_level_count,
};
pub use rgba::{RGBA8_TEXEL_BYTES, RgbaError, expand_into, rgba8_len};
pub use subcode::{
    SUBCODE_ALPHA4, SUBCODE_ALPHA8, SUBCODE_SOLID_COLOR, SUBCODE_TERRAIN, SUBCODE_TRANSPARENT,
    encode_solid_color, terrain_gate_is_live,
};
