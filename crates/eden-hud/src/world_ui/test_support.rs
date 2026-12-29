//! The window tests' fixtures. The desktops: `plain` has one text size, `stepped`
//! five. The `on_` pair takes the resources' own text size.

use std::sync::Arc;

use eden_client::maps::world_map::ZoneMapData;
use eden_client::maps::world_map::tables::MapTables;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::{Landed, StringKey, UiText};
use eden_ui::game::{FrameId, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel, test_support};

pub(crate) fn plain_1280x800() -> Tree {
    test_support::tree([1280, 800])
}

pub(crate) fn stepped_1280x800() -> Tree {
    test_support::stepped_tree([1280, 800])
}

pub(crate) fn stepped_1280x720() -> Tree {
    test_support::stepped_tree([1280, 720])
}

pub(crate) fn stepped_1024x768() -> Tree {
    test_support::stepped_tree([1024, 768])
}

pub(crate) fn on_1280x800(res: &Resources) -> Tree {
    on(res, [1280, 800])
}

pub(crate) fn on_1024x768(res: &Resources) -> Tree {
    on(res, [1024, 768])
}

fn on(res: &Resources, screen: [u32; 2]) -> Tree {
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        screen,
    ))
}

/// 900 maps that are all outposts with a thumbnail and a place on the map.
pub(crate) fn tables() -> MapTables {
    const OUTPOST: u32 = 10;
    let n = 900;
    MapTables {
        zones: vec![
            ZoneMapData {
                kind: OUTPOST,
                icon: [100, 100],
                ..ZoneMapData::default()
            };
            n
        ],
        thumbnails: vec![1; n],
        outposts: vec![[1, 8, 7]; n],
        ..MapTables::default()
    }
}

/// The client's string `key` arrives as `text`.
pub(crate) fn land(res: &mut Resources, key: StringKey, text: &str) {
    let strings = res.strings();
    let _ = strings.get(key);
    let epoch = strings.epoch();
    strings.land(Landed {
        key,
        epoch,
        result: Ok(Arc::new(UiText::from_rich(RichText::from_text(text)))),
    });
}

/// Focuses `field` and types `s` into it.
pub(crate) fn type_into(tree: &mut Tree, field: FrameId, s: &str) {
    tree.set_key_focus(Some(field));
    for c in s.chars() {
        let _ = tree.text(c);
    }
}
