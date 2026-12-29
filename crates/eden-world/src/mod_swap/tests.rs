//! The swap's scope: which change replaces what.

use super::Replace;

const PACKS: Replace = Replace {
    packs: true,
    models: false,
};
const MODELS: Replace = Replace {
    packs: false,
    models: true,
};

/// A Texture quality change replaces every model texture, blocks over
/// blocks included, and none of the map's; a pack change keeps its rule
/// (RGBA now or before, any owner).
#[test]
fn a_quality_change_replaces_every_model_texture_and_no_map_texture() {
    // (was RGBA, model's), now RGBA
    assert!(
        MODELS.wants((false, true), false),
        "a model's blocks over blocks"
    );
    assert!(
        !MODELS.wants((true, false), true),
        "the map's own go with the map"
    );
    assert!(
        !PACKS.wants((false, true), false),
        "a pack swap skips blocks over blocks"
    );
    assert!(PACKS.wants((false, false), true));
    let noted = [(30, false), (10, true), (20, true), (10, true)];
    assert_eq!(MODELS.files(noted), [10, 20]);
    assert_eq!(PACKS.files(noted), [10, 20, 30]);
}

/// A newer change starts over without losing the running swap's scope; a
/// map load restarts only a quality change's (the models noted after it).
#[test]
fn a_newer_change_or_a_map_load_keeps_the_quality_swap() {
    assert_eq!(Replace::after(None, false, false), None);
    assert_eq!(Replace::after(None, false, true), Some(MODELS));
    let both = Replace {
        packs: true,
        models: true,
    };
    assert_eq!(Replace::after(Some(MODELS), true, false), Some(both));
    assert_eq!(Replace::after(Some(PACKS), false, true), Some(both));
    assert_eq!(MODELS.after_map_load(), Some(MODELS));
    assert_eq!(both.after_map_load(), Some(MODELS));
    assert_eq!(PACKS.after_map_load(), None);
}
