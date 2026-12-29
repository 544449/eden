//! The character-select screen: the ring screen only.
//!
//! | Here | Client |
//! |---|---|
//! | [`build_char_select`] | the screen, placed by form `UiCharSelect` |
//! | [`CHILDREN`] | its parts, codes and styles from the client |
//! | [`CharSelectScreen::update_states`] | the button states (see there) |
//! | [`InfoBlock`] | the character info ([`info_rows`]) |
//! | [`CharSelectScreen::open_delete`] | the delete dialog; `char_delete::delete_layout` |
//! | [`SORT_LABEL_W`] and the `Sort:` label | the sort drop list |
//! | [`text_height`] | the default text height |
//! | empty-slot cards: [`SortOrder::order`], a pick (`PregameEvent::SelectionCleared`), a double click | empty slots on the ring |
//!
//! **Buttons emit, the shell acts.** [`CharSelectScreen::event`] turns the
//! tree's notifies into `PregameEvent`s; nothing here sends, logs or leaves
//! the screen. An event names a roster SLOT (arrival order), never a name.
//!
//! **Runtime text.** The character name is drawn only through
//! `SlotValue::Glyphs(card.name.as_str_for_glyph())`, called inline in the
//! request ([`InfoBlock`], `char_delete::DeletePrompt`). It is compared only by
//! `CharacterName::matches_typed`, which lives in `eden-client`; without it the
//! guard fails closed ([`guard_unavailable`]). The delete dialog's edit text never
//! leaves the `EditBox`.
//!
//! **Placement.** Children are placed by the `[UiCharSelect]` form (forms file
//! `fileId 96337`, `place_form`), without the archive by Eden's own plain
//! layout (`PLAIN`).

mod build;
mod children;
mod dialog;
mod events;
mod info_block;
mod lines;
mod place;
mod sort;
mod territory;
#[cfg(test)]
mod tests;

use crate::game::card_ring::CardRing;
use crate::game::forms::plain::PlainForms;
use crate::game::screens::char_delete::DeleteIds;
use crate::game::screens::{PregameModel, Restrictions};
use crate::game::widgets::drop_list::DropList;
use crate::game::widgets::label::Label;
use crate::game::{Control, DrawList, FrameId, FrameView, Resources, Tree, UiSound, Unit, skin};
use build::first_slot;
use eden_client::pregame::PregameCharacters;
use lines::SlotCount;
use std::sync::Arc;

pub use build::{SCREEN_FADE, build_char_select};
pub use children::{
    CHILDREN, ChildDef, ChildKind, DROP_LIST_H, STATUS_ITEMS, UNDER_CHILDREN, button_skin, code,
    style,
};
pub use dialog::{NameGuard, guard_unavailable};
pub use info_block::{
    INFO_FADE, INFO_LEFT, INFO_NATIVE, InfoBlock, char_restriction, info, info_native,
    info_native_for, info_rows, mode_icon_rects, text_height,
};
pub use lines::{INFO_PITCH, SLOT_COUNT_TEXT};
pub(super) use lines::{line_request, measure_key};
pub use sort::{SORT_ITEMS, SortOrder, slot_order_after_delete, slot_positions, slot_total};
pub use territory::{
    CLOSEST, TERRITORY_INTL, TERRITORY_NAME_INTL, TERRITORY_NAMES, TERRITORY_ORDER,
    TerritoryChoice, territory_available, territory_choice, territory_items, territory_language,
};

/// The select screen's form.
pub const FORM: &str = "UiCharSelect";

/// The form's design size (`DefSize`).
pub const DESIGN: [Unit; 2] = [1024.0, 768.0];

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[UiCharSelect] 1024 768
32 .:10 Sort~:250 . CurrTerritory:~180 StatusOverride:190
160 Info~:~260 . Purchase~:~260
40 .:30 TxtCharRestrict~:280 . TxtAcctRestrict~:280 . .:316
*
250 Selector
16 Selector+SlotCount~
34 Selector+Logout:116 EditAcct:116 CharRename:116 . Play+PlayNoChar:116 CharCreate+CharCreateNoChar:116 Selector+CharDelete:116",
);

/// The `Sort` label's text id.
pub const SORT_LABEL: u32 = 0x8d75;

/// The label's text style.
pub const SORT_LABEL_STYLE: u32 = 8;

/// The label's width until it is measured. The client's is its measured
/// text (placed at its native size), which [`CharSelectScreen::place_measured`]
/// takes in the language shown; this stand-in (no `Resources`, or the string
/// still loading) is the English label at style 8, `Normal`, on the retail
/// archive (36; 28 to 40 across the six sizes, measured). The text is
/// right-aligned in it. The label and its list are hidden while either stands
/// in.
pub const SORT_LABEL_W: Unit = 36.0;

/// The drop list's width until its items land: the English remainder of
/// the form's 217 (217 − 36 − 6). Its native size then replaces it
/// (`drop_list::drop_list_native`: the widest item plus the bar's client
/// border).
pub const SORT_LIST_W: Unit = 175.0;

/// The frames of the screen, by role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharSelectIds {
    /// The select frame.
    pub frame: FrameId,
    /// The full-screen backdrop viewport, the frame's first child.
    pub backdrop: FrameId,
    /// The bottom nav bar (second child).
    pub nav_bar: FrameId,
    /// `CHILDREN[i]`'s frame.
    pub children: [FrameId; CHILDREN.len()],
    /// The `Sort:` label, left of the `Sort` droplist.
    pub sort_label: FrameId,
}

impl CharSelectIds {
    /// The child named `name` (a [`CHILDREN`] name).
    pub fn child(&self, name: &str) -> Option<FrameId> {
        CHILDREN
            .iter()
            .zip(self.children)
            .find(|(c, _)| c.name.eq_ignore_ascii_case(name))
            .map(|(_, id)| id)
    }
}

/// The character-select screen on the tree.
#[derive(Debug)]
pub struct CharSelectScreen {
    /// The select frame.
    pub frame: FrameId,
    /// The `Selector` ring.
    pub ring: FrameId,
    /// `Play`.
    pub play: FrameId,
    ids: CharSelectIds,
    roster: Arc<PregameCharacters>,
    capacity: Option<u32>,
    restrictions: Restrictions,
    /// GWToolbox's `hide_store_page_on_char_select` hides
    /// `Purchase` ([`Self::set_store_hidden`]).
    store_hidden: bool,
    selected: Option<usize>,
    /// The server's current character, the one the card update re-selects when
    /// nothing is selected: the login's first character, since Eden logs in with
    /// no name (slot 0). `None` once it is deleted.
    current: Option<usize>,
    delete: Option<DeleteIds>,
    guard: NameGuard,
    /// The `Sort` choice the cards are ordered by.
    sort: SortOrder,
    /// [`PregameModel::slot_order`], for "None".
    slot_order: Vec<u8>,
    /// The borderless window's caption buttons show
    /// ([`Self::set_caption_buttons`]).
    caption_buttons: bool,
}

/// The select frame itself: a full-screen frame that draws nothing.
#[derive(Debug)]
struct SelectFrame {
    /// Sounds queued by [`CharSelectScreen::event`], drained each frame.
    sounds: Vec<UiSound>,
}

/// The click every button and list on the screen plays.
pub const CLICK_SOUND: UiSound = UiSound { file_id: 175_328 };

impl Control for SelectFrame {
    fn kind(&self) -> &'static str {
        "char_select"
    }
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// The bottom bar. Eden draws it from this full-screen child right after the
/// backdrop, because the frame's own draws come before its first child, so the
/// backdrop scene would cover them.
#[derive(Debug)]
struct NavBar;

impl Control for NavBar {
    fn kind(&self) -> &'static str {
        "nav_bar"
    }
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nav_bar(out, res, view.rect, view.scale);
    }
}

impl CharSelectScreen {
    /// The screen at rest: the create fade-in
    /// ([`SCREEN_FADE`]) finished at once (a still; a test that clicks before
    /// any frame time has passed).
    pub fn finish_fade(&self, tree: &mut Tree) {
        for child in tree.children(self.frame).to_vec() {
            tree.set_opacity(child, 1.0);
        }
    }

    /// The ring takes the keyboard focus, so the arrow keys reach it (Eden's
    /// divergence: the client registers the keys without focus, `card_ring.rs`).
    fn focus_ring(&self, tree: &mut Tree) {
        tree.set_key_focus(Some(self.ring));
    }

    /// The frames.
    pub fn ids(&self) -> &CharSelectIds {
        &self.ids
    }

    /// The selected roster slot.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// GWToolbox's "Hide in-game store message on character select
    /// screen" (`GameSettings.cpp` 1181: `SetFrameVisible("Purchase",
    /// false)`, default off). Without it `Purchase` shows as the account's
    /// rights say ([`Restrictions::store_promotion`]).
    pub fn set_store_hidden(&mut self, tree: &mut Tree, hidden: bool) {
        if self.store_hidden != hidden {
            self.store_hidden = hidden;
            self.update_states(tree);
        }
    }

    /// The account's shop promotion arrived with the screen up: only
    /// `Purchase` changes.
    pub fn set_store_promotion(&mut self, tree: &mut Tree, on: bool) {
        self.restrictions.store_promotion = on;
        self.update_states(tree);
    }

    /// The account's `SlotOrder` arrived with the screen up: the cards take
    /// their places, the intro going on.
    pub fn set_slot_order(&mut self, tree: &mut Tree, slot_order: &[u8]) {
        if self.slot_order == slot_order {
            return;
        }
        self.slot_order = slot_order.to_vec();
        let order = self.card_order();
        if let Some(ring) = self.ring_mut(tree) {
            ring.reorder(order);
        }
    }

    /// The cards stay edge-on while `held` ([`CardRing::hold_intro`]).
    pub fn hold_intro(&self, tree: &mut Tree, held: bool) {
        if let Some(ring) = self.ring_mut(tree) {
            ring.hold_intro(held);
        }
    }

    /// GWToolbox's Obfuscator on the character select
    /// (`Obfuscator.cpp` the character summary handler 425–445: the highlighted
    /// character's name at the top of the screen, the Info block's first
    /// line). `hide`: the Obfuscator while on (`None`: real names). Every
    /// card's name gets its swap in roster order (`GetObfuscatedName` in the
    /// character select with no map loaded swaps every name,
    /// `eden_client::qol::hide_names`); the names stay inside this crate.
    /// The Info block's name is the only surface swapped. The ring cards draw
    /// no name; the delete dialog keeps the real one.
    pub fn set_hidden_names(
        &mut self,
        tree: &mut Tree,
        hide: Option<&mut eden_client::qol::hide_names::HideNames>,
    ) {
        let aliases = hide.map_or_else(Vec::new, |h| {
            let seen = eden_client::qol::hide_names::Seen {
                in_char_select: true,
                map_loaded: false,
                own: &[],
                // No friend alias before a map loads.
                friends: &[],
            };
            self.roster
                .characters()
                .iter()
                .map(|card| {
                    let units: Vec<u16> = card.name.as_str_for_glyph().encode_utf16().collect();
                    h.name(&units, seen)
                        .map(|swap| String::from_utf16_lossy(&swap))
                })
                .collect()
        });
        if let Some(info) = self.named::<InfoBlock>(tree, "Info") {
            info.set_aliases(aliases);
        }
    }

    /// The control of the child `name`.
    fn named<'t, T: Control + 'static>(&self, tree: &'t mut Tree, name: &str) -> Option<&'t mut T> {
        tree.control_mut::<T>(self.ids.child(name)?)
    }

    fn ring_mut<'t>(&self, tree: &'t mut Tree) -> Option<&'t mut CardRing> {
        tree.control_mut::<CardRing>(self.ring)
    }

    /// Whether the cards show their rendered faces (each slot's
    /// `viewport::card_scene(i)` target) or the ring's silhouette
    /// placeholder. The shell turns it on once its card render side runs.
    pub fn set_faces_live(&self, tree: &mut Tree, live: bool) {
        if let Some(ring) = self.ring_mut(tree) {
            ring.set_faces_live(live);
        }
    }

    /// The roster changed: the ring, the info block, `SlotCount` and
    /// the button states follow. The selection keeps its index, clamped
    /// (the design's recorded deviation: the client re-selects by name).
    pub fn set_model(&mut self, tree: &mut Tree, model: &PregameModel) {
        self.adopt(tree, model);
        self.current = first_slot(&self.roster);
        let n = self.roster.characters().len();
        let keep = self
            .selected
            .or(Some(0))
            .map(|s| s.min(n.saturating_sub(1)))
            .filter(|_| n > 0);
        self.select(tree, keep);
    }

    /// The delete of roster slot `deleted` succeeded (net message `0x21`) and
    /// `model` is the roster without it:
    /// - the selection is cleared and `Info` fades out (with
    ///   `TxtCharRestrict`, which Eden does not draw), 1 → 0 over 0.25 s;
    /// - the cards are rebuilt from the new list, whose `SlotOrder` the
    ///   caller rewrote with [`slot_order_after_delete`], so the rest keep
    ///   their places and the freed one is an empty card;
    /// - the card update re-selects the server's current character, or nothing
    ///   when that was the one deleted.
    pub fn character_deleted(&mut self, tree: &mut Tree, model: &PregameModel, deleted: usize) {
        self.adopt(tree, model);
        self.current = match self.current {
            Some(c) if c == deleted => None,
            Some(c) if c > deleted => c.checked_sub(1),
            keep => keep,
        };
        if let Some(info) = self.named::<InfoBlock>(tree, "Info") {
            info.fade_out();
        }
        self.select(tree, self.current);
    }

    /// The roster, capacity, restrictions and `SlotOrder` of `model`: the
    /// ring, the info block and `SlotCount` follow, and an open delete
    /// dialog closes. The selection is the caller's.
    fn adopt(&mut self, tree: &mut Tree, model: &PregameModel) {
        self.roster = Arc::clone(&model.roster);
        self.capacity = model.capacity;
        self.restrictions = model.restrictions;
        self.slot_order.clone_from(&model.slot_order);
        if let Some(ring) = self.ring_mut(tree) {
            ring.set_roster(Arc::clone(&model.roster));
        }
        self.order_cards(tree);
        if let Some(info) = self.named::<InfoBlock>(tree, "Info") {
            info.set_model(Arc::clone(&model.roster), model.missions.clone());
        }
        if let Some(count) = self.named::<SlotCount>(tree, "SlotCount") {
            count.set(&model.roster, model.capacity);
        }
        // The dialog's slot may no longer be the character it named.
        self.close_delete(tree);
    }

    /// The `Sort` choice the cards are ordered by.
    pub fn sort(&self) -> SortOrder {
        self.sort
    }

    /// The `Sort` droplist picked `order`: the cards are re-ordered at once and
    /// the selected character stays selected. The client re-selects by name;
    /// Eden's selection is a roster slot, and a re-sort moves no card to
    /// another slot, so the slot names the same character. With no character
    /// selected (an empty slot was picked), the card update re-selects the
    /// server's current character: slot 0 on a build, none once it was deleted
    /// ([`Self::character_deleted`]). The droplist shows `order`. Not persisted
    /// ([`SortOrder`]).
    pub fn set_sort(&mut self, tree: &mut Tree, order: SortOrder) {
        self.sort = order;
        if let Some(list) = self.named::<DropList>(tree, "Sort") {
            list.set_selected(order.index());
        }
        self.order_cards(tree);
        if self.selected.is_none() {
            self.select(tree, self.current);
        }
    }

    /// The ring holds a card per list entry, the characters and the empty slots
    /// up to [`slot_total`], in [`Self::sort`]'s order. The slot total is the
    /// capacity, or the roster when none is known. The capacity goes first: a
    /// changed card count rebuilds the ring in identity order.
    fn order_cards(&self, tree: &mut Tree) {
        let (named, slots) = self.card_slots();
        let order = self.card_order();
        if let Some(ring) = self.ring_mut(tree) {
            ring.set_capacity(slot_total(named, slots));
            ring.set_order(order);
        }
    }

    /// The characters, and the slots with the empty ones.
    fn card_slots(&self) -> (usize, usize) {
        let named = self.roster.characters().len();
        let slots = self.capacity.and_then(|c| usize::try_from(c).ok());
        (named, slots.unwrap_or(named))
    }

    /// The cards in [`Self::sort`]'s order.
    fn card_order(&self) -> Vec<usize> {
        let (_, slots) = self.card_slots();
        self.sort.order(&self.roster, &self.slot_order, slots)
    }

    /// Selects `slot` (`None`, or past the roster: no character): the ring,
    /// the info block fades in for a character, or out, and the buttons
    /// follow ([`Self::update_states`]).
    pub fn select(&mut self, tree: &mut Tree, slot: Option<usize>) {
        self.selected = slot.filter(|&s| s < self.roster.characters().len());
        if let Some(ring) = self.ring_mut(tree) {
            match self.selected {
                Some(s) if ring.selected() != Some(s) => ring.select(s, true),
                Some(_) => {}
                None => ring.clear_selection(),
            }
        }
        self.show_selection(tree);
    }

    /// The player picked an empty slot: no
    /// character. The ring already shows the pick (grown, no band).
    fn select_empty(&mut self, tree: &mut Tree) {
        self.selected = None;
        self.show_selection(tree);
    }

    /// The info and buttons for the selection: a character fades the info
    /// block in for it; none fades it out, and the buttons take the `NoChar`
    /// pair ([`Self::update_states`]).
    fn show_selection(&self, tree: &mut Tree) {
        if let Some(info) = self.named::<InfoBlock>(tree, "Info") {
            match self.selected {
                Some(_) => info.set_slot(self.selected),
                None => info.fade_out(),
            }
        }
        self.update_char_restrict(tree);
        self.update_states(tree);
    }

    /// The selected character's chapter not owned shows `TxtCharRestrict`
    /// ([`char_restriction`]) and fades it in over 0.25 s (from 0 when new);
    /// otherwise it fades out. An account restriction shows no line.
    fn update_char_restrict(&self, tree: &mut Tree) {
        let Some(id) = self.ids.child("TxtCharRestrict") else {
            return;
        };
        if self.restrictions.account_restricted {
            return;
        }
        let card = self.selected.and_then(|i| self.roster.characters().get(i));
        match card.and_then(|c| char_restriction(c, self.roster.chapter_masks())) {
            Some(key) => {
                let new = !tree.visible(id);
                if let Some(label) = tree.control_mut::<Label>(id) {
                    label.set_key(key);
                }
                tree.set_visible(id, true);
                let flags = if new {
                    crate::game::tree::FADE_FROM_SOURCE
                } else {
                    0
                };
                tree.fade(id, 0.0, 1.0, INFO_FADE, flags);
            }
            None if tree.visible(id) => tree.fade(id, 1.0, 0.0, INFO_FADE, 0),
            None => {}
        }
    }

    /// The button states (`E` = the frame is enabled, `F` = no account
    /// restriction, `sel` = a selected name, `n` = the character count, `cap` =
    /// the slot capacity):
    ///
    /// | Child | Shown | Enabled |
    /// |---|---|---|
    /// | `CharCreate`, `Play` | `sel` | `E && F && n < cap`; `E && F && sel` |
    /// | `CharCreateNoChar`, `PlayNoChar` | `!sel` | `E && F && n < cap`; `E && F && sel` (so never) |
    /// | `CharDelete`, `CharRename` | — | `E && n != 0 && sel` |
    /// | `EditAcct`, `Logout` | — | `E` |
    /// | `StatusOverride` | — | `E && F && sel` |
    ///
    /// Assumed: `cap` is the slot capacity; a `None` capacity is unlimited. `F` is
    /// [`Restrictions::account_restricted`] clear: the client restricts an account exactly when
    /// the `PvE` and `PvP` chapter masks are both 0, and then shows `TxtAcctRestrict`.
    /// `CharRename` is also zero-sized and disabled without the rename entitlement: Eden HIDES
    /// it instead; a zero-size frame draws and hits nothing, as a hidden one. `TxtAcctRestrict`
    /// and `Purchase` show by [`Restrictions`].
    pub fn update_states(&self, tree: &mut Tree) {
        let sel = self.selected.is_some();
        let n = self.roster.characters().len();
        // `F`: no account restriction.
        let open = !self.restrictions.account_restricted;
        let room = open
            && self
                .capacity
                .is_none_or(|cap| u32::try_from(n).is_ok_and(|n| n < cap));
        let sel_open = sel && open;
        let set = |tree: &mut Tree, name: &str, visible: bool, enabled: bool| {
            if let Some(id) = self.ids.child(name) {
                tree.set_visible(id, visible);
                tree.set_enabled(id, enabled);
            }
        };
        set(tree, "CharCreate", sel, room);
        set(tree, "Play", sel, sel_open);
        set(tree, "CharCreateNoChar", !sel, room);
        set(tree, "PlayNoChar", !sel, sel_open);
        set(tree, "CharDelete", true, n != 0 && sel);
        let rename = self.restrictions.rename_available;
        set(tree, "CharRename", rename, rename && n != 0 && sel);
        set(tree, "EditAcct", true, true);
        set(tree, "Logout", true, true);
        set(tree, "StatusOverride", true, sel_open);
        let r = self.restrictions;
        set(tree, "TxtAcctRestrict", r.account_restricted, true);
        // GWToolbox's store-message switch hides it.
        let store = r.store_promotion && !self.store_hidden;
        set(tree, "Purchase", store, store);
    }
}
