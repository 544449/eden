//! The mobile interface's inventory page (`eden_ui::game::inventory::mobile`):
//! a tap on an item chooses it, which shows its description and the list of
//! what can be done with it. Choosing sends nothing; only a button of the
//! list does, through the desktop's own paths.

use crate::wire_release::release_all;
use eden_client::agent_text::names::naming;
use eden_client::game_order::GameOrder;
use eden_client::inventory::naming::{coded_name, flag};
use eden_client::inventory::tools::{self, Kind};
use eden_client::inventory::use_tool::{
    self, APPLY_SOUND, IDENTIFY_OVERLAY, KIT_TYPE, ToolMode, UseAction, effect,
};
use eden_client::inventory::{
    BagId, BagSlot, HighDetail, InventoryUpdate, ItemData, ItemOrder, bag_type, storage_flag,
};
use eden_client::item_drop::DropSource;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::inventory::equipment::{EquipmentWindow, ItemPlace};
use eden_ui::game::inventory::mobile::ItemAction;
use eden_ui::game::inventory::play_on_page;
use eden_ui::game::inventory::storage::{StorageView, StorageWindow, UNCLAIMED_SLOT};
use eden_ui::game::{Rect, Tree, UiSound};

use super::tip::TipItems;
use super::{InventoryHost, Transfer};

/// The bags a kit is looked for in, and the bags that take an unequipped
/// item: bag slots 0 to 4.
const CARRIED_BAGS: u8 = 5;
/// `ItemData.flags`' bit of an item not identified yet.
const UNIDENTIFIED: u32 = 0x80_0000;
/// The list offers at most this many expert tools, each of another name.
const EXPERT_TOOLS: usize = 3;

/// The page's chosen item and its action list.
#[derive(Debug, Default)]
pub(super) struct MobilePage {
    /// The item tapped last.
    pub(super) selected: Option<u32>,
    /// What the page has in the place of the equipment.
    pub(super) side: Option<Side>,
    /// `/chest` asked for the storage's page.
    pub(super) opens_storage: bool,
    /// The unclaimed items were looked for since the last loading screen.
    looked: bool,
    /// The list as the panel has it, and its composed labels.
    actions: Vec<ItemAction>,
    labels: Vec<WireHandle>,
}

/// A page beside the bags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    /// The storage.
    Storage,
    /// The unclaimed items.
    Unclaimed,
}

impl InventoryHost {
    /// Opens the inventory's page with `side` beside the bags, in place of
    /// the open one. Nothing without the forms.
    pub(super) fn open_side(&mut self, tree: &mut Tree, forms: Option<&UiForms>, side: Side) {
        self.close_equipment(tree);
        // An item chosen on the equipment's page has other actions.
        self.mobile.selected = None;
        self.mobile.side = Some(side);
        self.toggle_equipment(tree, forms);
        let page = self.equip.as_ref();
        let Some((window, place)) = page.and_then(|e| Some((e.window, e.storage_place()?))) else {
            self.mobile.side = None;
            return;
        };
        let unclaimed = side == Side::Unclaimed;
        let view = if unclaimed {
            self.unclaimed_view()
        } else {
            self.storage_view()
        };
        let storage = StorageWindow::open_in(tree, window, place, &view, unclaimed);
        self.storage = Some(storage);
        if !unclaimed {
            self.show_kept_pane(tree);
        }
    }

    /// Closes the Inventory dialog; on the mobile interface the storage in
    /// it goes too, with its gold prompt: an OK there would still move gold.
    pub(super) fn close_equipment(&mut self, tree: &mut Tree) {
        if let Some(e) = self.equip.take() {
            e.close(tree);
        }
        if self.mobile.side.take().is_some() {
            self.storage = None;
            if let Some((split, _)) = self.split.take() {
                split.close(tree);
            }
        }
    }

    /// Each frame of the mobile interface: opens the storage's page when
    /// `/chest` asked for it, and the unclaimed items' on entering a map while
    /// there are some. A desktop's storage window closes.
    pub fn mobile_side(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if self.mobile.side.is_none()
            && let Some(s) = self.storage.take()
        {
            s.close(tree);
            if let Some((split, _)) = self.split.take() {
                split.close(tree);
            }
        }
        if std::mem::take(&mut self.mobile.opens_storage) {
            self.store.apply(InventoryUpdate::StorageOpen {
                flags: storage_flag::MATERIALS | storage_flag::ANNIVERSARY,
            });
            self.store.take_storage_open();
            self.open_side(tree, forms, Side::Storage);
        }
        if self.storage_click.outpost.is_none() {
            self.mobile.looked = false;
        } else if !std::mem::replace(&mut self.mobile.looked, true) && self.has_unclaimed() {
            self.open_side(tree, forms, Side::Unclaimed);
        }
    }

    /// Whether there are unclaimed items.
    pub(super) fn has_unclaimed(&self) -> bool {
        let bag = self.store.bag_items(BagSlot(UNCLAIMED_SLOT));
        bag.is_some_and(|b| b.iter().any(Option::is_some))
    }

    /// The unclaimed items as the storage's only pane.
    pub(super) fn unclaimed_view(&self) -> StorageView {
        let bag = self.bag_view(BagSlot(UNCLAIMED_SLOT)).unwrap_or_default();
        StorageView {
            panes: vec![(UNCLAIMED_SLOT, bag)],
            ..StorageView::default()
        }
    }

    /// What the page beside the bags can do, with the chosen item first.
    fn side_actions(&self, side: Side) -> Vec<ItemAction> {
        let bag = self.mobile.selected.and_then(|i| self.bag_of(i));
        let of_item = match (side, bag) {
            (Side::Storage, Some(0..CARRIED_BAGS)) => Some(ItemAction::Store),
            (Side::Storage, Some(_)) | (Side::Unclaimed, Some(UNCLAIMED_SLOT)) => {
                Some(ItemAction::Withdraw)
            }
            _ => None,
        };
        let always: &[ItemAction] = match side {
            Side::Storage => &[
                ItemAction::DepositGold,
                ItemAction::WithdrawGold,
                ItemAction::DepositMaterials,
            ],
            Side::Unclaimed => &[ItemAction::TakeAll],
        };
        of_item.into_iter().chain(always.iter().copied()).collect()
    }

    /// The bag slot that holds `item`.
    fn bag_of(&self, item: u32) -> Option<u8> {
        (0..eden_client::inventory::BAG_SLOTS).find(|&b| {
            let bag = self.store.bag_items(BagSlot(b));
            bag.is_some_and(|b| b.contains(&Some(item)))
        })
    }

    /// The first free slot of the storage's panes.
    fn free_storage_slot(&self) -> Option<(u8, usize)> {
        self.store.storage_panes().into_iter().find_map(|pane| {
            let slots = self.store.bag_items(pane)?;
            Some((pane.0, slots.iter().position(Option::is_none)?))
        })
    }

    /// The panel follows the page beside the bags: its place, its chosen
    /// item and what its buttons can do now.
    pub(super) fn follow_side(&mut self, tree: &mut Tree) {
        if self.mobile.side.is_none() {
            return;
        }
        let place = self.equip.as_ref().and_then(EquipmentWindow::storage_place);
        let pane = self.storage.as_ref().and_then(StorageWindow::active_pane);
        let slots = pane.and_then(|p| self.store.bag_items(BagSlot(p)));
        let chosen = self.mobile.selected;
        let slot = slots
            .filter(|_| chosen.is_some())
            .and_then(|s| s.iter().position(|&i| i == chosen));
        if let (Some(s), Some(place)) = (self.storage.as_mut(), place) {
            s.place(tree, place);
            s.light(tree, slot);
        }
        let (deposit, withdraw) = self.store.can_transfer_gold();
        let materials = !self.material_deposits().is_empty();
        let unclaimed = self.has_unclaimed();
        if let Some(panel) = self.equip.as_mut().and_then(EquipmentWindow::panel) {
            panel.enable(tree, |action| match action {
                ItemAction::DepositGold => deposit,
                ItemAction::WithdrawGold => withdraw,
                ItemAction::DepositMaterials => materials,
                ItemAction::TakeAll => unclaimed,
                _ => true,
            });
        }
    }

    /// The storage's shot page: the demo's items with the first chosen, or
    /// those items as unclaimed ones.
    pub fn shot_side(&mut self, tree: &mut Tree, forms: Option<&UiForms>, unclaimed: bool) {
        let ids = self.shot_item_tips(tree, forms);
        if unclaimed {
            /// An **invented** bag of unclaimed items.
            const BAG: BagId = BagId(0x77);
            self.store.apply(InventoryUpdate::AddBag {
                inventory: 1,
                bag_type: bag_type::UNCLAIMED,
                index: 0,
                bag: BAG,
                slots: 20,
                item: 0,
            });
            for (slot, &item) in (0u8..).zip(&ids) {
                self.store.apply(InventoryUpdate::Place {
                    inventory: 1,
                    item,
                    bag: BAG,
                    slot,
                });
            }
        }
        let side = if unclaimed {
            Side::Unclaimed
        } else {
            Side::Storage
        };
        self.open_side(tree, forms, side);
        self.mobile.looked = true;
        self.choose_item(tree, forms, ids.first().copied());
        self.tip.hover_shot = true;
    }

    /// The open mobile page.
    pub(super) fn mobile_page(&self) -> Option<&EquipmentWindow> {
        self.equip.as_ref().filter(|e| e.is_mobile())
    }

    /// `ToggleAllBags`: the bags' window; on the mobile interface the one
    /// page that has the bags too.
    pub fn toggle_bags(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if tree.is_mobile() {
            self.toggle_equipment(tree, forms);
        } else {
            self.toggle(tree);
        }
    }

    /// `item` was tapped on the mobile page; nothing on the desktop or for
    /// an empty slot.
    pub(super) fn choose_item(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        item: Option<u32>,
    ) {
        if self.mobile_page().is_some() && item.is_some() {
            self.mobile.selected = item;
            self.refresh_equip(tree, forms);
        }
    }

    /// The shot page's tap (**invented** items, named by professions as the
    /// shot has no item names): an unidentified sword in the open backpack
    /// with an identification and a salvage kit beside it.
    pub fn shot_chosen_item(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        use tools::item_type::SWORD;
        const SWORD_ITEM: u32 = 950;
        /// The first free slot of the demo's backpack.
        const SLOT: u8 = 9;
        /// The kit code words: an identification kit's and a salvage kit's.
        const KITS: [u32; 2] = [0x25e8_0100, 0x25e8_0300];
        let items = [
            (SWORD, UNIDENTIFIED, 0),
            (KIT_TYPE, 0, KITS[0]),
            (KIT_TYPE, 0, KITS[1]),
        ];
        for (n, (item_type, flags, code)) in (0u8..).zip(items) {
            let name = eden_client::profession_string_id(n.saturating_add(1))
                .and_then(|id| eden_client::guild_window::coded_wire(id, &[]));
            let item = SWORD_ITEM.saturating_add(u32::from(n));
            self.store.apply(InventoryUpdate::Detail {
                item,
                data: ItemData {
                    item_type,
                    flags,
                    value: 35,
                    ..ItemData::default()
                },
                formula: 1,
                salvageable: 1,
                high: Some(HighDetail {
                    model_id: 0,
                    count: 1,
                    name,
                    codes: if code == 0 { Vec::new() } else { vec![code] },
                }),
            });
            self.store.apply(InventoryUpdate::Place {
                inventory: 1,
                item,
                bag: BagId(1),
                slot: SLOT.saturating_add(n),
            });
        }
        self.toggle_docked(0);
        self.choose_item(tree, forms, Some(SWORD_ITEM));
        self.tip.hover_shot = true;
    }

    /// Where the chosen item lies on the page, if it shows there.
    pub(super) fn chosen_place(&self) -> Option<ItemPlace> {
        let item = self.mobile.selected?;
        let of = |items: &[Option<u32>]| items.iter().position(|&i| i == Some(item));
        if let Some(slot) = self.shown_equipped().and_then(of) {
            return Some(ItemPlace::Worn(slot));
        }
        let player = self.store.player()?;
        let bag =
            (0..CARRIED_BAGS).find(|&b| player.bag_at(BagSlot(b)).is_some_and(|b| b.item == item));
        if let Some(bag) = bag {
            return Some(ItemPlace::Bag(usize::from(bag)));
        }
        let docked = u8::try_from(self.equip.as_ref()?.docked_bag()?).ok()?;
        let slot = self.store.bag_items(BagSlot(docked)).and_then(of)?;
        Some(ItemPlace::Docked(slot))
    }

    /// The chosen item, for the page's description.
    pub(super) fn mobile_tip(&self) -> Option<(TipItems, Rect)> {
        self.mobile_page()?;
        let item = self.mobile.selected?;
        Some((TipItems::One(item), Rect::default()))
    }

    /// Each frame: the choice ends with its item or its page, and the list
    /// follows what the item allows now. A page left open over a switch of
    /// the interface closes, as it is another window there.
    pub(super) fn mobile_actions(&mut self, tree: &mut Tree, service: &mut StringService) {
        if self
            .equip
            .as_ref()
            .is_some_and(|e| e.is_mobile() != tree.is_mobile())
        {
            self.close_equipment(tree);
        }
        let gone = self
            .mobile
            .selected
            .is_some_and(|i| self.store.item(i).is_none());
        if gone || self.mobile_page().is_none() {
            self.mobile.selected = None;
        }
        let actions = match self.mobile.side {
            Some(side) => self.side_actions(side),
            None => self.mobile.selected.map_or_default(|i| self.actions_of(i)),
        };
        // A page opened anew has an empty list.
        let panel = self.equip.as_mut().and_then(EquipmentWindow::panel);
        let listed = panel.is_none_or(|p| p.lists(&actions));
        if listed && actions == self.mobile.actions {
            return;
        }
        release_all(service, self.mobile.labels.drain(..));
        let rows: Vec<(ItemAction, StringKey)> = actions
            .iter()
            .map(|&action| {
                let named = match action {
                    ItemAction::Salvage { kit } => self
                        .store
                        .item(kit)
                        .and_then(|k| coded_name(k, flag::ALL, 0))
                        .and_then(|name| naming(action.text(), &name, None)),
                    _ => None,
                };
                let key = named.map_or(StringKey::Id(action.text()), |wire| {
                    let label = service.submit_wire(wire);
                    self.mobile.labels.push(label);
                    StringKey::Wire(label)
                });
                (action, key)
            })
            .collect();
        self.mobile.actions = actions;
        if let Some(panel) = self.equip.as_mut().and_then(EquipmentWindow::panel) {
            panel.set_actions(tree, &rows);
        }
    }

    /// What can be done with `item`, in the list's order.
    fn actions_of(&self, item: u32) -> Vec<ItemAction> {
        let Some(it) = self.store.item(item) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let worn = self
            .shown_equipped()
            .is_some_and(|e| e.contains(&Some(item)));
        if it.data.flags & tools::flag::USABLE != 0 {
            out.push(ItemAction::Use);
        }
        if !worn && tools::can_equip(&self.store, item) {
            out.push(ItemAction::Equip);
        }
        if worn && self.free_slot().is_some() {
            out.push(ItemAction::Unequip);
        }
        if it.data.flags & UNIDENTIFIED != 0
            && let Some(&kit) = self.kits(Kind::IdentificationKit).first()
        {
            out.push(ItemAction::Identify { kit });
        }
        let basic = self.kits(Kind::SalvageKit).into_iter().take(1);
        let expert = self.kits(Kind::ExpertSalvageKit).into_iter();
        let perfect = self.kits(Kind::PerfectSalvageKit).into_iter().take(1);
        out.extend(
            basic
                .chain(expert.take(EXPERT_TOOLS))
                .chain(perfect)
                .filter(|&kit| {
                    use_tool::target_effect(&self.store, ToolMode::Salvage, item, kit)
                        != effect::NONE
                })
                .map(|kit| ItemAction::Salvage { kit }),
        );
        if self
            .ground
            .accepts(self.drop_source(item, &it.data, it.quantity))
        {
            out.push(ItemAction::Drop);
        }
        if tools::is_destroyable(&self.store, item) {
            out.push(ItemAction::Destroy);
        }
        out
    }

    /// The carried kits of `kind`, one of each name: the one with the
    /// fewest uses left.
    fn kits(&self, kind: Kind) -> Vec<u32> {
        let mut best: Vec<u32> = Vec::new();
        let items = (0..CARRIED_BAGS)
            .filter_map(|b| self.store.bag_items(BagSlot(b)))
            .flatten()
            .flatten()
            .copied();
        let name = |i: u32| self.store.item(i)?.high.as_ref()?.name.as_ref();
        let uses = |i: u32| self.store.item(i).map(tools::uses);
        for item in items {
            if self.store.item(item).map(tools::kind) != Some(kind) {
                continue;
            }
            match best.iter_mut().find(|b| name(**b) == name(item)) {
                Some(b) if uses(item) < uses(*b) => *b = item,
                Some(_) => {}
                None => best.push(item),
            }
        }
        best
    }

    /// The first free slot for an unequipped item, the open bag's before the
    /// others'.
    fn free_slot(&self) -> Option<(BagSlot, u8)> {
        let open = self
            .equip
            .as_ref()
            .and_then(EquipmentWindow::docked_bag)
            .and_then(|b| u8::try_from(b).ok());
        open.into_iter().chain(0..CARRIED_BAGS).find_map(|bag| {
            let bag = BagSlot(bag);
            let slot = self
                .store
                .bag_items(bag)?
                .iter()
                .position(Option::is_none)?;
            Some((bag, u8::try_from(slot).ok()?))
        })
    }

    /// `item` as the ground drop takes it: a carried bag with its contents,
    /// else the item.
    fn drop_source(&self, item: u32, data: &ItemData, count: u16) -> DropSource {
        let bag = self
            .store
            .player()
            .and_then(|p| p.bags.iter().find(|b| b.item == item));
        match bag {
            Some(b) => DropSource::Bag {
                item,
                contents: u32::try_from(b.items.iter().flatten().count()).unwrap_or(u32::MAX),
            },
            None => DropSource::Item {
                item,
                flags: data.flags,
                count,
            },
        }
    }

    /// A button of the action list, for the chosen item.
    pub(super) fn item_action(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        action: ItemAction,
    ) {
        match action {
            ItemAction::DepositGold => return self.gold_prompt(tree, forms, Transfer::Deposit),
            ItemAction::WithdrawGold => return self.gold_prompt(tree, forms, Transfer::Withdraw),
            ItemAction::DepositMaterials => {
                let orders = self.material_deposits();
                return self.push_orders(orders);
            }
            ItemAction::TakeAll => return self.commands.extend(self.take_all()),
            _ => {}
        }
        let Some(item) = self.mobile.selected else {
            return;
        };
        match action {
            ItemAction::Use => self.use_chosen(tree, item),
            ItemAction::Equip => self.commands.push(match self.posse_hero() {
                Some(agent) => ItemOrder::EquipHero { agent, item },
                None => ItemOrder::Equip { item },
            }),
            ItemAction::Unequip => self.commands.extend(self.unequip_chosen(item)),
            ItemAction::Identify { kit } => {
                let overlay = IDENTIFY_OVERLAY;
                self.apply_kit(tree, ToolMode::Generic { overlay }, item, kit);
            }
            ItemAction::Salvage { kit } => {
                self.apply_kit(tree, ToolMode::Salvage, item, kit);
            }
            ItemAction::Drop => {
                let Some(it) = self.store.item(item) else {
                    return;
                };
                let trading = self.trade.is_some();
                let source = self.drop_source(item, &it.data, it.quantity);
                self.ground.run(tree, source, trading, &mut self.commands);
            }
            ItemAction::Destroy => self.ask_destroy(tree, item),
            ItemAction::Store => {
                if let Some((pane, slot)) = self.free_storage_slot() {
                    self.push_store_move(item, pane, slot);
                }
            }
            ItemAction::Withdraw => {
                if let Some((bag, slot)) = self.free_slot() {
                    self.push_store_move(item, bag.0, usize::from(slot));
                }
            }
            ItemAction::DepositGold
            | ItemAction::WithdrawGold
            | ItemAction::DepositMaterials
            | ItemAction::TakeAll => {}
        }
    }

    /// The order that takes all unclaimed items.
    pub(super) fn take_all(&self) -> Option<ItemOrder> {
        let bag = self.store.player()?.bag_at(BagSlot(UNCLAIMED_SLOT))?.id.0;
        Some(ItemOrder::Game(GameOrder::MoveAll { bag }))
    }

    /// Use: as a double click on it. A kit then waits for the tap on its
    /// target.
    fn use_chosen(&mut self, tree: &mut Tree, item: u32) {
        let place = self.chosen_place();
        let page = self.equip.as_ref().and_then(|e| e.docked_page(tree));
        if let (Some(ItemPlace::Docked(slot)), Some(page)) = (place, page) {
            self.use_item(tree, page, slot, item);
        } else if let Some(UseAction::Order(order)) = tools::double_click(&self.store, item) {
            self.commands.push(order);
        }
    }

    /// The order that puts the worn `item` into [`Self::free_slot`].
    fn unequip_chosen(&self, item: u32) -> Option<ItemOrder> {
        let worn = self.shown_equipped()?;
        let at = worn.iter().position(|&i| i == Some(item))?;
        let equip_slot = u8::try_from(at).ok()?;
        let (bag, slot) = self.free_slot()?;
        let bag_id = self.store.player()?.bag_at(bag)?.id.0;
        Some(ItemOrder::Game(match self.posse_hero() {
            Some(agent) => GameOrder::UnequipHero {
                agent,
                equip_slot,
                bag_id,
                slot,
            },
            None => GameOrder::Unequip {
                equip_slot,
                bag_id,
                slot,
            },
        }))
    }

    /// The kit used on `item`, as its drag's press there (`tool`).
    fn apply_kit(&mut self, tree: &mut Tree, mode: ToolMode, item: u32, kit: u32) {
        let effect = use_tool::target_effect(&self.store, mode, item, kit);
        let Some(order) = use_tool::apply(&self.store, mode, item, kit, effect) else {
            return;
        };
        if mode == ToolMode::Salvage {
            self.salvage_kit = Some(kit);
        }
        self.commands.push(order);
        if let Some(page) = self.equip.as_ref().and_then(|e| e.docked_page(tree)) {
            let file_id = APPLY_SOUND;
            play_on_page(tree, page, UiSound { file_id });
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test assertions")]

    use eden_ui::game::{FaceHeights, ScaleInputs, UiScale, UiScaleLevel};

    use super::*;

    /// The forms the page reads, made up and cut down.
    const FORMS: &str = "[Inventory-Equipment]
DefSize=210,300
ScaleMode=contain
[Inventory-Bags]
DefSize=205,40
ScaleMode=contain
[InventoryMobile]
DefSize=760,0
";

    /// Choosing an item, its description and its list send nothing; only a
    /// button of the list does. Fails if a tap or a frame queues an order.
    #[test]
    fn choosing_an_item_sends_nothing() {
        let forms = UiForms::parse(FORMS.as_bytes()).expect("forms");
        let heights = FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        };
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights,
            [1280, 800],
        ));
        tree.set_mobile_places(&[]);
        let mut service = StringService::unavailable();
        let mut host = InventoryHost::default();
        host.fill_demo(&mut tree, Some(&forms));
        host.toggle_bags(&mut tree, Some(&forms));
        assert!(host.mobile_page().is_some(), "the bags' key opens the page");
        host.shot_chosen_item(&mut tree, Some(&forms));
        let _ = host.take_commands();
        let tables = eden_client::inventory::naming::NoTables;
        host.hover_tip(&mut tree, &mut service, None, &tables);
        assert!(!host.mobile.actions.is_empty(), "the list has buttons");
        assert_eq!(host.take_commands(), Vec::new());

        let identify = host
            .mobile
            .actions
            .iter()
            .copied()
            .find(|a| matches!(a, ItemAction::Identify { .. }));
        let identify = identify.expect("the kit's button");
        host.item_action(&mut tree, Some(&forms), identify);
        assert_eq!(host.take_commands().len(), 1);

        host.close_all(&mut tree);
        host.hover_tip(&mut tree, &mut service, None, &tables);
        assert_eq!(service.wires(), 0, "the labels and texts are released");
    }

    /// The storage's and the unclaimed items' pages send nothing when they
    /// open, when an item is chosen or when the list shows; Withdraw and Take
    /// All send one order each. Fails if a tap moves an item.
    #[test]
    fn looking_into_the_storage_sends_nothing() {
        let forms = UiForms::parse(FORMS.as_bytes()).expect("forms");
        let heights = FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        };
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights,
            [1280, 800],
        ));
        tree.set_mobile_places(&[]);
        let mut service = StringService::unavailable();
        let tables = eden_client::inventory::naming::NoTables;
        for (unclaimed, all) in [(false, None), (true, Some(ItemAction::TakeAll))] {
            let mut host = InventoryHost::default();
            host.shot_side(&mut tree, Some(&forms), unclaimed);
            host.hover_tip(&mut tree, &mut service, None, &tables);
            host.follow_side(&mut tree);
            assert!(host.mobile.actions.contains(&ItemAction::Withdraw));
            assert!(!host.mobile.actions.contains(&ItemAction::Destroy));
            assert_eq!(host.take_commands(), Vec::new());
            assert_eq!(host.open_storage_pane().is_some(), !unclaimed);
            for action in [Some(ItemAction::Withdraw), all].into_iter().flatten() {
                host.item_action(&mut tree, Some(&forms), action);
                assert_eq!(host.take_commands().len(), 1, "{action:?}");
            }
            host.close_all(&mut tree);
            assert!(host.storage.is_none());
        }
    }
}
