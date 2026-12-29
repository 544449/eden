#![no_main]

use eden_assets::map::TerrainTextureTable;
use libfuzzer_sys::fuzz_target;

// The `0x2100_0002` terrain texture table.
//
// The parse itself is a walk with no count field, so the interesting surface is
// not `parse` returning `Err` — it is the two RESOLVERS, which take a tile-type
// count supplied by a *different chunk*. That count is the parameter a caller
// gets wrong, so it is drawn from the fuzz data rather than from the table:
// feeding the table's own length back in would only ever exercise the case that
// cannot go out of bounds, which is the case that needs no test.
//
// The property under test is the double bound. `texture_for` must refuse an
// index at or past the tile-type count even when the table is longer (the
// shape where the table carries one entry more than there are tile types), and
// must refuse an index past the table even when the count is larger (a
// malformed map). Checking only one of the two is the defect this reaches.
fuzz_target!(|data: &[u8]| {
    // One leading byte supplies the tile-type count independently of the
    // payload, so the two can disagree — which is exactly the retail shape.
    let Some((&count_byte, payload)) = data.split_first() else {
        return;
    };
    let count = usize::from(count_byte);

    let Ok(table) = TerrainTextureTable::parse(payload) else {
        return;
    };

    // The walk consumes at least six bytes per entry and never rewinds, so this
    // is the allocation bound the module docs promise. A regression that made
    // the parser size a `Vec` from the file rather than from the payload would
    // surface here rather than as an OOM.
    assert!(
        table.len().saturating_mul(6) <= payload.len(),
        "{} entries cannot come out of {} bytes",
        table.len(),
        payload.len()
    );
    assert_eq!(table.len(), table.ids().len());
    assert_eq!(table.is_empty(), table.len() == 0);

    // Every tile type the count admits and the table can serve must resolve,
    // and resolving must agree with indexing `ids()` directly.
    let servable = count.min(table.len());
    for tile in 0..servable {
        let Ok(tile) = u8::try_from(tile) else {
            break;
        };
        let resolved = table
            .texture_for(tile, count)
            .expect("an index inside both bounds must resolve");
        assert_eq!(resolved, table.ids()[usize::from(tile)]);
    }

    // The first index past EITHER bound must not resolve. Both directions are
    // swept rather than only the count, because the two bounds fail
    // independently and a resolver that applied one of them would pass a test
    // that only checked the other.
    for tile in 0u8..=u8::MAX {
        let index = usize::from(tile);
        let inside = index < count && index < table.len();
        assert_eq!(
            table.texture_for(tile, count).is_some(),
            inside,
            "tile {tile} with count {count} and table len {}",
            table.len()
        );
    }

    // `extra_entry` is total over every count, and answers only for the two
    // shapes retail has.
    match table.extra_entry(count) {
        Some(false) => assert_eq!(table.len(), count),
        Some(true) => assert_eq!(table.len(), count.saturating_add(1)),
        None => assert!(table.len() != count && table.len() != count.saturating_add(1)),
    }
});
