//! The Skills and Attributes window's model (the deck builder), opened by the
//! bound action [`TOGGLE_ACTION`] (`K`).
//!
//! What the window reads, here as one [`CharacterSheet`] per agent:
//!
//! | What | Here |
//! |---|---|
//! | attribute levels, free and total points (`54`–`59`) | [`CharacterSheet::levels`], [`CharacterSheet::bonus`], [`CharacterSheet::total`] |
//! | the attribute costs | [`CharacterSheet::attribute_lines`] |
//! | the attribute-point table | [`ATTRIB_COST`] |
//! | the raise button's state | [`AttributeLine::inc`], [`inc_enabled`] |
//! | the rank in effect against the bought rank | [`AttributeLine::effective`], [`AttributeLine::level`] |
//! | the learned skills (`219`) | [`CharacterSheet::learned`] |
//! | the skill list's groupings ([`grouping`]) | [`CharacterSheet::groups_by`] |
//! | the profession drop list | [`CharacterSheet::secondary_choices`] |
//!
//! The attribute spend (the attribute buttons' click → `CtoS 15 / 14`),
//! the secondary profession and the skill placement (`CtoS 92 SkillSetHotKey`)
//! come out as [`SkillsWindowCommand`]s the host sends; the sheet applies an
//! attribute change itself and keeps it pending until the server's `54`
//! ([`attrib_mods`]).
//!
//! **OURS**: [`CharacterSheet::mock`] (the offline demo's sheets, invented
//! ranks and bonuses); the learned set without a `219` is every table skill of
//! the two professions that is not another record's `PvP` alias. The list's
//! order is the host's (it compares the resolved names, ascending).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::skill::{ATTRIB_FLAG_PRIMARY_ONLY, DescribeContext, SkillData, SkillId, SkillRecord};
use crate::skillbar::sealed::SealedDeck;

// The pending attribute changes.
pub mod attrib_mods;
// The Signet of Capture dialog.
pub mod capture;
pub mod grouping;
// The skill tome window.
pub mod tome;

/// The bound action that toggles the window.
pub const TOGGLE_ACTION: u16 = 0x8f;

/// The window's strings (string ids).
pub mod text {
    /// The caption.
    pub const TITLE: u32 = 0x8c2e;
    /// The caption in a costume mission.
    pub const COSTUME_TITLE: u32 = 0x1_345e;
    /// The caption with the posse roster shown: `encode(0xca3c, 10,
    /// title, 11, the agent's coded name)`.
    pub const TITLE_WITH_AGENT: u32 = 0xca3c;
    /// The chat line as the window opens in a sealed mission: the list is
    /// restricted there.
    pub const SEALED_NOTE: u32 = 0x1_43b7;
    /// The help over the bar where skills cannot be equipped …
    pub const NOT_IN_OUTPOST: u32 = 0xaa95;
    /// … in a costume mission.
    pub const NOT_IN_COSTUME_MISSION: u32 = 0x1_345d;
    /// The help in place of an empty list.
    pub const EMPTY_LIST: u32 = 0xaa96;
    /// The label before the profession drop list.
    pub const PROFESSION_LABEL: u32 = 0xac81;
    /// A drop-list entry for a secondary: `encode(0xac82, 10, primary,
    /// 11, secondary)`.
    pub const PROFESSION_PAIR: u32 = 0xac82;
    /// The attributes header: the encoding `(0xe189, 1, avail, 2, total)`.
    pub const POINTS: u32 = 0xe189;
    /// The header with no agent: the encoding `(3)`.
    pub const NO_AGENT: u32 = 3;
    /// The skill list's title: `encode(0xac80, 10,
    /// the agent's coded name)` ("`<name>`'s Skills").
    pub const SKILLS_OF: u32 = 0xac80;
    /// A list group's header: the encoding `(0xe9b9, 10, name, 1, count)`.
    pub const GROUP_HEADING: u32 = 0xe9b9;
    /// The group of skills with neither an attribute nor a title.
    pub const NO_ATTRIBUTE: u32 = super::grouping::text::NO_ATTRIBUTE;
}

/// The prefs the window reads.
pub mod pref {
    /// The attributes pane is open.
    pub const ATTRIBUTES_OPEN: u32 = 0xb;
    /// The skills pane's toggle button.
    pub const SKILLS_OPEN: u32 = 0xc;
    /// "Spend Attribute Points": cleared when the window opens with its attributes
    /// pane shown.
    pub const SPEND_POINTS: u32 = 0x31;
    /// The skill list's sort (grouping) method.
    pub const SORT_METHOD: u32 = 0x11;
    /// The skill list's view mode.
    pub const VIEW_MODE: u32 = 0x12;
}

/// The attribute-point costs, cumulative: entry `level` is what ranks
/// `0..level` cost together. Raising rank `level` costs the difference of
/// its neighbours ([`points_inc`]; none at the top rank), lowering refunds
/// the rank below's ([`points_dec`]).
///
/// Source: GWToolbox++ `GWToolboxdll/Utils/TeamBuildEncoder.h` `kAttrCost` (MIT).
pub const ATTRIB_COST: [u32; 13] = [0, 1, 3, 6, 10, 15, 21, 28, 37, 48, 61, 77, 97];

/// The highest rank points buy.
pub const MAX_BOUGHT_RANK: u32 = 12;

/// Mission flag `0x40000`: raising is then allowed only with no
/// map.
pub const MISSION_FLAG_NO_RAISE_IN_MAP: u32 = 0x4_0000;

/// The professions the drop list walks (`for i in 0..11`).
pub const PROFESSION_COUNT: u8 = 11;

/// What raising rank `level` costs: `None` at the top (`-1`) or past the table.
#[must_use]
pub fn points_inc(level: u32) -> Option<u32> {
    let i = usize::try_from(level).ok()?;
    let next = *ATTRIB_COST.get(i.checked_add(1)?)?;
    next.checked_sub(*ATTRIB_COST.get(i)?)
}

/// What lowering rank `level` refunds.
#[must_use]
pub fn points_dec(level: u32) -> u32 {
    level.checked_sub(1).and_then(points_inc).unwrap_or(0)
}

/// What ranks `0..level` cost together.
#[must_use]
pub fn rank_cost(level: u32) -> u32 {
    (0..level.min(MAX_BOUGHT_RANK)).filter_map(points_inc).sum()
}

/// Whether the raise is enabled: the cost is affordable, and a map with mission
/// flag [`MISSION_FLAG_NO_RAISE_IN_MAP`] forbids it.
#[must_use]
pub const fn inc_enabled(cost: u32, avail: u32, mission_flags: u32, map: u32) -> bool {
    cost <= avail && (mission_flags & MISSION_FLAG_NO_RAISE_IN_MAP == 0 || map == 0)
}

/// One attribute row (its two buttons, `Level` and `Name`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeLine {
    /// The attribute id.
    pub attribute: u8,
    /// The bought rank.
    pub level: u32,
    /// The rank in effect (runes, headgear, …), what the `Level` box shows;
    /// above [`Self::level`] it draws blue, below red.
    pub effective: u32,
    /// The raise's cost; `None` hides the button (`-1`: the top, another
    /// profession's, or primary-only on a secondary).
    pub inc: Option<u32>,
    /// The refund; the button shows at rank 1 and up (Assumed).
    pub dec: u32,
}

/// A list group: the sort method and the grouping function's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupKey {
    /// The skill list's sort method ([`grouping::sort`]).
    pub sort: u32,
    /// The grouping function's code.
    pub code: u32,
}

impl GroupKey {
    /// Whether this is an attribute's group of the attribute sort (codes below
    /// [`grouping::NO_ATTRIBUTE_CODE`]).
    #[must_use]
    pub const fn is_attribute(self) -> bool {
        self.sort == grouping::sort::ATTRIBUTE && self.code < grouping::NO_ATTRIBUTE_CODE
    }
}

/// One agent's group-open memory.
///
/// - a group with a record answers it; without one, by attribute an attribute's
///   group is **closed** and the others open; every other sort, open.
/// - an attribute update keeps one bit per attribute, "the bought rank is not 0";
///   when it flips, the group is recorded open (points now) or closed (none now).
///   The first update turns every attribute with points open.
/// - the header's expander flips the record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupMemory {
    records: BTreeMap<GroupKey, bool>,
    ranked: BTreeSet<u8>,
}

impl GroupMemory {
    /// The group is open for the attribute grouping.
    #[must_use]
    pub fn is_open(&self, key: GroupKey) -> bool {
        self.records
            .get(&key)
            .copied()
            .unwrap_or(!key.is_attribute())
    }

    /// Opens or closes the group.
    pub fn toggle(&mut self, key: GroupKey) {
        let open = self.is_open(key);
        self.records.insert(key, !open);
    }

    /// `attribute`'s bought rank is now `rank`.
    pub fn on_attrib(&mut self, attribute: u8, rank: u32) {
        let ranked = rank != 0;
        if ranked == self.ranked.contains(&attribute) {
            return;
        }
        if ranked {
            self.ranked.insert(attribute);
        } else {
            self.ranked.remove(&attribute);
        }
        let key = GroupKey {
            sort: grouping::sort::ATTRIBUTE,
            code: u32::from(attribute),
        };
        self.records.insert(key, ranked);
    }

    /// [`Self::on_attrib`] for every attribute of `levels`, and rank 0 for a
    /// ranked one no longer in it.
    pub fn sync(&mut self, levels: &BTreeMap<u8, u32>) {
        let gone: Vec<u8> = self
            .ranked
            .iter()
            .copied()
            .filter(|a| !levels.contains_key(a))
            .collect();
        for attribute in gone {
            self.on_attrib(attribute, 0);
        }
        for (&attribute, &rank) in levels {
            self.on_attrib(attribute, rank);
        }
    }
}

/// One list group, its skills in id order (the host sorts by name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillGroup {
    /// The grouping.
    pub key: GroupKey,
    /// The group's sort key (groups order by the key, then the name).
    pub sort_key: u32,
    /// The group's name.
    pub name: grouping::GroupName,
    /// The skills, ids ascending.
    pub skills: Vec<SkillId>,
}

/// An order the window gives; the host sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillsWindowCommand {
    /// `CtoS 15 AttribInc` `(agent, sequence, attribute)`.
    AttribInc {
        /// The agent.
        agent: u32,
        /// The attribute id.
        attribute: u8,
        /// The pending change's sequence ([`attrib_mods`]).
        sequence: u32,
    },
    /// `CtoS 14 AttribDec`.
    AttribDec {
        /// The agent.
        agent: u32,
        /// The attribute id.
        attribute: u8,
        /// The pending change's sequence ([`attrib_mods`]).
        sequence: u32,
    },
    /// `CtoS 92 SkillSetHotKey` `(agent, slot, skill, copy)`.
    SetHotKey {
        /// The agent.
        agent: u32,
        /// The slot, `0..8`.
        slot: u8,
        /// The skill.
        skill: SkillId,
        /// The copy ([`CharacterSheet::place`] step 3; 0 for a clear).
        copy: u32,
    },
    /// The drop list's change of secondary profession.
    SetSecondary {
        /// The agent.
        agent: u32,
        /// The profession.
        profession: u8,
    },
}

/// The bar's slot count.
pub const SLOTS: usize = 8;

/// The attribute-id count (ids `0..=0x32`).
pub const ATTRIB_COUNT: u8 = 0x33;

/// One agent's attributes and skills as the window shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharacterSheet {
    /// The agent.
    pub agent: u32,
    /// The primary profession.
    pub primary: u8,
    /// The secondary profession (0: none).
    pub secondary: u8,
    /// The unlocked professions: bit `i` = profession `i` may be the secondary
    /// (`0x7ff` for a hero).
    pub unlocked: u32,
    /// The total attribute points.
    pub total: u32,
    /// Bought ranks by attribute id (absent = 0).
    pub levels: BTreeMap<u8, u32>,
    /// What equipment adds to a rank (the rank in effect less the bought rank).
    pub bonus: BTreeMap<u8, u32>,
    /// The learned skills.
    pub learned: BTreeSet<SkillId>,
    /// The learned skills' copies where `220` / `221` gave
    /// a count (absent = 1).
    pub copies: BTreeMap<SkillId, u32>,
    /// The equipped bar, by slot.
    pub bar: [SkillId; SLOTS],
    /// Each slot's copy index (`217` / `218`), 0 for an empty slot.
    pub bar_copies: [u32; SLOTS],
    /// The list shows each skill's `PvP` version
    /// ([`lists_pvp_versions`] for the map; [`Self::list_row`]).
    pub pvp_versions: bool,
    /// The server's attribute list (the ids `58 Attribs` / `59 AttribUpdate`
    /// named) once one arrived; `None` is the offline mock's sheet. A served
    /// sheet shows and changes only these (`Self::served_attribs`).
    pub served: Option<BTreeSet<u8>>,
    /// `56 AttribPointsAvail`, the served sheet's free points; `None` computes
    /// them ([`Self::avail`]).
    pub served_avail: Option<u32>,
    /// The changes sent and not yet acknowledged, already in the
    /// values above ([`attrib_mods`]).
    pub attrib_mods: attrib_mods::AttribMods,
    /// The shared-elites mission bit ([`mission_shares_elites`]) as the
    /// attribute rules read it: every
    /// profession's attributes are raisable and listed
    /// ([`Self::attribute_lines`]).
    pub all_attributes: bool,
    /// The player's sheet in a sealed mission: what it lists and places in
    /// place of the learned skills.
    pub sealed: Option<SealedPool>,
    /// A costume mission, which gives the bar: only its skills are listed.
    pub costume_mission: bool,
}

/// A sealed mission's pool as the Skills window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedPool {
    /// The day's skills.
    pub deck: Arc<SealedDeck>,
    /// Every profession's, not only what the character can equip.
    pub all: bool,
}

/// Attribute profession `0xb`: attributes 26-28 and the title tracks, which the
/// shared-elites mode never opens nor lists.
const ATTRIB_PROF_NONE: u8 = 0xb;

/// The mission flags' bit that makes the Skills list show `PvP`
/// versions (the team-map bit, `maps::mission_map::FLAG_TEAM_MAP`).
const PVP_LIST_FLAG: u32 = 0x4_0000;
/// The type's value that does the same.
const PVP_LIST_TYPE: u32 = 4;

/// Whether the Skills list shows `PvP` versions on a map of mission `kind` and
/// `flags`: `flags & 0x40000 != 0`, else `kind == 4`. `None` (no map yet): no.
#[must_use]
pub fn lists_pvp_versions(row: Option<(u32, u32)>) -> bool {
    row.is_some_and(|(kind, flags)| flags & PVP_LIST_FLAG != 0 || kind == PVP_LIST_TYPE)
}

/// The elite flag.
const FLAG_ELITE: u32 = crate::skillbar::data::flag::ELITE;
/// Flag bit `0x10`: a skill [`check_compatible`] lets share the bar with
/// itself.
const FLAG_DUPLICABLE: u32 = 0x10;
/// Flag bit `0x80000`: `PvE`-only skills; at most three on a bar
/// ([`check_compatible`]).
const FLAG_PVE_ONLY: u32 = crate::skillbar::data::flag::PVE_ONLY;
/// The `PvE`-only skills a bar keeps (the new one included).
const PVE_ONLY_MAX: u32 = 3;
/// Titles 5 and 6: the two allegiance titles; a skill of one clears the other's
/// from the bar.
const ALLEGIANCE_TITLES: [u8; 2] = [5, 6];
/// The fixed alias when placing from the list: id `0xbfc` is placed as `0x19b`.
const ACQUIRE_FIXED_ALIAS: (u32, u32) = (0xbfc, 0x19b);

/// The placed id: the record's alias when it is a skill and the flag `0x400000`
/// is set, then `0xbfc` → `0x19b`.
#[must_use]
pub fn acquire_alias(data: &SkillData, skill: SkillId) -> SkillId {
    let mut id = skill;
    if let Some(r) = data.get(skill)
        && r.flags.has(crate::skill::SkillFlags::PVP_ALIASED)
        && data.get(SkillId(r.pvp_alias)).is_some()
    {
        id = SkillId(r.pvp_alias);
    }
    if id.0 == ACQUIRE_FIXED_ALIAS.0 {
        id = SkillId(ACQUIRE_FIXED_ALIAS.1);
    }
    id
}

/// `skill`'s `PvP` version: its alias when that names a skill and the record is
/// not itself a `PvP` version (flag bit `0x400000` clear); else the skill.
#[must_use]
pub fn pvp_version(data: &SkillData, skill: SkillId) -> SkillId {
    match data.get(skill) {
        Some(r)
            if !r.flags.has(crate::skill::SkillFlags::PVP_ALIASED)
                && data.get(SkillId(r.pvp_alias)).is_some() =>
        {
            SkillId(r.pvp_alias)
        }
        _ => skill,
    }
}

/// Whether [`template_row`] shows `0x19b` as `0xbfc` on `mission` (fifteen
/// missions; Assumed: they are the sealed decks).
const fn swaps_fixed_alias(mission: u32) -> bool {
    matches!(mission, 0x31c | 0x337..=0x344)
}

/// The skill a template's preview shows for the template's `skill` on a map
/// whose skills show as `PvP` versions ([`lists_pvp_versions`]): that version,
/// and `0x19b` as `0xbfc` on some missions. The template keeps its own skill.
#[must_use]
pub fn template_row(data: &SkillData, skill: SkillId, mission: Option<u32>) -> SkillId {
    let shown = pvp_version(data, skill);
    if shown.0 == ACQUIRE_FIXED_ALIAS.1 && mission.is_some_and(swaps_fixed_alias) {
        return SkillId(ACQUIRE_FIXED_ALIAS.0);
    }
    shown
}

/// `MapData`'s seventh field: non-zero sets the shared-elites bit (nothing
/// clears it). `None` (not carried): clear. Assumed: each join starts clear.
#[must_use]
pub fn mission_shares_elites(map_data_tail: Option<u8>) -> bool {
    map_data_tail.is_some_and(|t| t != 0)
}

/// Whether the bar shares elites: the mission bit ([`mission_shares_elites`])
/// set and the bar the player's own (`agent` non-zero and the controlled agent)
/// — a hero's bar keeps one elite.
#[must_use]
pub fn bar_shares_elites(mission_bit: bool, agent: u32, player: u32) -> bool {
    mission_bit && agent != 0 && agent == player
}

/// The slots placing `skill` on `hot_key` clears, walked from slot 7 down. For
/// a slot holding another skill: both elite, `share_elites` clear and the slot
/// not `hot_key` → masked; else both `PvE`-only, the slot not `hot_key`, and
/// the third such slot met → masked; else one of the two allegiance titles
/// against the other → masked. A slot holding `skill` itself is masked unless
/// the skill has flag `0x10`, then tested as above.
#[must_use]
pub fn check_compatible(
    data: &SkillData,
    skill: SkillId,
    hot_key: u8,
    bar: &[SkillId; SLOTS],
    share_elites: bool,
) -> u8 {
    /// The bar's last slot.
    const LAST: u8 = 7;
    let Some(own) = data.get(skill) else {
        return 0;
    };
    let mut mask = 0u8;
    let mut pve = 0u32;
    for (slot, &other) in (0..=LAST).zip(bar.iter()).rev() {
        if other == skill && own.flags.0 & FLAG_DUPLICABLE == 0 {
            mask |= 1 << slot;
            continue;
        }
        let Some(o) = data.get(other) else {
            continue;
        };
        let both = |bit: u32| own.flags.0 & bit != 0 && slot != hot_key && o.flags.0 & bit != 0;
        // The `PvE` count moves only past the elite test.
        let elite = !share_elites && both(FLAG_ELITE);
        let pve_full = !elite && both(FLAG_PVE_ONLY) && {
            pve = pve.saturating_add(1);
            pve >= PVE_ONLY_MAX
        };
        let [kurzick, luxon] = ALLEGIANCE_TITLES;
        let allegiance = (own.title == kurzick && o.title == luxon)
            || (own.title == luxon && o.title == kurzick);
        let hit = elite || pve_full || allegiance;
        if hit {
            mask |= 1 << slot;
        }
    }
    mask
}

/// A hero's unlocked professions (`0x7ff`).
pub const HERO_UNLOCKED: u32 = 0x7ff;
/// A level-20 character with every point (invented).
const MOCK_TOTAL: u32 = 200;
/// The mock's ranks for the primary's attributes, in table order, then the
/// secondary's first (invented).
const MOCK_PRIMARY_RANKS: [u32; 3] = [12, 9, 6];
/// The secondary's first attribute's rank.
const MOCK_SECONDARY_RANK: u32 = 5;
/// The mock's equipment bonus on the primary's first attribute (a superior
/// rune and a headpiece, invented).
const MOCK_BONUS: u32 = 4;

impl CharacterSheet {
    /// The offline demo's sheet (**OURS**, invented): `primary` /
    /// `secondary`, `MOCK_TOTAL` points, ranks from `MOCK_PRIMARY_RANKS`
    /// / `MOCK_SECONDARY_RANK`, `MOCK_BONUS` on the first attribute,
    /// every table skill of the two professions learned, and the first eight
    /// of the list on the bar.
    #[must_use]
    pub fn mock(data: &SkillData, agent: u32, primary: u8, secondary: u8) -> Self {
        let mut levels = BTreeMap::new();
        let mut bonus = BTreeMap::new();
        for (attribute, rank) in data.attributes_of(primary).zip(MOCK_PRIMARY_RANKS) {
            if levels.is_empty() {
                bonus.insert(attribute, MOCK_BONUS);
            }
            levels.insert(attribute, rank);
        }
        if let Some(attribute) = data.attributes_of(secondary).next() {
            levels.insert(attribute, MOCK_SECONDARY_RANK);
        }
        let mut sheet = Self {
            agent,
            primary,
            secondary,
            unlocked: HERO_UNLOCKED,
            total: MOCK_TOTAL,
            levels,
            bonus,
            learned: BTreeSet::new(),
            copies: BTreeMap::new(),
            bar: [SkillId(0); SLOTS],
            bar_copies: [0; SLOTS],
            pvp_versions: false,
            served: None,
            served_avail: None,
            attrib_mods: attrib_mods::AttribMods::default(),
            all_attributes: false,
            sealed: None,
            costume_mission: false,
        };
        sheet.learned = sheet.profession_skills(data);
        let first: Vec<SkillId> = sheet
            .groups(data)
            .into_iter()
            .flat_map(|g| g.skills)
            .take(SLOTS)
            .collect();
        for (slot, skill) in sheet.bar.iter_mut().zip(first) {
            *slot = skill;
        }
        sheet
    }

    /// Every table skill of the two professions that is not another record's
    /// `PvP` alias (**OURS**: the learned set without a `219`).
    #[must_use]
    pub fn profession_skills(&self, data: &SkillData) -> BTreeSet<SkillId> {
        let records = (1u32..).map_while(|i| data.get(SkillId(i)));
        let aliases: BTreeSet<u32> = records
            .clone()
            .map(|r| r.pvp_alias)
            .filter(|&a| a != 0)
            .collect();
        records
            .filter(|r| self.is_own(r.profession) && !aliases.contains(&r.id.0))
            .map(|r| r.id)
            .collect()
    }

    /// Whether `profession` is the primary or the secondary.
    fn is_own(&self, profession: u8) -> bool {
        profession != 0 && (profession == self.primary || profession == self.secondary)
    }

    /// The professions shown, primary first.
    fn professions(&self) -> impl Iterator<Item = u8> {
        let second =
            (self.secondary != 0 && self.secondary != self.primary).then_some(self.secondary);
        std::iter::once(self.primary).chain(second)
    }

    /// The bought rank of `attribute`.
    #[must_use]
    pub fn level(&self, attribute: u8) -> u32 {
        self.levels.get(&attribute).copied().unwrap_or(0)
    }

    /// The rank in effect: the bought rank and the equipment's bonus.
    #[must_use]
    pub fn effective(&self, attribute: u8) -> u32 {
        self.level(attribute)
            .saturating_add(self.bonus.get(&attribute).copied().unwrap_or(0))
    }

    /// The free points: the total less what the ranks cost.
    #[must_use]
    pub fn avail(&self) -> u32 {
        if let Some(avail) = self.served_avail {
            return avail;
        }
        let spent: u32 = self.levels.values().map(|&l| rank_cost(l)).sum();
        self.total.saturating_sub(spent)
    }

    /// The attributes the list shows: [`Self::owned_attribs`], or with the
    /// shared-elites bit ([`Self::all_attributes`]) every attribute of a
    /// profession other than `0xb`.
    fn served_attribs(&self, data: &SkillData) -> Vec<u8> {
        let owned = self.owned_attribs(data);
        if !self.all_attributes {
            return owned;
        }
        // With the bit the list has a row
        // for every attribute whose profession is not `0xb`, keyed
        // `group << 9 | notOwned << 8 | attribute` (group 0 the primary's,
        // 1 the secondary's, 2 the rest). Assumed: ascending. A row stays when
        // the server drops its attribute at rank 0.
        let group = |a: u8| match data.attribute_profession(a) {
            Some(p) if p == self.primary => 0_u32,
            Some(p) if p == self.secondary && p != 0 => 1,
            _ => 2,
        };
        let mut all: Vec<u8> = (0..ATTRIB_COUNT)
            .filter(|&a| {
                data.attribute_profession(a)
                    .is_some_and(|p| p != ATTRIB_PROF_NONE)
            })
            .collect();
        all.sort_by_key(|&a| {
            (group(a) << 9) | (u32::from(!owned.contains(&a)) << 8) | u32::from(a)
        });
        all
    }

    /// The attributes the agent has: every attribute of the primary, then the
    /// secondary's except a primary-only one (attribute flag bit 1), rank 0
    /// included; an attribute the server named stays while it holds a rank
    /// (bought or in effect non-zero), else one of neither profession, or
    /// primary-only of the secondary, is dropped (not a served-only list).
    /// **Not modelled**: the controlled player's chapter mask on each
    /// profession's chapter; Eden lists every chapter's. The order is Eden's:
    /// the primary's, the secondary's, then the rest.
    fn owned_attribs(&self, data: &SkillData) -> Vec<u8> {
        let primary_only = |a: u8| {
            data.attribute_flags(a)
                .is_some_and(|f| f & ATTRIB_FLAG_PRIMARY_ONLY != 0)
        };
        let mut out: Vec<u8> = Vec::new();
        for p in self.professions() {
            for a in data.attributes_of(p) {
                if (p == self.primary || !primary_only(a)) && !out.contains(&a) {
                    out.push(a);
                }
            }
        }
        for &a in self.served.iter().flatten() {
            if !out.contains(&a) && (self.level(a) != 0 || self.effective(a) != 0) {
                out.push(a);
            }
        }
        out
    }

    /// The server's whole list replaces the sheet's: `ids[i]` at bought rank
    /// `ranks[i]` and rank in effect `effective[i]`. Ids past the attribute
    /// ids' 51 are dropped. Every pending change is undone and dropped first,
    /// its sequence freed ([`attrib_mods`]).
    pub fn serve_attribs(&mut self, ids: &[u32], ranks: &[u32], effective: &[u32]) {
        self.drop_attrib_mods();
        self.levels.clear();
        self.bonus.clear();
        let served = self.served.insert(BTreeSet::new());
        for ((&id, &rank), &eff) in ids.iter().zip(ranks).zip(effective) {
            let Some(id) = u8::try_from(id).ok().filter(|&a| a < ATTRIB_COUNT) else {
                continue;
            };
            served.insert(id);
            self.levels.insert(id, rank);
            self.bonus.insert(id, eff.saturating_sub(rank));
        }
        self.levels.retain(|_, l| *l != 0);
        self.bonus.retain(|_, b| *b != 0);
    }

    /// One attribute's ranks, added to the list when new. The server's ranks
    /// plus the attribute's pending changes ([`attrib_mods`]).
    pub fn serve_attrib(&mut self, attribute: u8, rank: u32, effective: u32) {
        if attribute >= ATTRIB_COUNT {
            return;
        }
        self.served
            .get_or_insert_with(BTreeSet::new)
            .insert(attribute);
        let (rank, effective) = self.attrib_mods.over_ranks(attribute, rank, effective);
        self.set_ranks(attribute, rank, effective);
    }

    /// `attribute`'s bought rank and rank in effect, as the sheet keeps them.
    fn set_ranks(&mut self, attribute: u8, rank: u32, effective: u32) {
        self.levels.insert(attribute, rank);
        self.bonus.insert(attribute, effective.saturating_sub(rank));
        self.levels.retain(|_, l| *l != 0);
        self.bonus.retain(|_, b| *b != 0);
    }

    /// `55 AttribInit {agent, avail, total}`:
    /// the agent's attribute state starts empty with `avail` free points of
    /// `total`. The new state has no pending change and its sequences start
    /// afresh.
    pub fn serve_init(&mut self, avail: u32, total: u32) {
        self.levels.clear();
        self.bonus.clear();
        self.served = Some(BTreeSet::new());
        self.served_avail = Some(avail);
        self.total = total;
        self.attrib_mods = attrib_mods::AttribMods::default();
    }

    /// `56 AttribPointsAvail` / `57 AttribPointsTotal`.
    /// `56`'s points plus the pending changes'; `57` is the total alone.
    pub fn serve_points(&mut self, points: u32, total: bool) {
        if total {
            self.total = points;
        } else {
            self.served_avail = Some(self.attrib_mods.over_points(points));
        }
    }

    /// The attribute list (the primary's attributes then the secondary's;
    /// Assumed: in the table's order), each with its costs: there is no raise for
    /// an attribute of neither profession, or a primary-only one while its
    /// profession is not the primary.
    #[must_use]
    pub fn attribute_lines(&self, data: &SkillData) -> Vec<AttributeLine> {
        self.served_attribs(data)
            .into_iter()
            .map(|attribute| {
                let level = self.level(attribute);
                let profession = data.attribute_profession(attribute).unwrap_or(0);
                let primary_only = data
                    .attribute_flags(attribute)
                    .is_some_and(|f| f & ATTRIB_FLAG_PRIMARY_ONLY != 0);
                // With the shared-elites bit only profession 0 and `0xb` stay
                // shut.
                let raisable = if self.all_attributes {
                    profession != 0 && profession != ATTRIB_PROF_NONE
                } else {
                    profession == 0
                        || (self.is_own(profession)
                            && (!primary_only || profession == self.primary))
                };
                AttributeLine {
                    attribute,
                    level,
                    effective: self.effective(attribute),
                    inc: points_inc(level).filter(|_| raisable),
                    dec: points_dec(level),
                }
            })
            .collect()
    }

    /// Whether the controlled player's list shows a skill of `profession`
    /// (each skill whose profession is 0, the primary or the secondary — every
    /// one while there is no secondary).
    #[must_use]
    pub fn lists_profession(&self, profession: u8) -> bool {
        self.secondary == 0
            || profession == 0
            || profession == self.primary
            || profession == self.secondary
    }

    /// Whether the list has `skill`, one of the learned ones or of the pool:
    /// in a sealed mission the elites of the secondary profession are left out,
    /// and everything shows when the whole pool is asked for. A costume
    /// mission's bar is listed whole.
    fn lists(&self, skill: &SkillRecord) -> bool {
        let of = skill.profession;
        match &self.sealed {
            _ if self.costume_mission => true,
            None => self.lists_profession(of),
            Some(pool) => {
                pool.all
                    || of == 0
                    || of == self.primary
                    || (of == self.secondary && !skill.flags.has(FLAG_ELITE))
            }
        }
    }

    /// The list row a learned `skill` shows: with [`Self::pvp_versions`], its
    /// alias when that names a skill (not `0xd6e`, "none") and the record is
    /// not itself a `PvP` version (flag bit `0x400000` clear); else the skill.
    /// Dropping that row places the original again ([`acquire_alias`]).
    #[must_use]
    pub fn list_row(&self, data: &SkillData, skill: SkillId) -> SkillId {
        if self.pvp_versions {
            pvp_version(data, skill)
        } else {
            skill
        }
    }

    /// The skill list's groups by attribute ([`Self::groups_by`] with sort
    /// 0).
    #[must_use]
    pub fn groups(&self, data: &SkillData) -> Vec<SkillGroup> {
        self.groups_by(data, grouping::sort::ATTRIBUTE, DescribeContext::default())
    }

    /// The skill list's groups for `sort` (the method's grouping over the learned
    /// set, [`Self::lists_profession`]'s skills), in (sort key, code) order; the
    /// host orders them by sort key, then name. `ctx` is the type line's (the
    /// skill type grouping's names).
    #[must_use]
    pub fn groups_by(&self, data: &SkillData, sort: u32, ctx: DescribeContext) -> Vec<SkillGroup> {
        let who = grouping::Owner {
            agent: self.agent,
            primary: self.primary,
            secondary: self.secondary,
        };
        let mut by_key: BTreeMap<(u32, u32), (grouping::GroupName, Vec<SkillId>)> = BTreeMap::new();
        let source: Vec<SkillId> = match &self.sealed {
            _ if self.costume_mission => (self.bar.into_iter()).filter(|s| !s.is_none()).collect(),
            Some(pool) => pool.deck.skills().collect(),
            None => self.learned.iter().copied().collect(),
        };
        for skill in source {
            if let Some(original) = data.get(skill)
                && self.lists(original)
            {
                // The profession test reads the learned skill's record; the
                // row (and so its group, Assumed: the list groups the ids it is
                // sent) is the `PvP` version where one is shown.
                let row = self.list_row(data, skill);
                let r = data.get(row).unwrap_or(original);
                let g = grouping::group(data, r, sort, who, ctx);
                // One row per copy.
                let rows = &mut by_key
                    .entry((g.sort_key, g.code))
                    .or_insert_with(|| (g.name, Vec::new()))
                    .1;
                for _ in 0..self.copies_of(skill) {
                    rows.push(row);
                }
            }
        }
        by_key
            .into_iter()
            .map(|((sort_key, code), (name, skills))| SkillGroup {
                key: GroupKey { sort, code },
                sort_key,
                name,
                skills,
            })
            .collect()
    }

    /// The drop list: for `i` in `0..11`, an entry when `i` is the secondary,
    /// or `i` is neither 0 nor the primary and bit `i` of [`Self::unlocked`] is
    /// set. Entry 0 (the primary alone) shows only while there is no secondary.
    #[must_use]
    pub fn secondary_choices(&self) -> Vec<u8> {
        (0..PROFESSION_COUNT)
            .filter(|&i| {
                i == self.secondary
                    || (i != 0 && i != self.primary && self.unlocked & (1u32 << i) != 0)
            })
            .collect()
    }

    /// The drop list's change: the secondary becomes `profession`, and the
    /// old one's skills leave the bar. A learned set the link sent
    /// (`linked`, `219`) stays; the mock's follows the pair (**OURS**).
    pub fn set_secondary(
        &mut self,
        data: &SkillData,
        profession: u8,
        linked: bool,
    ) -> Option<SkillsWindowCommand> {
        if profession == self.secondary || !self.secondary_choices().contains(&profession) {
            return None;
        }
        let old: Vec<u8> = data.attributes_of(self.secondary).collect();
        for attribute in old {
            self.levels.remove(&attribute);
            self.bonus.remove(&attribute);
        }
        self.secondary = profession;
        if !linked {
            self.learned = self.profession_skills(data);
        }
        let own = [0, self.primary, profession];
        for (slot, copy) in self.bar.iter_mut().zip(&mut self.bar_copies) {
            if data
                .get(*slot)
                .is_some_and(|r| !own.contains(&r.profession))
            {
                *slot = SkillId(0);
                *copy = 0;
            }
        }
        Some(SkillsWindowCommand::SetSecondary {
            agent: self.agent,
            profession,
        })
    }

    /// The raise, when the button is shown and enabled; the sheet takes it at
    /// once as a pending change (`{sequence, attribute, +1, -cost}` applied;
    /// [`attrib_mods`]).
    pub fn raise(&mut self, data: &SkillData, attribute: u8) -> Option<SkillsWindowCommand> {
        let line = self
            .attribute_lines(data)
            .into_iter()
            .find(|l| l.attribute == attribute)?;
        let cost = line.inc?;
        if !inc_enabled(cost, self.avail(), 0, 0) {
            return None;
        }
        // With the bit set, an attribute the agent does not have opens at rank
        // 0 (into the list) before the step; its cost is rank 0's, as
        // `line.inc` already is.
        if self.all_attributes
            && !self.owned_attribs(data).contains(&attribute)
            && let Some(served) = self.served.as_mut()
        {
            served.insert(attribute);
        }
        let sequence = self.push_attrib_mod(attribute, 1, i64::from(cost).saturating_neg());
        Some(SkillsWindowCommand::AttribInc {
            agent: self.agent,
            attribute,
            sequence,
        })
    }

    /// The lowering, from rank 1 up.
    pub fn lower(&mut self, data: &SkillData, attribute: u8) -> Option<SkillsWindowCommand> {
        // Only an attribute the list shows
        // ([`Self::served_attribs`]).
        if !self.served_attribs(data).contains(&attribute) {
            return None;
        }
        // `AttribDec`: only from a bought rank; `{sequence, attribute, -1,
        // refund}`.
        if self.level(attribute) == 0 {
            return None;
        }
        let refund = points_dec(self.level(attribute));
        let sequence = self.push_attrib_mod(attribute, -1, i64::from(refund));
        Some(SkillsWindowCommand::AttribDec {
            agent: self.agent,
            attribute,
            sequence,
        })
    }

    /// A learned skill dropped from the list onto slot `slot` of the bar:
    ///
    /// 1. the id is aliased ([`acquire_alias`]);
    /// 2. `copies == 0` ([`Self::copies_of`]: not learned) → nothing (empty);
    /// 3. the copies in use: bit `copy` of every slot holding the skill;
    ///    the copy placed is the lowest clear bit. When that equals `copies`
    ///    (every copy on the bar) the skill **moves**: the lowest slot holding
    ///    copy 0 is cleared (`SetHotKey(agent, old, 0, 0)`; with none the result
    ///    is empty) and copy 0 is placed, with no step 4.
    /// 4. otherwise every slot [`check_compatible`] masks is cleared (a
    ///    second elite, a fourth `PvE`-only skill, the other allegiance's
    ///    version, another copy of a skill without flag `0x10`) — **the drop
    ///    never refuses**; with `share_elites` ([`bar_shares_elites`]) a second
    ///    elite stays;
    /// 5. the target slot is set with that copy (`CtoS 92`'s `copy`).
    ///
    /// In a sealed mission step 2 asks the pool ([`SealedPool`]). The orders in
    /// send order. Not modelled: the template missions, step 4's chat line
    /// `0x11A04` for a removed `PvE`-only skill.
    pub fn place(
        &mut self,
        data: &SkillData,
        slot: u8,
        skill: SkillId,
        share_elites: bool,
    ) -> Vec<SkillsWindowCommand> {
        let skill = acquire_alias(data, skill);
        let copies = self.copies_of(skill);
        if usize::from(slot) >= SLOTS || copies == 0 {
            return Vec::new();
        }
        let mut used = 0u32;
        let mut copy_zero_at = None;
        // The lowest copy-0 slot: the first one walking up.
        for (old, (&s, &copy)) in (0u8..).zip(self.bar.iter().zip(&self.bar_copies)) {
            if s == skill {
                used |= 1u32.checked_shl(copy % u32::BITS).unwrap_or(0);
                if copy == 0 && copy_zero_at.is_none() {
                    copy_zero_at = Some(old);
                }
            }
        }
        let free = (!used).trailing_zeros();
        let moving = used != 0 && free == copies;
        let (clear, copy) = if moving {
            let Some(old) = copy_zero_at else {
                return Vec::new();
            };
            (1u8 << old, 0)
        } else {
            // `free` is 0 when the skill is not on the bar.
            (
                check_compatible(data, skill, slot, &self.bar, share_elites),
                free,
            )
        };
        let mut orders = Vec::new();
        for (old, (s, c)) in (0u8..).zip(self.bar.iter_mut().zip(&mut self.bar_copies)) {
            // The target too when masked (the allegiance rule does not spare it):
            // cleared, then set below.
            if clear & (1 << old) != 0 {
                *s = SkillId(0);
                *c = 0;
                orders.push(SkillsWindowCommand::SetHotKey {
                    agent: self.agent,
                    slot: old,
                    skill: SkillId(0),
                    copy: 0,
                });
            }
        }
        if let (Some(target), Some(c)) = (
            self.bar.get_mut(usize::from(slot)),
            self.bar_copies.get_mut(usize::from(slot)),
        ) {
            *target = skill;
            *c = copy;
            orders.push(SkillsWindowCommand::SetHotKey {
                agent: self.agent,
                slot,
                skill,
                copy,
            });
        }
        orders
    }

    /// `219 SkillInventory`'s set (the character's learned skills).
    pub fn set_learned(&mut self, skills: impl IntoIterator<Item = SkillId>) {
        self.learned = skills.into_iter().collect();
        let learned = &self.learned;
        self.copies.retain(|s, _| learned.contains(s));
    }

    /// The copies: 0 when not learned, else the count `220` / `221` gave, 1
    /// without one. In a sealed mission the pool has one of each of its skills,
    /// in a costume mission the bar.
    #[must_use]
    pub fn copies_of(&self, skill: SkillId) -> u32 {
        if self.costume_mission {
            u32::from(self.bar.contains(&skill))
        } else if let Some(pool) = &self.sealed {
            u32::from(pool.deck.contains(skill))
        } else if self.learned.contains(&skill) {
            self.copies.get(&skill).copied().unwrap_or(1)
        } else {
            0
        }
    }

    /// `220 {skill, copies}` / `221 {skill, count}`: the skill's copies (a 0 is
    /// kept as 1; more than [`MAX_COPIES`] is kept as that).
    pub fn set_copies(&mut self, skill: SkillId, count: u32) {
        self.copies.insert(skill, count.clamp(1, MAX_COPIES));
    }

    /// `214`'s inventory half, `target` is learned; `source` (the signet) loses
    /// the copy — at its last one its count entry goes and it is no longer
    /// learned. Nothing for `target == source`.
    pub fn capture_complete(&mut self, target: SkillId, source: SkillId) {
        if target == source {
            return;
        }
        self.learned.insert(target);
        match self.copies.get(&source).copied() {
            Some(n) if n >= 2 => {
                self.copies.insert(source, n.saturating_sub(1));
            }
            _ => {
                self.copies.remove(&source);
                self.learned.remove(&source);
            }
        }
    }
}

/// GWToolbox's `limit_signets_of_capture` (on,
/// `GameSettings.cpp` 2488–2496): a count message for Signet of Capture
/// ([`SIGNET_OF_CAPTURE`]) is capped at [`SIGNET_LIMIT`] before the client
/// sees it.
#[must_use]
pub fn limit_count(skill: SkillId, count: u32, limit: bool) -> u32 {
    if limit && skill == SIGNET_OF_CAPTURE {
        count.min(SIGNET_LIMIT)
    } else {
        count
    }
}

/// The most copies of one skill the sheet keeps, far above any account's
/// count (Signet of Capture is the only skill held many times); it bounds
/// the rows the list builds every frame.
pub const MAX_COPIES: u32 = 1024;

/// `SkillID::Signet_of_Capture`.
pub const SIGNET_OF_CAPTURE: SkillId = SkillId(3);
/// The cap.
pub const SIGNET_LIMIT: u32 = 10;

#[cfg(test)]
mod place_tests;

#[cfg(test)]
mod group_memory_tests;
