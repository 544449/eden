//! The mercenary roster's host (`eden_ui::game::mercenary_roster`): `StoC
//! InteractUi` kind 4 opens it; it keeps the slots (`StoC 15`, features 119,
//! 120 and 121), the mercenary hero rows (`116`) and the picks, and sends
//! `SetMercenaryHero` only from Register's press, or from the delete box's
//! Delete after the typed name matched.
//!
//! The client's register sends `(28 + slot, personality + 1)` with no
//! confirm, then updates the slot's hero row itself: the player's appearance
//! word, armour and name. The remove sends `(hero, 0)` and clears the row.
//!
//! While [`MERCENARY_LIVE`] is off and the session is not the mock, Register
//! and Remove show a plain message and send nothing.

use std::collections::BTreeMap;

use eden_client::game_order::GameOrder;
use eden_client::session::flow::MERCENARY_LIVE;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::unlock_skill::FeatureTable;
use eden_client::{CharacterName, PieceDye, WornPiece};
use eden_link::game::{ItemMessage, MiscMessage};
use eden_ui::game::dlg_msg::{ERROR_BUTTON, MsgBox};
use eden_ui::game::mercenary_roster::{
    MAX_SLOTS, MercNotify, MercView, MercenaryRosterWindow, SlotState, next_personality,
};
use eden_ui::game::screens::char_create::DollWorn;
use eden_ui::game::{Notify, Tree};

/// `StoC InteractUi`'s kind that opens the mercenary roster.
pub(crate) const INTERACT_MERC: u8 = 4;
/// The account features whose totals add up to the slot count.
const SLOT_FEATURES: [u32; 3] = [119, 120, 121];
/// Slot 0's hero (`EHero` 28..35 are the mercenaries).
const FIRST_MERC_HERO: u16 = 28;
/// The remove's value.
const REMOVE_VALUE: u32 = 0;

/// One registered mercenary: its appearance word, its armour pieces and its
/// name (a player's character name: personal data, redacted in `Debug`).
#[derive(Clone, PartialEq, Eq)]
struct Merc {
    appearance: u32,
    pieces: Vec<WornPiece>,
    name: Vec<u16>,
}

/// A piece word's material when its high half is 0.
const DEFAULT_PIECE_MATERIAL: u8 = 0x2b;

/// The hero row's five armour pieces as the roster's doll dresses them:
/// piece `i` is `ids[i]`'s low half (none when 0), in material `ids[i]`'s
/// high half (0: [`DEFAULT_PIECE_MATERIAL`]), dyed `colors[i]`.
fn merc_pieces(ids: &[u32], colors: &[u32]) -> Vec<WornPiece> {
    ids.iter()
        .zip(colors)
        .filter_map(|(&word, &color)| {
            let item_id = u16::try_from(word & 0xffff).ok().filter(|&id| id != 0)?;
            let material = match word >> 16 {
                0 => Some(DEFAULT_PIECE_MATERIAL),
                m => u8::try_from(m).ok(),
            };
            let dye = material
                .zip(u16::try_from(color).ok())
                .map(|(material, color)| PieceDye { color, material });
            Some(WornPiece { item_id, dye })
        })
        .collect()
}

/// `pieces` as a face doll wears them: the first five with a dye, in order.
fn doll_worn(pieces: &[WornPiece]) -> DollWorn {
    let mut worn: DollWorn = [(0, 0, 0); 5];
    let dyed = pieces
        .iter()
        .filter_map(|p| p.dye.map(|d| (p.item_id, d.color, d.material)));
    for (slot, piece) in worn.iter_mut().zip(dyed) {
        *slot = piece;
    }
    worn
}

impl std::fmt::Debug for Merc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Merc")
            .field("appearance", &self.appearance)
            .finish_non_exhaustive()
    }
}

impl Merc {
    fn name(&self) -> CharacterName {
        CharacterName::new(String::from_utf16_lossy(&self.name))
    }
}

/// The hero of slot `slot`.
fn hero_of(slot: usize) -> Option<u16> {
    u16::try_from(slot)
        .ok()
        .filter(|&s| usize::from(s) < MAX_SLOTS)?
        .checked_add(FIRST_MERC_HERO)
}

/// The host between frames.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the window"
)]
pub(crate) struct MercHost {
    /// Kind 4 came: open on the next frame.
    open: bool,
    window: Option<MercenaryRosterWindow>,
    features: FeatureTable,
    /// The registered mercenaries by hero.
    mercs: BTreeMap<u16, Merc>,
    /// The controlled player as it would register.
    own: Option<Merc>,
    selected: usize,
    personality: usize,
    /// A one-button box (the switched-off message).
    note: Option<MsgBox>,
    /// Sends are allowed (the switch on, or the mock session).
    live: bool,
    orders: Vec<GameOrder>,
    dirty: bool,
    /// A map load came: the window goes at the next frame (the game view's
    /// children are destroyed).
    map_closed: bool,
}

impl MercHost {
    /// A host whose Register and Remove send only when `live` (the switch,
    /// or the mock).
    pub(crate) fn new(live: bool) -> Self {
        Self {
            live: live || MERCENARY_LIVE,
            ..Self::default()
        }
    }

    /// A map load.
    pub(crate) fn map_loaded(&mut self) {
        self.open = false;
        self.map_closed = true;
    }

    /// One item-feed message.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        match m {
            ItemMessage::InteractUi { kind, .. } if *kind == INTERACT_MERC => {
                self.open = true;
                self.dirty = true;
            }
            ItemMessage::Account(MiscMessage::AccountFeature {
                feature,
                values: [a, b],
            }) => {
                self.features
                    .set(u32::from(*feature), u32::from(*a), u32::from(*b));
                self.dirty = true;
            }
            ItemMessage::HeroData(d) => {
                if let Some(m) = &d.mercenary {
                    // A zero appearance word is an empty slot.
                    if m.id == 0 {
                        self.mercs.remove(&d.hero);
                    } else {
                        let name = m.name.0.split(|&u| u == 0).next().unwrap_or_default();
                        let merc = Merc {
                            appearance: m.id,
                            pieces: merc_pieces(&m.a, &m.b),
                            name: name.to_vec(),
                        };
                        self.mercs.insert(d.hero, merc);
                    }
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    /// The controlled player's appearance word and name, each frame.
    pub(crate) fn set_own(&mut self, own: Option<(u32, &[u16])>) {
        let own = own.map(|(appearance, name)| Merc {
            appearance,
            pieces: Vec::new(),
            name: name.to_vec(),
        });
        if self.own != own {
            self.own = own;
            self.dirty = true;
        }
    }

    /// The slot count: the three features' totals, at most [`MAX_SLOTS`].
    fn slots(&self) -> usize {
        let total = SLOT_FEATURES
            .iter()
            .fold(0_u32, |n, &f| n.saturating_add(self.features.total(f)));
        usize::try_from(total).unwrap_or(MAX_SLOTS).min(MAX_SLOTS)
    }

    fn merc(&self, slot: usize) -> Option<&Merc> {
        self.mercs.get(&hero_of(slot)?)
    }

    fn view(&self) -> MercView {
        let count = self.slots();
        let state =
            if self.merc(self.selected).is_some() {
                SlotState::Registered
            } else if self.own.as_ref().is_some_and(|own| {
                (0..count).any(|s| self.merc(s).is_some_and(|m| m.name == own.name))
            }) {
                SlotState::Taken
            } else {
                SlotState::Open
            };
        MercView {
            slots: (0..count).map(|s| self.merc(s).is_some()).collect(),
            selected: self.selected,
            state,
            personality: self.personality,
        }
    }

    /// The `Preview` doll while open: `Some(Some((word, pieces)))` a
    /// registered slot's appearance in its hero row's armour, `Some(None)`
    /// the controlled player.
    #[allow(
        clippy::option_option,
        reason = "outer: the window is open; inner: a registered slot's appearance"
    )]
    pub(crate) fn preview(&self) -> Option<Option<(u32, &[WornPiece])>> {
        self.window.as_ref()?;
        Some(
            self.merc(self.selected)
                .map(|m| (m.appearance, m.pieces.as_slice())),
        )
    }

    /// Each slot's appearance word and armour while open (the slots' face
    /// dolls, dressed as the `Preview` doll).
    pub(crate) fn face_request(&self) -> Vec<Option<(u32, DollWorn)>> {
        if self.window.is_none() {
            return Vec::new();
        }
        (0..self.slots())
            .map(|s| self.merc(s).map(|m| (m.appearance, doll_worn(&m.pieces))))
            .collect()
    }

    /// Whether the window is open.
    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    fn refresh(&mut self, tree: &mut Tree) {
        let view = self.view();
        let name = self.merc(self.selected).map(Merc::name);
        if let Some(w) = self.window.as_mut() {
            w.update(tree, &view, name.as_ref());
        }
    }

    /// Opens or updates the window.
    pub(crate) fn frame(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if std::mem::take(&mut self.map_closed) {
            self.close(tree);
        }
        if std::mem::take(&mut self.open) && self.window.is_none() {
            // A new window: slot 0, personality 0.
            self.selected = 0;
            self.personality = 0;
            let view = self.view();
            let name = self.merc(0).map(Merc::name);
            self.window = Some(MercenaryRosterWindow::open(
                tree,
                forms,
                &view,
                name.as_ref(),
            ));
            self.dirty = false;
        }
        if std::mem::take(&mut self.dirty) {
            self.refresh(tree);
        }
    }

    /// The window's notify; `true` when it was the window's or a box's.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        if let Some(b) = self.note.as_ref()
            && b.owns(n)
        {
            if b.pressed(n).is_some()
                && let Some(b) = self.note.take()
            {
                b.close(tree);
            }
            return true;
        }
        let Some(mn) = self.window.as_ref().and_then(|w| w.notify(n)) else {
            return false;
        };
        self.apply(tree, mn);
        true
    }

    /// A window notify, applied. Only [`MercNotify::Register`] and a passing
    /// [`MercNotify::DeleteConfirm`] send.
    pub(crate) fn apply(&mut self, tree: &mut Tree, mn: MercNotify) {
        match mn {
            MercNotify::Pick(slot) if slot < self.slots() => self.selected = slot,
            MercNotify::Pick(_) => {}
            MercNotify::Personality(up) => {
                self.personality = next_personality(self.personality, up);
            }
            MercNotify::Register => self.register(tree),
            MercNotify::Remove => self.ask_remove(tree),
            MercNotify::DeleteTyped => {
                let _ = self.delete_passes(tree);
            }
            MercNotify::DeleteConfirm => {
                // Re-checked at the press: the enable state is not the guard.
                let pass = self.delete_passes(tree);
                if let Some(w) = self.window.as_mut() {
                    w.close_delete(tree);
                }
                if pass {
                    self.remove();
                }
            }
            MercNotify::DeleteCancel => {
                if let Some(w) = self.window.as_mut() {
                    w.close_delete(tree);
                }
            }
            MercNotify::Close => self.close(tree),
        }
        self.dirty = true;
    }

    fn delete_passes(&self, tree: &mut Tree) -> bool {
        let (Some(w), Some(m)) = (self.window.as_ref(), self.merc(self.selected)) else {
            return false;
        };
        w.delete_passes(tree, &m.name(), CharacterName::matches_typed)
    }

    /// The switched-off message; `true` when shown (nothing may be sent).
    fn switched_off(&mut self, tree: &mut Tree) -> bool {
        if self.live {
            return false;
        }
        if self.note.is_none() {
            let text = StringKey::Eden {
                text: eden_client::eden_text::EdenText::MercenaryNotSent,
                num: None,
            };
            self.note = Some(MsgBox::open(tree, "MercNotSent", text, &[ERROR_BUTTON]));
        }
        true
    }

    /// Register's press: the one send, then the slot shows the player.
    fn register(&mut self, tree: &mut Tree) {
        if self.view().state != SlotState::Open || self.switched_off(tree) {
            return;
        }
        let (Some(hero), Some(own)) = (hero_of(self.selected), self.own.clone()) else {
            return;
        };
        let value = u32::try_from(self.personality)
            .unwrap_or(0)
            .saturating_add(1);
        self.orders
            .push(GameOrder::SetMercenaryHero { hero, value });
        self.mercs.insert(hero, own);
    }

    /// Remove's press: the delete box over the slot's name.
    fn ask_remove(&mut self, tree: &mut Tree) {
        if self.switched_off(tree) {
            return;
        }
        let Some(name) = self.merc(self.selected).map(Merc::name) else {
            return;
        };
        if let Some(w) = self.window.as_mut() {
            w.open_delete(tree, name);
        }
    }

    /// The delete box's passing Delete: the one send, the slot cleared.
    fn remove(&mut self) {
        if !self.live {
            return;
        }
        let Some(hero) = hero_of(self.selected).filter(|h| self.mercs.contains_key(h)) else {
            return;
        };
        self.orders.push(GameOrder::SetMercenaryHero {
            hero,
            value: REMOVE_VALUE,
        });
        self.mercs.remove(&hero);
    }

    fn close(&mut self, tree: &mut Tree) {
        if let Some(b) = self.note.take() {
            b.close(tree);
        }
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// A shot page's end: the window and its boxes closed.
    pub(crate) fn close_shot(&mut self, tree: &mut Tree) {
        self.close(tree);
    }

    /// The shot page: open with invented slots and mercenaries; `own` is the
    /// developer character's appearance word. The mercenaries wear their
    /// profession's starter clothing as hero row words, dyed blue.
    /// `registered`: the first mercenary picked, else the free slot.
    pub(crate) fn open_shot(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        own: u32,
        registered: bool,
    ) {
        const INVENTED: [&str; 2] = ["Invented Merc", "Second Merc"];
        const BLUE: u32 = 2;
        let profession = eden_client::armory::appearance_profession(own);
        let chapter = eden_client::ui_creation::creation_chapter(profession).max(1);
        let (ids, _) = eden_client::ui_creation::starter_clothing(chapter, profession, 0);
        let material = u32::from(eden_client::ui_creation::starter_material(
            chapter, profession,
        ));
        let words: Vec<u32> = ids
            .iter()
            .map(|&id| material << 16 | u32::from(id))
            .collect();
        let pieces = merc_pieces(&words, &[BLUE; 5]);
        self.features.set(SLOT_FEATURES[0], 3, 0);
        for (i, name) in (0_u16..).zip(INVENTED) {
            self.mercs.insert(
                FIRST_MERC_HERO.saturating_add(i),
                Merc {
                    appearance: own,
                    pieces: pieces.clone(),
                    name: name.encode_utf16().collect(),
                },
            );
        }
        self.own = Some(Merc {
            appearance: own,
            pieces: Vec::new(),
            name: "Developer".encode_utf16().collect(),
        });
        self.open = true;
        self.frame(tree, forms);
        // The free slot picked, or the first mercenary.
        let pick = if registered { 0 } else { INVENTED.len() };
        self.apply(tree, MercNotify::Pick(pick));
        self.frame(tree, forms);
    }
}

#[cfg(test)]
mod tests;
