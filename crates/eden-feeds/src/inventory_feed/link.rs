//! What the item messages change.

use eden_client::agent_text::names;
use eden_client::inventory::trade::TradeEvent;
use eden_client::inventory::{BagId, HighDetail, InventoryUpdate, ItemData};
use eden_client::ui_forms::UiForms;
use eden_link::game::ItemMessage;
use eden_ui::game::Tree;
use eden_ui::game::inventory::storage::StorageWindow;
use eden_ui::game::inventory::trade::{TradeNames, TradeWindow};

use super::storage_window::INTERACT_STORAGE;
use super::{InventoryHost, MAX_PCON_NAMES, MAX_SET_REMOVALS, mobile};

/// One link message as the store's input; `None` for any message this
/// build of the link adds.
#[allow(
    clippy::too_many_lines,
    clippy::match_same_arms,
    clippy::arithmetic_side_effects,
    reason = "one arm per item message, each documented; a u32 amount negated in i64"
)]
pub fn update(message: &ItemMessage) -> Option<InventoryUpdate> {
    // `351`/`354` free the old item first (`DetailReset`).
    let detail = |lo: &eden_link::game::ItemDetailLow, high: Option<HighDetail>, reset: bool| {
        let (item, formula, salvageable) = (lo.item, lo.formula, lo.salvageable);
        let data = ItemData {
            file_id: lo.file_id,
            item_type: lo.item_type,
            material: lo.material,
            color: lo.field_22,
            value: lo.value,
            flags: lo.flags,
        };
        if reset {
            InventoryUpdate::DetailReset {
                item,
                data,
                formula,
                salvageable,
                high,
            }
        } else {
            InventoryUpdate::Detail {
                item,
                data,
                formula,
                salvageable,
                high,
            }
        }
    };
    let high_of = |hi: &eden_link::game::ItemDetailHigh| HighDetail {
        model_id: hi.field_28,
        count: u16::try_from(hi.field_2c & u32::from(u16::MAX)).unwrap_or(u16::MAX),
        name: names::wire_name(&hi.name),
        codes: hi.codes.clone(),
    };
    Some(match message {
        &ItemMessage::Count { item, quantity } => InventoryUpdate::Count { item, quantity },
        &ItemMessage::Place {
            inventory,
            item,
            bag_id,
            slot,
            ..
        } => InventoryUpdate::Place {
            inventory,
            item,
            bag: BagId(bag_id),
            slot,
        },
        &ItemMessage::AddBag {
            inventory,
            bag_type,
            index,
            bag_id,
            slots,
            item,
        } => InventoryUpdate::AddBag {
            inventory,
            bag_type,
            index,
            bag: BagId(bag_id),
            slots,
            item,
        },
        &ItemMessage::Gold {
            inventory,
            account,
            add,
            amount,
        } => InventoryUpdate::Gold {
            inventory,
            account,
            delta: if add {
                i64::from(amount)
            } else {
                -i64::from(amount)
            },
        },
        &ItemMessage::Create { inventory, kind } => InventoryUpdate::Create { inventory, kind },
        // `322` and `325` both destroy the inventory.
        &ItemMessage::Destroy { inventory } | &ItemMessage::Clean { inventory } => {
            InventoryUpdate::Destroy { inventory }
        }
        &ItemMessage::Compact { inventory, bag_id } => InventoryUpdate::Compact {
            inventory,
            bag: BagId(bag_id),
        },
        &ItemMessage::EquipBag {
            inventory,
            slot,
            bag_id,
            slots,
            item,
        } => InventoryUpdate::BagEquipped {
            inventory,
            slot,
            bag: BagId(bag_id),
            slots,
            item,
        },
        &ItemMessage::MoveBag {
            inventory,
            from,
            to,
        } => InventoryUpdate::BagMoved {
            inventory,
            from,
            to,
        },
        &ItemMessage::UnequipBag {
            inventory,
            item,
            bag_id,
            slot,
        } => InventoryUpdate::BagUnequipped {
            inventory,
            item,
            bag: BagId(bag_id),
            slot,
        },
        &ItemMessage::GrowBag {
            inventory,
            bag_id,
            slots,
        } => InventoryUpdate::GrowBag {
            inventory,
            bag: BagId(bag_id),
            slots,
        },
        &ItemMessage::Remove { inventory, item } => InventoryUpdate::Remove { inventory, item },
        &ItemMessage::RemoveBag { inventory, bag_id } => InventoryUpdate::RemoveBag {
            inventory,
            bag: BagId(bag_id),
        },
        &ItemMessage::Swap { inventory, a, b } => InventoryUpdate::Swap { inventory, a, b },
        &ItemMessage::SalvageBegin { item, .. } => InventoryUpdate::SalvageOpen { item },
        // The account-storage interaction.
        &ItemMessage::InteractUi { kind, flags, .. } if kind == INTERACT_STORAGE => {
            InventoryUpdate::StorageOpen { flags }
        }
        ItemMessage::InteractUi { .. } => return None,
        &ItemMessage::Profession { item, profession } => {
            InventoryUpdate::Profession { item, profession }
        }
        // The merchant filters' `customized`.
        ItemMessage::ItemCustomize { item, .. } => InventoryUpdate::Customize { item: *item },
        &ItemMessage::Trade(trade) => InventoryUpdate::Trade(trade),
        &ItemMessage::StatVis { value, mask } => InventoryUpdate::StatVis { value, mask },
        &ItemMessage::HeroActivate {
            hero,
            agent,
            inventory,
            ..
        } => InventoryUpdate::HeroActivate {
            agent,
            hero,
            inventory,
        },
        &ItemMessage::HeroDeactivate { agent } => InventoryUpdate::HeroDeactivate { agent },
        ItemMessage::SalvageCancel | ItemMessage::SalvageEnd | ItemMessage::SalvageMaterial => {
            InventoryUpdate::SalvageClosed
        }
        ItemMessage::DetailLow(lo) => detail(lo, None, false),
        ItemMessage::DetailLowReset(lo) => detail(lo, None, true),
        ItemMessage::DetailHigh { item, high: hi } => InventoryUpdate::DetailHigh {
            item: *item,
            high: high_of(hi),
        },
        ItemMessage::DetailAll(lo, hi) => detail(lo, Some(high_of(hi)), false),
        ItemMessage::DetailAllReset(lo, hi) => detail(lo, Some(high_of(hi)), true),
        _ => return None,
    })
}

impl InventoryHost {
    /// Takes the messages into the store; an open window follows.
    #[allow(clippy::needless_pass_by_value, reason = "the frame's drained batch")]
    #[allow(
        clippy::too_many_lines,
        reason = "one pass over the item feed's messages"
    )]
    pub fn pump(&mut self, tree: &mut Tree, forms: Option<&UiForms>, messages: Vec<ItemMessage>) {
        let mut changed = false;
        // The `PvP` equipment window's filters and spec (`pvp`).
        self.pvp.pump(tree, &messages);
        // `309`: the item must exist.
        for m in &messages {
            if let &ItemMessage::Assign {
                item,
                owner,
                seconds_bits,
            } = m
            {
                if self.store.item(item).is_some() {
                    self.ground
                        .assign(item, owner, f32::from_bits(seconds_bits));
                } else {
                    tracing::warn!(item, "StoC 309 for an unknown item, ignored");
                }
            }
            // A detail of an assigned item (`350`/`351`/`353`/`354`) ends its
            // reservation.
            if let ItemMessage::DetailLow(lo)
            | ItemMessage::DetailLowReset(lo)
            | ItemMessage::DetailAll(lo, _)
            | ItemMessage::DetailAllReset(lo, _) = m
            {
                self.ground.detail_reported(lo.item);
            }
            if let &ItemMessage::Pickup { item, agent } = m {
                self.ground.picked_up(item);
                // The player's own pickup sounds
                // (`eden_client::pickup_sound`).
                if self.posse.first().copied() == Some(u32::from(agent)) {
                    let kind = self.store.item(item).map(|i| i.data.item_type);
                    self.pickup_sounds
                        .push(eden_client::pickup_sound::file(kind));
                    tracing::info!(item, "StoC 345: the player's pickup (its sound queued)");
                }
            }
        }
        for u in messages.iter().filter_map(update) {
            // A swap into a storage bag takes the item out of
            // the weapon sets, asked before the swap moves it.
            if let &InventoryUpdate::Swap { a, b, .. } = &u {
                let removed = self.store.swap_set_removals(a, b);
                if self.set_removals.len().saturating_add(removed.len()) <= MAX_SET_REMOVALS {
                    self.set_removals.extend(removed);
                }
            }
            // A refiller's item: its name for the pcon list, its model
            // file for the Pcons window.
            let seen = match &u {
                InventoryUpdate::Detail {
                    data,
                    high: Some(h),
                    ..
                }
                | InventoryUpdate::DetailReset {
                    data,
                    high: Some(h),
                    ..
                } => Some((h, data.file_id)),
                InventoryUpdate::DetailHigh { item, high } => {
                    Some((high, self.store.item(*item).map_or(0, |i| i.data.file_id)))
                }
                _ => None,
            };
            if let Some((h, file)) = seen
                && eden_client::pcons::live_names::refiller_of_model(h.model_id).is_some()
                && self.pcon_names.len() < MAX_PCON_NAMES
            {
                let file = file & eden_client::inventory::FILE_ID_MASK;
                self.pcon_names.push((h.model_id, h.name.clone(), file));
            }
            changed |= self.store.apply(u);
        }
        // `349 PvpItemReady {new, old}`: equal and non-zero → nothing freed;
        // else a non-zero
        // `old` leaves its inventory (it is removed, then freed).
        for m in &messages {
            if let &ItemMessage::PvpItemReady { item, old } = m
                && old != 0
                && item != old
                && let Some(inventory) = self.store.inventory_of(old)
            {
                changed |= self.store.apply(InventoryUpdate::Remove {
                    inventory,
                    item: old,
                });
            }
        }
        if !changed {
            return;
        }
        self.follow_split_prompts(tree);
        // The trade session's notifications (the trade state → the window).
        for event in self.store.trade_mut().take_events() {
            match event {
                TradeEvent::Opened { incoming, .. } => {
                    self.close_trade(tree);
                    self.trade = forms.and_then(|f| {
                        if incoming {
                            TradeWindow::open_prompt(tree, f, &TradeNames::default())
                        } else {
                            TradeWindow::open(tree, f, &self.trade_view())
                        }
                    });
                }
                TradeEvent::Closed | TradeEvent::Executed => {
                    // The executed trade's chat lines, before the window (and
                    // the name) go.
                    if let Some((mine, theirs)) = self.store.trade_mut().take_executed()
                        && let Some(names) = self.partner_names.as_ref()
                    {
                        let store = &self.store;
                        let item = |id: u32| store.item(id).cloned();
                        self.trade_lines
                            .extend(eden_client::inventory::trade::executed_lines(
                                &names.coded,
                                &mine,
                                &theirs,
                                &item,
                            ));
                    }
                    self.close_trade(tree);
                    self.ground.trade_closed();
                }
                _ => {}
            }
        }
        self.refresh_trade(tree);
        // The account-storage interaction: destroy, then show afresh.
        if self.store.take_storage_open() && self.storage_allowed() {
            if tree.is_mobile() {
                self.open_side(tree, forms, mobile::Side::Storage);
            } else {
                if let Some(s) = self.storage.take() {
                    s.close(tree);
                }
                self.storage = Some(StorageWindow::open(tree, &self.storage_view()));
                self.show_kept_pane(tree);
            }
        } else {
            self.refresh_storage(tree);
        }
        if self.window.is_some() {
            let view = self.view();
            if let Some(w) = self.window.as_mut() {
                w.update(tree, &view);
            }
        }
        self.refresh_equip(tree, forms);
        self.refresh_dye(tree);
    }
}
