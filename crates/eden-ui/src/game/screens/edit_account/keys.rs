//! Edit Account's key path: the content page's `AddKey`, state [`state::KEY`]
//! (`CdKey` with the shared [`KeyEntry`], `BtnKeyNext`, Back) and state
//! [`state::KEY_INFO`] (`KeyInfo`, `BtnAddKey`, Cancel).
//!
//! - Next is enabled when the five groups hold a whole key (the key frame's
//!   "complete"); it asks for the key check and stays disabled until the
//!   answer ([`EditAccountDialog::key_checked`]).
//! - A known key steps to [`state::KEY_INFO`]; Add Key asks for the add and
//!   stays disabled until the answer ([`EditAccountDialog::key_added`]).
//! - A refused add other than the overlap returns to [`state::KEY_AGAIN`].
//! - While an answer is out the key's edits are locked, so the key added is
//!   the key checked.
//! - The content page's `AddKey` shows on every session, as its form binds
//!   it; a hidden one asks for nothing.
//!
//! Not drawn: `Campaigns` (its art strip) and `KeyInfo`'s art and texts per key
//! type; `KeyInfo` is the empty panel at its form's size. **OURS**: `KeyInfo`
//! always allows the add (the key-type classification is not known), and no
//! "unlocks nothing" error (`0x85`) is shown for the same reason.

use eden_client::session::access_key::AddKeyOutcome;
use eden_client::ui_forms::UiForms;

use super::super::super::{FrameId, Resources, Tree, Unit};
use super::super::account_create::{PageFrame, Panel};
use super::super::key_entry::KeyEntry;
use super::{CONTENT_ART, EditAccountDialog, EditAccountEvent, add, mask, shows, state, text};

/// `KeyInfo`'s own size (`ActCreate-FeatureOnly`, 750 x 330).
pub const INFO_SIZE: [Unit; 2] = [750.0, 330.0];

/// What the add's answer asks of the shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAddAnswer {
    /// Added: the success box ([`text::KEY_ADDED`]), whose OK closes the
    /// screen.
    Added,
    /// The overlap (`0x68`): the overlap box, whose Yes adds again with the
    /// flag.
    Overlap,
    /// Refused with this net error: the error box, the key page again.
    Refused(u32),
    /// The link went with the add out: not known whether it was added.
    Unknown,
}

/// The overlap's net error.
pub const OVERLAP: u32 = 0x68;
/// The overlap box's code (`DlgOverlap`, child `0x1d`).
pub const OVERLAP_CODE: u32 = 0x1d;

/// The key path's frames.
#[derive(Debug)]
pub struct KeyFrames {
    /// `CdKey`: the key page.
    pub page: FrameId,
    /// Its key entry.
    pub entry: KeyEntry,
    /// `BtnKeyNext`.
    pub key_next: FrameId,
    /// `KeyInfo`.
    pub info: FrameId,
    /// `BtnAddKey`.
    pub add_key: FrameId,
    /// The content page's `AddKey`.
    pub content_add: FrameId,
    /// A check or an add is out: its button stays disabled (one send per
    /// press) and the key's edits are locked.
    waiting: bool,
}

impl KeyFrames {
    /// The frames under `window`, `AddKey` in the content page `content`;
    /// `button` makes a nav button `(tree, parent, name, text)`.
    pub fn new(
        tree: &mut Tree,
        window: FrameId,
        content: FrameId,
        button: &dyn Fn(&mut Tree, FrameId, &'static str, u32) -> FrameId,
    ) -> Self {
        let (art, shift) = CONTENT_ART;
        let page = add(
            tree,
            window,
            Some("CdKey"),
            KeyEntry::page_size(None),
            Box::new(PageFrame::with_art(art, shift)),
        );
        let entry = KeyEntry::new(tree, page);
        let info = add(tree, window, Some("KeyInfo"), INFO_SIZE, Box::new(Panel));
        let key_next = button(tree, window, "BtnKeyNext", text::NEXT);
        let add_key = button(tree, window, "BtnAddKey", text::ADD_KEY);
        let content_add = button(tree, content, "AddKey", text::ADD_KEY);
        Self {
            page,
            entry,
            key_next,
            info,
            add_key,
            content_add,
            waiting: false,
        }
    }

    /// An answer out or not: the key's edits locked while one is.
    fn set_waiting(&mut self, tree: &mut Tree, waiting: bool) {
        self.waiting = waiting;
        for id in self.entry.groups {
            tree.set_enabled(id, !waiting);
        }
    }

    /// Whether `id` is one of the key path's frames that notify.
    #[must_use]
    pub fn owns(&self, id: FrameId) -> bool {
        [self.key_next, self.add_key, self.content_add].contains(&id)
            || self.entry.groups.contains(&id)
    }

    /// Whether state `s` is the key page.
    #[must_use]
    pub const fn on_key_page(&self, s: u8) -> bool {
        shows(mask::CD_KEY, s)
    }

    /// Whether a check or an add is out.
    #[must_use]
    pub const fn waiting(&self) -> bool {
        self.waiting
    }

    /// State `s` entered: the frames shown by their masks, the buttons
    /// enabled with a next state and no answer out.
    pub(super) fn enter(&self, tree: &mut Tree, s: u8, has_next: bool) {
        let key = shows(mask::CD_KEY, s);
        let info = shows(mask::KEY_INFO, s);
        for (id, shown) in [
            (self.page, key),
            (self.key_next, key),
            (self.info, info),
            (self.add_key, info),
        ] {
            tree.set_visible(id, shown);
        }
        let enabled = has_next && !self.waiting;
        tree.set_enabled(self.key_next, enabled);
        tree.set_enabled(self.add_key, enabled);
        if key {
            tree.set_key_focus(self.entry.groups.first().copied());
        }
    }

    /// The entry in its page (the base form placed the page).
    pub(super) fn place(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        if !tree.visible(self.page) {
            return;
        }
        let size = tree.content_size(self.page);
        self.entry.place(tree, forms, size);
    }
}

impl EditAccountDialog {
    /// A key group's edit change: the focus moves on at five units; Next is
    /// enabled with a whole key (the next state set to [`state::KEY_INFO`]).
    /// Nothing while an answer is out.
    pub(super) fn key_edited(&mut self, tree: &mut Tree, id: FrameId) {
        if self.keys.waiting || !self.keys.entry.edit_changed(tree, id) {
            return;
        }
        let filled = self.keys.entry.filled(tree);
        if let Some(next) = self.next.get_mut(usize::from(self.state)) {
            *next = filled.then_some(state::KEY_INFO);
        }
        tree.set_enabled(self.keys.key_next, filled && !self.keys.waiting);
    }

    /// The key path's buttons: `Some` when `id` is one of them (with the
    /// event, if any).
    #[allow(
        clippy::option_option,
        reason = "outer: the press was the key path's; inner: the event it raised"
    )]
    pub(super) fn key_press(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        id: FrameId,
    ) -> Option<Option<EditAccountEvent>> {
        if id == self.keys.content_add {
            if !tree.visible(self.keys.content_add) {
                return Some(None);
            }
            self.enter_key_page(tree, forms);
            return Some(None);
        }
        if id == self.keys.key_next {
            if self.keys.waiting || !self.keys.entry.filled(tree) {
                return Some(None);
            }
            self.keys.set_waiting(tree, true);
            tree.set_enabled(self.keys.key_next, false);
            return Some(Some(EditAccountEvent::CheckKey));
        }
        if id == self.keys.add_key {
            if self.keys.waiting || self.state != state::KEY_INFO {
                return Some(None);
            }
            self.keys.set_waiting(tree, true);
            tree.set_enabled(self.keys.add_key, false);
            return Some(Some(EditAccountEvent::AddKey { force: false }));
        }
        None
    }

    /// The key page, empty, Back to the state up.
    fn enter_key_page(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        self.keys.entry.clear(tree);
        if let Some(p) = self.previous.get_mut(usize::from(state::KEY)) {
            *p = Some(self.state);
        }
        if let Some(n) = self.next.get_mut(usize::from(state::KEY)) {
            *n = None;
        }
        self.enter(tree, None, forms, state::KEY);
    }

    /// The key as the check and the add send it. Account data: never
    /// logged; the caller zeroes it after the send.
    #[must_use]
    pub fn take_key(&self, tree: &mut Tree) -> String {
        self.keys.entry.key(tree)
    }

    /// Whether the screen waits for a key answer.
    #[must_use]
    pub const fn awaits_key(&self) -> bool {
        self.keys.waiting
    }

    /// The key check's answer: the wait ends whatever page is up; on the
    /// key page, known steps to [`state::KEY_INFO`] with Add Key allowed
    /// (OURS: always) and refused re-enables Next (the shell shows the error
    /// box). Nothing while no check is out.
    pub fn key_checked(&mut self, tree: &mut Tree, forms: Option<&UiForms>, known: bool) {
        if !self.keys.waiting {
            return;
        }
        self.keys.set_waiting(tree, false);
        if !self.keys.on_key_page(self.state) {
            return;
        }
        // The page left and opened again meanwhile holds no key: the answer
        // was another one's.
        if known && self.keys.entry.filled(tree) {
            if let Some(n) = self.next.get_mut(usize::from(state::KEY_INFO)) {
                *n = Some(state::ADD);
            }
            self.enter(tree, None, forms, state::KEY_INFO);
        } else {
            let filled = self.keys.entry.filled(tree);
            tree.set_enabled(self.keys.key_next, filled);
        }
    }

    /// The add's answer: added (or not known) clears the key; the overlap
    /// keeps it for the forced add; another refusal returns to the key page
    /// ([`state::KEY_AGAIN`], Back to the content page). The wait ends on any
    /// answer; `None` while no add is out or off [`state::KEY_INFO`] (the
    /// shell then tells the answer itself).
    pub fn key_added(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        outcome: AddKeyOutcome,
    ) -> Option<KeyAddAnswer> {
        if !self.keys.waiting {
            return None;
        }
        self.keys.set_waiting(tree, false);
        if self.state != state::KEY_INFO {
            return None;
        }
        Some(match outcome {
            AddKeyOutcome::Added => {
                self.keys.entry.clear(tree);
                KeyAddAnswer::Added
            }
            AddKeyOutcome::Unknown => {
                self.keys.entry.clear(tree);
                KeyAddAnswer::Unknown
            }
            AddKeyOutcome::Refused { error: OVERLAP } => KeyAddAnswer::Overlap,
            AddKeyOutcome::Refused { error } => {
                let back = self
                    .previous
                    .get(usize::from(state::KEY))
                    .copied()
                    .flatten();
                if let Some(p) = self.previous.get_mut(usize::from(state::KEY_AGAIN)) {
                    *p = back;
                }
                let filled = self.keys.entry.filled(tree);
                if let Some(n) = self.next.get_mut(usize::from(state::KEY_AGAIN)) {
                    *n = filled.then_some(state::KEY_INFO);
                }
                self.enter(tree, None, forms, state::KEY_AGAIN);
                KeyAddAnswer::Refused(error)
            }
        })
    }

    /// The overlap box's answer: Yes asks for the add again with the flag
    /// (one send), No re-enables Add Key.
    pub fn overlap_answered(&mut self, tree: &mut Tree, yes: bool) -> Option<EditAccountEvent> {
        if self.keys.waiting || self.state != state::KEY_INFO {
            return None;
        }
        if yes {
            self.keys.set_waiting(tree, true);
            tree.set_enabled(self.keys.add_key, false);
            return Some(EditAccountEvent::AddKey { force: true });
        }
        tree.set_enabled(self.keys.add_key, true);
        None
    }

    /// A send the flow refused (nothing went out): the wait ends, the page
    /// is usable again. Nothing while no answer is out.
    pub fn key_not_sent(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if !self.keys.waiting {
            return;
        }
        self.keys.set_waiting(tree, false);
        self.enter(tree, None, forms, self.state);
    }

    /// The key page as the content page's Add Key shows it (a shot page's
    /// way in; nothing is sent from it).
    pub fn show_key_page(&mut self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        self.show_content(tree, res, forms);
        self.enter_key_page(tree, forms);
    }
}
