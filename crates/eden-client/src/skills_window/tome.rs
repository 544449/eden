//! The skill tome window,
//! GWToolbox's `hide_known_skills` on it (the tome half, `GameSettings.cpp`
//! 156–163) and its `change_secondary_for_tome` (`InventoryManager.cpp`
//! 628–760, 2026; `.h` 74, on).
//!
//! | here | what it does |
//! |---|---|
//! | [`TomeBegin`] | `340` → the open tome window goes; a valid item opens a dialog titled with the item's coded name |
//! | [`tome_rows`] | Every skill of the account's unlocked set of the tome's profession, elite iff the tome is, whose chapter is owned; each row marked when known, in id order; the selection kept |
//! | [`list_title`] | The list's title: the encoding `(elite ? 0xe612 : 0xe613, 10, the profession's name)` |
//! | [`learn_enabled`] | Learn on while a row is selected and its flags lack `0x2` |
//! | afterwards | Learn → `CtoS 109`, the window goes; Cancel: it goes; the controlled agent has neither profession as the tome's → it goes; the tome item is removed → it goes; a change of the skills → the list again |
//!
//! Source: GWToolbox's behaviour.

use std::collections::BTreeSet;

use crate::skill::SkillId;
use crate::skillbar::data::{SkillRows, flag};

/// The window's strings.
pub mod text {
    /// The Learn button.
    pub const LEARN: u32 = 0xe58b;
    /// The Cancel button.
    pub const CANCEL: u32 = 0x18;
    /// The help (a markup text).
    pub const HELP: u32 = 0xe58c;
    /// The list's title for an elite tome.
    pub const LIST_ELITE: u32 = 0xe612;
    /// The list's title for a plain tome.
    pub const LIST: u32 = 0xe613;
}

/// A row's flags when the character knows the skill (else 0).
pub const KNOWN: u32 = 3;
/// A selected row with this flag leaves Learn off.
pub const NO_LEARN: u32 = 0x2;
/// The tome's profession is below the profession count.
pub const PROFESSIONS: u8 = 11;

/// The tome window's opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TomeBegin {
    /// The tome item.
    pub item: u32,
    /// Its profession.
    pub profession: u8,
    /// Whether it teaches elites.
    pub elite: bool,
}

impl TomeBegin {
    /// `340 {item, profession, elite}`; `None` for an item id 0 or a
    /// profession past the table.
    #[must_use]
    pub fn from_wire(item: u32, profession: u8, elite: u8) -> Option<Self> {
        (item != 0 && profession < PROFESSIONS).then_some(Self {
            item,
            profession,
            elite: elite != 0,
        })
    }
}

/// One list row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TomeRow {
    /// The skill.
    pub skill: SkillId,
    /// [`KNOWN`] or 0.
    pub flags: u32,
}

/// The list's rows: `unlocked` (the account's) filtered to the tome's
/// profession, its elite-ness and `chapters` (`None`: not known, every
/// chapter), flagged [`KNOWN`] when `learned` holds it; with `hide_known`
/// (GWToolbox), the known rows are not added.
#[must_use]
pub fn tome_rows(
    tome: &TomeBegin,
    rows: &dyn SkillRows,
    unlocked: &BTreeSet<SkillId>,
    learned: &BTreeSet<SkillId>,
    chapters: Option<u32>,
    hide_known: bool,
) -> Vec<TomeRow> {
    unlocked
        .iter()
        .filter_map(|&skill| {
            let row = rows.row(skill)?;
            let elite = row.flags & flag::ELITE != 0;
            let chapter_ok =
                chapters.is_none_or(|m| m.checked_shr(row.campaign).unwrap_or(0) & 1 != 0);
            (row.profession == tome.profession && elite == tome.elite && chapter_ok).then(|| {
                TomeRow {
                    skill,
                    flags: if learned.contains(&skill) { KNOWN } else { 0 },
                }
            })
        })
        .filter(|r| !(hide_known && r.flags & crate::qol::KNOWN_SKILL_FLAGS != 0))
        .collect()
}

/// The list's title id, for the encoding `(id, 10, encode(profession name))`.
#[must_use]
pub const fn list_title(tome: &TomeBegin) -> u32 {
    if tome.elite {
        text::LIST_ELITE
    } else {
        text::LIST
    }
}

/// Learn's state for the selected row.
#[must_use]
pub fn learn_enabled(selected: Option<&TomeRow>) -> bool {
    selected.is_some_and(|r| r.flags & NO_LEARN == 0)
}

/// The controlled agent's professions changed: the window goes unless one of
/// them is the tome's.
#[must_use]
pub const fn closes_on_professions(tome: &TomeBegin, primary: u8, secondary: u8) -> bool {
    primary != tome.profession && secondary != tome.profession
}

/// GWToolbox's tome prompt: the tome models it knows and their professions
/// (`InventoryManager.cpp`): the plain and the elite tome of each core-ten
/// profession.
pub const PROFESSION_TOMES: [(u32, u32, u8); 10] = [
    (21_786, 21_796, 7),
    (21_787, 21_797, 5),
    (21_788, 21_798, 4),
    (21_789, 21_799, 6),
    (21_790, 21_800, 3),
    (21_791, 21_801, 1),
    (21_792, 21_802, 2),
    (21_793, 21_803, 10),
    (21_794, 21_804, 8),
    (21_795, 21_805, 9),
];

/// The profession a tome model needs (GWToolbox's table), if it is one.
#[must_use]
pub fn tome_profession(model: u32) -> Option<u8> {
    PROFESSION_TOMES
        .iter()
        .find(|&&(plain, elite, _)| model == plain || model == elite)
        .map(|&(_, _, p)| p)
}

/// GWToolbox's `PendingTomeUseStage`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TomeUseStage {
    /// The prompt is up.
    Prompt,
    /// The secondary change was sent; waiting for it.
    AwaitProfession,
}

/// GWToolbox's tome prompt timeout (`TIMER_INIT + 3000`), seconds.
pub const TOME_TIMEOUT: f32 = 3.0;

/// What the tome prompt does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TomeUseStep {
    /// Show the prompt.
    Prompt,
    /// Send the secondary profession change.
    SetSecondary(u8),
    /// Use the tome now.
    Use(u32),
    /// Nothing (yet).
    Wait,
    /// Give up (timeout or cancel).
    Cancel,
}

/// GWToolbox's pending tome use: an intercepted use of a profession tome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingTome {
    /// The tome item.
    pub item: u32,
    /// The profession it needs.
    pub profession: u8,
    stage: TomeUseStage,
    /// Seconds since the change was sent.
    waited: f32,
}

impl PendingTome {
    /// A use of `model` (item `item`) with the switch on is held back for the
    /// prompt when the model is a profession tome and the character has neither
    /// profession; `None` lets the use go.
    #[must_use]
    pub fn intercept(item: u32, model: u32, primary: u8, secondary: u8) -> Option<Self> {
        let profession = tome_profession(model)?;
        (primary != profession && secondary != profession).then_some(Self {
            item,
            profession,
            stage: TomeUseStage::Prompt,
            waited: 0.0,
        })
    }

    /// The prompt's OK: change the secondary when that profession is
    /// unlocked, else use the tome as it is.
    pub fn confirm(&mut self, unlocked: bool) -> TomeUseStep {
        if !unlocked {
            return TomeUseStep::Use(self.item);
        }
        self.stage = TomeUseStage::AwaitProfession;
        self.waited = 0.0;
        TomeUseStep::SetSecondary(self.profession)
    }

    /// Each frame while waiting: the tome is used once the secondary is
    /// the tome's; after [`TOME_TIMEOUT`] the use is dropped.
    pub fn advance(&mut self, dt: f32, secondary: u8) -> TomeUseStep {
        if self.stage != TomeUseStage::AwaitProfession {
            return TomeUseStep::Wait;
        }
        if secondary == self.profession {
            return TomeUseStep::Use(self.item);
        }
        self.waited += dt.max(0.0);
        if self.waited > TOME_TIMEOUT {
            TomeUseStep::Cancel
        } else {
            TomeUseStep::Wait
        }
    }

    /// The stage.
    #[must_use]
    pub const fn stage(&self) -> TomeUseStage {
        self.stage
    }
}

#[cfg(test)]
mod tests;
