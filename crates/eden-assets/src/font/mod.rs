//! The retail client's bitmap fonts: the glyph codec, and a renderer-neutral
//! atlas with per-code-point metrics.
//!
//! The client's 13 ranges, range file, nibble stream, glyph record and
//! rasterization, checked against 35,171 retail glyphs:
//! `tests/real_font_ranges.rs` runs that count through this code.
//!
//! - [`codec`] — one glyph record ([`decode_glyph`]) and one whole range file
//!   ([`DecodedRange`]), decoded to 8-bit coverage through [`COVERAGE_RAMP`].
//! - [`atlas`] — packs decoded ranges into one R8 coverage image
//!   ([`FontAtlas`]) with [`GlyphMetrics`] per code point, and a
//!   [`ScaledFont`] view that returns each code point's [`GlyphQuad`] with the
//!   extra scale folded in.
//! - [`kern`] — the client's per-glyph [`KernProfile`] and the spacing it
//!   derives from the cell height.
//! - [`resolve`] — [`FontTable::select`]: language fallback, size-step clamp
//!   with the `1 + 0.15 × overflow` extra scale, and the face walk-down.
//!   The size step is a parameter.
//!
//! **Plain data only, and one `char` at a time.** Nothing here names a GPU, UI
//! or window type, and nothing takes a string: string layout belongs to a
//! glyph-drawing crate (`eden-ui`), because this crate names
//! `tracing`.
//!
//! # Not here
//!
//! - **The font table read.** Which file ids make a face lives in the game executable
//!   — an `eden-exedata` job. A caller hands [`FontTable`]
//!   the records and this module the bytes of each range file.
//! - **The UI-scale → size-step mapping**.
//! - The styles (the bold, outline, shadow, … converters) and the colour ramp.
//! - **The pen** (the kern pen). The per-glyph inputs are
//!   here — [`KernProfile`], [`letter_spacing`], [`space_gap`] — and the loop
//!   that consumes them is line layout, for `eden-ui`.
//!
//! # Parsing limits
//!
//! 1. **Minimum valid input.** One glyph record is 5 nibbles — three one-nibble
//!    header fields, the mode, one span — so 3 bytes. A range file may be
//!    empty: [`DecodedRange::decode`] returns zero glyphs, as the client
//!    accepts it.
//! 2. **Maximum induced allocation.** A glyph's bitmap is `width * height`
//!    bytes (each side ≤ 2048, the variable nibble read's ceiling), and is allocated
//!    only after checking it against **16 pixels per remaining input nibble** —
//!    the most any span encoding can yield — so a record cannot claim more
//!    than 32 bytes of bitmap per byte of input. The glyph vector is bounded by
//!    the range length and by one glyph per 3 input bytes. The atlas is bounded
//!    by [`AtlasOptions`]: at most [`MAX_ATLAS_SIDE`]² bytes.
//! 3. **Truncation.** A record that runs out of nibbles is
//!    [`FontError::Truncated`], naming the record's offset and whether the
//!    header or the spans ran out. A range file is all-or-nothing; the
//!    client's per-range failure is the caller's to mirror.
//! 4. **Unknown version.** The format has no version and no header. The one
//!    discriminator is each record's `mode` nibble; anything but `0`, `1`,
//!    `0xf` is [`FontError::InvalidMode`], where the client stops.
//! 5. **Invalid offset.** There are no stored offsets: records are back to
//!    back and byte-aligned. The only offset is [`decode_glyph`]'s
//!    argument, and one past the end is `Truncated`. A span longer than the
//!    pixels left is [`FontError::SpanOverrun`], and a
//!    record past the range's exclusive end is [`FontError::TooManyGlyphs`].
//!
//! # Distribution
//!
//! The codec and the kerning and spacing ([`kern`]) are the client's. Three of the client's
//! constant tables are carried: the 16-byte [`COVERAGE_RAMP`] and the 13-entry [`GLYPH_RANGES`],
//! and the font table ([`FontTable::client`]). **No glyph bytes are in the tree**; they are read
//! from the user's own archive at runtime.

pub mod atlas;
mod client_table;
pub mod codec;
pub mod kern;
pub mod resolve;

pub use atlas::{
    AtlasError, AtlasOptions, AtlasRect, FontAtlas, GlyphMetrics, GlyphQuad, MAX_ATLAS_SIDE,
    ScaledFont, UvRect,
};
pub use codec::{
    COVERAGE_RAMP, CodeRange, DecodedRange, FontError, GLYPH_RANGES, Glyph, GlyphMode, decode_glyph,
};
pub use kern::{KERN_BANDS, KERN_THRESHOLD, KernProfile, kerns, letter_spacing, space_gap};
pub use resolve::{
    DuplicateFontRecord, FontRecord, FontSelection, FontTable, OVERFLOW_SCALE_PER_STEP, RANGE_COUNT,
};

#[cfg(test)]
mod tests;
