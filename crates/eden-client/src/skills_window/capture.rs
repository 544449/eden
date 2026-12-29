//! The Signet of Capture dialog, GWToolbox's
//! `hide_nonelites_on_capture` on it (`GameSettings.cpp` 163–172, off)
//! and its `hide_known_skills` (the capture half, 158–161).
//!
//! | here | what it does |
//! |---|---|
//! | [`CaptureLists`] | `216 SkillCaptureBossList` appends the bosses; `215 SkillCaptureSkillList` the skills; `212 SkillCaptureBegin` opens the dialog with both lists and empties them |
//! | [`CaptureBegin`] | The open dialog goes, then the new one opens |
//! | [`capture_rows`], [`message`] | One boss row per boss (its name), one skill row per skill in the server's order, marked when known; the text `0x363` with no skills, `0x362` when every one is known, else `0x361` |
//! | [`list_title`] | The list's title: `0x364` over the primary and secondary professions, or `0x365` over the primary alone when there is no secondary |
//! | [`accept`] | Accept on for a selected row whose flags lack `0x1` and whose chapter is owned; a selected unknown row of a chapter not owned leaves it off with the tip `0x11688 {skill name, chapter product name}` |
//! | [`CaptureEvent`] | Accept → `CtoS 91`, the dialog goes; Cancel → `CtoS 90`, it goes; a new selection → [`accept`] again; the close box → `CtoS 90`; `213` → it goes, nothing sent; a skill learned → a listed row of it re-added known ([`learned`]) |
//!
//! Source: GWToolbox's behaviour; GWCA names are labels only.

use std::collections::BTreeSet;

use crate::skill::SkillId;
use crate::skillbar::data::{SkillRows, flag};
use crate::ui_strings::StringKey;

/// The dialog's strings.
pub mod text {
    /// The Accept button ("Capture").
    pub const ACCEPT: u32 = 0x35f;
    /// The Cancel button.
    pub const CANCEL: u32 = 0x360;
    /// The boss list's heading ("Bosses in Range:").
    pub const BOSSES: u32 = 0x35d;
    /// The text when some listed skill is new ("Select one of …").
    pub const SOME_NEW: u32 = 0x361;
    /// The text when every listed skill is known ("You have already learned
    /// …").
    pub const ALL_KNOWN: u32 = 0x362;
    /// The text with no skill listed ("No valid skills were found. …").
    pub const NONE: u32 = 0x363;
    /// The list's title over both professions ("Monk/Necromancer Skills").
    pub const LIST_TWO: u32 = 0x364;
    /// The list's title over the primary alone ("Monk Skills").
    pub const LIST_ONE: u32 = 0x365;
    /// Accept's tip for a chapter not owned: `{skill name, product name}`.
    pub const NOT_OWNED: u32 = 0x11688;
    /// The caption.
    pub const CAPTION: u32 = 0x35c;
}

/// A row's flags when the character knows the skill (else 0).
pub const KNOWN: u32 = 3;
/// A selected row with this flag leaves Accept off.
pub const NO_ACCEPT: u32 = 0x1;

/// The lists `215` / `216` build up for the next `212`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureLists {
    bosses: Vec<u32>,
    skills: Vec<u32>,
}

impl CaptureLists {
    /// `216`: bosses (agent ids) appended.
    pub fn add_bosses(&mut self, agents: &[u32]) {
        self.bosses.extend_from_slice(agents);
    }

    /// `215`: skills appended.
    pub fn add_skills(&mut self, skills: &[u32]) {
        self.skills.extend_from_slice(skills);
    }

    /// `212`: the dialog's lists, and both emptied.
    pub fn begin(&mut self) -> CaptureBegin {
        CaptureBegin {
            bosses: std::mem::take(&mut self.bosses),
            skills: std::mem::take(&mut self.skills)
                .into_iter()
                .map(SkillId)
                .collect(),
        }
    }
}

/// What `212` opens the dialog with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureBegin {
    /// The bosses' agent ids.
    pub bosses: Vec<u32>,
    /// The skills offered, in the server's order.
    pub skills: Vec<SkillId>,
}

/// One skill row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureRow {
    /// The skill.
    pub skill: SkillId,
    /// [`KNOWN`] or 0.
    pub flags: u32,
}

/// GWToolbox's two switches on the dialog's rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureFilter {
    /// `hide_known_skills`.
    pub hide_known: bool,
    /// `hide_nonelites_on_capture`.
    pub hide_non_elites: bool,
}

impl CaptureFilter {
    /// Whether GWToolbox blocks the row's add (`OnSkillList_UICallback`):
    /// a known row with `hide_known`; a skill the table does not mark
    /// elite with `hide_non_elites` (a skill not in the table is let
    /// through, as GWToolbox's `skill && !skill->IsElite`).
    #[must_use]
    pub fn blocks(self, row: &CaptureRow, table: &dyn SkillRows) -> bool {
        (self.hide_known && row.flags & crate::qol::KNOWN_SKILL_FLAGS != 0)
            || (self.hide_non_elites
                && table
                    .row(row.skill)
                    .is_some_and(|r| r.flags & flag::ELITE == 0))
    }
}

/// The dialog's rows: each offered skill flagged [`KNOWN`] when `learned` holds
/// it, less the rows `filter` blocks.
#[must_use]
pub fn capture_rows(
    begin: &CaptureBegin,
    learned: &BTreeSet<SkillId>,
    table: &dyn SkillRows,
    filter: CaptureFilter,
) -> Vec<CaptureRow> {
    begin
        .skills
        .iter()
        .map(|&skill| CaptureRow {
            skill,
            flags: if learned.contains(&skill) { KNOWN } else { 0 },
        })
        .filter(|r| !filter.blocks(r, table))
        .collect()
}

/// The dialog's text: counted over every offered skill (GWToolbox's switches
/// block the rows, not the count).
#[must_use]
pub fn message(begin: &CaptureBegin, learned: &BTreeSet<SkillId>) -> u32 {
    if begin.skills.is_empty() {
        text::NONE
    } else if begin.skills.iter().all(|s| learned.contains(s)) {
        text::ALL_KNOWN
    } else {
        text::SOME_NEW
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

/// Accept's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accept {
    /// On.
    On,
    /// Off (no row, or a known one).
    Off,
    /// Off, with the tip [`text::NOT_OWNED`]: the skill's chapter is not
    /// owned.
    NotOwned,
}

/// Each chapter's product name, by chapter (7 chapters).
pub const CHAPTER_PRODUCT_NAMES: [u32; 7] =
    [0x86a, 0x9fdb, 0x9fdd, 0x9fdf, 0xe22a, 0x1_1b83, 0x1_8f06];

/// Accept's tip when [`Accept::NotOwned`]
/// (`encode(0x11688, 10, encode(skill name), 11, encode(product name))`);
/// `None` for a chapter past the table.
#[must_use]
pub fn not_owned_tip(skill_name: u32, chapter: u32) -> Option<StringKey> {
    let product = *CHAPTER_PRODUCT_NAMES.get(usize::try_from(chapter).ok()?)?;
    StringKey::nested(text::NOT_OWNED, &[skill_name, product])
}

/// Accept's state for the selected row: `chapter` its skill's chapter,
/// `chapters` the owned mask (`None`: not known, every chapter).
#[must_use]
pub fn accept(selected: Option<&CaptureRow>, chapter: u32, chapters: Option<u32>) -> Accept {
    match selected {
        Some(r) if r.flags & NO_ACCEPT == 0 => {
            if chapters.is_none_or(|m| m.checked_shr(chapter).unwrap_or(0) & 1 != 0) {
                Accept::On
            } else {
                Accept::NotOwned
            }
        }
        _ => Accept::Off,
    }
}

/// `skill` learned while the dialog is open: a listed row of it is re-added
/// known (which `filter` may block). Eden keeps the row's place (the list keeps
/// the host's order). `true` when a row changed.
pub fn learned(
    rows: &mut Vec<CaptureRow>,
    skill: SkillId,
    table: &dyn SkillRows,
    filter: CaptureFilter,
) -> bool {
    let Some(i) = rows.iter().position(|r| r.skill == skill) else {
        return false;
    };
    let known = CaptureRow {
        skill,
        flags: KNOWN,
    };
    if filter.blocks(&known, table) {
        rows.remove(i);
    } else if let Some(r) = rows.get_mut(i) {
        *r = known;
    }
    true
}

/// What the dialog does on a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureEvent {
    /// Accept: `CtoS 91 {skill}`, then the dialog goes.
    Complete(SkillId),
    /// Cancel or the close box: `CtoS 90`, then the dialog goes.
    Cancel,
}

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;
