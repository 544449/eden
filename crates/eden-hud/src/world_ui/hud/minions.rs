//! The minion list (`eden_ui::game::party_minions`): toggled by the bound
//! action `0xfd` (the gamepad's D-up hold), its rows the local party's team
//! agents with the minion or spirit class bit, each frame.
//!
//! - **Toggle.** Open → closed, else opened with the pin when pinning (pref
//!   `0x67`) and the toggle's key after the title.
//! - **Close.** The close box and the close-UI key (`CloseAllPanels`; the
//!   gamepad's B keeps it, `close_ui`).
//! - **Reopen.** None at a map's load: the dialog has no Start menu item,
//!   and creating the game view reopens only the remembered dialogs that have
//!   one (`reopen`).
//!
//! Eden-original glue; the rules are the window module's.

use eden_ui::game::party_minions::{MinionNotify, MinionView, MinionWindow, TOGGLE_ACTION};
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, Tree};

/// The window while open.
#[derive(Debug, Default)]
pub(crate) struct MinionsHost {
    window: Option<MinionWindow>,
}

impl MinionsHost {
    /// The bound action: toggles the window. `true` when it was the toggle.
    pub(crate) fn key(
        &mut self,
        tree: &mut Tree,
        action: u16,
        pinning: bool,
        hotkey: Option<LabelText>,
    ) -> bool {
        if action != TOGGLE_ACTION {
            return false;
        }
        if let Some(w) = self.window.take() {
            w.close(tree);
        } else {
            let w = MinionWindow::open(tree, &MinionView::default());
            w.set_hotkey(tree, hotkey);
            eden_ui::game::widgets::window_frame::show_pin(tree, w.window, pinning);
            self.window = Some(w);
        }
        true
    }

    /// Each frame: the rows.
    pub(crate) fn frame(&mut self, tree: &mut Tree, view: &MinionView) {
        if let Some(w) = self.window.as_mut() {
            w.update(tree, view);
            w.relayout(tree);
        }
    }

    /// Whether the window is open.
    pub(crate) const fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// A notify on the window: `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, notify) {
            MinionNotify::Pass(_) => false,
            MinionNotify::Consumed => true,
            MinionNotify::Closed => {
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_ui::game::Notify;
    use eden_ui::game::party_minions::{FRAME_NAME, MinionView, TOGGLE_ACTION};

    use super::MinionsHost;

    /// `0xfd` opens the window and closes it again; another action is not
    /// taken; the close box closes it. Fails when the action test is dropped
    /// (any key opens it).
    #[test]
    fn the_toggle_opens_and_closes_it() {
        let mut tree = eden_ui::game::test_support::tree([1024, 768]);
        let mut host = MinionsHost::default();
        assert!(!host.key(&mut tree, 0x8e, false, None));
        assert!(!host.is_open());
        assert!(host.key(&mut tree, TOGGLE_ACTION, false, None));
        let root = tree.root();
        let window = tree.find_child_by_name(root, FRAME_NAME);
        assert!(window.is_some());
        host.frame(&mut tree, &MinionView::default());
        assert!(host.key(&mut tree, TOGGLE_ACTION, false, None));
        assert!(!host.is_open());
        assert!(host.key(&mut tree, TOGGLE_ACTION, false, None));
        let window = tree.find_child_by_name(root, FRAME_NAME);
        assert!(window.is_some_and(|w| host.on_notify(&mut tree, Notify::CloseClicked(w))));
        assert!(!host.is_open());
    }
}
