//! The skill trainer's page: the skills the trainer teaches, which of them the
//! character knows, the price of the next one, and the Buy order.
//!
//! | Here | Client |
//! |---|---|
//! | [`LearnSkillPage::new`] | the learn message for service 10 over the gathered list: each word is a skill and [`UNLOCKED_BIT`]; the first skill listed is selected, known or not |
//! | [`training_cost`] | the price in gold by the number of skills bought before ([`COSTS`]; [`COSTS_REFORGED`] in Reforged Mode) |
//! | [`Training`] | one skill point and the gold; each part is red on its own while the character is short of it |
//! | [`LearnSkillPage::buy_enabled`] | a selection the character does not know, nothing pending, the gold and a skill point |
//! | [`LearnSkillPage::buy`] | the interact response `0x0a000000 \| skill` (`CtoS 59`), pending |
//! | [`LearnSkillPage::on_learned`] | a skill learned (`220`): its row turns known; the bought one ends the wait with the success sound |
//! | [`LearnSkillPage::on_error`] | the service-10 error text in the page's error box |

use super::unlock_skill::{Entry, buy_id, display_id};
use crate::skillbar::SkillId;
use crate::skillbar::data::SkillRows;

/// The skill trainer's transaction.
pub const SERVICE: u8 = 10;

/// The client strings.
pub mod text {
    /// The page's tab ("Train").
    pub const CAPTION: u32 = 0x40e;
    /// "Buy".
    pub const BUY: u32 = 0x40f;
    /// "Cost: %str1%".
    pub const COST: u32 = 0x417;
    /// "%num1% skill point[s]".
    pub const POINTS: u32 = 0x9cb;
    /// The comma between two parts of a list.
    pub const SEPARATOR: u32 = 9;
    /// The list's title over both professions ("Monk/Necromancer Skills").
    pub const LIST_TWO: u32 = 0xe614;
    /// The list's title over the primary alone ("Monk Skills").
    pub const LIST_ONE: u32 = 0xe615;
}

/// Character stat `0xd`: the skill points left to spend.
pub const POINTS_STAT: usize = super::craft::CRAFT_STAT;
/// Character stat `0xe`: the skill points ever earned.
pub const TOTAL_POINTS_STAT: usize = 0xe;

/// A listed word's top bit: the account has the skill unlocked.
pub const UNLOCKED_BIT: u32 = 0x8000_0000;
/// The entry flag of a skill the account has unlocked.
pub const FLAG_UNLOCKED: u32 = 4;
/// The entry flags of a skill the character knows.
pub const FLAGS_KNOWN: u32 = 3;
/// A skill the character can hold several of (the Signet of Capture): never
/// marked known.
const FLAG_STACKABLE: u32 = 0x10;
/// The Signet of Capture.
const SIGNET_OF_CAPTURE: u32 = 3;

/// The skill points one skill costs.
pub const POINTS_COST: u32 = 1;
/// The price in gold by the skills bought before; the last one from there on.
pub const COSTS: [u32; 21] = [
    50, 60, 70, 80, 90, 100, 125, 150, 175, 200, 250, 300, 350, 400, 475, 550, 625, 700, 800, 900,
    1000,
];
/// The same for a character in Reforged Mode.
pub const COSTS_REFORGED: [u32; 21] = [
    25, 30, 35, 40, 45, 50, 60, 75, 90, 100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500,
];

/// The interact response's trainer bits.
const RESPONSE: u32 = 0x0a00_0000;
/// The skill id's bits in the response.
const ID_MASK: u32 = 0x00ff_ffff;

/// The next skill's price in gold for a character with `points` skill points
/// left of `total` earned: every point spent bought a skill.
#[must_use]
pub fn training_cost(total: u32, points: u32, reforged: bool) -> u32 {
    let table = if reforged { &COSTS_REFORGED } else { &COSTS };
    usize::try_from(total.saturating_sub(points))
        .ok()
        .and_then(|bought| table.get(bought))
        .or_else(|| table.last())
        .copied()
        .unwrap_or(0)
}

/// What the next skill costs and which part the character is short of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Training {
    /// The gold.
    pub gold: u32,
    /// No skill point left.
    pub points_short: bool,
    /// Too little gold.
    pub gold_short: bool,
}

impl Training {
    /// The price `cost` for a character with `points` skill points and `gold`.
    #[must_use]
    pub const fn new(cost: u32, points: u32, gold: u32) -> Self {
        Self {
            gold: cost,
            points_short: points < POINTS_COST,
            gold_short: gold < cost,
        }
    }

    /// Both parts are covered.
    #[must_use]
    pub const fn affordable(self) -> bool {
        !self.points_short && !self.gold_short
    }
}

/// The list's title: the template and its profession name ids.
#[must_use]
pub fn list_title(primary: u32, secondary: Option<u32>) -> (u32, Vec<u32>) {
    match secondary {
        Some(s) => (text::LIST_TWO, vec![primary, s]),
        None => (text::LIST_ONE, vec![primary]),
    }
}

/// The page's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LearnSkillPage {
    entries: Vec<Entry>,
    selected: Option<u32>,
    /// The skill a Buy was sent for.
    pending: Option<u32>,
    /// The rows are `PvP` versions (a `PvP` map).
    pvp: bool,
}

impl LearnSkillPage {
    /// The page over the gathered `words`; `known` tells the character's
    /// skills, `pvp` a map that lists `PvP` versions. With `hide_known`
    /// (GWToolbox's `hide_known_skills`) no known row is listed.
    #[must_use]
    pub fn new(
        words: &[u32],
        rows: &dyn SkillRows,
        known: impl Fn(u32) -> bool,
        pvp: bool,
        hide_known: bool,
    ) -> Self {
        let mut page = Self {
            pvp,
            ..Self::default()
        };
        for &word in words {
            let skill = word & !UNLOCKED_BIT;
            let mut flags = if word & UNLOCKED_BIT == 0 {
                0
            } else {
                FLAG_UNLOCKED
            };
            let stackable = rows
                .row(SkillId(skill))
                .is_some_and(|r| r.flags & FLAG_STACKABLE != 0);
            if known(skill) && !stackable {
                flags |= FLAGS_KNOWN;
            }
            if hide_known && flags & crate::qol::KNOWN_SKILL_FLAGS != 0 {
                continue;
            }
            let entry = Entry {
                skill: page.shown_id(rows, skill),
                flags,
            };
            if !page.entries.iter().any(|e| e.skill == entry.skill) {
                page.entries.push(entry);
            }
        }
        page.selected = page.entries.first().map(|e| e.skill);
        page
    }

    /// The id `skill`'s row shows.
    fn shown_id(&self, rows: &dyn SkillRows, skill: u32) -> u32 {
        if self.pvp {
            display_id(rows, skill)
        } else {
            skill
        }
    }

    /// The rows, in the trainer's order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The selected row's skill.
    #[must_use]
    pub const fn selected(&self) -> Option<u32> {
        self.selected
    }

    /// A Buy waits for its answer.
    #[must_use]
    pub const fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// A row's click selects it.
    pub fn select(&mut self, skill: u32) {
        if self.entries.iter().any(|e| e.skill == skill) {
            self.selected = Some(skill);
        }
    }

    /// Buy's state at `cost`.
    #[must_use]
    pub fn buy_enabled(&self, cost: Training) -> bool {
        self.pending.is_none()
            && cost.affordable()
            && self
                .selected
                .and_then(|s| self.entries.iter().find(|e| e.skill == s))
                .is_some_and(|e| e.skill != 0 && e.flags & super::unlock_skill::FLAG_OWNED == 0)
    }

    /// Buy while enabled: the interact response option, and the page waits.
    pub fn buy(&mut self, rows: &dyn SkillRows, cost: Training) -> Option<u32> {
        if !self.buy_enabled(cost) {
            return None;
        }
        let skill = buy_id(rows, self.selected?) & ID_MASK;
        self.pending = Some(skill);
        Some(RESPONSE | skill)
    }

    /// The character learned `skill`: its row turns known (a Signet of
    /// Capture's stays), and the bought one ends the wait with the success
    /// sound.
    pub fn on_learned(&mut self, rows: &dyn SkillRows, skill: u32) -> Option<u32> {
        if skill != SIGNET_OF_CAPTURE {
            let shown = self.shown_id(rows, skill);
            if let Some(e) = self.entries.iter_mut().find(|e| e.skill == shown) {
                e.flags = FLAGS_KNOWN;
            }
        }
        self.pending.take_if(|p| *p == skill)?;
        Some(super::SOUND_BUY_SUCCESS)
    }

    /// An error for this service: the wait ends; the error box's text.
    pub fn on_error(&mut self, error: u32) -> u32 {
        self.pending = None;
        super::error_text(SERVICE, error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skillbar::data::SkillRow;

    /// Skill 3 is stackable; 10 has the `PvP` version 11; the rest are plain.
    struct Rows;

    impl SkillRows for Rows {
        fn row(&self, skill: SkillId) -> Option<SkillRow> {
            let (alias, flags) = match skill.0 {
                3 => (999, FLAG_STACKABLE),
                10 => (11, 0),
                11 => (10, crate::skill::SkillFlags::PVP_ALIASED),
                s if s <= 40 => (999, 0),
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

    const RICH: Training = Training::new(50, 1, 1_000);

    /// The price follows the skills bought (points earned less points left)
    /// and stops at the last one; Reforged Mode has its own. **Fails if** the
    /// points left alone pick the price, or the table's end reads as free.
    #[test]
    fn the_price_follows_the_skills_bought() {
        assert_eq!(training_cost(4, 4, false), 50);
        assert_eq!(training_cost(10, 4, false), 125);
        assert_eq!(training_cost(20, 0, false), 1_000);
        assert_eq!(training_cost(300, 7, false), 1_000);
        assert_eq!(training_cost(3, 9, false), 50, "never below none");
        assert_eq!(training_cost(10, 4, true), 60);
        assert_eq!(training_cost(300, 7, true), 500);
    }

    /// Each part of the cost is short on its own. **Fails if** one missing
    /// part marks both.
    #[test]
    fn each_part_of_the_cost_is_short_on_its_own() {
        let c = Training::new(50, 0, 50);
        assert_eq!((c.points_short, c.gold_short), (true, false));
        let c = Training::new(50, 1, 49);
        assert_eq!((c.points_short, c.gold_short), (false, true));
        assert!(!c.affordable());
        assert!(RICH.affordable());
    }

    /// Known skills are listed and marked, one the account only unlocked is
    /// not; a stackable one is never known; the first row is selected though it
    /// is known. **Fails if** known skills are left out, the top bit stays in
    /// the id, or nothing is selected at first.
    #[test]
    fn the_list_marks_the_known_skills_and_selects_the_first() {
        let words = [5, 6 | UNLOCKED_BIT, 3];
        let p = LearnSkillPage::new(&words, &Rows, |s| s == 5 || s == 3, false, false);
        let entry = |skill, flags| Entry { skill, flags };
        assert_eq!(
            p.entries(),
            [entry(5, FLAGS_KNOWN), entry(6, FLAG_UNLOCKED), entry(3, 0)]
        );
        assert_eq!(p.selected(), Some(5));
        assert!(!p.buy_enabled(RICH), "known");
        let hidden = LearnSkillPage::new(&words, &Rows, |s| s == 5, false, true);
        assert_eq!(hidden.entries().len(), 2);
        assert_eq!(hidden.selected(), Some(6));
    }

    /// Buy sends `0x0a000000 | skill` once and waits; another skill learned
    /// does not end the wait, the bought one does, with the sound, and its row
    /// turns known. **Fails if** Buy can be sent twice or without the cost.
    #[test]
    fn buy_sends_once_and_waits_for_the_skill() {
        let mut p = LearnSkillPage::new(&[5, 6], &Rows, |s| s == 5, false, false);
        assert_eq!(p.buy(&Rows, RICH), None, "known");
        p.select(6);
        assert_eq!(p.buy(&Rows, Training::new(50, 0, 1_000)), None, "no point");
        assert_eq!(p.buy(&Rows, Training::new(50, 1, 49)), None, "no gold");
        assert_eq!(p.buy(&Rows, RICH), Some(0x0a00_0006));
        assert_eq!(p.buy(&Rows, RICH), None, "waiting");
        assert_eq!(p.on_learned(&Rows, 7), None);
        assert!(p.pending());
        assert_eq!(
            p.on_learned(&Rows, 6),
            Some(super::super::SOUND_BUY_SUCCESS)
        );
        assert!(!p.pending());
        assert!(!p.buy_enabled(RICH), "known now");
        assert_eq!(p.selected(), Some(6), "still selected");
    }

    /// An error ends the wait, so the skill can be bought again. **Fails if**
    /// Buy stays off.
    #[test]
    fn an_error_ends_the_wait() {
        let mut p = LearnSkillPage::new(&[6], &Rows, |_| false, false, false);
        assert!(p.buy(&Rows, RICH).is_some());
        assert_eq!(p.on_error(1), super::super::error_text(SERVICE, 1));
        assert!(p.buy_enabled(RICH));
    }

    /// On a `PvP` map the row is the `PvP` version and Buy sends the skill it
    /// belongs to; elsewhere the skill itself is listed. **Fails if** the
    /// `PvP` version's id is sent.
    #[test]
    fn a_pvp_map_lists_pvp_versions_and_buys_the_skill() {
        let mut p = LearnSkillPage::new(&[10], &Rows, |_| false, true, false);
        assert_eq!(p.entries().first().map(|e| e.skill), Some(11));
        assert_eq!(p.buy(&Rows, RICH), Some(0x0a00_000a));
        assert!(p.on_learned(&Rows, 10).is_some());
        assert_eq!(p.entries().first().map(|e| e.flags), Some(FLAGS_KNOWN));
        let plain = LearnSkillPage::new(&[10], &Rows, |_| false, false, false);
        assert_eq!(plain.entries().first().map(|e| e.skill), Some(10));
    }
}
