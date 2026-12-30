//! The connections loader: GWToolbox's default file, its defaults and reverse
//! rows, and bounded refusal of malformed input.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
#![allow(clippy::float_cmp, reason = "values read from literal JSON")]

use super::*;

/// The embedded file parses: its 441 rows, then one reverse for each two-way
/// row without an exact reverse; one-way rows get none.
#[test]
fn the_default_set_parses_with_its_reverses() {
    let file = DEFAULT_JSON.matches("\"from_map\"").count();
    assert_eq!(file, 441);
    let c = Connections::default_set();
    let rows = c.rows();
    assert!(rows.len() > file);
    let one_way = rows[..file].iter().filter(|r| r.one_way).count();
    assert_eq!(one_way, 55);
    assert!(rows[file..].iter().all(|r| !r.one_way));
    for r in rows.iter().filter(|r| !r.one_way) {
        assert!(
            rows.iter().any(|o| r.is_exact_reverse(o)),
            "no reverse for {r:?}"
        );
    }
    for r in rows.iter().filter(|r| r.one_way) {
        let back = rows
            .iter()
            .any(|o| o.from.map == r.to.map && o.to.map == r.from.map && o.from.pos == r.to.pos);
        assert!(!back, "a one-way row was reversed: {r:?}");
    }
}

/// Missing keys default; a legacy `type` sets both ends; two-way rows get a
/// reverse, one-way rows do not.
///
/// Fails when the reverse synthesis is skipped: 2 rows, not 3.
#[test]
fn rows_default_and_two_way_rows_get_a_reverse() {
    let c = Connections::parse(
        r#"{"connections":[
            {"from_map":1,"from_x":10,"to_map":2,"to_y":-5.5,"type":2},
            {"from_map":3,"to_map":4,"one_way":true,"from_type":3,
             "from_npc":{"agent_id":7,"model_id":9,"name":"NA","agent_kind":1}}
        ]}"#,
    )
    .unwrap();
    let rows = c.rows();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].from.pos, [10.0, 0.0]);
    assert_eq!(rows[0].to.pos, [0.0, -5.5]);
    assert_eq!(
        (rows[0].from.kind, rows[0].to.kind),
        (ConnectionType::Npc, ConnectionType::Npc)
    );
    assert_eq!(
        (rows[1].from.kind, rows[1].to.kind),
        (ConnectionType::Dummy, ConnectionType::Portal)
    );
    assert_eq!(rows[1].from.npc.name, "NA");
    assert_eq!(rows[2].from.map, MapId(2));
    assert_eq!(rows[2].to.map, MapId(1));
}

#[test]
fn a_file_without_connections_is_empty() {
    assert_eq!(Connections::parse("{}").unwrap().rows().len(), 0);
    assert_eq!(
        Connections::parse(r#"{"connections":{}}"#)
            .unwrap()
            .rows()
            .len(),
        0
    );
}

/// Malformed input: a bounded error with an offset, never a panic or a
/// partial set.
#[test]
fn malformed_files_are_refused() {
    for bad in [
        "",
        "{",
        r#"{"connections":[{"from_map":1,}]}"#,
        r#"{"connections":[{"from_map":1e999}]}"#,
        r#"{"connections":[{"from_map":-1}]}"#,
        r#"{"connections":[{"from_map":"x\q"}]}"#,
        r#"{"connections":[]} trailing"#,
        "[[[[[[[[[[[[[[1]]]]]]]]]]]]]]",
    ] {
        assert!(Connections::parse(bad).is_err(), "accepted {bad:?}");
    }
    let huge = " ".repeat(MAX_INPUT_BYTES + 1);
    assert_eq!(Connections::parse(&huge), Err(ConnectionsError::TooLarge));
}
