//! `map::bloat::bloat_map` against the archive's own stored maps: for every map,
//! `bloat(stream 0)` compared with stream 1 of the same file id, per `(base, variant)` chunk.
//! Pairs never cross archives, since installs differ.
//!
//! Every chunk must be byte-identical. Terrain and props are bloated under both
//! `IntensityRounding`s, because stored maps were written with two roundings of an exact half,
//! and each must match one. A Path that matches neither is tried again with
//! `MapDetail::Maximum`, and the report names the map. Only counts, offsets and tags are
//! printed.
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_map_bloat:: --include-ignored --nocapture
//! ```
//!
//! `EDEN_GAME_DAT` names the archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip into a failure.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::integer_division,
    clippy::format_push_string,
    reason = "census counters and offsets over one archive cannot overflow; a diagnostic report"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::map::bloat::{
    BloatLimits, BloatedMap, IntensityRounding, MAP_CONTAINER_TYPE, MapBloatError, MapDetail,
    ModelCollision, STRIP_STAGE, bloat_map_as,
};
use eden_assets::map::{MAGIC, MapChunks};
use eden_container::legacy::LegacyArchive;

use crate::common::REQUIRE_ENV;

/// The path base: rounded (its start points and simplifier), and compared
/// record by record and plane by plane.
const PATH_BASE: u32 = 8;
const SIGHT_BASE: u32 = 17;
/// The path's planes record.
const PATH_PLANES_TAG: u8 = 8;
/// A plane's flood record, whose declared size is twice what is written.
const PLANE_FLOODS_TAG: u8 = 11;
/// Bytes of one flood point as written.
const FLOOD_POINT_LEN: usize = 8;
/// `EDEN_BLOAT_FIRST=N`: only the first `N` map slots (development).
const FIRST_ENV: &str = "EDEN_BLOAT_FIRST";
/// `EDEN_BLOAT_ONLY=<file id>`: only that map (development).
const ONLY_ENV: &str = "EDEN_BLOAT_ONLY";
/// The zones base, whose tag 3 declares only its count.
const ZONES_BASE: u32 = 3;
/// The zones' bitmap tag.
const ZONES_BITMAP_TAG: u8 = 4;
/// The zones' zone tag.
const ZONES_TAG: u8 = 3;

/// A stage-2 zones record: tag, start, end, and in tag 3 each zone's
/// `(start, end)`.
type ZoneRecord = (u8, usize, usize, Vec<(usize, usize)>);
/// Bases whose payload is a tagged record stream, by header length.
const RECORD_BASES: [(u32, usize); 3] = [(2, 8), (10, 8), (4, 5)];
/// The props base, whose section 0 is located per instance.
const PROPS_BASE: u32 = 4;
/// Bytes of a stage-2 prop instance before its footprint.
const PROP_RECORD_LEN: usize = 48;
/// A stage-2 prop instance's footprint vertex count.
const PROP_VERTICES_AT: usize = 0x2F;
/// Bases bloated under both roundings, matched to whichever generation fits.
const ROUNDED_BASES: [u32; 2] = [2, 4];
/// Examples printed per base.
const EXAMPLES: usize = 6;

/// One base's (variant's) tally.
#[derive(Default)]
struct Tally {
    identical: usize,
    differing: usize,
    missing: usize,
    extra: usize,
    examples: Vec<String>,
}

#[derive(Default)]
struct Census {
    slots: usize,
    maps: usize,
    refused: BTreeMap<String, usize>,
    not_strip: usize,
    chunks: BTreeMap<(u32, u8), Tally>,
    /// `((base, variant), ours - theirs)` per differing byte of a same-length
    /// chunk: the size of a mismatch, not only its place.
    byte_deltas: BTreeMap<((u32, u8), i16), usize>,
    /// `(base, matches half-away, matches half-even)` per map, for the
    /// [`ROUNDED_BASES`].
    rounding: BTreeMap<(u32, bool, bool), usize>,
    /// Prop model file ids the archive could not serve, summed over maps.
    missing_models: usize,
    /// Distinct prop models read.
    models_read: usize,
    /// Maps whose terrain and props each fit only a different rounding.
    split_writers: Vec<u32>,
    /// The largest zone bitmap of any map, in bytes (4 cells each).
    max_zone_bitmap: usize,
    /// The most vertices of any one zone, and its map.
    max_zone_vertices: (usize, u32),
    /// Path records and plane records: `name -> (identical, differing)`.
    path: BTreeMap<String, (usize, usize)>,
    /// The first path differences.
    path_examples: Vec<String>,
    /// Maps whose Path only the "maximum detail" writer matches
    /// (`MapDetail::Maximum`).
    maximum_detail: Vec<u32>,
    /// Milliseconds per bloat (the half-away one, models already cached
    /// after their first use) and the map's file id.
    millis: Vec<(f64, u32)>,
    /// Every map whose Sight differs, with its record detail.
    sight_differing: Vec<String>,
}

/// A path chunk's records after its 12-byte header.
fn path_records(c: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut pos = 12;
    while pos + 5 <= c.len() {
        let tag = c[pos];
        let size = u32::from_le_bytes(c[pos + 1..pos + 5].try_into().unwrap_or_default()) as usize;
        let end = (pos + 5 + size).min(c.len());
        out.push((tag, c[pos + 5..end].to_vec()));
        pos = end;
    }
    out
}

/// The planes of a path planes record: each plane's ten records.
fn path_planes(p: &[u8]) -> Vec<Vec<(u8, Vec<u8>)>> {
    let mut planes = Vec::new();
    let count = p
        .get(..4)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or_default()));
    let mut pos = 4;
    for _ in 0..count {
        let mut plane = Vec::new();
        let mut floods = 0;
        for _ in 0..10 {
            if pos + 5 > p.len() {
                return planes;
            }
            let tag = p[pos];
            let mut size =
                u32::from_le_bytes(p[pos + 1..pos + 5].try_into().unwrap_or_default()) as usize;
            if tag == 0 {
                floods = p.get(pos + 5..pos + 9).map_or(0, |b| {
                    u32::from_le_bytes(b.try_into().unwrap_or_default()) as usize
                });
            }
            if tag == PLANE_FLOODS_TAG {
                size = floods * FLOOD_POINT_LEN;
            }
            let end = (pos + 5 + size).min(p.len());
            plane.push((tag, p[pos + 5..end].to_vec()));
            pos = end;
        }
        planes.push(plane);
    }
    planes
}

/// Tallies one path chunk, record by record and plane by plane. `ours` holds
/// the bloat under each rounding, the likelier writer first; a record is
/// identical if either matches, and planes are diagnosed under the one whose
/// planes record matches (else the first).
fn path_detail(c: &mut Census, file_id: u32, ours: [&[u8]; 2], theirs: &[u8]) {
    let b = path_records(theirs);
    let both = ours.map(path_records);
    let planes_of = |r: &[(u8, Vec<u8>)]| {
        r.iter()
            .find(|(t, _)| *t == PATH_PLANES_TAG)
            .map(|(_, p)| p.clone())
    };
    let want = planes_of(&b);
    let pick = usize::from(planes_of(&both[0]) != want && planes_of(&both[1]) == want);
    let a = &both[pick];
    for (i, (tb, pb)) in b.iter().enumerate() {
        let same = both
            .iter()
            .any(|a| a.get(i).is_some_and(|(ta, pa)| ta == tb && pa == pb));
        let e = c.path.entry(format!("record {tb:#04x}")).or_default();
        if same {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
        if *tb != PATH_PLANES_TAG {
            continue;
        }
        let Some((_, pa)) = a.iter().find(|(t, _)| *t == PATH_PLANES_TAG) else {
            continue;
        };
        let (qa, qb) = (path_planes(pa), path_planes(pb));
        let e = c.path.entry("plane count".to_owned()).or_default();
        if qa.len() == qb.len() {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
        for (k, plane) in qb.iter().enumerate() {
            for (j, (tag, payload)) in plane.iter().enumerate() {
                let mine = qa.get(k).and_then(|p| p.get(j));
                let same = mine.is_some_and(|(t, m)| t == tag && m == payload);
                let e = c.path.entry(format!("plane tag {tag:>2}")).or_default();
                if same {
                    e.0 += 1;
                } else {
                    e.1 += 1;
                    if c.path_examples.len() < 3 * EXAMPLES {
                        let at = mine.map_or(0, |(_, m)| {
                            m.iter()
                                .zip(payload)
                                .position(|(x, y)| x != y)
                                .unwrap_or(m.len().min(payload.len()))
                        });
                        let differing = mine.map_or(0, |(_, m)| {
                            m.chunks(4)
                                .zip(payload.chunks(4))
                                .filter(|(x, y)| x != y)
                                .count()
                        });
                        let word = |m: &[u8], at: usize| {
                            m.get(at & !3..(at & !3) + 4).map_or(0.0, |w| {
                                f32::from_le_bytes(w.try_into().unwrap_or_default())
                            })
                        };
                        let values = mine.map_or(String::new(), |(_, m)| {
                            format!("{} vs {}", word(m, at), word(payload, at))
                        });
                        let record = match tag {
                            1 => format!(" vertex {}", at / 8),
                            2 => format!(" trapezoid {} +{:#x}", at / 44, at % 44),
                            _ => String::new(),
                        };
                        c.path_examples.push(format!(
                            "file {file_id} plane {k}/{} tag {tag}: len {} vs {}, first diff @{at:#x}{record} ({values}), {differing} words differ",
                            qb.len(),
                            mine.map_or(0, |(_, m)| m.len()),
                            payload.len()
                        ));
                    }
                }
            }
        }
    }
}

/// `(base, variant) -> payload` of a container's chunks at `stage`.
fn chunk_map(bytes: &[u8], stage: u8) -> Option<BTreeMap<(u32, u8), Vec<u8>>> {
    let chunks = MapChunks::parse(bytes).ok()?;
    Some(
        chunks
            .iter()
            .filter(|c| c.id.stage == stage)
            .map(|c| ((c.id.base.id(), c.id.variant), c.bytes.to_vec()))
            .collect(),
    )
}

/// A Sight payload's tagged records (after the 8-byte `THGS` header).
fn sight_records(s: &[u8]) -> BTreeMap<u8, &[u8]> {
    let mut out = BTreeMap::new();
    let mut pos = 8;
    while pos + 5 <= s.len() {
        let tag = s[pos];
        let size = u32::from_le_bytes(s[pos + 1..pos + 5].try_into().unwrap_or_default()) as usize;
        let end = (pos + 5 + size).min(s.len());
        out.insert(tag, &s[pos + 5..end]);
        pos = end;
    }
    out
}

/// A differing Sight, by record: node / placement / model byte counts, and
/// for placements of equal count the records that differ, the first one and
/// the largest `f32` ULP distance per field (0 model, 1..=12 the rows, 13
/// tag). Distances only: no value is printed.
fn sight_detail(ours: &[u8], theirs: &[u8]) -> String {
    let (a, b) = (sight_records(ours), sight_records(theirs));
    let len = |m: &BTreeMap<u8, &[u8]>, t: u8| m.get(&t).map_or(0, |r| r.len());
    let mut note = format!(
        " nodes {} vs {}, placements {} vs {}, models {} vs {}",
        len(&a, 0),
        len(&b, 0),
        len(&a, 1) / 56,
        len(&b, 1) / 56,
        len(&a, 2),
        len(&b, 2)
    );
    if let (Some(pa), Some(pb)) = (a.get(&1), b.get(&1))
        && pa.len() == pb.len()
    {
        let mut worst = [0i64; 14];
        let (mut differing, mut first) = (0, None);
        let (ra, rb) = (pa.as_chunks::<56>().0, pb.as_chunks::<56>().0);
        for (i, (ra, rb)) in ra.iter().zip(rb).enumerate() {
            if ra == rb {
                continue;
            }
            differing += 1;
            first.get_or_insert(i);
            let (xa, xb) = (ra.as_chunks::<4>().0, rb.as_chunks::<4>().0);
            for (f, (x, y)) in xa.iter().zip(xb).enumerate() {
                let x = i64::from(u32::from_le_bytes(*x));
                let y = i64::from(u32::from_le_bytes(*y));
                worst[f] = worst[f].max((x - y).abs());
            }
        }
        note.push_str(&format!(
            "; records differing {differing}, first {first:?}, worst ulp per field {worst:?}"
        ));
    }
    note
}

/// Where two payloads first differ: the offset, and for a record base the
/// sub-record tag holding it and, at a 4-byte slot, the `f32` ULP distance.
fn first_difference(base: u32, ours: &[u8], theirs: &[u8]) -> String {
    let at = ours
        .iter()
        .zip(theirs)
        .position(|(a, b)| a != b)
        .unwrap_or(ours.len().min(theirs.len()));
    let mut note = format!(
        "len {} vs {}, first diff @{at:#x}",
        ours.len(),
        theirs.len()
    );
    if base == ZONES_BASE {
        note.push_str(&zone_field(theirs, at));
    } else if let Some(&(_, header)) = RECORD_BASES.iter().find(|(b, _)| *b == base) {
        let mut pos = header;
        while pos + 5 <= theirs.len() {
            let tag = theirs[pos];
            let size = u32::from_le_bytes(theirs[pos + 1..pos + 5].try_into().unwrap_or_default());
            let start = pos + 5;
            let end = start + size as usize;
            if at < end {
                note.push_str(&format!(
                    " in tag {tag:#04x} (+{:#x})",
                    at.saturating_sub(start)
                ));
                if base == 2 && tag == TERRAIN_INTENSITY_TAG {
                    note.push_str(&intensity_cells(ours, theirs, start, end));
                }
                if base == PROPS_BASE && tag == 0 {
                    note.push_str(&prop_field(theirs, start, at));
                }
                let slot = start + (at.saturating_sub(start) & !3);
                if let (Some(a), Some(b)) = (ours.get(slot..slot + 4), theirs.get(slot..slot + 4)) {
                    let a = i64::from(u32::from_le_bytes(a.try_into().unwrap_or_default()));
                    let b = i64::from(u32::from_le_bytes(b.try_into().unwrap_or_default()));
                    note.push_str(&format!(", f32 ulp {}", (a - b).abs()));
                }
                break;
            }
            pos = end;
        }
    }
    note
}

/// Which prop instance, and which offset in it, a section-0 byte at `at`
/// falls in (`start` = the section's payload: `u16 count`, then records of
/// 48 bytes plus 8 per footprint vertex).
fn prop_field(theirs: &[u8], start: usize, at: usize) -> String {
    let mut pos = start + 2;
    let mut index = 0;
    while pos + PROP_RECORD_LEN <= theirs.len() {
        let len = PROP_RECORD_LEN + 8 * usize::from(theirs[pos + PROP_VERTICES_AT]);
        if at < pos + len {
            return format!(" prop {index} +{:#x}", at - pos);
        }
        pos += len;
        index += 1;
    }
    String::new()
}

/// The stage-2 zones records: `(tag, start, end)` each, tag 3 spanning its
/// zones (records of `33 + 8n` bytes, `n` at `+9`, after the count and
/// outside the declared size), with each zone's `(start, end)`.
fn zone_records(z: &[u8]) -> Vec<ZoneRecord> {
    let word = |p: usize| {
        z.get(p..p + 4).map_or(0, |b| {
            u32::from_le_bytes(b.try_into().unwrap_or_default()) as usize
        })
    };
    let mut records = Vec::new();
    let mut pos = 8;
    while pos + 5 <= z.len() {
        let tag = z[pos];
        let mut end = pos + 5 + word(pos + 1);
        let mut zones = Vec::new();
        if tag == ZONES_TAG {
            let mut zone = pos + 9;
            for _ in 0..word(pos + 5) {
                let len = 33 + 8 * word(zone + 9);
                zones.push((zone, zone + len));
                zone += len;
            }
            end = zone;
        }
        records.push((tag, pos, end, zones));
        pos = end;
    }
    records
}

/// Where a stage-2 zones byte at `at` falls: its record, and in tag 3 its
/// zone.
fn zone_field(theirs: &[u8], at: usize) -> String {
    for (tag, start, end, zones) in zone_records(theirs) {
        if at < end {
            if let Some((index, (zone, _))) = zones.iter().enumerate().find(|(_, (_, e))| at < *e) {
                return format!(" in tag 3 zone {index} +{:#x}", at - zone);
            }
            return format!(" in tag {tag:#04x} (+{:#x})", at.saturating_sub(start + 5));
        }
    }
    String::new()
}

/// The terrain's synthesised `IntensityMap` record.
const TERRAIN_INTENSITY_TAG: u8 = 9;

/// The `(x, y)` cells where two terrain intensity records differ, from the
/// header's `dim_x` (record 0 at offset 8: `tag, u32 size, u32 dim_x`).
fn intensity_cells(ours: &[u8], theirs: &[u8], start: usize, end: usize) -> String {
    let dim_x = u32::from_le_bytes(theirs[13..17].try_into().unwrap_or_default()) as usize;
    let blocks_x = (dim_x / 32).max(1);
    let cells: Vec<String> = (start..end)
        .filter(|&i| ours.get(i) != theirs.get(i))
        .take(8)
        .map(|i| {
            let p = i - start;
            let (block, within) = (p / 1024, p % 1024);
            let x = (block % blocks_x) * 32 + within % 32;
            let y = (block / blocks_x) * 32 + within / 32;
            format!("({x},{y}) {}/{}", ours[i], theirs[i])
        })
        .collect();
    let theta = f32::from_le_bytes(theirs[25..29].try_into().unwrap_or_default());
    format!(" theta {theta} cells [{}]", cells.join(" "))
}

/// Compares one map, chunk by chunk. A [`ROUNDED_BASES`] chunk passes if
/// either rounding's output is the stored one.
fn compare(census: &mut Census, file_id: u32, away: &BloatedMap, even: &BloatedMap, theirs: &[u8]) {
    let (Some(ours), Some(other), Some(theirs)) = (
        chunk_map(&away.bytes, 2),
        chunk_map(&even.bytes, 2),
        chunk_map(theirs, 2),
    ) else {
        *census
            .refused
            .entry("stage-2 walk failed".to_owned())
            .or_default() += 1;
        return;
    };
    let fits = ROUNDED_BASES.map(|base| {
        theirs.get(&(base, 0)).map(|want| {
            (
                ours.get(&(base, 0)) == Some(want),
                other.get(&(base, 0)) == Some(want),
            )
        })
    });
    for (base, fit) in ROUNDED_BASES.iter().zip(fits) {
        if let Some((away, even)) = fit {
            *census.rounding.entry((*base, away, even)).or_default() += 1;
        }
    }
    // One writer per map: its terrain and props must not each fit only a
    // different rounding.
    if let [Some(terrain), Some(props)] = fits
        && terrain != (true, true)
        && props != (true, true)
        && terrain != props
    {
        census.split_writers.push(file_id);
    }
    if let Some(z) = theirs.get(&(ZONES_BASE, 0)) {
        let bitmap = zone_records(z)
            .iter()
            .find(|r| r.0 == ZONES_BITMAP_TAG)
            .map_or(0, |r| r.2 - r.1 - 5);
        census.max_zone_bitmap = census.max_zone_bitmap.max(bitmap);
        for (tag, _, _, zones) in zone_records(z) {
            if tag != ZONES_TAG {
                continue;
            }
            for (start, end) in zones {
                // A zone record is `33 + 8n` bytes.
                let vertices = (end - start - 33) / 8;
                if vertices > census.max_zone_vertices.0 {
                    census.max_zone_vertices = (vertices, file_id);
                }
            }
        }
    }
    if let (Some(want), Some(away), Some(even)) = (
        theirs.get(&(PATH_BASE, 0)),
        ours.get(&(PATH_BASE, 0)),
        other.get(&(PATH_BASE, 0)),
    ) {
        // The generation the props (else the terrain) fit first.
        let even_first = fits[1] == Some((false, true)) || fits[0] == Some((false, true));
        let pair = if even_first {
            [&even[..], &away[..]]
        } else {
            [&away[..], &even[..]]
        };
        path_detail(census, file_id, pair, want);
    }
    let keys: BTreeSet<(u32, u8)> = ours.keys().chain(theirs.keys()).copied().collect();
    for key in keys {
        let tally = census.chunks.entry(key).or_default();
        let rounded = (ROUNDED_BASES.contains(&key.0) || key.0 == PATH_BASE || key.0 == SIGHT_BASE)
            && key.1 == 0;
        match (ours.get(&key), theirs.get(&key)) {
            (Some(a), Some(b)) if a == b => tally.identical += 1,
            (Some(_), Some(b)) if rounded && other.get(&key) == Some(b) => tally.identical += 1,
            (Some(a), Some(b)) => {
                tally.differing += 1;
                if key == (SIGHT_BASE, 0) {
                    census
                        .sight_differing
                        .push(format!("{file_id}:{}", sight_detail(a, b)));
                }
                if a.len() == b.len() {
                    let deltas = a.iter().zip(b).filter(|(x, y)| x != y);
                    for (x, y) in deltas {
                        *census
                            .byte_deltas
                            .entry((key, i16::from(*x) - i16::from(*y)))
                            .or_default() += 1;
                    }
                }
                let tally = census.chunks.entry(key).or_default();
                if tally.examples.len() < EXAMPLES {
                    tally
                        .examples
                        .push(format!("file {file_id}: {}", first_difference(key.0, a, b)));
                }
            }
            (None, Some(_)) => tally.missing += 1,
            (Some(_), None) => tally.extra += 1,
            (None, None) => {}
        }
    }
}

/// Prints the census; returns the gated `(base, variant)`s that differ.
fn report(c: &Census, archive: &std::path::Path, models_named: usize) -> Vec<(u32, u8)> {
    println!("\n=== map bloat vs stream 1 ({}) ===", archive.display());
    println!(
        "slots swept {}, maps compared {}, stream 0 not strip {}",
        c.slots, c.maps, c.not_strip
    );
    println!("refused: {:?}", c.refused);
    let mut failed = Vec::new();
    for ((base, variant), t) in &c.chunks {
        println!(
            "base {base:>2} v{variant}: identical {:>4}  differing {:>4}  missing {:>4}  extra {:>4}",
            t.identical, t.differing, t.missing, t.extra
        );
        for example in &t.examples {
            println!("    {example}");
        }
        if t.differing != 0 || t.missing != 0 || t.extra != 0 {
            failed.push((*base, *variant));
        }
    }
    println!(
        "differing bytes by (chunk, ours - theirs): {:?}",
        c.byte_deltas
    );
    println!(
        "(base, matches half-away, matches half-even): {:?}",
        c.rounding
    );
    println!(
        "prop models read {} of {models_named} named; not served, summed over maps: {}",
        c.models_read, c.missing_models
    );
    println!(
        "maps whose terrain and props fit different roundings: {:?}",
        c.split_writers
    );
    println!(
        "largest zone bitmap: {} bytes ({} cells)",
        c.max_zone_bitmap,
        c.max_zone_bitmap * 4
    );
    println!(
        "most vertices in one zone: {} (file {})",
        c.max_zone_vertices.0, c.max_zone_vertices.1
    );
    let mut ms = c.millis.clone();
    ms.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let (Some(lo), Some(hi)) = (ms.first(), ms.last()) {
        println!(
            "bloat time per map (this build's profile, ms): min {:.1} median {:.1} max {:.1} (file {}), total {:.1}",
            lo.0,
            ms[ms.len() / 2].0,
            hi.0,
            hi.1,
            ms.iter().map(|m| m.0).sum::<f64>()
        );
        let slowest: Vec<String> = ms
            .iter()
            .rev()
            .take(EXAMPLES)
            .map(|m| format!("{} {:.0}", m.1, m.0))
            .collect();
        println!("slowest (file ms): {}", slowest.join(", "));
    }
    println!(
        "maps written with maximum detail (the Path fits only MapDetail::Maximum): {:?}",
        c.maximum_detail
    );
    println!("sight differing ({}):", c.sight_differing.len());
    for map in &c.sight_differing {
        println!("    {map}");
    }
    println!("path (identical, differing): {:?}", c.path);
    for example in &c.path_examples {
        println!("    {example}");
    }
    failed
}

#[test]
#[ignore = "needs a retail Gw.dat"]
#[expect(
    clippy::too_many_lines,
    reason = "one retail census, read top to bottom"
)]
fn map_bloat_matches_stream_1() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        let required = std::env::var_os(REQUIRE_ENV).is_some_and(|v| v == "1");
        assert!(!required, "{REQUIRE_ENV}=1 but EDEN_GAME_DAT is not set");
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let archive = File::open(&path)
        .ok()
        .and_then(|file| LegacyArchive::open(file).ok());
    let Some(mut archive) = archive else {
        let required = std::env::var_os(REQUIRE_ENV).is_some_and(|v| v == "1");
        assert!(
            !required,
            "{REQUIRE_ENV}=1 but {} is unusable",
            path.display()
        );
        println!("SKIPPED -- NOT A PASS: {} is unusable", path.display());
        return;
    };
    // The zone scatter's tables, from the game executable beside it.
    let Some(foliage) = std::fs::read(path.with_file_name("Gw.exe"))
        .ok()
        .and_then(|exe| eden_foliage::FoliageTables::find(&exe))
    else {
        println!(
            "SKIPPED -- NOT A PASS: no foliage tables in the Gw.exe beside {}",
            path.display()
        );
        return;
    };
    let foliage = Some(&foliage);
    // Two file ids name most map slots: one pair per slot.
    let mut seen = BTreeSet::new();
    let ids: Vec<u32> = archive
        .directory_records()
        .filter(|r| seen.insert(r.mft_index))
        .map(|r| r.file_id)
        .collect();
    let first = std::env::var(FIRST_ENV)
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    let only = std::env::var(ONLY_ENV)
        .ok()
        .and_then(|v| v.parse::<u32>().ok());
    let ids: Vec<u32> = ids
        .into_iter()
        .filter(|id| only.is_none_or(|o| o == *id))
        .collect();
    let limits = BloatLimits::default();
    let mut c = Census::default();
    // A prop model's collision input, from stream 0 of the same archive.
    let mut models: BTreeMap<u32, Option<ModelCollision>> = BTreeMap::new();
    for file_id in ids {
        if first.is_some_and(|n| c.maps >= n) {
            break;
        }
        c.slots += 1;
        let Ok(theirs) = archive.read_plain_stream(file_id, 1) else {
            continue;
        };
        if theirs.get(..4) != Some(&MAGIC[..]) || theirs.get(4) != Some(&MAP_CONTAINER_TYPE) {
            continue;
        }
        let Ok(stage1) = archive.read_plain_stream(file_id, 0) else {
            continue;
        };
        if chunk_map(&stage1, STRIP_STAGE).is_none_or(|m| m.is_empty()) {
            c.not_strip += 1;
            continue;
        }
        c.maps += 1;
        let mut serve = |id: u32| {
            models
                .entry(id)
                .or_insert_with(|| {
                    archive
                        .read_plain_stream(id, 0)
                        .ok()
                        .map(|bytes| ModelCollision::from_download_form(&bytes))
                })
                .clone()
        };
        // The even bloat first fills the model cache, so the timed one
        // measures the transform alone.
        let even = bloat_map_as(
            &stage1,
            &mut serve,
            &limits,
            IntensityRounding::HalfEven,
            MapDetail::default(),
            foliage,
        );
        let started = std::time::Instant::now();
        let away = bloat_map_as(
            &stage1,
            &mut serve,
            &limits,
            IntensityRounding::HalfAway,
            MapDetail::default(),
            foliage,
        );
        c.millis
            .push((started.elapsed().as_secs_f64() * 1000.0, file_id));
        // Maximum detail scatters the zones in windows twice the size, which reorders the
        // Path chunk's obstacle circles. Tried only when the default's Path matches under
        // neither rounding.
        let path_of = |m: &Result<BloatedMap, MapBloatError>| {
            m.as_ref()
                .ok()
                .and_then(|m| chunk_map(&m.bytes, 2))
                .and_then(|c| c.get(&(PATH_BASE, 0)).cloned())
        };
        let want = chunk_map(&theirs, 2).and_then(|c| c.get(&(PATH_BASE, 0)).cloned());
        let (away, even) = if want.is_some() && path_of(&away) != want && path_of(&even) != want {
            let detail = MapDetail::Maximum;
            let max_even = bloat_map_as(
                &stage1,
                &mut serve,
                &limits,
                IntensityRounding::HalfEven,
                detail,
                foliage,
            );
            let max_away = bloat_map_as(
                &stage1,
                &mut serve,
                &limits,
                IntensityRounding::HalfAway,
                detail,
                foliage,
            );
            if path_of(&max_away) == want || path_of(&max_even) == want {
                c.maximum_detail.push(file_id);
                (max_away, max_even)
            } else {
                (away, even)
            }
        } else {
            (away, even)
        };
        match (away, even) {
            (Ok(away), Ok(even)) => {
                c.missing_models += away.missing_models.len();
                if !away.missing_models.is_empty() {
                    println!(
                        "file {file_id}: models not served: {:?}",
                        away.missing_models
                    );
                }
                compare(&mut c, file_id, &away, &even, &theirs);
            }
            (Err(e), _) | (_, Err(e)) => {
                *c.refused.entry(format!("{e}")).or_default() += 1;
                println!("file {file_id}: refused: {e}");
            }
        }
    }
    c.models_read = models.values().filter(|m| m.is_some()).count();
    let failed = report(&c, &path, models.len());
    assert!(c.maps > 0, "control failed: no map pair read");
    assert!(
        c.split_writers.is_empty(),
        "terrain and props of one map fit different roundings"
    );
    assert!(
        !c.rounding.keys().any(|&(_, away, even)| !away && !even),
        "a chunk matches neither rounding"
    );
    assert!(c.refused.is_empty(), "maps refused: {:?}", c.refused);
    assert!(
        failed.is_empty(),
        "rebuilt chunks not identical: {failed:?}"
    );
}
