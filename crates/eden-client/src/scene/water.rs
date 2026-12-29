//! The character-select backdrop's water: Chapters 2 and 3 create a
//! water surface and update it every frame with a `WaterParam` of their own.
//! Chapters 1 and 4 have none.
//!
//! # What the client does
//!
//! - **On load**, the chapter 2 and chapter 3 environments create the water
//!   and set its pattern texture ([`PATTERN_FILE`]), its perturb texture
//!   ([`PERTURB_FILE`]) and its reflect quality ([`REFLECT_QUALITY`]).
//! - **Every frame**, each copies the default block ([`DEFAULT_PARAM`]),
//!   overrides eleven fields ([`ch2_param`], [`ch3_param`]) and hands it to
//!   the map water update with the eye, a light direction and a light colour
//!   ([`LIGHT_BGR`]); when the update says so, the reflection is drawn from
//!   the mirrored frustum.
//!
//! Both chapters draw the Fresnel-and-glitter material (a positive Fresnel
//! and a non-zero specular), a still plane at the base height (no bob), on
//! the default disc. The light direction and colour feed only the glitter
//! pass, which `eden_render::water` does not draw; they are not carried.

use eden_assets::map::sky::WaterRecord;
use eden_store::AssetSource;

use crate::map_content::water::{MapWater, water_texture};

/// The pattern texture both chapters set (two-unit file name
/// `[0x5e9c, 0x0102]`).
pub const PATTERN_FILE: u32 = 154_525;
/// The perturbation texture both chapters set (two-unit file name
/// `[0x685b, 0x0102]`).
pub const PERTURB_FILE: u32 = 157_020;
/// The reflect quality both chapters set.
pub const REFLECT_QUALITY: u32 = 1;
/// The light colour both chapters pass to the water, `B, G, R`.
pub const LIGHT_BGR: [u8; 3] = [152, 255, 255];

/// The default block every chapter's water starts from, field by field.
pub const DEFAULT_PARAM: WaterParam = WaterParam {
    base_height: f32::from_bits(0x0000_0000),
    radius: f32::from_bits(0x46db_5000),
    bob_amplitude: f32::from_bits(0x3f80_0000),
    perturb_uv_scale: f32::from_bits(0x3f80_0000),
    bump_env_scale: f32::from_bits(0x3f80_0000),
    perturb_scroll_speed: f32::from_bits(0x3f80_0000),
    pattern_uv_scale: f32::from_bits(0x3f80_0000),
    pattern_scroll_speed: f32::from_bits(0x3f80_0000),
    fresnel_const: f32::from_bits(0x3f00_0000),
    specular_intensity: f32::from_bits(0x0000_0000),
    glitter_width: f32::from_bits(0x3f00_0000),
    flow: [f32::from_bits(0x3f35_04f7), f32::from_bits(0x3f35_04f7)],
    absorption_bgra: [208, 176, 128, 192],
    pattern_bgra: [128, 128, 128, 96],
};

/// What one chapter changes in [`DEFAULT_PARAM`]: base height and bob
/// amplitude go to 0, these fields take the stated values.
struct Overrides {
    /// The eight values from perturb uv scale to glitter width, as `f32` bits.
    words: [u32; 8],
    /// The absorption colour's alpha.
    absorption_alpha: u8,
    /// The pattern colour's alpha.
    pattern_alpha: u8,
}

/// Chapter 2's overrides.
const CH2: Overrides = Overrides {
    words: [
        0x4082_b0d1, // perturb uv scale
        0x3fd8_51ec, // bump-env scale
        0x3fb4_6784, // perturb speed
        0x3f4d_847f, // pattern uv scale
        0x3f4d_847f, // pattern speed
        0x3c23_d70a, // fresnel
        0x3e99_999a, // specular
        0x3f7e_34ca, // glitter width
    ],
    absorption_alpha: 255,
    pattern_alpha: 30,
};

/// Chapter 3's overrides.
const CH3: Overrides = Overrides {
    words: [
        0x3fe1_816b, // perturb uv scale
        0x3f3c_9acc, // bump-env scale
        0x3f4d_013b, // perturb speed
        0x3f23_7dd8, // pattern uv scale
        0x3f80_0000, // pattern speed
        0x3dcd_013b, // fresnel
        0x3e99_999a, // specular
        0x3f7e_34ca, // glitter width
    ],
    absorption_alpha: 219,
    pattern_alpha: 22,
};

/// [`DEFAULT_PARAM`] with `o` applied.
fn with_overrides(o: &Overrides) -> WaterParam {
    let [
        uv,
        bump,
        perturb,
        pattern_uv,
        pattern,
        fresnel,
        specular,
        glitter,
    ] = o.words.map(f32::from_bits);
    let mut p = DEFAULT_PARAM;
    p.base_height = 0.0;
    p.bob_amplitude = 0.0;
    p.perturb_uv_scale = uv;
    p.bump_env_scale = bump;
    p.perturb_scroll_speed = perturb;
    p.pattern_uv_scale = pattern_uv;
    p.pattern_scroll_speed = pattern;
    p.fresnel_const = fresnel;
    p.specular_intensity = specular;
    p.glitter_width = glitter;
    p.absorption_bgra[3] = o.absorption_alpha;
    p.pattern_bgra[3] = o.pattern_alpha;
    p
}

/// One chapter's water block: the default block with the chapter's overrides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterParam {
    /// Base height.
    pub base_height: f32,
    /// The disc's radius.
    pub radius: f32,
    /// Bob amplitude.
    pub bob_amplitude: f32,
    /// Perturbation UV scale.
    pub perturb_uv_scale: f32,
    /// Bump environment scale.
    pub bump_env_scale: f32,
    /// Perturbation scroll speed.
    pub perturb_scroll_speed: f32,
    /// Pattern UV scale.
    pub pattern_uv_scale: f32,
    /// Pattern scroll speed.
    pub pattern_scroll_speed: f32,
    /// Fresnel constant.
    pub fresnel_const: f32,
    /// Specular intensity.
    pub specular_intensity: f32,
    /// Glitter width.
    pub glitter_width: f32,
    /// Flow direction.
    pub flow: [f32; 2],
    /// Absorption colour: B, G, R, A.
    pub absorption_bgra: [u8; 4],
    /// Pattern colour: B, G, R, A.
    pub pattern_bgra: [u8; 4],
}

impl WaterParam {
    /// The default block ([`DEFAULT_PARAM`]).
    #[must_use]
    pub const fn default_param() -> Self {
        DEFAULT_PARAM
    }

    /// The map water record this block is, so the pregame's water takes the
    /// map's own path ([`MapWater::new`]): the technique, the colours' byte
    /// order, the draw gates.
    #[must_use]
    pub const fn record(self) -> WaterRecord {
        WaterRecord {
            mode: 0,
            flags: 0,
            base_height: self.base_height,
            bob_amplitude: self.bob_amplitude,
            perturb_uv_scale: self.perturb_uv_scale,
            bump_env_scale: self.bump_env_scale,
            perturb_scroll_speed: self.perturb_scroll_speed,
            pattern_uv_scale: self.pattern_uv_scale,
            pattern_scroll_speed: self.pattern_scroll_speed,
            fresnel_const: self.fresnel_const,
            specular_intensity: self.specular_intensity,
            glitter_width: self.glitter_width,
            absorption_bgra: self.absorption_bgra,
            pattern_bgra: self.pattern_bgra,
            pattern_texture: None,
            perturb_texture: None,
        }
    }
}

/// Chapter 2's per-frame block.
#[must_use]
pub fn ch2_param() -> WaterParam {
    with_overrides(&CH2)
}

/// Chapter 3's per-frame block.
#[must_use]
pub fn ch3_param() -> WaterParam {
    with_overrides(&CH3)
}

/// The chapter's water block: `chapter_pref` 1 (Chapter 2) and 2 (Chapter
/// 3); `None` for the chapters that create no water.
#[must_use]
pub fn chapter_param(chapter_pref: u32) -> Option<WaterParam> {
    match chapter_pref {
        1 => Some(ch2_param()),
        2 => Some(ch3_param()),
        _ => None,
    }
}

/// A chapter's water, ready for the renderer: the map's [`MapWater`] built
/// from the chapter's block (its flow the block's, its textures
/// [`PATTERN_FILE`] and [`PERTURB_FILE`] when they decode) and the disc's
/// radius.
#[derive(Clone, Debug, PartialEq)]
pub struct PregameWater {
    /// The surface's scalars, colours and textures.
    pub water: MapWater,
    /// The disc's radius.
    pub radius: f32,
}

/// Chapter `chapter_pref`'s water, its textures read from `source`; `None`
/// for a chapter without one.
#[must_use]
pub fn pregame_water(source: &dyn AssetSource, chapter_pref: u32) -> Option<PregameWater> {
    let param = chapter_param(chapter_pref)?;
    let mut water = MapWater::new(param.record(), None)?;
    water.flow = param.flow;
    water.pattern_texture = water_texture(source, PATTERN_FILE);
    water.perturb_texture = water_texture(source, PERTURB_FILE);
    Some(PregameWater {
        water,
        radius: param.radius,
    })
}

#[cfg(test)]
mod tests {
    use eden_assets::map::sky::WaterTechnique;

    use super::{WaterParam, ch2_param, ch3_param, chapter_param};
    use crate::map_content::water::MapWater;

    /// Chapters 2 and 3 draw the client's Fresnel-and-glitter material, a
    /// still plane at z 0 on the default disc, their alphas overridden;
    /// Chapters 1 and 4 have no water; a chapter keeps the default's radius,
    /// flow and colour bytes. Fixture: values.
    #[test]
    fn chapters_two_and_three_have_still_fresnel_water_and_one_and_four_none() {
        let d = WaterParam::default_param();
        for (pref, param, alphas) in [(1, ch2_param(), (255, 30)), (2, ch3_param(), (219, 22))] {
            assert_eq!(chapter_param(pref), Some(param));
            assert_eq!((param.absorption_bgra[3], param.pattern_bgra[3]), alphas);
            assert_eq!(param.radius, 28_072.0);
            assert_eq!((param.radius, param.flow), (d.radius, d.flow));
            assert_eq!(param.absorption_bgra[..3], d.absorption_bgra[..3]);
            assert_eq!(param.pattern_bgra[..3], d.pattern_bgra[..3]);
            let water = MapWater::new(param.record(), None).expect("drawn");
            assert_eq!(water.technique, WaterTechnique::FresnelGlitter);
            assert_eq!((water.base_height, water.bob_amplitude), (0.0, 0.0));
            assert!(water.reflected, "the reflection gate is open");
            // RGBA from the record's BGRA.
            assert_eq!(water.absorption[0], 128.0 / 255.0);
        }
        assert!((ch2_param().perturb_uv_scale - 4.084_084).abs() < 1e-5);
        assert!((ch3_param().fresnel_const - 0.1001).abs() < 1e-6);
        assert_eq!(chapter_param(0), None);
        assert_eq!(chapter_param(3), None);
    }
}
