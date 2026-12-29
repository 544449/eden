//! GWToolbox's compiled-out selling windows in the world
//! (`eden_ui::game::market_shop`): "My Shop", opened by the game Market
//! window's "My Shop" (which starts the shop, `Market::open_shop`), and the
//! "Add Shop Item" / "Edit Shop Item" window. While My Shop is shown the
//! market's session stays connected (`ShouldConnect`).
//!
//! - **My Shop** (`DrawMyShopWindow`): "Verified" when the shop has a uuid
//!   and certifies the current character's name, else "Verify Shop"
//!   (`askPlayerCertification`); each item's name, "x\<quantity>" and its
//!   first price; "Edit" loads that item, "Add Item" an empty one; "Close"
//!   or the close box hides it (the item window stays, as GWToolbox's).
//! - **The item window** (`DrawEditItemWindow`): the typed name looks up
//!   the market's orders for it; "Save" stores the fields into the item
//!   (a new one is a sell order of the shop's player) and sends the shop;
//!   "Remove Item" removes it and sends the shop; "Cancel" closes.
//!
//! The players' names and offers are personal data: never logged.

use eden_client::eden_text::{EdenText, template};
use eden_client::qol::party_search::literal_text;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_client::web_feeds::market::shop::{MarketShop, ShopEdit};
use eden_client::web_feeds::market::{Currency, Market, MarketItem, OrderType, Price};
use eden_feeds::wire_release::release_all;
use eden_ui::game::market_shop::{
    GREEN, GREY, MyShopAction, MyShopWindow, ORANGE, ShopFields, ShopItemAction, ShopItemWindow,
    ShopRowView,
};
use eden_ui::game::{Notify, Tree, Unit};

use super::super::WorldUi;
use super::market_window::{currency_name, first_currency, offer_line};

/// My Shop's shot page: invented items, not verified.
pub const SHOT_MY_SHOP_PAGE: &str = "hud_market_my_shop";
/// The item window's shot page: an invented item and invented orders.
pub const SHOT_ITEM_PAGE: &str = "hud_market_shop_item";
/// The item window opened by the inventory's "Sell Item on GWMarket": an
/// invented weapon as a new item, My Shop not shown.
pub const SHOT_SELL_PAGE: &str = "hud_market_sell_item";

/// The item window and what it edits.
#[derive(Debug)]
struct ItemEdit {
    window: ShopItemWindow,
    /// `editing_item_index`: `None` a new item.
    index: Option<usize>,
    /// `editing_item` as loaded.
    edit: ShopEdit,
    /// The description box as opened: unedited, the loaded text is kept.
    opened_description: Vec<u16>,
    handles: Vec<WireHandle>,
    built: Option<(String, Vec<MarketItem>)>,
    /// The screen it was opened on: another reopens it, fields kept.
    screen: [Unit; 2],
}

/// One click.
#[derive(Clone, Copy, Debug)]
enum Click {
    Shop(MyShopAction),
    Item(ShopItemAction),
}

/// The windows' state.
#[derive(Debug, Default)]
pub struct MarketShopHost {
    /// `show_my_shop_window`.
    shown: bool,
    /// The window, the language and the screen it was built for.
    window: Option<(MyShopWindow, Language, [Unit; 2])>,
    handles: Vec<WireHandle>,
    built: Option<(bool, MarketShop)>,
    item: Option<ItemEdit>,
    clicks: Vec<Click>,
    /// A shot page asked for (its invented market).
    pub shot: Option<&'static str>,
}

impl MarketShopHost {
    /// "My Shop" was clicked.
    pub(super) fn show(&mut self) {
        self.shown = true;
    }

    /// `show_my_shop_window`.
    pub(super) const fn shown(&self) -> bool {
        self.shown
    }

    /// A shot page: My Shop, or the item window over it.
    pub fn open_shot(&mut self, page: &'static str) {
        self.shot = Some(page);
        self.shown = page != SHOT_SELL_PAGE;
    }

    /// A shot page's windows closed; their names go at the next frame.
    pub fn close_shot(&mut self, tree: &mut Tree) {
        self.shot = None;
        self.shown = false;
        if let Some(mut item) = self.item.take() {
            item.window.close(tree);
            self.handles.append(&mut item.handles);
        }
        if let Some((w, ..)) = self.window.take() {
            w.close(tree);
        }
        self.built = None;
    }

    /// A notify on either window; `true` when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        if let Some(a) = self.item.as_ref().and_then(|i| i.window.on_notify(tree, n)) {
            self.clicks.push(Click::Item(a));
            return true;
        }
        if let Some(a) = self.window.as_ref().and_then(|(w, ..)| w.on_notify(n)) {
            self.clicks.push(Click::Shop(a));
            return true;
        }
        false
    }

    fn close_shop(&mut self, tree: &mut Tree, service: &mut StringService) {
        if let Some((w, ..)) = self.window.take() {
            w.close(tree);
        }
        release_all(service, self.handles.drain(..));
        self.built = None;
    }

    fn close_item(&mut self, tree: &mut Tree, service: &mut StringService, state: &mut Market) {
        if let Some(mut item) = self.item.take() {
            item.window.close(tree);
            release_all(service, item.handles.drain(..));
        }
        state.edit_closed();
    }

    fn open_item(&mut self, tree: &mut Tree, index: Option<usize>, edit: ShopEdit) {
        let fields = ShopFields {
            name: edit.name.encode_utf16().collect(),
            description: edit.description.encode_utf16().collect(),
            quantity: whole(edit.price.quantity),
            currency: usize::try_from(edit.price.currency.wire().min(3)).unwrap_or(0),
            price: whole(edit.price.price),
        };
        let window = ShopItemWindow::open(tree, index.is_none(), &fields);
        let opened_description = window.fields(tree).description;
        self.item = Some(ItemEdit {
            window,
            index,
            edit,
            opened_description,
            handles: Vec::new(),
            built: None,
            screen: tree.scale().screen,
        });
    }

    /// `CheckPendingAddToSell`'s end: `listing` loaded as a new item
    /// (`editing_item_index = 0xffffffff`) and the item window shown.
    fn sell(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        state: &mut Market,
        listing: Option<ShopEdit>,
    ) {
        if let Some(edit) = listing {
            self.close_item(tree, service, state);
            self.open_item(tree, None, edit);
        }
    }

    /// The item window rebuilt on this screen, the typed fields kept.
    fn reopen_item(&mut self, tree: &mut Tree, service: &mut StringService) {
        let Some(mut item) = self.item.take() else {
            return;
        };
        let fields = item.window.fields(tree);
        item.window.close(tree);
        release_all(service, item.handles.drain(..));
        item.window = ShopItemWindow::open(tree, item.index.is_none(), &fields);
        item.built = None;
        item.screen = tree.scale().screen;
        self.item = Some(item);
    }

    /// The edited listing found again after a shop refresh (Eden's rule: a
    /// listing has no id, so it is the one with the name and price it had
    /// when the window opened): one match, the edit follows it; none, or
    /// several with the edited place not among them, the item window closes
    /// without saving.
    fn follow_listing(&mut self, tree: &mut Tree, service: &mut StringService, state: &mut Market) {
        let Some(item) = self.item.as_mut() else {
            return;
        };
        let Some(index) = item.index else {
            return;
        };
        match find_listing(&state.shop().items, index, &item.edit) {
            Some(found) => item.index = Some(found),
            None => self.close_item(tree, service, state),
        }
    }

    /// The clicks against `state`; `now_unix` stamps a new item.
    fn apply(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        state: &mut Market,
        now_unix: u64,
    ) {
        self.follow_listing(tree, service, state);
        for click in std::mem::take(&mut self.clicks) {
            match click {
                Click::Shop(MyShopAction::Verify) => state.ask_certification(),
                Click::Shop(MyShopAction::Close) => self.shown = false,
                Click::Shop(MyShopAction::Add) => {
                    self.close_item(tree, service, state);
                    self.open_item(tree, None, ShopEdit::default());
                }
                Click::Shop(MyShopAction::Edit(i)) => {
                    let Some(item) = state.shop().items.get(i) else {
                        continue;
                    };
                    let edit = ShopEdit::load(item);
                    self.close_item(tree, service, state);
                    self.open_item(tree, Some(i), edit);
                }
                Click::Item(ShopItemAction::Consumed) => {}
                Click::Item(ShopItemAction::Save) => {
                    if let Some(item) = self.item.as_ref() {
                        let fields = item.window.fields(tree);
                        let edit = saved(item, &fields);
                        state.store_item(item.index, &edit, now_unix);
                    }
                    self.close_item(tree, service, state);
                }
                Click::Item(ShopItemAction::Remove) => {
                    if let Some(i) = self.item.as_ref().and_then(|i| i.index) {
                        state.remove_item(i);
                    }
                    self.close_item(tree, service, state);
                }
                Click::Item(ShopItemAction::Cancel) => self.close_item(tree, service, state),
            }
        }
    }

    /// The windows in step with `state`: My Shop opened or closed with
    /// `shown`, its rows rebuilt when the shop or the status changed; the
    /// item window's name looked up and its orders rebuilt.
    #[allow(
        clippy::similar_names,
        clippy::float_cmp,
        reason = "a screen size compared with the one built for"
    )]
    fn sync(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        state: &mut Market,
        player: Option<&str>,
    ) {
        let language = service.language();
        // Rows fitted to the screen's height: another screen rebuilds them.
        let screen = tree.scale().screen;
        let stale = |&(_, l, s): &(MyShopWindow, Language, [Unit; 2])| l != language || s != screen;
        if self.window.as_ref().is_some_and(stale) || !self.shown {
            self.close_shop(tree, service);
        }
        if self.shown && self.window.is_none() {
            self.window = Some((MyShopWindow::open(tree), language, screen));
            // The item window stays over My Shop.
            if let Some(item) = self.item.as_ref() {
                tree.raise_top_level(item.window.window);
            }
        }
        if self.item.as_ref().is_some_and(|i| i.screen != screen) {
            self.reopen_item(tree, service);
        }
        let word = |t: EdenText| template(t, language);
        if let Some((window, ..)) = self.window.as_mut() {
            let shop = state.shop();
            let verified = !shop.uuid.is_empty() && player.is_some_and(|p| shop.is_certified(p));
            if self.built.as_ref() != Some(&(verified, shop.clone())) {
                release_all(service, self.handles.drain(..));
                let handles = &mut self.handles;
                let mut submit = |text: &str| submit(service, handles, text);
                let rows: Vec<ShopRowView> = shop
                    .items
                    .iter()
                    .map(|i| ShopRowView {
                        name: submit(&i.item.name),
                        quantity: submit(
                            &word(EdenText::MarketShopQuantityCell)
                                .replace("%num1%", &i.item.quantity.to_string()),
                        ),
                        price: submit(&price_cell(word, i.item.prices.first())),
                    })
                    .collect();
                window.set_status(tree, verified);
                window.set_rows(tree, &rows);
                self.built = Some((verified, shop.clone()));
            }
        }
        let Some(item) = self.item.as_mut() else {
            return;
        };
        let name = String::from_utf16_lossy(&item.window.fields(tree).name);
        state.edit_name(&name);
        let (matched, orders) = state.edit_orders();
        let now = (matched.to_owned(), orders.to_vec());
        if item.built.as_ref() == Some(&now) {
            return;
        }
        release_all(service, item.handles.drain(..));
        let lines = order_lines(word, &now.0, &now.1);
        let handles = &mut item.handles;
        let keyed: Vec<(StringKey, Option<[u8; 4]>)> = lines
            .iter()
            .map(|(text, colour)| (submit(service, handles, text), *colour))
            .collect();
        item.window.set_lines(tree, &keyed);
        item.built = Some(now);
    }
}

/// A text for the service, its handle kept.
fn submit(service: &mut StringService, handles: &mut Vec<WireHandle>, text: &str) -> StringKey {
    literal_text(text).map_or(StringKey::Id(0), |w| {
        let h = service.submit_wire(w);
        handles.push(h);
        StringKey::Wire(h)
    })
}

/// `%.0f` of a non-negative field, saturating.
#[allow(clippy::cast_precision_loss, reason = "clamped first")]
fn whole(v: f32) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "%.0f of a clamped, non-negative value"
    )]
    let n = v.max(0.0).round().min(u32::MAX as f32) as u32;
    n
}

/// `DrawShopItem`'s price: `%.0f %s` (empty without one).
fn price_cell<'a>(word: impl Fn(EdenText) -> &'a str, price: Option<&Price>) -> String {
    price.map_or_default(|p| format!("{:.0} {}", p.price, word(currency_name(p.currency))))
}

/// The place of the listing `opened` was loaded from: `at` while it still
/// has that name and price, else the one listing that has them; `None`
/// when none or several do (several identical listings cannot be told apart).
fn find_listing(
    items: &[eden_client::web_feeds::market::shop::ShopItem],
    at: usize,
    opened: &ShopEdit,
) -> Option<usize> {
    let same = |i: &eden_client::web_feeds::market::shop::ShopItem| {
        let now = ShopEdit::load(i);
        now.name == opened.name && now.price == opened.price
    };
    if items.get(at).is_some_and(same) {
        return Some(at);
    }
    let mut found = items
        .iter()
        .enumerate()
        .filter(|(_, i)| same(i))
        .map(|(n, _)| n);
    match (found.next(), found.next()) {
        (Some(n), None) => Some(n),
        _ => None,
    }
}

/// Save: the fields into the loaded item (an unedited description kept as
/// loaded).
fn saved(item: &ItemEdit, fields: &ShopFields) -> ShopEdit {
    let mut edit = item.edit.clone();
    edit.name = String::from_utf16_lossy(&fields.name);
    if fields.description != item.opened_description {
        edit.description = String::from_utf16_lossy(&fields.description);
    }
    #[allow(clippy::cast_precision_loss, reason = "a typed whole number")]
    let (quantity, price) = (fields.quantity as f32, fields.price as f32);
    edit.price = Price {
        currency: Currency::from_wire(u32::try_from(fields.currency).unwrap_or(0)),
        quantity,
        price,
    };
    edit.clamp();
    edit
}

/// `DrawEditWindowMatchingOrders`: the lines and their colours.
fn order_lines<'a>(
    word: impl Fn(EdenText) -> &'a str,
    matched: &str,
    orders: &[MarketItem],
) -> Vec<(String, Option<[u8; 4]>)> {
    let line = |t: EdenText, c| (word(t).to_owned(), c);
    if matched.is_empty() {
        return vec![line(EdenText::MarketShopEnterName, Some(GREY))];
    }
    let mut out = vec![
        line(EdenText::MarketShopPricesFor, None),
        (matched.to_owned(), None),
    ];
    if orders.is_empty() {
        out.push(line(EdenText::MarketShopLoading, None));
        return out;
    }
    let mut sorted: Vec<&MarketItem> = orders.iter().collect();
    sorted.sort_by(|a, b| {
        first_currency(a)
            .cmp(&first_currency(b))
            .then(a.price_per().total_cmp(&b.price_per()))
    });
    let mut any = false;
    for (kind, header, colour, wants) in [
        (
            OrderType::Sell,
            EdenText::MarketSellOrders,
            GREEN,
            EdenText::MarketWantsToSell,
        ),
        (
            OrderType::Buy,
            EdenText::MarketBuyOrders,
            ORANGE,
            EdenText::MarketWantsToBuy,
        ),
    ] {
        let mut first = true;
        for o in sorted
            .iter()
            .filter(|o| o.order_type == kind && o.is_valid())
        {
            if first {
                out.push(line(header, Some(colour)));
                first = false;
                any = true;
            }
            out.push((o.player.clone(), None));
            if let Some(w) = o.weapon.as_ref().filter(|_| o.has_weapon_details()) {
                let mut details = word(EdenText::MarketShopRequirement)
                    .replace("%num1%", &w.requirement.to_string())
                    .replace("%str1%", &w.attribute);
                if w.inscribable {
                    details.push_str(", ");
                    details.push_str(word(EdenText::MarketShopInscribable));
                }
                out.push((details, None));
            }
            for l in o.description.lines().filter(|l| !l.is_empty()) {
                out.push((l.to_owned(), None));
            }
            // The "(.. each)" part on its own grey line (GWToolbox's
            // `TextDisabled` after `SameLine`): one line clips the column.
            let t = word(wants);
            match t.rfind(" (") {
                Some(i) => {
                    let (head, tail) = t.split_at(i);
                    out.push((offer_line(&word, head, o), None));
                    let tail = tail.get(1..).unwrap_or_default();
                    out.push((offer_line(&word, tail, o), Some(GREY)));
                }
                None => out.push((offer_line(&word, t, o), None)),
            }
        }
    }
    if !any {
        out.push(line(EdenText::MarketShopNoOrders, Some(GREY)));
    }
    out
}

/// The shot pages' market: an invented shop and invented orders.
fn shot_market() -> Market {
    let mut m = Market::new();
    m.open_shop();
    m.on_event(concat!(
        r#"["RefreshShop",{"player":"Sample Seller","uuid":"shot","items":["#,
        r#"{"name":"Glob of Ectoplasm","orderType":0,"quantity":25,"lastRefresh":1000,"#,
        r#""prices":[{"type":0,"quantity":1,"price":10}]},"#,
        r#"{"name":"Zaishen Key","orderType":0,"quantity":5,"lastRefresh":1000,"#,
        r#""prices":[{"type":1,"quantity":1,"price":2}]},"#,
        r#"{"name":"Crystalline Sword","description":"Req. 9 Swordsmanship","orderType":0,"#,
        r#""quantity":1,"lastRefresh":1000,"prices":[{"type":3,"quantity":1,"price":1}]}]}]"#
    ));
    m.on_event(r#"["GetAvailableOrders",{"Glob of Ectoplasm":{"sellWeek":3,"buyWeek":1}}]"#);
    m
}

/// The sell page's listing: an invented weapon's texts through the
/// inventory's rules.
fn shot_sell_listing() -> ShopEdit {
    use eden_client::web_feeds::market::WeaponDetails;
    use eden_client::web_feeds::market::shop::{SellItem, item_description, item_name};
    let item = SellItem {
        weapon: true,
        inscribable: true,
        ..SellItem::default()
    };
    let description = concat!(
        "Slashing Dmg: 15-22\n",
        "<c=@ItemDull>Value: 100 gold\n",
        "(Requires 9 Swordsmanship)"
    );
    ShopEdit::for_item(
        (
            &item_name(item, "Crystalline Sword", "Crystalline Sword"),
            &item_description(item, description),
        ),
        Some(WeaponDetails {
            attribute: "Swordsmanship".to_owned(),
            requirement: 9,
            inscribable: true,
        }),
        false,
        1,
    )
}

/// The item window's shot orders, after its name was looked up.
const SHOT_ORDERS: &str = concat!(
    r#"["GetItemOrders",[{"name":"Glob of Ectoplasm","player":"Seller Bulk","orderType":0,"#,
    r#""quantity":50,"lastRefresh":1000,"prices":[{"type":0,"quantity":1,"price":450}]},"#,
    r#"{"name":"Glob of Ectoplasm","player":"Seller Keys","orderType":0,"quantity":10,"#,
    r#""lastRefresh":1000,"description":"Also trades in sets","#,
    r#""prices":[{"type":2,"quantity":1,"price":30}]},"#,
    r#"{"name":"Glob of Ectoplasm","player":"Buyer One","orderType":1,"quantity":20,"#,
    r#""lastRefresh":1000,"prices":[{"type":0,"quantity":1,"price":160}]}]]"#
);

impl WorldUi {
    /// One frame of My Shop and the item window against the market's
    /// state (the driver's, else the offline one).
    pub(super) fn market_shop_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        let player = self.qol_player_name(None);
        // `time(nullptr)`.
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let host = &mut self.hud.market_window.shop;
        if let Some(page) = host.shot {
            let mut local = shot_market();
            if page == SHOT_ITEM_PAGE
                && host.item.is_none()
                && let Some(first) = local.shop().items.first()
            {
                let edit = ShopEdit::load(first);
                host.open_item(tree, Some(0), edit);
            }
            if page == SHOT_SELL_PAGE && host.item.is_none() {
                host.sell(tree, service, &mut local, Some(shot_sell_listing()));
            }
            host.apply(tree, service, &mut local, now_unix);
            local.edit_name("Glob of Ectoplasm");
            local.on_event(SHOT_ORDERS);
            host.sync(tree, service, &mut local, Some("Shot Player"));
            return;
        }
        // The inventory's "Sell Item on GWMarket": a new item.
        let mut listing = self.inventory_host.take_market_listing();
        let ran = self.web_feeds.with_market(|d| {
            host.sell(tree, service, &mut d.state, listing.take());
            host.apply(tree, service, &mut d.state, now_unix);
            host.sync(tree, service, &mut d.state, player.as_deref());
            d.state.shop().is_valid()
        });
        let valid = if let Some(valid) = ran {
            valid
        } else {
            let mut local = std::mem::take(&mut self.hud.market_window.local);
            let host = &mut self.hud.market_window.shop;
            host.sell(tree, service, &mut local, listing);
            host.apply(tree, service, &mut local, now_unix);
            host.sync(tree, service, &mut local, player.as_deref());
            let valid = local.shop().is_valid();
            self.hud.market_window.local = local;
            valid
        };
        self.inventory_host.set_market_shop(valid);
    }
}

#[cfg(test)]
mod tests;
