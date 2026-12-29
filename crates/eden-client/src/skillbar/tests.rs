//! Headless tests: the state machine per `StoC` row, the press truth table
//! row by row, the refusal set, edits, keys and the derived view.

mod edit_tests;
mod order_tests;
mod press_tests;
mod rows_tests;
mod sealed_tests;
mod state_tests;
mod view_tests;

use super::{SkillId, SkillRow, SkillRows};

/// A synthetic skill table: id → row.
#[derive(Debug, Default)]
pub(super) struct Table(pub(super) Vec<(u32, SkillRow)>);

impl SkillRows for Table {
    fn row(&self, skill: SkillId) -> Option<SkillRow> {
        self.0
            .iter()
            .find(|(id, _)| *id == skill.0)
            .map(|&(_, r)| r)
    }

    /// The plain icon: the HD/tame choice is `SkillData`'s.
    fn icon_file(&self, skill: SkillId, _hd_ui: bool, _tame_content: bool) -> Option<u32> {
        self.row(skill).map(|r| r.icon)
    }
}
