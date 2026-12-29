//! The model light table (geometry-chunk header `+0x30`, `0x1C` stride) over every model in
//! the game's archive.
//!
//! Fails when a chunk yields a different number of records than its `lights_count`, when no
//! model declares a light (the sweep would prove nothing), when a light animation names a
//! light its model lacks or has a bad key track, or when the geoset walk fails after the
//! materials parsed: the table sits before them, so a wrong record span shows up there.
//!
//! Only counts and structure are printed.
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_model_lights:: --ignored --nocapture
//! ```
//!
//! `EDEN_MODEL_LIMIT=<n>` stops after `n` model containers. `#[ignore]`d because it needs the
//! game's archive (`EDEN_GAME_DAT`); the skip path runs everywhere.

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::material::{LightKind, MIN_CHUNK_LEN, MaterialSection};
use eden_assets::model::lightning_record::{
    LightningRecord, LightningRecordError, lightning_records,
};
use eden_assets::model::{bloat_model, locate_geoset_array};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, ffna_type, leading_u32, plaintext, skip_reason};

/// The FFNA container type bytes that mark a model.
const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];

/// Chunk id holding a model's geometry.
const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;

/// Chunk id holding the string table the layered dialect's texture indices are
/// bounded against.
const STRING_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;

/// The pregame Chapter 1 scenery models, printed as probe subjects.
const CHAPTER_1_MODELS: [u32; 5] = [386_733, 386_736, 386_737, 386_738, 386_743];

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    models: usize,
    /// Geometry chunks reached, i.e. a `0x0FA0` chunk of at least
    /// [`MIN_CHUNK_LEN`] bytes.
    geometry: usize,
    /// Chunks whose material section parsed.
    parsed: usize,
    /// Chunks that walked all the way to their geoset array with every
    /// per-record invariant intact — **the byte-count check**.
    walked: usize,
    /// Chunks that declare at least one light.
    with_lights: usize,
    /// Histogram: how many chunks declare `n` lights.
    counts: BTreeMap<u8, usize>,
    /// Light records by decoded kind.
    directional: u64,
    omni: u64,
    /// Histogram of the raw `+0x00` byte, before the remap. Anything `>= 2` reads as omni.
    raw_kinds: BTreeMap<u8, u64>,
    /// Records whose second attenuation float is the `0.0` sentinel, i.e.
    /// unbounded range.
    unbounded: u64,
    /// Records that carry a real attenuation pair.
    attenuated: u64,
    /// Directional records that also carry attenuation. Reported, never asserted.
    directional_with_attenuation: u64,
    /// Total light records decoded.
    records: u64,
    /// Every record's three colour bytes, in file order, and its intensity. Model lights are
    /// mostly fire, so the channel skew shows the colour order.
    channels: [Vec<u8>; 3],
    intensities: Vec<f32>,
    /// Per model with a light animation (the light-animation record), its
    /// file id and, per record, `(light id, colour, intensity, near, far key
    /// counts)`. Counts only.
    light_anims: BTreeMap<u32, Vec<(u32, [usize; 4])>>,
    /// Records whose light id is `0` or past the model's light count.
    light_anim_bad_ids: u64,
    /// Tracks with one key, or with times that do not strictly increase.
    light_anim_bad_tracks: u64,
    /// Lightning records read, from the stored `0x0FA0` or, failing that,
    /// the expanded stream-0 form.
    lightning_records: u64,
    /// Lightning tables refused, by error.
    lightning_refused: BTreeMap<String, usize>,
    /// The largest ribbon segment count of any lightning record.
    lightning_max_segments: u32,
    /// The smallest non-zero source period, and how many periods are zero or
    /// not finite.
    lightning_min_period: Option<f32>,
    lightning_zero_periods: u64,
    lightning_nonfinite_periods: u64,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script.
#[allow(clippy::too_many_lines)]
fn every_real_model_light_table_decodes_and_still_walks() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    let limit: usize = std::env::var("EDEN_MODEL_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let mut census = Census::default();
    // The Chapter 1 probe: file id -> (declared count, per-record raw type
    // byte), filled as the sweep passes over them so no second archive pass is
    // needed. The RAW byte and not the decoded kind, so the probe reports what
    // the file says rather than what `LightKind::from_raw` believes.
    let mut chapter_1: BTreeMap<u32, (u8, Vec<u8>)> = BTreeMap::new();

    for (file_id, stream) in ids {
        if census.models >= limit {
            break;
        }
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            continue;
        };
        let Some(plain) = plaintext(raw) else {
            continue;
        };
        let Some(kind) = ffna_type(&plain) else {
            continue;
        };
        if !FFNA_TYPES_MODEL.contains(&kind) {
            continue;
        }
        census.models = census.models.saturating_add(1);

        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };

        let mut geometry = None;
        let mut strings = None;
        for c in chunks.iter() {
            match c.id.raw() {
                GEOMETRY_CHUNK_ID => geometry = Some(c),
                STRING_TABLE_CHUNK_ID => strings = Some(c),
                _ => {}
            }
        }
        match lightning_of(&plain, geometry.map(|c| c.bytes), strings.map(|c| c.bytes)) {
            Some(Ok(records)) => tally_lightning(&mut census, &records),
            Some(Err(e)) => {
                *census
                    .lightning_refused
                    .entry(format!("{e:?}"))
                    .or_default() += 1;
            }
            None => {}
        }
        let Some(chunk) = geometry else {
            continue;
        };
        if chunk.bytes.len() < MIN_CHUNK_LEN {
            continue;
        }
        census.geometry = census.geometry.saturating_add(1);

        let texture_names = strings.map_or(0, |c| leading_u32(c.bytes).unwrap_or(0));

        let Ok(section) = MaterialSection::parse(chunk.bytes, texture_names) else {
            continue;
        };
        census.parsed = census.parsed.saturating_add(1);

        // The decoder must produce exactly what the header declares. A short
        // return here would be a scene silently missing lights, with no error
        // raised anywhere.
        assert_eq!(
            section.lights.len(),
            usize::from(section.header.lights_count),
            "file {file_id}: header declares {} lights, decode produced {}",
            section.header.lights_count,
            section.lights.len()
        );

        if !section.light_anims.is_empty() {
            let mut rows = Vec::new();
            for anim in &section.light_anims {
                if anim.light_index(section.lights.len()).is_none() {
                    census.light_anim_bad_ids = census.light_anim_bad_ids.saturating_add(1);
                }
                let times = [
                    &anim.colour.times,
                    &anim.intensity.times,
                    &anim.near.times,
                    &anim.far.times,
                ];
                for t in times {
                    if t.len() == 1 || t.windows(2).any(|w| w[1] <= w[0]) {
                        census.light_anim_bad_tracks =
                            census.light_anim_bad_tracks.saturating_add(1);
                    }
                }
                rows.push((anim.light_id, times.map(Vec::len)));
            }
            census.light_anims.insert(file_id, rows);
        }

        if CHAPTER_1_MODELS.contains(&file_id) {
            let raw: Vec<u8> = (0..section.lights.len())
                .filter_map(|i| raw_kind_byte(chunk.bytes, i))
                .collect();
            chapter_1.insert(file_id, (section.header.lights_count, raw));
        }

        if section.header.lights_count > 0 {
            census.with_lights = census.with_lights.saturating_add(1);
        }
        *census
            .counts
            .entry(section.header.lights_count)
            .or_default() += 1;

        for (index, light) in section.lights.iter().enumerate() {
            census.records = census.records.saturating_add(1);
            match light.kind {
                LightKind::Directional => census.directional = census.directional.saturating_add(1),
                LightKind::Omni => census.omni = census.omni.saturating_add(1),
            }
            for (channel, byte) in census.channels.iter_mut().zip(light.colour.iter()) {
                channel.push(*byte);
            }
            census.intensities.push(light.intensity);
            // The raw byte, read straight out of the chunk without the
            // decoder, so the histogram is a measurement of the file and not a
            // restatement of `LightKind::from_raw`.
            if let Some(raw_byte) = raw_kind_byte(chunk.bytes, index) {
                *census.raw_kinds.entry(raw_byte).or_default() += 1;
            }
            if light.attenuation.is_none() {
                census.unbounded = census.unbounded.saturating_add(1);
            } else {
                census.attenuated = census.attenuated.saturating_add(1);
                if light.kind == LightKind::Directional {
                    census.directional_with_attenuation =
                        census.directional_with_attenuation.saturating_add(1);
                }
            }
        }

        // The byte-count check. If the light decode consumed the wrong span,
        // the material area ends in the wrong place and every geoset after it
        // is read from the wrong offset.
        if walk_geosets(chunk.bytes, texture_names).is_ok() {
            census.walked = census.walked.saturating_add(1);
        }
    }

    print_census(&census, &chapter_1);

    // ---- the assertions, all counts and structure, no content -------------

    // Fails if the lightning segment or period limits refuse a retail record.
    // The limits sit well outside every retail value.
    assert!(
        census
            .lightning_refused
            .keys()
            .all(|e| !e.starts_with("Segments") && !e.starts_with("Period")),
        "a retail lightning record hit a limit: {:?}",
        census.lightning_refused
    );

    assert!(
        census.geometry > 0,
        "no model container carried a {GEOMETRY_CHUNK_ID:#x} chunk long enough to hold a header; \
         the sweep is in the wrong place, not the format"
    );

    // Fails if the archive turns out to declare no model lights at all, at
    // which point every other assertion here is vacuous and the whole feature
    // is decoding a table nothing uses.
    assert!(
        census.records > 0,
        "no model in the archive has a light, so nothing was checked"
    );

    // Every light animation names a light its model has, and every keyed track has two or
    // more strictly increasing times.
    assert_eq!(
        (census.light_anim_bad_ids, census.light_anim_bad_tracks),
        (0, 0),
        "light animation fails the client's checks"
    );

    // Fails if the light decode consumes a different number of bytes than `count * 0x1C`,
    // which the material area itself cannot see.
    assert_eq!(
        census.walked,
        census.parsed,
        "{} of {} chunks parsed their materials but failed the geoset walk; the \
         light table's span is wrong",
        census.parsed - census.walked,
        census.parsed
    );
}

/// Byte offset of the `n`th light record's type byte within the chunk. The
/// table starts immediately after the header.
fn raw_kind_byte(chunk: &[u8], index: usize) -> Option<u8> {
    let at = index
        .checked_mul(eden_assets::material::LIGHT_RECORD_LEN)?
        .checked_add(MIN_CHUNK_LEN)?;
    chunk.get(at).copied()
}

fn walk_geosets(chunk: &[u8], texture_names: u32) -> Result<(u64, u64), String> {
    let found = locate_geoset_array(chunk, texture_names).map_err(|e| format!("{e:?}"))?;
    let mut walker = found.geosets().map_err(|e| format!("{e:?}"))?;
    let mut geosets = 0u64;
    let mut vertices = 0u64;
    for next in walker.by_ref() {
        let g = next.map_err(|e| format!("{e:?}"))?;
        if g.check_group_indices().is_err() {
            return Err("GroupIndices".to_owned());
        }
        geosets = geosets.saturating_add(1);
        vertices = vertices.saturating_add(u64::from(g.vertex_count()));
    }
    if walker.consumed_bytes() > found.bytes().len() {
        return Err("OverranChunk".to_owned());
    }
    Ok((geosets, vertices))
}

/// The lightning records of a model container: from its stored geometry
/// chunk, or from its expanded stream-0 form when it stores none. `None` when
/// neither form has a geometry chunk.
fn lightning_of(
    plain: &[u8],
    geometry: Option<&[u8]>,
    strings: Option<&[u8]>,
) -> Option<Result<Vec<LightningRecord>, LightningRecordError>> {
    let names = |s: Option<&[u8]>| s.map_or(0, |s| leading_u32(s).unwrap_or(0));
    if let Some(geometry) = geometry {
        return Some(lightning_records(geometry, names(strings)));
    }
    let bloated = bloat_model(plain).ok()?;
    let chunks = MapChunks::parse(&bloated).ok()?;
    let find = |id: u32| chunks.iter().find(|c| c.id.raw() == id).map(|c| c.bytes);
    let geometry = find(GEOMETRY_CHUNK_ID)?;
    Some(lightning_records(
        geometry,
        names(find(STRING_TABLE_CHUNK_ID)),
    ))
}

/// Adds `records`' segment counts and source periods to the census.
fn tally_lightning(c: &mut Census, records: &[LightningRecord]) {
    for record in records {
        c.lightning_records = c.lightning_records.saturating_add(1);
        c.lightning_max_segments = c.lightning_max_segments.max(record.segments);
        for source in &record.sources {
            let p = source.period;
            if !p.is_finite() {
                c.lightning_nonfinite_periods = c.lightning_nonfinite_periods.saturating_add(1);
            } else if p == 0.0 {
                c.lightning_zero_periods = c.lightning_zero_periods.saturating_add(1);
            } else {
                c.lightning_min_period = Some(c.lightning_min_period.map_or(p, |m| m.min(p)));
            }
        }
    }
}

fn print_census(c: &Census, chapter_1: &BTreeMap<u32, (u8, Vec<u8>)>) {
    eprintln!("--- model light table census -------------------------------");
    eprintln!("model containers            {}", c.models);
    eprintln!("geometry chunks             {}", c.geometry);
    eprintln!("material sections parsed    {}", c.parsed);
    eprintln!("geoset walks intact         {}", c.walked);
    eprintln!("chunks declaring lights     {}", c.with_lights);
    eprintln!("light records decoded       {}", c.records);
    eprintln!("  directional               {}", c.directional);
    eprintln!("  omni                      {}", c.omni);
    eprintln!("  unbounded range (far=0)   {}", c.unbounded);
    eprintln!("  attenuated                {}", c.attenuated);
    eprintln!(
        "  directional + attenuated  {} (would assert in the client)",
        c.directional_with_attenuation
    );
    eprintln!("raw +0x00 byte histogram    {:?}", c.raw_kinds);
    eprintln!("lights-per-chunk histogram  {:?}", c.counts);
    eprintln!("models with light animation {}", c.light_anims.len());
    for (file_id, rows) in &c.light_anims {
        eprintln!("  {file_id}: (light id, [rgb, intensity, near, far] keys) {rows:?}");
    }
    eprintln!("light anim ids asserted on  {}", c.light_anim_bad_ids);
    eprintln!("light anim tracks asserted  {}", c.light_anim_bad_tracks);
    eprintln!("lightning records           {}", c.lightning_records);
    eprintln!("  refused tables            {:?}", c.lightning_refused);
    eprintln!("  largest segment count     {}", c.lightning_max_segments);
    eprintln!("  smallest non-zero period  {:?}", c.lightning_min_period);
    eprintln!(
        "  zero / non-finite periods {} / {}",
        c.lightning_zero_periods, c.lightning_nonfinite_periods
    );
    let mean = |v: &[u8]| {
        if v.is_empty() {
            0.0
        } else {
            let n = u32::try_from(v.len()).unwrap_or(u32::MAX);
            f64::from(v.iter().map(|&b| u32::from(b)).sum::<u32>()) / f64::from(n)
        }
    };
    eprintln!(
        "colour byte means           [0]={:.1} [1]={:.1} [2]={:.1}",
        mean(&c.channels[0]),
        mean(&c.channels[1]),
        mean(&c.channels[2])
    );
    let warm = c.channels[0]
        .iter()
        .zip(c.channels[2].iter())
        .filter(|(a, b)| a > b)
        .count();
    let cool = c.channels[0]
        .iter()
        .zip(c.channels[2].iter())
        .filter(|(a, b)| a < b)
        .count();
    eprintln!("  channel0 > channel2       {warm}   (warm under an RGB reading)");
    eprintln!("  channel0 < channel2       {cool}   (warm under a BGR reading)");
    let lo = c.intensities.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = c
        .intensities
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let finite = c.intensities.iter().filter(|v| v.is_finite()).count();
    eprintln!(
        "intensity range             {lo} ..= {hi}  ({finite} finite of {})",
        c.intensities.len()
    );
    eprintln!("chapter 1 probe (id -> count, raw +0x00 bytes)");
    for (id, (count, raw)) in chapter_1 {
        let kinds: Vec<&str> = raw
            .iter()
            .map(|&b| match LightKind::from_raw(b) {
                LightKind::Directional => "DIRECTIONAL",
                LightKind::Omni => "OMNI",
            })
            .collect();
        eprintln!("  {id:<8} count {count}  raw {raw:?}  -> {kinds:?}");
    }
    eprintln!("------------------------------------------------------------");
}
