//! The HUD district list's travel confirm ([`super::district`]). The rules
//! are `eden_client::maps::world_map::district`'s; this module draws.
//!
//! | Here | Client | Status |
//! |---|---|---|
//! | [`TravelConfirm`] | the yes / no message box, text `0x478`, yes `0x19` (slot 6), no `0x1a` (slot 4) | slots per `dlg_msg` |

use super::Tree;
use super::dlg_msg;

/// The HUD's travel confirm: a [`dlg_msg::ConfirmBox`].
#[derive(Debug)]
pub struct TravelConfirm(dlg_msg::ConfirmBox);

impl TravelConfirm {
    /// Opens the box, centred and modal.
    pub fn open(tree: &mut Tree) -> Self {
        use eden_client::maps::world_map::district::shortcuts::{
            CONFIRM_NO, CONFIRM_TEXT, CONFIRM_YES,
        };
        let text = dlg_msg::ConfirmText {
            body: CONFIRM_TEXT,
            yes: CONFIRM_YES,
            no: CONFIRM_NO,
        };
        Self(dlg_msg::ConfirmBox::open(
            tree,
            text,
            2,
            "DistrictTravelConfirm",
        ))
    }

    /// The answer since the last call: `Some(true)` travel, `Some(false)`
    /// no, or the box closed by Escape.
    pub fn take_answer(&self, tree: &mut Tree) -> Option<bool> {
        self.0.take_answer(tree)
    }

    /// Whether the box is still on the tree.
    #[must_use]
    pub fn is_live(&self, tree: &Tree) -> bool {
        self.0.is_live(tree)
    }

    /// Removes the box.
    pub fn close(self, tree: &mut Tree) {
        self.0.close(tree);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{KeyEvent, Modifiers, UiKey};

    fn press(tree: &mut Tree, key: UiKey) {
        let _ = tree.key(KeyEvent {
            key,
            pressed: true,
            mods: Modifiers::default(),
            repeat: false,
        });
        let _ = tree.key(KeyEvent {
            key,
            pressed: false,
            mods: Modifiers::default(),
            repeat: false,
        });
    }

    /// The HUD's travel confirm is the message box's yes / no pair (yes is a
    /// default button): Space and Enter answer yes, Escape no.
    ///
    /// Fails when the confirm box's buttons lack `with_style`.
    #[test]
    fn space_accepts_the_district_change_confirm() {
        for (key, answer) in [
            (UiKey::Space, true),
            (UiKey::Enter, true),
            (UiKey::Escape, false),
        ] {
            let mut tree = crate::game::test_support::tree([1280, 800]);
            let c = TravelConfirm::open(&mut tree);
            press(&mut tree, key);
            assert_eq!(c.take_answer(&mut tree), Some(answer), "{key:?}");
        }
    }
}
