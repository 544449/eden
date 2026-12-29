//! The Select Mission dialog's host (`eden_ui::game::select_mission`): on
//! a map with the mission selector flag the party's mission button is
//! "Select Mission"; its click asks for the list (`CtoS 154`, or the list
//! the party table already holds), `471 RedirectList` opens the dialog, and
//! its Enter sends `CtoS 166 {mission, option value, 0}`.
//!
//! The button's two state bits: 1 a pick was sent (cleared by the
//! server's next say: `485`, a new map), 2 the list is awaited or shown
//! (cleared when the dialog closes); the button is enabled only with
//! neither.

use eden_ui::game::Tree;
use eden_ui::game::party::mission::FLAG_SELECT;
use eden_ui::game::select_mission::{
    MissionEntry, OptionEntry, SelectMissionView, SelectMissionWindow, SelectNotify,
};
use eden_ui::game::{Notify, Resources};

use super::{PartyCommand, PartyHost};

/// A pick was sent.
const PENDING: u8 = 1;
/// The list is awaited or shown.
const LISTING: u8 = 2;

/// The dialog, the party table's list and the button's bits.
#[derive(Debug, Default)]
pub(super) struct SelectHost {
    list: Option<SelectMissionView>,
    bits: u8,
    window: Option<SelectMissionWindow>,
    /// The map the list is for.
    map: Option<u32>,
}

/// `missions` as the dialog's rows: each mission's name and description
/// texts from the exe's mission table (0 when not there).
fn rows(missions: &[u16]) -> Vec<MissionEntry> {
    let table = &eden_base::game_tables::exe_tables().0;
    missions
        .iter()
        .map(|&mission| MissionEntry {
            mission,
            name: table.name_id(mission).unwrap_or_default(),
            desc: table
                .desc_id(mission)
                .or_else(|| table.capture_desc_id(mission))
                .unwrap_or_default(),
            // The thumbnail control's file.
            picture: table.thumbnail(mission).unwrap_or_default(),
        })
        .collect()
}

/// A random number for the dialog's random picks.
fn roll() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::from(d.subsec_nanos())),
    );
    #[allow(clippy::cast_possible_truncation, reason = "any 32 bits do")]
    let out = h.finish() as u32;
    out
}

impl PartyHost {
    /// The map's mission button is "Select Mission".
    pub(super) fn select_mode(&self) -> bool {
        self.mission
            .is_some_and(|(_, flags)| flags & FLAG_SELECT != 0)
    }

    /// The mission button is enabled: not greyed by the profile, and on a
    /// selector map neither bit set; in a guild hall as `battle_enabled`.
    pub(super) fn mission_enabled(&self) -> bool {
        if self.guild_battle() {
            return self.battle_enabled();
        }
        !self.mission_blocked
            && (!self.select_mode() || self.select.bits & (PENDING | LISTING) == 0)
    }

    /// The mission button pressed: the wait cancelled while the party is on
    /// its way, "Guild Battle" in a guild hall, "Select
    /// Mission" on a selector map, else the Enter Mission ask (`CtoS 165
    /// {1}`).
    pub(super) fn mission_click(&mut self, tree: &mut Tree) {
        if self.wait_click() {
            // The caller asks the server (`take_redirect_cancel`).
        } else if self.guild_battle() {
            self.battle_click();
        } else if self.select_mode() {
            self.select_click(tree);
        } else if !self.mission_blocked {
            self.commands.push(PartyCommand::EnterMission);
        }
    }

    /// "Select Mission" pressed: the held list opens at once, else it is
    /// asked for.
    fn select_click(&mut self, tree: &mut Tree) {
        if !self.mission_enabled() {
            return;
        }
        self.select.bits |= LISTING;
        self.reproject = true;
        if self.select.list.is_some() {
            self.open_select(tree);
        } else {
            self.commands.push(PartyCommand::GetRedirectList);
        }
    }

    /// `471 RedirectList`: the party table holds it; awaited, it opens.
    pub(super) fn select_list(&mut self, tree: &mut Tree, missions: &[u16], options: &[[u32; 3]]) {
        self.select.list = Some(SelectMissionView {
            missions: rows(missions),
            options: options
                .iter()
                .map(|&[value, name, desc]| OptionEntry { value, name, desc })
                .collect(),
        });
        if self.select.bits & LISTING != 0 {
            self.open_select(tree);
        }
    }

    fn open_select(&mut self, tree: &mut Tree) {
        let Some(view) = self.select.list.as_ref().filter(|v| !v.missions.is_empty()) else {
            // An empty list opens nothing.
            self.select.bits &= !LISTING;
            return;
        };
        if self.select.window.is_none() {
            self.select.window = Some(SelectMissionWindow::open(tree, view));
        }
    }

    /// The dialog's notify; `true` when it was its.
    pub(super) fn select_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.select.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n, roll()) {
            None => return false,
            Some(SelectNotify::Consumed) => {}
            Some(SelectNotify::Enter { mission, value }) => {
                self.commands
                    .push(PartyCommand::SelectMission { mission, value });
                self.select.bits |= PENDING;
                self.close_select(tree);
            }
            Some(SelectNotify::Close) => self.close_select(tree),
        }
        true
    }

    /// Closes the dialog (bit 2 cleared).
    pub(super) fn close_select(&mut self, tree: &mut Tree) {
        if let Some(w) = self.select.window.take() {
            w.close(tree);
        }
        self.select.bits &= !LISTING;
        self.reproject = true;
    }

    /// Each frame: the open dialog sizes its option label to its text, and the
    /// open hero list its width to its names.
    pub fn select_measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.select.window.as_mut() {
            w.measure(tree, res);
        }
        if let Some(w) = self.window.as_ref() {
            w.widen_hero_list(tree, res);
        }
    }

    /// A mission pick waits for its answer.
    #[cfg(test)]
    pub(super) const fn select_pending_for_test(&mut self) {
        self.select.bits |= PENDING;
    }

    /// The server spoke after a pick (`483`, `484`, `485`): the pick is no longer pending.
    pub(super) fn select_answered(&mut self) {
        if self.select.bits & PENDING != 0 {
            self.select.bits &= !PENDING;
            self.reproject = true;
        }
    }

    /// The map `id`: a new one drops the list, the dialog and the bits.
    pub(super) fn select_map(&mut self, tree: &mut Tree, id: u32) {
        if self.select.map.replace(id).is_some_and(|m| m != id) {
            self.select_reset(tree);
            self.select.map = Some(id);
        }
    }

    /// The list, the dialog and the bits go.
    fn select_reset(&mut self, tree: &mut Tree) {
        self.close_select(tree);
        self.select = SelectHost::default();
    }

    /// The shot page: the dialog over `missions` and `options`, row `pick`
    /// picked.
    pub fn open_select_shot(
        &mut self,
        tree: &mut Tree,
        missions: &[u16],
        options: &[[u32; 3]],
        pick: usize,
        hover: usize,
    ) {
        self.select_reset(tree);
        self.select.bits |= LISTING;
        self.select_list(tree, missions, options);
        if let Some(w) = self.select.window.as_mut() {
            w.pick(tree, pick);
            // The pointer over row `hover` shows its highlight.
            if let Some(r) = w.row(hover).and_then(|row| tree.abs_rect(row)) {
                let r = tree.scale().to_device(r);
                tree.input(eden_ui::game::GameInput::PointerMoved([
                    r.x + r.w * 0.5,
                    r.y + r.h * 0.5,
                ]));
            }
        }
    }

    /// Closes the shot page's dialog.
    pub fn close_select_shot(&mut self, tree: &mut Tree) {
        self.select_reset(tree);
    }
}

#[cfg(test)]
mod tests;
