//! The Priest of Balthazar's skill unlock page: the skills offered for the
//! checked profession, which the account has unlocked, the Balthazar faction
//! cost, and the Buy order.
//!
//! | Here | Client |
//! |---|---|
//! | [`SkillListGather`] | skill list `224`: kind 2 gathers into list B, else A; finalize `225` hands over both lists, which then start empty |
//! | [`UnlockSkillPage::on_list`] | only transaction 16; the list cleared, A added with flags [`UNLOCKED`], B with 0, each by [`display_id`] |
//! | [`UnlockSkillPage::selection`] | a row without flag 1 costs [`ELITE_COST`] / [`COST`] as type [`TYPE_ELITE`] / [`TYPE_SKILL`] (the skill's elite flag); else type [`TYPE_NONE`] and the cost hidden |
//! | [`UnlockSkillPage::buy_enabled`] | nothing pending, a selection with id ≠ 0 and flag 1 clear, and affordable ([`can_afford`]) |
//! | [`UnlockSkillPage::buy`] | the interact response `0x10000000 \| buy_id & 0xffff` (`CtoS 59`), pending |
//! | [`UnlockSkillPage::check_profession`] | the list cleared, no selection, the interact response `0x10000000 \| (p & 0xff) << 16`, the header string `0xe616` (10 profession) |
//! | [`UnlockSkillPage::on_unlocked`] | a skill unlocked: a listed row is removed and added again with [`UNLOCKED`] |
//! | [`UnlockSkillPage::on_success`] | success for transaction 16 while pending → not pending, Buy re-read, the success sound |
//! | [`can_afford`], [`cost_text`] | the faction cost's affordability, text (free, or the cost) and colour |
//! | [`PROFESSION_BUTTONS`] | the profession buttons; the primary's checked at open |
//!
//! | [`FeatureTable`] | game `15 {feature, a, b}` sets the feature's row; cleared only with the account's state |
//! | [`FeatureTable::remain`] | `a − b`, 0 when `b > a` or no row |
//! | [`FeatureTable::uses`] | unlock type 0 → feature 5, 1 → `0x24`, 2 → 4, 3 → `2 + 0x2c`, 4 → `3 + 0x2d` |
//! | [`free_text`] | the free text: `FREE_TEXTS[type]` with argument 1 = 1 and 10 = the unlock type's feature name |
//!
//! An error while pending shows the service error text in the page's error box.

use crate::skillbar::SkillId;
use crate::skillbar::data::SkillRows;
use crate::skills_window::grouping;

/// The skill unlock transaction.
pub const SERVICE: u8 = 16;
/// The Priest of Balthazar's other `195 ServiceBasic` services,
/// each a tab page of the same dialog (one page per service message, in arrival
/// order): 14 "Unlock Hero" and 15 "Unlock Item".
pub const UNLOCK_HERO: u8 = 14;
/// See [`UNLOCK_HERO`].
pub const UNLOCK_ITEM: u8 = 15;

/// A Priest service's tab caption: 14 `0x8d6e` "Unlock Hero", 15 `0x42f`
/// "Unlock Item", 16 `0x435` "Unlock Skill".
#[must_use]
pub const fn tab_caption(service: u8) -> Option<u32> {
    match service {
        UNLOCK_HERO => Some(0x8d6e),
        UNLOCK_ITEM => Some(0x42f),
        SERVICE => Some(text::CAPTION),
        _ => None,
    }
}

/// The client strings.
pub mod text {
    /// The page's tab.
    pub const CAPTION: u32 = 0x435;
    /// Buy.
    pub const BUY: u32 = 0x436;
    /// The help, a multi-line text.
    pub const HELP: u32 = 0x437;
    /// The list's header, string `0xe616` (10 profession name).
    pub const LIST_HEADER: u32 = 0xe616;
    /// The balance, string `0x42e` (1 balance).
    pub const BALANCE: u32 = 0x42e;
    /// The cost text for [`super::TYPE_NONE`] (string `3`).
    pub const BLANK: u32 = 3;
}

/// The cost text by type: string `id` with 1 = cost.
pub const COST_TEXTS: [u32; 4] = [0x433, 0x433, 0x439, 0x439];
/// … and its free text by type: string `id` with 1 = the unlock type's
/// name.
pub const FREE_TEXTS: [u32; 4] = [0x432, 0x432, 0x438, 0x438];

/// A skill's cost in Balthazar faction.
pub const COST: u32 = 1_000;
/// An elite skill's.
pub const ELITE_COST: u32 = 3_000;
/// The cost type of a skill …
pub const TYPE_SKILL: u32 = 2;
/// … of an elite skill …
pub const TYPE_ELITE: u32 = 3;
/// … and of nothing to buy.
pub const TYPE_NONE: u32 = 4;
/// Character stat `0xb`: the Balthazar faction balance.
pub const BALANCE_STAT: usize = 0xb;

/// List A's entry flags (the account has the skill).
pub const UNLOCKED: u32 = 5;
/// The flag a row cannot be bought with.
pub const FLAG_OWNED: u32 = 1;

/// A list row's status text in list mode: with entry flag 1 it reads `0x387`
/// "(Known)" for flag 2, else `0x388` "(Unlocked)" for flag 4, in place of the
/// stat columns; nothing without flag 1 or with neither.
#[must_use]
pub const fn row_status(flags: u32) -> Option<u32> {
    /// "(Known)".
    const KNOWN: u32 = 0x387;
    /// "(Unlocked)".
    const UNLOCKED_TEXT: u32 = 0x388;
    if flags & FLAG_OWNED == 0 {
        None
    } else if flags & 2 != 0 {
        Some(KNOWN)
    } else if flags & 4 != 0 {
        Some(UNLOCKED_TEXT)
    } else {
        None
    }
}

/// The profession buttons, left to right: Paragon (10) comes before Dervish
/// (9).
pub const PROFESSION_BUTTONS: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 10, 9];
/// The first button's id.
pub const FIRST_BUTTON_CODE: u32 = 8;
/// The error box's id.
pub const ERROR_CHILD: u32 = 3;
/// The success sound (the Buy page's file).
pub const SOUND_SUCCESS: u32 = super::SOUND_BUY_SUCCESS;

/// The interact response's skill-unlock bit.
const RESPONSE: u32 = 0x1000_0000;
/// `224`'s kind that gathers into list B.
pub const KIND_B: u8 = 2;

/// The cost text's colour while affordable (`0xffffeab8`) …
pub const COLOUR_AFFORDABLE: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// … and while not (`0xfffc423b`).
pub const COLOUR_SHORT: [u8; 4] = [0xfc, 0x42, 0x3b, 0xff];

/// The two lists `224` gathers until `225`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillListGather {
    a: Vec<u32>,
    b: Vec<u32>,
}

/// One finalized pair of lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillList {
    /// The transaction id.
    pub transaction: u8,
    /// List A (the account's).
    pub a: Vec<u32>,
    /// List B (the rest offered).
    pub b: Vec<u32>,
}

impl SkillListGather {
    /// `224`: `skills` into list B for kind 2, else A.
    pub fn add(&mut self, kind: u8, skills: &[u32]) {
        let list = if kind == KIND_B {
            &mut self.b
        } else {
            &mut self.a
        };
        // Eden's bound on a flood.
        let room = usize::from(u16::MAX).saturating_sub(list.len());
        list.extend(skills.iter().take(room));
    }

    /// Another page took list A: it starts empty. List B stays.
    pub fn drop_a(&mut self) {
        self.a.clear();
    }

    /// `225`: both lists, gathered no more.
    pub fn finalize(&mut self, transaction: u8) -> SkillList {
        SkillList {
            transaction,
            a: std::mem::take(&mut self.a),
            b: std::mem::take(&mut self.b),
        }
    }
}

/// The skill's alias when it names a skill (not the skill row count).
fn alias(rows: &dyn SkillRows, skill: u32) -> Option<(u32, u32)> {
    let row = rows.row(SkillId(skill))?;
    rows.row(SkillId(row.alias))?;
    Some((row.alias, row.flags))
}

/// The id a list row shows (on a list and on an unlock): the alias,
/// unless there is none or the skill carries `0x400000`.
#[must_use]
pub fn display_id(rows: &dyn SkillRows, skill: u32) -> u32 {
    match alias(rows, skill) {
        Some((alias, flags)) if flags & crate::skill::SkillFlags::PVP_ALIASED == 0 => alias,
        _ => skill,
    }
}

/// The id Buy sends for a shown row: the
/// alias when there is one and the skill carries `0x400000`, else the row.
#[must_use]
pub fn buy_id(rows: &dyn SkillRows, skill: u32) -> u32 {
    match alias(rows, skill) {
        Some((alias, flags)) if flags & crate::skill::SkillFlags::PVP_ALIASED != 0 => alias,
        _ => skill,
    }
}

/// The reward-points affordability for a cost of `cost_type`: `(free,
/// affordable)`. The account-unlock type is 0 → 1 or 0, 1 → 1 or 2 by the
/// uses of 0 / 2, 2 → 3, 3 → 4; free when it has uses left, else
/// affordable when `cost ≤ balance`. [`TYPE_NONE`] is neither.
#[must_use]
pub fn can_afford(
    cost_type: u32,
    cost: u32,
    balance: u32,
    uses: impl Fn(u32) -> u32,
) -> (bool, bool) {
    let Some(unlock) = unlock_type(cost_type, &uses) else {
        return (false, false);
    };
    if uses(unlock) != 0 {
        return (true, true);
    }
    (false, cost <= balance)
}

/// The account-unlock type a cost type reads (the affordability and the
/// text): 0 → 1 or 0 and 1 → 1 or 2 by the uses of 0 / 2, 2 → 3,
/// 3 → 4; `None` for [`TYPE_NONE`] and past it.
fn unlock_type(cost_type: u32, uses: &impl Fn(u32) -> u32) -> Option<u32> {
    Some(match cost_type {
        0 => u32::from(uses(0) == 0),
        1 => {
            if uses(2) == 0 {
                1
            } else {
                2
            }
        }
        2 => 3,
        3 => 4,
        _ => return None,
    })
}

/// The faction cost text by cost type: `None` for
/// [`TYPE_NONE`] (string `3`, blank); else the cost text and the cost
/// (`COST_TEXTS[type]` with 1 = cost). A free cost reads
/// [`free_text`] instead.
#[must_use]
pub fn cost_text(cost_type: u32) -> Option<u32> {
    COST_TEXTS.get(usize::try_from(cost_type).ok()?).copied()
}

/// The account features (account feature ids) the unlock rules read.
pub mod feature {
    /// Unlock type 0's.
    pub const TYPE_0: u32 = 5;
    /// Unlock type 1's.
    pub const TYPE_1: u32 = 0x24;
    /// Unlock type 2's.
    pub const TYPE_2: u32 = 4;
    /// A skill unlock (unlock type 3).
    pub const SKILL: u32 = 2;
    /// An elite skill unlock (unlock type 4).
    pub const ELITE: u32 = 3;
    /// The second feature summed into a skill unlock's uses.
    pub const SKILL_EXTRA: u32 = 0x2c;
    /// The second feature summed into an elite unlock's uses.
    pub const ELITE_EXTRA: u32 = 0x2d;
}

/// The account feature named by each unlock type.
pub const UNLOCK_FEATURES: [u32; 5] = [
    feature::TYPE_0,
    feature::TYPE_1,
    feature::TYPE_2,
    feature::SKILL,
    feature::ELITE,
];

/// The second feature the remaining uses read, by unlock type, summed
/// with [`UNLOCK_FEATURES`]'.
const UNLOCK_EXTRA_FEATURES: [Option<u32>; 5] = [
    None,
    None,
    None,
    Some(feature::SKILL_EXTRA),
    Some(feature::ELITE_EXTRA),
];

/// The skill id bits Buy sends (`buy_id & 0xffff`).
const ID_MASK: u32 = 0xffff;

/// The account feature name for the features the unlock types name; `None`
/// for the others.
#[must_use]
pub const fn feature_name(id: u32) -> Option<u32> {
    match id {
        1 => Some(0x819),
        feature::SKILL | feature::SKILL_EXTRA => Some(0x81a),
        feature::ELITE | feature::ELITE_EXTRA => Some(0x81b),
        feature::TYPE_2 => Some(0x81d),
        feature::TYPE_0 => Some(0x81c),
        feature::TYPE_1 => Some(0x1_348b),
        _ => None,
    }
}

/// The free text for a cost of `cost_type` with uses left: the
/// template ([`FREE_TEXTS`]) and the unlock type's name id; `%num1%` is 1.
#[must_use]
pub fn free_text(cost_type: u32, uses: impl Fn(u32) -> u32) -> Option<(u32, u32)> {
    let template = FREE_TEXTS.get(usize::try_from(cost_type).ok()?).copied()?;
    let unlock = unlock_type(cost_type, &uses)?;
    let feature = UNLOCK_FEATURES
        .get(usize::try_from(unlock).ok()?)
        .copied()?;
    Some((template, feature_name(feature)?))
}

/// The account's feature rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatureTable {
    rows: std::collections::BTreeMap<u32, (u32, u32)>,
}

impl FeatureTable {
    /// `15 {feature, a, b}`: the row set (inserted if new).
    pub fn set(&mut self, feature: u32, a: u32, b: u32) {
        // Eden's bound on a flood.
        if self.rows.len() < usize::from(u8::MAX) || self.rows.contains_key(&feature) {
            self.rows.insert(feature, (a, b));
        }
    }

    /// The remaining amount of `feature`: `a − b`, 0 when `b > a` or
    /// the account has no row.
    #[must_use]
    pub fn remain(&self, feature: u32) -> u32 {
        self.rows
            .get(&feature)
            .map_or(0, |&(a, b)| a.saturating_sub(b))
    }

    /// The total of `feature`:
    /// the row's `a`, 0 without a row.
    #[must_use]
    pub fn total(&self, feature: u32) -> u32 {
        self.rows.get(&feature).map_or(0, |&(a, _)| a)
    }

    /// Every row (`account_unlocked_counts`: id, value
    /// 1, value 2), by id.
    pub fn rows(&self) -> impl Iterator<Item = (u32, u32, u32)> + '_ {
        self.rows.iter().map(|(&id, &(a, b))| (id, a, b))
    }

    /// The remaining uses of `unlock`.
    #[must_use]
    pub fn uses(&self, unlock: u32) -> u32 {
        let Ok(i) = usize::try_from(unlock) else {
            return 0;
        };
        let main = UNLOCK_FEATURES.get(i).map_or(0, |&f| self.remain(f));
        let extra = UNLOCK_EXTRA_FEATURES
            .get(i)
            .copied()
            .flatten()
            .map_or(0, |f| self.remain(f));
        main.saturating_add(extra)
    }
}

/// One list row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The shown skill.
    pub skill: u32,
    /// Its flags ([`UNLOCKED`] or 0).
    pub flags: u32,
}

/// The skill card's tag for the selection's flags: `0x387` "(Known)" for flag
/// 2, else `0x388` "(Unlocked)" for flag 4 (no flag-1 test, unlike the row's
/// [`row_status`]); `None` hides it.
#[must_use]
pub const fn card_tag(flags: u32) -> Option<u32> {
    if flags & 2 != 0 {
        Some(0x387)
    } else if flags & 4 != 0 {
        Some(0x388)
    } else {
        None
    }
}

/// `entries` by attribute, as the client's skill list groups its rows
/// (`skills_window::grouping`): each group's grouping and its entries in
/// arrival order, the groups by sort key, then code (**OURS**: the client then
/// sorts by the group's name). An entry with no record (or no `data`) falls in
/// the no-attribute group.
#[must_use]
pub fn attribute_groups<'e>(
    entries: &'e [Entry],
    data: Option<&crate::skill::SkillData>,
) -> Vec<(grouping::Grouping, Vec<&'e Entry>)> {
    skill_groups(entries, data, grouping::sort::ATTRIBUTE)
}

/// `entries` grouped by the list's sort `method`
/// (the grouping table, as
/// the Skills window's), each group's entries in arrival order, the groups by
/// sort key, then code; an entry with no record falls in the no-attribute
/// group.
#[must_use]
pub fn skill_groups<'e>(
    entries: &'e [Entry],
    data: Option<&crate::skill::SkillData>,
    method: u32,
) -> Vec<(grouping::Grouping, Vec<&'e Entry>)> {
    let none = grouping::Grouping {
        code: grouping::NO_ATTRIBUTE_CODE,
        // The no-attribute grouping kind.
        sort_key: 2,
        name: grouping::GroupName::Id(grouping::text::NO_ATTRIBUTE),
    };
    let mut out: Vec<(grouping::Grouping, Vec<&Entry>)> = Vec::new();
    for e in entries {
        let g = data
            .and_then(|d| {
                let r = d.get(crate::skill::SkillId(e.skill))?;
                Some(grouping::group(
                    d,
                    r,
                    method,
                    grouping::Owner::default(),
                    crate::skill::DescribeContext::default(),
                ))
            })
            .unwrap_or(none);
        match out.iter_mut().find(|(k, _)| k.code == g.code) {
            Some((_, v)) => v.push(e),
            None => out.push((g, vec![e])),
        }
    }
    out.sort_by_key(|(g, _)| (g.sort_key, g.code));
    out
}

/// **OURS** (the client keeps the unlocked row selected): the row to select
/// once `from` is unlocked: the first locked one after it in `rows` (id and
/// whether it is locked, in the shown order), else the first locked one;
/// `None` when `from` is not shown or nothing is locked.
pub fn next_locked<T: Copy + PartialEq>(
    rows: impl IntoIterator<Item = (T, bool)>,
    from: T,
) -> Option<T> {
    let mut first = None;
    let mut passed = false;
    for (id, locked) in rows {
        if id == from {
            passed = true;
        } else if locked && passed {
            return Some(id);
        } else if locked && first.is_none() {
            first = Some(id);
        }
    }
    first.filter(|_| passed)
}

/// The selected row's cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The faction cost.
    pub cost: u32,
    /// [`TYPE_SKILL`] or [`TYPE_ELITE`].
    pub cost_type: u32,
}

/// The page's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnlockSkillPage {
    entries: Vec<Entry>,
    selected: Option<u32>,
    pending: bool,
    profession: Option<u8>,
    /// GWToolbox's `hide_known_skills` keeps known rows off the list
    /// (`crate::qol::QolPrefs::hides_skill_row`).
    hide_known: bool,
}

impl UnlockSkillPage {
    /// GWToolbox's `hide_known_skills` from the next add on.
    pub fn set_hide_known(&mut self, on: bool) {
        self.hide_known = on;
    }

    /// One row's add, unless GWToolbox blocks it.
    fn add_row(&mut self, entry: Entry) {
        if self.hide_known && entry.flags & crate::qol::KNOWN_SKILL_FLAGS != 0 {
            return;
        }
        self.entries.push(entry);
    }

    /// At open: the primary profession's button checked and the header named
    /// after it (a primary past 10 checks none).
    #[must_use]
    pub fn new(primary: Option<u8>) -> Self {
        Self {
            profession: primary.filter(|p| PROFESSION_BUTTONS.contains(p)),
            ..Self::default()
        }
    }

    /// The rows, in the list's order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The checked profession (the header's).
    #[must_use]
    pub const fn profession(&self) -> Option<u8> {
        self.profession
    }

    /// A Buy waits for its answer.
    #[must_use]
    pub const fn pending(&self) -> bool {
        self.pending
    }

    /// The selected row's skill.
    #[must_use]
    pub const fn selected(&self) -> Option<u32> {
        self.selected
    }

    /// The lists of transaction 16 replace the rows; the first one added is
    /// selected.
    pub fn on_list(&mut self, list: &SkillList, rows: &dyn SkillRows) {
        if list.transaction != SERVICE {
            return;
        }
        self.entries.clear();
        self.selected = None;
        let a = list.a.iter().map(|&id| (id, UNLOCKED));
        let b = list.b.iter().map(|&id| (id, 0));
        for (id, flags) in a.chain(b) {
            self.add_row(Entry {
                skill: display_id(rows, id),
                flags,
            });
        }
        self.selected = self.entries.first().map(|e| e.skill);
    }

    /// A row's click selects it.
    pub fn select(&mut self, skill: u32) {
        if self.entries.iter().any(|e| e.skill == skill) {
            self.selected = Some(skill);
        }
    }

    /// The selected row's cost: `None` without one, for skill 0, for a row
    /// with [`FLAG_OWNED`] (no cost shown), or for a skill the exe
    /// table lacks (Eden: no elite bit and no alias to price or send).
    #[must_use]
    pub fn selection(&self, rows: &dyn SkillRows) -> Option<Selection> {
        let skill = self.selected.filter(|&s| s != 0)?;
        let entry = self.entries.iter().find(|e| e.skill == skill)?;
        if entry.flags & FLAG_OWNED != 0 {
            return None;
        }
        let elite = rows.row(SkillId(skill))?.is_elite();
        Some(if elite {
            Selection {
                cost: ELITE_COST,
                cost_type: TYPE_ELITE,
            }
        } else {
            Selection {
                cost: COST,
                cost_type: TYPE_SKILL,
            }
        })
    }

    /// The Buy gate at `balance` (stat `0xb`) and the account's
    /// `uses`.
    #[must_use]
    pub fn buy_enabled(
        &self,
        rows: &dyn SkillRows,
        balance: u32,
        uses: impl Fn(u32) -> u32,
    ) -> bool {
        !self.pending
            && self
                .selection(rows)
                .is_some_and(|s| can_afford(s.cost_type, s.cost, balance, uses).1)
    }

    /// Buy while enabled: the interact response option, and the page waits.
    pub fn buy(
        &mut self,
        rows: &dyn SkillRows,
        balance: u32,
        uses: impl Fn(u32) -> u32,
    ) -> Option<u32> {
        if !self.buy_enabled(rows, balance, uses) {
            return None;
        }
        let skill = buy_id(rows, self.selected?);
        self.pending = true;
        Some(RESPONSE | (skill & ID_MASK))
    }

    /// A profession button checked: the rows and the selection go, the
    /// header follows, and the interact response option asks for its list.
    pub fn check_profession(&mut self, profession: u8) -> u32 {
        self.entries.clear();
        self.selected = None;
        self.profession = Some(profession);
        RESPONSE | (u32::from(profession) << 16)
    }

    /// A listed skill is unlocked now (removed and added at the end with
    /// [`UNLOCKED`]); `true` when it was listed.
    pub fn on_unlocked(&mut self, rows: &dyn SkillRows, skill: u32) -> bool {
        let shown = display_id(rows, skill);
        let Some(at) = self.entries.iter().position(|e| e.skill == shown) else {
            return false;
        };
        self.entries.remove(at);
        self.add_row(Entry {
            skill: shown,
            flags: UNLOCKED,
        });
        true
    }

    /// Success for `transaction`: the success sound while a Buy waits.
    pub fn on_success(&mut self, transaction: u8) -> Option<u32> {
        if transaction != SERVICE || !self.pending {
            return None;
        }
        self.pending = false;
        Some(SOUND_SUCCESS)
    }

    /// An error for `transaction`: the error box's text while a Buy waits.
    pub fn on_error(&mut self, transaction: u8, error: u32) -> Option<u32> {
        if transaction != SERVICE || !self.pending {
            return None;
        }
        self.pending = false;
        Some(super::error_text(SERVICE, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skillbar::data::SkillRow;

    /// Skill 10 aliases 11 (no `0x400000`); 20 aliases 21 with it; 30 is
    /// elite with no alias (its alias past the table).
    struct Rows;

    impl SkillRows for Rows {
        fn row(&self, skill: SkillId) -> Option<SkillRow> {
            let (alias, flags) = match skill.0 {
                10 => (11, 0),
                20 => (21, crate::skill::SkillFlags::PVP_ALIASED),
                30 => (999, crate::skillbar::data::flag::ELITE),
                11 | 21 | 40 => (999, 0),
                _ => return None,
            };
            Some(SkillRow {
                flags,
                alias,
                ..SkillRow::default()
            })
        }

        fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
            None
        }
    }

    /// list A's rows (flags 5) read "(Unlocked)" (`0x388`),
    /// a flag-3 row "(Known)" (`0x387`), list B's (0) the stat columns.
    #[test]
    fn a_row_s_status_follows_its_flags() {
        assert_eq!(row_status(UNLOCKED), Some(0x388));
        assert_eq!(row_status(3), Some(0x387));
        assert_eq!(row_status(0), None);
        assert_eq!(row_status(4), None, "flag 4 without 1");
    }

    /// rows group by attribute,
    /// each group's rows in arrival order and its count; a skill with no
    /// record falls in the no-attribute group, after the attributes.
    #[test]
    fn rows_group_by_attribute_with_counts() {
        use crate::skill::{SkillData, SkillRecord};
        let rec = |id: u32, attribute: u8| SkillRecord {
            id: crate::skill::SkillId(id),
            attribute,
            ..SkillRecord::default()
        };
        // Skills 1..=4: attributes 8 (Air), 9 (Earth), 8, 9; 7 has none.
        let mut records: Vec<SkillRecord> = (0..5).map(|i| rec(i, 0)).collect();
        records[1] = rec(1, 8);
        records[2] = rec(2, 9);
        records[3] = rec(3, 8);
        records[4] = rec(4, 9);
        let names = (0..16).map(|a| 0x1000 + a).collect();
        let data = SkillData::from_parts(records, Vec::new(), names, Vec::new());
        let entry = |skill, flags| Entry { skill, flags };
        let entries = [
            entry(2, 0),
            entry(1, UNLOCKED),
            entry(7, 0),
            entry(3, 0),
            entry(4, UNLOCKED),
        ];
        let groups = attribute_groups(&entries, Some(&data));
        let shape: Vec<(u32, Vec<u32>)> = groups
            .iter()
            .map(|(g, rows)| (g.code, rows.iter().map(|e| e.skill).collect()))
            .collect();
        assert_eq!(
            shape,
            [
                (8, vec![1, 3]),
                (9, vec![2, 4]),
                (grouping::NO_ATTRIBUTE_CODE, vec![7]),
            ]
        );
        assert_eq!(groups[0].0.name, grouping::GroupName::Id(0x1008));
        // Another sort method regroups the same entries (by
        // elite: the four recorded skills together, in arrival order).
        let by_elite = skill_groups(&entries, Some(&data), grouping::sort::ELITE);
        let recorded: Vec<Vec<u32>> = by_elite
            .iter()
            .filter(|(g, _)| g.code != grouping::NO_ATTRIBUTE_CODE)
            .map(|(_, rows)| rows.iter().map(|e| e.skill).collect())
            .collect();
        assert_eq!(recorded, [vec![2, 1, 3, 4]]);
    }

    /// `224` gathers A and B (kind 2) across messages; `225` hands both
    /// over and starts again.
    #[test]
    fn the_lists_gather_until_the_finalize() {
        let mut g = SkillListGather::default();
        g.add(0, &[1, 2]);
        g.add(2, &[3]);
        g.add(1, &[4]);
        let l = g.finalize(SERVICE);
        assert_eq!((l.a, l.b), (vec![1, 2, 4], vec![3]));
        assert_eq!(g.finalize(SERVICE).a, Vec::<u32>::new());
    }

    /// The shown id is the alias unless the skill has none or carries
    /// `0x400000`; Buy maps back only through a `0x400000` skill's alias.
    #[test]
    fn the_alias_rules_differ_for_show_and_buy() {
        assert_eq!(display_id(&Rows, 10), 11);
        assert_eq!(display_id(&Rows, 20), 20);
        assert_eq!(display_id(&Rows, 30), 30);
        assert_eq!(buy_id(&Rows, 10), 10);
        assert_eq!(buy_id(&Rows, 20), 21);
        assert_eq!(buy_id(&Rows, 99), 99);
    }

    /// With GWToolbox's `hide_known_skills` an unlocked
    /// row (flags `5 & 3`) is never added, at the list or at its unlock;
    /// the others stay. Off, every row shows.
    #[test]
    fn hiding_known_skills_blocks_the_unlocked_rows() {
        let list = SkillList {
            transaction: SERVICE,
            a: vec![40],
            b: vec![30, 10],
        };
        let mut p = UnlockSkillPage::new(Some(3));
        p.set_hide_known(true);
        p.on_list(&list, &Rows);
        let skills = |p: &UnlockSkillPage| p.entries().iter().map(|e| e.skill).collect::<Vec<_>>();
        assert_eq!(skills(&p), [30, 11]);
        assert!(p.on_unlocked(&Rows, 30));
        assert_eq!(skills(&p), [11], "its unlock removes it for good");
        p.set_hide_known(false);
        p.on_list(&list, &Rows);
        assert_eq!(skills(&p), [40, 30, 11]);
    }

    /// A rows `UNLOCKED`, B 0; another transaction is ignored; an owned row
    /// has no cost; an elite costs 3000 (type 3), else 1000 (type 2).
    /// **Fails if** a new list leaves nothing selected.
    #[test]
    fn the_list_and_the_selection_cost() {
        let mut p = UnlockSkillPage::new(Some(3));
        p.on_list(
            &SkillList {
                transaction: 1,
                a: vec![40],
                b: vec![],
            },
            &Rows,
        );
        assert_eq!(p.entries().len(), 0);
        p.on_list(
            &SkillList {
                transaction: SERVICE,
                a: vec![40],
                b: vec![30, 10],
            },
            &Rows,
        );
        assert_eq!(
            p.entries(),
            [
                Entry {
                    skill: 40,
                    flags: UNLOCKED
                },
                Entry {
                    skill: 30,
                    flags: 0
                },
                Entry {
                    skill: 11,
                    flags: 0
                },
            ]
        );
        assert_eq!(p.selected(), Some(40), "the first row added");
        assert_eq!(p.selection(&Rows), None, "owned");
        p.select(30);
        assert_eq!(
            p.selection(&Rows),
            Some(Selection {
                cost: ELITE_COST,
                cost_type: TYPE_ELITE
            })
        );
        p.select(11);
        assert_eq!(p.selection(&Rows).map(|s| s.cost), Some(COST));
    }

    /// Buy: enabled with the balance, sends `0x10000000 | id`, then waits
    /// until `204` for service 16 (the sound); a profession click asks for
    /// its list with `0x10000000 | p << 16` and clears the page.
    /// A skill the table lacks is never priced or sent.
    #[test]
    fn buy_sends_the_response_and_waits() {
        let mut p = UnlockSkillPage::new(Some(1));
        p.on_list(
            &SkillList {
                transaction: SERVICE,
                a: vec![],
                b: vec![20, 30, 99],
            },
            &Rows,
        );
        let none = |_| 0;
        p.select(99);
        assert_eq!(p.buy(&Rows, 9_999, none), None, "not in the table");
        p.select(30);
        assert!(!p.buy_enabled(&Rows, 2_999, none), "short of 3000");
        assert_eq!(p.buy(&Rows, 2_999, none), None);
        p.select(20);
        assert_eq!(p.buy(&Rows, 1_000, none), Some(0x1000_0015), "20's alias");
        assert!(p.pending());
        assert_eq!(p.buy(&Rows, 1_000, none), None, "waiting");
        assert_eq!(p.on_success(1), None, "another service");
        assert_eq!(p.on_success(SERVICE), Some(SOUND_SUCCESS));
        assert_eq!(p.on_success(SERVICE), None, "no longer waiting");
        assert_eq!(p.check_profession(9), 0x1009_0000);
        assert_eq!(p.entries().len(), 0);
        assert_eq!((p.profession(), p.selected()), (Some(9), None));
    }

    /// Affordability: a skill (type 2) reads unlock type 3, an elite 4;
    /// uses left make it free; else the balance decides.
    #[test]
    fn the_cost_is_free_with_uses_else_the_balance() {
        let uses = |t| u32::from(t == 4);
        assert_eq!(can_afford(TYPE_SKILL, COST, 0, uses), (false, false));
        assert_eq!(can_afford(TYPE_SKILL, COST, 1_000, uses), (false, true));
        assert_eq!(can_afford(TYPE_ELITE, ELITE_COST, 0, uses), (true, true));
        assert_eq!(can_afford(TYPE_NONE, 0, 9_999, uses), (false, false));
        assert_eq!(cost_text(TYPE_ELITE), Some(0x439));
        assert_eq!(cost_text(TYPE_NONE), None);
    }

    /// The feature rows: `a − b`, 0 when `b`
    /// passes `a`; a later `15` replaces the row. The skill unlock types sum
    /// two features (3: 2 + `0x2c`, 4: 3 + `0x2d`); a free elite reads
    /// `0x438` with feature 3's name `0x81b`.
    #[test]
    fn the_free_uses_are_the_features_remains() {
        let mut t = FeatureTable::default();
        assert_eq!(t.uses(4), 0);
        t.set(3, 2, 0);
        t.set(0x2d, 1, 3);
        assert_eq!((t.remain(3), t.remain(0x2d)), (2, 0));
        assert_eq!(t.uses(4), 2);
        t.set(2, 5, 4);
        t.set(0x2c, 1, 0);
        assert_eq!(t.uses(3), 2);
        t.set(3, 2, 2);
        assert_eq!(t.uses(4), 0, "used up");
        t.set(3, 3, 2);
        let uses = |u| t.uses(u);
        assert_eq!(
            can_afford(TYPE_ELITE, ELITE_COST, 0, uses),
            (true, true),
            "free"
        );
        assert_eq!(free_text(TYPE_ELITE, uses), Some((0x438, 0x81b)));
        assert_eq!(free_text(TYPE_SKILL, uses), Some((0x438, 0x81a)));
        assert_eq!(free_text(TYPE_NONE, uses), None);
    }

    /// An unlock re-adds a listed row as unlocked (by its shown id);
    /// an unlisted skill changes nothing.
    #[test]
    fn an_unlock_marks_the_listed_row() {
        let mut p = UnlockSkillPage::new(None);
        p.on_list(
            &SkillList {
                transaction: SERVICE,
                a: vec![],
                b: vec![10, 30],
            },
            &Rows,
        );
        assert!(p.on_unlocked(&Rows, 10));
        assert_eq!(
            p.entries().last(),
            Some(&Entry {
                skill: 11,
                flags: UNLOCKED
            })
        );
        assert!(!p.on_unlocked(&Rows, 40));
    }
}
