//! A draw's material state, resolved by the caller: blend, depth rule, queue
//! band and alpha test.

/// A framebuffer blend equation: one factor pair, applied to all four
/// channels.
///
/// **`BlendOp` is not a field, because the client only ever uses `ADD`.** Nor is
/// there a separate alpha factor pair: D3D9's one pair applies to all four
/// channels, and Vulkan reproduces it by writing the same factor into both slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Blend {
    /// The source factor.
    pub src: BlendFactor,
    /// The destination factor.
    pub dst: BlendFactor,
}

/// The blend factors the game's 24-row table can name: `eden-d3d9`'s, the same
/// type `eden-assets`' blend table decodes into (this crate
/// had its own copy, mapped through `D3DBLEND` integers).
pub use eden_d3d9::BlendFactor;

impl Blend {
    /// The equation from two `D3DBLEND` integers — the form
    /// `eden_assets::material::BlendRow` hands over as plain numbers.
    ///
    /// `None` when either is not one of the eight values the game's 24-row table
    /// can name, which then draws unblended rather than with a nearby factor.
    #[must_use]
    pub const fn from_d3d(src: u32, dst: u32) -> Option<Self> {
        match (BlendFactor::from_d3d(src), BlendFactor::from_d3d(dst)) {
            (Some(src), Some(dst)) => Some(Self { src, dst }),
            _ => None,
        }
    }

    /// `ONE / ZERO`: the source replaces the destination, so the framebuffer
    /// result is the unblended one. The game's alpha-test rows 1, 2, 17 and 18 carry
    /// it: a cut-out, opaque where it survives the test, and
    /// a sun-shadow caster like any opaque part.
    #[must_use]
    pub const fn is_identity(self) -> bool {
        matches!((self.src, self.dst), (BlendFactor::One, BlendFactor::Zero))
    }

    /// Leaves the colour as it is: a draw with it writes depth only.
    pub(crate) const DEPTH_ONLY: Self = Self {
        src: BlendFactor::Zero,
        dst: BlendFactor::One,
    };

    /// An OVER row, which the OIT pair can take: `SRCALPHA/INVSRCALPHA` or
    /// premultiplied `ONE/INVSRCALPHA`.
    pub(crate) const fn is_over(self) -> bool {
        matches!(
            (self.src, self.dst),
            (
                BlendFactor::SrcAlpha | BlendFactor::One,
                BlendFactor::InvSrcAlpha
            )
        )
    }
}

/// A draw's depth state: the game's per-draw rule,
/// resolved by the caller.
///
/// **In the pipeline key**, like [`Blend`]: depth test, write and compare are
/// baked pipeline state here, not dynamic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DepthRule {
    /// `ZENABLE`. Off means no depth test and no write.
    pub test: bool,
    /// `ZWRITEENABLE`. Off for a translucent shader that is not the mixed-op
    /// kind, so a card drawn over another does not occlude later ones.
    pub write: bool,
    /// `ZFUNC`.
    pub func: DepthFunc,
}

/// The two depth comparisons the game's rule produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DepthFunc {
    /// `D3DCMP_LESSEQUAL`: every pass-0 draw of a model material.
    LessOrEqual,
    /// `D3DCMP_EQUAL`: later passes of a multi-pass material,
    /// and material flag `4`, which no model file can set.
    Equal,
}

impl DepthRule {
    /// Test and write, `LESSEQUAL`: an opaque shader at pass 0, and what every
    /// draw got before the rule existed.
    pub const OPAQUE: Self = Self {
        test: true,
        write: true,
        func: DepthFunc::LessOrEqual,
    };
}

/// The render-queue bucket a draw sorts into: the draw sort order, 1 to 16.
///
/// 17
/// buckets indexed by the band and drawn in band order; nothing sorts across
/// buckets. **It decides order only, never render state.** Per bucket, bands 1
/// to 3 are the opaque group (front-to-back per group, `scene::record`'s
/// `queue_order`; the bindless packer then groups by state, keeping that order
/// inside a group), bands 4 to 11, 15 and 16 are
/// painter-sorted back to front by view distance, 12 to 14 are sorted by state
/// only. Frame order: {1, 2, 3}, then {4 .. 15}, then {16}.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DrawBand(u8);

impl DrawBand {
    /// The opaque clamp target and every binary (`.amat`) material's band.
    pub const OPAQUE: Self = Self(2);

    /// A stored band, `1..=16`. `0` (the default) is resolved away before a
    /// band is ever stored, so it is refused here.
    #[must_use]
    pub const fn new(band: u8) -> Option<Self> {
        if band >= 1 && band <= 16 {
            Some(Self(band))
        } else {
            None
        }
    }

    /// The band number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The frame phase: 0 = opaque {1, 2, 3}, 1 = {4 .. 15}, 2 = {16}.
    #[must_use]
    pub const fn phase(self) -> u8 {
        match self.0 {
            1..=3 => 0,
            16 => 2,
            _ => 1,
        }
    }

    /// Whether the client painter-sorts this bucket back to front.
    #[must_use]
    pub const fn sorted_by_distance(self) -> bool {
        matches!(self.0, 4..=11 | 15 | 16)
    }

    /// Whether this bucket is the opaque group, sorted front to back.
    #[must_use]
    pub const fn front_to_back(self) -> bool {
        matches!(self.0, 1..=3)
    }
}

/// An alpha test lowered into the fragment shader.
///
/// Only two comparisons are reachable from the client's ladder, so this is a
/// boolean rather than a `CompareOp`: a wider type would invite a third case
/// that the ladder cannot produce.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlphaTest {
    /// `true` keeps `alpha >= reference`; `false` keeps `alpha <= reference`.
    pub greater_equal: bool,
    /// The reference, **normalised to `0.0..=1.0`** — the caller divides the
    /// client's `0..=255` `ALPHAREF` by 255.
    pub reference: f32,
}
