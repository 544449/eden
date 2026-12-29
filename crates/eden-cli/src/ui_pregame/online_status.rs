//! The character select's `StatusOverride` list.
//!
//! - **The client's Play** reads the list's pick and the login completion sends
//!   it (`CtoA 14`): [`PregameContent::status_pick`] is what a Play hands the
//!   flow (`FlowCommand::PlayWith`), and the shell's friend table takes it.
//! - **GWToolbox's "Remember my online status"** (`GameSettings.cpp`
//!   1180–1182, 671–676): a character select built selects the option of
//!   the status at the last map load, while the switch is on
//!   (`eden_client::qol::social::StatusMemory`).
//!
//! Source: the remember rule from GWToolbox++ `GameSettings.cpp` (`origin/dev`
//! `090f4ef59`).

use eden_client::options::{EdenPref, PrefId};
use eden_ui::game::Tree;
use eden_ui::game::screens::char_select::STATUS_ITEMS;
use eden_ui::game::widgets::drop_list::DropList;

use super::PregameContent;

/// The character select's `StatusOverride` child name (the form's).
const STATUS_LIST: &str = "StatusOverride";

impl PregameContent {
    /// The status the list's pick names (`STATUS_ITEMS`' user param); the
    /// client's item 0, online, without a character select.
    pub(super) fn status_pick(&self, tree: &mut Tree) -> u32 {
        let online = STATUS_ITEMS[0].1;
        let Some(id) = self
            .ui
            .char_select()
            .and_then(|s| s.ids().child(STATUS_LIST))
        else {
            return online;
        };
        tree.control_mut::<DropList>(id)
            .and_then(|list| STATUS_ITEMS.get(list.selected()))
            .map_or(online, |&(_, status)| status)
    }

    /// After a character select build: the remembered status's option,
    /// while the switch is on (a session's screens only).
    pub(super) fn status_built(&self, tree: &mut Tree) {
        let remember = self
            .options
            .pref(PrefId::Eden(EdenPref::RememberOnlineStatus))
            != 0;
        let Some(status) = self
            .flow
            .as_ref()
            .and_then(|f| f.link.status.borrow().memory.preselect(remember))
        else {
            return;
        };
        let Some(row) = STATUS_ITEMS
            .iter()
            .position(|&(_, s)| s == u32::from(status))
        else {
            return;
        };
        if let Some(list) = self
            .ui
            .char_select()
            .and_then(|s| s.ids().child(STATUS_LIST))
            .and_then(|id| tree.control_mut::<DropList>(id))
        {
            tracing::info!(status, "character select: the remembered status selected");
            list.set_selected(row);
        }
    }
}
