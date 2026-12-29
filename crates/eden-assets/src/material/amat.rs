//! `.amat` material files — where a **binary**-dialect material's blend ops
//! live.
//!
//! A binary material names its `.amat` file through record byte 1 and the
//! model's `0x0FAD` table. The file is `'AMAT'`,
//! version 4, then a flat list of `{tag, len}` chunks from `+8`. The ops are in
//! the `GRSN` chunk; a file carrying only `GRMT` and `DX9S` has none this
//! module can read, and [`AmatFile::tex_ops`] says so with `None`. The
//! render-queue band and the shader-flag bits come from the `GRMT` chunk
//! ([`Grmt`]).
//!
//! # Parser questions
//!
//! * **Minimum valid input:** the 8-byte `'AMAT'` + version header, with no
//!   chunks.
//! * **Maximum allocation:** the op array, `4 * n` bytes decoded from `4 * n`
//!   on-disk bytes that [`Cursor::window`] has already proved present, so at
//!   most the input's length. Nothing else is copied.
//! * **Truncation, unknown version, invalid offset:** a chunk overrunning the
//!   file, a version other than 4, a self-relative op array outside its
//!   chunk, or a `GRMT` too short for the fields read are each a named
//!   [`AmatError`]; nothing partial is returned.

use eden_core::{Cursor, CursorError};

/// The file's first four bytes.
pub const AMAT_MAGIC: [u8; 4] = *b"AMAT";

/// The only version retail carries.
pub const AMAT_VERSION: u32 = 4;

/// The chunk holding the ops.
pub const GRSN_TAG: [u8; 4] = *b"GRSN";

/// The chunk holding the band selector and the shader-flag bits.
pub const GRMT_TAG: [u8; 4] = *b"GRMT";

/// The render-queue band for each `GRMT +0x0B` band selector; a selector
/// past the table gives band 2 ([`Grmt::sort_band`]).
pub const GRMT_SORT_TABLE: [u8; 12] = [1, 2, 3, 4, 7, 5, 6, 10, 11, 15, 16, 9];

/// `(GRMT +0x0C bits, shader-flag bits)`: each row whose bits the flag word
/// shares ORs its shader-flag bits in ([`Grmt::shader_flags`]).
pub const GRMT_SHADER_FLAG_MAP: [(u16, u32); 8] = [
    (0x0001, 0x0000_4000),
    (0x0006, 0x0008_0000),
    (0x0008, 0x0030_0000),
    (0x0010, 0x4000_0000),
    (0x0020, 0x0002_0000),
    (0x0040, 0x0010_0000),
    (0x0080, 0x0400_0000),
    (0x0100, 0x0040_0000),
];

/// The `GRMT` fields Eden reads. Offsets are from the chunk tag.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Grmt {
    /// `+0x08`, the texture-array range; above 8 the material is refused.
    pub tex_array_range: u8,
    /// `+0x09`, the texture count the material expects.
    pub texture_count: u8,
    /// `+0x0A`, the texture-transform range; above 8 the material is refused.
    pub tex_transform_range: u8,
    /// `+0x0B`, the band selector, through [`GRMT_SORT_TABLE`].
    pub sort_selector: u8,
    /// `+0x0C`, the flag word, through [`GRMT_SHADER_FLAG_MAP`].
    pub flags: u16,
    /// `+0x0E`, the texture-type mask.
    pub texture_types: u16,
}

impl Grmt {
    /// Whether the chunk is accepted. It is not (the material keeps band 2 and
    /// adds no bits) on a range above 8.
    #[must_use]
    pub const fn accepted(&self) -> bool {
        self.tex_array_range <= 8 && self.tex_transform_range <= 8
    }

    /// The material's render-queue band, `1..=16`: `GRMT_SORT_TABLE[+0x0B]`,
    /// or 2 past the table. It replaces the default 2 with no legality check.
    #[must_use]
    pub fn sort_band(&self) -> u8 {
        GRMT_SORT_TABLE
            .get(usize::from(self.sort_selector))
            .copied()
            .unwrap_or(2)
    }

    /// The shader-flag bits the flag word sets.
    #[must_use]
    pub fn shader_flags(&self) -> u32 {
        GRMT_SHADER_FLAG_MAP
            .iter()
            .filter(|(bit, _)| self.flags & bit != 0)
            .fold(0, |acc, (_, flag)| acc | flag)
    }
}

/// The texture-stage op for each raw `GRSN` layer op ([`remap_op`]); a raw
/// op of 16 or more becomes 0. Raw ops 0-5 keep their number, 6-14 move up
/// one, and 15 takes the freed 6.
pub const GRSN_OP_TABLE: [u32; 16] = [0, 1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 6];

/// A parsed `.amat` file: what Eden reads of it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct AmatFile {
    /// The `GRSN` chunk's raw per-layer ops, before [`GRSN_OP_TABLE`]. `None`
    /// when the file has no `GRSN` chunk — some retail files, whose
    /// passes come from `DX9S` instead.
    pub raw_ops: Option<Vec<u32>>,
    /// The first `GRMT` chunk. `None` without one (no retail file lacks it).
    pub grmt: Option<Grmt>,
}

impl AmatFile {
    /// Parses a whole `.amat` file.
    ///
    /// # Errors
    ///
    /// Any [`AmatError`].
    pub fn parse(bytes: &[u8]) -> Result<Self, AmatError> {
        let mut cur = Cursor::new(bytes);
        if cur.array::<4>()? != AMAT_MAGIC {
            return Err(AmatError::BadMagic);
        }
        let version = cur.u32_le()?;
        if version != AMAT_VERSION {
            return Err(AmatError::UnsupportedVersion { version });
        }

        let mut raw_ops = None;
        let mut grmt = None;
        while !cur.is_empty() {
            let start = cur.position();
            let tag = cur.array::<4>()?;
            let len = usize::try_from(cur.u32_le()?).map_err(|_| AmatError::ChunkOverrun)?;
            // The chunk, tag included, as one window: every GRSN offset below
            // is relative to the chunk and must stay inside it.
            let whole = len.checked_add(8).ok_or(AmatError::ChunkOverrun)?;
            let chunk = cur
                .window(start, whole)
                .map_err(|_| AmatError::ChunkOverrun)?;
            cur.skip(len).map_err(|_| AmatError::ChunkOverrun)?;
            if tag == GRSN_TAG && raw_ops.is_none() {
                raw_ops = Some(read_grsn_ops(&chunk)?);
            } else if tag == GRMT_TAG && grmt.is_none() {
                grmt = Some(read_grmt(&chunk)?);
            }
        }
        Ok(Self { raw_ops, grmt })
    }

    /// The material's texture ops — the raw ops through [`GRSN_OP_TABLE`] — or
    /// `None` without a `GRSN` chunk.
    #[must_use]
    pub fn tex_ops(&self) -> Option<Vec<u32>> {
        self.raw_ops
            .as_ref()
            .map(|ops| ops.iter().map(|&raw| remap_op(raw)).collect())
    }
}

/// One raw `GRSN` op through [`GRSN_OP_TABLE`].
#[must_use]
pub fn remap_op(raw: u32) -> u32 {
    usize::try_from(raw)
        .ok()
        .and_then(|i| GRSN_OP_TABLE.get(i))
        .copied()
        .unwrap_or(0)
}

/// `GRSN`: `+0x08` layer count, `+0x0C` a self-relative `u32` array of raw ops
/// (field address + value), both relative to the chunk's tag.
fn read_grsn_ops(chunk: &Cursor<'_>) -> Result<Vec<u32>, AmatError> {
    const COUNT_AT: usize = 0x08;
    const OPS_REL_AT: usize = 0x0C;
    let count =
        usize::try_from(chunk.at(COUNT_AT)?.u32_le()?).map_err(|_| AmatError::OpsOutsideChunk)?;
    let rel =
        usize::try_from(chunk.at(OPS_REL_AT)?.u32_le()?).map_err(|_| AmatError::OpsOutsideChunk)?;
    let at = OPS_REL_AT
        .checked_add(rel)
        .ok_or(AmatError::OpsOutsideChunk)?;
    let len = count.checked_mul(4).ok_or(AmatError::OpsOutsideChunk)?;
    let mut ops_cur = chunk
        .window(at, len)
        .map_err(|_| AmatError::OpsOutsideChunk)?;
    let mut ops = Vec::with_capacity(count);
    for _ in 0..count {
        ops.push(ops_cur.u32_le()?);
    }
    Ok(ops)
}

/// `GRMT`: bytes `+0x08..+0x10` of the chunk, tag included.
fn read_grmt(chunk: &Cursor<'_>) -> Result<Grmt, AmatError> {
    let mut cur = chunk.at(0x08).map_err(|_| AmatError::GrmtTooShort)?;
    let mut byte = || cur.u8().map_err(|_| AmatError::GrmtTooShort);
    let (tex_array_range, texture_count, tex_transform_range, sort_selector) =
        (byte()?, byte()?, byte()?, byte()?);
    let flags = cur.u16_le().map_err(|_| AmatError::GrmtTooShort)?;
    let texture_types = cur.u16_le().map_err(|_| AmatError::GrmtTooShort)?;
    Ok(Grmt {
        tex_array_range,
        texture_count,
        tex_transform_range,
        sort_selector,
        flags,
        texture_types,
    })
}

/// Why an `.amat` file was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AmatError {
    /// A read ran past the end of the input.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The file does not begin with `'AMAT'`.
    #[error("not an .amat file")]
    BadMagic,
    /// A version other than [`AMAT_VERSION`].
    #[error("unsupported .amat version {version}, expected {AMAT_VERSION}")]
    UnsupportedVersion {
        /// The word at `+4`.
        version: u32,
    },
    /// A chunk's length runs past the end of the file.
    #[error("an .amat chunk overruns the file")]
    ChunkOverrun,
    /// `GRSN`'s op array lies outside its own chunk.
    #[error("the GRSN op array lies outside its chunk")]
    OpsOutsideChunk,
    /// A `GRMT` chunk too short to hold `+0x08..+0x10`.
    #[error("the GRMT chunk is too short")]
    GrmtTooShort,
}

#[cfg(test)]
mod tests {
    use super::{AmatError, AmatFile, GRMT_SORT_TABLE, GRSN_OP_TABLE, Grmt, remap_op};

    /// An `.amat` with the given chunks, each `(tag, payload)`.
    fn amat(version: u32, chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut out = b"AMAT".to_vec();
        out.extend_from_slice(&version.to_le_bytes());
        for (tag, payload) in chunks {
            out.extend_from_slice(*tag);
            out.extend_from_slice(&u32::try_from(payload.len()).expect("small").to_le_bytes());
            out.extend_from_slice(payload);
        }
        out
    }

    /// A GRSN payload (after tag+len) whose ops array sits `pad` bytes past
    /// the `+0x0C` field's own end, so the self-relative offset is not the
    /// trivial 4.
    fn grsn(ops: &[u32], pad: usize) -> Vec<u8> {
        let mut out = u32::try_from(ops.len())
            .expect("few")
            .to_le_bytes()
            .to_vec(); // +0x08
        // +0x0C: rel from the field's own address to the array.
        out.extend_from_slice(
            &u32::try_from(pad.saturating_add(4))
                .expect("small")
                .to_le_bytes(),
        );
        out.extend(std::iter::repeat_n(0xEEu8, pad));
        for op in ops {
            out.extend_from_slice(&op.to_le_bytes());
        }
        out
    }

    #[test]
    fn the_grsn_ops_are_read_self_relative_and_remapped() {
        let file = amat(
            4,
            &[
                (b"GRMT", vec![0; 24]),
                (b"GRSN", grsn(&[1, 6, 15, 16], 12)),
                (b"DX9S", vec![0; 5]),
            ],
        );
        let parsed = AmatFile::parse(&file).expect("parses");
        assert_eq!(parsed.raw_ops, Some(vec![1, 6, 15, 16]));
        // 1 -> 1 (the cut-out), 6 -> 7, 15 -> 6, and 16 is past the table -> 0.
        assert_eq!(parsed.tex_ops(), Some(vec![1, 7, 6, 0]));
    }

    #[test]
    fn a_file_without_grsn_has_no_ops_and_is_not_an_error() {
        let file = amat(4, &[(b"GRMT", vec![0; 24]), (b"DX9S", vec![0; 8])]);
        assert_eq!(AmatFile::parse(&file).expect("parses").tex_ops(), None);
        // The header alone is the minimum valid input.
        assert_eq!(
            AmatFile::parse(&amat(4, &[])).expect("header only"),
            AmatFile::default()
        );
    }

    #[test]
    fn malformed_files_are_refused_by_name() {
        assert_eq!(AmatFile::parse(b"AMET\x04\0\0\0"), Err(AmatError::BadMagic));
        assert_eq!(
            AmatFile::parse(&amat(3, &[])),
            Err(AmatError::UnsupportedVersion { version: 3 })
        );
        let mut overrun = amat(4, &[(b"GRMT", vec![0; 24])]);
        overrun.truncate(overrun.len() - 1);
        assert_eq!(AmatFile::parse(&overrun), Err(AmatError::ChunkOverrun));
        // An op array pointing past its chunk, even though the file has bytes
        // after it: the bound is the chunk, not the file.
        let mut bad = grsn(&[1], 0);
        bad[4..8].copy_from_slice(&64u32.to_le_bytes());
        let file = amat(4, &[(b"GRSN", bad), (b"DX9S", vec![0; 128])]);
        assert_eq!(AmatFile::parse(&file), Err(AmatError::OpsOutsideChunk));
        // Truncated inside the 8-byte header.
        assert!(matches!(
            AmatFile::parse(b"AMAT\x04"),
            Err(AmatError::Cursor(_))
        ));
    }

    /// A 24-byte `GRMT` payload (the retail length) with the given bytes at
    /// `+0x08..+0x0C` and flag word at `+0x0C`.
    fn grmt(ranges: [u8; 4], flags: u16) -> Vec<u8> {
        let mut out = ranges.to_vec();
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0x0123u16.to_le_bytes());
        out.resize(24, 0xEE);
        out
    }

    /// **The band and the shader bits are `GRMT +0x0B` and `+0x0C`**.
    ///
    /// Fails on: reading the band from another byte, the table skipped
    /// (selector 4 would give band 4, not 7), a selector past the table not
    /// falling back to 2, the flag map off by a bit (0x80 is the transparent
    /// shader, 0x100 the depth-write escape), or a second `GRMT` winning.
    #[test]
    fn the_grmt_band_and_shader_bits_are_the_clients() {
        let file = amat(
            4,
            &[
                (b"GRMT", grmt([2, 1, 0, 4], 0x0180)),
                (b"GRMT", grmt([0, 0, 0, 0], 0)),
            ],
        );
        let parsed = AmatFile::parse(&file).expect("parses").grmt.expect("GRMT");
        assert_eq!(
            parsed,
            Grmt {
                tex_array_range: 2,
                texture_count: 1,
                tex_transform_range: 0,
                sort_selector: 4,
                flags: 0x0180,
                texture_types: 0x0123,
            }
        );
        assert_eq!(parsed.sort_band(), 7);
        assert_eq!(parsed.shader_flags(), 0x0440_0000);
        assert!(parsed.accepted());

        let band = |sort_selector| {
            Grmt {
                sort_selector,
                ..Grmt::default()
            }
            .sort_band()
        };
        let bands: Vec<u8> = (0..=12).map(band).collect();
        assert_eq!(bands, [1, 2, 3, 4, 7, 5, 6, 10, 11, 15, 16, 9, 2]);
        assert_eq!(band(u8::MAX), 2);
        assert_eq!(GRMT_SORT_TABLE.len(), 12);

        let bits = |flags| {
            Grmt {
                flags,
                ..Grmt::default()
            }
            .shader_flags()
        };
        // One flag-word bit at a time: bits 1 and 2 share a row, bit 9 and up
        // set nothing.
        let each: Vec<u32> = (0..10).map(|i| bits(1 << i)).collect();
        assert_eq!(
            each,
            [
                0x0000_4000,
                0x0008_0000,
                0x0008_0000,
                0x0030_0000,
                0x4000_0000,
                0x0002_0000,
                0x0010_0000,
                0x0400_0000,
                0x0040_0000,
                0,
            ]
        );
        assert_eq!(bits(u16::MAX), 0x447A_4000);

        // A range above 8 is refused.
        let refused = |r: [u8; 2]| Grmt {
            tex_array_range: r[0],
            tex_transform_range: r[1],
            ..Grmt::default()
        };
        assert!(refused([8, 8]).accepted());
        assert!(!refused([9, 0]).accepted());
        assert!(!refused([0, 9]).accepted());
    }

    #[test]
    fn a_grmt_too_short_is_refused_and_a_missing_one_is_none() {
        let file = amat(4, &[(b"GRMT", vec![0; 7])]);
        assert_eq!(AmatFile::parse(&file), Err(AmatError::GrmtTooShort));
        let file = amat(4, &[(b"DX9S", vec![0; 8])]);
        assert_eq!(AmatFile::parse(&file).expect("parses").grmt, None);
    }

    #[test]
    fn a_raw_op_remaps_and_past_the_table_is_0() {
        let ops: Vec<u32> = (0..17).map(remap_op).collect();
        assert_eq!(
            ops,
            [0, 1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 6, 0]
        );
        assert_eq!(remap_op(u32::MAX), 0);
        // Every stage op 0-15 is reached exactly once.
        let mut sorted = GRSN_OP_TABLE;
        sorted.sort_unstable();
        assert!(sorted.iter().copied().eq(0..16));
    }
}
