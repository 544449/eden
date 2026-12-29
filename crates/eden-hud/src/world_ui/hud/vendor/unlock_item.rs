//! The Priest of Balthazar's item unlock page
//! (`eden_client::vendor::unlock_item`, `eden_ui::game::vendor::unlock_item`),
//! a page of the unlock window. `195 ServiceBasic {15}` makes it; `132
//! ItemList` / `133 ItemListFinalize {15}` fill it (the items' details came
//! before on the item feed); a type button sends `CtoS 59 InteractResponse`,
//! Unlock `CtoS 77` (**real sends**, one tracing line each); `204` / `198`
//! for service 15 answer an Unlock.
//!
//! Eden-original glue; the rules are `eden_client::vendor::unlock_item`'s.

use eden_feeds::wire_release::release_all;
use std::collections::{BTreeMap, BTreeSet};

use eden_client::inventory::Item;
use eden_client::inventory::naming::{self, ItemTables};
use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_client::vendor::unlock_item::{self as rules, ItemFacts, UnlockItemPage};
use eden_client::vendor::unlock_skill::{self as us, FeatureTable};
use eden_client::vendor::{self, TransactCommand};
use eden_ui::game::vendor::unlock_item::{
    ItemDetailView, ItemGroupView, ItemRowView, UnlockItemNotify, UnlockItemView,
};
use eden_ui::game::vendor::unlock_skill::CostView;

use eden_feeds::inventory_feed::InventoryHost;

/// The page, its strings and its orders.
#[derive(Debug, Default)]
pub(super) struct UnlockItemHost {
    page: Option<UnlockItemPage>,
    /// The groups opened or closed against their default ([`rules::group_open`]).
    toggled: BTreeSet<u8>,
    /// The rows' names, by item and name flags.
    names: BTreeMap<(u32, u32), StringKey>,
    /// The detail's description: its item and handle.
    desc: Option<(u32, Option<WireHandle>)>,
    /// The listed items as the last view showed them (a notify reads them).
    seen: BTreeMap<u32, Item>,
    /// The item an Unlock was sent for, while it stays selected.
    bought: Option<u32>,
    /// A row the page selected itself, for the window to scroll to.
    reveal: Option<u32>,
    /// Handles to release at the next view (a drop has no string service).
    stale: Vec<WireHandle>,
    orders: Vec<TransactCommand>,
    sounds: Vec<u32>,
    pending_error: Option<u32>,
}

/// What the page reads of `item`.
fn facts_of(item: &Item) -> ItemFacts {
    let codes = item.high.as_ref().map_or(&[][..], |h| h.codes.as_slice());
    ItemFacts {
        item_type: item.data.item_type,
        cost: rules::reward_cost(codes),
        cost_type: rules::cost_type(item.data.item_type, codes),
    }
}

/// The group `item` lists under.
fn group_of(item: &Item) -> u8 {
    let codes = item.high.as_ref().map_or(&[][..], |h| h.codes.as_slice());
    rules::group_of(item.data.item_type, codes, item.profession)
}

/// A row's icon.
const fn icon_of(item: &Item) -> (u32, ItemDye) {
    (
        item.data.file_id,
        ItemDye {
            flags: item.data.flags,
            color: item.data.color,
            material: item.data.material,
        },
    )
}

impl UnlockItemHost {
    /// `195 ServiceBasic {15}`: the page, once per dialog.
    pub(super) fn offer(&mut self) {
        if self.page.is_none() {
            tracing::info!("item unlock page (StoC 195, service 15)");
            self.page = Some(UnlockItemPage::new());
        }
    }

    /// Whether the page exists.
    pub(super) const fn has_page(&self) -> bool {
        self.page.is_some()
    }

    /// The page goes (a new dialog, a merchant, world input).
    pub(super) fn reset(&mut self) {
        self.page = None;
        self.toggled.clear();
        self.seen.clear();
        self.bought = None;
        self.reveal = None;
        self.stale.extend(
            std::mem::take(&mut self.names)
                .into_values()
                .filter_map(|k| match k {
                    StringKey::Wire(h) => Some(h),
                    _ => None,
                }),
        );
        if let Some((_, Some(h))) = self.desc.take() {
            self.stale.push(h);
        }
        self.pending_error = None;
    }

    /// `132 ItemList`.
    pub(super) fn gather(&mut self, ids: &[u32]) {
        if let Some(p) = self.page.as_mut() {
            p.gather(ids);
        }
    }

    /// `133 ItemListFinalize {transaction}`; `true` when the list changed.
    pub(super) fn finalize(&mut self, transaction: u8) -> bool {
        let done = self.page.as_mut().is_some_and(|p| p.finalize(transaction));
        if done {
            tracing::info!(
                items = self.page.as_ref().map_or(0, |p| p.items().len()),
                "StoC 133 ItemListFinalize (service 15)"
            );
        }
        done
    }

    /// `206 ServiceUnlockUpdate {old, new}`: a listed rune's next rarity (or
    /// the same one, unlocked) takes its row; `true` when the list changed.
    pub(super) fn replace(&mut self, old: u32, new: u32) -> bool {
        let done = self.page.as_mut().is_some_and(|p| p.replace(old, new));
        if done {
            tracing::info!(old, new, "item unlock: StoC 206 ServiceUnlockUpdate");
            if self.bought == Some(old) {
                self.bought = (new != 0).then_some(new);
            }
        }
        done
    }

    /// Whether a listed item changed since the last view: the client's row
    /// refreshes itself on its item's change. An unlocked one arrives with the
    /// cost 0, or as the rune's next rarity.
    pub(super) fn items_changed(&self, inventory: &InventoryHost) -> bool {
        self.page.as_ref().is_some_and(|p| {
            p.items()
                .iter()
                .any(|id| inventory.item(*id) != self.seen.get(id))
        })
    }

    /// The row the page selected itself since the last call.
    pub(super) const fn take_reveal(&mut self) -> Option<u32> {
        self.reveal.take()
    }

    /// Once the bought item, still selected, is unlocked, the next locked one
    /// of the open groups is selected; one that became the next rarity keeps
    /// the selection.
    fn advance(&mut self, inventory: &InventoryHost, primary: Option<u8>) {
        let Some(page) = self.page.as_mut() else {
            return;
        };
        let Some(id) = self.bought else {
            return;
        };
        if !inventory
            .item(id)
            .is_some_and(|i| i.high.is_some() && facts_of(i).cost == 0)
        {
            return;
        }
        self.bought = None;
        let mut rows: Vec<(u8, u32, bool)> = page
            .items()
            .iter()
            .filter_map(|&id| {
                let item = inventory.item(id)?;
                let group = group_of(item);
                let open = rules::group_open(group, primary) != self.toggled.contains(&group);
                open.then(|| (group, id, facts_of(item).cost != 0))
            })
            .collect();
        rows.sort_by_key(|r| r.0);
        if let Some(next) = us::next_locked(rows.into_iter().map(|(_, id, l)| (id, l)), id) {
            page.select(next);
            self.reveal = Some(next);
        }
    }

    fn selected_facts(&self) -> Option<ItemFacts> {
        let id = self.page.as_ref()?.selected()?;
        self.seen.get(&id).map(facts_of)
    }

    /// `204` for service 15: the sound, while an Unlock waits.
    pub(super) fn on_success(&mut self) -> bool {
        let Some(sound) = self
            .page
            .as_mut()
            .and_then(|p| p.on_success(rules::SERVICE))
        else {
            return false;
        };
        tracing::info!("item unlock: StoC 204 ServiceSuccess");
        self.sounds.push(sound);
        true
    }

    /// `198` for service 15: the box, while an Unlock waits.
    pub(super) fn on_error(&mut self, error: u32) -> bool {
        let Some(text) = self
            .page
            .as_mut()
            .and_then(|p| p.on_error(rules::SERVICE, error))
        else {
            return false;
        };
        tracing::warn!(error, "item unlock: StoC 198 ServiceError");
        self.bought = None;
        self.pending_error = Some(text);
        true
    }

    /// The sounds and the error box for the window.
    pub(super) fn take_feedback(&mut self) -> (Vec<u32>, Option<u32>) {
        (std::mem::take(&mut self.sounds), self.pending_error.take())
    }

    /// The Unlock orders since the last call.
    pub(super) fn take_orders(&mut self) -> Vec<TransactCommand> {
        std::mem::take(&mut self.orders)
    }

    /// A notify of the page: a type's `InteractResponse` option to send.
    pub(super) fn notify(
        &mut self,
        n: UnlockItemNotify,
        balance: u32,
        features: &FeatureTable,
    ) -> Option<u32> {
        let facts = self.selected_facts();
        let page = self.page.as_mut()?;
        match n {
            UnlockItemNotify::Type(t) => {
                if t == page.item_type() && !page.items().is_empty() {
                    return None;
                }
                self.toggled.clear();
                return Some(page.check_type(t));
            }
            UnlockItemNotify::Row(item) => {
                page.select(item);
                self.bought = None;
            }
            UnlockItemNotify::ToggleGroup(g) => {
                if !self.toggled.remove(&g) {
                    self.toggled.insert(g);
                }
            }
            UnlockItemNotify::Buy => {
                if let Some(item) = page.buy(facts, balance, |u| features.uses(u)) {
                    tracing::info!(item, "item unlock: CtoS 77 OrderTransact sent (unlock)");
                    self.orders.push(TransactCommand::UnlockItem { item });
                    self.bought = Some(item);
                }
            }
            UnlockItemNotify::Consumed => {}
        }
        None
    }

    /// Forgets what the last view showed; a changed item's name and
    /// description go with it, so the next view composes them again.
    fn forget_changed(&mut self, service: &mut StringService, inventory: &InventoryHost) {
        for (&id, old) in &self.seen {
            let now = inventory.item(id);
            if now == Some(old) {
                continue;
            }
            tracing::info!(
                item = id,
                cost = ?now.map(|i| facts_of(i).cost),
                was = facts_of(old).cost,
                "item unlock: a listed item changed"
            );
            let desc = self.desc.take_if(|d| d.0 == id).and_then(|d| d.1);
            let names = self.names.extract_if(.., |k, _| k.0 == id);
            let wires = names.filter_map(|(_, k)| match k {
                StringKey::Wire(h) => Some(h),
                _ => None,
            });
            release_all(service, wires.chain(desc));
        }
        self.seen.clear();
    }

    /// The page's view: rows named and grouped, the selection's detail and
    /// cost, Unlock.
    #[allow(
        clippy::too_many_arguments,
        reason = "the page's inputs, one projection"
    )]
    pub(super) fn view(
        &mut self,
        service: &mut StringService,
        inventory: &InventoryHost,
        tables: &dyn ItemTables,
        balance: u32,
        features: &FeatureTable,
        primary: Option<u8>,
    ) -> Option<UnlockItemView> {
        release_all(service, self.stale.drain(..));
        self.advance(inventory, primary);
        self.forget_changed(service, inventory);
        let page = self.page.as_ref()?;
        let selected = page.selected();
        let mut groups: BTreeMap<u8, Vec<ItemRowView>> = BTreeMap::new();
        for &id in page.items() {
            let Some(item) = inventory.item(id) else {
                continue;
            };
            self.seen.insert(id, item.clone());
            let codes = item.high.as_ref().map_or(&[][..], |h| h.codes.as_slice());
            let flags = rules::name_flags(rules::reward_cost(codes));
            let name = *self.names.entry((id, flags)).or_insert_with(|| {
                naming::coded_name(item, flags, 0).map_or(StringKey::Id(0), |w| {
                    StringKey::Wire(service.submit_wire(w))
                })
            });
            groups.entry(group_of(item)).or_default().push(ItemRowView {
                item: id,
                name,
                icon: Some(icon_of(item)),
                unlocked: rules::reward_cost(codes) == 0,
                selected: selected == Some(id),
            });
        }
        let groups = groups
            .into_iter()
            .map(|(key, rows)| ItemGroupView {
                key,
                heading: StringKey::Id(rules::group_name(key)),
                open: rules::group_open(key, primary) != self.toggled.contains(&key),
                rows,
            })
            .collect();
        // The detail's description: a new selection's composed, the last
        // one's released.
        if self.desc.map(|(id, _)| id) != selected {
            if let Some((_, Some(h))) = self.desc.take() {
                service.release(h);
            }
            self.desc = selected.map(|id| {
                let handle = inventory
                    .item(id)
                    .and_then(|it| naming::coded_description(it, vendor::NAME_FLAGS, 0, 0, tables))
                    .map(|w| service.submit_wire(w));
                (id, handle)
            });
        }
        let chosen = selected.and_then(|id| inventory.item(id).map(|it| (id, it)));
        let detail = chosen.map(|(id, it)| ItemDetailView {
            name: self
                .names
                .get(&(id, rules::name_flags(facts_of(it).cost)))
                .copied()
                .unwrap_or(StringKey::Id(0)),
            icon: Some(icon_of(it)),
            unlocked: facts_of(it).cost == 0,
            desc: self.desc.and_then(|(_, h)| h).map(StringKey::Wire),
        });
        let facts = chosen.map(|(_, it)| facts_of(it));
        let uses = |u| features.uses(u);
        // The cost shows for a priced row.
        let cost = facts
            .filter(|f| f.cost != 0)
            .and_then(|f| f.cost_type.map(|t| (f.cost, t)))
            .map(|(cost, t)| {
                let (free, affordable) = us::can_afford(t, cost, balance, uses);
                let free_text = free
                    .then(|| us::free_text(t, uses))
                    .flatten()
                    .and_then(|(text, name)| StringKey::nested_numbered(text, &[name], 1));
                let cost_text =
                    || us::cost_text(t).and_then(|text| StringKey::numbered(text, &[cost]));
                CostView {
                    text: free_text
                        .or_else(cost_text)
                        .unwrap_or(StringKey::Id(us::text::BLANK)),
                    affordable,
                }
            });
        Some(UnlockItemView {
            balance: StringKey::numbered(us::text::BALANCE, &[balance])
                .unwrap_or(StringKey::Id(us::text::BLANK)),
            item_type: page.item_type(),
            groups,
            detail,
            cost,
            buy_enabled: page.buy_enabled(facts, balance, uses),
        })
    }
}

/// Ten of the Priest's list items: `(model file, codes, base name units)`, all
/// type 8, flags `0x21010600`, cost 0. The ids are invented.
const PRIEST_ITEMS: [(u32, &[u32], [u16; 2]); 10] = [
    (
        265_847,
        &[
            0x25b8_0000,
            0x2408_01e6,
            0x2530_03cc,
            0x26d8_0500,
            0x2668_0000,
        ],
        [0x8101, 0x593d],
    ),
    (
        265_846,
        &[
            0x25b8_0000,
            0x2408_01e5,
            0x2530_03ca,
            0x26c8_0001,
            0x2668_0000,
        ],
        [0x8101, 0x593d],
    ),
    (
        265_848,
        &[
            0x25b8_0000,
            0x2408_01e7,
            0x2668_0000,
            0xa530_03ce,
            0xa158_000a,
        ],
        [0x8101, 0x593d],
    ),
    (
        265_849,
        &[
            0x25b8_0000,
            0x2408_01e8,
            0x2668_0000,
            0x8070_03d0,
            0x8090_0000,
            0xa530_03d0,
            0xa0f8_0a00,
        ],
        [0x8101, 0x593d],
    ),
    (
        265_850,
        &[
            0x25b8_0000,
            0x2408_01e9,
            0x2668_0000,
            0x8070_03d2,
            0x80b0_0600,
            0xa530_03d2,
            0xa0f8_0a00,
        ],
        [0x8101, 0x593d],
    ),
    (
        265_851,
        &[
            0x25b8_0000,
            0x2408_01ea,
            0x2668_0000,
            0x8070_03d4,
            0x80c0_0000,
            0xa530_03d4,
            0xa0f8_0a00,
        ],
        [0x8101, 0x593d],
    ),
    (
        265_852,
        &[
            0x25b8_0000,
            0x2408_01eb,
            0x2668_0000,
            0x8070_03d6,
            0x8110_0000,
            0xa530_03d6,
            0xa0f8_0a00,
        ],
        [0x8101, 0x593d],
    ),
    (
        265_867,
        &[
            0x25b8_0000,
            0x2408_01f9,
            0x2668_0000,
            0xa530_03f2,
            0xa7f8_0300,
        ],
        [0x8101, 0x5941],
    ),
    (
        265_868,
        &[
            0x25b8_0000,
            0x2408_0208,
            0x2530_0410,
            0x27e8_02b6,
            0x2668_0000,
            0xa530_0410,
            0xa0fb_ec00,
        ],
        [0x8101, 0x5941],
    ),
    (
        265_869,
        &[
            0x25b8_0000,
            0x2408_0209,
            0x2530_0412,
            0x27e8_02b7,
            0x2668_0000,
        ],
        [0x8101, 0x5941],
    ),
];
/// The fixture's first item id (**invented**).
pub(crate) const PRIEST_FIRST_ITEM: u32 = 0x5100;
/// The fixture's flags.
const PRIEST_FLAGS: u32 = 0x2101_0600;

/// The fixture's item details (low then high).
pub(crate) fn priest_item_details() -> Vec<eden_link::game::ItemMessage> {
    use eden_link::game::{ItemDetailHigh, ItemDetailLow, ItemMessage};
    (PRIEST_FIRST_ITEM..)
        .zip(PRIEST_ITEMS)
        .flat_map(|(item, (file_id, codes, base))| {
            [
                ItemMessage::DetailLow(ItemDetailLow {
                    item,
                    file_id,
                    item_type: rules::COMPONENT,
                    material: 0,
                    field_22: 0,
                    formula: 0,
                    salvageable: 0,
                    flags: PRIEST_FLAGS,
                    value: 0,
                }),
                ItemMessage::DetailHigh {
                    item,
                    high: ItemDetailHigh {
                        field_28: 0,
                        field_2c: 1,
                        name: vec![base[0], base[1], 0],
                        codes: codes.to_vec(),
                    },
                },
            ]
        })
        .collect()
}

/// The Priest's dialog, in order: `196`, `195 {14}`, `{15}`, the list (`132`,
/// `133 {15}`), `{16}`.
pub(crate) fn priest_service_messages() -> Vec<eden_link::game::ItemMessage> {
    use eden_link::game::{CharacterMisc, ItemMessage, TransactionEvent, WordList};
    let basic = |transaction| {
        ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction,
            value: 0,
        })
    };
    let count = u32::try_from(PRIEST_ITEMS.len()).unwrap_or(0);
    vec![
        ItemMessage::Service(CharacterMisc::ServiceBegin { agent: 0 }),
        basic(us::UNLOCK_HERO),
        basic(rules::SERVICE),
        ItemMessage::Service(CharacterMisc::Words {
            list: WordList::ItemList,
            words: (PRIEST_FIRST_ITEM..PRIEST_FIRST_ITEM.saturating_add(count)).collect(),
        }),
        ItemMessage::Service(CharacterMisc::Transaction {
            event: TransactionEvent::ItemListFinalize,
            transaction: rules::SERVICE,
        }),
        basic(us::SERVICE),
    ]
}

impl UnlockItemHost {
    /// The selected item (tests).
    #[cfg(test)]
    pub(super) fn selected(&self) -> Option<u32> {
        self.page.as_ref().and_then(UnlockItemPage::selected)
    }

    /// The shot: the item page shown with `item` selected.
    pub(super) fn select_for_shot(&mut self, item: u32) {
        if let Some(p) = self.page.as_mut() {
            p.select(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::inventory::naming::NoTables;
    use eden_client::ui_strings::StringService;
    use eden_ui::game::{Notify, Tree};

    use super::super::VendorHost;
    use super::*;
    use crate::world_ui::test_support::stepped_1280x800 as tree;

    /// The Priest's sequence (`196`, `195 {14, 15}`, `132`, `133 {15}`, `195
    /// {16}`) makes the item page; the Unlock Item tab shows it in place of the
    /// skill page with its twelve type buttons (armor checked), one "Common"
    /// group (no profession) open over the ten rows, each "(Unlocked)" (cost
    /// 0), Unlock disabled; a row picked fills the detail; a type button asks
    /// for its list (`InteractResponse 0x0f00001b`), and the Unlock Skill tab
    /// brings the skill page back. Fails when `133` is left to the merchant
    /// session (no rows).
    #[test]
    fn the_item_tab_lists_the_priest_s_unlocked_items() {
        let mut t = tree();
        let mut inv = InventoryHost::default();
        inv.pump(&mut t, None, priest_item_details());
        let mut host = VendorHost::default();
        for m in priest_service_messages() {
            host.pump(&m);
        }
        let mut service = StringService::unavailable();
        let mut frame = |t: &mut Tree, host: &mut VendorHost, inv: &InventoryHost| {
            host.frame(t, None, &mut service, inv, |_| None, &NoTables);
        };
        frame(&mut t, &mut host, &inv);
        let tabs = host.unlock.window().expect("window").tab_frames().to_vec();
        assert_eq!(tabs.len(), 3);
        assert!(!host.unlock.window().expect("window").item_page().shown(&t));
        assert!(host.on_notify(&mut t, Notify::CheckedOn(tabs[1])));
        frame(&mut t, &mut host, &inv);
        let w = host.unlock.window().expect("window");
        let page = w.item_page();
        assert!(page.shown(&t), "the Item tab shows the item page");
        assert!(!t.visible(w.buy_button()), "the skill page hides");
        let types = page.type_buttons();
        assert_eq!(types.len(), 12);
        let checked: Vec<bool> = types
            .iter()
            .map(|&id| {
                t.control_mut::<eden_ui::game::vendor::unlock_item::ItemTypeButton>(id)
                    .is_some_and(|b| b.checked())
            })
            .collect();
        assert_eq!(checked.iter().filter(|&&c| c).count(), 1);
        assert!(checked[0], "armor (type 0) is checked");
        let frames = page.list_frames();
        assert_eq!(frames.len(), 1 + PRIEST_ITEMS.len(), "one group, ten rows");
        // Every row's tag ("(Unlocked)", its second child) shows.
        for &row in &frames[1..] {
            let tag = t.children(row).get(1).copied().expect("the tag");
            assert!(t.visible(tag), "row {row:?} reads (Unlocked)");
        }
        assert!(!t.is_enabled(page.buy_button()), "nothing to unlock");
        let third = frames[3];
        assert!(host.on_notify(&mut t, Notify::Activated(third)));
        assert_eq!(host.unlock.item_selected(), Some(PRIEST_FIRST_ITEM + 2));
        frame(&mut t, &mut host, &inv);
        assert!(
            !t.is_enabled(
                host.unlock
                    .window()
                    .expect("window")
                    .item_page()
                    .buy_button()
            )
        );
        let sword = host
            .unlock
            .window()
            .expect("window")
            .item_page()
            .type_buttons()[1];
        assert!(host.on_notify(&mut t, Notify::Activated(sword)));
        let orders = host.take_orders();
        assert!(
            orders.iter().any(|o| matches!(
                o,
                eden_client::inventory::ItemOrder::Game(
                    eden_client::game_order::GameOrder::InteractResponse {
                        option: 0x0f00_001b
                    }
                )
            )),
            "{orders:?}"
        );
        frame(&mut t, &mut host, &inv);
        assert!(host.on_notify(&mut t, Notify::CheckedOn(tabs[2])));
        frame(&mut t, &mut host, &inv);
        let w = host.unlock.window().expect("window");
        assert!(!w.item_page().shown(&t));
        assert!(t.visible(w.buy_button()), "the skill page is back");
    }

    /// An unlocked item arrives again with the cost 0 while the page is up:
    /// its row reads "(Unlocked)" without another order. Fails when
    /// `items_changed` is left out of the frame.
    #[test]
    fn an_unlocked_item_re_marks_its_row() {
        let mut t = tree();
        let mut inv = InventoryHost::default();
        let mut details = priest_item_details();
        if let Some(eden_link::game::ItemMessage::DetailHigh { high, .. }) = details.get_mut(1) {
            for c in &mut high.codes {
                if *c == 0x2668_0000 {
                    *c |= 0xfa;
                }
            }
        }
        inv.pump(&mut t, None, details);
        let mut host = VendorHost::default();
        for m in priest_service_messages() {
            host.pump(&m);
        }
        let mut service = StringService::unavailable();
        let mut frame = |t: &mut Tree, host: &mut VendorHost, inv: &InventoryHost| {
            host.frame(t, None, &mut service, inv, |_| None, &NoTables);
        };
        frame(&mut t, &mut host, &inv);
        let tabs = host.unlock.window().expect("window").tab_frames().to_vec();
        assert!(host.on_notify(&mut t, Notify::CheckedOn(tabs[1])));
        frame(&mut t, &mut host, &inv);
        let marked = |t: &Tree, host: &VendorHost| {
            let page = host.unlock.window().expect("window").item_page();
            page.list_frames()[1..]
                .iter()
                .filter(|&&row| t.visible(t.children(row)[1]))
                .count()
        };
        assert_eq!(marked(&t, &host), PRIEST_ITEMS.len() - 1);
        inv.pump(&mut t, None, priest_item_details());
        frame(&mut t, &mut host, &inv);
        assert_eq!(marked(&t, &host), PRIEST_ITEMS.len());
    }

    /// Two priced items: the first is unlocked (cost 0) and the second is
    /// selected, before `204` or after; one that comes back as another priced
    /// item keeps the selection and shows the new one; a row the player picked
    /// meanwhile stays. Fails when `advance` is left out, or `seen` is compared
    /// by cost.
    #[test]
    fn an_unlock_goes_on_to_the_next_item() {
        const SECOND: u32 = PRIEST_FIRST_ITEM + 4;
        const OTHER_FILE: u32 = 265_900;
        let details = |first_locked: bool, first_file: Option<u32>| {
            let mut d = priest_item_details();
            for (n, m) in d.iter_mut().enumerate() {
                match m {
                    eden_link::game::ItemMessage::DetailHigh { high, .. }
                        if n == 9 || n == 1 && first_locked =>
                    {
                        for c in high.codes.iter_mut().filter(|c| **c == 0x2668_0000) {
                            *c |= 0xfa;
                        }
                    }
                    eden_link::game::ItemMessage::DetailLow(low) if n == 0 => {
                        low.file_id = first_file.unwrap_or(low.file_id);
                    }
                    _ => {}
                }
            }
            d
        };
        let features = FeatureTable::default();
        let count = u32::try_from(PRIEST_ITEMS.len()).expect("ten");
        let ids: Vec<u32> = (PRIEST_FIRST_ITEM..PRIEST_FIRST_ITEM + count).collect();
        // (the item's answer, the row picked meanwhile, 204 first) → selected.
        let cases = [
            (details(false, None), None, true, SECOND),
            (details(false, None), None, false, SECOND),
            (
                details(true, Some(OTHER_FILE)),
                None,
                true,
                PRIEST_FIRST_ITEM,
            ),
            (
                details(false, None),
                Some(PRIEST_FIRST_ITEM + 2),
                true,
                PRIEST_FIRST_ITEM + 2,
            ),
        ];
        for (n, (answer, picked, success_first, want)) in cases.into_iter().enumerate() {
            let mut t = tree();
            let mut inv = InventoryHost::default();
            let mut service = StringService::unavailable();
            inv.pump(&mut t, None, details(true, None));
            let mut host = UnlockItemHost::default();
            host.offer();
            host.gather(&ids);
            assert!(host.finalize(rules::SERVICE));
            let mut view = |host: &mut UnlockItemHost, inv: &InventoryHost| {
                host.view(&mut service, inv, &NoTables, 1_000, &features, None)
                    .expect("view")
            };
            host.notify(UnlockItemNotify::Row(PRIEST_FIRST_ITEM), 0, &features);
            let _ = view(&mut host, &inv);
            host.notify(UnlockItemNotify::Buy, 1_000, &features);
            assert_eq!(host.take_orders().len(), 1);
            if let Some(row) = picked {
                host.notify(UnlockItemNotify::Row(row), 1_000, &features);
            }
            if success_first {
                assert!(host.on_success());
                let _ = view(&mut host, &inv);
                assert_eq!(host.selected(), Some(picked.unwrap_or(PRIEST_FIRST_ITEM)));
            }
            inv.pump(&mut t, None, answer);
            assert!(host.items_changed(&inv), "case {n}");
            let shown = view(&mut host, &inv);
            assert!(!host.items_changed(&inv), "case {n}");
            assert_eq!(host.selected(), Some(want), "case {n}");
            let moved = (want == SECOND).then_some(SECOND);
            assert_eq!(host.take_reveal(), moved, "case {n}");
            if n == 2 {
                let icon = shown.groups[0].rows[0].icon.expect("icon");
                assert_eq!(icon.0, OTHER_FILE);
                assert!(shown.buy_enabled, "the next rarity can be bought");
            }
        }
    }

    /// `206 {old, new}` after an Unlock: the next rarity, another item, takes
    /// the bought one's row, stays selected and can be bought next. Fails when
    /// `206` is left to the merchant session.
    #[test]
    fn the_next_rarity_takes_the_unlocked_rune_s_row() {
        use eden_link::game::{CharacterMisc, ItemMessage, TransactionEvent};
        const NEXT: u32 = PRIEST_FIRST_ITEM + 3;
        let mut t = tree();
        let mut inv = InventoryHost::default();
        inv.pump(&mut t, None, priest_item_details());
        let mut host = VendorHost::default();
        // Two items are listed; the fourth is known but not listed.
        for mut m in priest_service_messages() {
            if let ItemMessage::Service(CharacterMisc::Words { words, .. }) = &mut m {
                words.truncate(2);
            }
            host.pump(&m);
        }
        let mut service = StringService::unavailable();
        let mut frame = |t: &mut Tree, host: &mut VendorHost| {
            host.frame(t, None, &mut service, &inv, |_| None, &NoTables);
        };
        frame(&mut t, &mut host);
        let tabs = host.unlock.window().expect("window").tab_frames().to_vec();
        assert!(host.on_notify(&mut t, Notify::CheckedOn(tabs[1])));
        frame(&mut t, &mut host);
        let first = host
            .unlock
            .window()
            .expect("window")
            .item_page()
            .list_frames()[1];
        assert!(host.on_notify(&mut t, Notify::Activated(first)));
        frame(&mut t, &mut host);
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceUnlock {
            values: [PRIEST_FIRST_ITEM, NEXT],
        }));
        host.pump(&ItemMessage::Service(CharacterMisc::Transaction {
            event: TransactionEvent::ServiceSuccess,
            transaction: rules::SERVICE,
        }));
        frame(&mut t, &mut host);
        assert_eq!(host.unlock.item_selected(), Some(NEXT));
        let page = host.unlock.window().expect("window").item_page();
        let rows = page.list_frames().clone();
        assert_eq!(rows.len(), 3, "the heading and two rows");
        assert!(host.on_notify(&mut t, Notify::Activated(rows[2])));
        assert!(host.on_notify(&mut t, Notify::Activated(rows[1])));
        assert_eq!(host.unlock.item_selected(), Some(NEXT), "the first row");
    }

    /// A priced row (cost 250, an armor component) shows the cost and
    /// enables Unlock at a covering balance; Unlock sends `CtoS 77` for the
    /// item and waits.
    #[test]
    fn a_priced_item_unlocks_with_the_balance() {
        let mut t = tree();
        let mut inv = InventoryHost::default();
        let mut details = priest_item_details();
        if let Some(eden_link::game::ItemMessage::DetailHigh { high, .. }) = details.get_mut(1) {
            for c in &mut high.codes {
                if *c == 0x2668_0000 {
                    *c |= 0xfa;
                }
            }
        }
        inv.pump(&mut t, None, details);
        let mut host = UnlockItemHost::default();
        host.offer();
        host.gather(&[PRIEST_FIRST_ITEM]);
        assert!(host.finalize(rules::SERVICE));
        let features = FeatureTable::default();
        let mut service = StringService::unavailable();
        host.notify(UnlockItemNotify::Row(PRIEST_FIRST_ITEM), 0, &features);
        let view = host
            .view(&mut service, &inv, &NoTables, 1_000, &features, None)
            .expect("view");
        assert!(view.cost.is_some_and(|c| c.affordable));
        assert!(view.buy_enabled);
        assert!(!view.groups[0].rows[0].unlocked);
        let poor = host
            .view(&mut service, &inv, &NoTables, 100, &features, None)
            .expect("view");
        assert!(!poor.buy_enabled);
        assert_eq!(host.notify(UnlockItemNotify::Buy, 1_000, &features), None);
        assert_eq!(
            host.take_orders(),
            [TransactCommand::UnlockItem {
                item: PRIEST_FIRST_ITEM
            }]
        );
        assert!(
            !host
                .view(&mut service, &inv, &NoTables, 1_000, &features, None)
                .expect("view")
                .buy_enabled
        );
    }
}
