//! What the Armory window and the dolls read of the controlled character.

use eden_client::armory::{Catalog, CostumeSets, Slots};

/// What the Armory window shows of the controlled character
/// (`SessionWorld::armory_view`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArmoryView {
    /// profession (primary), 0 unknown: the drawn one (a restyle's).
    pub profession: u8,
    /// The drawn appearance word: the server's, or the Armory's restyle.
    pub appearance: u32,
    /// The effective slots: real items under the preview.
    pub slots: Slots,
    /// Whether any slot is previewed.
    pub previewing: bool,
    /// The drawn sex index (its icons' composite geometry), 0 unknown.
    pub sex: u8,
}

/// The client's costume tables (`eden_client::armory::CostumeSets::client`),
/// built once.
pub fn costume_sets() -> &'static CostumeSets {
    static SETS: std::sync::LazyLock<CostumeSets> = std::sync::LazyLock::new(CostumeSets::client);
    &SETS
}

/// `labelled` and every armour piece of `EDEN_GAME_DAT`'s archive it does not
/// name; without the archive
/// (reported) the labelled ones alone.
pub fn with_unnamed(labelled: Catalog) -> Catalog {
    // The container first, the archive behind it.
    let dat = crate::profile::game_dat();
    let Ok(source) = eden_client::setup::profile::game_source(None, dat.as_deref()) else {
        return labelled;
    };
    let costumes = costume_sets();
    labelled
        .clone()
        .with_source(&*source, costumes)
        .unwrap_or_else(|error| {
            crate::report(&format_args!("armory: no unnamed pieces ({error})"));
            labelled
        })
}
