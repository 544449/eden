#![allow(clippy::float_cmp, reason = "exact binary fractions")]

use eden_assets::map::sky::{
    EnvironmentChunk, GlobalRecord, Selectors, SkyRecord, UndecodedCounts, ZoneRecord,
};

use super::{SkyZones, cloud_shell_scale};

/// **The cloud shell's scale is the sky's render's**:
/// `s * 0.5 + 0.5`, `0.975` above 0.95. Fails when the scale is taken raw or
/// uncapped.
#[test]
fn the_cloud_shell_scale_is_the_clients() {
    assert_eq!(cloud_shell_scale(0.0), 0.5);
    assert_eq!(cloud_shell_scale(0.5), 0.75);
    assert_eq!(cloud_shell_scale(0.95), 0.975);
    assert_eq!(cloud_shell_scale(255.0 / 256.0), 0.975, "capped");
}

/// The defaults' sky (record 0) and a zone's (record 1): every float
/// different.
fn sky(scale: f32, rates: [f32; 2], height: f32) -> SkyRecord {
    SkyRecord {
        cloud_shell_scale: scale,
        haze_bias: 0.0,
        haze_height: height,
        ramp_texture: None,
        cloud_texture_0: None,
        cloud_texture_1: None,
        cloud_scroll_0: rates[0],
        cloud_scroll_1: rates[1],
        sun_size: 0.0,
        sun_texture: None,
    }
}

fn env(zone_sky: u16) -> EnvironmentChunk {
    let zone = ZoneRecord {
        selectors: Selectors {
            sky: zone_sky,
            ..Selectors::default()
        },
        centre_x: 0.0,
        centre_y: 0.0,
        inner_radius: 1000,
        outer_radius: 3000,
    };
    EnvironmentChunk {
        version: 0x0001_0010,
        skies: vec![sky(0.0, [0.125, -0.25], 0.5), sky(0.5, [0.5, 0.25], 0.25)],
        clouds: Vec::new(),
        hazes: Vec::new(),
        lights: Vec::new(),
        waters: Vec::new(),
        winds: Vec::new(),
        effects: Vec::new(),
        undecoded: UndecodedCounts::default(),
        defaults: GlobalRecord {
            selectors: Selectors::default(),
            sun_angle_raw: 0,
        },
        zones: vec![zone],
        zone_polygons: vec![Vec::new()],
        zone_disabled: vec![false],
        zone_tags: Vec::new(),
        consumed_bytes: 0,
    }
}

/// **The sky floats follow the volumes** (the environment update:
/// each volume adds its own sky at its weight, the defaults fill below 1): the
/// zone's rates, shell scale and sky haze in its core, the defaults' past its
/// outer radius, their mean where the weight is one half (d² = 5e6 between 1e6
/// and 9e6). A zone selecting no sky blends nothing. Fails on the map-wide
/// record everywhere, the weight not filled by the defaults, or a float left
/// out of the blend.
#[test]
fn the_sky_floats_follow_the_volumes() {
    let zones = SkyZones::new(&env(1));
    let core = zones.at([0.0, 0.0]).expect("the zone selects a sky");
    assert_eq!(core.cloud_scroll_rates, [0.5, 0.25]);
    assert_eq!(core.cloud_shell_scale, 0.75);
    assert_eq!(core.haze_scale, [16.0, -0.0]);
    let open = zones.at([5000.0, 0.0]).expect("the defaults resolve");
    assert_eq!(open.cloud_scroll_rates, [0.125, -0.25]);
    assert_eq!(open.cloud_shell_scale, 0.5);
    assert_eq!(open.haze_scale, [4.0, -0.0]);
    let x = 5.0e6_f32.sqrt();
    let half = zones.at([x, 0.0]).expect("the defaults resolve");
    let [a, b] = half.cloud_scroll_rates;
    assert!((a - 0.3125).abs() < 1e-6 && b.abs() < 1e-6, "{half:?}");
    assert!((half.cloud_shell_scale - 0.625).abs() < 1e-6, "{half:?}");
    assert_eq!(SkyZones::new(&env(0)).at([0.0, 0.0]), None);
}

/// **The sun size blends, the sun texture is the heaviest sky volume's, and two
/// skies draw** (the environment update). One sky volume at weight 0.75 and
/// 0.25: the selection is (it, defaults) then (defaults, it), and the sun
/// texture is the volume's both times (the pick starts at -1, not at the
/// defaults' weight). Two sky volumes and a sky-less one (adding the defaults
/// at 0.75): the lightest of the three is dropped and the two kept are
/// normalised. Fails on the selection unsorted or untruncated, weights not
/// normalised, the defaults' fill-in missing, the sun texture following the
/// heaviest selection instead of the heaviest sky volume, the sun size left
/// out.
#[test]
fn the_sun_and_the_two_skies_follow_the_volumes() {
    use super::{SUN_SIZE_SCALE, SkySource};
    let zone = |sky: u16, centre: [f32; 2], inner: u32, outer: u32| ZoneRecord {
        selectors: Selectors {
            sky,
            ..Selectors::default()
        },
        centre_x: centre[0],
        centre_y: centre[1],
        inner_radius: inner,
        outer_radius: outer,
    };
    let sun = |size: f32| SkyRecord {
        sun_size: size,
        ..sky(0.0, [0.0; 2], 0.5)
    };
    let mut env = env(1);
    env.skies = vec![sun(0.25), sun(0.5), sun(0.125)];
    let zones = SkyZones::new(&env);
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;

    // d² = 3e6: (9e6 - 3e6) / 8e6 = 0.75.
    let heavy = zones.at([3.0e6_f32.sqrt(), 0.0]).expect("blends");
    let [Some((first, w0)), Some((second, w1))] = heavy.skies else {
        panic!("two skies: {heavy:?}");
    };
    assert_eq!((first, second), (SkySource::Volume(0), SkySource::Defaults));
    assert!(close(w0, 0.75) && close(w1, 0.25), "{heavy:?}");
    assert_eq!(heavy.sun_sky, SkySource::Volume(0));
    assert!(close(
        heavy.sun_half_extent,
        (0.75 * 0.5 + 0.25 * 0.25) * SUN_SIZE_SCALE
    ));
    // d² = 7e6: 0.25.
    let light = zones.at([7.0e6_f32.sqrt(), 0.0]).expect("blends");
    assert_eq!(
        light.skies.map(|s| s.map(|(source, _)| source)),
        [Some(SkySource::Defaults), Some(SkySource::Volume(0))]
    );
    assert_eq!(light.sun_sky, SkySource::Volume(0), "from -1, not 0.75");
    let open = zones.at([5000.0, 0.0]).expect("the defaults resolve");
    assert_eq!(open.skies, [Some((SkySource::Defaults, 1.0)), None]);
    assert_eq!(open.sun_sky, SkySource::Defaults);
    assert_eq!(open.sun_half_extent, 0.25 * SUN_SIZE_SCALE);

    // At (1000, 0): zone 0 weighs 1, zone 1 (own sky 2, at 3000) 0.625,
    // zone 2 (no sky, d² = 250000 of 1e6) 0.75 -> the defaults.
    env.zones = vec![
        zone(1, [0.0, 0.0], 1000, 3000),
        zone(2, [3000.0, 0.0], 1000, 3000),
        zone(0, [1000.0, 500.0], 0, 1000),
    ];
    env.zone_polygons = vec![Vec::new(); 3];
    env.zone_disabled = vec![false; 3];
    let three = SkyZones::new(&env).at([1000.0, 0.0]).expect("blends");
    let [Some((a, wa)), Some((b, wb))] = three.skies else {
        panic!("two skies: {three:?}");
    };
    assert_eq!((a, b), (SkySource::Volume(0), SkySource::Defaults));
    assert!(close(wa, 1.0 / 1.75) && close(wb, 0.75 / 1.75), "{three:?}");
    assert_eq!(three.sun_sky, SkySource::Volume(0));
    let size = (0.5 + 0.625 * 0.125 + 0.75 * 0.25) / 2.375;
    assert!(
        close(three.sun_half_extent / SUN_SIZE_SCALE, size),
        "{three:?}"
    );
}

/// Retail: every map's environment through [`SkyZones`].
/// Prints the maps whose map-wide sky names cloud layer 2 (the cloud
/// shell) and how many volumes select a sky with other rates; asserts
/// that at a sky volume's centre, where it alone weighs, the blend is
/// that volume's own rates and shell scale.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored --nocapture sky_survey
/// ```
#[test]
#[ignore = "retail: needs EDEN_GAME_DAT"]
#[allow(
    clippy::too_many_lines,
    reason = "one linear survey: sweep, tally, report"
)]
fn sky_survey() {
    use eden_assets::map::{ChunkTag, MapChunks};
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open_path(std::path::Path::new(&path))
        .expect("the archive opens");
    let mut seen = std::collections::BTreeSet::new();
    let records: Vec<u32> = archive
        .directory_records()
        .filter(|record| seen.insert(record.mft_index))
        .map(|record| record.file_id)
        .collect();
    let (mut maps, mut shells, mut zoned, mut checked) = (0, Vec::new(), Vec::new(), 0);
    let (mut suns, mut sun_textures, mut textured) = (Vec::new(), Vec::new(), Vec::new());
    for file_id in records {
        let Ok(bytes) = archive.read_plain(file_id) else {
            continue;
        };
        if bytes.get(..4) != Some(&b"ffna"[..]) || bytes.get(4) != Some(&3) {
            continue;
        }
        let Ok(container) = MapChunks::parse(&bytes) else {
            continue;
        };
        let Some(env) = container
            .by_tag(ChunkTag::Environment)
            .filter(|c| !c.id.is_path_table())
            .last()
            .and_then(|c| EnvironmentChunk::parse(c.bytes).ok())
        else {
            continue;
        };
        maps += 1;
        let Some(defaults) = env.skies.get(usize::from(env.defaults.selectors.sky)) else {
            continue;
        };
        if defaults.cloud_texture_1.is_some() {
            shells.push((file_id, defaults.cloud_shell_scale, defaults.cloud_scroll_1));
        }
        let sky_zones = SkyZones::new(&env);
        for (index, zone) in env.zones.iter().enumerate() {
            let Some(own) = env.zone_sky(zone) else {
                continue;
            };
            if own.cloud_scroll_0 != defaults.cloud_scroll_0
                || own.cloud_scroll_1 != defaults.cloud_scroll_1
            {
                zoned.push((file_id, index));
            }
            // What else a sky volume changes.
            if own.sun_size != defaults.sun_size {
                suns.push((file_id, index, defaults.sun_size, own.sun_size));
            }
            if own.sun_texture != defaults.sun_texture {
                sun_textures.push((file_id, index));
            }
            if matches!(file_id, 13_565 | 10_682) {
                println!(
                    "map {file_id} zone {index}: centre ({}, {}) radii {}..{} sun {} -> {}",
                    zone.centre_x,
                    zone.centre_y,
                    zone.inner_radius,
                    zone.outer_radius,
                    defaults.sun_size,
                    own.sun_size
                );
            }
            if (own.ramp_texture, own.cloud_texture_0, own.cloud_texture_1)
                != (
                    defaults.ramp_texture,
                    defaults.cloud_texture_0,
                    defaults.cloud_texture_1,
                )
            {
                textured.push((file_id, index));
            }
            let centre = [zone.centre_x, zone.centre_y];
            let alone = env.zones.iter().enumerate().all(|(other, _)| {
                other == index
                    || super::ZoneShape::of(&env, other)
                        .weight(centre)
                        .is_none_or(|w| w <= 0.0)
            });
            let own_weight = super::ZoneShape::of(&env, index).weight(centre);
            if !alone || own_weight != Some(1.0) {
                continue;
            }
            let blend = sky_zones.at(centre).expect("a sky volume blends");
            assert_eq!(
                blend.cloud_scroll_rates,
                [own.cloud_scroll_0, own.cloud_scroll_1],
                "map {file_id} zone {index}"
            );
            assert_eq!(
                blend.cloud_shell_scale,
                cloud_shell_scale(own.cloud_shell_scale),
                "map {file_id} zone {index}"
            );
            checked += 1;
        }
    }
    println!(
        "sky survey: {maps} maps; {} with a cloud shell (map-wide layer 2): {:?}",
        shells.len(),
        shells.iter().take(12).collect::<Vec<_>>()
    );
    println!(
        "sky survey: {} sky volumes with their own rates: {:?}; {checked} volume centres \
         checked alone",
        zoned.len(),
        zoned.iter().take(12).collect::<Vec<_>>()
    );
    let distinct = |v: &[(u32, usize)]| {
        v.iter()
            .map(|(m, _)| *m)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    };
    println!(
        "sky survey: {} sky volumes with their own sun size: {:?}",
        suns.len(),
        suns.iter().take(12).collect::<Vec<_>>()
    );
    println!(
        "sky survey: {} sky volumes ({} maps) with their own sun texture: {:?}",
        sun_textures.len(),
        distinct(&sun_textures),
        sun_textures.iter().take(12).collect::<Vec<_>>()
    );
    println!(
        "sky survey: {} sky volumes ({} maps) with their own ramp / cloud textures: {:?}",
        textured.len(),
        distinct(&textured),
        textured.iter().take(12).collect::<Vec<_>>()
    );
    assert!(maps > 300, "a retail archive holds ~370 maps, not {maps}");
}
