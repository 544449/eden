//! GWToolbox's refill-only pcons (`PconRefiller`, `Pcons.h` 223–256,
//! `PconsWindow.cpp` 380–415): items the Pcons window never uses but, enabled
//! in an outpost with "Refill from storage", tops up from storage to the
//! threshold. Each is hidden until its Visible box is ticked (the
//! constructor's `visible = false`), drawn only outside explorable areas
//! (`PconRefiller::Draw`), counted one point per item of its model
//! (`PointsPerUse`), and warns "Low on …" in an outpost like any pcon.
//!
//! Its enables are their own mask (`EdenPref::PconsRefillersEnabled`, bit
//! [`Refiller::bit`]); its threshold, visible box and place are the Options
//! pcons list's rows (`crate::qol::lists::ListId::Pcons`).
//!
//! Source: transcribed from GWToolbox++ `PconsWindow.cpp` (`dev`
//! `727a07bbb`) and GWCA's `Constants/ItemIDs.h` (the item model ids).

use super::PconItem;
use crate::eden_text::EdenText;

/// One refiller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(missing_docs, reason = "each is named in ROWS with its item")]
pub enum Refiller {
    ResScroll,
    Lockpick,
    Powerstone,
    Seal,
    Honeycomb,
    PumpkinCookie,
    GhostInTheBox,
    Mobstopper,
    Tengu,
    ImperialGuard,
    WarHorn,
    Ghastly,
    Chitinous,
    Amber,
    Arctic,
    Celestial,
    Mystical,
    Demonic,
    Gelatinous,
    Fossilized,
    Jadeite,
    Mischievous,
    Frosty,
    Mercantile,
    Mysterious,
    Zaishen,
}

/// How many refillers there are.
pub const COUNT: usize = 26;
/// Every refiller's [`Refiller::bit`].
pub const ALL_BITS: u32 = (1 << COUNT) - 1;

/// GWToolbox's default threshold (`PconRefiller(…, threshold = 250)`).
const THRESHOLD: u32 = 250;

/// A refiller's row: its `ini` key, its name (the item's), its item model
/// id, its threshold, its icon's model file (`SetModelFileId`, or the model
/// file an item of the model carries; `None`: GWToolbox takes the icon from the
/// item's wiki image, Eden from an item seen, `live_names`), its cell's short
/// label and its name's text.
struct Row(
    &'static str,
    &'static str,
    u32,
    u32,
    Option<u32>,
    EdenText,
    EdenText,
);

/// The rows, in [`Refiller::ALL`]'s order (`PconsWindow.cpp` 380–415).
const ROWS: [Row; COUNT] = [
    Row(
        "resscroll",
        "Scroll of Resurrection",
        26501,
        5,
        Some(0x38458),
        EdenText::PconRefillResScroll,
        EdenText::PconRefillNameResScroll,
    ),
    Row(
        "lockpick",
        "Lockpick",
        22751,
        50,
        Some(0x458BC),
        EdenText::PconRefillLockpick,
        EdenText::PconRefillNameLockpick,
    ),
    Row(
        "pstone",
        "Powerstone of Courage",
        24862,
        5,
        None,
        EdenText::PconRefillPowerstone,
        EdenText::PconRefillNamePowerstone,
    ),
    Row(
        "seal_of_the_dragon_empire",
        "Seal of the Dragon Empire",
        30211,
        5,
        None,
        EdenText::PconRefillSeal,
        EdenText::PconRefillNameSeal,
    ),
    Row(
        "honeycomb",
        "Honeycomb",
        26784,
        THRESHOLD,
        Some(0x212EC),
        EdenText::PconRefillHoneycomb,
        EdenText::PconRefillNameHoneycomb,
    ),
    Row(
        "pumpkin_cookie",
        "Pumpkin Cookie",
        28433,
        THRESHOLD,
        Some(0x52199),
        EdenText::PconRefillPumpkinCookie,
        EdenText::PconRefillNamePumpkinCookie,
    ),
    Row(
        "ghost_in_the_box",
        "Ghost in the Box",
        6368,
        THRESHOLD,
        None,
        EdenText::PconRefillGhostInTheBox,
        EdenText::PconRefillNameGhostInTheBox,
    ),
    Row(
        "everlasting_mobstopper",
        "Everlasting Mobstopper",
        32558,
        THRESHOLD,
        None,
        EdenText::PconRefillMobstopper,
        EdenText::PconRefillNameMobstopper,
    ),
    Row(
        "tengu_support_flare",
        "Tengu Support Flare",
        30209,
        THRESHOLD,
        None,
        EdenText::PconRefillTengu,
        EdenText::PconRefillNameTengu,
    ),
    Row(
        "imperial_guard_reinforcement_order",
        "Imperial Guard Reinforcement Order",
        30210,
        THRESHOLD,
        None,
        EdenText::PconRefillImperialGuard,
        EdenText::PconRefillNameImperialGuard,
    ),
    Row(
        "shining_blade_war_horn",
        "Shining Blade War Horn",
        35126,
        THRESHOLD,
        None,
        EdenText::PconRefillWarHorn,
        EdenText::PconRefillNameWarHorn,
    ),
    Row(
        "ghastly_summoning_stone",
        "Ghastly Summoning Stone",
        32557,
        THRESHOLD,
        None,
        EdenText::PconRefillGhastly,
        EdenText::PconRefillNameGhastly,
    ),
    Row(
        "chitinous_summoning_stone",
        "Chitinous Summoning Stone",
        30959,
        THRESHOLD,
        None,
        EdenText::PconRefillChitinous,
        EdenText::PconRefillNameChitinous,
    ),
    Row(
        "amber_summoning_stone",
        "Amber Summoning Stone",
        30961,
        THRESHOLD,
        None,
        EdenText::PconRefillAmber,
        EdenText::PconRefillNameAmber,
    ),
    Row(
        "arctic_summoning_stone",
        "Arctic Summoning Stone",
        30962,
        THRESHOLD,
        None,
        EdenText::PconRefillArctic,
        EdenText::PconRefillNameArctic,
    ),
    Row(
        "celestial_summoning_stone",
        "Celestial Summoning Stone",
        34176,
        THRESHOLD,
        None,
        EdenText::PconRefillCelestial,
        EdenText::PconRefillNameCelestial,
    ),
    Row(
        "mystical_summoning_stone",
        "Mystical Summoning Stone",
        30960,
        THRESHOLD,
        None,
        EdenText::PconRefillMystical,
        EdenText::PconRefillNameMystical,
    ),
    Row(
        "demonic_summoning_stone",
        "Demonic Summoning Stone",
        30963,
        THRESHOLD,
        Some(0x54991),
        EdenText::PconRefillDemonic,
        EdenText::PconRefillNameDemonic,
    ),
    Row(
        "gelatinous_summoning_stone",
        "Gelatinous Summoning Stone",
        30964,
        THRESHOLD,
        None,
        EdenText::PconRefillGelatinous,
        EdenText::PconRefillNameGelatinous,
    ),
    Row(
        "fossilized_summoning_stone",
        "Fossilized Summoning Stone",
        30965,
        THRESHOLD,
        None,
        EdenText::PconRefillFossilized,
        EdenText::PconRefillNameFossilized,
    ),
    Row(
        "jadeite_summoning_stone",
        "Jadeite Summoning Stone",
        30966,
        THRESHOLD,
        None,
        EdenText::PconRefillJadeite,
        EdenText::PconRefillNameJadeite,
    ),
    Row(
        "mischievous_summoning_stone",
        "Mischievous Summoning Stone",
        31022,
        THRESHOLD,
        None,
        EdenText::PconRefillMischievous,
        EdenText::PconRefillNameMischievous,
    ),
    Row(
        "frosty_summoning_stone",
        "Frosty Summoning Stone",
        31023,
        THRESHOLD,
        None,
        EdenText::PconRefillFrosty,
        EdenText::PconRefillNameFrosty,
    ),
    Row(
        "mercantile_summoning_stone",
        "Mercantile Summoning Stone",
        31154,
        THRESHOLD,
        None,
        EdenText::PconRefillMercantile,
        EdenText::PconRefillNameMercantile,
    ),
    Row(
        "mysterious_summoning_stone",
        "Mysterious Summoning Stone",
        31155,
        THRESHOLD,
        None,
        EdenText::PconRefillMysterious,
        EdenText::PconRefillNameMysterious,
    ),
    Row(
        "zaishen_summoning_stone",
        "Zaishen Summoning Stone",
        31156,
        THRESHOLD,
        Some(0x55768),
        EdenText::PconRefillZaishen,
        EdenText::PconRefillNameZaishen,
    ),
];

impl Refiller {
    /// Every one, in the window's order.
    pub const ALL: [Self; COUNT] = [
        Self::ResScroll,
        Self::Lockpick,
        Self::Powerstone,
        Self::Seal,
        Self::Honeycomb,
        Self::PumpkinCookie,
        Self::GhostInTheBox,
        Self::Mobstopper,
        Self::Tengu,
        Self::ImperialGuard,
        Self::WarHorn,
        Self::Ghastly,
        Self::Chitinous,
        Self::Amber,
        Self::Arctic,
        Self::Celestial,
        Self::Mystical,
        Self::Demonic,
        Self::Gelatinous,
        Self::Fossilized,
        Self::Jadeite,
        Self::Mischievous,
        Self::Frosty,
        Self::Mercantile,
        Self::Mysterious,
        Self::Zaishen,
    ];

    /// Its row.
    #[expect(clippy::indexing_slicing, reason = "`ROWS` has one row per variant")]
    const fn row(self) -> &'static Row {
        &ROWS[self as usize]
    }

    /// Its bit in `EdenPref::PconsRefillersEnabled`.
    #[must_use]
    pub const fn bit(self) -> u32 {
        1 << (self as u32)
    }

    /// Its GWToolbox `ini` name (the Options list's key).
    #[must_use]
    pub const fn key(self) -> &'static str {
        self.row().0
    }

    /// Its name (`chat`: the item's English name), the "Low on …" lines'.
    #[must_use]
    pub const fn chat_name(self) -> &'static str {
        self.row().1
    }

    /// The item model id it counts (`itemID`).
    #[must_use]
    pub const fn model(self) -> u32 {
        self.row().2
    }

    /// Its default threshold.
    #[must_use]
    pub const fn threshold(self) -> u32 {
        self.row().3
    }

    /// Its icon's item model file, where GWToolbox names one.
    #[must_use]
    pub const fn model_file_id(self) -> Option<u32> {
        self.row().4
    }

    /// Its cell's short label (while no icon is drawn).
    #[must_use]
    pub const fn label(self) -> EdenText {
        self.row().5
    }

    /// Its name (`chat`, the Options pcons list's row).
    #[must_use]
    pub const fn name(self) -> EdenText {
        self.row().6
    }

    /// `PointsPerUse`: one per item of its model.
    #[must_use]
    pub const fn points_per_use(self, it: &PconItem) -> u32 {
        if it.model == self.model() { 1 } else { 0 }
    }

    /// The refiller whose [`Self::key`] is `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.key() == key)
    }
}

/// The outpost's "Low on …" / "No more … items found" checks of the
/// refillers (`Pcon::Update` 201–213, as `super::PconsState::low_warnings`):
/// each checked once per map and count.
#[derive(Clone, Debug, Default)]
pub struct RefillerChecks {
    checked: [Option<(Option<u32>, u32)>; COUNT],
}

impl RefillerChecks {
    /// In an outpost, not observing: each refiller of `order` whose map or
    /// count changed, warned when enabled (`enabled`'s bit) under the master
    /// switch: `(refiller, true)` at 0, `(refiller, false)` under its
    /// threshold.
    pub fn low_warnings(
        &mut self,
        w: &super::PconWorld<'_>,
        (master, enabled): (bool, u32),
        order: &[(Refiller, u32)],
    ) -> Vec<(Refiller, bool)> {
        let mut out = Vec::new();
        if w.instance != super::Instance::Outpost || w.observing {
            return out;
        }
        for &(r, threshold) in order {
            let quantity = super::count(r, w.items);
            let at = Some((w.map, quantity));
            let Some(checked) = self.checked.get_mut(r as usize) else {
                continue;
            };
            if *checked == at {
                continue;
            }
            *checked = at;
            if !(master && enabled & r.bit() != 0) {
                continue;
            }
            if quantity == 0 {
                out.push((r, true));
            } else if quantity < threshold {
                out.push((r, false));
            }
        }
        out
    }
}
