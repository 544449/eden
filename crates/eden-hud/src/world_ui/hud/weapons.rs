//! The weapon bar: `327` / `328` / `316` into
//! `eden_client::weapon_bar`, the F1–F4 actions (`0x81`–`0x84`), the cycle
//! (`0x86`) and a slot press out as `CtoS 50`; the server's refusal
//! (`316 {code 3}`) snaps the highlight back.
//!
//! Every `327`/`328` is taken as the player inventory's (assumed); a slot exists
//! with its pref flag `0xd + n` (`flag::WEAPON_SET_1`, on by default on a PC: the
//! character defaults), kept in the options prefs and written by the Weapon Sets
//! dialog (`eden_feeds::inventory_feed`); the bar opens with the first
//! `327`/`328`; the alert (`CtoS 37`, a key or a press with the alert held) is
//! sent; a drop's alert and the cinematic gate are not handled. A slot's hotkey
//! glyph is the lowest key code below `0x75` the binds give its
//! `ActivateWeaponSet` action. A weapon dragged from the bags onto a slot
//! activates it and equips; which items count as weapons is GWCA's item types.
//!
//! Eden-original glue; the rules are `eden_client::weapon_bar`'s.

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::weapon_bar::{ERROR_SET_REFUSED, EquipSets, SETS, SetPair, WeaponBar};
use eden_link::game::ItemMessage;
use eden_ui::game::weapon_bar::{SlotView, WeaponBarWindow};
use eden_ui::game::{Notify, Rect, Tree};

use eden_feeds::inventory_feed::TipItems;

/// `ActivateWeaponSet1` (F1); `..=0x84` for F4.
pub(super) const ACTIVATE_SET_FIRST: u16 = 0x81;
/// `CycleEquipment`.
pub(super) const CYCLE_EQUIPMENT: u16 = 0x86;

/// The weapon sets, the bar and its window.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent host switches")]
pub(crate) struct WeaponHost {
    sets: EquipSets,
    /// The sets' pairs as every reader takes them ([`SetPair::in_hand`]), as
    /// of the last frame; [`Self::sets`] keeps what the server set.
    shown: [SetPair; SETS],
    bar: WeaponBar,
    known: bool,
    window: Option<WeaponBarWindow>,
    /// The active set as last drawn.
    active: SlotView,
    /// Sets to request (`CtoS 50`), oldest first.
    requests: Vec<u8>,
    /// The alert-allowed test at the press ([`Self::set_alert`]).
    alert: bool,
    /// The controlled agent, the call's.
    controlled: Option<u32>,
    /// The calls (`CtoS 37`), oldest first.
    calls: Vec<ItemOrder>,
    /// The controlled character carries a bundle ([`Self::set_carrying`]).
    carrying: bool,
    /// The observer flag: no `WeaponBar`, so
    /// no slot hotkeys either.
    observing: bool,
    /// (`EdenPref::ShorthandItemPing`): the call is blocked and
    /// its two items are pinged in party chat instead ([`Self::take_pings`]).
    shorthand_ping: bool,
    /// The blocked calls' items, `[lead, off]` (0: none), oldest first.
    pings: Vec<[u32; 2]>,
}

impl WeaponHost {
    /// Another instance's items are about to come: a bar with no request
    /// pending, on the inventory's active set. An answer the last instance
    /// owed never comes, and a pending request refuses every press.
    pub(crate) fn new_instance(&mut self) {
        self.bar = WeaponBar::seeded(self.sets.active, self.bar.slots);
        self.requests.clear();
        self.calls.clear();
        self.pings.clear();
    }

    /// One link message.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        match *m {
            ItemMessage::EquipSet { set, lead, off, .. } => {
                let _ = self.sets.update(set, lead, off);
                self.known = true;
            }
            ItemMessage::EquipSetActivate { set, .. } => {
                if !self.known {
                    self.bar = WeaponBar::seeded(set, self.bar.slots);
                }
                if self.sets.activate(set) {
                    self.bar.activated(set);
                }
                self.known = true;
            }
            ItemMessage::Error { code, .. } if code == ERROR_SET_REFUSED => self.bar.rejected(),
            _ => {}
        }
    }

    /// The hands changed: the active set takes them
    /// (`EquipSets::hands_changed`); the bar shows from the next frame.
    pub(crate) fn hands_changed(&mut self, lead: Option<u32>, off: Option<u32>) {
        self.sets.hands_changed(lead, off);
        self.known = true;
    }

    /// `item` leaves every set (`EquipSets::remove_item`); the
    /// bar shows from the next frame.
    pub(crate) fn remove_item(&mut self, item: u32) {
        self.sets.remove_item(item);
    }

    /// The items of every set's pair.
    pub(crate) fn set_items(&self) -> Vec<u32> {
        self.sets
            .pairs
            .iter()
            .flat_map(|p| [p.lead, p.off])
            .flatten()
            .collect()
    }

    /// The observer flag, before [`Self::frame`].
    pub(crate) const fn set_observing(&mut self, on: bool) {
        self.observing = on;
    }

    /// A bound action: F1–F4 or the cycle. `true` when it was one.
    pub(crate) fn key(&mut self, action: u16) -> bool {
        if self.observing {
            return false;
        }
        let set = action
            .checked_sub(ACTIVATE_SET_FIRST)
            .and_then(|s| u8::try_from(s).ok())
            .filter(|&s| usize::from(s) < SETS);
        if let Some(set) = set {
            self.press(set);
            return true;
        }
        if action == CYCLE_EQUIPMENT {
            self.request(self.bar.cycle(true));
            return true;
        }
        false
    }

    /// The gamepad's cycle: the next shown set, forward or back;
    /// `CYCLE_EQUIPMENT` takes it forward.
    pub(crate) fn cycle(&mut self, forward: bool) -> bool {
        if self.observing {
            return false;
        }
        self.request(self.bar.cycle(forward));
        true
    }

    /// Asks for the set `slot`. Asked for the set already active, a carried
    /// bundle is dropped instead (`CtoS 46`); on a change the server drops it.
    fn request(&mut self, slot: u8) {
        if self.carrying && self.bar.repeats(slot) {
            tracing::info!(slot, "bundle drop (CtoS 46) sent by the weapon set");
            self.calls.push(ItemOrder::Game(GameOrder::DropBundleItem));
        }
        self.requests.extend(self.bar.request(slot));
    }

    /// Whether the controlled character carries a bundle, for the next press.
    pub(crate) const fn set_carrying(&mut self, on: bool) {
        self.carrying = on;
    }

    /// The weapon-slot change request: the set request, then, with the alert
    /// held, no request pending and the slot shown, the call `CtoS 37
    /// OrderAlertWielding {controlled, lead, off}` for a set with an item,
    /// active or not.
    fn press(&mut self, slot: u8) {
        let open = self.bar.pending.is_none()
            && self
                .bar
                .slots
                .get(usize::from(slot))
                .copied()
                .unwrap_or(false);
        self.request(slot);
        let pair = self.shown.get(usize::from(slot)).copied();
        if open
            && self.alert
            && let Some(agent) = self.controlled
            && let Some(pair) = pair
            && (pair.lead.is_some() || pair.off.is_some())
        {
            let (first, second) = (pair.lead.unwrap_or(0), pair.off.unwrap_or(0));
            // `ShorthandItemPing` (`GameSettings.cpp` `OnPingWeaponSet` 2158–2173): the
            // client's `kSendPingWeaponSet` is blocked; the items go to party
            // chat (`crate::world_ui::item_ping`).
            if self.shorthand_ping {
                tracing::info!(agent, "weapon set call blocked: shorthand item ping");
                self.pings.push([first, second]);
                return;
            }
            tracing::info!(agent, first, second, "weapon set call (CtoS 37) sent");
            self.calls.push(ItemOrder::Game(GameOrder::AlertWielding {
                agent,
                first,
                second,
            }));
        }
    }

    /// The alert-allowed test for the next press, and the controlled agent.
    pub(crate) fn set_alert(&mut self, alert: bool, controlled: Option<u32>) {
        self.alert = alert;
        self.controlled = controlled;
    }

    /// The calls since the last call.
    pub(crate) fn take_calls(&mut self) -> Vec<ItemOrder> {
        std::mem::take(&mut self.calls)
    }

    /// Whether the next calls are pinged as items instead.
    pub(crate) fn set_shorthand_ping(&mut self, on: bool) {
        self.shorthand_ping = on;
    }

    /// The blocked calls' `[lead, off]` items since the last call.
    pub(crate) fn take_pings(&mut self) -> Vec<[u32; 2]> {
        std::mem::take(&mut self.pings)
    }

    /// A slot press. `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_ref() else {
            return false;
        };
        match w.picked(tree, n) {
            Some(slot) => {
                self.press(slot);
                true
            }
            None => matches!(n, Notify::Activated(id) if id == w.frame),
        }
    }

    /// The requests since the last call.
    pub(crate) fn take_requests(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.requests)
    }

    /// The enabled slot under `point` (absolute frame units), if the bar is
    /// open there.
    pub(crate) fn slot_under(&self, tree: &Tree, point: [f32; 2]) -> Option<u8> {
        let window = self.window.as_ref()?;
        let at = tree.abs_rect(window.frame)?;
        (0u8..)
            .take(SETS)
            .find(|&i| window.slot_rect(at, i).hit(point))
            .filter(|&i| self.bar.slots.get(usize::from(i)).copied().unwrap_or(false))
    }

    /// The items whose tip the hovered slot shows, and the slot's absolute
    /// rect: a set with one item shows that item's tip, a set with both the
    /// dual item tip for `{lead, off}`.
    pub(crate) fn tip_item(&self, tree: &Tree) -> Option<(TipItems, Rect)> {
        let window = self.window.as_ref()?;
        let frame = window.frame;
        if tree.has_capture() || tree.hovered() != Some(frame) {
            return None;
        }
        let slot = self.slot_under(tree, tree.pointer()?)?;
        let pair = self.shown.get(usize::from(slot)).copied()?;
        let items = match (pair.lead, pair.off) {
            (Some(lead), Some(off)) => TipItems::Dual(lead, off),
            (Some(item), None) | (None, Some(item)) => TipItems::One(item),
            (None, None) => return None,
        };
        Some((items, window.slot_rect(tree.abs_rect(frame)?, slot)))
    }

    /// A weapon dropped on `slot`: the slot is activated first (`CtoS 50`);
    /// `true` when it is now the active slot and the item is to be equipped. A
    /// request already pending refuses it.
    pub(crate) fn drop_on(&mut self, slot: u8) -> bool {
        if self.bar.highlighted == slot {
            return true;
        }
        match self.bar.request(slot) {
            Some(set) => {
                self.requests.push(set);
                true
            }
            None => false,
        }
    }

    /// The active set as last drawn (the mobile interface's action button).
    pub(crate) const fn active(&self) -> SlotView {
        self.active
    }

    /// One frame: the bar follows the model.
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        slots: [bool; SETS],
        hotkeys: [Option<u8>; SETS],
        item: impl Fn(u32) -> Option<eden_ui::game::inventory::SlotItem>,
    ) {
        self.bar.slots = slots;
        self.shown = self
            .sets
            .pairs
            .map(|pair| pair.in_hand(|id| item(id).map(|item| item.flags)));
        if self.observing {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            return;
        }
        if !self.known {
            return;
        }
        let views = std::array::from_fn(|i| {
            let pair = self.shown.get(i).copied().unwrap_or_default();
            SlotView {
                enabled: slots.get(i).copied().unwrap_or(false),
                items: [pair.lead.and_then(&item), pair.off.and_then(&item)],
                hotkey: hotkeys.get(i).copied().flatten(),
            }
        });
        let w = self
            .window
            .get_or_insert_with(|| WeaponBarWindow::open(tree));
        w.sync(tree, views, self.bar.highlighted);
        self.active = views
            .get(usize::from(self.bar.highlighted))
            .copied()
            .unwrap_or_default();
    }
}
