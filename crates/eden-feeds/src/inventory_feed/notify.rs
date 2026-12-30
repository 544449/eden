//! What a press in the inventory's windows does.

use eden_client::inventory::sorting::SortJob;
use eden_client::inventory::tools::{self, IdentifyAll, IdentifyFilter};
use eden_client::inventory::{BagSlot, ItemOrder};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_ui::game::inventory::confirm::ConfirmChoice;
use eden_ui::game::inventory::equip_set::EquipSetWindow;
use eden_ui::game::inventory::equipment::{EquipNotify, VIS_MASKS, VIS_STATES, vis_entry};
use eden_ui::game::inventory::gold::SplitNotify;
use eden_ui::game::inventory::storage::StorageNotify;
use eden_ui::game::inventory::trade::{TradeNotify, TradeWindow};
use eden_ui::game::inventory::{InventoryNotify, LISTED_BAGS};
use eden_ui::game::item_drop::DropChoice;
use eden_ui::game::{Notify, Tree};

use super::menu::{IDENTIFY_MENU, SALVAGE_MENU, eden};
use super::{InventoryHost, Job, MenuRow, Transfer};

impl InventoryHost {
    /// A notify for the window: a slot's right click opens its menu (a
    /// kit's Identify All / Salvage All rows), a pick starts the job (Salvage
    /// All asks once more, with the count). `Some` passes the notify on.
    #[allow(clippy::too_many_lines, reason = "one arm per inventory window notify")]
    pub fn on_notify(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        n: Notify,
    ) -> Option<Notify> {
        // The ground drop's prompts (`ground`).
        if self.ground.on_notify(tree, n, &mut self.commands) {
            return None;
        }
        // The Dye dialog (`dye`).
        if self.dye_notify(tree, n).is_some() {
            return None;
        }
        // The `PvP` equipment window and its confirmation (`pvp`).
        let equipped = self.equipped_flags();
        let n = self.pvp.on_notify(tree, n, &equipped)?;
        // The gold prompt is modal: OK sends the totals.
        let n = match self.split.as_ref().map(|(s, _)| s.notify(tree, n)) {
            Some(SplitNotify::Pass(n)) => n,
            None => n,
            Some(SplitNotify::Consumed) => return None,
            Some(SplitNotify::Ok(amount)) => {
                if let Some((split, way)) = self.split.take() {
                    self.transfer(way, amount);
                    split.close(tree);
                }
                return None;
            }
            Some(SplitNotify::Cancel) => {
                if let Some((split, _)) = self.split.take() {
                    split.close(tree);
                }
                return None;
            }
        };
        // The unclaimed items dialog's Accept All (`unclaimed`).
        let n = self.unclaimed_notify(tree, forms, n)?;
        // The Trade button, the trade order:
        // an open session is aborted, then `CtoS 73`.
        if let Notify::Activated(id) = n
            && Some(id) == self.trade_button
        {
            if let Some(target) = self.trade_target {
                self.close_trade(tree);
                self.store.trade_mut().request(target);
            }
            return None;
        }
        // Shift+Ctrl's move prompt; the Salvage
        // All box of a docked bag's or the storage window's kit.
        if self.split_notify(tree, n) || self.salvage_prompt_notify(tree, n) {
            return None;
        }
        // The offer's quantity prompt: OK offers that many.
        if let Some(choice) = self.offer_split.as_mut().and_then(|b| b.notify(tree, n)) {
            match choice {
                DropChoice::Drop(quantity) => {
                    if let Some(b) = self.offer_split.take() {
                        let item = b.model.item;
                        b.close(tree);
                        self.offer_quantity(item, quantity);
                        self.refresh_trade(tree);
                    }
                }
                DropChoice::Cancel => {
                    if let Some(b) = self.offer_split.take() {
                        b.close(tree);
                    }
                }
                DropChoice::Consumed => {}
            }
            return None;
        }
        // The trade window.
        let n = match self.trade.as_ref().map(|t| t.notify(tree, n)) {
            Some(TradeNotify::Pass(n)) => n,
            None => n,
            Some(TradeNotify::Consumed) => return None,
            Some(TradeNotify::View) => {
                self.trade_viewed = true;
                if let Some(t) = self.trade.take() {
                    t.close(tree);
                }
                let view = self.trade_view();
                self.trade = forms.and_then(|f| TradeWindow::open(tree, f, &view));
                return None;
            }
            Some(TradeNotify::Cancel) => {
                // Closing the window aborts the trade.
                self.store.trade_mut().abort();
                self.close_trade(tree);
                return None;
            }
            Some(TradeNotify::Modify(gold)) => {
                let character = self.store.gold().0;
                self.store.trade_mut().modify(gold.min(character));
                self.refresh_trade(tree);
                return None;
            }
            Some(TradeNotify::Accept) => {
                self.store.trade_mut().confirm();
                self.refresh_trade(tree);
                return None;
            }
            Some(TradeNotify::Revoke { slot }) => {
                let item = self.store.trade().mine.items.get(slot).map(|i| i.item);
                if item.is_some() {
                    self.store.trade_mut().take_back(item);
                }
                return None;
            }
        };
        // The destroy prompt is modal: its buttons first.
        if let Some(confirm) = self.confirm.as_ref()
            && let Some(choice) = confirm.choice(n)
        {
            // The item may have become a bag with items since it was asked.
            if choice == ConfirmChoice::Confirm && tools::is_destroyable(&self.store, confirm.item)
            {
                self.commands
                    .push(ItemOrder::Destroy { item: confirm.item });
            }
            self.close_confirm(tree);
            return None;
        }
        // The Weapon Sets dialog's checks.
        if let Some((set, on)) = self.equip_set.as_ref().and_then(|d| d.toggled(n)) {
            if let Some(flag) = self.weapon_sets.get_mut(set) {
                *flag = on;
                self.weapon_set_changes.push((set, on));
            }
            return None;
        }
        // The Inventory dialog: equipped items dragged away, its buttons, the
        // bag strip and the docked bag.
        let n = match self.equip.as_ref().map(|e| e.notify(tree, n)) {
            Some(EquipNotify::Pass(n)) => n,
            None => n,
            Some(EquipNotify::Consumed) => return None,
            Some(EquipNotify::WeaponSets) => {
                // Toggles the Weapon Sets dialog.
                match self.equip_set.take() {
                    Some(d) => d.close(tree),
                    None => {
                        self.equip_set =
                            forms.and_then(|f| EquipSetWindow::open(tree, f, self.weapon_sets));
                    }
                }
                return None;
            }
            Some(EquipNotify::GoldDrop { point }) => {
                // Over the world: the gold drop.
                if !tree.frame_under(point) {
                    let (gold, _) = self.store.gold();
                    self.ground
                        .release_gold(tree, forms, gold, &mut self.commands);
                }
                return None;
            }
            Some(EquipNotify::BagDrop { bag, point }) => {
                // Over the world: the bag drop (the droppable-bag test).
                let held = u8::try_from(bag)
                    .ok()
                    .and_then(|b| self.store.player()?.bag_at(BagSlot(b)))
                    .filter(|b| b.item != 0)
                    .map(|b| (b.item, b.items.iter().flatten().count()));
                if !tree.frame_under(point)
                    && let Some((item, contents)) = held
                {
                    let contents = u32::try_from(contents).unwrap_or(u32::MAX);
                    let trading = self.trade.is_some();
                    self.ground
                        .release_bag(tree, (item, contents), trading, &mut self.commands);
                }
                return None;
            }
            Some(EquipNotify::Drop { slot, point }) => {
                // An equipped item dropped on a bag slot is
                // the unequip order: `CtoS 79` (`80` for a hero), never the
                // bag-to-bag move. No `PvP` gate here: the server decides.
                // Each outcome is logged.
                let hero = self.posse_hero();
                let item = if hero.is_some() {
                    None
                } else {
                    self.store
                        .equipped()
                        .and_then(|e| e.get(slot).copied().flatten())
                };
                if let Some(command) = self.unequip_to(tree, slot, point, hero) {
                    tracing::info!(
                        slot,
                        ?command,
                        "inventory: equip slot drag: unequip ordered"
                    );
                    self.commands.push(command);
                } else if let Some(item) = item {
                    tracing::info!(
                        slot,
                        item,
                        over_frame = tree.frame_under(point),
                        bags_open = self.window.is_some(),
                        docked = self
                            .equip
                            .as_ref()
                            .and_then(|e| e.docked_page(tree))
                            .is_some(),
                        "inventory: equip slot drag: no bag slot under the drop; a ground drop if over the world"
                    );
                    self.drop_item(tree, forms, item, point);
                } else {
                    tracing::info!(slot, hero = ?hero, "inventory: equip slot drag: no item known in the slot");
                }
                return None;
            }
            Some(EquipNotify::PvpEquipment) => {
                // Toggles the `PvP` equipment window, for a `PvP` character in
                // an outpost (the button's own rule, `equipment::pvp_button`).
                let controlled = self.posse.first().copied();
                let inventory =
                    controlled.and_then(|a| self.store.inventory_of_agent(a, controlled));
                // The portraits.
                let posse = self.pvp_posse();
                self.pvp.set_posse(tree, posse);
                self.pvp.toggle(tree, inventory);
                // The window opens on the page of the equipment.
                let weapon = |slot: usize| {
                    let items = inventory.and_then(|i| self.store.equipped_in(i))?;
                    let id = (*items.get(slot)?)?;
                    self.store.item(id).map(|it| it.data.item_type)
                };
                let weapons = [weapon(0), weapon(1)];
                self.pvp.set_page_from_equipment(tree, weapons);
                return None;
            }
            Some(EquipNotify::IdentifyAll) => {
                // The first identification kit in the carried bags.
                let kit = (0..LISTED_BAGS)
                    .filter_map(|b| self.store.bag_items(BagSlot(b)))
                    .flatten()
                    .flatten()
                    .copied()
                    .find(|&i| {
                        self.store.item(i).map(tools::kind) == Some(tools::Kind::IdentificationKit)
                    });
                if let Some(kit) = kit {
                    self.job = Some(Job::Identify(IdentifyAll::new(
                        kit,
                        IdentifyFilter::All,
                        self.features.identify_greens,
                    )));
                }
                return None;
            }
            Some(EquipNotify::SlotClick { slot }) => {
                let worn = self.shown_equipped().and_then(|e| e.get(slot).copied());
                self.choose_item(tree, forms, worn.flatten());
                return None;
            }
            Some(EquipNotify::Action(action)) => {
                self.item_action(tree, forms, action);
                return None;
            }
            Some(EquipNotify::BagToggle(bag)) => {
                let held = u8::try_from(bag)
                    .ok()
                    .and_then(|b| self.store.player()?.bag_at(BagSlot(b)))
                    .map(|b| b.item);
                self.choose_item(tree, forms, held);
                self.toggle_docked(bag);
                self.refresh_equip(tree, forms);
                return None;
            }
            Some(EquipNotify::DockedDrop { bag, slot, point }) => {
                let Ok(bag_slot) = u8::try_from(bag) else {
                    return None;
                };
                if let Some(item) = self.storage_item(bag_slot, slot) {
                    self.drop_item(tree, forms, item, point);
                }
                return None;
            }
            Some(EquipNotify::SetVis { button, entry }) => {
                // The drop menu's pick: nothing for the shown status, else
                // the stat visibility set `(entry bits & mask, mask)`.
                let bits = self.store.stat_vis();
                let state = VIS_STATES.get(button).and_then(|s| s.get(entry));
                if let (Some(&(_, value)), Some(&mask)) = (state, VIS_MASKS.get(button))
                    && vis_entry(button, bits) != entry
                {
                    self.commands.push(ItemOrder::SetStatVis {
                        value: value & mask,
                        mask,
                    });
                }
                return None;
            }
            Some(EquipNotify::Posse(agent)) => {
                self.posse_selected = Some(agent);
                self.refresh_equip(tree, forms);
                return None;
            }
            Some(EquipNotify::TemplatePicked(value)) => {
                self.template_pick = Some(value);
                return None;
            }
            Some(EquipNotify::DockedUse { bag, slot }) => {
                let item = u8::try_from(bag)
                    .ok()
                    .and_then(|b| self.storage_item(b, slot));
                let page = self.equip.as_ref().and_then(|e| e.docked_page(tree));
                if let (Some(item), Some(page)) = (item, page)
                    && !self.take_double_click(item)
                {
                    self.use_item(tree, page, slot, item);
                }
                return None;
            }
            // A click, for the world's Ctrl+click move.
            Some(EquipNotify::DockedClick { bag, slot }) => {
                let item = u8::try_from(bag)
                    .ok()
                    .and_then(|b| self.storage_item(b, slot));
                self.choose_item(tree, forms, item);
                self.clicks.extend(item);
                return None;
            }
        };
        // The storage window: tabs, moves within a pane, drags out of it.
        let pane_before = self.open_storage_pane();
        let n = match self.storage.as_mut().map(|s| s.notify(tree, n)) {
            Some(StorageNotify::Pass(n)) => n,
            None => n,
            Some(StorageNotify::Consumed) => {
                if self.open_storage_pane() != pane_before {
                    self.keep_storage_pane();
                }
                self.refresh_storage(tree);
                return None;
            }
            // A click, for the world's Ctrl+click move.
            Some(StorageNotify::Click { pane, slot }) => {
                let item = self.storage_item(pane, slot);
                self.choose_item(tree, forms, item);
                self.clicks.extend(item);
                return None;
            }
            Some(StorageNotify::Move { pane, slot, to }) => {
                // The unclaimed items are only taken out.
                if let Some(item) = self.storage_item(pane, slot)
                    && self.storage_shown()
                {
                    self.drop_in_storage(tree, item, to);
                }
                return None;
            }
            Some(StorageNotify::DropElsewhere { pane, slot, point }) => {
                if let Some(item) = self.storage_item(pane, slot) {
                    self.drop_item(tree, forms, item, point);
                }
                return None;
            }
            Some(StorageNotify::Deposit) => {
                self.gold_prompt(tree, forms, Transfer::Deposit);
                return None;
            }
            Some(StorageNotify::Withdraw) => {
                self.gold_prompt(tree, forms, Transfer::Withdraw);
                return None;
            }
            Some(StorageNotify::DepositMaterials) => {
                let orders = self.material_deposits();
                tracing::info!(orders = orders.len(), "materials deposited (CtoS 114)");
                self.push_orders(orders);
                return None;
            }
        };
        // No bags window: not the inventory's (it must not swallow every
        // notify, the logout dialog's and the chat's among them).
        let Some(window) = self.window.as_ref() else {
            return Some(n);
        };
        match window.notify(tree, n) {
            InventoryNotify::Pass(n) => Some(n),
            InventoryNotify::Consumed => None,
            InventoryNotify::DropElsewhere { bag, slot, point } => {
                if let Some(item) = self.item_at(bag, slot) {
                    self.drop_item(tree, forms, item, point);
                }
                None
            }
            // No menu where its instance switch is off.
            InventoryNotify::SlotMenu { .. } if !self.slot_menu_here() => None,
            InventoryNotify::SlotMenu { bag, slot, at } => {
                let item = self
                    .pages
                    .get(bag)
                    .and_then(|&b| self.store.bag_items(b))
                    .and_then(|items| items.get(slot).copied().flatten());
                let kind = item
                    .and_then(|i| self.store.item(i))
                    .map_or(tools::Kind::Other, tools::kind);
                let features = self.features;
                let rows: Vec<(StringKey, MenuRow)> = match kind {
                    tools::Kind::IdentificationKit if features.identify_all => IDENTIFY_MENU
                        .iter()
                        .map(|&(t, f)| (eden(t, None), MenuRow::Identify(f)))
                        .collect(),
                    tools::Kind::SalvageKit
                    | tools::Kind::ExpertSalvageKit
                    | tools::Kind::PerfectSalvageKit
                        if features.salvage_all =>
                    {
                        SALVAGE_MENU
                            .iter()
                            .map(|&(t, f)| (eden(t, None), MenuRow::SalvageAsk(f)))
                            .collect()
                    }
                    _ => Vec::new(),
                };
                if let Some(item) = item {
                    let mut rows = rows;
                    self.item_menu_rows(item, &mut rows);
                    if !rows.is_empty() {
                        self.show_menu(tree, item, bag, at, rows);
                    }
                }
                None
            }
            InventoryNotify::Use { bag, slot } => {
                let page = window.pages().get(bag).copied();
                if let (Some(item), Some(page)) = (self.item_at(bag, slot), page)
                    && !self.take_double_click(item)
                {
                    self.use_item(tree, page, slot, item);
                }
                None
            }
            // A click, for the world's Ctrl+click move.
            InventoryNotify::Click { bag, slot } => {
                self.clicks.extend(self.item_at(bag, slot));
                None
            }
            InventoryNotify::Destroy { bag, slot } => {
                if let Some(item) = self.item_at(bag, slot) {
                    self.ask_destroy(tree, item);
                }
                None
            }
            InventoryNotify::Move {
                bag,
                slot,
                to_bag,
                to_slot,
            } => {
                // A move onto itself does nothing.
                // A dye dropped on an item opens the Dye dialog (`dye`).
                if let Some(item) = self.item_at(bag, slot)
                    && (bag, slot) != (to_bag, to_slot)
                {
                    let target = self.item_at(to_bag, to_slot);
                    if !self.dye_drop(tree, forms, item, target)
                        && let Some(&bag) = self.pages.get(to_bag)
                    {
                        self.drop_in_bag(tree, item, bag, Some(to_slot));
                    }
                }
                None
            }
            InventoryNotify::MenuPicked(row) => {
                let menu = self.menu.take()?;
                match menu.rows.get(row).cloned() {
                    Some(MenuRow::Identify(filter)) => {
                        self.job = Some(Job::Identify(IdentifyAll::new(
                            menu.item,
                            filter,
                            self.features.identify_greens,
                        )));
                    }
                    Some(MenuRow::SalvageAsk(filter)) => {
                        self.ask_salvage(tree, menu.item, filter);
                    }
                    Some(MenuRow::Sort) => {
                        self.job = Some(Job::Sort(SortJob::new(self.features.sort_pack)));
                    }
                    Some(MenuRow::MerchantToggle(model)) => {
                        self.merchant_hidden.0.toggle(model);
                        self.merchant_hidden.1 = true;
                    }
                    Some(MenuRow::Wiki) => self.wiki.0 = Some((menu.item, false)),
                    Some(MenuRow::MarketSearch) => self.wiki.0 = Some((menu.item, true)),
                    Some(MenuRow::SellOnMarket) => self.market_sell.add(menu.item),
                    None => {}
                }
                None
            }
        }
    }
}
