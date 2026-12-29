//! The zone-selected sky textures and the zone-blended sun.
//!
//! The client draws up to two skies at once: of each environment volume's sky (or
//! the defaults') at its weight, it keeps the two heaviest, rebuilds the materials
//! when that pair changes and uploads the first one's weight; it rebuilds the sun
//! sprite when the blended sun size or texture changes.
//! `eden_client::map_content::sky::SkyBlend` carries the selection and the sun; this
//! module uploads every sky's textures once at load and re-binds on change.

use eden_client::map_content::sky::{MapSky, SkyBlend, SkySource};

use eden_mapdraw::map_surface::MapSurface;
use eden_mapdraw::map_surface::select_of;

/// What [`apply`] last handed the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Applied {
    /// The selected skies, heaviest first.
    skies: Option<[Option<SkySource>; 2]>,
    /// The sun's half-extent bits and texture source.
    sun: Option<(u32, SkySource)>,
}

impl Applied {
    /// Nothing applied: the next [`apply`] binds both.
    pub const NONE: Self = Self {
        skies: None,
        sun: None,
    };
}

/// The selection `blend` names, as sources (heaviest first).
const fn sources(blend: &SkyBlend) -> [Option<SkySource>; 2] {
    let [a, b] = blend.skies;
    [
        match a {
            Some((s, _)) => Some(s),
            None => None,
        },
        match b {
            Some((s, _)) => Some(s),
            None => None,
        },
    ]
}

/// Re-binds the skies and the sun when `blend`'s differ from `applied`'s,
/// and returns the first sky's weight for the frame
/// (`SkyFrame::sky_weight`; 1 with one sky). A renderer error is logged and
/// the frame keeps the last binding.
pub fn apply(
    sky: &MapSky,
    blend: &SkyBlend,
    applied: &mut Applied,
    renderer: &mut impl MapSurface,
) -> f32 {
    let wanted = sources(blend);
    if applied.skies != Some(wanted) {
        let selects = wanted.map(|s| s.map(|source| select_of(sky, source)));
        match renderer.select_skies(selects) {
            Ok(()) => applied.skies = Some(wanted),
            Err(error) => tracing::warn!(%error, "the zone skies were not selected"),
        }
    }
    let sun = (blend.sun_half_extent.to_bits(), blend.sun_sky);
    if applied.sun != Some(sun) {
        match renderer.set_sun(sky, blend) {
            Ok(()) => applied.sun = Some(sun),
            Err(error) => tracing::warn!(%error, "the zone sun was not rebuilt"),
        }
    }
    match blend.skies {
        [Some((_, w)), Some(_)] => w,
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::{Applied, sources};
    use eden_client::map_content::sky::{SkyBlend, SkySource};

    fn blend(skies: [Option<(SkySource, f32)>; 2]) -> SkyBlend {
        SkyBlend {
            cloud_shell_scale: 0.5,
            haze_scale: [1.0, 0.0],
            cloud_scroll_rates: [0.0; 2],
            sun_half_extent: 100.0,
            sun_sky: SkySource::Defaults,
            skies,
        }
    }

    /// The renderer's selection follows the blend's sources, heaviest first,
    /// and a fresh `Applied` re-binds. Fails when the order is dropped (the
    /// pair swapped when the weights cross) or `Applied` is stale after a load.
    #[test]
    fn the_selection_is_the_blends_sources_in_order() {
        let pair = blend([
            Some((SkySource::Volume(2), 0.75)),
            Some((SkySource::Defaults, 0.25)),
        ]);
        assert_eq!(
            sources(&pair),
            [Some(SkySource::Volume(2)), Some(SkySource::Defaults)]
        );
        let one = blend([Some((SkySource::Defaults, 1.0)), None]);
        assert_eq!(sources(&one), [Some(SkySource::Defaults), None]);
        assert_eq!(Applied::NONE, Applied::default());
    }
}
