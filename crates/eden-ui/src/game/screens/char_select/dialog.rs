//! The screen's side of the delete confirmation and its typed-name guard.

use super::CharSelectScreen;
use crate::game::screens::char_delete::{self, DeleteIds};
use crate::game::widgets::edit_box::EditBox;
use crate::game::{Resources, Tree, UiScale, Unit};
use eden_client::CharacterName;

/// The typed-name comparison behind Delete (the name fix-up, then the string compare):
/// `CharacterName::matches_typed`, fed the edit's units, returning only a `bool`.
pub type NameGuard = fn(&CharacterName, &[u16]) -> bool;

/// The default guard of a freshly built screen: fails closed, so Delete never
/// enables until the composition root passes `CharacterName::matches_typed`
/// through [`CharSelectScreen::set_guard`] (`PregameUi` hands on the shell's
/// guard).
pub fn guard_unavailable(_: &CharacterName, _: &[u16]) -> bool {
    false
}

impl CharSelectScreen {
    /// The delete dialog's typed-name guard: `CharacterName::matches_typed` (it
    /// lives in `eden-client`, never here). Takes effect on the next edit
    /// change.
    pub fn set_guard(&mut self, guard: NameGuard) {
        self.guard = guard;
    }

    /// The open delete dialog, if any.
    pub fn delete_dialog(&self) -> Option<&DeleteIds> {
        self.delete.as_ref()
    }

    /// Opens the delete confirmation for `slot` (the `CharDelete` notify): prompt, edit (key
    /// focus), Delete (created disabled), Cancel, placed by [`char_delete::delete_layout`] with the prompt's
    /// stand-in size (see [`Self::open_delete_measured`]). A ROOT child (the client's is
    /// The select frame's child `0xf`), so its Enter/Escape registrations and
    /// Esc-close work; the screen's own removal takes it too
    /// ([`Self::close_delete`] first).
    pub fn open_delete(&mut self, tree: &mut Tree, slot: usize) {
        self.open_delete_sized(tree, slot, None);
    }

    /// [`Self::open_delete`] with the prompt measured, as the client's size
    /// query does, once its string has loaded (else the stand-in). The
    /// `CharDelete` click takes this path.
    pub fn open_delete_measured(&mut self, tree: &mut Tree, res: &mut Resources, slot: usize) {
        let scale = *tree.scale();
        let prompt = self.measure_prompt(res, &scale, slot);
        self.open_delete_sized(tree, slot, prompt);
    }

    /// The prompt's `[width, height]` laid out at [`char_delete::native::ASK_W`].
    pub(super) fn measure_prompt(
        &self,
        res: &mut Resources,
        scale: &UiScale,
        slot: usize,
    ) -> Option<[Unit; 2]> {
        let card = self.roster.characters().get(slot)?;
        char_delete::measure_prompt(res, scale, card)
    }

    /// Re-lays an open delete dialog with its prompt measured (a language
    /// switch changes the prompt).
    pub(super) fn relayout_delete(&self, tree: &mut Tree, res: &mut Resources) {
        let Some(d) = self.delete else {
            return;
        };
        let scale = *tree.scale();
        let Some(prompt) = self.measure_prompt(res, &scale, d.slot) else {
            return;
        };
        char_delete::relayout(tree, &d, prompt);
    }

    pub(super) fn open_delete_sized(
        &mut self,
        tree: &mut Tree,
        slot: usize,
        prompt: Option<[Unit; 2]>,
    ) {
        if slot >= self.roster.characters().len() {
            return;
        }
        self.close_delete(tree);
        self.delete = Some(char_delete::open(tree, &self.roster, slot, prompt));
        // Enter is the dialog's, never Play's, while it is up.
        tree.set_default_button(self.frame, None);
    }

    /// Closes the delete dialog (Cancel, Escape, after Delete, or before the
    /// screen is removed): its frames and edit buffer drop now.
    pub fn close_delete(&mut self, tree: &mut Tree) {
        if let Some(d) = self.delete.take() {
            tree.remove(d.window);
            self.focus_ring(tree);
            tree.set_default_button(self.frame, Some(self.play));
        }
    }

    /// The typed text against the card's real name, the Obfuscator on or off
    /// (GWToolbox swaps only the Info block's copy).
    pub(super) fn guard_passes(&self, tree: &mut Tree, d: &DeleteIds) -> bool {
        let Some(card) = self.roster.characters().get(d.slot) else {
            return false;
        };
        let guard = self.guard;
        tree.control_mut::<EditBox>(d.edit)
            .is_some_and(|e| guard(&card.name, e.typed_units()))
    }

    /// The delete dialog when its text changed: Delete enables only on an exact match after
    /// the name fix-up.
    pub(super) fn check_guard(&self, tree: &mut Tree) {
        if let Some(d) = self.delete {
            let pass = self.guard_passes(tree, &d);
            tree.set_enabled(d.delete, pass);
        }
    }
}
