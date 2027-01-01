//! The world UI's shot pages (`Content::shot_page`, `EDEN_UI_SHOT_PAGES`):
//! each page's opening, one function per page or page group, and the
//! dispatch over the page names (`WorldUi::shot_pages`' list, in
//! `super`).
//!
//! Eden-original wiring.

use super::shot_names::{
    ACCOUNT_INV_PAGE, ACTIVE_QUEST_PAGE, ALCOHOL_PAGE, ARMORY_MATCH_PAGE, ARMORY_MIN_PAGE,
    ARMORY_MIX_PAGE, ARMORY_PAGE, ARMORY_PLAIN_PAGE, ARMORY_SELECTED_PAGE, ARMORY_STYLED_PAGE,
    ARMORY_UNNAMED_PAGE, ARMORY_WIDE_MARGIN, ARMORY_WIDE_PAGE, AUDIO_AUTO_MANY_PAGE,
    AUDIO_AUTO_PAGE, AUDIO_PAGE, AUDIO_RESIZED_PAGE, CHAT_COLOURS_LINES, CHAT_COLOURS_PAGE,
    CHAT_COLOURS_SET, CHAT_COLOURS_SET_PAGE, CINEMATIC_PAGE, COMPLETION_PAGE, DAILY_PAGE,
    DAMAGE_CONDITIONS_PAGE, DAMAGE_OFFSET_PAGE, DAMAGE_OVERLAY_PAGE, DAMAGE_PAGE,
    DOLL_DRESSED_PAGES, DOLL_HELD_ENV, DOLL_WORN_ENV, EFFECTS_TIMERS_PAGE, ENTER_PROMPT_PAGE,
    FAVOR_PAGE, HERO_ACCOUNT_PAGE, HERO_TITLES_PAGE, HERO_WINDOW_PAGE,
    INVENTORY_IDENTIFY_MENU_PAGE, INVENTORY_POSSE_HOVER_PAGE, INVENTORY_POSSE_PAGE,
    INVENTORY_SELL_MENU_PAGE, ITEM_TIP_PAGES, OPTIONS_HINT_PAGE, OPTIONS_SEARCH_PAGE,
    OPTIONS_SEARCH_QUERY, PCONS_COLLAPSED_PAGE, PCONS_PAGE, PICKERS_PAGE,
    PLAYBOOK_EDITOR_ARROWS_PAGE, PLAYBOOK_EDITOR_PAGE, PLAYBOOKS_DELETE_PAGE, PLAYBOOKS_PAGE,
    PRICE_TIP_PAGE, PRIEST_HEROES_PAGE, PRIEST_ITEMS_PAGE, PVP_ITEM_PAGE, SALVAGE_ALL_PAGE,
    SALVAGE_ALL_RUNNING_PAGE, SALVAGE_TIP_PAGE, SELECTED_PAGE_HOVER, SHOT_MATCH_COLOUR,
    SHOT_UPTIMES_MS, SKILLS_ALL_ATTRIBS_PAGE, SKILLS_DESCRIBED_PAGE, SKILLS_MENU_PAGE,
    SKILLS_SORT_PAGE, SKILLS_TEMPLATE_LINK_PAGE, SKILLS_TEMPLATES_LOAD_PAGE, SKILLS_TEMPLATES_PAGE,
    SKILLS_TEMPLATES_RENAME_PAGE, SKILLS_WINDOW_PAGE, TITLE_TRACK_PAGE, TRAINER_PAGE,
    TRAINER_SHORT_PAGE, TRANSACT_PAGE, TRANSACT_RUNNING_PAGE, doll_held_slots, doll_worn_kind,
};
use eden_client::agent_model::AgentKind;
use eden_client::skill::SkillData;
use eden_ui::game::party::{self, PartyWindow};
use eden_ui::game::skillbar::demo::SkillbarDemo;
use eden_ui::game::skillbar::slot::SlotOverlay;
use eden_ui::game::{Resources, Tree};

use eden_feeds::ui_content::Content;

use super::{WorldUi, agent_dialogue, auto_sends, hud, proximity, unlock_blurb};

/// The page drawn from the user's own exe.
const REAL_PAGE: usize = 1;
/// The party window page (`eden_ui::game::party::demo_view`).
const PARTY_PAGE: usize = 2;
/// The Inventory dialog with its doll: the developer appearance
/// word, nothing worn (the pregame default character's).
const DOLL_PAGE: usize = 3;
const DOLL_APPEARANCE: u32 = 0x10_0000;
/// The hair stylist's page (invented credits, the developer character).
pub(super) const HAIR_PAGE: &str = "hud_hair_stylist";
/// The same with a hair style past the strip's first view picked and
/// scrolled into view.
pub(super) const HAIR_SCROLLED_PAGE: &str = "hud_hair_stylist_scrolled";
/// That page's hair style.
const HAIR_SCROLLED_PICK: u8 = 12;
/// The mercenary roster's page (invented slots and mercenaries, the
/// developer character, the free slot picked).
pub(super) const MERC_PAGE: &str = "hud_mercenary_roster";
/// The same with the first mercenary picked: its doll in its armour.
pub(super) const MERC_REGISTERED_PAGE: &str = "hud_mercenary_registered";
/// The Select Mission dialog's page (the first mission picked).
pub(super) const SELECT_MISSION_PAGE: &str = "hud_select_mission";
/// Its missions: arenas as the client's Zaishen Challenge list shows them
/// (Heroes' Crypt, D'Alessio Arena, then more arenas). The ids are arena maps
/// whose rows carry the "Annihilation" description.
const SELECT_MISSION_SHOT: [u16; 5] = [342, 339, 340, 341, 343];
/// The party window with a guild hall's "Guild Battle" button.
pub(super) const BATTLE_BUTTON_PAGE: &str = "hud_battle_button";
/// The battle guide's page (invented battles, a scrimmage picked).
pub(super) const BATTLE_GUIDE_PAGE: &str = "hud_battle_guide";
/// The same with a new challenge picked and its recipient typed.
pub(super) const BATTLE_GUIDE_NAME_PAGE: &str = "hud_battle_guide_name";
/// The same with an invented tournament to register for picked.
pub(super) const BATTLE_TOURNAMENT_PAGE: &str = "hud_battle_tournament";
/// The question before the registration.
pub(super) const BATTLE_REGISTER_PAGE: &str = "hud_battle_tournament_register";
/// The question before the withdrawal, over the registered guild's list.
pub(super) const BATTLE_WITHDRAW_PAGE: &str = "hud_battle_tournament_withdraw";
/// The invented tournament's name, a daily guild tournament's.
const BATTLE_TOURNAMENT_NAME: u32 = 0xf174;
/// The Dye dialog's page (two blue dyes, the developer character).
pub(super) const DYE_PAGE: &str = "hud_dye";
/// The dye's image: the demo inventory's dye's model file
/// (`inventory_feed::demo`, masked), blue.
const DYE_SHOT_FILE: u32 = 9_383;
const DYE_SHOT_COLOUR: u16 = 2;
/// The same dye's item flags.
const DYE_SHOT_FLAGS: u32 = 0x2108_0041;
/// The doll dragged a quarter turn (the doll's `-0.002` per pixel).
const TURNED_PAGE: usize = 4;
const QUARTER_TURN_DRAG: f32 = -785.0;
/// The Options window (F11) on its General, Eden (its General
/// section), Control and Interface tabs, then the Eden tab's other
/// sections and two long features: pages 5.. →
/// `None` a client tab, else the Eden tab's section and, for a
/// feature other than the section's first, the feature.
const OPTIONS_PAGE: usize = 5;
type Nest = eden_ui::game::options::nest::Feature;
type OptionsTab = (usize, Option<(usize, Option<Nest>)>);
const OPTIONS_TABS: [OptionsTab; 39] = [
    (0, None),
    (0, Some((0, None))),
    (3, None),
    (4, None),
    (0, Some((1, None))),
    (0, Some((2, None))),
    (0, Some((3, None))),
    (0, Some((4, None))),
    (0, Some((5, None))),
    (0, Some((6, None))),
    (0, Some((7, None))),
    (0, Some((8, None))),
    (0, Some((4, Some(Nest::Filter)))),
    (0, Some((7, Some(Nest::Timer)))),
    (0, Some((8, Some(Nest::Mods)))),
    (0, Some((2, Some(Nest::PartyWindow)))),
    (0, Some((5, Some(Nest::Inventory)))),
    // Chat > Chat colours (its colour fields).
    (0, Some((4, Some(Nest::Colours)))),
    // Graphics > Skill Range Rings.
    (0, Some((8, Some(Nest::SkillRings)))),
    // Graphics > Danger Rings.
    (0, Some((8, Some(Nest::DangerRings)))),
    // Graphics > Loot Beacons.
    (0, Some((8, Some(Nest::LootBeacons)))),
    // Graphics > Weather.
    (0, Some((8, Some(Nest::Weather)))),
    // Combat > Bonds (its per-bond boxes).
    (0, Some((3, Some(Nest::Bonds)))),
    // Maps > Travel (its layout rows).
    (0, Some((6, Some(Nest::Travel)))),
    // Maps > In-game rendering.
    (0, Some((6, Some(Nest::WorldRender)))),
    // Gameplay > Camera (the free camera's rows).
    (0, Some((1, Some(Nest::Camera)))),
    // Chat > Chat (font size, auto URL) and Chat >
    // Commands & aliases (the `/tb_setting` help).
    (0, Some((4, Some(Nest::Chat)))),
    (0, Some((4, Some(Nest::Commands)))),
    // General > Toolbox windows.
    (0, Some((0, Some(Nest::ToolboxWindows)))),
    // Maps > Pathfinding (the navmesh overlay's rows).
    (0, Some((6, Some(Nest::Pathfinding)))),
    // Audio > Text-to-speech.
    (0, Some((9, Some(Nest::Speech)))),
    // The pages rows moved to by subject: Gameplay > Auto actions, Party >
    // Hero panels, Items > Material prices, Maps > Minimap, Trackers >
    // Completion.
    (0, Some((1, Some(Nest::AutoActions)))),
    (0, Some((2, Some(Nest::HeroPanels)))),
    (0, Some((5, Some(Nest::MaterialPrices)))),
    (0, Some((6, Some(Nest::Minimap)))),
    (0, Some((7, Some(Nest::Completion)))),
    // Audio > Audio Settings (with the EAX row).
    (0, Some((9, Some(Nest::Audio)))),
    // Combat > Skill Monitor; Trackers > Duping.
    (0, Some((3, Some(Nest::SkillMonitor)))),
    (0, Some((7, Some(Nest::Duping)))),
];

/// Graphics > Weather at its end.
pub(super) const WEATHER_END_PAGE: &str = "options_eden_graphics_weather_end";
/// Control at its end: the pad rows.
pub(super) const CONTROL_PAD_PAGE: &str = "options_control_pad";
/// The client's Sound page, and at its end.
pub(super) const SOUND_PAGE: &str = "options_sound";
/// See [`SOUND_PAGE`].
pub(super) const SOUND_END_PAGE: &str = "options_sound_end";
/// Trackers > Latency (the widget's place and lock rows).
pub(super) const LATENCY_PAGE: &str = "options_eden_trackers_latency";
/// General > Text-to-speech at its end.
pub(super) const SPEECH_END_PAGE: &str = "options_eden_speech_end";
/// Trackers > Favor (`FavorTracker`'s rows).
pub(super) const FAVOR_OPTIONS_PAGE: &str = "options_eden_trackers_favor";
/// …with its "Reset" confirm open.
pub(super) const FAVOR_RESET_PAGE: &str = "options_eden_trackers_favor_reset";
/// Party & Builds > Reroll (its two lists).
pub(super) const REROLL_OPTIONS_PAGE: &str = "options_eden_party_reroll";
/// Items > Drops (the Drop Tracker's icon size).
pub(super) const DROPS_OPTIONS_PAGE: &str = "options_eden_items_drops";
/// Maps > Quests, on the quest path's line thickness (`LineWidthInput`).
pub(super) const QUESTS_OPTIONS_PAGE: &str = "options_eden_maps_quests";
/// Trackers > Daily Quests, on the GOTT count.
pub(super) const DAILY_OPTIONS_PAGE: &str = "options_eden_trackers_daily";
/// Items > Inventory, on Sort Inventory's equipment pack row.
pub(super) const SORT_OPTIONS_PAGE: &str = "options_eden_items_sort";
/// General > Hide names, on "Set own character name".
pub(super) const HIDE_NAMES_OPTIONS_PAGE: &str = "options_eden_general_hide_names";
/// General > Notifications at its end: "Send test notification" and an
/// outcome line (no backend in a shot: the missing window's).
pub(super) const NOTIFY_OPTIONS_PAGE: &str = "options_eden_general_notifications";
/// General > Widgets at its end ("Enable the following features:").
pub(super) const MODULES_OPTIONS_PAGE: &str = "options_eden_general_modules";
/// Graphics > Day and Night.
pub(super) const DAY_NIGHT_OPTIONS_PAGE: &str = "options_eden_graphics_day_night";
/// The Daily Quests window with Nicholas the Traveler's menu open.
pub(super) const DAILY_NICHOLAS_PAGE: &str = "daily_quests_nicholas_menu";
/// The settings share's export picker over invented items.
pub(super) const SHARE_EXPORT_PAGE: &str = "share_export";
/// The settings share's import window over an invented plan.
pub(super) const SHARE_IMPORT_PAGE: &str = "share_import";
/// The import window over an invented `GWToolbox` plan.
pub(super) const SHARE_TOOLBOX_IMPORT_PAGE: &str = "share_toolbox_import";
/// The first start's question about `GWToolbox`'s settings.
pub(super) const SHARE_TOOLBOX_PAGE: &str = "share_toolbox_ask";
/// The Daily Quests window with today's Zaishen Mission's menu open.
pub(super) const DAILY_MENU_PAGE: &str = "daily_quests_menu";
/// The Armory with the Head section's first piece's menu open.
pub(super) const ARMORY_MENU_PAGE: &str = "armory_menu";

/// The Options window's Graphics tab.
const GRAPHICS_TAB: usize = 1;
/// The Control tab.
const CONTROL_TAB: usize = 3;
/// The Skills and Hero window pages.
const SKILLS_PAGES: [&str; 12] = [
    SKILLS_WINDOW_PAGE,
    HERO_WINDOW_PAGE,
    HERO_TITLES_PAGE,
    HERO_ACCOUNT_PAGE,
    SKILLS_MENU_PAGE,
    SKILLS_DESCRIBED_PAGE,
    SKILLS_ALL_ATTRIBS_PAGE,
    SKILLS_TEMPLATES_PAGE,
    SKILLS_TEMPLATES_LOAD_PAGE,
    SKILLS_TEMPLATES_RENAME_PAGE,
    SKILLS_TEMPLATE_LINK_PAGE,
    SKILLS_SORT_PAGE,
];
/// The Armory pages.
const ARMORY_PAGES: [&str; 10] = [
    ARMORY_PAGE,
    ARMORY_MENU_PAGE,
    ARMORY_PLAIN_PAGE,
    ARMORY_STYLED_PAGE,
    ARMORY_UNNAMED_PAGE,
    ARMORY_MIX_PAGE,
    ARMORY_SELECTED_PAGE,
    ARMORY_MATCH_PAGE,
    ARMORY_WIDE_PAGE,
    ARMORY_MIN_PAGE,
];
/// The material price viewer's pages (filled in its frame).
const MATERIAL_PAGES: [&str; 4] = [
    hud::material_prices::SHOT_PAGE,
    hud::material_prices::SHOT_DYES_PAGE,
    hud::material_prices::SHOT_RUNES_PAGE,
    hud::material_prices::SHOT_HISTORY_PAGE,
];

impl WorldUi {
    /// `Content::shot_page`: every shot window closed, then page `page`
    /// (its name in `shot_pages`) opened.
    #[allow(clippy::too_many_lines, reason = "one arm per page")]
    pub(super) fn open_shot_page(&mut self, tree: &mut Tree, res: &mut Resources, page: usize) {
        self.close_shot_pages(tree);
        self.reset_shot_places(tree, page);
        self.bug_close(tree, res);
        self.help.close(tree);
        self.party_list.close(tree);
        // The HUD windows' pages (`hud::shot`).
        let name = self.shot_pages().get(page).copied().unwrap_or_default();
        self.hud.shot.language = Some(res.strings().language());
        // The template link's armour as a female character sees it, every
        // other page's as a male.
        res.set_icon_sex(u8::from(name == SKILLS_TEMPLATE_LINK_PAGE));
        // The name tags, drawn by `shot_names` (`tag_rules_shot_frame`).
        self.tag_rules_shot = name == super::name_tags::RULES_SHOT_PAGE;
        if self.tag_rules_shot {
            return;
        }
        // The mobile menu's: the page's own window, in the menu's frame.
        if name == super::mobile::menu::SHOT_BAGS {
            self.start_mobile_shot(tree);
            self.open_posse_shot(tree, name);
            self.inventory_host
                .shot_chosen_item(tree, self.forms.as_ref());
            return;
        }
        let unclaimed = name == super::mobile::menu::SHOT_UNCLAIMED;
        if unclaimed || name == super::mobile::menu::SHOT_STORAGE {
            self.start_mobile_shot(tree);
            self.inventory_host
                .shot_side(tree, self.forms.as_ref(), unclaimed);
            return;
        }
        if name == super::mobile::menu::SHOT_MISSION {
            self.open_mission_shot(tree);
            return;
        }
        if name == super::mobile::menu::SHOT_GRAPHICS {
            self.start_mobile_shot(tree);
            self.open_options_shot(tree, GRAPHICS_TAB, None);
            return;
        }
        let of_menu = super::mobile::menu::SHOT_PAGES.iter().find(|p| p.0 == name);
        if of_menu.is_some() {
            self.start_mobile_shot(tree);
        }
        let name = of_menu.map_or(name, |p| p.1);
        let narrow = name == super::help_window::SHOT_NARROW_PAGE;
        if narrow || name == super::help_window::SHOT_PAGE {
            self.help_shot(tree, narrow);
            return;
        }
        let mut listed = super::party_list::SHOT_PAGES.iter();
        if let Some(page) = listed.position(|&p| p == name) {
            self.party_list_shot(tree, page);
            return;
        }
        let mut listed = super::report_window::SHOT_PAGES.iter();
        if let Some(page) = listed.position(|&p| p == name) {
            self.report_shot(page);
            return;
        }
        let mut listed = super::command_suggest::SHOT_PAGES.iter();
        if let Some(page) = listed.position(|&p| p == name) {
            self.suggest_shot(tree, page);
            return;
        }
        if name == super::chat_cmds::part1::RESET_SHOT_PAGE {
            self.tb_reset_confirm(tree);
            return;
        }
        // The bug report window as the player sees it.
        if name == super::bug_window::SHOT_PAGE || name == super::bug_window::SHOT_SAVED_PAGE {
            self.bug_shot(tree, res, name == super::bug_window::SHOT_SAVED_PAGE);
            return;
        }
        // Eden's main window beside the client's menu.
        if name == "hud_qol_main_window" {
            self.start_menu.open_shot(tree, res);
        }
        // Control at its end (the pad rows).
        if name == CONTROL_PAD_PAGE {
            self.open_options_shot(tree, CONTROL_TAB, None);
            self.options.hold_at_end();
            return;
        }
        if name == SOUND_PAGE || name == SOUND_END_PAGE {
            self.open_options_shot(tree, eden_ui::game::options::pages::SOUND_TAB, None);
            if name == SOUND_END_PAGE {
                self.options.hold_at_end();
            }
            return;
        }
        // Graphics > Weather at its end (the climates).
        if name == WEATHER_END_PAGE {
            self.open_options_shot(tree, 0, Some((8, Some(Nest::Weather))));
            self.options.hold_at_end();
            return;
        }
        if name == SPEECH_END_PAGE {
            self.open_options_shot(tree, 0, Some((9, Some(Nest::Speech))));
            // The bubble rows and the range at the page's end.
            self.options.hold_at_end();
            return;
        }
        if name == LATENCY_PAGE {
            self.open_options_shot(tree, 0, Some((7, Some(Nest::Latency))));
            self.options.hold_at_end();
            return;
        }
        if name == REROLL_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((2, Some(Nest::Reroll))));
            // The lists sit under the window's place rows.
            self.options.hold_at_end();
            return;
        }
        if name == DAILY_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((7, Some(Nest::Daily))));
            let gotts = eden_client::options::EdenPref::DailyNicholasGotts;
            self.options.hold_on(gotts);
            return;
        }
        if name == HIDE_NAMES_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((0, Some(Nest::HideNames))));
            // The list is the page's last row.
            self.options.hold_at_end();
            return;
        }
        if name == NOTIFY_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((0, Some(Nest::Notifications))));
            let line = eden_feeds::toast_window::TestLine::Text(
                eden_client::eden_text::EdenText::ToastTestNoWindow,
            );
            self.toast_tested(tree, &line, eden_client::ui_strings::Language::ENGLISH);
            self.options.hold_at_end();
            return;
        }
        if name == MODULES_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((0, Some(Nest::Widgets))));
            self.options.hold_at_end();
            return;
        }
        if name == DAY_NIGHT_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((8, Some(Nest::DayNight))));
            return;
        }
        if name == SORT_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((5, Some(Nest::Inventory))));
            let pack = eden_client::options::EdenPref::SortEquipmentPack;
            self.options.hold_on(pack);
            return;
        }
        if name == QUESTS_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((6, Some(Nest::Quests))));
            let width = eden_client::options::EdenPref::QuestPathWidth;
            self.options.hold_on(width);
            return;
        }
        if name == DROPS_OPTIONS_PAGE {
            self.open_options_shot(tree, 0, Some((5, Some(Nest::Drops))));
            return;
        }
        if name == FAVOR_OPTIONS_PAGE || name == FAVOR_RESET_PAGE {
            // The sound on with another file, its check read, 45 minutes of
            // favor: both lines shown, "Reset" enabled.
            use eden_client::options::{EdenPref, PrefId};
            self.options.set_pref(PrefId::Eden(EdenPref::FavorSound), 1);
            let file = super::favor::SHOT_SOUND_FILE;
            self.options
                .set_pref(PrefId::Eden(EdenPref::FavorSoundFile), file);
            self.open_options_shot(tree, 0, Some((7, Some(Nest::Favor))));
            self.favor_shot_lines(tree);
            // Its own rows sit under the widget's place rows.
            self.options.hold_at_end();
            if name == FAVOR_RESET_PAGE {
                self.options.ask_reset(tree);
            }
            return;
        }
        if self.open_widget_shot(tree, name) || self.open_tip_shot(tree, name) {
            return;
        }
        if name == CHAT_COLOURS_PAGE || name == CHAT_COLOURS_SET_PAGE {
            self.open_chat_colours_shot(name);
            return;
        }
        if name == COMPLETION_PAGE {
            self.completion.open_shot();
            return;
        }
        if self.open_tb_window_shot(tree, name) {
            return;
        }
        if name == super::hud::dev_tools::PROFILER_SHOT_PAGE {
            self.hud.dev_tools.open_profiler_shot();
            self.performance_frame(tree);
            return;
        }
        if name == super::hud::dev_tools::PACKET_LOGGER_SHOT_PAGE {
            self.open_packet_logger_shot(tree);
            return;
        }
        if name == super::hud::dev_tools::STRING_DECODER_SHOT_PAGE
            || name == super::hud::dev_tools::STRING_DECODER_TALL_SHOT_PAGE
        {
            let tall = name == super::hud::dev_tools::STRING_DECODER_TALL_SHOT_PAGE;
            self.open_string_decoder_shot(tree, tall);
            return;
        }
        if name == AUDIO_PAGE || name == AUDIO_RESIZED_PAGE {
            // Opened at each size (as wide as its
            // columns there), not carried over from the last.
            self.audio_settings.close(tree);
            self.audio_settings.open_shot();
            self.audio_settings.shot_drag = name == AUDIO_RESIZED_PAGE;
            return;
        }
        if name == AUDIO_AUTO_PAGE || name == AUDIO_AUTO_MANY_PAGE {
            self.audio_settings.close(tree);
            let extra = if name == AUDIO_AUTO_PAGE { 0 } else { 12 };
            self.audio_settings.open_auto_shot(extra);
            return;
        }
        if SKILLS_PAGES.contains(&name) {
            self.open_skills_shot(tree, name);
            return;
        }
        if name == INVENTORY_POSSE_PAGE || name == INVENTORY_POSSE_HOVER_PAGE {
            self.open_posse_shot(tree, name);
            return;
        }
        if name == INVENTORY_SELL_MENU_PAGE || name == INVENTORY_IDENTIFY_MENU_PAGE {
            self.inventory_host.fill_demo(tree, self.forms.as_ref());
            self.inventory_host
                .open_sell_menu_shot(tree, name == INVENTORY_IDENTIFY_MENU_PAGE);
            return;
        }
        if let Some(&(_, notches, drag)) = DOLL_DRESSED_PAGES.iter().find(|p| p.0 == name) {
            self.open_dressed_doll_shot(tree, notches, drag);
            return;
        }
        if self.open_dialogue_shot(tree, name) {
            return;
        }
        if ARMORY_PAGES.contains(&name) {
            self.open_armory_shot(tree, res, name);
            return;
        }
        if self.open_hud_shot(tree, name) {
            return;
        }
        if let Some(&(tab, category)) = page
            .checked_sub(OPTIONS_PAGE)
            .and_then(|i| OPTIONS_TABS.get(i))
        {
            self.open_options_shot(tree, tab, category);
            return;
        }
        if page == DOLL_PAGE || page == TURNED_PAGE {
            self.open_doll_shot(tree, page == TURNED_PAGE);
            return;
        }
        if page == PARTY_PAGE {
            let party = PartyWindow::open_placed(tree, &party::demo_view(), self.forms.as_ref());
            party.layout(tree);
            self.party = Some(party);
            return;
        }
        self.open_skillbar_shot(tree, page == REAL_PAGE);
    }

    /// A new page starts from the placements the run began with and the
    /// doll's first camera, as a page shot alone; a page's later levels
    /// keep its own.
    fn reset_shot_places(&mut self, tree: &mut Tree, page: usize) {
        match self.shot_places.as_mut() {
            None => self.shot_places = Some((page, tree.placements().clone())),
            Some((last, _)) if *last == page => {}
            Some((last, places)) => {
                *last = page;
                tree.apply_placements(places);
                self.doll.reset_camera = true;
            }
        }
    }

    /// Every shot page's windows closed (a still shows each doll built,
    /// not the scene before it).
    fn close_shot_pages(&mut self, tree: &mut Tree) {
        self.doll_worker.wait_for_stills();
        self.close_mobile_shot(tree);
        self.hud.hair.close_shot(tree);
        self.hair_doll.wanted = None;
        self.hud.merc.close_shot(tree);
        self.merc_doll.wanted = None;
        self.inventory_host.close_dye(tree);
        self.party_host.close_select_shot(tree);
        self.party_host.close_battle_shot(tree);
        // The shot party's window (the Skills, Hero and Inventory pages').
        self.party_host.close_shot(tree);
        self.dye_doll.wanted = None;
        // The item tip pages' merchant / trader.
        self.close_item_tip_shot(tree);
        self.armory.close_shot(tree);
        self.share.close_shot(tree);
        if let Some(old) = self.skillbar.take() {
            old.ui.close(tree);
        }
        if let Some(old) = self.party.take() {
            old.close(tree);
        }
        self.options.close(tree);
        self.effect_host.close_shot(tree);
        // The Skills window and its template dialogs.
        self.skills.close_shot(tree);
        // The HUD pages' windows (`hud::shot`; a later page of another
        // kind never opens one to close them).
        self.hud.shot.close(tree);
        // The pages filled by `shot_names`: game label, reward screen,
        // hint, skill tome / capture / place, NPC dialog, faction page.
        self.hud.close_named_shots(tree);
        self.close_defeat_shot(tree);
        // Inventory, Vault Box, PvP Equipment and the item tips.
        self.inventory_host.close_shot(tree);
        self.cinematic.close_shot(tree);
        self.agent_dialogue.close_shot(tree);
        self.proximity.close_shot(tree);
        self.unlock_blurb.close_shot(tree);
        self.alcohol.close(tree);
        self.pcons.close(tree);
        self.inventory_host.close_salvage_shot(tree);
        self.inventory_host.close_sell_menu_shot(tree);
        self.bulk_shot(tree, None);
        self.favor_close(tree);
        self.playbook_close_shot(tree);
        self.damage_close(tree);
        self.skill_stats_close(tree);
        self.title_track.close(tree);
        self.hud.quests.active_close(tree);
        self.account_inv.close(tree);
        self.daily.close(tree);
        self.enter.close(tree);
        self.completion.close(tree);
        self.audio_settings.close(tree);
        self.close_tb_window_shot(tree);
        // The timers' shot widgets.
        self.hud.timers.close_shot(tree);
        // The Party Search window's shot.
        self.hud.party_search.close_shot(tree);
        // The Tournament window's shot.
        self.hud.auto_tourn.close_shot(tree);
        // The Feat board's shot.
        self.hud.feat_board.close_shot(tree);
        // The friend menu's shot.
        self.hud.friends.close_shot(tree);
        // My Shop and the item window's shots.
        self.hud.market_window.shop.close_shot(tree);
        // The Trade and GWMarket windows (closed by their next frame, which
        // has the string service) and the material price viewer.
        self.hud.trade_window.shot = false;
        self.hud.market_window.shot = false;
        self.hud.material_prices.close_shot(tree);
        // The chat colours page's lines (the string hook empties the log).
        if std::mem::take(&mut self.chat_colours_shot) {
            self.chat_colours_clear = true;
        }
        self.start_menu.close_shot(tree);
        self.suggest_close_shot(tree);
        self.report_close_shot(tree);
        self.tb_reset_close(tree);
        self.hud.dev_tools.close_profiler_shot(tree);
        self.close_packet_logger_shot(tree);
        self.close_string_decoder_shot(tree);
    }

    /// GWToolbox's widgets and windows; `true` when `name` was one.
    fn open_widget_shot(&mut self, tree: &mut Tree, name: &str) -> bool {
        match name {
            ALCOHOL_PAGE => self.alcohol.open_shot(tree),
            PCONS_PAGE => self.pcons.open_shot(tree, false),
            PCONS_COLLAPSED_PAGE => self.pcons.open_shot(tree, true),
            SALVAGE_ALL_PAGE => self.inventory_host.open_salvage_shot(tree, false),
            SALVAGE_ALL_RUNNING_PAGE => self.inventory_host.open_salvage_shot(tree, true),
            TRANSACT_PAGE => self.bulk_shot(tree, Some(false)),
            TRANSACT_RUNNING_PAGE => self.bulk_shot(tree, Some(true)),
            FAVOR_PAGE => self.favor_shot(tree),
            PLAYBOOKS_PAGE => self.playbook_shot(tree, false),
            PLAYBOOKS_DELETE_PAGE => self.playbook_shot(tree, true),
            PICKERS_PAGE => self.pickers_shot(tree),
            PLAYBOOK_EDITOR_PAGE => self.playbook_editor_shot(tree, 0),
            PLAYBOOK_EDITOR_ARROWS_PAGE => self.playbook_editor_shot(tree, 4),
            DAMAGE_PAGE => self.damage_shot(tree),
            // Each switch.
            DAMAGE_CONDITIONS_PAGE => self.damage_conditions_shot(tree),
            DAMAGE_OVERLAY_PAGE | DAMAGE_OFFSET_PAGE => {
                use eden_client::options::{EdenPref, PrefId};
                let (pref, value) = if name == DAMAGE_OVERLAY_PAGE {
                    (EdenPref::DamageOverlayParty, 1)
                } else {
                    (
                        EdenPref::DamageOffset,
                        eden_client::party_damage::OFFSET_BIAS.saturating_add(40),
                    )
                };
                self.options.set_pref(PrefId::Eden(pref), value);
                self.damage_shot(tree);
            }
            TITLE_TRACK_PAGE => self.title_track.open_shot(),
            ACTIVE_QUEST_PAGE => self.hud.quests.active_shot(tree),
            ACCOUNT_INV_PAGE => self.account_inv.open_shot(),
            DAILY_PAGE => self.daily.open_shot(),
            DAILY_NICHOLAS_PAGE => self
                .daily
                .open_shot_menu(eden_client::daily_quests::Kind::Nicholas),
            DAILY_MENU_PAGE => self
                .daily
                .open_shot_menu(eden_client::daily_quests::Kind::ZaishenMission),
            ENTER_PROMPT_PAGE => self.enter.open_shot(tree),
            SHARE_EXPORT_PAGE => self.share.open_shot(tree),
            SHARE_IMPORT_PAGE => self.share.open_import_shot(tree),
            SHARE_TOOLBOX_IMPORT_PAGE => self.share.open_toolbox_shot(tree),
            SHARE_TOOLBOX_PAGE => self.share.ask_toolbox(tree),
            _ => return false,
        }
        true
    }

    /// The item tips and the priest's item pages; `true` when `name` was
    /// one.
    fn open_tip_shot(&mut self, tree: &mut Tree, name: &str) -> bool {
        if name == SALVAGE_TIP_PAGE {
            self.inventory_host.shot_salvage_tip();
        } else if name == PRICE_TIP_PAGE {
            self.inventory_host.shot_price_tip();
        } else if let Some(&(_, kind)) = ITEM_TIP_PAGES.iter().find(|p| p.0 == name) {
            self.open_item_tip_shot(tree, kind);
        } else if name == PRIEST_ITEMS_PAGE {
            self.open_priest_items_shot(tree, false);
        } else if name == PRIEST_HEROES_PAGE {
            self.open_priest_items_shot(tree, true);
        } else if name == TRAINER_PAGE || name == TRAINER_SHORT_PAGE {
            self.open_trainer_shot(name == TRAINER_SHORT_PAGE);
        } else {
            return false;
        }
        true
    }

    /// The chat colours pages: the invented lines, after the set colours
    /// on the `_set` page.
    fn open_chat_colours_shot(&mut self, name: &str) {
        if name == CHAT_COLOURS_SET_PAGE {
            for (pref, argb) in CHAT_COLOURS_SET {
                self.options
                    .set_pref(eden_client::options::PrefId::Eden(pref), argb);
            }
        }
        self.chat_colours_shot = true;
        for (comm, sender, body) in CHAT_COLOURS_LINES {
            // `96`'s name is literal UTF-16 (`wstr[32]`).
            let name: Vec<u16> = sender.encode_utf16().collect();
            if let Some(text) = eden_client::qol::lines::literal_body(body) {
                self.chat.push_incoming(eden_client::chat::Incoming {
                    channel: comm.wire(),
                    sender: eden_client::chat::Sender::External {
                        name: eden_client::chat::ChatUnits::from_wire(name),
                        guild_tag: eden_client::chat::ChatUnits::from_wire(Vec::new()),
                    },
                    text: eden_client::chat::ChatUnits::from_wire(text),
                });
            }
        }
    }

    /// The Skills and Hero window pages, over the offline flow's party.
    fn open_skills_shot(&mut self, tree: &mut Tree, name: &str) {
        // The offline flow's party, as `shell::show_world` feeds it.
        let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
        self.party_host
            .pump(tree, eden_feeds::party_feed::mock_party(player));
        let data = self.skill_host.data();
        let party = &self.party_host;
        let posse = (party.controlled(), party.my_heroes());
        // The Hero window's tab: Factions, Titles, the account.
        let hero_tab = match name {
            HERO_WINDOW_PAGE => Some(0),
            HERO_TITLES_PAGE => Some(1),
            HERO_ACCOUNT_PAGE => Some(2),
            _ => None,
        };
        if hero_tab.is_some() {
            self.skills.open_hero_shot(tree, posse.clone());
        }
        // The mobile interface has both in the one window.
        if hero_tab.is_none() || tree.is_mobile() {
            // The shared-elites mode: set before the sheets are made.
            self.skills
                .set_mission_tail((name == SKILLS_ALL_ATTRIBS_PAGE).then_some(1));
            self.skills.open_shot(
                tree,
                data,
                posse,
                |a| party.professions_of(a),
                self.binds.as_ref(),
            );
            if name == SKILLS_MENU_PAGE {
                self.skills.shot_menu();
            }
            if name == SKILLS_DESCRIBED_PAGE {
                self.skills.shot_described();
            }
            if name == SKILLS_SORT_PAGE {
                self.skills.shot_sort();
            }
            if name == SKILLS_TEMPLATES_PAGE || name == SKILLS_TEMPLATES_LOAD_PAGE {
                self.skills
                    .shot_templates(tree, name == SKILLS_TEMPLATES_LOAD_PAGE);
            }
            if name == SKILLS_TEMPLATES_RENAME_PAGE {
                self.skills.shot_template_rename(tree);
            }
            if name == SKILLS_TEMPLATE_LINK_PAGE {
                // An equipment link clicked in chat by a `PvP` character that
                // is no Mesmer: six pieces, the armour a Mesmer's.
                self.skills.set_prebuilt(true);
                self.skills.show_template(
                    tree,
                    eden_ui::game::templates::TYPE_EQUIPMENT,
                    "PkphnOXjkSa2CpsA52CZDAp3CJA",
                    "Synthetic Kit",
                );
            }
        }
        if name == HERO_TITLES_PAGE {
            self.titles.open_shot();
        }
        if let Some(tab) = hero_tab {
            self.skills.select_hero_page(tree, tab);
        }
        self.shot_posse_subjects(player, DOLL_APPEARANCE);
    }

    /// The Inventory dialog with the mock party's posse roster (one doll
    /// hovered on the hover page).
    /// The Inventory (with its equipment), the Hero and the Skills windows
    /// open together, as their shot pages open each (the layout pass
    /// count's measurement).
    #[cfg(any(test, feature = "test-support"))]
    pub fn bench_open_windows(&mut self, tree: &mut Tree) {
        self.open_posse_shot(tree, INVENTORY_POSSE_PAGE);
        self.open_skills_shot(tree, HERO_WINDOW_PAGE);
        self.open_skills_shot(tree, SKILLS_WINDOW_PAGE);
    }

    fn open_posse_shot(&mut self, tree: &mut Tree, name: &str) {
        let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
        self.party_host
            .pump(tree, eden_feeds::party_feed::mock_party(player));
        self.inventory_host.fill_demo(tree, self.forms.as_ref());
        if !self.inventory_host.equipment_open() {
            self.inventory_host
                .toggle_equipment(tree, self.forms.as_ref());
        }
        let party = &self.party_host;
        self.inventory_host.set_posse(
            tree,
            self.forms.as_ref(),
            party.controlled(),
            party.my_heroes(),
        );
        self.set_doll_subject(Some(
            AgentKind::Player {
                appearance: DOLL_APPEARANCE,
                worn: Vec::new(),
            }
            .into(),
        ));
        self.shot_posse_subjects(player, DOLL_APPEARANCE);
        if name == INVENTORY_POSSE_HOVER_PAGE {
            let _ = eden_ui::game::inventory::posse::hover_doll(tree, 1);
        }
    }

    /// A dressed doll page: zoomed `notches` from all the way out, turned
    /// by `drag`, wearing `DOLL_WORN_ENV` / holding `DOLL_HELD_ENV`.
    fn open_dressed_doll_shot(&mut self, tree: &mut Tree, notches: f32, drag: f32) {
        use eden_ui::game::ViewportEvent;
        const ZOOM_OUT_NOTCHES: f32 = -100.0;
        let id = eden_ui::game::inventory::equipment::INVENTORY_DOLL;
        // Each level turns and zooms from the first camera, not from the
        // last level's (a level's input not yet taken goes).
        self.doll.reset_camera = true;
        self.doll.injected = Vec::from([
            ViewportEvent::Wheel {
                id,
                delta: ZOOM_OUT_NOTCHES,
            },
            ViewportEvent::Wheel { id, delta: notches },
            ViewportEvent::Drag {
                id,
                delta: [drag, 0.0],
                buttons: eden_ui::game::DRAG_LEFT,
            },
        ]);
        self.inventory_host.fill_demo(tree, self.forms.as_ref());
        if !self.inventory_host.equipment_open() {
            self.inventory_host
                .toggle_equipment(tree, self.forms.as_ref());
        }
        let worn = std::env::var(DOLL_WORN_ENV).ok();
        let kind = match worn.as_deref().map(|text| (text, doll_worn_kind(text))) {
            Some((_, Some(kind))) => Some(kind),
            Some((text, None)) => {
                eden_base::report::ui_demo_report(&format_args!(
                    "{DOLL_WORN_ENV}={text:?} will not read (race,profession:item,...)"
                ));
                None
            }
            None => eden_client::agent_model::synthetic::demo_scene::demo_kinds()
                .into_iter()
                .next(),
        };
        let held = std::env::var(DOLL_HELD_ENV).ok();
        let links = match held.as_deref().map(|text| (text, doll_held_slots(text))) {
            Some((_, Some(slots))) => {
                self.inventory_host
                    .equip_demo(tree, self.forms.as_ref(), &slots);
                eden_client::agent_model::link::figure_links(&slots)
            }
            Some((text, None)) => {
                eden_base::report::ui_demo_report(&format_args!(
                    "{DOLL_HELD_ENV}={text:?} will not read (type:file:flags,type:file)"
                ));
                Default::default()
            }
            None => Default::default(),
        };
        self.set_doll_links(links);
        self.set_doll_subject(kind.map(Into::into));
    }

    /// The cinematic, defeat, dialogue, unlock blurb and `PvP` item pages;
    /// `true` when `name` was one.
    fn open_dialogue_shot(&mut self, tree: &mut Tree, name: &str) -> bool {
        if name == CINEMATIC_PAGE {
            self.cinematic.open_shot(tree);
        } else if name == auto_sends::DEFEAT_PAGE {
            self.open_defeat_shot(tree);
        } else if name == agent_dialogue::SHOT_PAGE {
            self.agent_dialogue.want_shot();
        } else if name == proximity::SHOT_PAGE {
            self.proximity.shot = true;
        } else if name == unlock_blurb::SHOT_PAGE {
            self.unlock_blurb.want_shot();
        } else if name == PVP_ITEM_PAGE {
            let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
            self.inventory_host.open_pvp_shot(tree, player);
            self.shot_posse_subjects(player, DOLL_APPEARANCE);
        } else {
            return false;
        }
        true
    }

    /// The Armory pages (`armory_host`).
    fn open_armory_shot(&mut self, tree: &mut Tree, res: &mut Resources, name: &str) {
        let (appearance, kind) = if name == ARMORY_STYLED_PAGE {
            eden_feeds::armory_host::styled_shot(DOLL_APPEARANCE)
        } else {
            let kind = AgentKind::Player {
                appearance: DOLL_APPEARANCE,
                worn: Vec::new(),
            };
            (DOLL_APPEARANCE, kind)
        };
        let shot = eden_feeds::armory_host::ArmoryShot {
            picker: name == ARMORY_PAGE || name == ARMORY_SELECTED_PAGE,
            appearance,
            expanded: 0,
            unnamed: name == ARMORY_UNNAMED_PAGE,
            mix: name == ARMORY_MIX_PAGE,
            hover_dye: (name == ARMORY_SELECTED_PAGE).then_some(SELECTED_PAGE_HOVER),
            // A colour two thirds through the palette picked.
            matching: (name == ARMORY_MATCH_PAGE).then_some(SHOT_MATCH_COLOUR),
            menu: name == ARMORY_MENU_PAGE,
        };
        self.armory.open_shot(tree, res, shot);
        self.armory.finish_fades(tree);
        // The match page's doll wears [`DOLL_WORN_ENV`]'s pieces re-dyed with
        // the picked mix, as a live re-dye of a worn piece
        // (`ArmoryRequest::Apply`) would show it (the shot has no session to
        // apply the request).
        let kind = match (name == ARMORY_MATCH_PAGE, std::env::var(DOLL_WORN_ENV).ok()) {
            (true, Some(text)) => match doll_worn_kind(&text) {
                Some(AgentKind::Player {
                    appearance,
                    mut worn,
                }) => {
                    let color = self.armory.head_dye_word();
                    for piece in &mut worn {
                        if let Some(dye) = piece.dye.as_mut() {
                            dye.color = color;
                        }
                    }
                    AgentKind::Player { appearance, worn }
                }
                _ => kind,
            },
            _ => kind,
        };
        self.armory_doll.wanted = Some(kind.into());
        // A grip drag's result; the window re-lays out on its next frame.
        let window = tree.find_child_by_name(tree.root(), eden_ui::game::armory::FRAME_NAME);
        if [ARMORY_WIDE_PAGE, ARMORY_MIN_PAGE].contains(&name)
            && let Some(window) = window
            && let Some(at) = tree.rect(window)
        {
            let [sw, sh] = tree.scale().screen;
            let [w, h] = if name == ARMORY_WIDE_PAGE {
                [
                    sw - at.x - ARMORY_WIDE_MARGIN,
                    sh - at.y - ARMORY_WIDE_MARGIN,
                ]
            } else {
                eden_ui::game::armory::MIN_SIZE
            };
            tree.set_window_rect(window, eden_ui::game::Rect::new(at.x, at.y, w, h));
        }
    }

    /// The effect monitor's countdown, the HUD windows (`hud::shot` and
    /// the pages filled by `shot_names` or in their frames) and the
    /// Options hint, list and search pages; `true` when `name` was one.
    #[allow(
        clippy::too_many_lines,
        reason = "one short arm per page, in the old order"
    )]
    fn open_hud_shot(&mut self, tree: &mut Tree, name: &str) -> bool {
        if super::mobile::SHOT_PAGES.contains(&name) {
            self.open_mobile_shot(tree, name);
            return true;
        }
        if name == EFFECTS_TIMERS_PAGE {
            let timers = self.options.prefs().timers();
            let rows = self.skill_host.table();
            self.effect_host.open_shot(tree, rows, &timers);
            return true;
        }
        // Filled by `shot_names`, which has the language.
        if name == hud::timers::SHOT_PAGE {
            self.hud.timers.open_shot();
            return true;
        }
        // Filled by `shot_names`, which has the service.
        if name == hud::party_search::SHOT_PAGE {
            self.hud.party_search.open_shot();
            return true;
        }
        // Filled in its frame.
        if hud::auto_tourn::AutoTournHost::is_shot_page(name) {
            self.hud.auto_tourn.open_shot(name);
            return true;
        }
        // Filled in its frame.
        if name == hud::feat_board::SHOT_PAGE {
            self.hud.feat_board.open_shot();
            return true;
        }
        // The cipher window through its host (its case's model).
        if name == hud::BOOK_CIPHER_SHOT_PAGE {
            self.hud.open_cipher_shot(tree);
            return true;
        }
        // The Trade window, filled in its frame.
        for page in hud::trade_window::SHOT_PAGES {
            if name == page {
                self.hud.trade_window.open_shot(page);
                return true;
            }
        }
        // GWToolbox's GWMarket window, filled in its frame.
        if name == hud::market_window::SHOT_PAGE {
            self.hud.market_window.open_shot();
            return true;
        }
        // My Shop / the item window, filled in the market's frame.
        for page in [
            hud::market_shop_window::SHOT_MY_SHOP_PAGE,
            hud::market_shop_window::SHOT_ITEM_PAGE,
            hud::market_shop_window::SHOT_SELL_PAGE,
        ] {
            if name == page {
                self.hud.market_window.shop.open_shot(page);
                return true;
            }
        }
        // Filled in its frame.
        if MATERIAL_PAGES.contains(&name) {
            self.hud.material_prices.open_shot(name);
            return true;
        }
        // The menu opens in `shot_names` (the service).
        if name == hud::friends::SHOT_MENU_PAGE {
            self.hud.friends.open_shot(tree, self.forms.as_ref());
            return true;
        }
        if name == hud::friends::SHOT_HOVER_PAGE {
            self.hud.friends.open_hover_shot(tree, self.forms.as_ref());
            return true;
        }
        if name == HAIR_PAGE || name == HAIR_SCROLLED_PAGE {
            self.hud
                .hair
                .open_shot(tree, self.forms.as_ref(), DOLL_APPEARANCE);
            if name == HAIR_SCROLLED_PAGE {
                self.hud.hair.shot_pick(tree, 0, HAIR_SCROLLED_PICK);
            }
            let word = self.hud.hair.preview().unwrap_or(DOLL_APPEARANCE);
            self.hair_doll.wanted = Some(eden_figures::ui_viewport_scene::hair_doll_key(
                None, word, true,
            ));
            self.armory.wait_for_faces();
            return true;
        }
        if name == SELECT_MISSION_PAGE {
            // The arenas, no options, Random Arena picked, the pointer over
            // the second arena.
            self.party_host
                .open_select_shot(tree, &SELECT_MISSION_SHOT, &[], 0, 2);
            return true;
        }
        if [
            BATTLE_BUTTON_PAGE,
            BATTLE_GUIDE_PAGE,
            BATTLE_GUIDE_NAME_PAGE,
            BATTLE_TOURNAMENT_PAGE,
            BATTLE_REGISTER_PAGE,
            BATTLE_WITHDRAW_PAGE,
        ]
        .contains(&name)
        {
            use eden_client::party::battle::{
                KIND_NEW_CHALLENGE, KIND_SCRIMMAGE, KIND_TOURNAMENT, KIND_TOURNAMENT_WITHDRAW,
            };
            // The offline party, which the player leads; `shot_names`, which
            // has the service, opens the guide.
            let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
            self.party_host
                .pump(tree, eden_feeds::party_feed::mock_party(player));
            // A guild hall.
            self.party_host.pump(
                tree,
                vec![eden_feeds::party_feed::PartyFeedItem::Mission { kind: 4, flags: 0 }],
            );
            if name == BATTLE_BUTTON_PAGE {
                return true;
            }
            let (pick, typed) = match name {
                BATTLE_GUIDE_PAGE => (KIND_SCRIMMAGE, ""),
                BATTLE_GUIDE_NAME_PAGE => (KIND_NEW_CHALLENGE, "Example Guild"),
                BATTLE_WITHDRAW_PAGE => (KIND_TOURNAMENT_WITHDRAW, ""),
                _ => (KIND_TOURNAMENT, ""),
            };
            let registered = (name == BATTLE_WITHDRAW_PAGE).then_some(1);
            let host = &mut self.hud.auto_tourn;
            host.fill_battle_shot(&[1], BATTLE_TOURNAMENT_NAME, registered);
            self.party_host.open_battle_shot(tree, pick, typed);
            if [BATTLE_REGISTER_PAGE, BATTLE_WITHDRAW_PAGE].contains(&name) {
                self.party_host.ask_battle_shot();
            }
            return true;
        }
        if name == DYE_PAGE {
            // Two blue dyes over the developer character: the one-colour
            // warning, Apply held.
            let dye = eden_ui::game::inventory::SlotItem {
                color: DYE_SHOT_COLOUR,
                flags: DYE_SHOT_FLAGS,
                ..eden_ui::game::inventory::SlotItem::model_image(DYE_SHOT_FILE)
            };
            self.inventory_host
                .open_dye_shot(tree, self.forms.as_ref(), dye);
            self.dye_doll.wanted = Some(eden_figures::ui_viewport_scene::hair_doll_key(
                None,
                DOLL_APPEARANCE,
                true,
            ));
            return true;
        }
        if name == MERC_PAGE || name == MERC_REGISTERED_PAGE {
            let registered = name == MERC_REGISTERED_PAGE;
            self.hud
                .merc
                .open_shot(tree, self.forms.as_ref(), DOLL_APPEARANCE, registered);
            // The free slot: the developer character as it would register;
            // a registered one: its hero row's armour.
            self.merc_doll.wanted = match self.hud.merc.preview() {
                Some(Some((word, pieces))) if registered => {
                    Some(eden_figures::ui_viewport_scene::worn_doll_key(word, pieces))
                }
                _ => Some(eden_figures::ui_viewport_scene::hair_doll_key(
                    None,
                    DOLL_APPEARANCE,
                    true,
                )),
            };
            self.armory.wait_for_faces();
            return true;
        }
        if self.hud.shot.open(tree, self.forms.as_ref(), name) {
            // The hero panels' portraits through the posse doll worker.
            let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
            self.shot_posse_subjects(player, DOLL_APPEARANCE);
            // The pet panel's effects row: invented effects on the pet.
            if name == "hud_pet" || name == "hud_pet_rows" {
                let rows = self.skill_host.table();
                let list = eden_feeds::effect_feed::shot_list(hud::shot::PET_AGENT, rows);
                if let Some(panel) = self.hud.shot.pet_panel_mut() {
                    panel.set_effects(tree, &list, rows);
                    eden_ui::game::effects::end_pops(tree, panel.effects_row());
                }
            }
            // The first hero panel's effects row: invented effects on the hero.
            if name == "hud_hero_rows" {
                let rows = self.skill_host.table();
                let list = eden_feeds::effect_feed::shot_list(hud::shot::HERO_ROWS_AGENT, rows);
                if let Some(panel) = self.hud.shot.hero_panel_mut() {
                    panel.set_effects(tree, &list, rows);
                    eden_ui::game::effects::end_pops(tree, panel.effects_row());
                }
            }
            // The emblemer's doll: the developer character in the design,
            // on the full doll's preset.
            if name == hud::shot::EMBLEMER_PAGE {
                self.tabard_doll.wanted = Some(eden_client::agent_model::ModelKey {
                    kind: AgentKind::Player {
                        appearance: DOLL_APPEARANCE,
                        worn: Vec::new(),
                    },
                    cape: Some(hud::shot::EMBLEMER_DESIGN),
                });
                self.tabard_doll.zoom = Some(eden_client::vendor::guild_tabard::DOLL_ZOOM_CREATE);
            }
            return true;
        }
        if name == OPTIONS_HINT_PAGE {
            self.options.open_hint_shot(tree, self.forms.as_ref());
            return true;
        }
        if name == eden_feeds::options::lists::SHOT_PAGE {
            self.options.open_list_shot(tree, self.forms.as_ref());
            return true;
        }
        // Filled by `shot_names`, which has the service.
        match name {
            hud::GAME_LABEL_SHOT_PAGE => self.hud.want_game_label_shot(),
            hud::REWARD_SCREEN_SHOT_PAGE => self.hud.want_reward_screen_shot(),
            hud::HINT_SHOT_PAGE => self.hud.want_hint_shot(),
            hud::SKILL_TOME_SHOT_PAGE => self.hud.want_skill_tome_shot(),
            hud::SKILL_CAPTURE_SHOT_PAGE => self.hud.want_skill_capture_shot(),
            hud::SKILL_PLACE_SHOT_PAGE => self.hud.want_skill_place_shot(),
            hud::NPC_SKILL_HOVER_SHOT_PAGE => self.hud.want_skill_hover_shot(),
            hud::FACTION_SHOT_PAGE => self.hud.want_faction_shot(),
            OPTIONS_SEARCH_PAGE => {
                // `EDEN_UI_SHOT_SEARCH` (shots only) asks another query.
                let query = std::env::var("EDEN_UI_SHOT_SEARCH").ok();
                let query = query.as_deref().unwrap_or(OPTIONS_SEARCH_QUERY);
                self.options.open_search(tree, self.forms.as_ref(), query);
            }
            _ => return false,
        }
        true
    }

    /// An Options page: a client tab, or the Eden tab's section and
    /// feature.
    fn open_options_shot(
        &mut self,
        tree: &mut Tree,
        tab: usize,
        category: Option<(usize, Option<Nest>)>,
    ) {
        // The Control page edits the binds the viewer would hand over.
        if self.binds.is_none() {
            self.set_binds(eden_world::agent_view::input::key_binds());
        }
        match category {
            Some((c, feature)) => {
                self.options
                    .open_eden(tree, self.forms.as_ref(), c, feature);
            }
            None => self.options.open(tree, self.forms.as_ref(), false, tab),
        }
    }

    /// The Inventory dialog with its doll, `turned` a quarter turn.
    fn open_doll_shot(&mut self, tree: &mut Tree, turned: bool) {
        // Each level from the first camera (`open_dressed_doll_shot`).
        self.doll.reset_camera = true;
        self.doll.injected.clear();
        if turned {
            self.doll.injected.push(eden_ui::game::ViewportEvent::Drag {
                id: eden_ui::game::inventory::equipment::INVENTORY_DOLL,
                delta: [QUARTER_TURN_DRAG, 0.0],
                buttons: eden_ui::game::DRAG_LEFT,
            });
        }
        // The demo inventory (`inventory_feed::demo`).
        self.inventory_host.fill_demo(tree, self.forms.as_ref());
        if !self.inventory_host.equipment_open() {
            self.inventory_host
                .toggle_equipment(tree, self.forms.as_ref());
        }
        self.set_doll_subject(Some(
            AgentKind::Player {
                appearance: DOLL_APPEARANCE,
                worn: Vec::new(),
            }
            .into(),
        ));
    }

    /// The skillbar, slot 0 hovered so its tip shows: invented rows, or
    /// (`real`) the first ids of the game executable beside `EDEN_GAME_DAT` (the
    /// client's icons, names, costs and description; the invented rows if
    /// it will not read).
    fn open_skillbar_shot(&mut self, tree: &mut Tree, real: bool) {
        let timers = self.options.prefs().timers();
        let real = real
            .then(eden_base::game_exe::program)
            .flatten()
            .and_then(|exe| match SkillData::from_exe(&exe) {
                Ok(data) => Some(data),
                Err(error) => {
                    eden_base::report::ui_demo_report(&format_args!(
                        "world ui: skill table: {error}"
                    ));
                    None
                }
            });
        let demo = match real {
            Some(data) => SkillbarDemo::open_real(tree, data, None),
            None => SkillbarDemo::open(tree),
        };
        demo.hover(tree, 0);
        // GWToolbox's overlay per the prefs, over invented effect times left
        // (`SHOT_UPTIMES_MS`).
        demo.ui.set_overlay(
            tree,
            &SHOT_UPTIMES_MS.map(|ms| SlotOverlay::from_prefs(&timers, ms)),
        );
        self.skillbar = Some(demo);
    }
}
