//! Anisotropic texture filtering: the client forces the device's level onto
//! every world-texture sampler.
//!
//! The client derives a level from what the device can do: `16`, `8`, `4` or
//! none. With a level, it forces anisotropic / linear filtering at that level
//! on every sampler of a pass, **unless** the material authors a `POINT` min
//! filter, a mip filter below `LINEAR`, or more anisotropy than the level. Eden
//! reads no per-material sampler states yet, so the exception never fires here.
//!
//! On D3D9 every client sampler that touches world geometry runs `maxAnisotropy
//! = 16` — model albedo and the terrain/clamped sampler alike. Eden's foam
//! takes the device level like every other world sampler.
//!
//! Assumed: the client's levels are those the device can do. Eden asks Vulkan's
//! `maxSamplerAnisotropy` and takes the largest of the client's levels that
//! fits it.
//!
//! **Not a portability capability.** `samplerAnisotropy` is a core Vulkan 1.0
//! optional feature, not one of `VkPhysicalDevicePortabilitySubsetFeaturesKHR`'s
//! fifteen, so [`crate::CapabilityProfile`] does not carry it. It is asked per
//! device, like `RenderDevice::can_generate_rgba8_mipmaps`, and a device
//! without it degrades to trilinear — which is also what the client does when
//! the device has none of the levels.
//!
//! **The gate**: the client forces the level only while the Options window's "Use best
//! texture filtering" is on. Eden reads it through the [`TEX_FILTER_SWITCH`] switch,
//! off only for `0` (no Options window: on, as before). A change reaches the samplers
//! made after it — at the next map load for the world's; the client's applies at the
//! next pass.

/// The client's forced levels, best first
const CLIENT_LEVELS: [f32; 3] = [16.0, 8.0, 4.0];

/// "Use best texture filtering" (`crate::switches`): the Options window sets
/// it; the environment variable overrides it for a run.
pub const TEX_FILTER_SWITCH: &str = "EDEN_TEX_FILTER";

/// Whether [`TEX_FILTER_SWITCH`] lets the client's level be forced.
pub(crate) fn best_filtering() -> bool {
    crate::switches::on(TEX_FILTER_SWITCH)
}

/// The request a stage's texFlags bit `0x2000` makes
/// (`MAXANISOTROPY` 4).
pub(crate) const STAGE_ANISOTROPY: f32 = 4.0;

/// One stage's filters as the client sets them, before the forced level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StageFilters {
    /// MINFILTER `3` ANISOTROPIC (with MAXANISOTROPY [`STAGE_ANISOTROPY`]),
    /// else `2` LINEAR. MAGFILTER is always `2` LINEAR.
    pub(crate) anisotropic: bool,
    /// MIPFILTER `2` LINEAR, else `1` POINT.
    pub(crate) mip_linear: bool,
    /// MIPMAPLODBIAS: `-0.5` (bit `0x8000`), `+0.5` (bit `0x4000`), else 0.
    pub(crate) lod_bias: f32,
}

/// [`StageFilters`] for texFlags `tex_flags` with
/// "Use best texture filtering" `best` and the client setting `linear_mips`:
/// - anisotropic: bit `0x2000`, or `best` (an op `0x17` stage excepted;
///   none reaches here);
/// - mip: with `linear_mips` unset, POINT when bit `0x10000`, or when bit `0x20000`
///   is clear and not `best`; otherwise LINEAR. With `linear_mips` set, LINEAR
///   unless bit `0x10000`;
/// - LOD bias by bits `0x8000` / `0x4000` (`0x8000` wins).
#[must_use]
pub(crate) fn stage_filters(tex_flags: u32, best: bool, linear_mips: bool) -> StageFilters {
    let point_mip = if linear_mips {
        tex_flags & 0x1_0000 != 0
    } else {
        tex_flags & 0x1_0000 != 0 || (tex_flags & 0x2_0000 == 0 && !best)
    };
    let lod_bias = if tex_flags & 0x8000 != 0 {
        -0.5
    } else if tex_flags & 0x4000 != 0 {
        0.5
    } else {
        0.0
    };
    StageFilters {
        anisotropic: tex_flags & 0x2000 != 0 || best,
        mip_linear: !point_mip,
        lod_bias,
    }
}

/// The anisotropy a stage ends with on a device whose
/// forced level is `device_level`: every sampler is raised to it while `best`
/// (unless the stage authored POINT mips; anisotropy is then still its own), else
/// the stage's own request, capped by the device.
#[must_use]
pub(crate) fn pass_level(stage: StageFilters, best: bool, device_level: f32) -> Option<f32> {
    if best && stage.mip_linear {
        return Some(device_level);
    }
    stage
        .anisotropic
        .then(|| STAGE_ANISOTROPY.min(device_level))
}

/// `linear_mips` as Eden uses it for every world sampler: set, so a stage's mip
/// filter is LINEAR unless it carries `0x10000`. Unset, a plain stage would
/// take POINT mips with "Use best texture filtering" off. With it on, both
/// readings give the same filter.
const LINEAR_MIPS_SETTING: bool = true;

/// One world stage's sampling, from its texFlags and
/// the option (`stage_sampling`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageSampling {
    /// The anisotropy level, or `None` (MINFILTER LINEAR).
    pub anisotropy: Option<f32>,
    /// MIPFILTER LINEAR, else POINT.
    pub mip_linear: bool,
    /// MIPMAPLODBIAS. The mesh pass adds it in the shader, per stage
    /// (`texture(.., bias)`). A sampler's own `mip_lod_bias` stays 0: a
    /// nonzero one needs the portability capability `samplerMipLodBias`
    /// (`texture.rs`).
    pub lod_bias: f32,
}

impl StageSampling {
    /// Linear, linear mips, no anisotropy, no bias: a stage without sampler
    /// bits while "Use best texture filtering" is off.
    pub const LINEAR: Self = Self {
        anisotropy: None,
        mip_linear: true,
        lod_bias: 0.0,
    };

    /// The Vulkan mip filter.
    #[must_use]
    pub const fn mipmap_mode(self) -> vulkano::image::sampler::SamplerMipmapMode {
        if self.mip_linear {
            vulkano::image::sampler::SamplerMipmapMode::Linear
        } else {
            vulkano::image::sampler::SamplerMipmapMode::Nearest
        }
    }
}

/// **The one rule for every world sampler** (terrain,
/// props, mesh, water, sky, shore), from the stage's texFlags `tex_flags`,
/// "Use best texture filtering" `best` and the device's forced level
/// `device_level` (`None`: no anisotropy on this device):
/// - best on: every sampler at the device level with LINEAR mips, unless
///   the stage authored POINT mips (`0x10000`);
/// - best off: no raise. MIN LINEAR unless `0x2000` (ANISOTROPIC 4, within
///   the device's level);
/// - LOD bias from `0x8000` / `0x4000`, either way;
/// - the mip filter as [`LINEAR_MIPS_SETTING`] says (LINEAR unless `0x10000`).
#[must_use]
pub(crate) fn stage_sampling(
    tex_flags: u32,
    best: bool,
    device_level: Option<f32>,
) -> StageSampling {
    let stage = stage_filters(tex_flags, best, LINEAR_MIPS_SETTING);
    StageSampling {
        anisotropy: device_level.and_then(|level| pass_level(stage, best, level)),
        mip_linear: stage.mip_linear,
        lod_bias: stage.lod_bias,
    }
}

/// The anisotropy level the client would force on a device that offers
/// `feature` with limit `device_max`, or `None` for plain trilinear.
pub(crate) fn client_level(feature: bool, device_max: f32) -> Option<f32> {
    if !feature {
        return None;
    }
    CLIENT_LEVELS.into_iter().find(|&level| level <= device_max)
}

#[cfg(test)]
mod tests {
    use super::client_level;

    /// **The stage filters follow the client's table** for "Use best texture
    /// filtering" on and off: on, every stage is anisotropic at the device
    /// level with linear mips unless it authors POINT mips; off, a plain stage
    /// is linear with POINT mips (`linear_mips` unset), the shore's `0x2900` keeps
    /// its own anisotropy 4, bit `0x20000` asks for linear mips, and the
    /// LOD-bias bits give ∓0.5.
    ///
    /// Fails with trilinear at the device level or none, whatever the texFlags.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact table values")]
    fn the_stage_filters_follow_the_clients_table() {
        use super::{pass_level, stage_filters};
        let row = |flags: u32, best: bool| {
            let s = stage_filters(flags, best, false);
            (
                s.anisotropic,
                s.mip_linear,
                s.lod_bias,
                pass_level(s, best, 16.0),
            )
        };
        assert_eq!(row(0, true), (true, true, 0.0, Some(16.0)));
        assert_eq!(row(0x2900, true), (true, true, 0.0, Some(16.0)));
        assert_eq!(
            row(0x1_0000, true),
            (true, false, 0.0, Some(4.0)),
            "authored POINT"
        );
        assert_eq!(row(0, false), (false, false, 0.0, None));
        assert_eq!(
            row(0x2900, false),
            (true, false, 0.0, Some(4.0)),
            "the shore off"
        );
        assert_eq!(row(0x2_0000, false), (false, true, 0.0, None));
        assert_eq!(row(0x8000, false).2, -0.5);
        assert_eq!(row(0x4000, false).2, 0.5);
        assert_eq!(row(0xC000, false).2, -0.5, "0x8000 wins");
        let s = stage_filters(0, false, true);
        assert!(s.mip_linear, "with linear_mips set, LINEAR unless 0x10000");
        assert_eq!(
            pass_level(stage_filters(0x2000, false, false), false, 2.0),
            Some(2.0)
        );
    }

    /// A limit above the client's top level still forces 16, never more; below
    /// the lowest level or without the feature the filter is trilinear.
    #[test]
    fn the_forced_level_is_the_highest_client_level_within_the_limit() {
        for (feature, limit, want) in [
            (true, 16.0, Some(16.0)),
            (true, 64.0, Some(16.0)),
            (true, 12.0, Some(8.0)),
            (true, 8.0, Some(8.0)),
            (true, 7.9, Some(4.0)),
            (true, 4.0, Some(4.0)),
            (true, 2.0, None),
            (true, 1.0, None),
            (false, 16.0, None),
        ] {
            let got = client_level(feature, limit);
            assert_eq!(got, want, "feature {feature}, limit {limit}");
        }
    }
}
