//! The `Environment` chunk parser against **real retail bytes**.
//!
//! This test sweeps the retail archive, decompresses every live stream, keeps
//! the FFNA map containers, walks each one for its `Environment` chunk, and
//! parses it.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! It may not, at runtime. They are **`[dev-dependencies]`** of `eden-assets`,
//! which the crate-boundary check exempts from the edge table by design (its
//! own header: *"`[dev-dependencies]` is parsed but no rule"*). The shipped
//! graph stays `{eden-core, eden-math, eden-compat}` — `cargo tree -p eden-assets
//! -e normal` shows only `eden-core`, `thiserror` and `tracing`. **A test may
//! reach the archive; the parser may not.** Promoting either to
//! `[dependencies]` would make asset semantics reach storage internals, which
//! is a hard boundary of the crate graph: crossing it is a design change,
//! not a manifest edit.
//!
//! # No payload is committed
//!
//! `.gitignore`: *commit the generator and the expected counts, never the
//! payload.* Everything asserted below is a **count or a structural property**
//! of a fixed retail archive, never a hash of the publisher content.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_environment_chunk:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive, which is not in
//! the repo and not on CI. **The skip path is not ignored** and runs
//! everywhere — the same shape `eden-container/tests/real_map_extraction.rs`
//! uses: the branch that executes on every machine without the archive is the
//! one most likely to rot unnoticed.
//!
//! Extraction avoids two known traps: **do not use
//! `SourceKey::archive_stream1`** (take the stream index from the directory
//! record's own head MFT entry), and the decompressed length is the extent's
//! **trailing little-endian `u32`**, bounded before it sizes an allocation.

use eden_assets::map::sky::{EnvironmentChunk, HazeRecord};
use eden_assets::map::{ChunkTag, MapChunks};
use eden_container::legacy::{Compression, LegacyArchive, RawStream};
use eden_core::SourceKey;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use crate::common::{MAX_PLAIN, announce_skip, ffna_type, skip_reason};

/// The FFNA container type byte that marks a **map**.
///
/// Models are `0x02` and `0x08`.
const FFNA_TYPE_MAP: u8 = 0x03;

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    records: usize,
    read_failed: usize,
    decompress_failed: usize,
    too_large: usize,
    ffna: usize,
    maps: usize,
    /// Map containers whose chunk walk failed outright.
    map_walk_failed: usize,
    /// Map containers carrying no `Environment` chunk at all.
    no_environment: usize,
    /// `Environment` chunks whose payload lives in a separate file.
    environment_external: usize,
    environment: usize,
    /// `Environment` chunks `EnvironmentChunk::parse` accepted.
    parsed: usize,
    /// Every distinct parse error, by its `Debug` discriminant.
    parse_errors: BTreeMap<String, usize>,
    /// Every distinct `Environment` chunk id seen, and how many carried it.
    chunk_ids: BTreeMap<u32, usize>,
    /// Version words seen, and how many payloads carried each.
    versions: BTreeMap<u32, usize>,
    /// The sub-chunk tag that follows sub-chunk 9; expected 11.
    next_tag: BTreeMap<u8, usize>,
    /// Record-count extremes, to show the arrays are populated rather than
    /// trivially empty everywhere.
    max_skies: usize,
    max_clouds: usize,
    max_zones: usize,
    max_lights: usize,
    /// Maps whose defaults record selects a sky / a cloud sheet at all.
    with_sky: usize,
    with_cloud_sheet: usize,
    /// How many light records each container's tag-3 array held, and how many
    /// containers had that count. The array is mandatory and cannot be empty,
    /// so the question is not *whether* a container carries lights but how
    /// many it authors beyond the neutral record 0.
    light_counts: BTreeMap<usize, usize>,
    /// Containers whose light array holds more than the mandatory record 0.
    with_authored_lights: usize,
    /// Containers whose defaults record selects a non-zero light index.
    defaults_select_light: usize,
    /// Zones selecting a non-zero light index, and the same for skies.
    /// Selection is per zone.
    zones_select_light: usize,
    zones_select_sky: usize,
    /// Light records that are not all-zero.
    lights_nonzero: usize,
    /// Light records whose ambient and directional colours differ.
    lights_with_distinct_halves: usize,
    /// Sky records carrying an authored non-zero haze bias. Only reachable on
    /// 16-byte records.
    skies_with_haze_bias: usize,
    /// Sky records whose two cloud layers scroll in opposite directions.
    skies_with_opposed_scroll: usize,
    /// Distinct sun-angle bytes across every map.
    sun_angles: BTreeMap<u8, usize>,
    /// Byte lengths of inline (variant 0) Environment payloads.
    inline_lens: Vec<usize>,
    /// Byte lengths of external-file (variant 1) Environment payloads.
    external_lens: BTreeMap<usize, usize>,
    /// How many filenames each variant-1 path table held.
    path_strings: BTreeMap<usize, usize>,
    /// Variant-1 chunks that did not parse as a `MapPath` table.
    path_table_malformed: usize,
    /// Sky records naming a string index at or past the path table's count.
    string_index_out_of_range: usize,
    /// Sky records naming a string index the path table can resolve.
    string_index_resolved: usize,

    // ---- tag 6, the water records ----------------------------------------
    /// How many water records the whole sweep decoded.
    waters: usize,
    /// The largest tag-6 array seen.
    max_waters: usize,
    /// Distinct [`WaterRecord::mode`] bytes, and how many records carried
    /// each. A mode of 4 or more is invalid.
    water_modes: BTreeMap<u8, usize>,
    /// Distinct masked [`WaterRecord::flags`] values.
    water_flags: BTreeMap<u32, usize>,
    /// Water records with a non-finite float anywhere. Zero is the only passing
    /// value.
    waters_non_finite: usize,
    /// Water records whose ten floats are all exactly zero.
    ///
    /// A blank record is legal, but not all of them may be blank.
    waters_all_zero: usize,
    /// [`WaterTechnique`] histogram over every decoded record; more than one
    /// technique must occur.
    water_techniques: BTreeMap<u32, usize>,
    /// Water records naming a texture index at or past the path table's count.
    water_texture_out_of_range: usize,
    /// Water records naming a texture index the path table can resolve.
    ///
    /// The two indices are the **last four bytes** of the 57-byte record.
    water_texture_resolved: usize,
    /// Zones selecting a non-zero water index.
    zones_select_water: usize,
    /// Maps whose **defaults** record (tag 8) selects a non-zero water index.
    defaults_select_water: usize,
    /// Maps carrying at least one water record at all.
    maps_with_a_water_record: usize,
    /// Distinct water-array lengths, and how many maps had each.
    water_array_sizes: BTreeMap<usize, usize>,
    /// Extremes of `-base_height`, the still surface's world `z`.
    ///
    /// `Option` rather than a seeded `f32`: a sentinel of `0.0` would be
    /// indistinguishable from a real reading and would silently widen the
    /// range on an empty sweep.
    plane_z_range: Option<(f32, f32)>,
    /// The largest [`WaterRecord::bob_amplitude`] seen.
    max_bob: Option<f32>,
    /// Distinct **MFT slots** that yielded a parsed `Environment` chunk.
    ///
    /// This is the map count. Everything above it that is not suffixed
    /// `_per_map` is a count over *reads*, and a read count is ~1.94x a map
    /// count on this archive — see the note on [`Census::water_slots`].
    map_slots: BTreeSet<u32>,
    /// MFT slots whose water census has already been taken.
    ///
    /// **The water statistics are deduplicated on the slot and the rest of
    /// this census is not**, deliberately. The water rows are stated per map.
    water_slots: BTreeSet<u32>,

    // ---- tag 5, the haze a map draws with -----------------------------------
    /// MFT slots whose haze census has already been taken; per map, as water.
    haze_slots: BTreeSet<u32>,
    /// The haze mode of the record the **defaults** select — the one
    /// `eden_client::map_content::sky::global_sky` draws — per map: `0` depth
    /// only, `1` depth and height, `2` none. Read off `HazeRecord::fog_params`.
    haze_modes: BTreeMap<u8, usize>,
    /// Maps where ANY haze record, zone-selected or not, would run mode 1.
    /// The gap to `haze_modes[1]` is height haze a zone switches on that the
    /// global-only draw does not show.
    maps_with_any_height_haze: usize,
    /// Maps with a haze record whose height band is armed while its depth
    /// haze is off, so the selector suppresses the band.
    maps_with_suppressed_height_haze: usize,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script -- open, sweep,
// decompress, filter, walk, parse, report -- and the order of the steps is the
// thing a reader wants to see. The same reasoning, and the same allow, as
// eden-container/tests/real_map_extraction.rs.
#[allow(clippy::too_many_lines)]
fn every_real_map_environment_chunk_parses() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            // Two environmental reasons to skip, and they are worth telling
            // apart: the archive can be missing, or it can be *locked*. The
            // retail client opens the archive with a share mode that excludes
            // readers, so this test cannot run while the game is running --
            // and that is not a parser failure.
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    // **not** `SourceKey::archive_stream1`. The stream
    // index at a directory record's own head entry is 0 for most records; a
    // sweep using stream 1 reads almost nothing.
    // **The MFT slot is carried, not just the file id.** Most map slots are
    // named by two file ids each, so the statistics that are per map are
    // deduplicated on the slot.
    let ids: Vec<(u32, u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, r.mft_index, u16::from(e.stream_index)))
        })
        .collect();

    let mut census = Census {
        records: ids.len(),
        ..Census::default()
    };

    for (file_id, mft_slot, stream) in ids {
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            census.read_failed = census.read_failed.saturating_add(1);
            continue;
        };
        let Some(plain) = plaintext(raw, &mut census) else {
            continue;
        };
        let Some(kind) = ffna_type(&plain) else {
            continue;
        };
        census.ffna = census.ffna.saturating_add(1);
        if kind != FFNA_TYPE_MAP {
            continue;
        }
        census.maps = census.maps.saturating_add(1);

        let Ok(chunks) = MapChunks::parse(&plain) else {
            census.map_walk_failed = census.map_walk_failed.saturating_add(1);
            continue;
        };

        // A map carries the Environment tag **twice**: once with variant 0, the
        // data payload, and once with variant 1, the filename table the payload's
        // `u16` string indices point into.
        let mut data = None;
        let mut paths = None;
        for c in chunks.by_tag(ChunkTag::Environment) {
            let raw_id =
                c.id.base.id() | (u32::from(c.id.variant) << 24) | (u32::from(c.id.stage) << 28);
            bump(&mut census.chunk_ids, raw_id);
            if c.id.is_path_table() {
                paths = Some(c);
            } else {
                data = Some(c);
            }
        }
        if let Some(c) = paths {
            census.environment_external = census.environment_external.saturating_add(1);
            bump(&mut census.external_lens, c.bytes.len());
            match map_path_strings(c.bytes) {
                Some(n) => bump(&mut census.path_strings, n),
                None => census.path_table_malformed = census.path_table_malformed.saturating_add(1),
            }
        }
        let Some(chunk) = data else {
            census.no_environment = census.no_environment.saturating_add(1);
            continue;
        };
        census.environment = census.environment.saturating_add(1);
        census.inline_lens.push(chunk.bytes.len());

        match EnvironmentChunk::parse(chunk.bytes) {
            Ok(env) => {
                census.parsed = census.parsed.saturating_add(1);
                let strings = paths.and_then(|c| map_path_strings(c.bytes));
                record(&mut census, &env, chunk.bytes, strings, mft_slot);
            }
            Err(e) => {
                // The discriminant, not the numbers: the numbers would make
                // every distinct truncation its own bucket and hide the shape.
                let key = format!("{e:?}")
                    .split_once(' ')
                    .map_or_else(|| format!("{e:?}"), |(head, _)| head.to_owned());
                bump(&mut census.parse_errors, key);
            }
        }
    }

    print_census(&census);

    // ---- the assertions, all counts and structure, no content -------------

    assert!(
        census.maps > 0,
        "no FFNA map container (type {FFNA_TYPE_MAP:#04x}) was found in {} records; \
         the sweep is in the wrong place, not the format",
        census.records
    );
    assert_eq!(
        census.decompress_failed, 0,
        "every compressed head-stream payload must decode"
    );
    assert_eq!(
        census.environment, census.maps,
        "every map container must carry an Environment chunk"
    );
    assert_eq!(
        census.parse_errors,
        BTreeMap::new(),
        "EnvironmentChunk::parse rejected real retail data; each key is a \
         distinct failure mode and every one of them is a defect in \
         the Environment chunk layout Eden assumes, not in the archive"
    );
    assert_eq!(
        census.parsed, census.environment,
        "every variant-0 Environment chunk must parse"
    );

    // The chunk id is `0x2000_0009` -- baseId 9, variant 0, stage 2.
    assert_eq!(
        census.chunk_ids.keys().copied().collect::<Vec<_>>(),
        vec![0x2000_0009, 0x2100_0009],
        "a map carries the Environment tag twice: 0x20000009 (the Bloat \
         payload) and 0x21000009 (the MapPath filename table)"
    );
    assert_eq!(
        census.path_table_malformed, 0,
        "every variant-1 Environment chunk must be a MapPath table"
    );
    assert_eq!(
        census.string_index_out_of_range, 0,
        "every texture name a sky record points at must resolve inside its \
         map's own path table; a non-zero count means the sky record's \
         string index offsets are wrong"
    );
    assert!(
        census.string_index_resolved > 0,
        "no sky record named a texture at all, so the check above checked nothing"
    );

    // The sub-chunk sequence is 0..=9, then **11** -- tag 10 is skipped.
    assert_eq!(
        census.next_tag.keys().copied().collect::<Vec<_>>(),
        vec![11],
        "sub-chunk 9 should be followed by tag 11, sub-chunk 10 having been retired"
    );

    // The arrays must actually carry data, or every assertion above is
    // satisfied vacuously by 718 empty environments.
    assert!(
        census.max_skies > 1 && census.max_zones > 0,
        "the sweep found no populated sky or zone array, so nothing above was \
         really exercised"
    );
    // The tag-8 defaults record selects **no** sky, cloud sheet or light.
    // Selection is authored per **zone**; the defaults record is the neutral
    // base every zone is copied from.
    assert_eq!(
        (
            census.with_sky,
            census.with_cloud_sheet,
            census.defaults_select_light
        ),
        (0, 0, 0),
        "a defaults record selects something; Eden reads selections per zone only: check the \
            tag-8 decode"
    );
    assert!(
        census.zones_select_sky > 0,
        "no zone selects a sky, so the sky decode was never really exercised"
    );

    // Tag 3. The array is mandatory; some container must author more than the
    // neutral record 0, some record must be non-zero, and the two halves of
    // the 8-byte record must differ somewhere.
    assert!(
        census.max_lights > 1 && census.with_authored_lights > 0,
        "no container authored a light beyond the mandatory record 0, so the \
         tag-3 decode was exercised only on zeroes"
    );
    assert!(
        census.lights_nonzero > 0,
        "every retail light record decoded to all zeroes, which means the \
         array is being read from the wrong offset"
    );
    assert!(
        census.lights_with_distinct_halves > 0,
        "no light record's ambient half differs from its directional half; \
         the 8-byte record's split is wrong"
    );
    assert!(
        census.zones_select_light > 0,
        "no zone selects a light, so `zone_light` was never exercised on \
         real selectors"
    );

    // ---- tag 6: the water records ----------------------------------------
    //
    // The record has no internal framing: ten `f32`s, two byte-quads and two
    // `u16`s at fixed offsets in 57 bytes, so a wrong offset does not fail, it
    // decodes plausible-looking rubbish. The assertions below check the
    // structure.
    //
    // Most map slots are named by two file ids each, so a count of reads is
    // **not** a count of maps. No literal map count is asserted, because
    // installs differ; the ratio of reads to maps is, so that the slot
    // deduplication cannot silently stop working.
    let reads = census.parsed;
    let maps = census.map_slots.len();
    assert!(
        maps > 0 && maps < reads,
        "{reads} Environment chunks collapsed to {maps} MFT slots; a sweep          keyed on the file id must double-count, so equality here means the          slot deduplication is not working"
    );
    // The band is 1.5x..=2.0x, expressed in integers so no `f64` cast is
    // needed for a ratio of two small counts: `2 * reads >= 3 * maps` is
    // `cover >= 1.5`, and `reads <= 2 * maps` is `cover <= 2.0`.
    assert!(
        reads.saturating_mul(2) >= maps.saturating_mul(3),
        "each map should be read at least 1.5 times on the directory route          ({reads} reads / {maps} maps); below that the enumeration is missing          a map's second file id"
    );
    assert!(
        reads <= maps.saturating_mul(2),
        "no map can be read more than twice on this route ({reads} reads /          {maps} maps); above that the sweep is reading something that is not          a map's two file ids"
    );
    assert_eq!(
        census.water_slots.len(),
        maps,
        "every map whose Environment chunk parsed must have had its water          counted exactly once"
    );
    assert!(
        census.waters > 0,
        "no water record was decoded, so nothing below would be checked"
    );
    assert_eq!(
        census.waters_non_finite, 0,
        "a water record decoded a NaN or an infinity, which is what reading a \
         colour byte-quad or a u16 texture index as an f32 looks like; the \
         record's float offsets are wrong"
    );
    assert!(
        census.waters_all_zero < census.waters,
        "every retail water record decoded to ten zero floats, which means the \
         array is being read from the wrong place in the payload"
    );
    // The two texture indices are record bytes 53..57, so a stride other than
    // 57 walks them off the end of each record and into its successor.
    assert_eq!(
        census.water_texture_out_of_range, 0,
        "a water record named a texture index past its own map's path table; \
         either WATER_RECORD_LEN is wrong or the two u16s are not the last \
         four bytes"
    );
    assert!(
        census.water_texture_resolved > 0,
        "no water record named a texture at all, so the check above checked nothing"
    );
    // A mode of 4 or more is invalid, and `EnvironmentChunk::parse` refuses a
    // *selected* record with one (parsing is asserted above).
    assert!(
        census.water_modes.len() > 1 || census.water_modes.contains_key(&0),
        "every water record has the same non-zero mode, which is what reading \
         the mode byte off the end of the previous record looks like"
    );
    // The technique branch reads three floats (`bumpenv_scale`,
    // `fresnel_const`, `specular_intensity`) at three record offsets, so more
    // than one technique must occur.
    assert!(
        census.water_techniques.len() > 1,
        "every retail water record selects the same technique ({:?}); the \
         three floats the client's water build branches on are not where this decode \
         puts them",
        census.water_techniques
    );
    assert!(
        census.zones_select_water > 0,
        "no zone selects a water record, so the tag-6 selector was never \
         exercised on real data"
    );
    // Every map's defaults select a haze record that exists, so every map has a
    // haze mode.
    assert_eq!(
        census.haze_modes.values().sum::<usize>(),
        census.map_slots.len(),
        "a map's defaults name a haze record past its tag-5 array: {:?}",
        census.haze_modes
    );
}

/// Pulls the per-map statistics out of one parsed chunk.
fn record(
    census: &mut Census,
    env: &EnvironmentChunk,
    payload: &[u8],
    strings: Option<usize>,
    mft_slot: u32,
) {
    census.map_slots.insert(mft_slot);
    bump(&mut census.versions, env.version);
    bump(&mut census.sun_angles, env.defaults.sun_angle_raw);

    census.max_skies = census.max_skies.max(env.skies.len());
    census.max_clouds = census.max_clouds.max(env.clouds.len());
    census.max_zones = census.max_zones.max(env.zones.len());
    census.max_lights = census.max_lights.max(env.lights.len());

    bump(&mut census.light_counts, env.lights.len());
    if env.lights.len() > 1 {
        census.with_authored_lights = census.with_authored_lights.saturating_add(1);
    }
    if env.defaults.selectors.light != 0 {
        census.defaults_select_light = census.defaults_select_light.saturating_add(1);
    }
    for zone in &env.zones {
        if env.zone_light(zone).is_some() {
            census.zones_select_light = census.zones_select_light.saturating_add(1);
        }
        if env.zone_sky(zone).is_some() {
            census.zones_select_sky = census.zones_select_sky.saturating_add(1);
        }
    }
    for light in &env.lights {
        let blank = light.ambient_bgr == [0; 3]
            && light.color_bgr == [0; 3]
            && light.ambient_intensity == 0.0
            && light.intensity == 0.0;
        if !blank {
            census.lights_nonzero = census.lights_nonzero.saturating_add(1);
        }
        if (light.ambient_bgr, light.ambient_intensity) != (light.color_bgr, light.intensity) {
            census.lights_with_distinct_halves =
                census.lights_with_distinct_halves.saturating_add(1);
        }
    }

    if env.defaults.selectors.sky != 0 {
        census.with_sky = census.with_sky.saturating_add(1);
    }
    if env.defaults.selectors.cloud != 0 {
        census.with_cloud_sheet = census.with_cloud_sheet.saturating_add(1);
    }
    for sky in &env.skies {
        // Every texture name in a sky record must resolve inside the sibling path
        // table.
        if let Some(count) = strings {
            for idx in [
                sky.ramp_texture,
                sky.cloud_texture_0,
                sky.cloud_texture_1,
                sky.sun_texture,
            ]
            .into_iter()
            .flatten()
            {
                if usize::from(idx.get()) < count {
                    census.string_index_resolved = census.string_index_resolved.saturating_add(1);
                } else {
                    census.string_index_out_of_range =
                        census.string_index_out_of_range.saturating_add(1);
                }
            }
        }
        if sky.haze_bias != 0.0 {
            census.skies_with_haze_bias = census.skies_with_haze_bias.saturating_add(1);
        }
        if sky.cloud_scroll_0 * sky.cloud_scroll_1 < 0.0 {
            census.skies_with_opposed_scroll = census.skies_with_opposed_scroll.saturating_add(1);
        }
    }

    // Once per MAP, not once per read -- see `Census::water_slots`.
    if census.water_slots.insert(mft_slot) {
        record_water(census, env, strings);
    }
    if census.haze_slots.insert(mft_slot) {
        record_haze(census, env);
    }

    // The byte immediately after sub-chunk 9 is the next sub-chunk's tag.
    if let Some(&tag) = payload.get(env.consumed_bytes) {
        bump(&mut census.next_tag, tag);
    }
}

/// The haze mode for one record, off the operands that encode it.
fn haze_mode(haze: HazeRecord) -> u8 {
    let [x, y, z, _] = haze.fog_params();
    if z > 0.0 {
        1
    } else if [x, y].map(f32::to_bits) == [0.0_f32, 1.0].map(f32::to_bits) {
        // `fog_params` returns exactly these literals for mode 2.
        2
    } else {
        0
    }
}

/// The tag-5 statistics, once per map.
fn record_haze(census: &mut Census, env: &EnvironmentChunk) {
    if let Some(haze) = env.hazes.get(usize::from(env.defaults.selectors.haze)) {
        bump(&mut census.haze_modes, haze_mode(*haze));
    }
    if env.hazes.iter().any(|h| haze_mode(*h) == 1) {
        census.maps_with_any_height_haze = census.maps_with_any_height_haze.saturating_add(1);
    }
    if env
        .hazes
        .iter()
        .any(|h| h.height_haze_enabled() && haze_mode(*h) == 2)
    {
        census.maps_with_suppressed_height_haze =
            census.maps_with_suppressed_height_haze.saturating_add(1);
    }
}

/// The tag-6 statistics, split out of [`record`] so neither function is a
/// hundred lines of unrelated counting.
fn record_water(census: &mut Census, env: &EnvironmentChunk, strings: Option<usize>) {
    if env.defaults.selectors.water != 0 {
        census.defaults_select_water = census.defaults_select_water.saturating_add(1);
    }
    if !env.waters.is_empty() {
        census.maps_with_a_water_record = census.maps_with_a_water_record.saturating_add(1);
    }
    bump(&mut census.water_array_sizes, env.waters.len());
    for zone in &env.zones {
        if zone.selectors.water != 0 {
            census.zones_select_water = census.zones_select_water.saturating_add(1);
        }
    }
    census.max_waters = census.max_waters.max(env.waters.len());
    for water in &env.waters {
        census.waters = census.waters.saturating_add(1);
        bump(&mut census.water_modes, water.mode);
        bump(&mut census.water_flags, water.flags);
        bump(&mut census.water_techniques, water.technique() as u32);

        let floats = [
            water.base_height,
            water.bob_amplitude,
            water.perturb_uv_scale,
            water.bump_env_scale,
            water.perturb_scroll_speed,
            water.pattern_uv_scale,
            water.pattern_scroll_speed,
            water.fresnel_const,
            water.specular_intensity,
            water.glitter_width,
        ];
        if floats.iter().any(|v| !v.is_finite()) {
            census.waters_non_finite = census.waters_non_finite.saturating_add(1);
        }
        if floats.iter().all(|v| *v == 0.0) {
            census.waters_all_zero = census.waters_all_zero.saturating_add(1);
        }

        let z = water.still_plane_z();
        if z.is_finite() {
            let (lo, hi) = census.plane_z_range.unwrap_or((z, z));
            census.plane_z_range = Some((lo.min(z), hi.max(z)));
        }
        if water.bob_amplitude.is_finite() {
            let best = census.max_bob.unwrap_or(water.bob_amplitude);
            census.max_bob = Some(best.max(water.bob_amplitude));
        }

        // The same check as the sky records', here on the record's **last four
        // bytes**.
        if let Some(count) = strings {
            for idx in [water.pattern_texture, water.perturb_texture]
                .into_iter()
                .flatten()
            {
                if usize::from(idx.get()) < count {
                    census.water_texture_resolved = census.water_texture_resolved.saturating_add(1);
                } else {
                    census.water_texture_out_of_range =
                        census.water_texture_out_of_range.saturating_add(1);
                }
            }
        }
    }
}

/// Increments a census bucket. Saturating, because the workspace's arithmetic
/// lint is right that a bare `+= 1` on an input-driven counter is an overflow
/// the compiler cannot rule out -- and a census that wraps is worse than one
/// that sticks.
fn bump<K: Ord>(map: &mut BTreeMap<K, usize>, key: K) {
    let slot = map.entry(key).or_insert(0);
    *slot = slot.saturating_add(1);
}

/// One archive stream's decompressed bytes, or `None` with the census updated
/// to say why not. The same as
/// `eden-container/tests/real_map_extraction.rs`, which owns this pairing.
#[allow(clippy::expect_used, reason = "a helper, not a `#[test]` body")]
fn plaintext(raw: RawStream, census: &mut Census) -> Option<Vec<u8>> {
    match raw.compression {
        Compression::Stored => Some(raw.bytes),
        Compression::Compressed => {
            // The uncompressed length is the
            // extent's own trailing u32, and it is bounded *before* it sizes
            // an allocation.
            // The trailer record is not compressed data.
            let (body, len) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)?;
            if u64::from(len) >= MAX_PLAIN {
                census.too_large = census.too_large.saturating_add(1);
                return None;
            }
            let mut out = vec![0u8; usize::try_from(len).expect("64-bit")];
            if eden_compress::decompress_into(body, &mut out, None).is_err() {
                census.decompress_failed = census.decompress_failed.saturating_add(1);
                return None;
            }
            Some(out)
        }
    }
}

/// How many filenames a variant-1 `Environment` chunk holds, or `None` if it
/// is not a well-formed `MapPath` table.
///
/// A 4-byte signature that must be `0x29939830` or `0x76981124`, a version byte
/// that must be `1`, then NUL-terminated UTF-16LE strings to the end.
///
/// Only the count is returned. The filenames are the publisher content and this
/// test commits nothing but counts.
fn map_path_strings(bytes: &[u8]) -> Option<usize> {
    const SIG_A: u32 = 0x2993_9830;
    const SIG_B: u32 = 0x7698_1124;

    let (head, rest) = bytes.split_at_checked(5)?;
    let mut sig = [0u8; 4];
    sig.copy_from_slice(head.get(..4)?);
    let sig = u32::from_le_bytes(sig);
    if sig != SIG_A && sig != SIG_B {
        return None;
    }
    if *head.get(4)? != 1 {
        return None;
    }

    let mut count = 0usize;
    let mut in_string = false;
    for pair in rest.as_chunks::<2>().0 {
        let unit = u16::from_le_bytes([*pair.first()?, *pair.get(1)?]);
        if unit == 0 {
            if in_string {
                count = count.saturating_add(1);
                in_string = false;
            }
        } else {
            in_string = true;
        }
    }
    Some(count)
}

fn print_census(c: &Census) {
    println!("--- retail Gw.dat -> Environment chunks ---");
    println!("directory records swept:   {}", c.records);
    println!("head-stream reads failed:  {}", c.read_failed);
    println!("decompression failures:    {}", c.decompress_failed);
    println!("over the {MAX_PLAIN:#x} ceiling: {}", c.too_large);
    println!("FFNA containers:           {}", c.ffna);
    println!("map containers (type 3):   {}", c.maps);
    println!("  chunk walk failed:       {}", c.map_walk_failed);
    println!("  no Environment chunk:    {}", c.no_environment);
    println!("  Environment chunks:      {}", c.environment);
    println!("  external-file payloads:  {}", c.environment_external);
    println!("  parsed:                  {}", c.parsed);
    for (kind, n) in &c.parse_errors {
        println!("    parse error {kind}: {n}");
    }
    for (id, n) in &c.chunk_ids {
        println!("  chunk id {id:#010x}: {n}");
    }
    for (v, n) in &c.versions {
        println!("  version {v:#010x}: {n}");
    }
    for (tag, n) in &c.next_tag {
        println!("  sub-chunk after 9 is tag {tag}: {n}");
    }
    println!(
        "max skies / clouds / zones in one map: {} / {} / {}",
        c.max_skies, c.max_clouds, c.max_zones
    );
    println!("defaults select a sky:        {}", c.with_sky);
    println!("defaults select a cloud sheet:{}", c.with_cloud_sheet);
    println!("max lights in one map:        {}", c.max_lights);
    println!("light-array size distribution:{:?}", c.light_counts);
    println!("containers with >1 light:     {}", c.with_authored_lights);
    println!("defaults select a light:      {}", c.defaults_select_light);
    println!("zones selecting a light:      {}", c.zones_select_light);
    println!("zones selecting a sky:        {}", c.zones_select_sky);
    println!("light records, non-zero:      {}", c.lights_nonzero);
    println!(
        "light records, halves differ: {}",
        c.lights_with_distinct_halves
    );
    println!("sky records with haze bias:   {}", c.skies_with_haze_bias);
    println!("global haze mode per map:     {:?}", c.haze_modes);
    println!(
        "maps with any mode-1 haze:    {}",
        c.maps_with_any_height_haze
    );
    println!(
        "maps, height armed, depth off:{}",
        c.maps_with_suppressed_height_haze
    );
    println!(
        "sky records, opposed scroll:  {}",
        c.skies_with_opposed_scroll
    );
    println!("distinct sun-angle bytes:     {}", c.sun_angles.len());
    println!("inline payload lengths:       {:?}", c.inline_lens);
    println!("path tables malformed:        {}", c.path_table_malformed);
    println!("string indices resolved:      {}", c.string_index_resolved);
    println!(
        "string indices out of range:  {}",
        c.string_index_out_of_range
    );
    println!("path-table string counts:     {:?}", c.path_strings);
    for (len, n) in &c.external_lens {
        println!("  external payload length {len}: {n}");
    }
    println!("--- corpus: reads vs MAPS ---");
    println!(
        "Environment chunks parsed:    {}   <- READS, not maps",
        c.parsed
    );
    println!("distinct MFT slots (maps):    {}", c.map_slots.len());
    println!("--- tag 6, water (per MAP: deduplicated on the MFT slot) ---");
    println!("maps whose water was counted: {}", c.water_slots.len());
    println!("water records decoded:        {}", c.waters);
    println!("max waters in one map:        {}", c.max_waters);
    println!("mode histogram:               {:?}", c.water_modes);
    println!("flag histogram (masked & 7):  {:?}", c.water_flags);
    println!("technique histogram:          {:?}", c.water_techniques);
    println!("records with a non-finite:    {}", c.waters_non_finite);
    println!("records with ten zero floats: {}", c.waters_all_zero);
    println!("texture indices resolved:     {}", c.water_texture_resolved);
    println!(
        "texture indices out of range: {}",
        c.water_texture_out_of_range
    );
    println!("zones selecting water:        {}", c.zones_select_water);
    println!("defaults selecting water:     {}", c.defaults_select_water);
    println!(
        "maps with >=1 water record:   {}",
        c.maps_with_a_water_record
    );
    println!("water array sizes:            {:?}", c.water_array_sizes);
    println!("still plane z range:          {:?}", c.plane_z_range);
    println!("max bob amplitude:            {:?}", c.max_bob);
}
