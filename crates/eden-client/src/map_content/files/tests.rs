use std::time::{Duration, Instant};

use super::{
    ANSWER_TIMEOUT, JoinMessage, MANIFEST_TIMEOUT, MapFile, MapFiles, PACE, Recorder, Source,
    Sweep, SweepCommand, SweepEnd,
};

const BUILD: u32 = 12_345;

/// The archive's map containers in these tests.
fn is_map(file: u32) -> bool {
    matches!(file, 157_179 | 156_827 | 127_484)
}

fn load(map_file_id: u32) -> JoinMessage {
    JoinMessage::LoadMap { map_file_id }
}

fn data(map_id: u16) -> JoinMessage {
    JoinMessage::MapData { map_id }
}

fn manifest(kind: u8, mission: u16, files: &[u32]) -> JoinMessage {
    JoinMessage::Manifest {
        kind,
        mission,
        files: files.to_vec(),
    }
}

fn pairs(messages: &[JoinMessage]) -> Vec<(u16, u32, Source)> {
    let mut r = Recorder::new();
    messages
        .iter()
        .filter_map(|m| r.observe(m, BUILD, &is_map))
        .map(|p| (p.map_id, p.file_id, p.source))
        .collect()
}

#[test]
fn map_data_pairs_with_the_next_load_and_reconnect_pairs_alone() {
    assert_eq!(
        pairs(&[
            data(220),
            load(157_179),
            JoinMessage::Reconnect {
                map_id: 214,
                map_file_id: 156_827
            },
        ]),
        vec![
            (220, 157_179, Source::LoadMap),
            (214, 156_827, Source::Reconnect)
        ]
    );
}

#[test]
fn out_of_order_and_repeated_messages_pair_only_what_the_rule_allows() {
    assert_eq!(
        pairs(&[
            // A `405` with no `409` before it.
            load(157_179),
            // A second `405` after the pair consumed the `409`.
            data(4),
            load(127_484),
            load(999),
            // The newest `409` wins.
            data(1),
            data(220),
            load(157_179),
        ]),
        vec![
            (4, 127_484, Source::LoadMap),
            (220, 157_179, Source::LoadMap)
        ]
    );
    // A new link forgets the old link's `409`.
    let mut r = Recorder::new();
    assert_eq!(r.observe(&data(220), BUILD, &is_map), None);
    r.link_changed();
    assert_eq!(r.observe(&load(157_179), BUILD, &is_map), None);
}

#[test]
fn a_manifest_pairs_only_with_exactly_one_map_container() {
    assert_eq!(
        pairs(&[
            manifest(3, 220, &[5, 157_179, 900_000]),
            manifest(0, 4, &[127_484]),
            // Two map containers (mission 4/177's lists), none, a type-2 list.
            manifest(3, 177, &[127_484, 157_179]),
            manifest(3, 9, &[1, 2, 3]),
            manifest(2, 898, &[157_179]),
            JoinMessage::PrefetchBatch(vec![(4, 1)]),
        ]),
        vec![
            (220, 157_179, Source::Manifest),
            (4, 127_484, Source::Manifest)
        ]
    );
}

#[test]
fn the_cache_round_trips_merges_and_survives_damage() {
    let mut table = MapFiles::parse(
        "# comment\n\
         220\t157179\tload\t12345\n\
         not a row\n\
         4\t127484\tmanifest\t12344\textra\n\
         4\t127484\tmanifest\t12344\n\
         5\tx\tload\t1\n\
         6\t1\tsomething\t1\r\n",
    );
    assert_eq!(table.len(), 2);
    assert_eq!(table.malformed(), 4);
    assert_eq!(table.file_of(220), Some(157_179));
    let row = MapFile {
        map_id: 171,
        file_id: 127_484,
        source: Source::Reconnect,
        build: BUILD,
    };
    assert!(table.insert(row));
    assert!(!table.insert(row), "the same row again changes nothing");
    assert_eq!(table.maps_of(127_484), vec![4, 171]);
    let again = MapFiles::parse(&table.to_text());
    assert_eq!(
        again.rows().collect::<Vec<_>>(),
        table.rows().collect::<Vec<_>>()
    );
    assert_eq!(again.malformed(), 0);
    assert!(MapFiles::parse("").is_empty());
}

#[test]
fn the_cache_saves_atomically_and_a_missing_file_loads_empty() {
    let dir = std::env::temp_dir().join(format!("eden-map-files-{}", std::process::id()));
    let path = dir.join("cache").join(super::CACHE_FILE);
    assert!(MapFiles::load(&path).is_empty());
    let mut table = MapFiles::default();
    table.insert(MapFile {
        map_id: 220,
        file_id: 157_179,
        source: Source::LoadMap,
        build: BUILD,
    });
    table.save(&path).expect("saved");
    assert_eq!(MapFiles::load(&path), table);
    let _ = std::fs::remove_dir_all(&dir);
}

/// One sweep step: polls at `now` and returns the command.
fn step(sweep: &mut Sweep, now: Instant) -> Option<SweepCommand> {
    sweep.poll(now)
}

#[test]
fn the_sweep_asks_batch_then_each_mission_at_the_pace() {
    let t0 = Instant::now();
    let mut s = Sweep::new();
    let Some(SweepCommand::RequestBatch(mask)) = step(&mut s, t0) else {
        panic!("a batch first");
    };
    assert!(mask.iter().all(|&b| b == 0), "a fresh cache marks nothing");
    assert_eq!(
        step(&mut s, t0 + Duration::from_secs(1)),
        None,
        "one in flight"
    );
    s.observe(&JoinMessage::PrefetchBatch(vec![(9, 1), (8, 1)]), t0);
    // Not before the pace.
    assert_eq!(step(&mut s, t0 + PACE / 2), None);
    let t1 = t0 + PACE;
    assert_eq!(step(&mut s, t1), Some(SweepCommand::RequestManifest(9)));
    s.observe(&manifest(3, 9, &[157_179]), t1);
    assert_eq!(
        step(&mut s, t1 + PACE),
        Some(SweepCommand::RequestManifest(8))
    );
    s.observe(&manifest(3, 8, &[]), t1 + PACE);
    let Some(SweepCommand::RequestBatch(mask)) = step(&mut s, t1 + PACE * 2) else {
        panic!("the next batch");
    };
    assert_eq!(mask.first(), Some(&0));
    assert_eq!(mask.get(1), Some(&0b11), "missions 8 and 9 marked");
    // The next batch lists only marked missions: complete.
    s.observe(&JoinMessage::PrefetchBatch(vec![(9, 1)]), t1 + PACE * 2);
    assert_eq!(s.end(), Some(SweepEnd::Complete));
    assert_eq!(step(&mut s, t1 + PACE * 10), None);
    assert_eq!(s.sent(), 4);
}

#[test]
fn a_sweep_seeded_with_known_missions_marks_them_and_does_not_ask_for_them() {
    let t0 = Instant::now();
    let mut s = Sweep::with_known([1, 9]);
    let Some(SweepCommand::RequestBatch(mask)) = step(&mut s, t0) else {
        panic!("the first request is a batch");
    };
    assert_eq!(mask.first(), Some(&0b10), "mission 1 marked");
    assert_eq!(mask.get(1), Some(&0b10), "mission 9 marked");
    s.observe(
        &JoinMessage::PrefetchBatch(vec![(1, 1), (2, 1), (9, 1)]),
        t0 + PACE,
    );
    assert_eq!(
        step(&mut s, t0 + PACE * 2),
        Some(SweepCommand::RequestManifest(2))
    );
}

#[test]
fn an_unanswered_manifest_is_skipped_and_three_in_a_row_stop_the_sweep() {
    let t0 = Instant::now();
    let mut s = Sweep::new();
    assert!(matches!(
        step(&mut s, t0),
        Some(SweepCommand::RequestBatch(_))
    ));
    s.observe(
        &JoinMessage::PrefetchBatch(vec![(1, 1), (2, 1), (3, 1), (4, 1), (5, 1)]),
        t0 + PACE,
    );
    let mut now = t0 + PACE * 2;
    assert_eq!(step(&mut s, now), Some(SweepCommand::RequestManifest(1)));
    // Mission 1 never answers: skipped, and the sweep goes on to 2.
    now += MANIFEST_TIMEOUT;
    assert_eq!(step(&mut s, now), Some(SweepCommand::RequestManifest(2)));
    assert_eq!(s.skipped(), 1);
    assert_eq!(s.end(), None);
    // 2 answers: the run of skips resets.
    s.observe(
        &JoinMessage::Manifest {
            kind: 3,
            mission: 2,
            files: Vec::new(),
        },
        now + PACE,
    );
    now += PACE * 2;
    assert_eq!(step(&mut s, now), Some(SweepCommand::RequestManifest(3)));
    for next in [4, 5] {
        now += MANIFEST_TIMEOUT;
        assert_eq!(step(&mut s, now), Some(SweepCommand::RequestManifest(next)));
    }
    now += MANIFEST_TIMEOUT;
    assert_eq!(step(&mut s, now), None);
    assert_eq!(s.end(), Some(SweepEnd::Timeout));
    assert_eq!(s.skipped(), 4);
}

#[test]
fn the_sweep_stops_on_a_timeout_and_on_an_error() {
    let t0 = Instant::now();
    let mut s = Sweep::new();
    assert!(step(&mut s, t0).is_some());
    assert_eq!(step(&mut s, t0 + ANSWER_TIMEOUT), None);
    assert_eq!(s.end(), Some(SweepEnd::Timeout));

    let mut s = Sweep::new();
    assert!(step(&mut s, t0).is_some());
    s.fail();
    assert_eq!(s.end(), Some(SweepEnd::Error));
    s.observe(&JoinMessage::PrefetchBatch(vec![(1, 1)]), t0);
    assert_eq!(step(&mut s, t0 + PACE), None, "nothing after the end");
}

/// Fails on a regenerated table that lost rows, repeats a map id (the map keeps
/// one row, so the line count would exceed it), carries a zero id, or a column
/// the parser does not read.
#[test]
fn the_kryta_table_parses_clean() {
    let table = MapFiles::kryta();
    let lines = super::KRYTA_TABLE
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .count();
    assert_eq!(table.malformed(), 0);
    assert_eq!(table.len(), 144);
    assert_eq!(lines, table.len(), "a map id appears twice");
    assert!(table.rows().all(|r| r.map_id != 0 && r.file_id != 0));
    assert!(table.rows().all(|r| r.source == Source::Kryta));
    assert!(super::KRYTA_TABLE.contains("41da0983de7a5a1dc5e264b6948a58a50058b207"));
}

#[test]
fn a_cache_pair_wins_over_kryta_and_kryta_never_reaches_the_cache_file() {
    let kryta = MapFiles::parse_kryta("220\t1\n221\t157179\n# c\nbad\n5\t0\n0\t5\n6\t7\t8\n");
    assert_eq!(kryta.len(), 2);
    assert_eq!(kryta.malformed(), 4);
    let cache = MapFiles::parse("220\t157179\tload\t12345\n");
    let merged = cache.with_fallback(&kryta);
    assert_eq!(merged.file_of(220), Some(157_179), "the cache wins");
    assert_eq!(merged.source_of(220), Some(Source::LoadMap));
    assert_eq!(merged.file_of(221), Some(157_179), "Kryta fills the gap");
    assert_eq!(merged.source_of(221), Some(Source::Kryta));
    let text = merged.to_text();
    assert!(text.contains("220\t157179\tload"));
    assert!(!text.contains("221\t"), "Kryta rows are not cached: {text}");
}
