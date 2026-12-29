//! A translated pass's fixed-function state: what the D3D9 device sets
//! around the program. The caller resolves
//! the material's blocks (`eden_client::dx9s_material::state`) and maps the
//! D3D9 numbers in through the `from_d3d` constructors; a number outside
//! what this renderer draws is `None`, which the caller refuses.

use super::Epilogue;
use crate::mesh::{AlphaTest, Blend, FogTarget};

/// A texture coordinate's address mode (`D3DTEXTUREADDRESS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddressMode {
    /// `D3DTADDRESS_WRAP`.
    Wrap,
    /// `D3DTADDRESS_MIRROR`.
    Mirror,
    /// `D3DTADDRESS_CLAMP`.
    Clamp,
}

impl AddressMode {
    /// One `D3DTEXTUREADDRESS`, or `None` for `BORDER` / `MIRRORONCE` (no
    /// border colour is carried; no retail pass sets either).
    #[must_use]
    pub const fn from_d3d(d3d: u32) -> Option<Self> {
        Some(match d3d {
            1 => Self::Wrap,
            2 => Self::Mirror,
            3 => Self::Clamp,
            _ => return None,
        })
    }
}

/// A texel filter (`D3DTEXTUREFILTERTYPE` `POINT` / `LINEAR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filter {
    /// `D3DTEXF_POINT`.
    Point,
    /// `D3DTEXF_LINEAR`.
    Linear,
}

impl Filter {
    /// One `D3DTEXTUREFILTERTYPE`, or `None` outside `POINT` / `LINEAR`.
    #[must_use]
    pub const fn from_d3d(d3d: u32) -> Option<Self> {
        Some(match d3d {
            1 => Self::Point,
            2 => Self::Linear,
            _ => return None,
        })
    }
}

/// One sampler's states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SamplerState {
    /// U, V.
    pub address: [AddressMode; 2],
    /// Magnification.
    pub mag: Filter,
    /// Minification.
    pub min: Filter,
    /// Between mip levels; `None` = `D3DTEXF_NONE`, the base level only.
    pub mip: Option<Filter>,
    /// The client's force is armed for this sampler:
    /// anisotropic minification at the device's level with `LINEAR` mips,
    /// over `min` / `mip`, but only while it is live ([`SamplerState::filters`]).
    pub anisotropic: bool,
}

impl SamplerState {
    /// The states from `ADDRESSU` / `ADDRESSV` and `MAGFILTER` / `MINFILTER`
    /// / `MIPFILTER` as D3D9 numbers, or `None` when any is outside what
    /// [`AddressMode`] and [`Filter`] name (`MIPFILTER` may also be `NONE`).
    /// `anisotropic`: the device's force is armed for the sampler; `min` and
    /// `mip` keep the block's ([`SamplerState::filters`] applies the force).
    #[must_use]
    pub const fn from_d3d(address: [u32; 2], filter: [u32; 3], anisotropic: bool) -> Option<Self> {
        /// `D3DTEXF_NONE`.
        const NONE: u32 = 0;
        let [u, v] = address;
        let [mag, min, mip] = filter;
        let (Some(u), Some(v), Some(mag), Some(min)) = (
            AddressMode::from_d3d(u),
            AddressMode::from_d3d(v),
            Filter::from_d3d(mag),
            Filter::from_d3d(min),
        ) else {
            return None;
        };
        let mip = if mip == NONE {
            None
        } else {
            match Filter::from_d3d(mip) {
                Some(f) => Some(f),
                None => return None,
            }
        };
        Some(Self {
            address: [u, v],
            mag,
            min,
            mip,
            anisotropic,
        })
    }
}

impl SamplerState {
    /// The min and mip filters the sampler is made
    /// with. While the force is armed and `forced` (it is live: "Use best
    /// texture filtering" on and a device level) it writes `LINEAR` / `LINEAR`
    /// over the block's. Otherwise the block's own filters stand.
    #[must_use]
    pub const fn filters(self, forced: bool) -> (Filter, Option<Filter>) {
        if forced && self.anisotropic {
            (Filter::Linear, Some(Filter::Linear))
        } else {
            (self.min, self.mip)
        }
    }
}

/// What the device sets around a translated pass.
#[derive(Debug, Clone, PartialEq)]
pub struct PassState {
    /// The framebuffer blend; `None` = `ALPHABLENDENABLE` off.
    pub blend: Option<Blend>,
    /// The alpha test on the program's output alpha; `None` = off.
    pub alpha_test: Option<AlphaTest>,
    /// What the pass fogs toward (`FOGCOLOR`, with fog on).
    pub fog: FogTarget,
    /// Sampler `s#`'s states.
    pub samplers: Vec<SamplerState>,
}

impl PassState {
    /// The steps after the program this state asks for — what the pass's
    /// module must be translated with ([`super::Options::epilogue`]). The fog
    /// is always on: `FOGENABLE` is the draw's, not the pass's, and a map without haze fogs nothing through its `fog_params`.
    #[must_use]
    pub const fn epilogue(&self) -> Epilogue {
        Epilogue {
            alpha_test: self.alpha_test,
            fog: Some(self.fog),
        }
    }
}
