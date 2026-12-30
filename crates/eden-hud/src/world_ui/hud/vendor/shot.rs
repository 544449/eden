//! The merchant window's shot pages: **invented** stock and prices over the
//! store's own items, and the pointer put on a row for its item tip.

use eden_client::inventory::naming::{self, ItemTables};
use eden_client::player_stats::STATS;
use eden_client::skill::{SkillFlags, SkillId};
use eden_client::skillbar::data::SkillRows;
use eden_client::ui_strings::StringService;
use eden_client::vendor::learn_skill as rules;
use eden_client::vendor::trader;
use eden_client::vendor::{self, ServiceUpdate, service};
use eden_ui::game::Tree;

use super::learn_skill::TrainerInputs;
use super::{VendorHost, unlock_hero, unlock_item};

impl VendorHost {
    /// A shot page's end: the session over and its window closed, nothing
    /// sent (the next page opens with no merchant left over).
    pub fn close_shot(&mut self, tree: &mut Tree) {
        self.session.close();
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        // The Priest's unlock page and the faction page (their own windows).
        self.unlock.close_shot(tree);
        self.learn.close_shot(tree);
        self.faction.close_shot(tree);
        self.dirty = true;
    }

    /// The offline shot (`EDEN_UI_INGAME_VENDOR`, **invented** stock from the
    /// store's own items): a Buy and a Sell page.
    pub fn seed_shot(&mut self, stock: Vec<u32>) {
        for u in [
            ServiceUpdate::Begin { agent: 0 },
            ServiceUpdate::Items(stock),
            ServiceUpdate::Inventory {
                service: service::BUY,
                factor: vendor::DEFAULT_FACTOR,
            },
            ServiceUpdate::Inventory {
                service: service::SELL,
                factor: vendor::DEFAULT_FACTOR,
            },
        ] {
            self.apply(u);
        }
        self.selected = Some(0);
    }

    /// The rune trader shot (**invented** list): a trader's Buy
    /// page of `catalog` over `stock`, each row priced 100.
    pub fn seed_shot_trader(&mut self, stock: Vec<u32>, catalog: u32) {
        let values = vec![100; stock.len()];
        for u in [
            ServiceUpdate::Begin { agent: 0 },
            ServiceUpdate::Trade {
                service: service::TRADE_BUY,
                catalog,
                count: 0,
            },
            ServiceUpdate::Items(stock),
            ServiceUpdate::Values(values),
            ServiceUpdate::ValueListFinalize {
                service: service::TRADE_BUY,
            },
        ] {
            self.apply(u);
        }
    }

    /// The rune trader shot with its Sell page too, that page up
    /// (**invented**: the same catalog).
    pub fn seed_shot_trader_sell(&mut self, stock: Vec<u32>, catalog: u32) {
        self.seed_shot_trader(stock, catalog);
        for u in [
            ServiceUpdate::Trade {
                service: service::TRADE_SELL,
                catalog,
                count: 0,
            },
            ServiceUpdate::ValueListFinalize {
                service: service::TRADE_SELL,
            },
        ] {
            self.apply(u);
        }
        self.active = 1;
    }

    /// The quote shot: the active page's first drawn row chosen and its
    /// quote asked, then answered with [`SHOT_QUOTE_PRICE`] (**invented**).
    /// `false` while no row is drawn yet. The asked order is the shot's own
    /// and is dropped.
    pub fn shot_quote(&mut self) -> bool {
        let Some(row) = self.drawn.first().copied() else {
            return false;
        };
        self.selected = Some(0);
        self.selected_id = Some(row.id);
        self.quote();
        self.orders.clear();
        self.apply(ServiceUpdate::Quote {
            item: row.id,
            price: SHOT_QUOTE_PRICE,
        });
        true
    }
}

/// The quote shot's price (**invented**).
const SHOT_QUOTE_PRICE: u32 = 100;

impl crate::world_ui::WorldUi {
    /// The in-game shot's merchant (`crate::ingame_shot`): the carried
    /// items as an invented Buy stock, and the Sell page; projected at once.
    pub fn seed_shot_vendor(&mut self, tree: &mut Tree, service: &mut StringService) {
        let stock = self.inventory_host.carried_items();
        self.hud.vendor.seed_shot(stock);
        let skills = self.skill_host.data();
        let tables: &dyn ItemTables = skills.as_ref().map_or(&naming::NoTables, |s| s);
        self.vendor_frame(tree, service, tables);
    }

    /// The item tip pages' merchant or trader and the Priest's pages
    /// closed (a shot page's end).
    pub(in crate::world_ui) fn close_item_tip_shot(&mut self, tree: &mut Tree) {
        let priest = std::mem::take(&mut self.priest_items_shot);
        if self.item_tip_shot.take().is_some() || priest {
            self.hud.vendor.close_shot(tree);
        }
    }

    /// An item tip shot page: the shot items
    /// (`InventoryHost::shot_item_tips`) in a storage pane or as the
    /// merchant's / rune trader's list, the window opened through its host.
    pub fn open_item_tip_shot(&mut self, tree: &mut Tree, kind: ItemTipShot) {
        let ids = self
            .inventory_host
            .shot_item_tips(tree, self.forms.as_ref());
        match kind {
            // Open afresh at each scale (a second toggle closes it).
            ItemTipShot::Storage => {
                if !self.inventory_host.toggle_storage(tree) {
                    self.inventory_host.toggle_storage(tree);
                }
            }
            ItemTipShot::Merchant => self.hud.vendor.seed_shot(ids),
            ItemTipShot::RuneTrader | ItemTipShot::RuneTraderQuoted => self
                .hud
                .vendor
                .seed_shot_trader(ids, trader::catalog::RUNES),
            ItemTipShot::RuneTraderSell => self
                .hud
                .vendor
                .seed_shot_trader_sell(ids, trader::catalog::RUNES),
        }
        self.item_tip_shot = Some((kind, false));
    }

    /// The Priest's item page shot: the fixture's details into
    /// the store, the dialog's messages into the host, the Unlock Item tab
    /// shown with the third row selected; with `heroes` the shot's hero list
    /// after `195 {14}`, the Unlock Hero tab with Tahlkora (3) selected.
    pub fn open_priest_items_shot(&mut self, tree: &mut Tree, heroes: bool) {
        /// The shot's selected hero (Tahlkora).
        const SHOT_HERO: u16 = 3;
        self.inventory_host.pump(
            tree,
            self.forms.as_ref(),
            unlock_item::priest_item_details(),
        );
        let mut messages = unlock_item::priest_service_messages();
        // `120` comes after `196` and `195 {14}`.
        messages.insert(2, unlock_hero::shot_hero_list());
        for m in messages {
            self.hud.vendor.pump(&m);
        }
        if heroes {
            self.hud.vendor.unlock.show_heroes_for_shot(SHOT_HERO);
        } else {
            self.hud
                .vendor
                .unlock
                .show_items_for_shot(unlock_item::PRIEST_FIRST_ITEM + 2);
        }
        self.priest_items_shot = true;
    }

    /// The skill trainer's page shot: an **invented** Warrior/Ritualist, a
    /// third of the skills known, a third unlocked on the account. The first
    /// row, a known skill, is chosen and the cost is covered; with `short` one
    /// neither known nor unlocked is, and both the gold and the skill point
    /// are missing.
    pub fn open_trainer_shot(&mut self, short: bool) {
        /// The most rows of the shot.
        const ROWS: usize = 60;
        /// The Warrior and the Ritualist.
        const PROFESSIONS: (u8, u8) = (1, 8);
        /// The skill points spent before.
        const SPENT: i32 = 5;
        let table = self.skill_host.data();
        let skills: Vec<u32> = table.as_ref().map_or_else(Vec::new, |t| {
            (1..u32::try_from(t.len()).unwrap_or(0))
                .filter(|&id| {
                    t.row(SkillId(id)).is_some_and(|r| {
                        (r.profession == PROFESSIONS.0 || r.profession == PROFESSIONS.1)
                            && r.name != 0
                            && r.flags & SkillFlags::PVP_ALIASED == 0
                    })
                })
                .take(ROWS)
                .collect()
        });
        let known = skills.iter().step_by(3).map(|&s| SkillId(s)).collect();
        let words = skills
            .iter()
            .zip([0, rules::UNLOCKED_BIT, 0].into_iter().cycle())
            .map(|(s, unlocked)| s | unlocked)
            .collect();
        let points = i32::from(!short);
        let mut stats = [0; STATS];
        for (at, value) in [
            (rules::POINTS_STAT, points),
            (rules::TOTAL_POINTS_STAT, points.saturating_add(SPENT)),
        ] {
            if let Some(stat) = stats.get_mut(at) {
                *stat = value;
            }
        }
        self.hud.vendor.learn.open_shot(
            words,
            TrainerInputs {
                table,
                known,
                stats: Some(stats),
                professions: Some(PROFESSIONS),
                ..TrainerInputs::default()
            },
            if short { 10 } else { 5_000 },
            skills.get(2).copied().filter(|_| short),
        );
        self.priest_items_shot = true;
    }

    /// The item tip shot's frame, from the shot's string hook (a
    /// shot runs no world frame): the merchant's window follows its host,
    /// and once open the pointer goes to the first slot or row yielding a
    /// tip (a scan in 4-px steps; the tip then follows it).
    #[allow(clippy::many_single_char_names, reason = "the screen rect's terms")]
    pub fn item_tip_shot_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        const STEP_PX: f32 = 4.0;
        // The Priest's item page follows its host.
        if self.priest_items_shot {
            let skills = self.skill_host.data();
            let tables: &dyn ItemTables = skills.as_ref().map_or(&naming::NoTables, |s| s);
            self.vendor_frame(tree, service, tables);
        }
        let Some((kind, hovered)) = self.item_tip_shot else {
            return;
        };
        if kind != ItemTipShot::Storage {
            self.vendor_frame(tree, service, &naming::NoTables);
        }
        if hovered {
            return;
        }
        let [w, h] = tree.scale().screen;
        let k = tree.scale().px_per_unit;
        let mut y = 1.0;
        while y < h * k {
            let mut x = 1.0;
            while x < w * k {
                tree.input(eden_ui::game::GameInput::PointerMoved([x, y]));
                let found = match kind {
                    ItemTipShot::Storage => self.inventory_host.hovered_item(tree).is_some(),
                    _ => self.hud.vendor.tip_item(tree).is_some(),
                };
                if found {
                    self.item_tip_shot = Some((kind, true));
                    // The quoted page: the settled page's first row quoted
                    // now, then drawn with the quote held.
                    if kind == ItemTipShot::RuneTraderQuoted && self.hud.vendor.shot_quote() {
                        self.vendor_frame(tree, service, &naming::NoTables);
                    }
                    return;
                }
                x += STEP_PX;
            }
            y += STEP_PX;
        }
    }
}

/// The item tip shot pages' windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemTipShot {
    /// The storage window's first pane.
    Storage,
    /// The merchant's Buy page.
    Merchant,
    /// The rune trader's Buy page.
    RuneTrader,
    /// The rune trader's Buy page with a quote held (invented).
    RuneTraderQuoted,
    /// The rune trader's Sell page.
    RuneTraderSell,
}
