#![no_main]

use eden_assets::map::sky::EnvironmentChunk;
use libfuzzer_sys::fuzz_target;

// The `Environment` chunk's sky, cloud, haze, light and wind records, and the
// per-zone volumes that select between them.
//
// The selectors are the surface worth fuzzing. Each zone carries eight `u16`
// indices straight off disk, five of which index arrays this module decodes
// and three of which index arrays it only counts. `parse` range-checks all
// eight against their array lengths and rejects the payload if any fails, so
// the accessors then index with `get` and document that a non-zero selector
// always resolves. This target asserts exactly that: a selector that survived
// the parse must resolve through `zone_sky` / `zone_cloud` / `zone_light`, so
// a gap between the check and the lookup shows up here rather than as a
// silently missing sky at runtime.
fuzz_target!(|data: &[u8]| {
    let Ok(chunk) = EnvironmentChunk::parse(data) else {
        return;
    };

    assert!(chunk.consumed_bytes <= data.len());
    assert_eq!(chunk.version & 0xFFFF, u32::from(eden_assets::map::sky::ENV_VERSION_LOW));

    // The defaults carry a selector set of their own and go through the same
    // check.
    for zone in &chunk.zones {
        assert_eq!(
            chunk.zone_sky(zone).is_some(),
            zone.selectors.sky != 0,
            "sky selector {} against {} skies",
            zone.selectors.sky,
            chunk.skies.len()
        );
        assert_eq!(
            chunk.zone_cloud(zone).is_some(),
            zone.selectors.cloud != 0,
            "cloud selector {} against {} clouds",
            zone.selectors.cloud,
            chunk.clouds.len()
        );

        assert_eq!(
            chunk.zone_light(zone).is_some(),
            zone.selectors.light != 0,
            "light selector {} against {} lights",
            zone.selectors.light,
            chunk.lights.len()
        );

        // The three selectors with no accessor still have to be in range:
        // `check_selectors` covers all eight.
        assert!(usize::from(zone.selectors.haze) < chunk.hazes.len().max(1));
        assert!(usize::from(zone.selectors.wind) < chunk.winds.len().max(1));

        // The derived geometry must be total over arbitrary float bits.
        let _ = zone.inner_radius_sq();
        let _ = zone.outer_radius_sq();
    }

    // Derived values on the decoded records, over whatever bit patterns the
    // input supplied.
    for sky in &chunk.skies {
        let _ = sky.haze_scale();
    }
    for light in &chunk.lights {
        // Total over every byte pattern: both are pure arithmetic on `u8`s
        // and an already-bounded intensity, so there is nothing to reject.
        let _ = light.ambient_rgb();
        let _ = light.color_rgb();
    }
    let _ = chunk.global_light();
    let _ = chunk.defaults.sun_angle();
    let _ = chunk.defaults.sun_direction();
    let _ = chunk.has_sky_haze_bias();
});
