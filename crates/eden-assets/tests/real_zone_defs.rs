//! The `Zones` chunk's **zone-definition table** (sub-record tag 1) against
//! real retail bytes.
//!
//! `eden_assets::map::zones` decodes tag 1 into [`ZoneDef`]s.
//!
//! # Why this runs over the retail corpus
//!
//! A wrong `ZoneDef` decode is **invisible downstream**: foliage would still
//! scatter, at plausible wrong densities and sizes. So three properties that
//! the parser does not produce are asserted:
//!
//! 1. **The per-layer CDF ends at exactly `1.0` and never decreases.**
//! 2. **The distribution selector is `0..=4` and the scale variance is
//!    `[0.0, 0.5]`.**
//! 3. **The sibling variant-1 name table holds exactly `sum(model_count)`
//!    strings.** This validates the whole record's length against a
//!    *different chunk*, which the tag-1 parser never touches.
//!
//! # No payload is committed
//!
//! Everything below is a count or a structural property of a fixed retail
//! archive. No filename, and no publisher content, is asserted or written.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_zone_defs:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive. **The skip path
//! is not ignored** and runs everywhere -- the branch that executes on every
//! machine without the archive is the one most likely to rot unnoticed.

use eden_assets::map::{ChunkTag, MapChunks, ZonesChunk, parse_zone_model_names};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use crate::common::{announce_skip, plaintext, skip_reason};

/// The FFNA container type byte that marks a map.
const FFNA_TYPE_MAP: u8 = 0x03;

/// The largest scale variance a layer may have.
const MAX_SCALE_VARIANCE: f32 = 0.5;

/// The largest distribution selector the prop placement accepts.
const MAX_DISTRIBUTION: u8 = 4;

/// How far a layer's final CDF entry may sit from `1.0`.
///
/// Most layers end at *exactly* `1.0`; the rest are a few ULPs off from
/// weights normalised in `f32`. The bound is four ULPs, one more than the
/// largest real case.
///
/// It is deliberately this tight: a misaligned read yields arbitrary
/// bytes-as-`f32`, which land within a few ULPs of `1.0` essentially never.
const CDF_TERMINAL_TOLERANCE: f32 = 4.0 * f32::EPSILON;

/// What the sweep found. Every field is a count or a bound; none is content.
#[derive(Default, Debug)]
struct Census {
    /// Distinct MFT slots yielding a parsed `Zones` chunk -- the map count.
    map_slots: BTreeSet<u32>,
    /// `Zones` payloads read, before slot deduplication.
    payloads: usize,
    /// Payloads `ZonesChunk::parse` rejected, by error discriminant.
    parse_errors: BTreeMap<String, usize>,
    /// Maps carrying at least one zone definition.
    maps_with_defs: usize,
    defs: usize,
    layers: usize,
    models: usize,
    /// Layers whose CDF segment ends within [`CDF_TERMINAL_TOLERANCE`] of
    /// `1.0`.
    cdf_terminates_at_one: usize,
    /// Layers whose CDF segment ends at *bit-exact* `1.0`. Reported beside
    /// the tolerant count so the tolerance's cost is visible rather than
    /// implied: if this collapses, the tolerance is carrying the check.
    cdf_exactly_one: usize,
    /// Layers whose CDF segment never decreases.
    cdf_monotonic: usize,
    /// Layers carrying no models at all. A layer that scatters nothing is
    /// legal; it is counted so an all-empty decode cannot hide.
    layers_without_models: usize,
    /// Distribution selectors seen, and how many layers carried each.
    distributions: BTreeMap<u8, usize>,
    /// Impostor-quality classes seen.
    impostor_classes: BTreeMap<u32, usize>,
    /// Derived mip levels, from `ZoneLayer::mip`.
    mips: BTreeMap<u8, usize>,
    /// Layers with a non-finite float in any slot. The single strongest
    /// alignment check available on the float arrays: arbitrary bytes read
    /// as `f32` are overwhelmingly `NaN` or a huge exponent. Zero is the
    /// only passing value.
    layers_non_finite: usize,
    /// Layers whose second radius differs from the first. Counted, not
    /// asserted: the field's meaning is not known and equality is the common
    /// case, so a decode that aliased the two arrays would drive this to zero.
    layers_with_distinct_radii: usize,
    /// Maps where the variant-1 name table was present and its string count
    /// equalled the total model count.
    name_tables_matching: usize,
    /// Maps where it was present and did not match.
    name_tables_mismatched: usize,
    /// Maps carrying defs but no variant-1 table at all.
    name_tables_absent: usize,
    /// Name tables that did not parse as a `MapPath` table.
    name_tables_malformed: usize,
    /// Extremes, to show the arrays are populated rather than trivially
    /// zero everywhere.
    radius_range: Option<(f32, f32)>,
    density_range: Option<(f32, f32)>,
    max_scale_variance: f32,
    max_layers_in_a_def: usize,
    max_models_in_a_layer: usize,
    /// Distinct model flag words.
    flag_words: BTreeSet<u32>,
}

fn bump<K: Ord>(m: &mut BTreeMap<K, usize>, k: K) {
    let slot = m.entry(k).or_insert(0);
    *slot = slot.saturating_add(1);
}

fn widen(slot: &mut Option<(f32, f32)>, v: f32) {
    match slot {
        Some((lo, hi)) => {
            if v < *lo {
                *lo = v;
            }
            if v > *hi {
                *hi = v;
            }
        }
        None => *slot = Some((v, v)),
    }
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script -- open, sweep,
// decompress, filter, walk, parse, check -- and the order of the steps is the
// thing a reader wants to see.
#[allow(clippy::too_many_lines)]
fn every_real_map_zone_definition_table_decodes() {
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

    // Not `SourceKey::archive_stream1`: take the stream index from the directory
    // record's own head MFT entry. The MFT slot is carried too -- most maps are
    // named by two file ids each, so a sweep keyed on file id reads them twice.
    let ids: Vec<(u32, u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, r.mft_index, u16::from(e.stream_index)))
        })
        .collect();

    let mut census = Census::default();

    for (file_id, mft_slot, stream) in ids {
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            continue;
        };
        let Some(plain) = plaintext(raw) else {
            continue;
        };
        if plain.first() != Some(&b'f') || plain.get(4) != Some(&FFNA_TYPE_MAP) {
            continue;
        }
        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };

        // A map carries the tag twice: variant 0 is the data payload,
        // variant 1 the filename table the model indices point into.
        let mut data = None;
        let mut names = None;
        for c in chunks.by_tag(ChunkTag::Zones) {
            if c.id.is_path_table() {
                names = Some(c);
            } else {
                data = Some(c);
            }
        }
        let Some(data) = data else { continue };

        census.payloads += 1;
        let chunk = match ZonesChunk::parse(data.bytes) {
            Ok(c) => c,
            Err(e) => {
                let key = format!("{e:?}")
                    .split_whitespace()
                    .next()
                    .unwrap_or("?")
                    .trim_end_matches('{')
                    .to_owned();
                bump(&mut census.parse_errors, key);
                continue;
            }
        };
        if !census.map_slots.insert(mft_slot) {
            continue;
        }

        if chunk.defs.is_empty() {
            continue;
        }
        census.maps_with_defs += 1;

        let mut models_in_map = 0usize;
        for def in &chunk.defs {
            census.defs += 1;
            census.max_layers_in_a_def = census.max_layers_in_a_def.max(def.layers.len());

            for layer in &def.layers {
                census.layers += 1;
                census.models += layer.model_count();
                models_in_map += layer.model_count();
                census.max_models_in_a_layer =
                    census.max_models_in_a_layer.max(layer.model_count());

                bump(&mut census.distributions, layer.distribution);
                bump(&mut census.impostor_classes, layer.impostor_class);
                bump(&mut census.mips, layer.mip());

                let finite = layer.radius.is_finite()
                    && layer.radius_secondary.is_finite()
                    && layer.density.is_finite()
                    && layer.scale_variance.is_finite()
                    && layer.model_cdf.iter().all(|c| c.is_finite());
                if finite {
                    widen(&mut census.radius_range, layer.radius);
                    widen(&mut census.density_range, layer.density);
                    census.max_scale_variance = census.max_scale_variance.max(layer.scale_variance);
                } else {
                    census.layers_non_finite += 1;
                }

                // Exact inequality is the point: the question is whether the
                // two arrays were read from the same bytes, and an epsilon
                // would report an alias as a difference.
                #[allow(
                    clippy::float_cmp,
                    reason = "asking whether two arrays aliased, not comparing magnitudes"
                )]
                let distinct = layer.radius_secondary != layer.radius;
                if distinct {
                    census.layers_with_distinct_radii += 1;
                }

                for flags in &layer.model_flags {
                    census.flag_words.insert(*flags);
                }

                if layer.model_cdf.is_empty() {
                    census.layers_without_models += 1;
                } else {
                    if layer.model_cdf.windows(2).all(|w| w.get(1) >= w.first()) {
                        census.cdf_monotonic += 1;
                    }
                    let last = layer.model_cdf.last().copied().unwrap_or(0.0);
                    if (last - 1.0).abs() <= CDF_TERMINAL_TOLERANCE {
                        census.cdf_terminates_at_one += 1;
                    }
                    if (last - 1.0).abs() == 0.0 {
                        census.cdf_exactly_one += 1;
                    }
                }
            }
        }

        // The external cross-check: a different chunk must hold exactly one
        // string per model.
        match names {
            None => census.name_tables_absent += 1,
            Some(n) => match parse_zone_model_names(n.bytes) {
                Err(_) => census.name_tables_malformed += 1,
                Ok(list) => {
                    if list.len() == models_in_map {
                        census.name_tables_matching += 1;
                    } else {
                        census.name_tables_mismatched += 1;
                    }
                }
            },
        }
    }

    println!("{census:#?}");

    let maps = census.map_slots.len();
    assert!(
        maps > 300,
        "the sweep examined {maps} maps, which is too few to tell anything"
    );
    assert!(
        census.parse_errors.is_empty(),
        "ZonesChunk::parse rejected retail payloads: {:?}",
        census.parse_errors
    );
    assert!(
        census.defs > 1_000 && census.layers > 5_000 && census.models > 20_000,
        "the def table decoded suspiciously little: {} defs, {} layers, {} models",
        census.defs,
        census.layers,
        census.models
    );

    // 1. Layout, checked by a property of the values.
    let with_models = census.layers - census.layers_without_models;
    assert_eq!(
        census.cdf_terminates_at_one,
        with_models,
        "every layer's CDF must end within {CDF_TERMINAL_TOLERANCE:e} of 1.0; \
         {} of {with_models} did not",
        with_models - census.cdf_terminates_at_one
    );
    // The tolerance must stay a rounding allowance, not the thing making the
    // check pass. If most layers stopped being bit-exact, the four-ULP bound
    // would be hiding a real drift.
    assert!(
        census.cdf_exactly_one * 10 > with_models * 9,
        "only {} of {with_models} layers end at bit-exact 1.0 -- the tolerance \
         is carrying this check rather than absorbing rounding",
        census.cdf_exactly_one
    );
    assert_eq!(
        census.cdf_monotonic, with_models,
        "every layer's CDF must be non-decreasing"
    );

    // 2. The accepted ranges.
    assert_eq!(
        census.layers_non_finite, 0,
        "a non-finite float in a layer means the float arrays are misaligned"
    );
    let worst = census.distributions.keys().copied().max().unwrap_or(0);
    assert!(
        worst <= MAX_DISTRIBUTION,
        "distribution selector {worst} is past the client's own bound"
    );
    assert!(
        census.max_scale_variance <= MAX_SCALE_VARIANCE,
        "scale variance {} exceeds the client's bound",
        census.max_scale_variance
    );
    let worst_class = census.impostor_classes.keys().copied().max().unwrap_or(0);
    assert!(
        worst_class <= 3,
        "impostor class {worst_class} is past the four-entry table it indexes"
    );

    // 3. The cross-chunk check.
    assert_eq!(
        census.name_tables_mismatched, 0,
        "the variant-1 name table must hold exactly one string per model"
    );
    assert_eq!(
        census.name_tables_malformed, 0,
        "a variant-1 Zones chunk that is not a MapPath table"
    );
    assert!(
        census.name_tables_matching > 300,
        "only {} maps cross-checked against their name table",
        census.name_tables_matching
    );

    // The arrays are populated rather than trivially blank, and the two
    // radius arrays are genuinely distinct rather than aliased.
    let (rlo, rhi) = census.radius_range.expect("a radius range");
    assert!(
        rlo > 0.0 && rhi > rlo,
        "radii collapsed to a point: {rlo}..{rhi}"
    );
    assert!(
        census.layers_with_distinct_radii > 100,
        "only {} layers had the two radii differ -- the arrays may be aliased",
        census.layers_with_distinct_radii
    );
    assert!(
        census.distributions.len() > 1 && census.mips.len() > 1,
        "the selectors collapsed to one bucket, which a wrong offset would do"
    );
    assert!(
        census.flag_words.len() > 10,
        "only {} distinct model flag words",
        census.flag_words.len()
    );
}
