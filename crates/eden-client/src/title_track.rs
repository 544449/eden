//! GWToolbox's title tracker (`Widgets/TitleTrackerWidget.cpp`): a
//! progress bar per tracked title, and its order of the Hero window's Titles
//! page. An Eden feature ported from GWToolbox; it reads the title book
//! (`crate::titles`, `243`–`246`) and sends nothing.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`title_max`] | `GetTitleMax` `TitleTrackerWidget.cpp:54`–`:96` |
//! | [`ratio`] | `GetTitleProgressRatio` `:97`–`:118` |
//! | [`compare`], [`hero_order`] | `CompareTitleProgress` `:120`–`:140`; the Hero window's sort override `TitleSortHandler` `:141`–`:175` |
//! | [`hero_bar`] | the override's bars: `SetMax(1000)`, `SetValue(floor(ratio × 1000))` `:162`–`:170` |
//! | [`overlay`] | `TitleProgress::RefreshProgress` `:232`–`:266` |
//! | [`tier_label`] | `RefreshLabels` `:283`–`:285` and the `" (rank)"` of `Draw` `:393`–`:395` |
//! | [`rows`] | `Draw` `:385`–`:390`: which titles draw, in [`compare`]'s order |
//! | [`secondary`] | the faction strip, Kurzick and Luxon (`RefreshProgress` `:210`–`:223`) |
//! | [`titles_for_map`] | `GetTitlesForMap` (`Utils/ToolboxUtils.cpp:106`–`:176`) |
//!
//! The defaults are GWToolbox's (`TitleTrackerWidget.h` `Settings`): the
//! widget hidden (a widget's `visible`), "Hide completed titles" on, the
//! titles for the current map on, the Hero window's order overridden, the
//! progress by overall title, no title picked, bars 24 px.
//!
//! The `ETitle` ids ([`title`]) are GWCA's `TitleID`, checked by name against
//! the retail exe (`title_track::retail`), as are the map ids, and the region
//! and continent columns against named maps. The [`title_max`] caps are
//! GWToolbox's own display constants (not client data).
//!
//! Eden's divergences: GWToolbox re-reads the current map's titles only when
//! a title or faction message arrives (`RefreshTitleProgress` `:199`), so a
//! map change shows the old map's titles until then; Eden reads them each
//! frame. A faction cap of 0 gives no strip (GWToolbox divides by it).
//!
//! Source: transcribed from GWToolbox++ `TitleTrackerWidget.cpp` and
//! `ToolboxUtils.cpp` (`origin/dev` `090f4ef59`, MIT). The ids are GWCA
//! `Constants.h` / `Maps.h` / `Map.h`'s; its names are labels.

use std::cmp::Ordering;

use eden_text::{CONCAT_CODED, TERM_FINAL};

use crate::chat::line::valid;
use crate::titles::{TOP, TitleBook, TitleInv, append_str, numbers, open, text};
use crate::ui_strings::WireText;

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

/// `GW::Constants::TitleID` (GWCA `Constants.h`).
pub mod title {
    /// Hero.
    pub const HERO: u32 = 0;
    /// Tyrian Cartographer.
    pub const TYRIAN_CARTO: u32 = 1;
    /// Canthan Cartographer.
    pub const CANTHAN_CARTO: u32 = 2;
    /// Gladiator.
    pub const GLADIATOR: u32 = 3;
    /// Champion.
    pub const CHAMPION: u32 = 4;
    /// Kurzick.
    pub const KURZICK: u32 = 5;
    /// Luxon.
    pub const LUXON: u32 = 6;
    /// Drunkard.
    pub const DRUNKARD: u32 = 7;
    /// The old Skill Hunter (before hard mode).
    pub const DEPRECATED_SKILL_HUNTER: u32 = 8;
    /// Survivor.
    pub const SURVIVOR: u32 = 9;
    /// Kind of a Big Deal.
    pub const KOABD: u32 = 10;
    /// The old Treasure Hunter (not account bound).
    pub const DEPRECATED_TREASURE_HUNTER: u32 = 11;
    /// The old Wisdom (not account bound).
    pub const DEPRECATED_WISDOM: u32 = 12;
    /// Protector of Tyria.
    pub const PROTECTOR_TYRIA: u32 = 13;
    /// Protector of Cantha.
    pub const PROTECTOR_CANTHA: u32 = 14;
    /// Lucky.
    pub const LUCKY: u32 = 15;
    /// Unlucky.
    pub const UNLUCKY: u32 = 16;
    /// Sunspear.
    pub const SUNSPEAR: u32 = 17;
    /// Elonian Cartographer.
    pub const ELONIAN_CARTO: u32 = 18;
    /// Protector of Elona.
    pub const PROTECTOR_ELONA: u32 = 19;
    /// Lightbringer.
    pub const LIGHTBRINGER: u32 = 20;
    /// Legendary Defender of Ascalon.
    pub const LDOA: u32 = 21;
    /// Commander.
    pub const COMMANDER: u32 = 22;
    /// Gamer.
    pub const GAMER: u32 = 23;
    /// Skill Hunter of Tyria.
    pub const SKILL_HUNTER_TYRIA: u32 = 24;
    /// Vanquisher of Tyria.
    pub const VANQUISHER_TYRIA: u32 = 25;
    /// Skill Hunter of Cantha.
    pub const SKILL_HUNTER_CANTHA: u32 = 26;
    /// Vanquisher of Cantha.
    pub const VANQUISHER_CANTHA: u32 = 27;
    /// Skill Hunter of Elona.
    pub const SKILL_HUNTER_ELONA: u32 = 28;
    /// Vanquisher of Elona.
    pub const VANQUISHER_ELONA: u32 = 29;
    /// Legendary Cartographer.
    pub const LEGENDARY_CARTO: u32 = 30;
    /// Legendary Guardian.
    pub const LEGENDARY_GUARDIAN: u32 = 31;
    /// Legendary Skill Hunter.
    pub const LEGENDARY_SKILL_HUNTER: u32 = 32;
    /// Legendary Vanquisher.
    pub const LEGENDARY_VANQUISHER: u32 = 33;
    /// Sweet Tooth.
    pub const SWEETS: u32 = 34;
    /// Guardian of Tyria.
    pub const GUARDIAN_TYRIA: u32 = 35;
    /// Guardian of Cantha.
    pub const GUARDIAN_CANTHA: u32 = 36;
    /// Guardian of Elona.
    pub const GUARDIAN_ELONA: u32 = 37;
    /// Asura.
    pub const ASURAN: u32 = 38;
    /// Deldrimor.
    pub const DELDRIMOR: u32 = 39;
    /// Ebon Vanguard.
    pub const VANGUARD: u32 = 40;
    /// Norn.
    pub const NORN: u32 = 41;
    /// Master of the North.
    pub const MASTER_OF_THE_NORTH: u32 = 42;
    /// Party Animal.
    pub const PARTY: u32 = 43;
    /// Zaishen.
    pub const ZAISHEN: u32 = 44;
    /// Treasure Hunter.
    pub const TREASURE_HUNTER: u32 = 45;
    /// Wisdom.
    pub const WISDOM: u32 = 46;
    /// Codex: the first title GWToolbox does not track (`Initialize`
    /// `:335`, `i != Codex`).
    pub const CODEX: u32 = 47;
}

/// The titles GWToolbox tracks: `0..Codex`.
pub const COUNT: u32 = title::CODEX;
/// The bits of the low show mask (`EdenPref::TitleShowLow`).
pub const LOW_BITS: u32 = u32::BITS;
/// The high show mask's titles (`COUNT - 32`) as a full mask.
pub const HIGH_ALL: u32 = (1 << (COUNT - LOW_BITS)) - 1;

/// `GW::Constants::MapID` values `GetTitlesForMap` names (GWCA `Maps.h`).
pub mod map {
    /// The Deep.
    pub const THE_DEEP: u32 = 307;
    /// Urgoz's Warren.
    pub const URGOZS_WARREN: u32 = 266;
    /// The Deldrimor maps: Depths of Tyria missions and dungeons, and the
    /// Eye of the North missions with Destroyers (`:116`–`:133`).
    pub const DELDRIMOR: [u32; 18] = [
        673, // A Time for Heroes
        652, // Central Transfer Chamber
        670, // Destruction's Depths, level 1
        671, // level 2
        672, // level 3
        617, // Raven's Point, level 1
        618, // level 2
        619, // level 3
        37,  // Glint's Challenge
        655, // A Gate Too Far, level 1
        656, // level 2
        657, // level 3
        768, // A Gate Too Far (mission)
        658, // The Elusive Golemancer, level 1
        659, // level 2
        660, // level 3
        769, // The Elusive Golemancer (mission)
        760, // Genius Operated Living Enchanted Manifestation
    ];
    /// Grand Court of Sebelkeh (Lightbringer).
    pub const GRAND_COURT_OF_SEBELKEH: u32 = 435;
    /// The Lightbringer maps with Margonites outside the
    /// Desolation and the Domain of Anguish (GWToolbox `ToolboxUtils.cpp`
    /// `GetTitlesForMap`), the Grand Court last.
    pub const LIGHTBRINGER: [u32; 9] = [
        386, // Turai's Procession
        476, // Jennur's Horde
        477, // Nundu Bay
        433, // Dzagonur Bastion
        392, // Yatendi Canyons
        406, // Vehtendi Valley
        399, // Forum Highlands
        419, // The Mirror of Lyss
        GRAND_COURT_OF_SEBELKEH,
    ];
    /// The Vanguard dungeons in Charr territory (`:138`–`:144`).
    pub const VANGUARD: [u32; 6] = [
        560, // Cathedral of Flames, level 1
        567, // level 2
        568, // level 3
        573, // Rragar's Menagerie, level 1
        574, // level 2
        575, // level 3
    ];
}

/// `GW::Region` values (GWCA `Map.h`).
pub mod region {
    /// Ascalon.
    pub const ASCALON: u32 = 2;
    /// The Kurzick lands (Echovald Forest).
    pub const KURZICK: u32 = 9;
    /// The Luxon lands (Jade Sea).
    pub const LUXON: u32 = 10;
    /// The Desolation.
    pub const DESOLATION: u32 = 14;
    /// The Domain of Anguish.
    pub const DOMAIN_OF_ANGUISH: u32 = 16;
    /// The Tarnished Coast.
    pub const TARNISHED_COAST: u32 = 17;
    /// The Far Shiverpeaks.
    pub const FAR_SHIVERPEAKS: u32 = 19;
    /// The Charr Homelands.
    pub const CHARR_HOMELANDS: u32 = 20;
}

/// `GW::Continent` values (GWCA `Map.h`).
pub mod continent {
    /// Elona.
    pub const ELONA: u32 = 4;
    /// The Realm of Torment.
    pub const REALM_OF_TORMENT: u32 = 5;
}

/// The per-mille track's scale (`min(points, 1000) / 1000`).
const MILLE: u32 = 1000;
/// The Hero window's bars under the override: `SetMax(1000)`.
pub const HERO_BAR_MAX: u32 = 1000;
/// "Progress bar height", px (`Settings::progress_bar_height`).
pub const DEFAULT_BAR_PX: u32 = 24;
/// Its least: GWToolbox raises it to the text line's height
/// (`Draw` `:371`); the line is `eden_ui`'s 16 px.
pub const MIN_BAR_PX: u32 = 16;
/// Its most (GWToolbox's input has none).
pub const MAX_BAR_PX: u32 = 64;

/// `GetTitleMax`: the points of the title's last tier as GWToolbox draws
/// overall progress; `None` falls back to the next tier's points.
#[must_use]
pub const fn title_max(t: u32) -> Option<u32> {
    use title::{
        ASURAN, CHAMPION, CODEX, DELDRIMOR, DRUNKARD, GAMER, GLADIATOR, HERO, KOABD, KURZICK,
        LIGHTBRINGER, LUCKY, LUXON, MASTER_OF_THE_NORTH, NORN, PARTY, SUNSPEAR, SURVIVOR, SWEETS,
        TREASURE_HUNTER, UNLUCKY, VANGUARD, WISDOM, ZAISHEN,
    };
    Some(match t {
        DRUNKARD | PARTY | SWEETS | CHAMPION | TREASURE_HUNTER | WISDOM => 10_000,
        SURVIVOR => 1_337_500,
        KOABD => 30,
        LIGHTBRINGER | SUNSPEAR => 50_000,
        ASURAN | DELDRIMOR | VANGUARD | NORN => 160_000,
        MASTER_OF_THE_NORTH => 1_000,
        CODEX | GLADIATOR => 200_000,
        GAMER => 135_000,
        ZAISHEN | HERO => 100_000,
        LUCKY => 2_500_000,
        UNLUCKY => 500_000,
        KURZICK | LUXON => 10_000_000,
        _ => return None,
    })
}

/// `GetTitleProgressRatio(t, inv, current_tier)`: a per-mille track's
/// `min(points, 1000) / 1000`; 1 at the top; 0 with no points; else the
/// points over [`title_max`] (or the next tier's points when it has none or
/// `current_tier`), at most 1.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "GWToolbox's own float division")]
pub fn ratio(t: u32, inv: &TitleInv, current_tier: bool) -> f32 {
    if inv.flags & 1 != 0 {
        return inv.points.min(MILLE) as f32 / MILLE as f32;
    }
    if inv.next_points == TOP {
        return 1.0;
    }
    if inv.points == 0 {
        return 0.0;
    }
    let max = match title_max(t) {
        Some(max) if !current_tier => max,
        _ => inv.next_points,
    };
    let r = inv.points as f32 / max as f32;
    if r < 1.0 { r } else { 1.0 }
}

/// `CompareTitleProgress`: titles below their top first, then the larger
/// [`ratio`], then the smaller id. A title without a row comes after those
/// with one, by its id: a total order.
#[must_use]
pub fn compare(book: &TitleBook, a: u32, b: u32, current_tier: bool) -> Ordering {
    let (Some((ia, _)), Some((ib, _))) = (book.track(a), book.track(b)) else {
        let missing = |t| book.track(t).is_none();
        return missing(a).cmp(&missing(b)).then(a.cmp(&b));
    };
    let (top_a, top_b) = (ia.next_points == TOP, ib.next_points == TOP);
    if top_a != top_b {
        return top_a.cmp(&top_b);
    }
    let (ra, rb) = (ratio(a, &ia, current_tier), ratio(b, &ib, current_tier));
    rb.total_cmp(&ra).then(a.cmp(&b))
}

/// The Hero window's Titles page under GWToolbox's sort override
/// ("Override title sort order in Hero Panel", on): `titles` (the page's
/// rows) in [`compare`]'s order.
pub fn hero_order(book: &TitleBook, titles: &mut [u32], current_tier: bool) {
    titles.sort_by(|&a, &b| compare(book, a, b, current_tier));
}

/// A row's bar under the override: `(floor(ratio × 1000), 1000)`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a ratio in 0..=1 scaled to 0..=1000"
)]
pub fn hero_bar(book: &TitleBook, t: u32, current_tier: bool) -> Option<(u32, u32)> {
    let (inv, _) = book.track(t)?;
    let value = (ratio(t, &inv, current_tier) * HERO_BAR_MAX as f32).floor() as u32;
    Some((value, HERO_BAR_MAX))
}

/// `RefreshProgress`'s overlay: the title's progress text (`points_desc`)
/// with its number as `%str1%`: "x of y" for a tiered count, a tenths
/// percent for a per-mille track (capped at 100.0), else the points. `None`
/// with no row or no progress text (GWToolbox draws no bar then).
#[must_use]
pub fn overlay(book: &TitleBook, t: u32) -> Option<WireText> {
    let (inv, progress) = book.track(t)?;
    if open(progress).is_empty() {
        return None;
    }
    let number = if inv.flags & 3 == 2 {
        let goal = if inv.next_points == TOP {
            inv.tier_points
        } else {
            inv.next_points
        };
        numbers(text::COUNT, &[inv.points, goal])
    } else if inv.flags & 1 != 0 {
        /// Tenths.
        const TEN: u32 = 10;
        let p = inv.points.min(MILLE);
        #[allow(clippy::integer_division, reason = "the percent's whole part")]
        numbers(text::TENTHS, &[p / TEN, p % TEN])
    } else {
        numbers(text::NUMBER, &[inv.points])
    };
    append_str(progress, eden_text::PARAM_SEGMENT_FIRST, &number)
}

/// The right label: the current tier's coded name (its `243` row), then
/// `" (rank)"` when the rank is not 0; `None` without the tier's row.
#[must_use]
pub fn tier_label(book: &TitleBook, t: u32) -> Option<WireText> {
    let (inv, _) = book.track(t)?;
    let (rank, name) = book.tier(inv.tier)?;
    let mut units = open(name).to_vec();
    if rank > 0 {
        units.push(CONCAT_CODED);
        units.extend(crate::qol::lines::literal_body(&format!(" ({rank})"))?);
    }
    units.push(TERM_FINAL);
    valid(&units).then(|| WireText::from_wire(units))
}

/// The faction strip's share: `current / max` (0 with no cap).
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "GWToolbox's own float division")]
pub fn secondary(current: u32, max: u32) -> f32 {
    if max == 0 {
        0.0
    } else {
        current as f32 / max as f32
    }
}

/// `GetTitlesForMap(map)`: the named maps first, then the map's region,
/// then its continent; empty when none applies.
#[must_use]
pub fn titles_for_map(m: u32, region: Option<u32>, continent: Option<u32>) -> &'static [u32] {
    use title::{ASURAN, DELDRIMOR, KURZICK, LIGHTBRINGER, LUXON, NORN, SUNSPEAR, VANGUARD};
    match m {
        map::THE_DEEP => return &[LUXON],
        map::URGOZS_WARREN => return &[KURZICK],
        _ if map::LIGHTBRINGER.contains(&m) => return &[LIGHTBRINGER],
        _ if map::DELDRIMOR.contains(&m) => return &[DELDRIMOR],
        _ if map::VANGUARD.contains(&m) => return &[VANGUARD],
        _ => {}
    }
    // `GetMapInfo(map)` missing: nothing.
    let (Some(r), Some(c)) = (region, continent) else {
        return &[];
    };
    match r {
        region::TARNISHED_COAST => return &[ASURAN],
        region::FAR_SHIVERPEAKS => return &[NORN],
        region::ASCALON | region::CHARR_HOMELANDS => return &[VANGUARD],
        region::DOMAIN_OF_ANGUISH | region::DESOLATION => return &[LIGHTBRINGER],
        region::KURZICK | region::LUXON => return &[KURZICK, LUXON],
        _ => {}
    }
    match c {
        continent::ELONA => &[SUNSPEAR],
        continent::REALM_OF_TORMENT => &[LIGHTBRINGER],
        _ => &[],
    }
}

/// String id 8, `%str1%` alone (the identity template), as a coded string:
/// the shot rows' progress text, so a bar reads its number only.
#[must_use]
pub fn identity_text() -> Vec<u16> {
    /// The identity template's id.
    const IDENTITY: u32 = 8;
    let mut units = eden_text::encode_u32(IDENTITY);
    units.push(TERM_FINAL);
    units
}

/// The `title_tracker` shot page's book (**invented**): Norn mid-way
/// through rank 3, Luxon (its strip from the shot's faction points), Tyria
/// exploration at 64.0 %, Lucky; the tiers' names are literal numerals.
#[must_use]
pub fn shot_book() -> TitleBook {
    use crate::titles::TitleUpdate;
    /// `(title, flags, points, tier, tier points, next points)`.
    const ROWS: [(u32, u32, u32, u32, u32, u32); 4] = [
        (title::NORN, 2, 40_000, 103, 26_000, 80_000),
        (title::LUXON, 2, 1_000_000, 102, 500_000, 2_000_000),
        (title::TYRIAN_CARTO, 1, 640, 101, 0, 1_000),
        (title::LUCKY, 0, 123_456, 101, 100_000, 250_000),
    ];
    /// `(tier, rank, name)`.
    const TIERS: [(u32, u32, &str); 3] = [(101, 1, "I"), (102, 2, "II"), (103, 3, "III")];
    let mut book = TitleBook::default();
    for (tier, rank, name) in TIERS {
        let mut units = crate::qol::lines::literal_body(name).unwrap_or_default();
        units.push(TERM_FINAL);
        book.apply(TitleUpdate::Tier {
            tier,
            flags: 0,
            rank,
            name: units,
        });
    }
    for (t, flags, points, tier, tier_points, next_points) in ROWS {
        book.apply(TitleUpdate::Full {
            title: t,
            inv: TitleInv {
                flags,
                points,
                tier,
                tier_points,
                next_points,
                ..TitleInv::default()
            },
            progress: identity_text(),
            name: Vec::new(),
        });
    }
    book
}

/// Each tracked title's name string id, by title: the labels of the Options
/// page's "Show/Hide Titles" boxes (`TitleTrackerWidget.cpp:492`–`:501`).
#[rustfmt::skip]
pub const NAME_IDS: [u32; COUNT as usize] = [
    0x4023, 0x6b7c, 0x6b84, 0x7d38, 0x7d47, 0x7d56, 0x7d5f, 0x7d68, // 0-7
    0x7d6d, 0x7d77, 0x7d7d, 0x7d81, 0x7d8b, 0x7d95, 0x7d99, 0x9998, // 8-15
    0x99a0, 0xc767, 0xc7cd, 0xc7d6, 0xcff8, 0xd802, 0xdfd4, 0xe174, // 16-23
    0xe55e, 0xe562, 0xe567, 0xe56b, 0xe570, 0xe574, 0xe578, 0xe57c, // 24-31
    0xe580, 0xe584, 0xe183, 0xf126, 0xf12a, 0xf12e, 0x111c5, 0x111d2, // 32-39
    0x111df, 0x111ec, 0x119c9, 0x13d29, 0x142ac, 0x1482b, 0x14835, // 40-46
];

/// `t`'s bit in the two show masks (`TitleShowLow`, `TitleShowHigh`).
#[must_use]
pub const fn picked(low: u32, high: u32, t: u32) -> bool {
    if t < LOW_BITS {
        low & (1 << t) != 0
    } else {
        t < COUNT && high & (1 << t.saturating_sub(LOW_BITS)) != 0
    }
}

/// What picks the drawn titles (the widget's settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection<'a> {
    /// The two show masks ([`picked`]).
    pub show: [u32; 2],
    /// The current map's titles ([`titles_for_map`]; empty when
    /// "Automatically show title progress for current map" is off).
    pub auto: &'a [u32],
    /// "Hide completed titles".
    pub hide_completed: bool,
    /// "Show progress by … current tier" (GWToolbox's
    /// `show_overall_title_progress`, passed as `current_tier`).
    pub current_tier: bool,
}

/// One drawn title.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRow {
    /// The title id.
    pub title: u32,
    /// The bar's fill, 0..=1.
    pub percent: f32,
    /// The faction strip's share (0: none).
    pub secondary: f32,
    /// The text over the bar ([`overlay`]).
    pub overlay: WireText,
    /// The right label ([`tier_label`]).
    pub tier: Option<WireText>,
}

/// `Draw`'s rows: every title below [`COUNT`] with a progress text, picked
/// or the map's, not completed when they hide, in [`compare`]'s order.
/// `faction` is `[(current, max); 2]`, Kurzick then Luxon.
#[must_use]
pub fn rows(book: &TitleBook, sel: &Selection<'_>, faction: [(u32, u32); 2]) -> Vec<TrackRow> {
    // Only titles with a row: one without has nothing to draw.
    let mut ids: Vec<u32> = (0..COUNT)
        .filter(|&t| picked(sel.show[0], sel.show[1], t) || sel.auto.contains(&t))
        .filter(|&t| book.track(t).is_some())
        .collect();
    hero_order(book, &mut ids, sel.current_tier);
    ids.into_iter()
        .filter_map(|t| {
            let (inv, _) = book.track(t)?;
            let percent = ratio(t, &inv, sel.current_tier);
            // GWToolbox's `percent == 1.f` ([`ratio`] is at most 1).
            if sel.hide_completed && percent >= 1.0 {
                return None;
            }
            let secondary = match t {
                title::KURZICK => secondary(faction[0].0, faction[0].1),
                title::LUXON => secondary(faction[1].0, faction[1].1),
                _ => 0.0,
            };
            Some(TrackRow {
                title: t,
                percent,
                secondary,
                overlay: overlay(book, t)?,
                tier: tier_label(book, t),
            })
        })
        .collect()
}
