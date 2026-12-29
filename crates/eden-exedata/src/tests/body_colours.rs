//! `idiom::body_colour_tables`: the skin and hair colour tables, on the retail builds
//! (`#[ignore]`; set `EDEN_GAME_EXE_DIR`). The search itself is unit-tested beside it.

use crate::idiom::{self, COLOUR_RACE_ROW_LEN, COLOUR_RECORD_LEN};
use crate::pe::PeImage;

/// Every retail executable that holds the tables (`super::retail`; an older
/// build without them is passed over) yields both: a handful of races, a few
/// hundred records each, the extents those counts give, and two sexes that
/// differ. At least one executable holds them.
#[test]
#[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
fn every_retail_build_yields_both_colour_tables() {
    let Some(files) = super::retail::executables() else {
        return;
    };
    let mut found = 0;
    for path in &files {
        let file = path.display();
        let bytes = super::retail::read(path);
        let pe = PeImage::parse(&bytes).unwrap();
        let Ok(t) = idiom::body_colour_tables(&pe) else {
            println!("{file}: no colour tables");
            continue;
        };
        found += 1;
        assert_eq!(t.hair.races, t.skin.races, "{file}");
        assert!(
            (1..=8).contains(&t.hair.races),
            "{file}: {} races",
            t.hair.races
        );
        for k in [t.hair, t.skin] {
            assert!(
                (100..400).contains(&k.record_count),
                "{file}: {}",
                k.record_count
            );
            assert_eq!(k.info.len(), k.races as usize * COLOUR_RACE_ROW_LEN);
            for r in k.records {
                assert_eq!(r.len(), k.record_count as usize * COLOUR_RECORD_LEN);
            }
            assert_ne!(k.records[0], k.records[1], "{file}: the sexes differ");
        }
    }
    assert!(found > 0, "no executable holds the colour tables");
}
