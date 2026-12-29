#![no_main]

use eden_assets::map::zones::{
    MAX_ZONE_VERTICES, MIN_ZONE_DEF_RECORD_LEN, MIN_ZONE_RECORD_LEN, ZONE_DEF_LAYER_DISK_LEN,
    ZONE_DEF_MODEL_DISK_LEN,
};
use eden_assets::map::{ZoneLayer, ZonesChunk};
use libfuzzer_sys::fuzz_target;

// The `Zones` chunk — the zone definitions the sky volumes and the foliage
// scatter both select against.
//
// Its walk is the one in this module driven by a `while remaining >= 5` loop
// over tagged sub-records rather than by a fixed sequence, so it has a hang
// surface the fixed-sequence parsers do not: a sub-record that consumes
// nothing would spin. The target's first property is therefore progress —
// libFuzzer's own timeout catches a true hang, and the vertex cap below
// catches the unbounded allocation.
fuzz_target!(|data: &[u8]| {
    let Ok(chunk) = ZonesChunk::parse(data) else {
        return;
    };

    // The client's vertex cap: a zone above it is dropped, not accepted.
    for zone in &chunk.zones {
        assert!(
            zone.polygon.len() <= MAX_ZONE_VERTICES as usize,
            "{} vertices exceeds the cap",
            zone.polygon.len()
        );
    }

    // Allocation bound: every kept zone cost at least `MIN_ZONE_RECORD_LEN`
    // bytes of payload, so the vector is proportional to the input.
    assert!(
        chunk.zones.len().saturating_mul(MIN_ZONE_RECORD_LEN) <= data.len(),
        "{} zones cannot fit in {} bytes",
        chunk.zones.len(),
        data.len()
    );

    // The same bound for the definition table, which allocates from three
    // separate input-derived `u32` counts: the def count, and per def a
    // layer count and a model count. Each is bounded against the remaining
    // payload before it sizes a `Vec`, so the whole table is proportional to
    // the input — this is the property that holds if every one of those
    // checks is present, and fails if any is dropped.
    let def_bytes: usize = chunk
        .defs
        .iter()
        .map(|def| {
            let layers = def.layers.len().saturating_mul(ZONE_DEF_LAYER_DISK_LEN);
            let models = def.model_count().saturating_mul(ZONE_DEF_MODEL_DISK_LEN);
            MIN_ZONE_DEF_RECORD_LEN
                .saturating_add(layers)
                .saturating_add(models)
        })
        .fold(0usize, usize::saturating_add);
    assert!(
        def_bytes <= data.len(),
        "{} definitions claim {def_bytes} bytes from a {}-byte input",
        chunk.defs.len(),
        data.len()
    );

    // The record's one self-consistency rule, which `parse` enforces: a
    // def's model total is the sum of its layers'. A decode that reported
    // success while disagreeing with itself would be a silent desync.
    for def in &chunk.defs {
        let summed: usize = def.layers.iter().map(ZoneLayer::model_count).sum();
        assert_eq!(def.model_count(), summed, "def {} disagrees", def.id);
    }
});
