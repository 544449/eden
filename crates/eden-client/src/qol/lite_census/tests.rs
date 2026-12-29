//! `/litecensus`' census.

use super::{
    CensusArg, LIGHT_CHUNK_ID, LITE_MAGIC, Result, Sweep, census_one, format_census, further_line,
    map_file_of, parse,
};
use crate::map_content::files::MapFiles;

/// An `ffna` map file holding one chunk `id` with `payload`.
fn file(id: u32, payload: &[u8]) -> Vec<u8> {
    let mut f = b"ffna\x03".to_vec();
    f.extend(id.to_le_bytes());
    f.extend(u32::try_from(payload.len()).unwrap().to_le_bytes());
    f.extend(payload);
    // A trailing chunk so the file is past 16 bytes even when empty.
    f.extend(0x2000_0001_u32.to_le_bytes());
    f.extend(0_u32.to_le_bytes());
    f
}

/// One test light: `(pos, near, far, bgr, raw)`.
type TestLight = ([i32; 3], u32, u32, [u8; 3], u8);

/// A `LITE` payload of `lights` records.
fn lite(count: u16, lights: &[TestLight]) -> Vec<u8> {
    let mut p = LITE_MAGIC.to_le_bytes().to_vec();
    p.push(2);
    p.extend(count.to_le_bytes());
    for &(pos, near, far, bgr, raw) in lights {
        for v in pos {
            p.extend(v.to_le_bytes());
        }
        p.extend(near.to_le_bytes());
        p.extend(far.to_le_bytes());
        p.extend(bgr);
        p.push(raw);
    }
    p
}

/// Two lights, one negative: the counts, far range, box and the rows; a
/// count past the chunk is truncated with its slack; a `LITE` in another
/// chunk is found and flagged; no file id is a lookup failure. Catches a float
/// position, the slack unreported, or the 4CC fallback missing.
#[test]
fn the_census_counts_tripwires_and_finds_a_moved_blob() {
    let two = lite(
        2,
        &[
            ([100, -200, 30], 0, 640, [255, 0, 0], 255),
            ([-50, 10, 0], 0, 320, [0, 0, 255], 0),
        ],
    );
    let c = census_one(55, 1234, Some(&file(LIGHT_CHUNK_ID, &two)), true);
    assert_eq!(c.result, Result::Ok);
    assert_eq!((c.parsed, c.negative), (2, 1));
    assert_eq!((c.far_min, c.far_max), (320, 640));
    assert_eq!((c.bb_min, c.bb_max), ([-50, -200, 0], [100, 10, 30]));
    assert_eq!(c.size_slack, 0);
    let lines = format_census(&c, 16);
    assert_eq!(
        lines[0],
        "=== LITE census: map 55, file 1234, Gw.dat loaded ==="
    );
    assert!(
        lines
            .iter()
            .any(|l| l == "farDist: min 320, max 640, mean 480.0")
    );
    assert!(lines.iter().any(|l| l.contains(" NEG")));
    let short = lite(3, &[([0, 0, 0], 0, 10, [1, 2, 3], 200)]);
    let t = census_one(1, 2, Some(&file(LIGHT_CHUNK_ID, &short)), true);
    assert_eq!(t.result, Result::Truncated);
    assert_eq!(t.size_slack, -48);
    let moved = census_one(1, 2, Some(&file(0x2000_0010, &two)), true);
    assert!(moved.found_elsewhere);
    assert_eq!(moved.result, Result::Ok);
    assert_eq!(census_one(1, 0, None, true).result, Result::NoMapFileId);
    assert_eq!(census_one(1, 3, None, true).result, Result::FileUnreadable);
}

/// The arguments: `all` with a budget, a map id, else the current map;
/// the sweep tallies and summarises; the chat's tail line past 16 lights.
/// Catches `ALL` not matched, or the summary heading missing.
#[test]
fn the_sweep_and_its_arguments_are_parsed() {
    let w = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(parse(&w("ALL 20")), CensusArg::All(20));
    assert_eq!(parse(&w("all x")), CensusArg::All(0));
    assert_eq!(parse(&w("248")), CensusArg::One(Some(248)));
    assert_eq!(parse(&w("x")), CensusArg::One(None));
    let two = lite(
        2,
        &[
            ([0, 0, 0], 0, 640, [1, 1, 1], 255),
            ([0, 0, 0], 0, 64, [1, 1, 1], 255),
        ],
    );
    let mut s = Sweep::new(10, true);
    s.resolved = 1;
    s.files_read = 1;
    s.add(&census_one(4, 77, Some(&file(LIGHT_CHUNK_ID, &two)), true));
    let report = s.finish(10, 3);
    assert!(report.iter().any(|l| l == "--- summary ---"));
    assert!(
        report
            .iter()
            .any(|l| l == "total lights: 2; negative intensity: 0; busiest map 4 with 2 lights")
    );
    assert_eq!(further_line(16), None);
    assert_eq!(
        further_line(20).as_deref(),
        Some("[litecensus] 4 further lights are in Eden's log.")
    );
}

/// A map's file is the server's pair,
/// Kryta's behind it, never the mission table's. Catches a return to the table
/// read or Kryta winning over the cache.
#[test]
fn a_map_s_file_is_the_server_pair_then_kryta_s() {
    // Map 5's Kryta pair is 127496; the cache's (a wire pair) overrides it.
    let cache = MapFiles::parse(
        "5	157179	load	12345
",
    );
    let files = cache.with_fallback(&MapFiles::kryta());
    assert_eq!(map_file_of(&files, 5), 157_179, "the cache wins");
    assert_eq!(map_file_of(&files, 10), 13_531, "Kryta fills the rest");
    assert_eq!(map_file_of(&MapFiles::default(), 5), 0, "no pair");
    assert_eq!(map_file_of(&files, 0x1_0005), 0, "past u16");
    let c = census_one(7, map_file_of(&MapFiles::default(), 7), None, true);
    assert_eq!(c.result, Result::NoMapFileId);
}
