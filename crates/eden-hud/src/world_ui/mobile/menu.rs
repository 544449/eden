//! The mobile interface's menu (`eden_ui::game::mobile_hud::menu`): one page
//! window open at a time. A key or a Start menu item of any page closes the
//! open one; as in the client, a tap beside the page closes nothing. While
//! the interface is off nothing here acts.

use eden_ui::game::mobile_hud::menu::{self, OBSERVE_ACTION, open_pages, page_of};
use eden_ui::game::{Resources, Tree};

use super::super::WorldUi;
use super::super::shot_names::{
    HERO_TITLES_PAGE, HERO_WINDOW_PAGE, INVENTORY_POSSE_PAGE, PVP_ITEM_PAGE, SKILLS_WINDOW_PAGE,
};
use eden_feeds::ui_content::Content as _;
use eden_maps::maps_hud::mission::menu_shot::MenuShot;

/// The menu's shot pages, each with the page whose window it shows.
pub(in crate::world_ui) const SHOT_PAGES: [(&str, &str); 19] = [
    ("mobile_menu_friends", "hud_friends"),
    ("mobile_menu_guild", "hud_guild_roster"),
    ("mobile_menu_help", super::super::help_window::SHOT_PAGE),
    ("mobile_menu_hero", HERO_WINDOW_PAGE),
    ("mobile_menu_titles", HERO_TITLES_PAGE),
    ("mobile_menu_skills", SKILLS_WINDOW_PAGE),
    ("mobile_menu_inventory", INVENTORY_POSSE_PAGE),
    ("mobile_menu_observer", "hud_observer"),
    ("mobile_menu_quests", "hud_quest_log"),
    ("mobile_menu_score", "hud_score_chart"),
    ("mobile_menu_party", super::super::party_list::SHOT_PAGES[0]),
    // Not pages of the menu: the merchant, the rune trader, the `PvP` item and
    // the emblemer on the mobile interface (all but the `PvP` item by `…Mobile` forms).
    ("mobile_merchant", "itemtip_merchant"),
    ("mobile_rune_trader", "itemtip_rune_trader"),
    ("mobile_rune_trader_quote", "itemtip_rune_trader_quote"),
    ("mobile_rune_trader_sell", "itemtip_rune_trader_sell"),
    ("mobile_pvp_item", PVP_ITEM_PAGE),
    ("mobile_emblemer", "hud_emblemer"),
    ("mobile_hair_stylist", super::super::shot_pages::HAIR_PAGE),
    (
        "mobile_mercenary_roster",
        super::super::shot_pages::MERC_PAGE,
    ),
];
/// The inventory page with an item of the open bag chosen.
pub(in crate::world_ui) const SHOT_BAGS: &str = "mobile_menu_bags";
/// The storage's and the unclaimed items' pages, an item chosen.
pub(in crate::world_ui) const SHOT_STORAGE: &str = "mobile_menu_storage";
/// See [`SHOT_STORAGE`].
pub(in crate::world_ui) const SHOT_UNCLAIMED: &str = "mobile_menu_unclaimed";
/// The mission map's, whose window the maps' host has in the world.
pub(in crate::world_ui) const SHOT_MISSION: &str = "mobile_menu_mission";
/// The Options window's Graphics page, with the mobile interface's own size.
pub(in crate::world_ui) const SHOT_GRAPHICS: &str = "mobile_options_graphics";

/// The menu between frames.
#[derive(Debug, Default)]
pub(super) struct MenuHost {
    /// The open page closes on the next frame.
    pub(super) close: bool,
}

impl WorldUi {
    /// Opens the mission map's shot page.
    pub(in crate::world_ui) fn open_mission_shot(&mut self, tree: &mut Tree) {
        self.start_mobile_shot(tree);
        self.mobile.shot_mission = Some(MenuShot::open(tree));
    }

    /// `action` is a page's while a page is open: that page closes, whichever
    /// it is, and `action` opens nothing. `false` with the interface off.
    pub fn menu_closes(&mut self, tree: &Tree, action: u16) -> bool {
        if !tree.is_mobile() || page_of(action).is_none() || open_pages(tree).is_empty() {
            return false;
        }
        // It asks to leave then, which is no page.
        if action == OBSERVE_ACTION && self.observer() {
            return false;
        }
        self.mobile.menu.close = true;
        true
    }

    /// One frame: the last opened page wears the menu's frame, and any other
    /// page closes.
    pub(in crate::world_ui) fn menu_frame(&mut self, tree: &mut Tree, res: &mut Resources) {
        if !tree.is_mobile() {
            return;
        }
        self.inventory_host.mobile_side(tree, self.forms.as_ref());
        let close = std::mem::take(&mut self.mobile.menu.close);
        let mut pages = open_pages(tree);
        let shown = pages.pop_if(|_| !close);
        for (id, _) in pages {
            let closed = tree.close(id);
            self.on_notify(tree, res, closed);
            // Some hosts take theirs away only in their next frame.
            tree.set_shown(id, false);
        }
        let Some((id, page)) = shown else {
            return;
        };
        // A page placed by a mobile form takes that form's width.
        let width = page.form_width(self.forms.as_ref());
        if menu::dress(tree, id, page.title, width) {
            // The others lay out each frame after this.
            self.help.layout(tree, res);
            self.inventory_host.refresh_equip(tree, self.forms.as_ref());
        }
        if let Some(mission) = self.mobile.shot_mission.as_mut() {
            mission.frame(tree, res);
        }
    }
}
