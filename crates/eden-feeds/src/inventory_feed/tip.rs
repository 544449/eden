//! The hovered item's tip (the game's item tip, `eden_ui::game::widgets::item_tip`):
//! an occupied slot of the Inventory Bags pages, the storage window's shown
//! pane or material storage, the Inventory dialog's
//! equip slots or its docked bag, while it is the hovered frame and no
//! button is held (the client's hover moves only then);
//! or another window's: the weapon bar's, which may be the two-item tip
//! ([`TipItems::Dual`]), or a merchant / trader row's
//! (`VendorWindow::hovered_item`).
//!
//! Each item's name and description are its coded name and description
//! (`eden_client::inventory::naming`), submitted to the string service once per
//! hovered owner and released when the tip moves on. The owner's level does not
//! reach them: flags `0xff` with quantity 0 is the cached form, composed at
//! level 0 (`naming::describe`). An empty description is text `1`, the layout's
//! empty one. **No hover highlight**: the client's slot has none; its hover
//! effect is the open-hand cursor over an occupied slot
//! (`eden_ui::game::inventory::HOVER_CURSOR`).
//!
//! The same frame hook runs the bag pages' drag feedback
//! (`eden_ui::game::inventory::page_feedback`): the hand, the dragged slot's
//! light cell, the accepting slot's frame, the drag cursor, and the drag
//! image drawn under the pointer with the tips.
//!
//! Eden-original glue; the rules are the two modules'.

use eden_client::eden_text::EdenText;
use eden_client::inventory::BagSlot;
use eden_client::inventory::naming::{self, ItemTables};
use eden_client::inventory::{Item, tools};
use eden_client::qol::salvage_info::{self, SalvageInfo};
use eden_client::qol::trader_quotes::{self, PriceSwitches};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_client::vendor::craft::{self, FormulaDef};
use eden_ui::game::inventory::equipment::EquipmentWindow;
use eden_ui::game::inventory::{
    DragImage, SLOT_IMAGE_FLAGS, drag_cursor, draw_drag_image, page_marks,
};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::widgets::item_tip::{
    self, AccountLine, ItemTip, ItemTipLayer, MAX_ITEMS, PriceLine, SalvageLine, SalvageValue,
};
use eden_ui::game::{DrawList, FrameId, Rect, Resources, Tree};

use super::InventoryHost;

/// What a hovered owner's tip shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipItems {
    /// One item.
    One(u32),
    /// A weapon set's lead and off-hand items, in the client's order.
    Dual(u32, u32),
}

impl TipItems {
    /// The items, lead first.
    fn ids(self) -> impl Iterator<Item = u32> {
        let (first, second) = match self {
            Self::One(item) => (item, None),
            Self::Dual(lead, off) => (lead, Some(off)),
        };
        std::iter::once(first).chain(second)
    }
}

/// One item's composed texts, held by the string service.
#[derive(Clone, Debug)]
struct TipTexts {
    name: WireHandle,
    /// `None`: an empty description.
    description: Option<WireHandle>,
    /// GWToolbox's salvage section
    /// (`eden_client::qol::salvage_info`).
    salvage: Option<SalvageInfo>,
    /// The section's trader values, common then rare.
    values: [Vec<Option<u32>>; 2],
    /// The trader price section (`AppendPriceInfo`): per line the
    /// subject, the money string's handle and the price.
    prices: Vec<(&'static str, WireHandle, u32)>,
}

/// `AppendPriceInfo` 262–279's prices for `item`: the first and the
/// second of its priced mods (`GetPriceByItem(item, &name, 0 / 1)`), the
/// second left out when it names the first's mod; a material's has no name
/// ("Trader Value"). Empty with the switch off or without a quote.
fn price_lines(
    mut price: impl FnMut(usize) -> Option<trader_quotes::ItemPrice>,
) -> Vec<(&'static str, u32)> {
    let first = price(0);
    let second = price(1);
    let subject = |p: &trader_quotes::ItemPrice| p.name.unwrap_or(trader_quotes::TRADER_VALUE);
    let mut out = Vec::new();
    if let Some(p) = first.filter(|p| p.price > 0) {
        out.push((subject(&p), p.price));
    }
    if let Some(p) = second.filter(|p| p.price > 0 && first.is_none_or(|f| f.name != p.name)) {
        out.push((subject(&p), p.price));
    }
    out
}

/// `AppendSalvageInfo`'s `GetTraderSellPrice` per
/// material of the item's formula row `def` named by `name` (`lookup`),
/// only with the switch on: off asks nothing (no quote request).
fn trader_values(
    def: Option<&FormulaDef>,
    name: impl Fn(u32) -> Option<u32>,
    switches: PriceSwitches,
    lookup: impl FnMut(u8) -> Option<u32>,
) -> [Vec<Option<u32>>; 2] {
    if !switches.trader_value_for_mats {
        return Default::default();
    }
    def.map_or_default(|def| trader_quotes::salvage_values(def, name, lookup))
}

/// `info`'s lines for the tip, each a label (`EdenText`)
/// and the materials' client names; an empty list is left out.
/// Each name with its trader value from `values` (by list).
fn salvage_lines(
    info: Option<&SalvageInfo>,
    values: &[Vec<Option<u32>>; 2],
    high_price: u32,
) -> Vec<SalvageLine> {
    let Some(info) = info else {
        return Vec::new();
    };
    let eden = |text| LabelText::Client(TextSlot::new(StringKey::Eden { text, num: None }));
    let value = |p: &Option<u32>| {
        p.map(|price| SalvageValue {
            text: trader_quotes::abbreviated(price),
            high: trader_quotes::is_high_price(price, high_price),
        })
    };
    [
        (EdenText::QolSalvageCommon, &info.common, &values[0]),
        (EdenText::QolSalvageRare, &info.rare, &values[1]),
    ]
    .into_iter()
    .filter(|(_, names, _)| !names.is_empty())
    .map(|(label, names, prices)| SalvageLine {
        label: eden(label),
        names: names.iter().map(|&id| LabelText::client(id)).collect(),
        values: prices.iter().map(value).collect(),
    })
    .collect()
}

/// The tip's state: what is hovered and its composed texts.
#[derive(Debug, Default)]
pub(super) struct HoverTip {
    /// The hovered items, the owner's absolute rect, and the texts' handles
    /// in item order.
    shown: Option<(TipItems, Rect, [Option<TipTexts>; MAX_ITEMS])>,
    /// The shown items as the texts read them: an item keeps its id when it
    /// is identified, dyed, upgraded or customised.
    read: [Option<Item>; MAX_ITEMS],
    layer: ItemTipLayer,
    /// The item a bag page drags this frame.
    drag: Option<DragImage>,
    /// The shot page's tip, hovered on every frame.
    shot: Option<(TipItems, Rect)>,
    /// An item tip shot page, whose pointer hovers a slot or row
    /// (the hover runs from the shot's string hook).
    pub(super) hover_shot: bool,
    /// The trader value switches.
    trader: PriceSwitches,
    /// The price tip shot's switches (on), over `trader`.
    shot_trader: Option<PriceSwitches>,
    /// The quotes' generation the shown tip read.
    quotes: u32,
    /// `high_price_threshold` (`EdenHighPriceThreshold`;
    /// `None` before the first frame set it: GWToolbox's default).
    high_price: Option<u32>,
    /// The account-inventory recap's lines per hovered item, as
    /// the world last handed them (`world_ui::account_inv`).
    account: Vec<(u32, Vec<AccountLine>)>,
    /// The Nicholas line per hovered item (`None`: none), as the world
    /// last handed them (`world_ui::account_inv::nicholas_frame`).
    nicholas: Vec<(u32, Option<String>)>,
}

/// The salvage tip shot's item id (**invented**, past the
/// demo inventory's).
const SHOT_ITEM: u32 = 900;
/// Its name: profession 1's name standing in (the shot has no item name).
const SHOT_NAME_PROFESSION: u8 = 1;
/// Its value, for the description's "Value" line (the post-process pass).
const SHOT_VALUE: u32 = 35;
/// The formula rows the shot searches for one with both lists.
const SHOT_FORMULAS: u32 = 0x800;
/// The price shot's **fake** quotes, gold: under and over
/// [`trader_quotes::HIGH_PRICE_THRESHOLD`].
const SHOT_PRICE_LOW: u32 = 750;
const SHOT_PRICE_HIGH: u32 = 2_450;
/// The item tip shots' item count.
const SHOT_TIP_ITEMS: u8 = 4;
/// Where the shot's owner rect sits (frame units).
const SHOT_OWNER: Rect = Rect::new(400.0, 300.0, 40.0, 40.0);

impl InventoryHost {
    /// The items the tip shows now, lead first (none without a
    /// tip).
    pub fn tip_item_ids(&self) -> Vec<u32> {
        self.tip
            .shown
            .as_ref()
            .map_or_default(|(items, _, _)| items.ids().collect())
    }

    /// A test's item, straight into the store.
    #[cfg(any(test, feature = "test-support"))]
    pub fn put_test_item(&mut self, update: eden_client::inventory::InventoryUpdate) {
        self.store.apply(update);
    }

    /// The account-inventory recap's lines per item (empty: the
    /// switch is off), read when the tip paints.
    pub fn set_account_recaps(&mut self, recaps: Vec<(u32, Vec<AccountLine>)>) {
        self.tip.account = recaps;
    }

    /// The Nicholas line per item (empty: the switch is off), read
    /// when the tip paints.
    pub fn set_nicholas_lines(&mut self, lines: Vec<(u32, Option<String>)>) {
        self.tip.nicholas = lines;
    }

    /// The items [`Self::set_nicholas_lines`] last named.
    pub fn nicholas_ids(&self) -> Vec<u32> {
        self.tip.nicholas.iter().map(|&(id, _)| id).collect()
    }

    /// GWToolbox's `nicholas_color`, RGBA.
    pub fn set_nicholas_colour(&mut self, colour: [u8; 4]) {
        self.tip.layer.set_nicholas_colour(colour);
    }

    /// GWToolbox's hidden item descriptions on the item tip
    /// (`eden_client::qol::QolPrefs::hides_item_description`).
    pub fn set_hide_item_descriptions(&mut self, hide: bool) {
        self.tip.layer.set_hide_description(hide);
    }

    /// GWToolbox's `show_salvage_info`
    /// (`eden_client::qol::QolPrefs::show_salvage_info`).
    pub fn set_show_salvage_info(&mut self, show: bool) {
        self.tip.layer.set_show_salvage(show);
    }

    /// GWToolbox's `salvage_color`, RGBA.
    pub fn set_salvage_colour(&mut self, colour: [u8; 4]) {
        self.tip.layer.set_salvage_colour(colour);
    }

    /// GWToolbox's `price_color`, RGBA.
    pub fn set_price_colour(&mut self, colour: [u8; 4]) {
        self.tip.layer.set_price_colour(colour);
    }

    /// GWToolbox's `show_trader_value_for_mats` and
    /// Melandru's Accord switches (`PriceSwitches::from_prefs`).
    pub const fn set_trader_switches(&mut self, switches: PriceSwitches) {
        self.tip.trader = switches;
    }

    /// `AppendPriceInfo` for the name tag of the ground item `item`
    /// (`OnUIMessage` 432): [`price_lines`] with the tip's switches; empty
    /// with the switch off, an unknown item or no quote yet.
    pub fn tag_prices(&self, item: u32) -> Vec<(&'static str, u32)> {
        let trader = self.tip.trader;
        let Some(it) = self.store.item(item).filter(|_| trader.trader_prices) else {
            return Vec::new();
        };
        price_lines(|index| eden_session::trader_quotes::service().price_by_item(it, index, trader))
    }

    /// GWToolbox's `high_price_threshold`
    /// (`ItemTooltipModule.cpp` 56, 534), the price a value is drawn
    /// highlighted from.
    pub const fn set_high_price_threshold(&mut self, threshold: u32) {
        self.tip.high_price = Some(threshold);
    }

    /// The `qol_salvage_tip` shot page (**invented**
    /// item): an identified sword whose formula is the first row of the
    /// loaded table with common and rare materials, its tip shown at
    /// `SHOT_OWNER`. Without the exe's tables there is no such row and
    /// the tip shows no section.
    pub fn shot_salvage_tip(&mut self) {
        use eden_client::inventory::tools::{flag, item_type};
        use eden_client::inventory::{HighDetail, InventoryUpdate, ItemData};
        let Some(name) = eden_client::profession_string_id(SHOT_NAME_PROFESSION)
            .and_then(|id| eden_client::guild_window::coded_wire(id, &[]))
        else {
            return;
        };
        let detail = |formula: u16| InventoryUpdate::Detail {
            item: SHOT_ITEM,
            data: ItemData {
                item_type: item_type::SWORD,
                flags: flag::IDENTIFIED,
                value: SHOT_VALUE,
                ..ItemData::default()
            },
            formula,
            salvageable: 0,
            high: Some(HighDetail {
                model_id: 0,
                count: 1,
                name: Some(name.clone()),
                codes: Vec::new(),
            }),
        };
        let both = (1..=SHOT_FORMULAS)
            .filter_map(|f| u16::try_from(f).ok())
            .find(|&f| {
                self.store.apply(detail(f));
                self.store
                    .item(SHOT_ITEM)
                    .and_then(salvage_info::of_item)
                    .is_some_and(|i| !i.common.is_empty() && !i.rare.is_empty())
            });
        if both.is_none() {
            self.store.apply(detail(1));
        }
        self.tip.shot = Some((TipItems::One(SHOT_ITEM), SHOT_OWNER));
    }

    /// The `qol_price_tip` shot page (**invented** item and **fake**
    /// quotes): `shot_salvage_tip`'s sword carrying two priced mods
    /// ([`trader_quotes::PRICE_INFO`]'s first two), the switch on, and a
    /// quote table pricing the first under the threshold and the second
    /// over it. No request is made.
    pub fn shot_price_tip(&mut self) {
        let [a, b, ..] = trader_quotes::PRICE_INFO;
        let body = format!(
            r#"{{"sell":{{"{}":{{"p":{SHOT_PRICE_LOW}}},"{}":{{"p":{SHOT_PRICE_HIGH}}}}}}}"#,
            a.id, b.id
        );
        eden_session::trader_quotes::service().receive_for_shot(body.as_bytes());
        self.shot_salvage_tip();
        self.tip.shot_trader = Some(PriceSwitches {
            trader_value_for_mats: true,
            trader_prices: true,
            ..PriceSwitches::default()
        });
        let detail = self.store.item(SHOT_ITEM).and_then(|it| {
            let mut high = it.high.clone()?;
            high.codes = vec![a.modifier, b.modifier];
            Some((it.data, it.formula, it.salvageable, high))
        });
        if let Some((data, formula, salvageable, high)) = detail {
            self.store
                .apply(eden_client::inventory::InventoryUpdate::Detail {
                    item: SHOT_ITEM,
                    data,
                    formula,
                    salvageable,
                    high: Some(high),
                });
        }
    }

    /// The salvage and price tip pages' tip and switches let go (a shot
    /// page's end).
    pub const fn close_tip_shot(&mut self) {
        self.tip.shot = None;
        self.tip.shot_trader = None;
    }

    /// The shot tip's texts, submitted from the shot's string hook (a shot
    /// runs no `hover_tip` frame); nothing without `shot_salvage_tip` or
    /// [`Self::shot_item_tips`]. `other`: the HUD's hovered tip owner.
    pub fn shot_tip_strings(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        other: Option<(TipItems, Rect)>,
    ) {
        if self.tip.shot.is_some() || self.tip.hover_shot {
            self.hover_tip(tree, service, other, &naming::NoTables);
        }
    }

    /// The item tip shot pages' items (**invented**): the demo
    /// inventory, then [`SHOT_TIP_ITEMS`] items past it, each named by a
    /// profession's name (the shot has no item names), in a storage pane
    /// (slot 8). Their ids (a merchant's stock). The tip follows the
    /// pointer from the shot's string hook.
    pub fn shot_item_tips(
        &mut self,
        tree: &mut Tree,
        forms: Option<&eden_client::ui_forms::UiForms>,
    ) -> Vec<u32> {
        use eden_client::inventory::tools::{flag, item_type};
        use eden_client::inventory::{BagId, HighDetail, InventoryUpdate, ItemData, bag_type};
        const INVENTORY: u16 = 1;
        const PANE: BagId = BagId(0x40);
        self.fill_demo(tree, forms);
        self.store.apply(InventoryUpdate::AddBag {
            inventory: INVENTORY,
            bag_type: bag_type::STORAGE,
            index: 8,
            bag: PANE,
            slots: 20,
            item: 0,
        });
        let ids: Vec<u32> = (1..=SHOT_TIP_ITEMS)
            .filter_map(|p| {
                let id = SHOT_ITEM + 1 + u32::from(p);
                let name = eden_client::profession_string_id(p)
                    .and_then(|s| eden_client::guild_window::coded_wire(s, &[]))?;
                self.store.apply(InventoryUpdate::Detail {
                    item: id,
                    data: ItemData {
                        item_type: item_type::SWORD,
                        flags: flag::IDENTIFIED,
                        value: SHOT_VALUE,
                        ..ItemData::default()
                    },
                    formula: 0,
                    salvageable: 0,
                    high: Some(HighDetail {
                        model_id: 0,
                        count: 1,
                        name: Some(name),
                        codes: Vec::new(),
                    }),
                });
                self.store.apply(InventoryUpdate::Place {
                    inventory: INVENTORY,
                    item: id,
                    bag: PANE,
                    slot: p.saturating_sub(1),
                });
                Some(id)
            })
            .collect();
        self.tip.hover_shot = true;
        ids
    }

    /// The item drag's feedback this frame, over the bag pages and the
    /// equipment pane: the dragged slot light, the accepting slot lit, the drag
    /// cursor on the source, and the drag image. An equip slot takes a drag
    /// whose item's equip mask holds its slot, when the item can be equipped.
    fn drag_feedback(&self, tree: &mut Tree) -> Option<DragImage> {
        let mut pages = self.bag_pages(tree);
        // The unclaimed items dialog's slots: a drag source only.
        pages.extend(self.unclaimed_page());
        let equip_drag = self.equip.as_ref().and_then(|e| e.dragged(tree));
        let outside = equip_drag.map(|(_, _, item)| item).or(self.book_drag);
        let marks = page_marks(tree, &pages, outside);
        let dragged = match (equip_drag, marks.source) {
            (Some((slot, _, _)), _) => self
                .shown_equipped()
                .and_then(|items| items.get(slot).copied().flatten()),
            (None, Some((page, slot))) => self.page_item(tree, page, slot),
            (None, None) => None,
        };
        let mask = dragged.map_or(0, |id| tools::equip_mask(&self.store, id));
        let lit = tree.pointer().and_then(|p| {
            let slot = self.equip.as_ref()?.slot_under(tree, p)?;
            let bit = 1u32.checked_shl(u32::try_from(slot).ok()?)?;
            (mask & bit != 0).then_some(slot)
        });
        // On material storage the dragged material's own slot.
        let own = dragged
            .zip(tree.pointer())
            .and_then(|(item, p)| self.material_under(tree, item, p));
        if let Some(s) = self.storage.as_ref() {
            s.light_material(tree, own);
        }
        let accepted = marks.accepted || lit.is_some() || own.is_some();
        if let Some(e) = self.equip.as_ref() {
            e.set_lit(tree, lit.filter(|_| marks.image.is_some()));
            let source = equip_drag.map(|(slot, _, _)| (slot, drag_cursor(accepted)));
            e.set_cursors(tree, source);
        }
        if let Some((page, _)) = marks.source {
            tree.set_cursor(page, Some(drag_cursor(accepted)));
        }
        marks.image
    }

    /// The item at `slot` of bag page `page` (the Inventory Bags pages, the
    /// docked bag, the storage pane shown).
    fn page_item(&self, tree: &Tree, page: FrameId, slot: usize) -> Option<u32> {
        if self.unclaimed_page() == Some(page) {
            return self.unclaimed_item(slot);
        }
        if let Some(w) = self.window.as_ref()
            && let Some(bag) = w.pages().iter().position(|&p| p == page)
        {
            return self.item_at(bag, slot);
        }
        if let Some(e) = self.equip.as_ref()
            && e.docked_page(tree) == Some(page)
        {
            let bag = u8::try_from(e.docked_bag()?).ok()?;
            return self.storage_item(bag, slot);
        }
        let s = self.storage.as_ref().filter(|s| s.page() == page)?;
        self.storage_item(s.active_pane()?, slot)
    }

    /// The occupied slot under the pointer: its item and absolute rect.
    pub fn hovered_item(&self, tree: &mut Tree) -> Option<(u32, Rect)> {
        if tree.has_capture() {
            return None;
        }
        if let Some((page, slot, rect)) = self.window.as_ref().and_then(|w| w.hovered_item(tree)) {
            return self.item_at(page, slot).map(|item| (item, rect));
        }
        // The storage pane's (or material storage's) slot, the
        // same slot tip.
        if let Some(s) = self.storage.as_ref()
            && let Some((slot, rect)) = s.hovered_slot(tree)
        {
            return self
                .storage_item(s.active_pane()?, slot)
                .map(|item| (item, rect));
        }
        // The unclaimed items dialog's slot: the same item slot, the same tip.
        if let Some(hit) = self.unclaimed_hovered(tree) {
            return Some(hit);
        }
        let equip = self.equip.as_ref()?;
        if let Some((slot, rect)) = equip.hovered_slot(tree) {
            let item = (*self.shown_equipped()?.get(slot)?)?;
            return Some((item, rect));
        }
        let (bag, slot, rect) = equip.hovered_docked(tree)?;
        let item = (*self
            .store
            .bag_items(BagSlot(u8::try_from(bag).ok()?))?
            .get(slot)?)?;
        Some((item, rect))
    }

    /// This frame's hovered item (or `other`'s: another window's item tip,
    /// the weapon bar's): a new one has its texts composed
    /// with `tables`' lookups, the last one's go back to the service.
    pub fn hover_tip(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        other: Option<(TipItems, Rect)>,
        tables: &dyn ItemTables,
    ) {
        self.tip.drag = self.drag_feedback(tree).or_else(|| self.dye_carried(tree));
        self.dye_tips(tree, service);
        self.tool_frame(tree);
        self.mobile_actions(tree, service);
        let hovered = self
            .hovered_item(tree)
            .map(|(item, rect)| (TipItems::One(item), rect))
            .or(other)
            .or(self.tip.shot)
            .or(self.mobile_tip());
        // A quote body that lands rebuilds the shown
        // tip (`SignalItemDescriptionUpdated`); off, nothing is asked.
        let trader = self.tip.shot_trader.unwrap_or(self.tip.trader);
        let quotes = if trader.fetches() {
            eden_session::trader_quotes::service().generation()
        } else {
            self.tip.quotes
        };
        let mut items: [Option<&Item>; MAX_ITEMS] = [None; MAX_ITEMS];
        if let Some((now, _)) = hovered {
            for (slot, id) in items.iter_mut().zip(now.ids()) {
                *slot = self.store.item(id);
            }
        }
        let same = match (&self.tip.shown, hovered) {
            (Some((item, _, _)), Some((now, _))) => {
                *item == now
                    && quotes == self.tip.quotes
                    && self.tip.read.iter().map(Option::as_ref).eq(items)
            }
            (None, None) => true,
            _ => false,
        };
        self.tip.quotes = quotes;
        if same {
            if let (Some((_, rect, _)), Some((_, now))) = (self.tip.shown.as_mut(), hovered) {
                *rect = now;
            }
            return;
        }
        self.tip.read = items.map(Option::<&Item>::cloned);
        if let Some((_, _, texts)) = self.tip.shown.take() {
            for t in texts.into_iter().flatten() {
                service.release(t.name);
                if let Some(d) = t.description {
                    service.release(d);
                }
                for (_, h, _) in t.prices {
                    service.release(h);
                }
            }
        }
        self.tip.shown = hovered.map(|(items, rect)| {
            let mut texts: [Option<TipTexts>; MAX_ITEMS] = Default::default();
            for (slot, item) in texts.iter_mut().zip(items.ids()) {
                *slot = self.store.item(item).and_then(|it| {
                    let name = naming::coded_name(it, naming::flag::ALL, 0)?;
                    let salvage = salvage_info::of_item(it);
                    let values = if salvage.is_some() {
                        let def = craft::formula_of(it).and_then(craft::formula_def);
                        trader_values(def, salvage_info::element_name, trader, |m| {
                            eden_session::trader_quotes::service().trader_sell_price(m, trader)
                        })
                    } else {
                        Default::default()
                    };
                    // The price section, only with the switch on
                    // and a quote (`price_by_item` answers `None` else).
                    let prices = price_lines(|index| {
                        eden_session::trader_quotes::service().price_by_item(it, index, trader)
                    })
                    .into_iter()
                    .filter_map(|(subject, price)| {
                        let wire = trader_quotes::currency_wire(price)?;
                        Some((subject, service.submit_wire(wire), price))
                    })
                    .collect();
                    Some(TipTexts {
                        prices,
                        name: service.submit_wire(name),
                        description: naming::coded_description(it, naming::flag::ALL, 0, 0, tables)
                            .map(|wire| service.submit_wire(wire)),
                        salvage,
                        values,
                    })
                });
            }
            (items, rect, texts)
        });
    }

    /// Draws the tip over everything (after the tree's popups).
    pub fn paint_tip(&mut self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        if let (Some(image), Some(pointer)) = (self.tip.drag.as_ref(), tree.pointer()) {
            draw_drag_image(image, pointer, out, res, tree.scale());
            return;
        }
        // The mobile page describes it in its panel.
        if self.mobile_page().is_some() {
            return;
        }
        let Some((_, owner, _)) = &self.tip.shown else {
            // Else the PvP equipment window's hovered row.
            self.pvp.paint_tip(tree, out, res);
            return;
        };
        let owner = *owner;
        // The bag slots' image style (the bag's slot update); the equip
        // slots' is taken to place the same way.
        let Some(placement) = item_tip::placement(SLOT_IMAGE_FLAGS) else {
            return;
        };
        let tips = self.shown_tips();
        self.tip
            .layer
            .paint(&tips, owner, &placement, out, res, tree.scale());
    }

    /// The shown items' texts, lead first; empty without a tip.
    fn shown_tips(&self) -> Vec<ItemTip> {
        let Some((items, _, texts)) = &self.tip.shown else {
            return Vec::new();
        };
        let account = &self.tip.account;
        let recap = |id: u32| {
            account
                .iter()
                .find(|(item, _)| *item == id)
                .map_or_default(|(_, lines)| lines.clone())
        };
        let nicholas_lines = &self.tip.nicholas;
        let nicholas = |id: u32| {
            nicholas_lines
                .iter()
                .find(|(item, _)| *item == id)
                .and_then(|(_, line)| line.clone())
        };
        // An item missing from the store has no name and is left out.
        let wire = |h| LabelText::Client(TextSlot::new(StringKey::Wire(h)));
        let high_price = self
            .tip
            .high_price
            .unwrap_or(trader_quotes::HIGH_PRICE_THRESHOLD);
        texts
            .iter()
            .zip(items.ids())
            .filter_map(|(t, id)| Some((t.as_ref()?, id)))
            .map(|(t, id)| ItemTip {
                account: recap(id),
                nicholas: nicholas(id),
                name: wire(t.name),
                description: t.description.map(wire),
                salvage: salvage_lines(t.salvage.as_ref(), &t.values, high_price),
                prices: t
                    .prices
                    .iter()
                    .map(|&(subject, handle, price)| PriceLine {
                        subject: subject.to_owned(),
                        currency: wire(handle),
                        high: trader_quotes::is_high_price(price, high_price),
                    })
                    .collect(),
            })
            .collect()
    }

    /// The mobile page's panel, after [`Self::hover_tip`]: the shown item's
    /// texts, and the action list while that item is the chosen one.
    pub(super) fn mobile_panel(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.follow_side(tree);
        let side = self.mobile.side.is_some();
        let tips = self.shown_tips();
        let chosen = self.mobile.selected;
        let Some(panel) = self.equip.as_mut().and_then(EquipmentWindow::panel) else {
            return;
        };
        let item = self.tip.shown.as_ref().and_then(|(i, ..)| i.ids().next());
        let scale = *tree.scale();
        let about = item.and_then(|item| {
            let width = panel.text_width(item);
            self.tip.layer.for_panel(tips, width, res, &scale)
        });
        panel.fit(tree, res, about, side || (item.is_some() && item == chosen));
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_text::names::literal_name;
    use eden_client::inventory::naming::NoTables;
    use eden_client::inventory::{HighDetail, InventoryUpdate, ItemData};
    use eden_ui::game::{FaceHeights, ScaleInputs, UiScale, UiScaleLevel};

    use super::*;

    /// A material (type `0xb`, flags `0x20`): its description is the type
    /// statement (`naming::describe`).
    const MATERIAL: u32 = 1;
    /// A plain weapon: no codes, flags or value, so no description.
    const PLAIN: u32 = 2;

    fn tree() -> Tree {
        let res = Resources::synthetic(FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        });
        Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ))
    }

    fn put(host: &mut InventoryHost, item: u32, item_type: u8, flags: u32) {
        assert!(host.store.apply(InventoryUpdate::Detail {
            item,
            data: ItemData {
                item_type,
                flags,
                ..ItemData::default()
            },
            formula: 0,
            salvageable: 0,
            high: Some(HighDetail {
                model_id: 0,
                count: 1,
                name: literal_name("A"),
                codes: Vec::new(),
            }),
        }));
    }

    fn descriptions(host: &InventoryHost) -> Vec<bool> {
        host.tip
            .shown
            .as_ref()
            .map_or_else(Vec::new, |(_, _, texts)| {
                texts
                    .iter()
                    .flatten()
                    .map(|t| t.description.is_some())
                    .collect()
            })
    }

    /// A hovered item holds its name and description; the two-item tip one
    /// pair per item; moving off releases every handle.
    #[test]
    fn the_tip_holds_names_and_descriptions() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = InventoryHost::default();
        put(&mut host, MATERIAL, 0xb, 0x20);
        put(&mut host, PLAIN, 2, 0);
        let owner = Rect::new(10.0, 10.0, 40.0, 40.0);

        let one = Some((TipItems::One(MATERIAL), owner));
        host.hover_tip(&mut tree, &mut service, one, &NoTables);
        assert_eq!(descriptions(&host), [true]);
        assert_eq!(service.wires(), 2);

        let dual = Some((TipItems::Dual(MATERIAL, PLAIN), owner));
        host.hover_tip(&mut tree, &mut service, dual, &NoTables);
        assert_eq!(descriptions(&host), [true, false]);
        assert_eq!(service.wires(), 3);

        host.hover_tip(&mut tree, &mut service, None, &NoTables);
        assert!(host.tip.shown.is_none());
        assert_eq!(service.wires(), 0);
    }

    /// An item that changes under the pointer has its texts made again; one
    /// that does not keeps them. **Fails if** the tip follows the id alone.
    #[test]
    fn a_changed_item_renews_its_shown_tip() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = InventoryHost::default();
        put(&mut host, PLAIN, 2, 0);
        let one = Some((TipItems::One(PLAIN), Rect::new(10.0, 10.0, 40.0, 40.0)));
        let name = |host: &InventoryHost| {
            let (_, _, texts) = host.tip.shown.as_ref().expect("a tip");
            texts[0].as_ref().map(|t| t.name)
        };
        host.hover_tip(&mut tree, &mut service, one, &NoTables);
        assert_eq!(descriptions(&host), [false]);
        let first = name(&host);
        host.hover_tip(&mut tree, &mut service, one, &NoTables);
        assert_eq!(name(&host), first, "the same item: nothing made again");
        put(&mut host, PLAIN, 0xb, 0x20);
        host.hover_tip(&mut tree, &mut service, one, &NoTables);
        assert_eq!(descriptions(&host), [true], "the changed item's");
        assert_eq!(service.wires(), 2, "the old texts went back");
    }

    /// A line per non-empty list, Common first, each
    /// label the `EdenText` and each name the client's string. Catches a
    /// swapped label or an empty line drawn.
    #[test]
    fn salvage_lines_label_each_non_empty_list() {
        let none = Default::default();
        let high = trader_quotes::HIGH_PRICE_THRESHOLD;
        assert!(salvage_lines(None, &none, high).is_empty());
        let key = |l: &LabelText| match l {
            LabelText::Client(slot) => slot.key(),
            LabelText::Authored(_) | LabelText::Piece(_) => panic!("a client label"),
        };
        let eden = |text| StringKey::Eden { text, num: None };
        let info = SalvageInfo {
            common: vec![0x9df],
            rare: vec![0x9e0, 0x9e1],
        };
        let lines = salvage_lines(Some(&info), &none, high);
        assert_eq!(lines.len(), 2);
        assert_eq!(key(&lines[0].label), eden(EdenText::QolSalvageCommon));
        assert_eq!(key(&lines[1].label), eden(EdenText::QolSalvageRare));
        let names: Vec<_> = lines[1].names.iter().map(key).collect();
        assert_eq!(names, [StringKey::Id(0x9e0), StringKey::Id(0x9e1)]);
        let rare_only = SalvageInfo {
            common: Vec::new(),
            rare: vec![0x9e0],
        };
        let lines = salvage_lines(Some(&rare_only), &none, high);
        assert_eq!(lines.len(), 1);
        assert_eq!(key(&lines[0].label), eden(EdenText::QolSalvageRare));
    }

    /// GWToolbox's `ItemTooltipModule.cpp` 153–157: with
    /// `show_trader_value_for_mats` off no material is looked up (so no
    /// quote is ever requested) and no value is shown; on, each value lands
    /// on its own name, abbreviated, a price above 1000 marked high. Catches a
    /// lookup while off, a value on the wrong line, or the threshold off by
    /// one.
    #[test]
    fn trader_values_ask_nothing_while_off_and_label_each_material() {
        let def = FormulaDef {
            materials: [6, 27]
                .into_iter()
                .map(|element| eden_client::vendor::craft::Material { element, count: 1 })
                .collect(),
            ..FormulaDef::default()
        };
        let name = |e: u32| Some(0x9000 + e);
        let mut asked = 0_u32;
        let mut lookup = |_| {
            asked += 1;
            Some(5)
        };
        let off = trader_values(Some(&def), name, PriceSwitches::default(), &mut lookup);
        assert_eq!(off, [Vec::new(), Vec::new()]);
        let on = PriceSwitches {
            trader_value_for_mats: true,
            ..PriceSwitches::default()
        };
        let shown = trader_values(Some(&def), name, on, &mut lookup);
        assert_eq!(shown, [vec![Some(5)], vec![Some(5)]]);
        assert_eq!(asked, 2, "looked up only while on, once per material");

        let info = SalvageInfo {
            common: vec![0x9df],
            rare: vec![0x9e0, 0x9e1],
        };
        let values = [vec![Some(40)], vec![Some(1001), None]];
        let high = trader_quotes::HIGH_PRICE_THRESHOLD;
        let lines = salvage_lines(Some(&info), &values, high);
        let shown = |l: &SalvageLine| -> Vec<Option<(String, bool)>> {
            l.values
                .iter()
                .map(|v| v.as_ref().map(|v| (v.text.clone(), v.high)))
                .collect()
        };
        assert_eq!(shown(&lines[0]), [Some(("40g".to_owned(), false))]);
        assert_eq!(shown(&lines[1]), [Some(("1.001k".to_owned(), true)), None]);
        let at = salvage_lines(Some(&info), &[vec![Some(1000)], Vec::new()], high);
        assert_eq!(shown(&at[0]), [Some(("1k".to_owned(), false))]);
        // The threshold is the pref's.
        let at = salvage_lines(Some(&info), &[vec![Some(40)], Vec::new()], 30);
        assert_eq!(shown(&at[0]), [Some(("40g".to_owned(), true))]);
    }

    /// `AppendPriceInfo` 262–279: both mods' prices, the second
    /// dropped when it names the first's mod, a material's "Trader Value",
    /// nothing without a quote. **Fails if** the duplicate is kept, a 0
    /// price shown, or the subject lost.
    #[test]
    fn the_price_lines_follow_append_price_info() {
        use eden_client::qol::trader_quotes::ItemPrice;
        let p = |price, name| Some(ItemPrice { price, name });
        let two = [
            p(750, Some("Rune of Vitae")),
            p(2450, Some("Rune of Attunement")),
        ];
        assert_eq!(
            price_lines(|i| two[i]),
            [("Rune of Vitae", 750), ("Rune of Attunement", 2450)]
        );
        let same = [p(750, Some("Rune of Vitae")), p(750, Some("Rune of Vitae"))];
        assert_eq!(price_lines(|i| same[i]), [("Rune of Vitae", 750)]);
        let material = [p(120, None), None];
        assert_eq!(
            price_lines(|i| material[i]),
            [(trader_quotes::TRADER_VALUE, 120)]
        );
        assert_eq!(price_lines(|_| None), []);
        assert_eq!(price_lines(|i| [p(0, None), None][i]), []);
    }
}
