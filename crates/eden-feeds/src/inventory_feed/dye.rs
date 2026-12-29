//! The Dye dialog's host: a dye dropped on an item in the bags opens it
//! (`eden_ui::game::dye`); dyes dropped on its slots fill them, an item
//! dropped on its doll becomes the item to dye; Apply sends the dye order
//! (`CtoS 106`) with the client's apply sound.
//!
//! The drop's test: the target holds an item that is not a dye, not
//! flagged `0x200`, in the controlled agent's inventory. An item whose type has
//! no equip slot ([`equip_slot`] 9) is dyed at once with the one dye; any other
//! opens the dialog. The Inventory dialog's equip slots are the same slots: a
//! dye on a worn piece opens it too (a hero's is refused by the inventory
//! test). A slot's press drags its dye out (the drag image) and empties it; a
//! slot's tip names its dye's colours.

use eden_client::dye_dialog::{DYE_TYPE, DyeDialog, DyeItems, ITEM_DYED, colour_tip, dye_colour};
use eden_client::game_order::GameOrder;
use eden_client::inventory::{InventoryStore, ItemData, ItemOrder};
use eden_client::pvp_catalogue::{NO_SLOT, equip_slot};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::dye::{DyeNotify, DyeView, DyeWindow, SLOTS};
use eden_ui::game::inventory::{DragImage, SlotItem, play_on_page};
use eden_ui::game::{Tree, UiSound};

use super::InventoryHost;

/// The item data flag that refuses a dye.
const NO_DYE: u32 = 0x200;
/// Apply's sound: the file named `{0x67ef, 0x0101}`.
const APPLY_SOUND: u32 = eden_client::eula::file_id_from_name(0x67ef, 0x0101);

/// The open dialog.
#[derive(Debug)]
pub(super) struct DyeHost {
    window: DyeWindow,
    state: DyeDialog,
}

/// The slots' tips: each filled slot's dye colour and its text.
#[derive(Debug, Default)]
pub(super) struct DyeTips([Option<(u32, Option<WireHandle>)>; SLOTS]);

/// The store as the dialog reads it.
struct Items<'a>(&'a InventoryStore);

impl DyeItems for Items<'_> {
    fn colour(&self, dye: u32) -> u32 {
        self.0
            .item(dye)
            .and_then(|i| i.high.as_ref())
            .map_or(0, |h| dye_colour(&h.codes))
    }

    fn count(&self, dye: u32) -> u32 {
        self.0.item(dye).map_or(0, |i| u32::from(i.quantity))
    }

    fn item(&self, item: u32) -> Option<(u32, u16)> {
        self.0.item(item).map(|i| (i.data.flags, i.data.color))
    }
}

impl InventoryHost {
    /// Whether `item` is a dye.
    fn is_dye(&self, item: u32) -> bool {
        self.store
            .item(item)
            .is_some_and(|i| i.data.item_type == DYE_TYPE)
    }

    /// A drag of `dye` onto `target`'s slot: `true` when it dyed the item
    /// or opened the dialog (the move is not sent). The target must be in
    /// the player's own inventory (its bags or what it wears, not a
    /// hero's); an item with no equip slot is dyed at once with the one dye.
    pub(super) fn dye_drop(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        dye: u32,
        target: Option<u32>,
    ) -> bool {
        let Some(target) = target.filter(|&t| t != dye) else {
            return false;
        };
        // The controlled agent's inventory is the player's.
        let player = self.store.player_inventory();
        let Some(item) = self
            .store
            .item(target)
            .filter(|i| i.data.item_type != DYE_TYPE && i.data.flags & NO_DYE == 0)
            .filter(|_| player.is_some() && self.store.inventory_of(target) == player)
        else {
            return false;
        };
        if !self.is_dye(dye) {
            return false;
        }
        if equip_slot(u32::from(item.data.item_type)) == NO_SLOT {
            self.commands.push(ItemOrder::Game(GameOrder::Dye {
                item: target,
                count: 1,
                dyes: [dye, 0, 0, 0],
            }));
            self.play_apply_sound(tree);
            return true;
        }
        self.close_dye(tree);
        let state = DyeDialog::new(dye, target);
        let window = DyeWindow::open(tree, forms, &self.dye_view(&state));
        self.dye = Some(DyeHost { window, state });
        true
    }

    /// An item dropped at `point`: a dye on a slot fills it, another item on
    /// the doll is the one to dye. `true` when the dialog took it.
    pub(super) fn dye_window_drop(&mut self, tree: &mut Tree, item: u32, point: [f32; 2]) -> bool {
        let Some(host) = self.dye.as_ref() else {
            return false;
        };
        let slot = host.window.slot_under(tree, point);
        let on_doll = host.window.preview_under(tree, point);
        let mut state = host.state;
        match slot {
            Some(slot) if self.is_dye(item) => state.set_dye(slot, item, &Items(&self.store)),
            None if on_doll && !self.is_dye(item) => state.item = item,
            _ => return slot.is_some() || on_doll,
        }
        self.set_dye_state(tree, state);
        true
    }

    /// The dialog's notify; `None` when not its.
    pub(super) fn dye_notify(&mut self, tree: &mut Tree, n: eden_ui::game::Notify) -> Option<()> {
        let host = self.dye.as_ref()?;
        let mut state = host.state;
        match host.window.notify(tree, n)? {
            DyeNotify::Empty(slot) => {
                state.set_dye(slot, 0, &Items(&self.store));
                self.set_dye_state(tree, state);
            }
            DyeNotify::Apply => {
                if state.warning(&Items(&self.store)).is_none()
                    && let Some(order) = state.order()
                {
                    self.commands.push(order);
                    self.play_apply_sound(tree);
                    self.close_dye(tree);
                }
            }
            DyeNotify::Close => self.close_dye(tree),
        }
        Some(())
    }

    /// The dye sound (the dialog may be closing): a bag page plays it.
    fn play_apply_sound(&self, tree: &mut Tree) {
        if let Some(&page) = self.bag_pages(tree).first() {
            play_on_page(
                tree,
                page,
                UiSound {
                    file_id: APPLY_SOUND,
                },
            );
        }
    }

    /// The dialog re-projected (an item changed); not the shot's (no item).
    pub(super) fn refresh_dye(&mut self, tree: &mut Tree) {
        if let Some(state) = self.dye.as_ref().map(|h| h.state).filter(|s| s.item != 0) {
            self.set_dye_state(tree, state);
        }
    }

    fn set_dye_state(&mut self, tree: &mut Tree, state: DyeDialog) {
        let view = self.dye_view(&state);
        if let Some(host) = self.dye.as_mut() {
            host.state = state;
            host.window.update(tree, &view);
        }
    }

    fn dye_view(&self, state: &DyeDialog) -> DyeView {
        DyeView {
            slots: state.dyes.map(|d| self.slot_item(d)),
            warning: state.warning(&Items(&self.store)),
        }
    }

    /// The close box of `frame`: `true` when it is the dialog's (closed).
    pub(super) fn dye_close_clicked(
        &mut self,
        tree: &mut Tree,
        frame: eden_ui::game::FrameId,
    ) -> bool {
        let ours = self.dye.as_ref().is_some_and(|h| h.window.window == frame);
        if ours {
            self.close_dye(tree);
        }
        ours
    }

    /// Closes the dialog.
    pub fn close_dye(&mut self, tree: &mut Tree) {
        if let Some(host) = self.dye.take() {
            host.window.close(tree);
        }
    }

    /// The doll's piece while the dialog is open: the item to dye as it
    /// would look (its colour word the mix, flagged dyed; as it is without
    /// a colour); `None` closed or without an item.
    pub fn dye_preview(&self) -> Option<ItemData> {
        let host = self.dye.as_ref()?;
        let item = self.store.item(host.state.item)?;
        let mix = host.state.mix(&Items(&self.store));
        Some(match u16::try_from(mix).ok().filter(|&c| c != 0) {
            Some(color) => ItemData {
                color,
                flags: item.data.flags | ITEM_DYED,
                ..item.data
            },
            None => item.data,
        })
    }

    /// The dye dragged out of a slot, as the drag image.
    pub(super) fn dye_carried(&self, tree: &mut Tree) -> Option<DragImage> {
        let item = self.dye.as_ref()?.window.carried(tree)?;
        Some(DragImage { item })
    }

    /// Each frame: the slots' colour-name tips. A slot whose dye colour
    /// changed has its text redone; the old, and a closed dialog's, go back
    /// to the service.
    pub(super) fn dye_tips(&mut self, tree: &mut Tree, service: &mut StringService) {
        let colours = match self.dye.as_ref() {
            Some(h) => h
                .state
                .dyes
                .map(|d| (d != 0).then(|| Items(&self.store).colour(d))),
            None => [None; SLOTS],
        };
        for (held, colour) in self.dye_tips.0.iter_mut().zip(colours) {
            if held.map(|(c, _)| c) == colour {
                continue;
            }
            if let Some(h) = held.take().and_then(|(_, h)| h) {
                service.release(h);
            }
            *held = colour.map(|c| (c, colour_tip(c).map(|t| service.submit_wire(t))));
        }
        if let Some(host) = self.dye.as_ref() {
            let tips = self
                .dye_tips
                .0
                .map(|t| t.and_then(|(_, h)| h).map(StringKey::Wire));
            host.window.set_tips(tree, tips);
        }
    }

    /// Whether the dialog is open (its doll is wanted).
    pub const fn dye_open(&self) -> bool {
        self.dye.is_some()
    }

    /// The shot page: the dialog over `dye` (a slot image) with no item
    /// state behind it.
    pub fn open_dye_shot(&mut self, tree: &mut Tree, forms: Option<&UiForms>, dye: SlotItem) {
        self.close_dye(tree);
        let view = DyeView {
            slots: [Some(dye), Some(dye), None, None],
            warning: Some(eden_client::dye_dialog::text::ONE_COLOUR),
        };
        let window = DyeWindow::open(tree, forms, &view);
        self.dye = Some(DyeHost {
            window,
            state: DyeDialog::default(),
        });
    }
}

#[cfg(test)]
mod tests;
