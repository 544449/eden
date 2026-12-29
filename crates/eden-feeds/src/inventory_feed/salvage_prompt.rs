//! The host of GWToolbox's "Salvage All?" prompt
//! (`eden_ui::game::salvage_all`): a kit's Salvage All (the slot menu's rows
//! or the kit's Ctrl+click) lists the items it would take, the ticked ones
//! become the job, and the prompt shows "Salvaging items..." until the job
//! ends or its Cancel stops it.

use eden_client::inventory::naming;
use eden_client::inventory::tools::{self, SalvageAll, SalvageFilter};
use eden_client::inventory::{BagSlot, ItemOrder};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::salvage_all::{SalvageAllItem, SalvageAllNotify, SalvageAllPrompt};
use eden_ui::game::{Notify, Tree};

use super::{InventoryHost, Job};

/// The open prompt and what it is about.
#[derive(Debug, Default)]
pub(super) struct PromptState {
    /// The prompt and the kit.
    open: Option<(SalvageAllPrompt, u32)>,
    /// Whether its names were composed.
    named: bool,
    /// A shot's running prompt, kept without a job.
    shot: bool,
    /// The composed names' wire handles (released on close).
    wires: Vec<WireHandle>,
}

impl InventoryHost {
    /// Salvage All with `kit` over `filter`'s items: the prompt over them
    /// (`FetchPotentialItems`, then the popup), none when there are none.
    pub fn ask_salvage(&mut self, tree: &mut Tree, kit: u32, filter: SalvageFilter) {
        let ids = tools::salvage_candidates(
            &self.store,
            filter,
            self.features.salvage_bags,
            self.features.salvage_rules,
        );
        if ids.is_empty() {
            return;
        }
        let items: Vec<SalvageAllItem> = ids
            .into_iter()
            .map(|item| SalvageAllItem {
                item,
                bag: self.carried_bag(item),
                name: None,
            })
            .collect();
        self.close_salvage_prompt(tree);
        let prompt = SalvageAllPrompt::open(tree, &items);
        self.storage_click.salvage.open = Some((prompt, kit));
    }

    /// The carried bag (0 backpack .. 3 bag 2) holding `item`.
    fn carried_bag(&self, item: u32) -> usize {
        (0u8..=3)
            .find(|&b| {
                self.store
                    .bag_items(BagSlot(b))
                    .is_some_and(|items| items.contains(&Some(item)))
            })
            .map_or(0, usize::from)
    }

    /// The prompt's names and descriptions, composed once (the string
    /// service is the frame's).
    pub(super) fn name_salvage_prompt(&mut self, tree: &mut Tree, service: &mut StringService) {
        let state = &mut self.storage_click.salvage;
        if state.named {
            return;
        }
        let Some((prompt, _)) = state.open.as_ref() else {
            return;
        };
        state.named = true;
        for (item, check, _) in prompt.rows() {
            let Some(it) = self.store.item(item) else {
                continue;
            };
            let Some(name) = naming::coded_name(it, naming::flag::COLOUR, 0) else {
                continue;
            };
            let name = service.submit_wire(name);
            state.wires.push(name);
            let tip = naming::tip_description(it).map(|d| {
                let h = service.submit_wire(d);
                state.wires.push(h);
                StringKey::Wire(h)
            });
            SalvageAllPrompt::set_name(tree, check, StringKey::Wire(name), tip);
        }
    }

    /// Closes the prompt; its names go back to the service.
    pub(super) fn close_salvage_prompt(&mut self, tree: &mut Tree) {
        let state = &mut self.storage_click.salvage;
        if let Some((prompt, _)) = state.open.take() {
            prompt.close(tree);
        }
        state.named = false;
        self.stale_wires.append(&mut state.wires);
    }

    /// The prompt's notifies: `true` when it took `n`.
    pub(super) fn salvage_prompt_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some((prompt, kit)) = self.storage_click.salvage.open.as_ref() else {
            return false;
        };
        let kit = *kit;
        let running = prompt.running();
        match prompt.notify(tree, n) {
            SalvageAllNotify::Pass(_) => return false,
            SalvageAllNotify::Consumed => {}
            SalvageAllNotify::Wiki(item) => self.wiki.0 = Some((item, false)),
            SalvageAllNotify::Ok(items) => {
                self.close_salvage_prompt(tree);
                self.job = Some(Job::Salvage(SalvageAll::new(kit, items)));
                let prompt = SalvageAllPrompt::open_running(tree);
                self.storage_click.salvage.open = Some((prompt, kit));
            }
            SalvageAllNotify::Cancel => {
                // `CancelSalvage`: a running job stops, its session closed.
                if running && matches!(self.job, Some(Job::Salvage(_))) {
                    self.commands.push(ItemOrder::SalvageCancel);
                    self.job = None;
                }
                self.close_salvage_prompt(tree);
            }
        }
        true
    }

    /// The running prompt closes once the job ends (`!is_salvaging_all`).
    pub(super) fn sync_salvage_prompt(&mut self, tree: &mut Tree) {
        let running = self
            .storage_click
            .salvage
            .open
            .as_ref()
            .is_some_and(|(p, _)| p.running());
        if running && !self.storage_click.salvage.shot && !matches!(self.job, Some(Job::Salvage(_)))
        {
            self.close_salvage_prompt(tree);
        }
    }
}

/// The shot's items per carried bag (**invented**).
const SHOT_PER_BAG: usize = 3;
/// The shot's rarities (item flags: none, purple, gold), in turn.
const SHOT_RARITY: [u32; 3] = [0, 0x40_0000, 0x2_0000];

impl InventoryHost {
    /// A shot page's prompt names (a shot runs no world frame).
    pub fn name_salvage_shot(&mut self, tree: &mut Tree, service: &mut StringService) {
        self.name_salvage_prompt(tree, service);
    }

    /// Closes a shot page's prompt.
    pub fn close_salvage_shot(&mut self, tree: &mut Tree) {
        self.close_salvage_prompt(tree);
        self.storage_click.salvage.shot = false;
    }

    /// The `salvage_all` shot pages (**invented**): the demo inventory with
    /// a few of each carried bag's items named (professions' names
    /// standing in) and coloured by rarity, the prompt over them; `running`
    /// the "Salvaging items..." form.
    pub fn open_salvage_shot(&mut self, tree: &mut Tree, running: bool) {
        use eden_client::inventory::tools::{flag, item_type};
        use eden_client::inventory::{HighDetail, InventoryUpdate, ItemData};
        if running {
            let prompt = SalvageAllPrompt::open_running(tree);
            self.storage_click.salvage.open = Some((prompt, 0));
            self.storage_click.salvage.shot = true;
            return;
        }
        self.fill_demo(tree, None);
        let mut items = Vec::new();
        for bag in 0u8..=3 {
            let ids: Vec<u32> = self
                .store
                .bag_items(BagSlot(bag))
                .map_or_default(|s| s.iter().flatten().copied().take(SHOT_PER_BAG).collect());
            items.extend(ids.into_iter().map(|id| (id, usize::from(bag))));
        }
        for (n, &(item, _)) in items.iter().enumerate() {
            let profession =
                u8::try_from(n.checked_rem(10).unwrap_or(0).saturating_add(1)).unwrap_or(1);
            let name = eden_client::profession_string_id(profession)
                .and_then(|id| eden_client::guild_window::coded_wire(id, &[]));
            self.store.apply(InventoryUpdate::Detail {
                item,
                data: ItemData {
                    item_type: item_type::SWORD,
                    flags: flag::IDENTIFIED
                        | n.checked_rem(SHOT_RARITY.len())
                            .and_then(|k| SHOT_RARITY.get(k))
                            .copied()
                            .unwrap_or(0),
                    value: 35,
                    ..ItemData::default()
                },
                formula: 1,
                salvageable: 0,
                high: Some(HighDetail {
                    model_id: 0,
                    count: 1,
                    name,
                    codes: Vec::new(),
                }),
            });
        }
        let items: Vec<SalvageAllItem> = items
            .into_iter()
            .map(|(item, bag)| SalvageAllItem {
                item,
                bag,
                name: None,
            })
            .collect();
        self.close_salvage_prompt(tree);
        let prompt = SalvageAllPrompt::open(tree, &items);
        self.storage_click.salvage.open = Some((prompt, 0));
    }
}

#[cfg(any(test, feature = "test-support"))]
impl InventoryHost {
    /// The open prompt (tests).
    pub fn salvage_prompt(&self) -> Option<&SalvageAllPrompt> {
        self.storage_click.salvage.open.as_ref().map(|(p, _)| p)
    }

    /// The item whose wiki page is asked for (tests).
    pub fn take_wiki(&mut self) -> Option<u32> {
        self.wiki.0.take().map(|(item, _)| item)
    }
}
