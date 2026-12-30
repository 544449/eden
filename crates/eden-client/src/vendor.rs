//! The merchant window's model: the NPC service session's pages and the
//! price, quantity and reply rules of the vendor.
//!
//! | Here | Client |
//! |---|---|
//! | [`ServiceUpdate::Begin`] | The agent; a new session |
//! | [`ServiceUpdate::Items`] | The ids gather for the next page (assumed) |
//! | [`ServiceUpdate::Inventory`] → [`VendorEvent::Page`] | A page of `{service, factor, ids}`; the session is then no longer new and the list resets |
//! | [`ServiceUpdate::Success`] / [`ServiceUpdate::Error`] | Taken by the page of that service while it waits |
//! | [`buy_unit_price`] | The Buy page's unit price |
//! | [`buy_quantity`] | The Buy page's quantity range |
//! | [`quantity_set`], [`quantity_spin`], [`quantity_typed`] | The quantity box (form `[VnQuantity]`): setting it, its spinner (step 1) and its typed text (base 10) |
//! | [`sell_unit_price`] | The Sell page's unit price |
//! | [`sell_needs_confirm`] | A sale asks first when the item is customized or equipped, has `ItemData.flags & 0x20010`, or has a market cost |
//! | [`error_text`] | The error box's text |
//! | [`name_flags`] | The flags of an item row's name and description |
//!
//! The pages are the window's state: [`VendorSession::close`] drops them and
//! keeps the session's agent, as closing the client's window does.

/// The transaction ids the merchant window handles.
pub mod service {
    /// Buy.
    pub const BUY: u8 = 1;
    /// Craft.
    pub const CRAFT: u8 = super::craft::SERVICE;
    /// Sell.
    pub const SELL: u8 = 11;
    /// The trader's Buy page.
    pub const TRADE_BUY: u8 = 12;
    /// The trader's Sell page.
    pub const TRADE_SELL: u8 = 13;
    /// The weaponsmith's Customize page.
    pub const CUSTOMIZE: u8 = 4;
    /// The collector page (`super::collect`).
    pub const COLLECT: u8 = super::collect::SERVICE;
}

/// The Customize page's rules.
pub mod customize {
    /// `ItemData.flags` bit `0x0200_0000`: the item kind can be customized
    /// (assumed meaning).
    pub const FLAG_CUSTOMIZABLE: u32 = 0x0200_0000;
    /// The page's help.
    pub const HELP: u32 = 0x3d2;
    /// The Customize button and the tab (row 4).
    pub const ACTION: u32 = 0x3d1;
    /// A row's customized text.
    pub const CUSTOMIZED: u32 = 0x3d3;
    /// The success sound.
    pub const SOUND_SUCCESS: u32 = 144_762;

    /// The filter: a customizable kind, a single item (`quantity < 2`). The
    /// customized owner is not decoded, so every listed item counts as not yet
    /// customized.
    #[must_use]
    pub const fn can_customize(flags: u32, quantity: u16) -> bool {
        flags & FLAG_CUSTOMIZABLE != 0 && quantity < 2
    }

    /// The Customize button is enabled: an item chosen that can be customized,
    /// and gold for the flat `price`.
    #[must_use]
    pub const fn action_enabled(chosen: bool, can: bool, gold: u32, price: u32) -> bool {
        chosen && can && gold >= price
    }
}

pub mod acct_name;
pub mod bags;
pub mod collect;
pub mod craft;
// The faction donation page.
pub mod guild_faction;
pub mod guild_register;
pub mod guild_service;
pub mod guild_tabard;
// The skill trainer (service 10).
pub mod learn_skill;
pub mod trader;
pub mod unlock_hero;
pub mod unlock_item;
pub mod unlock_skill;

/// The text of the sale's confirm box, `%str1%` the item's name.
pub const SELL_CONFIRM_TEXT: u32 = 0x8dcf;
/// The confirm's yes.
pub const SELL_CONFIRM_YES: u32 = 0x19;
/// The confirm's no.
pub const SELL_CONFIRM_NO: u32 = 0x1a;
/// The error box's id on the Buy page; a new error replaces it.
pub const BUY_ERROR_CHILD: u32 = 7;
/// The same on the Sell page.
pub const SELL_ERROR_CHILD: u32 = 5;

/// The Buy page's success sound.
pub const SOUND_BUY_SUCCESS: u32 = 144_759;
/// The merchant Sell page's success sound; the trader's Sell page plays
/// [`SOUND_BUY_SUCCESS`] (`trader::SOUND_TRADE_SUCCESS`).
pub const SOUND_SELL_SUCCESS: u32 = 144_761;

/// The Buy quantity's cap for an item with [`FLAG_BUY_250`].
pub const BUY_MAX_STACKED: u32 = 250;
/// The Buy quantity's cap otherwise.
pub const BUY_MAX_SINGLE: u32 = 10;
/// `ItemData.flags & 0x80000`: the Buy quantity runs to [`BUY_MAX_STACKED`].
pub const FLAG_BUY_250: u32 = 0x8_0000;
/// `ItemData.flags & 0x20010`: a sale asks first.
pub const FLAG_SELL_CONFIRM: u32 = 0x2_0010;
/// The Sell page lists no item of this `ItemData` type.
pub const SELL_UNLISTED_TYPE: u8 = 6;
/// The price factor a page has before it asks.
pub const DEFAULT_FACTOR: f32 = 1.0;
/// The most ids one page gathers (Eden's bound: `132` carries 16 a message;
/// a merchant lists a few dozen).
pub const MAX_STOCK: usize = 512;

/// The name and description flags of a row and the detail without a count
/// override.
pub const NAME_FLAGS: u32 = 0x4d;
/// The same with a count override (the trader pages).
pub const NAME_FLAGS_COUNTED: u32 = 0x4f;

/// The flags for `count_override` (0: none).
#[must_use]
pub const fn name_flags(count_override: u32) -> u32 {
    if count_override == 0 {
        NAME_FLAGS
    } else {
        NAME_FLAGS_COUNTED
    }
}

/// The client's float-to-unsigned: `roundf` (half away from zero), then truncation.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the client's float-to-unsigned conversion"
)]
fn float_to_unsigned(v: f32) -> u32 {
    v.round() as u32
}

/// The float-to-unsigned of `2 · factor · value`, in `f32` (`p = factor ·
/// (float)value; p + p`).
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "the client's (float)value")]
pub fn buy_unit_price(factor: f32, value: u32) -> u32 {
    let p = factor * value as f32;
    float_to_unsigned(p + p)
}

/// The float-to-unsigned of `(float)value`: the Sell page applies no factor.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "the client's (float)value")]
pub fn sell_unit_price(value: u32) -> u32 {
    float_to_unsigned(value as f32)
}

/// The Buy quantity box's range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuyQuantity {
    /// The most.
    pub max: u32,
    /// Whether the box shows (`affordable > 1`).
    pub shown: bool,
}

/// A free item is affordable without bound, else `max(1, gold / unit)`; the cap
/// is 250 or 10 by [`FLAG_BUY_250`].
#[must_use]
pub fn buy_quantity(unit: u32, gold: u32, flags: u32) -> BuyQuantity {
    let affordable = gold.checked_div(unit).map_or(u32::MAX, |n| n.max(1));
    let cap = if flags & FLAG_BUY_250 == 0 {
        BUY_MAX_SINGLE
    } else {
        BUY_MAX_STACKED
    };
    BuyQuantity {
        max: affordable.min(cap),
        shown: affordable > 1,
    }
}

/// Setting the quantity: `value` in `[step, max]` rounded down to a multiple of
/// `step`, anything else (0, past the maximum) the maximum.
#[must_use]
pub const fn quantity_set(value: u32, step: u32, max: u32) -> u32 {
    if value <= max
        && step <= value
        && let Some(rem) = value.checked_rem(step)
    {
        value.saturating_sub(rem)
    } else {
        max
    }
}

/// The quantity edit's text as the quantity box reads it (base 10): empty is 0,
/// past `u32` the most (both then [`quantity_set`]'s maximum).
#[must_use]
pub fn quantity_typed(units: &[u16]) -> u32 {
    units
        .iter()
        .take_while(|&&u| (u16::from(b'0')..=u16::from(b'9')).contains(&u))
        .fold(0u32, |n, &u| {
            n.saturating_mul(10)
                .saturating_add(u32::from(u.saturating_sub(u16::from(b'0'))))
        })
}

/// The quantity box's spinner: the top arrow (`up`) adds one step, the bottom
/// one takes one off (below one step: the step), then [`quantity_set`]; the
/// bottom arrow at one step wraps to the maximum.
#[must_use]
pub const fn quantity_spin(value: u32, step: u32, max: u32, up: bool) -> u32 {
    let next = if up {
        value.saturating_add(step)
    } else if step <= value {
        value.saturating_sub(step)
    } else {
        step
    };
    quantity_set(next, step, max)
}

/// Buy is enabled while `total <= gold`.
#[must_use]
pub const fn can_afford(total: u32, gold: u32) -> bool {
    total <= gold
}

/// The sale asks first for a customized item, an equipped one, one flagged
/// [`FLAG_SELL_CONFIRM`], or one with a market cost.
#[must_use]
pub const fn sell_needs_confirm(
    flags: u32,
    equipped: bool,
    customized: bool,
    market_cost: u32,
) -> bool {
    customized || equipped || flags & FLAG_SELL_CONFIRM != 0 || market_cost != 0
}

/// A page's success sound, `None` for a page without one.
#[must_use]
pub const fn success_sound(service: u8) -> Option<u32> {
    match service {
        service::BUY => Some(SOUND_BUY_SUCCESS),
        service::SELL => Some(SOUND_SELL_SUCCESS),
        service::CRAFT => Some(craft::SOUND_SUCCESS),
        service::CUSTOMIZE => Some(customize::SOUND_SUCCESS),
        service::COLLECT => Some(collect::SOUND_SUCCESS),
        _ => None,
    }
}

/// The error box's text id.
#[must_use]
pub const fn error_text(service: u8, error: u32) -> u32 {
    /// The fallback (`0x43c`).
    const OTHER: u32 = 0x43c;
    match error {
        1 => 0xe593,
        2 => match service {
            0 => 0xe592,
            8 => 0x409,
            _ => OTHER,
        },
        3 => 0x43b,
        5 => 0x43d,
        6 => 0x43e,
        7 => 0x440,
        8 => 0x441,
        9 => 0x43f,
        10 => 0x41f,
        11 => 0x428,
        12 => 0x40b,
        14 => 0x40a,
        15 => 0x443,
        17 => 0x442,
        18 => 0x444,
        19 => 0x445,
        _ => OTHER,
    }
}

/// One service message, from the link's feed.
#[derive(Clone, Debug, PartialEq)]
pub enum ServiceUpdate {
    /// `196 ServiceBegin`.
    Begin {
        /// The NPC.
        agent: u32,
    },
    /// `132 ItemList`: stock ids for the next page.
    Items(Vec<u32>),
    /// `195 ServiceBasic(service, value)`: the Customize page, `value` its flat
    /// price, or a merchant's Sell page after its stock.
    Basic {
        /// The transaction id.
        service: u8,
        /// The flat price.
        value: u32,
    },
    /// `197 ServiceCollect(service, text)`: the collector page over the
    /// gathered list (the trophy first, then the rewards) and its coded text.
    Collect {
        /// The transaction id.
        service: u8,
        /// The page's text; `None` when it does not validate.
        text: Option<crate::ui_strings::WireText>,
    },
    /// `202 ServiceInventory(service, factor)`: a page.
    Inventory {
        /// The transaction id.
        service: u8,
        /// The price factor.
        factor: f32,
    },
    /// `205 ServiceTrade(service, catalog, count, …)`: a trader page.
    Trade {
        /// `TRADE_BUY` or `TRADE_SELL`.
        service: u8,
        /// The trade catalog id.
        catalog: u32,
        /// The third field (the rows' count override).
        count: u32,
    },
    /// `249 ValueList`: values for the gathered ids.
    Values(Vec<u32>),
    /// `134 ItemValueListFinalize(service)`: the trader's list
    /// (assumed).
    ValueListFinalize {
        /// The transaction id.
        service: u8,
    },
    /// `247 TradeQuote(item, price)`.
    Quote {
        /// The item.
        item: u32,
        /// The price.
        price: u32,
    },
    /// `204 ServiceSuccess`.
    Success {
        /// The transaction id.
        service: u8,
    },
    /// `198 ServiceError`.
    Error {
        /// The transaction id.
        service: u8,
        /// The transaction error.
        error: u32,
    },
}

/// What an update did, for the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VendorEvent {
    /// A page was added; `new` when it opens a new window.
    Page {
        /// Its index.
        index: usize,
        /// The first page of a session.
        new: bool,
    },
    /// The waiting page of `service` succeeded: play `sound`.
    Succeeded {
        /// The transaction id.
        service: u8,
        /// The file id, if the page has one.
        sound: Option<u32>,
    },
    /// An order the session itself makes (a trader's cancel on a new list).
    Send(TransactCommand),
    /// The trader's list or quote changed: redraw.
    Traded,
    /// The waiting page of `service` failed: show `text`.
    Failed {
        /// The transaction id.
        service: u8,
        /// [`error_text`].
        text: u32,
    },
    /// A trader page's asked quote or transaction failed
    /// ([`trader::TraderPage::on_error`]).
    TraderFailed {
        /// The transaction id.
        service: u8,
        /// The box and the cancel.
        failure: trader::TraderFailure,
    },
}

/// One tab page.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The transaction id.
    pub service: u8,
    /// The price factor.
    pub factor: f32,
    /// The stock (the Buy page's rows).
    pub items: Vec<u32>,
    /// A transaction was sent and has no answer yet.
    pub pending: bool,
    /// The trader's state, on a `TRADE_BUY` / `TRADE_SELL` page.
    pub trader: Option<trader::TraderPage>,
    /// The Customize page's flat price; 0 on the others.
    pub price: u32,
    /// The collector page's trophy (the list's first id; 0: none, the reward is
    /// free) and text; `None` on the others. `items` are its rewards.
    pub collect: Option<(u32, Option<crate::ui_strings::WireText>)>,
}

/// A merchant order's give quantities go NULL when no stack is given or every
/// given `(quantity, count)` goes whole (each given quantity equals its item's
/// count); one partial stack keeps the array. With NULL receive quantities too,
/// the client sends `CtoS 74` (no quantity arrays), else `77`.
#[must_use]
pub fn gives_whole_stacks(give: impl IntoIterator<Item = (u8, u16)>) -> bool {
    give.into_iter()
        .all(|(quantity, count)| u16::from(quantity) == count)
}

/// A merchant order: with per-item quantities (`CtoS 77`), or none (`CtoS 74`)
/// as [`gives_whole_stacks`] reduces them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactCommand {
    /// Buy: give `gold`, receive `quantity` of `item`.
    Buy {
        /// The stock item.
        item: u32,
        /// How many (at most [`BUY_MAX_STACKED`]).
        quantity: u8,
        /// `quantity · unit`.
        gold: u32,
    },
    /// Sell: give `quantity` of `item`, receive `gold` (no receive quantities).
    Sell {
        /// The player's item.
        item: u32,
        /// How many.
        quantity: u8,
        /// `quantity · unit`.
        gold: u32,
        /// The whole stack goes ([`gives_whole_stacks`]): `CtoS 74`.
        whole: bool,
    },
    /// Craft (`craft::craft_order`): give `gold` and the material `stacks` (each
    /// [`craft::GIVE_QTY`]), receive `quantity` of `item` (`CtoS 77`, service
    /// [`service::CRAFT`]).
    Craft {
        /// The offered item.
        item: u32,
        /// How many.
        quantity: u8,
        /// `def.gold · quantity`.
        gold: u32,
        /// The given stacks; `count` of them.
        stacks: [u32; craft::MAX_GIVE_STACKS],
        /// How many of `stacks` go.
        count: u8,
    },
    /// A trader's quote request (`CtoS 76`, flag 0): the Buy page receives
    /// `item`, the Sell page gives it.
    Quote {
        /// `TRADE_BUY` or `TRADE_SELL`.
        service: u8,
        /// The item.
        item: u32,
    },
    /// The Sell page's price check (`CtoS 76`, flag 1): give `count` items.
    PriceCheck {
        /// The items.
        items: [u32; trader::PRICE_CHECK_ITEMS],
        /// How many of `items` go.
        count: u8,
    },
    /// Buy or sell at the quote (`CtoS 74`, no quantities).
    Quoted {
        /// `TRADE_BUY` or `TRADE_SELL`.
        service: u8,
        /// The item.
        item: u32,
        /// The quoted price.
        price: u32,
    },
    /// The Priest's Unlock (`unlock_item::UnlockItemPage::buy`): give nothing,
    /// receive one of `item` (`CtoS 77`, service [`unlock_item::SERVICE`]).
    UnlockItem {
        /// The offered item.
        item: u32,
    },
    /// Customize: give the flat `gold` and `item`, no quantity arrays, receive
    /// nothing (service [`service::CUSTOMIZE`]).
    Customize {
        /// The player's item.
        item: u32,
        /// The page's price.
        gold: u32,
    },
    /// Exchange (`collect::exchange_order`): give no gold and `count` trophy
    /// `stacks` at their `quantities`, receive one `reward` (NULL receive
    /// quantities; service [`service::COLLECT`]).
    Collect {
        /// The chosen reward.
        reward: u32,
        /// The given stacks.
        stacks: [u32; craft::MAX_GIVE_STACKS],
        /// How many of each.
        quantities: [u8; craft::MAX_GIVE_STACKS],
        /// How many of `stacks` go.
        count: u8,
        /// Every given stack goes whole, or none is given (the free
        /// reward; [`gives_whole_stacks`]): `CtoS 74`.
        whole: bool,
    },
    /// `CtoS 75`: a held or asked quote dropped.
    Cancel {
        /// The transaction id.
        service: u8,
    },
}

impl TransactCommand {
    /// The merchant window's orders: Buy / Sell / Craft
    /// as `CtoS 77`, with one item and its quantity; the trader's quote and
    /// price check as `76`, its buy / sell at the quote as `74`, its cancel as
    /// `75`.
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one arm per transact command")]
    pub fn order(self) -> eden_orders::TransactOrder {
        use TransactCommand as C;
        use eden_orders::{TransactOrder as O, TransactSide};
        let one = |item: u32, quantity: u8| {
            let mut side = TransactSide {
                count: 1,
                ..TransactSide::default()
            };
            side.items[0] = item;
            side.quantities[0] = quantity;
            side
        };
        let gold = |gold: u32| TransactSide {
            gold,
            ..TransactSide::default()
        };
        // `vendor::gives_whole_stacks`: no quantity arrays (`74`), else `77`.
        let order = |transaction, give, recv, whole: bool| {
            if whole {
                O::Transact {
                    transaction,
                    give,
                    recv,
                }
            } else {
                O::Quantity {
                    transaction,
                    give,
                    recv,
                }
            }
        };
        match self {
            C::Buy {
                item,
                quantity,
                gold: price,
            } => O::Quantity {
                transaction: service::BUY,
                give: gold(price),
                recv: one(item, quantity),
            },
            C::Sell {
                item,
                quantity,
                gold: price,
                whole,
            } => order(service::SELL, one(item, quantity), gold(price), whole),
            // Craft: no give quantities, so each goes as 1.
            C::Craft {
                item,
                quantity,
                gold: price,
                stacks,
                count,
            } => {
                let mut give = TransactSide {
                    gold: price,
                    count,
                    items: stacks,
                    ..TransactSide::default()
                };
                for q in give.quantities.iter_mut().take(usize::from(count)) {
                    *q = craft::GIVE_QTY;
                }
                O::Quantity {
                    transaction: service::CRAFT,
                    give,
                    recv: one(item, quantity),
                }
            }
            // Receive quantity 1.
            C::UnlockItem { item } => O::Quantity {
                transaction: unlock_item::SERVICE,
                give: TransactSide::default(),
                recv: one(item, 1),
            },
            // Exchange: the trophy stacks at their quantities for one reward (on `77`
            // the NULL receive quantities go as 1).
            C::Collect {
                reward,
                stacks,
                quantities,
                count,
                whole,
            } => {
                let give = TransactSide {
                    count,
                    items: stacks,
                    quantities,
                    ..TransactSide::default()
                };
                order(service::COLLECT, give, one(reward, 1), whole)
            }
            // A quote: the Buy page receives the item, the Sell page gives it.
            C::Quote { service: s, item } => {
                let (give, recv) = if s == service::TRADE_BUY {
                    (TransactSide::default(), one(item, 0))
                } else {
                    (one(item, 0), TransactSide::default())
                };
                O::Propose {
                    transaction: s,
                    flag: 0,
                    give,
                    recv,
                }
            }
            C::PriceCheck { items, count } => O::Propose {
                transaction: service::TRADE_SELL,
                flag: 1,
                give: TransactSide {
                    count,
                    items,
                    ..TransactSide::default()
                },
                recv: TransactSide::default(),
            },
            // No quantity arrays: `74`.
            C::Quoted {
                service: s,
                item,
                price,
            } => {
                let (give, recv) = if s == service::TRADE_BUY {
                    (gold(price), one(item, 0))
                } else {
                    (one(item, 0), gold(price))
                };
                O::Transact {
                    transaction: s,
                    give,
                    recv,
                }
            }
            // Customize: give the price and the item, no quantity arrays,
            // receive nothing.
            C::Customize { item, gold: price } => O::Transact {
                transaction: service::CUSTOMIZE,
                give: TransactSide {
                    gold: price,
                    ..one(item, 0)
                },
                recv: TransactSide::default(),
            },
            C::Cancel { service: s } => O::Cancel { transaction: s },
        }
    }
}

/// The session (the agent, whether it is new) and the open window's pages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VendorSession {
    agent: Option<u32>,
    is_new: bool,
    gathering: Vec<u32>,
    values: Vec<u32>,
    pages: Vec<Page>,
}

impl VendorSession {
    /// The NPC of the last `196`.
    #[must_use]
    pub const fn agent(&self) -> Option<u32> {
        self.agent
    }

    /// The open window's pages, in tab order.
    #[must_use]
    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// `132 ItemList` and `224 SkillList`: `ids` join the one list the next
    /// page takes. A session's begin leaves it alone.
    pub fn gather(&mut self, ids: &[u32]) {
        let room = MAX_STOCK.saturating_sub(self.gathering.len());
        self.gathering.extend(ids.iter().take(room));
    }

    /// The gathered list, which then starts empty: the skill trainer's page
    /// takes it, and the finalizes that end a list for another page (`133`,
    /// `225`) drop it.
    pub fn take_gathered(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.gathering)
    }

    /// One message.
    #[allow(clippy::too_many_lines, reason = "one arm per service message")]
    pub fn apply(&mut self, update: ServiceUpdate) -> Option<VendorEvent> {
        match update {
            ServiceUpdate::Begin { agent } => {
                self.agent = Some(agent);
                self.is_new = true;
                None
            }
            ServiceUpdate::Items(ids) => {
                self.gather(&ids);
                None
            }
            ServiceUpdate::Inventory { service, factor } => {
                // A new session's window replaces the old.
                let new = std::mem::take(&mut self.is_new);
                if new {
                    self.pages.clear();
                }
                self.pages.push(Page {
                    service,
                    factor,
                    items: std::mem::take(&mut self.gathering),
                    pending: false,
                    trader: None,
                    price: 0,
                    collect: None,
                });
                Some(VendorEvent::Page {
                    index: self.pages.len().saturating_sub(1),
                    new,
                })
            }
            // The gathered list must not be empty: its first id is the trophy,
            // the rest the rewards.
            ServiceUpdate::Collect { service, text } if service == service::COLLECT => {
                let mut list = std::mem::take(&mut self.gathering);
                if list.is_empty() {
                    return None;
                }
                let trophy = list.remove(0);
                let new = std::mem::take(&mut self.is_new);
                if new {
                    self.pages.clear();
                }
                self.pages.push(Page {
                    service,
                    factor: DEFAULT_FACTOR,
                    items: list,
                    pending: false,
                    trader: None,
                    price: 0,
                    collect: Some((trophy, text)),
                });
                Some(VendorEvent::Page {
                    index: self.pages.len().saturating_sub(1),
                    new,
                })
            }
            // Eden keeps a `195` page only for Customize and Sell (the others'
            // pages are not drawn).
            ServiceUpdate::Basic { service, value }
                if matches!(service, service::CUSTOMIZE | service::SELL) =>
            {
                let new = std::mem::take(&mut self.is_new);
                if new {
                    self.pages.clear();
                }
                self.pages.push(Page {
                    service,
                    factor: DEFAULT_FACTOR,
                    items: Vec::new(),
                    pending: false,
                    trader: None,
                    price: value,
                    collect: None,
                });
                Some(VendorEvent::Page {
                    index: self.pages.len().saturating_sub(1),
                    new,
                })
            }
            // Eden keeps a `205` page only for the trader's services.
            ServiceUpdate::Trade {
                service,
                catalog,
                count,
            } if matches!(service, service::TRADE_BUY | service::TRADE_SELL) => {
                let new = std::mem::take(&mut self.is_new);
                if new {
                    self.pages.clear();
                }
                self.pages.push(Page {
                    service,
                    factor: DEFAULT_FACTOR,
                    items: Vec::new(),
                    pending: false,
                    trader: Some(trader::TraderPage::opened(service, catalog, count)),
                    price: 0,
                    collect: None,
                });
                Some(VendorEvent::Page {
                    index: self.pages.len().saturating_sub(1),
                    new,
                })
            }
            ServiceUpdate::Basic { .. }
            | ServiceUpdate::Trade { .. }
            | ServiceUpdate::Collect { .. } => None,
            ServiceUpdate::Values(values) => {
                let room = MAX_STOCK.saturating_sub(self.values.len());
                self.values.extend(values.into_iter().take(room));
                None
            }
            ServiceUpdate::ValueListFinalize { service } => {
                let ids = std::mem::take(&mut self.gathering);
                let values = std::mem::take(&mut self.values);
                let page = self.trader_mut(service)?;
                Some(
                    page.set_list(&ids, &values)
                        .map_or(VendorEvent::Traded, VendorEvent::Send),
                )
            }
            ServiceUpdate::Quote { item, price } => {
                let taken = self
                    .pages
                    .iter_mut()
                    .filter_map(|p| p.trader.as_mut())
                    .any(|t| t.on_quote(item, price));
                taken.then_some(VendorEvent::Traded)
            }
            ServiceUpdate::Success { service } if self.trader_mut(service).is_some() => {
                let sound = self.trader_mut(service)?.on_success()?;
                Some(VendorEvent::Succeeded {
                    service,
                    sound: Some(sound),
                })
            }
            ServiceUpdate::Success { service } => {
                self.settle(service)?;
                Some(VendorEvent::Succeeded {
                    service,
                    sound: success_sound(service),
                })
            }
            ServiceUpdate::Error { service, error } if self.trader_mut(service).is_some() => {
                let failure = self.trader_mut(service)?.on_error(error)?;
                Some(VendorEvent::TraderFailed { service, failure })
            }
            ServiceUpdate::Error { service, error } => {
                self.settle(service)?;
                Some(VendorEvent::Failed {
                    service,
                    text: error_text(service, error),
                })
            }
        }
    }

    /// The trader page of `service`.
    pub fn trader_mut(&mut self, service: u8) -> Option<&mut trader::TraderPage> {
        self.pages
            .iter_mut()
            .find(|p| p.service == service)
            .and_then(|p| p.trader.as_mut())
    }

    /// Clears the pending bit of `service`'s page; `None` when no page of
    /// it waits (the reply is then ignored).
    fn settle(&mut self, service: u8) -> Option<()> {
        let page = self
            .pages
            .iter_mut()
            .find(|p| p.service == service && p.pending)?;
        page.pending = false;
        Some(())
    }

    /// Buy clicked on page `index`: `quantity` of `item` at `value`. `None` for
    /// a page that is not a Buy page, an item not in its stock, or no quantity.
    pub fn buy(
        &mut self,
        index: usize,
        item: u32,
        quantity: u8,
        value: u32,
    ) -> Option<TransactCommand> {
        let page = self.pages.get_mut(index)?;
        if page.service != service::BUY || !page.items.contains(&item) || quantity == 0 {
            return None;
        }
        let gold = buy_unit_price(page.factor, value).saturating_mul(u32::from(quantity));
        page.pending = true;
        Some(TransactCommand::Buy {
            item,
            quantity,
            gold,
        })
    }

    /// Sell on page `index`: `quantity` of the player's `item` at `value`, of
    /// its `count`.
    pub fn sell(
        &mut self,
        index: usize,
        item: u32,
        (quantity, count): (u8, u16),
        value: u32,
    ) -> Option<TransactCommand> {
        let page = self.pages.get_mut(index)?;
        if page.service != service::SELL || quantity == 0 {
            return None;
        }
        let gold = sell_unit_price(value).saturating_mul(u32::from(quantity));
        page.pending = true;
        Some(TransactCommand::Sell {
            item,
            quantity,
            gold,
            whole: gives_whole_stacks([(quantity, count)]),
        })
    }

    /// Customize clicked on page `index` for the player's `item`: the page's
    /// price and the item; the page waits. `None` for a page that is not
    /// Customize.
    pub fn customize(&mut self, index: usize, item: u32) -> Option<TransactCommand> {
        let page = self.pages.get_mut(index)?;
        if page.service != service::CUSTOMIZE {
            return None;
        }
        page.pending = true;
        Some(TransactCommand::Customize {
            item,
            gold: page.price,
        })
    }

    /// Exchange clicked on page `index` for `reward`, giving `give`
    /// (`collect::exchange_order`) out of the trophy `stacks` (`(id, count)`);
    /// the page waits. `None` for a page that is not the collector's, a reward
    /// it does not offer, or more stacks than one order carries.
    pub fn collect(
        &mut self,
        index: usize,
        reward: u32,
        give: &[(u32, u8)],
        stacks: &[(u32, u16)],
    ) -> Option<TransactCommand> {
        let page = self.pages.get_mut(index)?;
        if page.service != service::COLLECT
            || !page.items.contains(&reward)
            || give.len() > craft::MAX_GIVE_STACKS
        {
            return None;
        }
        // A stack not in `stacks` counts 0, as the count of an
        // unknown item: not whole.
        let whole = gives_whole_stacks(give.iter().map(|&(id, q)| {
            let count = stacks
                .iter()
                .find(|&&(s, _)| s == id)
                .map_or(0, |&(_, c)| c);
            (q, count)
        }));
        let mut ids = [0; craft::MAX_GIVE_STACKS];
        let mut quantities = [0; craft::MAX_GIVE_STACKS];
        for ((stack, quantity), &(id, q)) in ids.iter_mut().zip(&mut quantities).zip(give) {
            *stack = id;
            *quantity = q;
        }
        page.pending = true;
        Some(TransactCommand::Collect {
            reward,
            stacks: ids,
            quantities,
            count: u8::try_from(give.len()).ok()?,
            whole,
        })
    }

    /// Craft clicked on page `index` for `quantity` of its offered `item`
    /// (`craft::craft_order`); the page waits when an order goes. `None` for a
    /// page that is not the crafter's, an item it does not offer, or no
    /// quantity.
    pub fn craft(
        &mut self,
        index: usize,
        item: u32,
        quantity: u8,
        def: &craft::FormulaDef,
        multiplier: u32,
        cache: &craft::ElementCache,
    ) -> Option<craft::CraftClick> {
        let page = self.pages.get_mut(index)?;
        if page.service != service::CRAFT || !page.items.contains(&item) || quantity == 0 {
            return None;
        }
        let click = craft::craft_order(item, quantity, def, multiplier, cache);
        if matches!(click, craft::CraftClick::Order(_)) {
            page.pending = true;
        }
        Some(click)
    }

    /// The window closed (Exit, or the interaction dialogs closing): its pages
    /// go; the session's agent stays. Nothing is sent.
    pub fn close(&mut self) {
        self.pages.clear();
        self.gathering.clear();
        self.values.clear();
    }

    /// A new instance: everything goes.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests;
