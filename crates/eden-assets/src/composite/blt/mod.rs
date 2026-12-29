//! The client's block-domain blitters: how one texture is copied, blended or
//! re-encoded into another without leaving the DXT domain.

//!
//! gMod hashes the bytes the client uploads, and for a composite atlas those
//! are the output of these blitters, not of the RGBA composite in
//! [`super::exec`]. This module reproduces them:
//!
//! - the **dispatch** ([`find_blitters`]): the blitter lookup's direct lookup and
//!   its two-pass fallback, over the client's registration table as data
//!   ([`REGISTRATIONS`]);
//! - the **copies** ([`copy`]): the blitters that move blocks or block halves
//!   and never decode a texel;
//! - the **dye** ([`adjust`]): the DXT3/5 colour adjust / the DXT1 colour adjust, which recolour a
//!   block by transforming its two colour endpoints only.
//!
//! The blends re-encode through
//! [`crate::texture::dxt_encode::compress_block`].
//!
//! # The registration table
//!
//! The client registers 171 blitters `{dst, src, flags}`. [`REGISTRATIONS`]
//! is the 73 of them whose two formats are both `ARGB 8888` or a block
//! format, which is every registration a composite between block textures
//! can reach, in registration order. The [`Kernel`] each runs is Eden's own
//! map (`kernel_for`).

pub mod adjust;
pub mod blend_dxt1;
pub mod blend_dxt45;
pub mod blend_to_dxt;
pub mod block;
pub mod copy;
#[cfg(test)]
mod fixtures;
pub mod shrink;

use crate::texture::TextureFormat;

/// A pixel format as the blit table keys it: the client's pixel-format number.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum BltFormat {
    /// `ARGB 8888` (0), the two-pass intermediate.
    Argb8888,
    /// One of the eight block formats (15..=22).
    Block(TextureFormat),
}

impl BltFormat {
    /// The pixel format value.
    pub const fn gr_pixel_format(self) -> u32 {
        match self {
            Self::Argb8888 => 0,
            Self::Block(f) => f.gr_pixel_format(),
        }
    }
}

/// The blit op flags.
pub mod op {
    /// Plain copy or conversion.
    pub const COPY: u8 = 0;
    /// Alpha blend the source over the destination.
    pub const BLEND: u8 = 1;
    /// Keep the destination's alpha.
    pub const PRESERVE_DEST_ALPHA: u8 = 2;
    /// Keep the destination's colour.
    pub const PRESERVE_DEST_RGB: u8 = 4;
}

/// The blit kernel a registration runs, for the registrations Eden
/// implements.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kernel {
    /// Copies 16-byte blocks unchanged (DXT2..5, DXTL, DXTN onto themselves).
    Copy16,
    /// Copies 8-byte blocks unchanged (DXT1, DXTA onto themselves).
    Copy8,
    /// DXT3/5 onto DXT3/5, keeping the destination's colour.
    Dxt35PreserveDestRgb,
    /// DXTA's alpha into DXT5, keeping the destination's colour.
    DxtaTo5PreserveDestRgb,
    /// DXTA into DXT5.
    DxtaTo5,
    /// DXT1 into DXT5.
    Dxt1To5,
    /// DXT1 blended over DXT1.
    BlendDxt1,
    /// DXT3 blended over DXT1.
    BlendDxt3To1,
    /// DXT5 blended over DXT5 (op 3).
    BlendDxt5,
    /// DXT5 blended over DXT1 (op 3).
    BlendDxt5To1,
    /// DXT3 decoded to `ARGB 8888`.
    FromDxt3,
    /// `ARGB 8888` encoded to DXT5.
    ToDxt5,
    /// `ARGB 8888` encoded to DXT5, keeping the destination's colour.
    ToDxt5PreserveDestRgb,
}

/// One static blitter: the key it is registered under and the kernel behind
/// it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Registration {
    /// Destination format.
    pub dst: BltFormat,
    /// Source format.
    pub src: BltFormat,
    /// Op flags ([`op`]).
    pub op: u8,
    /// The kernel, or `None` for a registration Eden does not implement yet.
    pub kernel: Option<Kernel>,
}

const ARGB: BltFormat = BltFormat::Argb8888;
const DXT1: BltFormat = BltFormat::Block(TextureFormat::Dxt1);
const DXT2: BltFormat = BltFormat::Block(TextureFormat::Dxt2);
const DXT3: BltFormat = BltFormat::Block(TextureFormat::Dxt3);
const DXT4: BltFormat = BltFormat::Block(TextureFormat::Dxt4);
const DXT5: BltFormat = BltFormat::Block(TextureFormat::Dxt5);
const DXTA: BltFormat = BltFormat::Block(TextureFormat::Dxta);
const DXTL: BltFormat = BltFormat::Block(TextureFormat::Dxtl);
const DXTN: BltFormat = BltFormat::Block(TextureFormat::Dxtn);

/// **Eden's own** kernel for the registration `(dst, src, op)`; `None` where
/// Eden does not implement it yet.
const fn kernel_for(dst: BltFormat, src: BltFormat, op: u8) -> Option<Kernel> {
    use op::{BLEND, COPY, PRESERVE_DEST_ALPHA, PRESERVE_DEST_RGB};
    const BLEND_KEEP_ALPHA: u8 = BLEND | PRESERVE_DEST_ALPHA;
    Some(match (dst, src, op) {
        (DXT1, DXT1, COPY) | (DXTA, DXTA, COPY) => Kernel::Copy8,
        (DXT2, DXT2, COPY)
        | (DXT3, DXT3, COPY)
        | (DXT4, DXT4, COPY)
        | (DXT5, DXT5, COPY)
        | (DXTL, DXTL, COPY)
        | (DXTN, DXTN, COPY) => Kernel::Copy16,
        (DXT3, DXT3, PRESERVE_DEST_RGB) | (DXT5, DXT5, PRESERVE_DEST_RGB) => {
            Kernel::Dxt35PreserveDestRgb
        }
        (ARGB, DXT3, COPY) => Kernel::FromDxt3,
        (DXT5, ARGB, COPY) => Kernel::ToDxt5,
        (DXT5, ARGB, PRESERVE_DEST_RGB) => Kernel::ToDxt5PreserveDestRgb,
        (DXT5, DXT1, COPY) => Kernel::Dxt1To5,
        (DXT5, DXTA, PRESERVE_DEST_RGB) => Kernel::DxtaTo5PreserveDestRgb,
        (DXT5, DXTA, COPY) => Kernel::DxtaTo5,
        (DXT1, DXT1, BLEND) => Kernel::BlendDxt1,
        (DXT5, DXT5, BLEND_KEEP_ALPHA) => Kernel::BlendDxt5,
        (DXT1, DXT3, BLEND) => Kernel::BlendDxt3To1,
        (DXT1, DXT5, BLEND_KEEP_ALPHA) => Kernel::BlendDxt5To1,
        _ => return None,
    })
}

const fn reg(dst: BltFormat, src: BltFormat, op: u8) -> Registration {
    Registration {
        dst,
        src,
        op,
        kernel: kernel_for(dst, src, op),
    }
}

/// The block-format registrations `(dst, src, op)`, in the client's order.
#[rustfmt::skip]
pub const REGISTRATIONS: &[Registration] = &[
    reg(ARGB, ARGB, 0), reg(DXT1, DXT1, 0), reg(DXT2, DXT2, 0), reg(DXT3, DXT3, 0),
    reg(DXT3, DXT3, 4), reg(DXT4, DXT4, 0), reg(DXT5, DXT5, 0), reg(DXT5, DXT5, 4),
    reg(DXTA, DXTA, 0), reg(DXTL, DXTL, 0), reg(DXTN, DXTN, 0), reg(ARGB, DXT1, 0),
    reg(ARGB, DXT2, 0), reg(ARGB, DXT3, 0), reg(ARGB, DXT4, 0), reg(ARGB, DXT5, 0),
    reg(ARGB, DXTA, 0), reg(ARGB, DXTL, 0), reg(ARGB, DXTN, 0), reg(DXT1, ARGB, 0),
    reg(DXT2, ARGB, 0), reg(DXT3, ARGB, 0), reg(DXT4, ARGB, 0), reg(DXT5, ARGB, 0),
    reg(DXTA, ARGB, 0), reg(DXTL, ARGB, 0), reg(DXT3, ARGB, 4), reg(DXT5, ARGB, 4),
    reg(DXTN, ARGB, 0), reg(DXT1, ARGB, 4), reg(DXT1, ARGB, 2), reg(DXT5, DXT1, 0),
    reg(DXT1, DXT3, 0), reg(DXT3, DXT5, 0), reg(DXT1, DXT1, 4), reg(DXT3, DXTA, 4),
    reg(DXT5, DXTA, 4), reg(DXT1, DXTL, 0), reg(DXT3, DXT1, 0), reg(DXT5, DXTA, 0),
    reg(ARGB, ARGB, 1), reg(DXT1, DXT1, 1), reg(DXT1, DXT1, 3), reg(DXT2, DXT2, 1),
    reg(DXT2, DXT2, 3), reg(DXT3, DXT3, 1), reg(DXT3, DXT3, 3), reg(DXT4, DXT4, 1),
    reg(DXT4, DXT4, 3), reg(DXT5, DXT5, 1), reg(DXT5, DXT5, 3), reg(DXT5, DXT5, 5),
    reg(DXTA, DXTA, 1), reg(DXTL, DXTL, 1), reg(DXT1, ARGB, 1), reg(DXT2, ARGB, 1),
    reg(DXT3, ARGB, 1), reg(DXT4, ARGB, 1), reg(DXT5, ARGB, 1), reg(DXTA, ARGB, 1),
    reg(DXTL, ARGB, 1), reg(DXT1, ARGB, 3), reg(DXT2, ARGB, 3), reg(DXT3, ARGB, 3),
    reg(DXT4, ARGB, 3), reg(DXT5, ARGB, 3), reg(DXTA, ARGB, 3), reg(DXTL, ARGB, 3),
    reg(DXT3, DXT2, 1), reg(DXT3, DXT2, 3), reg(DXT1, DXT2, 1), reg(DXT1, DXT3, 1),
    reg(DXT1, DXT5, 3),
];

/// What the blitter lookup resolves a blit to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    /// One blitter does the whole blit.
    Direct(&'static Registration),
    /// No direct blitter: decode the source into an `ARGB 8888` temporary,
    /// then blend or encode that into the destination with the op.
    TwoPass {
        /// `(ARGB, src, 0)`.
        decode: &'static Registration,
        /// `(dst, ARGB, op)`.
        encode: &'static Registration,
    },
}

/// The registration under exactly `(dst, src, op)`, if any.
pub fn lookup(dst: BltFormat, src: BltFormat, op: u8) -> Option<&'static Registration> {
    REGISTRATIONS
        .iter()
        .find(|r| r.dst == dst && r.src == src && r.op == op)
}

/// The blitter lookup: the direct blitter for `(dst, src, op)`,
/// else the two passes through `ARGB 8888`.
///
/// `None` is the case the client rules out: a pair the table cannot route.
pub fn find_blitters(dst: BltFormat, src: BltFormat, op: u8) -> Option<Route> {
    if let Some(direct) = lookup(dst, src, op) {
        return Some(Route::Direct(direct));
    }
    let decode = lookup(BltFormat::Argb8888, src, op::COPY)?;
    let encode = lookup(dst, BltFormat::Argb8888, op)?;
    Some(Route::TwoPass { decode, encode })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::arithmetic_side_effects, reason = "test fixtures")]

    use super::copy::{Blocks, BlocksMut, CopyError};
    use super::fixtures::{CASES, Case};
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(s.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0))
            .collect()
    }

    /// 73 rows, 20 with a kernel; the self copies take the block-size copy,
    /// and a registration Eden does not implement has none.
    #[test]
    fn the_rows_carry_edens_kernel_map() {
        assert_eq!(REGISTRATIONS.len(), 73);
        assert_eq!(
            REGISTRATIONS.iter().filter(|r| r.kernel.is_some()).count(),
            20
        );
        let kernel = |d, s, o| lookup(d, s, o).and_then(|r| r.kernel);
        assert_eq!(kernel(DXT1, DXT1, op::COPY), Some(Kernel::Copy8));
        assert_eq!(kernel(DXTN, DXTN, op::COPY), Some(Kernel::Copy16));
        assert_eq!(kernel(DXT1, DXT5, 3), Some(Kernel::BlendDxt5To1));
        assert_eq!(kernel(ARGB, ARGB, op::COPY), None);
        assert!(lookup(ARGB, ARGB, op::COPY).is_some());
    }

    type KernelFn = fn(BlocksMut<'_>, Blocks<'_>, u32, u32) -> Result<(), CopyError>;

    /// Each fixture kind with its destination and source pitch (one block, or
    /// one 4x4 `ARGB` tile at pitch 16) and the kernel it runs.
    fn kinds() -> [(&'static str, usize, usize, KernelFn); 8] {
        [
            ("dxt1to5", 16, 8, copy::dxt1_to_5),
            ("blend_dxt1", 8, 8, blend_dxt1::blend_dxt1),
            ("blend_23to1", 8, 16, blend_dxt1::blend_dxt23_to_1),
            ("blend_45", 16, 16, blend_dxt45::blend_dxt45),
            ("blend_45to1", 8, 16, blend_dxt45::blend_dxt45_to_1),
            ("from_dxt3", 16, 16, blend_to_dxt::from_dxt3),
            ("to_dxt5", 16, 16, |d, s, w, h| {
                blend_to_dxt::to_dxt5(d, s, w, h, false)
            }),
            ("to_dxt5_alpha", 16, 16, |d, s, w, h| {
                blend_to_dxt::to_dxt5(d, s, w, h, true)
            }),
        ]
    }

    /// Runs `c` through its kind's kernel: the destination bytes after and
    /// the kernel's result, or `None` for a kind with no kernel.
    fn blit(c: &Case) -> Option<(Vec<u8>, Result<(), CopyError>)> {
        let (_, dst_pitch, src_pitch, kernel) = kinds().into_iter().find(|k| k.0 == c.kind)?;
        let mut dst = unhex(c.dst);
        let src = unhex(c.src);
        let run = kernel(
            BlocksMut {
                bytes: &mut dst,
                pitch: dst_pitch,
            },
            Blocks {
                bytes: &src,
                pitch: src_pitch,
            },
            c.width,
            c.height,
        );
        Some((dst, run))
    }

    /// Runs every expected case of `kind` and names each mismatch.
    fn check(kind: &str) {
        let mut seen = 0;
        let bad: Vec<String> = CASES
            .iter()
            .filter(|c| c.kind == kind)
            .filter_map(|c| {
                seen += 1;
                let Some((dst, run)) = blit(c) else {
                    return Some(format!("{}: no kernel", c.name));
                };
                let want = unhex(c.out);
                (run.is_err() || dst != want).then(|| format!("{}: got {dst:02x?} {run:?}", c.name))
            })
            .collect();
        assert!(seen > 0, "no fixtures for {kind}");
        assert!(bad.is_empty(), "{kind} mismatches:\n{}", bad.join("\n"));
    }

    /// With `EDEN_BLESS` set, rewrites `fixtures.rs` with Eden's
    /// own output for every case's inputs; otherwise does nothing.
    #[test]
    fn bless_blit_fixtures() {
        use std::fmt::Write as _;
        if std::env::var_os("EDEN_BLESS").is_none() {
            return;
        }
        let mut text = String::from(FIXTURES_HEAD);
        for c in CASES {
            let Some((dst, Ok(()))) = blit(c) else {
                panic!("{}: no kernel output to write", c.name);
            };
            let out = dst.iter().fold(String::new(), |mut s, b| {
                let _ = write!(s, "{b:02x}");
                s
            });
            let _ = write!(
                text,
                "    Case {{ kind: \"{}\", name: \"{}\", width: {}, height: {},\n        \
                 dst: \"{}\",\n        src: \"{}\",\n        out: \"{out}\" }},\n",
                c.kind, c.name, c.width, c.height, c.dst, c.src
            );
        }
        text.push_str("];\n");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/composite/blt/fixtures.rs");
        let wrote = std::fs::write(path, text);
        assert!(wrote.is_ok(), "{path}: {wrote:?}");
    }

    /// Everything in `fixtures.rs` above the first case.
    const FIXTURES_HEAD: &str = "\
//! Eden's own regression vectors for the block blitters, one 4x4 block each
//! (the partial rects excepted): the kernel, the destination and source bytes
//! before, the rect, and the destination bytes after. Rewrite them from Eden's
//! output with `EDEN_BLESS=1` and the `bless_blit_fixtures` test.

/// One expected blit.
pub(super) struct Case {
    pub(super) kind: &'static str,
    pub(super) name: &'static str,
    pub(super) dst: &'static str,
    pub(super) src: &'static str,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) out: &'static str,
}

#[rustfmt::skip]
pub(super) const CASES: &[Case] = &[
";

    #[test]
    fn dxt1_to_5_keeps_its_expected_blocks() {
        check("dxt1to5");
    }

    #[test]
    fn blend_dxt1_keeps_its_expected_blocks() {
        check("blend_dxt1");
    }

    #[test]
    fn blend_dxt23_to_1_keeps_its_expected_blocks() {
        check("blend_23to1");
    }

    #[test]
    fn blend_dxt45_keeps_its_expected_blocks() {
        check("blend_45");
    }

    #[test]
    fn blend_dxt45_to_1_keeps_its_expected_blocks() {
        check("blend_45to1");
    }

    #[test]
    fn from_dxt3_keeps_its_expected_blocks() {
        check("from_dxt3");
    }

    #[test]
    fn to_dxt5_keeps_its_expected_blocks() {
        check("to_dxt5");
        check("to_dxt5_alpha");
    }

    fn kernels(route: Option<Route>) -> Vec<Option<Kernel>> {
        match route {
            Some(Route::Direct(r)) => vec![r.kernel],
            Some(Route::TwoPass { decode, encode }) => vec![decode.kernel, encode.kernel],
            None => vec![],
        }
    }

    /// Every composite step routes to its blitter.
    #[test]
    fn composite_steps_route_to_their_blitters() {
        use Kernel as K;
        let steps: [(BltFormat, BltFormat, u8, &[K]); 11] = [
            (DXT5, DXT5, 0, &[K::Copy16]),
            (DXT5, DXTA, 4, &[K::DxtaTo5PreserveDestRgb]),
            (DXT5, DXT5, 4, &[K::Dxt35PreserveDestRgb]),
            (DXT5, DXT5, 3, &[K::BlendDxt5]),
            (DXT1, DXT1, 1, &[K::BlendDxt1]),
            (DXT1, DXT3, 1, &[K::BlendDxt3To1]),
            (DXT5, DXT1, 0, &[K::Dxt1To5]),
            (DXT5, DXT3, 0, &[K::FromDxt3, K::ToDxt5]),
            (DXT5, DXT3, 4, &[K::FromDxt3, K::ToDxt5PreserveDestRgb]),
            (DXT1, DXT5, 3, &[K::BlendDxt5To1]),
            (DXT5, DXTA, 0, &[K::DxtaTo5]),
        ];
        for (dst, src, op, want) in steps {
            let want: Vec<Option<Kernel>> = want.iter().copied().map(Some).collect();
            assert_eq!(
                kernels(find_blitters(dst, src, op)),
                want,
                "{dst:?} <- {src:?}, op {op}"
            );
        }
    }

    #[test]
    fn an_unroutable_pair_is_none() {
        // No direct DXTN <- DXT1 blend; the DXT1 decode exists, but there is
        // no (DXTN, ARGB, 1) encode for the second pass.
        assert_eq!(find_blitters(DXTN, DXT1, op::BLEND), None);
    }

    #[test]
    fn keys_are_unique() {
        for (i, a) in REGISTRATIONS.iter().enumerate() {
            for b in REGISTRATIONS.iter().skip(i + 1) {
                assert!(
                    (a.dst, a.src, a.op) != (b.dst, b.src, b.op),
                    "duplicate key {:?} <- {:?} op {}",
                    a.dst,
                    a.src,
                    a.op
                );
            }
        }
    }
}
