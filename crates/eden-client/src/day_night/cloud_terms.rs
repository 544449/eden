//! What the clouds of the day's sky are drawn from.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp` (MIT):
//! `BuildSkyConstants`, the numbers that `applyClouds` reads.

use super::climate::{rgb, sky_palette};
use super::settings::DaySettings;
use super::smoothstep;
use super::state::{CLOUD_PROJECTION, DayState};
use crate::lerp::{lerp, lerp3};

/// The numbers of the clouds' shader, row by row as it takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudTerms {
    /// The offset of the pattern, its scale, the bend at the horizon.
    pub drift: [f32; 4],
    /// Turns and stretches the pattern: a 2x2 matrix by rows.
    pub frame: [f32; 4],
    /// Cumulus, cirrus, the opacity, the added brightness.
    pub families: [f32; 4],
    /// Stratus, altocumulus, lenticular, cumulonimbus.
    pub variants: [f32; 4],
    /// Cutoff, inverse width, thickness, altostratus.
    pub shape: [f32; 4],
    /// Cloud cover, the region's share, how directional the light is, the
    /// painted light.
    pub amounts: [f32; 4],
    /// The underside's colour, the brightness.
    pub base: [f32; 4],
    /// The region's dusk, the thin clouds' strength.
    pub dusk: [f32; 4],
    /// The region's night horizon, its glow.
    pub rim: [f32; 4],
    /// The sun's or the moon's colour; the fourth is not read.
    pub source: [f32; 4],
}

impl CloudTerms {
    /// The clouds of `state`.
    #[must_use]
    pub fn new(settings: &DaySettings, state: &DayState) -> Self {
        let palette = sky_palette(state.profile, state.map_id);
        let warmth = (state.dawn + state.dusk).clamp(0.0, 1.0);
        let overcast = state.cloud_cover;
        let style = settings.style_strength;
        let directional = 1.0 - smoothstep(0.0, 0.1, style) * (1.0 - state.light_visibility);
        let [
            cumulus,
            cirrus,
            stratus,
            altocumulus,
            lenticular,
            cumulonimbus,
            altostratus,
        ] = state.cloud_families;

        let shaded = lerp3([0.455, 0.559, 0.714], [0.254, 0.218, 0.397], warmth);
        let own = rgb(palette.cloud_base).map(|v| v * (1.0 - 0.425 * warmth));
        let sun = lerp3([1.0, 0.96, 0.78], [1.0, 0.55, 0.24], warmth);
        let row = |[r, g, b]: [f32; 3], w| [r, g, b, w];
        let [x, y] = state.cloud_offset;
        Self {
            drift: [x, y, state.cloud_scale, CLOUD_PROJECTION],
            frame: state.cloud_frame,
            families: [cumulus, cirrus, state.cloud_opacity, state.cloud_light],
            variants: [stratus, altocumulus, lenticular, cumulonimbus],
            shape: [
                state.cloud_cutoff,
                state.cloud_inverse_width,
                state.cloud_thickness,
                altostratus,
            ],
            amounts: [
                overcast,
                state.sky_style,
                directional,
                style * (1.0 - 0.64 * overcast),
            ],
            base: row(
                lerp3(shaded, own, state.sky_style * 0.74),
                lerp(1.0, 0.735, overcast * overcast),
            ),
            dusk: row(rgb(palette.sunset), palette.cirrus),
            rim: row(rgb(palette.night_rim), palette.low_glow),
            source: row(lerp3(sun, [0.73, 0.85, 1.0], state.night), 0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_night::climate::map_profile;

    fn evening() -> DayState {
        DayState {
            map_id: 449,
            profile: map_profile(449),
            dawn: 0.1,
            day: 0.3,
            dusk: 0.6,
            light_visibility: 0.8,
            cloud_cover: 0.55,
            cloud_families: [0.4, 0.1, 0.11, 0.12, 0.13, 0.14, 0.15],
            cloud_cutoff: 0.42,
            cloud_inverse_width: 4.0,
            cloud_thickness: 0.8,
            cloud_opacity: 0.95,
            cloud_light: 0.05,
            cloud_scale: 1.1,
            cloud_offset: [3.25, -1.5],
            cloud_frame: [0.8, -0.6, 0.72, 0.96],
            climate_mix: 0.3,
            sky_style: 0.7,
            ..DayState::default()
        }
    }

    fn assert_rows(terms: &CloudTerms, want: [[f32; 4]; 10]) {
        let got = [
            terms.drift,
            terms.frame,
            terms.families,
            terms.variants,
            terms.shape,
            terms.amounts,
            terms.base,
            terms.dusk,
            terms.rim,
            terms.source,
        ];
        for (got, want) in got.iter().zip(&want) {
            let near = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 2e-6);
            assert!(near, "{got:?} {want:?}");
        }
    }

    /// The colours were printed by the source's own code.
    ///
    /// Fails when the cloud base's .425 is changed or two families are swapped.
    #[test]
    fn the_clouds_numbers_are_gwtoolboxs() {
        let settings = DaySettings::default();
        assert_rows(
            &CloudTerms::new(&settings, &evening()),
            [
                [3.25, -1.5, 1.1, 0.245],
                [0.8, -0.6, 0.72, 0.96],
                [0.4, 0.1, 0.95, 0.05],
                [0.11, 0.12, 0.13, 0.14],
                [0.42, 4.0, 0.8, 0.15],
                [0.55, 0.7, 0.8, 0.5508],
                [0.312_748, 0.341_326_7, 0.489_778_1, 0.919_837_5],
                [1.0, 0.6, 0.345_098, 1.18],
                [0.145_098, 0.317_647, 0.517_647, 0.1],
                [1.0, 0.673, 0.402, 0.0],
            ],
        );

        let night = DayState {
            map_id: 638,
            profile: map_profile(638),
            dawn: 0.0,
            day: 0.0,
            dusk: 0.2,
            night: 0.8,
            light_visibility: 0.6,
            cloud_cover: 0.3,
            sky_style: 0.88,
            ..evening()
        };
        assert_rows(
            &CloudTerms::new(&settings, &night),
            [
                [3.25, -1.5, 1.1, 0.245],
                [0.8, -0.6, 0.72, 0.96],
                [0.4, 0.1, 0.95, 0.05],
                [0.11, 0.12, 0.13, 0.14],
                [0.42, 4.0, 0.8, 0.15],
                [0.3, 0.88, 0.6, 0.6868],
                [0.336_288_3, 0.439_906_8, 0.533_031_6, 0.976_15],
                [1.0, 0.572_549, 0.462_745, 0.65],
                [0.070_588_2, 0.313_725_5, 0.286_274_5, 0.12],
                [0.784, 0.855_6, 0.934_4, 0.0],
            ],
        );

        // A weak painted light leaves the clouds some of their direction.
        let faint = DaySettings {
            style_strength: 0.05,
            ..settings
        };
        let covered = DayState {
            light_visibility: 0.0,
            ..night
        };
        let [_, _, directional, _] = CloudTerms::new(&faint, &covered).amounts;
        assert!((directional - 0.5).abs() < 1e-6, "{directional}");
    }
}
