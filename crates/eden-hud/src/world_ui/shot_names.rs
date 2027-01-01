//! The shot pages' names, in order, and their invented data.

use eden_client::agent_model::AgentKind;
use eden_client::ui_strings::StringService;
use eden_feeds::chat_feed::Sinks;
use eden_ui::game::{Resources, Tree};

use super::{
    WorldUi, agent_dialogue, auto_sends, bug_window, chat_cmds, command_suggest, help_window, hud,
    mobile, name_tags, party_list, proximity, report_window, shot_pages, tb_window_shots, titles,
    unlock_blurb,
};
/// The shot page of GWToolbox's effect countdown.
pub(super) const EFFECTS_TIMERS_PAGE: &str = "effects_timers";
/// The shot page of the Skills and Attributes window.
pub(super) const SKILLS_WINDOW_PAGE: &str = "skills_window";
/// The Hero window's shot page.
pub(super) const HERO_WINDOW_PAGE: &str = "hero_window";
/// The Hero window on its Titles page (invented titles, `titles::TitlesHost::open_shot`)
/// and on its account page.
pub(super) const HERO_TITLES_PAGE: &str = "hero_window_titles";
pub(super) const HERO_ACCOUNT_PAGE: &str = "hero_window_account";
/// The Skills window's sort menu, open (`skills_window::menu`).
pub(super) const SKILLS_MENU_PAGE: &str = "skills_menu";
/// The Skills window with the grip pressed: the described bar.
pub(super) const SKILLS_DESCRIBED_PAGE: &str = "skills_described";
/// The Skills window in the shared-elites mode (`409 MapData`'s seventh
/// field set): every profession's attributes listed and raisable.
pub(super) const SKILLS_ALL_ATTRIBS_PAGE: &str = "skills_all_attributes";
/// The Skills window's list grouped by warm-up (`skills_window::grouping`).
pub(super) const SKILLS_SORT_PAGE: &str = "skills_sort";
/// The skill template Code dialog over the Skills window (`templates`).
pub(super) const SKILLS_TEMPLATES_PAGE: &str = "skills_templates";
/// The skill template Load dialog over the Skills window.
pub(super) const SKILLS_TEMPLATES_LOAD_PAGE: &str = "skills_templates_load";
/// The skill template Manage dialog with its rename dialog open.
pub(super) const SKILLS_TEMPLATES_RENAME_PAGE: &str = "skills_templates_rename";
/// The equipment template Code dialog a chat template link's click opens.
pub(super) const SKILLS_TEMPLATE_LINK_PAGE: &str = "skills_template_link";
/// A cinematic playing (`world_ui::cinematic`).
pub(super) const CINEMATIC_PAGE: &str = "cinematic";
/// The `PvP` equipment window over the game executable catalogue
/// (`inventory_feed::pvp`): every chapter owned, nothing unlocked, a
/// Warrior's lists.
pub(super) const PVP_ITEM_PAGE: &str = "pvp_item";
/// The Armory (`eden_feeds::armory_host::ArmoryHost::open_shot`): a Warrior's
/// helms, the picker open; `armory_plain` the same with the picker closed;
/// `armory_styled` restyled
/// (`eden_feeds::armory_host::styled_shot`); `armory_unnamed` with the Head
/// section's unnamed pieces open; `armory_mix` with a two-dye
/// Head mix and its Result's tip shown; `armory_selected` with the picker
/// open on Head's second swatch while its fourth is hovered.
pub(super) const ARMORY_PAGE: &str = "armory";
/// The Options window with a query in its settings search.
pub(super) const OPTIONS_SEARCH_PAGE: &str = "options_search";
/// The Eden tab with a row's hint pinned.
pub(super) const OPTIONS_HINT_PAGE: &str = "options_hint";
/// Its query: client and Eden rows ("Terrain and Sky", "Sky") and none of
/// the windows.
pub(super) const OPTIONS_SEARCH_QUERY: &str = "sky";
pub(super) const ARMORY_PLAIN_PAGE: &str = "armory_plain";
pub(super) const ARMORY_STYLED_PAGE: &str = "armory_styled";
pub(super) const ARMORY_UNNAMED_PAGE: &str = "armory_unnamed";
pub(super) const ARMORY_MIX_PAGE: &str = "armory_mix";
pub(super) const ARMORY_SELECTED_PAGE: &str = "armory_selected";
/// The match picker open, its rows shown.
pub(super) const ARMORY_MATCH_PAGE: &str = "armory_match";
/// `armory_plain` resized: to the screen less
/// [`ARMORY_WIDE_MARGIN`] a side, and to its minimum.
pub(super) const ARMORY_WIDE_PAGE: &str = "armory_wide";
pub(super) const ARMORY_MIN_PAGE: &str = "armory_min";
pub(super) const ARMORY_WIDE_MARGIN: f32 = 12.0;
/// `armory_selected`'s hovered Head swatch: the fourth.
pub(super) const SELECTED_PAGE_HOVER: usize = 3;
/// The match shot: the palette colour picked (a blue-green, two thirds in).
pub(super) const SHOT_MATCH_COLOUR: usize = 1000;
/// The Inventory dialog with the offline flow's party: the posse roster's
/// dolls on their head camera.
pub(super) const INVENTORY_POSSE_PAGE: &str = "inventory_posse";
/// The Inventory dialog with an item's menu open and My Shop set up: its
/// "Sell Item on GWMarket" row.
pub(super) const INVENTORY_SELL_MENU_PAGE: &str = "inventory_sell_menu";
/// The same menu led by the identification kit's Identify All rows.
pub(super) const INVENTORY_IDENTIFY_MENU_PAGE: &str = "inventory_identify_menu";
/// The same with the pointer over the second doll (its
/// hover highlight).
pub(super) const INVENTORY_POSSE_HOVER_PAGE: &str = "inventory_posse_hover";
/// The Inventory doll in the offline demo player's armour
/// and cape (`demo_scene::demo_kinds`), or the one [`DOLL_WORN_ENV`] names,
/// each page `(name, wheel notches from zoom 0, drag x)`: zoom 0, 0.2, 0.4,
/// 0.48, 0.6, 0.8 and 1, and zoom 0 turned half round.
pub(super) const DOLL_DRESSED_PAGES: [(&str, f32, f32); 8] = [
    ("inventory_doll_cape", 0.0, 0.0),
    ("inventory_doll_cape_z20", 0.2 / 0.24, 0.0),
    ("inventory_doll_cape_z40", 0.4 / 0.24, 0.0),
    ("inventory_doll_cape_zoom", 2.0, 0.0),
    ("inventory_doll_cape_z60", 0.6 / 0.24, 0.0),
    ("inventory_doll_cape_z80", 0.8 / 0.24, 0.0),
    ("inventory_doll_cape_close", 5.0, 0.0),
    ("inventory_doll_cape_back", 0.0, -1571.0),
];
/// `EDEN_DOLL_WORN=race,profession:item,item,…` (shot pages only):
/// [`DOLL_DRESSED_PAGES`] dress the demo appearance in that race (word bits
/// 30..31), profession and composite items instead; `0x<word>:item,…` takes the
/// whole appearance word, `item@color.material` a piece's dye.
pub(super) const DOLL_WORN_ENV: &str = "EDEN_DOLL_WORN";
/// `EDEN_DOLL_HELD=type:file:flags,type:file` (shot pages only):
/// [`DOLL_DRESSED_PAGES`]' character wears these items in equip slots 0 (the
/// lead) and 1 (the offhand), each an item type, a model file and, if given,
/// the item flags (decimal or `0x` hex): in the pane's slots and in the
/// figure's hands, as a live session's.
pub(super) const DOLL_HELD_ENV: &str = "EDEN_DOLL_HELD";

/// [`DOLL_HELD_ENV`]'s items by equip slot; `None` when malformed.
pub(super) fn doll_held_slots(text: &str) -> Option<Vec<Option<eden_client::inventory::ItemData>>> {
    use eden_client::inventory::ItemData;
    let number = |s: &str| {
        let s = s.trim();
        s.strip_prefix("0x")
            .map_or_else(|| s.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())
    };
    let mut slots = Vec::new();
    for item in text
        .split(',')
        .take(eden_client::agent_model::link::COMPOSITE_SLOTS)
    {
        let (item_type, file) = item.split_once(':')?;
        let (file, flags) = file.split_once(':').unwrap_or((file, "0"));
        slots.push(Some(ItemData {
            file_id: number(file)?,
            item_type: u8::try_from(number(item_type)?).ok()?,
            material: 0,
            color: 0,
            value: 0,
            flags: number(flags)?,
        }));
    }
    Some(slots)
}

/// The demo player re-dressed as [`DOLL_WORN_ENV`] says; `None` when unset
/// or malformed (the page logs which).
pub(super) fn doll_worn_kind(text: &str) -> Option<AgentKind> {
    use eden_client::agent_model::synthetic::demo_scene::PLAYER_APPEARANCE;
    use eden_client::armory::style::{StyleChange, restyle};
    /// The appearance word's race field.
    const RACE_SHIFT: u32 = 30;
    const RACE_MASK: u32 = 0b11 << RACE_SHIFT;
    let (who, items) = text.split_once(':')?;
    let appearance = if let Some(hex) = who.trim().strip_prefix("0x") {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        let (race, profession) = who.split_once(',')?;
        let race: u32 = race.trim().parse().ok().filter(|&r| r < 4)?;
        let profession: u8 = profession.trim().parse().ok()?;
        let word = (PLAYER_APPEARANCE & !RACE_MASK) | (race << RACE_SHIFT);
        restyle(word, StyleChange::Profession(profession))?
    };
    // A demo piece re-numbered: this crate does not name the piece type.
    let AgentKind::Player { worn: demo, .. } =
        eden_client::agent_model::synthetic::demo_scene::demo_kinds()
            .into_iter()
            .next()?
    else {
        return None;
    };
    let template = demo.into_iter().next()?;
    let pieces = items
        .split(',')
        .map(|id| {
            let mut piece = template;
            let (id, dye) = id.split_once('@').map_or((id, None), |(i, d)| (i, Some(d)));
            piece.item_id = id.trim().parse().ok()?;
            if let Some((color, material)) = dye.and_then(|d| d.split_once('.')) {
                piece.dye = Some(eden_client::PieceDye {
                    color: color.trim().parse().ok()?,
                    material: material.trim().parse().ok()?,
                });
            }
            Some(piece)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(AgentKind::Player {
        appearance,
        worn: pieces,
    })
}

/// GWToolbox's Alcohol widget at a fixed time left
/// (`alcohol::AlcoholHost::open_shot`).
pub(super) const ALCOHOL_PAGE: &str = "alcohol";
/// GWToolbox's Pcons window, invented counts
/// (`pcons::PconsHost::open_shot`).
pub(super) const PCONS_PAGE: &str = "pcons";
/// The same collapsed, its caption's tick showing.
pub(super) const PCONS_COLLAPSED_PAGE: &str = "pcons_collapsed";
/// GWToolbox's "Salvage All?" prompt over invented items, and its running
/// form (`InventoryHost::open_salvage_shot`).
pub(super) const SALVAGE_ALL_PAGE: &str = "salvage_all";
pub(super) const SALVAGE_ALL_RUNNING_PAGE: &str = "salvage_all_running";
/// GWToolbox's "Transaction quantity" prompt, and its running form
/// (`VendorHost::open_bulk_shot`).
pub(super) const TRANSACT_PAGE: &str = "transact_quantity";
pub(super) const TRANSACT_RUNNING_PAGE: &str = "transact_quantity_running";
/// GWToolbox's Favor overlay, 45 minutes left.
pub(super) const FAVOR_PAGE: &str = "favor";
/// GWToolbox's Current Playbook widget and Playbooks window.
pub(super) const PLAYBOOKS_PAGE: &str = "playbooks";
/// The same with a row's Delete confirm open.
pub(super) const PLAYBOOKS_DELETE_PAGE: &str = "playbooks_delete";
/// GWToolbox's profession and skill pickers.
pub(super) const PICKERS_PAGE: &str = "pickers";
/// GWToolbox's playbook editor (fields and entries).
pub(super) const PLAYBOOK_EDITOR_PAGE: &str = "playbook_editor";
/// The same with a directional path open: its arrows and corner handles.
pub(super) const PLAYBOOK_EDITOR_ARROWS_PAGE: &str = "playbook_editor_arrows";
/// GWToolbox's party damage meter, invented rows.
pub(super) const DAMAGE_PAGE: &str = "party_damage";
/// "Show on top of health bars" on.
pub(super) const DAMAGE_OVERLAY_PAGE: &str = "party_damage_overlay";
/// "Party window offset" 40 (further left).
pub(super) const DAMAGE_OFFSET_PAGE: &str = "party_damage_offset";
/// "Show Condition DPS" on.
pub(super) const DAMAGE_CONDITIONS_PAGE: &str = "party_damage_conditions";
/// GWToolbox's title tracker, invented rows.
pub(super) const TITLE_TRACK_PAGE: &str = "title_tracker";
/// GWToolbox's Active Quest Info widget, invented rows.
pub(super) const ACTIVE_QUEST_PAGE: &str = "active_quest";
/// GWToolbox's Account Inventory, an invented snapshot.
pub(super) const ACCOUNT_INV_PAGE: &str = "account_inventory";
/// GWToolbox's Daily Quests, at an invented date.
pub(super) const DAILY_PAGE: &str = "daily_quests";
/// The completed-mission prompt (the hard-mode ask).
pub(super) const ENTER_PROMPT_PAGE: &str = "enter_prompt";
/// GWToolbox's Completion window, an invented record.
pub(super) const COMPLETION_PAGE: &str = "completion";
/// GWToolbox's Audio Settings, invented sounds.
pub(super) const AUDIO_PAGE: &str = "audio_settings";
/// Its grip and then its left edge dragged with the pointer.
pub(super) const AUDIO_RESIZED_PAGE: &str = "audio_settings_resized";
/// Its "Auto Size" on over the shot's three logged sounds.
pub(super) const AUDIO_AUTO_PAGE: &str = "audio_settings_auto";
/// The same over twelve more: the window grown to them.
pub(super) const AUDIO_AUTO_MANY_PAGE: &str = "audio_settings_auto_many";
/// An item tip with GWToolbox's salvage section.
pub(super) const SALVAGE_TIP_PAGE: &str = "qol_salvage_tip";
/// An item tip with GWToolbox's trader price section (fake quotes).
pub(super) const PRICE_TIP_PAGE: &str = "qol_price_tip";
/// The item tip over a storage slot, a merchant row and a rune
/// trader row, through the live hosts and the pointer
/// (`hud::vendor::ItemTipShot`).
pub(super) const ITEM_TIP_PAGES: [(&str, hud::ItemTipShot); 5] = [
    ("itemtip_storage", hud::ItemTipShot::Storage),
    ("itemtip_merchant", hud::ItemTipShot::Merchant),
    ("itemtip_rune_trader", hud::ItemTipShot::RuneTrader),
    (
        "itemtip_rune_trader_quote",
        hud::ItemTipShot::RuneTraderQuoted,
    ),
    ("itemtip_rune_trader_sell", hud::ItemTipShot::RuneTraderSell),
];
/// The Priest of Balthazar's Unlock Item page over ten list items (invented
/// ids), the third selected, through the live hosts.
pub(super) const PRIEST_ITEMS_PAGE: &str = "hud_priest_items";
/// The Priest's Unlock Hero page over an **invented** hero list
/// (heroes 1 … 10, three unlocked), Tahlkora (3) selected.
pub(super) const PRIEST_HEROES_PAGE: &str = "hud_priest_heroes";
/// The skill trainer's page for an **invented** character that can pay, a
/// known skill selected.
pub(super) const TRAINER_PAGE: &str = "hud_skill_trainer";
/// The same with an unknown skill selected, short of the gold and the skill
/// point.
pub(super) const TRAINER_SHORT_PAGE: &str = "hud_skill_trainer_short";
/// The chat log with **invented** lines on four channels, for
/// GWToolbox's chat colours (set them through `EDEN_PREFS`).
pub(super) const CHAT_COLOURS_PAGE: &str = "qol_chat_colours";
/// The same lines with the Guild and Trade rows recoloured through
/// the Options model (as the colour control sets them; a shot's model is
/// the defaults, not the profile's file).
pub(super) const CHAT_COLOURS_SET_PAGE: &str = "qol_chat_colours_set";
/// Its colours (**invented**): Guild sender red / message orange, Trade
/// sender cyan / message azure.
pub(super) const CHAT_COLOURS_SET: [(eden_client::options::EdenPref, u32); 4] = [
    (eden_client::options::EdenPref::ChatSenderGuild, 0xFFFF_0000),
    (
        eden_client::options::EdenPref::ChatMessageGuild,
        0xFFFF_A500,
    ),
    (eden_client::options::EdenPref::ChatSenderTrade, 0xFF00_FFFF),
    (
        eden_client::options::EdenPref::ChatMessageTrade,
        0xFF00_A5FF,
    ),
];
/// Its lines: channel, **invented** sender, body.
pub(super) const CHAT_COLOURS_LINES: [(eden_client::chat::CommType, &str, &str); 4] = [
    (
        eden_client::chat::CommType::All,
        "Synthetic Alpha",
        // All marks no template links; GWToolbox's `[url;url]` still opens
        // as Eden's own web link (`eden_ui::game::chat::WebLink`): `[name]`.
        "Local line [https://example.invalid/x;https://example.invalid/x] after",
    ),
    (
        eden_client::chat::CommType::Guild,
        "Synthetic Beta",
        // A skill bar and a web link (`eden_ui::game::chat::WebLink`) on an
        // empty equipment code: `[` and the type's text, the name, `]`.
        "Guild [Synthetic Build;OgkjYxXYpS8Weh/GDZ8G0GbGCAA] [https://a.invalid;PkJA]",
    ),
    (
        eden_client::chat::CommType::Trade,
        "Synthetic Gamma",
        "Trade line",
    ),
    (
        eden_client::chat::CommType::Alliance,
        "Synthetic Delta",
        "Alliance line",
    ),
];
/// The skill bar shot pages' **invented** effect times left per slot, ms,
/// for GWToolbox's duration paint: long, medium and short (0 = none).
pub(super) const SHOT_UPTIMES_MS: [u32; 8] = [8000, 0, 0, 4000, 0, 1000, 0, 0];
/// [`SHOT_PAGES`]' parts, in order: the HUD's ([`hud::shot::PAGES`])
/// in their place, the timers' page among them.
const SHOT_PAGE_PARTS: &[&[&str]] = &[
    &[
        "skillbar",
        "skillbar_real",
        "party",
        "inventory_doll",
        "inventory_doll_turned",
        "options",
        "options_eden",
        "options_control",
        "options_interface",
        // One page per section (its first list
        // entry; "options_eden" is General's), then two long features.
        "options_eden_gameplay",
        "options_eden_party",
        "options_eden_combat",
        "options_eden_chat",
        "options_eden_items",
        "options_eden_maps",
        "options_eden_trackers",
        "options_eden_graphics",
        "options_eden_chat_filter",
        "options_eden_trackers_timer",
        // Graphics > Mods.
        "options_eden_graphics_mods",
        // Party & Builds > Party window.
        "options_eden_party_window",
        // Items > Inventory.
        "options_eden_items_inventory",
        // Chat > Chat colours.
        "options_eden_chat_colours",
        // Graphics > Skill Range Rings.
        "options_eden_graphics_skill_rings",
        // Graphics > Danger Rings.
        "options_eden_graphics_danger_rings",
        // Graphics > Loot Beacons.
        "options_eden_graphics_loot_beacons",
        // Graphics > Weather.
        "options_eden_graphics_weather",
        // Combat > Bonds.
        "options_eden_combat_bonds",
        // Maps > Travel (its layout rows).
        "options_eden_maps_travel",
        // Maps > In-game rendering.
        "options_eden_maps_world_render",
        // Gameplay > Camera.
        "options_eden_gameplay_camera",
        // Chat > Chat and Chat > Commands & aliases.
        "options_eden_chat_settings",
        "options_eden_chat_commands",
        // General > Toolbox windows.
        "options_eden_toolbox_windows",
        // Maps > Pathfinding.
        "options_eden_maps_pathfinding",
        // Audio > Text-to-speech.
        "options_eden_speech",
        // The pages rows moved to by subject.
        "options_eden_gameplay_auto_actions",
        "options_eden_party_hero_panels",
        "options_eden_items_material_prices",
        "options_eden_maps_minimap",
        "options_eden_trackers_completion",
        "options_eden_audio",
        "options_eden_combat_skill_monitor",
        "options_eden_trackers_duping",
        OPTIONS_SEARCH_PAGE,
        // The Weather page at its end (the climates).
        shot_pages::WEATHER_END_PAGE,
        // Control at its end (the pad rows).
        shot_pages::CONTROL_PAD_PAGE,
        shot_pages::SOUND_PAGE,
        shot_pages::SOUND_END_PAGE,
        // Trackers > Latency (the widget's place and lock rows).
        shot_pages::LATENCY_PAGE,
        shot_pages::SPEECH_END_PAGE,
        // Trackers > Favor.
        shot_pages::FAVOR_OPTIONS_PAGE,
        shot_pages::FAVOR_RESET_PAGE,
        // Party & Builds > Reroll.
        shot_pages::REROLL_OPTIONS_PAGE,
        shot_pages::DROPS_OPTIONS_PAGE,
        // Maps > Quests (the quest path's line width).
        shot_pages::QUESTS_OPTIONS_PAGE,
        // Trackers > Daily Quests; its window's Nicholas menu.
        shot_pages::DAILY_OPTIONS_PAGE,
        shot_pages::DAILY_NICHOLAS_PAGE,
        shot_pages::SHARE_EXPORT_PAGE,
        shot_pages::SHARE_IMPORT_PAGE,
        shot_pages::SHARE_TOOLBOX_PAGE,
        shot_pages::SHARE_TOOLBOX_IMPORT_PAGE,
        // Its Zaishen Mission's menu; the Armory's piece menu.
        shot_pages::DAILY_MENU_PAGE,
        shot_pages::ARMORY_MENU_PAGE,
        // Items > Inventory, Sort Inventory's equipment pack.
        shot_pages::SORT_OPTIONS_PAGE,
        // General > Hide names, the own name.
        shot_pages::HIDE_NAMES_OPTIONS_PAGE,
        // General > Notifications, the test button and its line.
        shot_pages::NOTIFY_OPTIONS_PAGE,
        // General > Widgets, the features' boxes.
        shot_pages::MODULES_OPTIONS_PAGE,
        // Graphics > Day and Night.
        shot_pages::DAY_NIGHT_OPTIONS_PAGE,
        // The bug report window, a note and a mark (`bug_window`).
        bug_window::SHOT_PAGE,
        bug_window::SHOT_SAVED_PAGE,
        // The Help window, invented rows (`help_window`).
        help_window::SHOT_PAGE,
        help_window::SHOT_NARROW_PAGE,
        // The client's Party Search window, invented rows (`party_list`).
        party_list::SHOT_PAGES[0],
        party_list::SHOT_PAGES[1],
        party_list::SHOT_PAGES[2],
        party_list::SHOT_PAGES[3],
        party_list::SHOT_PAGES[4],
        party_list::SHOT_PAGES[5],
        party_list::SHOT_PAGES[6],
        party_list::SHOT_PAGES[7],
        party_list::SHOT_PAGES[8],
        // The client's report window (`report_window`).
        report_window::SHOT_PAGES[0],
        report_window::SHOT_PAGES[1],
        report_window::SHOT_PAGES[2],
        // The chat's command suggestions (`command_suggest`).
        command_suggest::SHOT_PAGES[0],
        command_suggest::SHOT_PAGES[1],
        command_suggest::SHOT_PAGES[2],
        command_suggest::SHOT_PAGES[3],
        command_suggest::SHOT_PAGES[4],
        command_suggest::SHOT_PAGES[5],
        command_suggest::SHOT_PAGES[6],
        chat_cmds::part1::RESET_SHOT_PAGE,
    ],
    hud::shot::PAGES.split_at(58).0,
    &[
        // GWToolbox's Timer and Latency widgets (`hud::timers`).
        hud::timers::SHOT_PAGE,
    ],
    hud::shot::PAGES.split_at(58).1,
    &[
        // GWToolbox's Party Search window.
        hud::party_search::SHOT_PAGE,
        // The Tournament Information window.
        hud::auto_tourn::SHOT_PAGE,
        hud::auto_tourn::SHOT_LIST_PAGE,
        hud::auto_tourn::SHOT_LIST_TALL_PAGE,
        // The Feat board, invented rows.
        hud::feat_board::SHOT_PAGE,
        // GWToolbox's Trade window.
        hud::trade_window::SHOT_PAGES[0],
        hud::trade_window::SHOT_PAGES[1],
        hud::trade_window::SHOT_PAGES[2],
        hud::trade_window::SHOT_PAGES[3],
        hud::trade_window::SHOT_PAGES[4],
        hud::trade_window::SHOT_PAGES[5],
        // GWToolbox's GWMarket window, invented rows.
        hud::market_window::SHOT_PAGE,
        // Its compiled-out selling windows, an invented shop.
        hud::market_shop_window::SHOT_MY_SHOP_PAGE,
        hud::market_shop_window::SHOT_ITEM_PAGE,
        // The item window from the inventory's "Sell Item on GWMarket".
        hud::market_shop_window::SHOT_SELL_PAGE,
        // The material price viewer.
        hud::material_prices::SHOT_PAGE,
        hud::material_prices::SHOT_DYES_PAGE,
        hud::material_prices::SHOT_RUNES_PAGE,
        hud::material_prices::SHOT_HISTORY_PAGE,
        // The whole HUD of the mobile interface.
        mobile::SHOT_PAGES[0],
        mobile::SHOT_PAGES[1],
        mobile::SHOT_PAGES[2],
        // Its menu's pages.
        mobile::menu::SHOT_PAGES[0].0,
        mobile::menu::SHOT_PAGES[1].0,
        mobile::menu::SHOT_PAGES[2].0,
        mobile::menu::SHOT_PAGES[3].0,
        mobile::menu::SHOT_PAGES[4].0,
        mobile::menu::SHOT_PAGES[5].0,
        mobile::menu::SHOT_PAGES[6].0,
        mobile::menu::SHOT_PAGES[7].0,
        mobile::menu::SHOT_PAGES[8].0,
        mobile::menu::SHOT_PAGES[9].0,
        mobile::menu::SHOT_PAGES[10].0,
        mobile::menu::SHOT_PAGES[11].0,
        mobile::menu::SHOT_PAGES[12].0,
        mobile::menu::SHOT_PAGES[13].0,
        mobile::menu::SHOT_PAGES[14].0,
        mobile::menu::SHOT_PAGES[15].0,
        mobile::menu::SHOT_PAGES[16].0,
        mobile::menu::SHOT_PAGES[17].0,
        mobile::menu::SHOT_PAGES[18].0,
        shot_pages::HAIR_PAGE,
        shot_pages::HAIR_SCROLLED_PAGE,
        shot_pages::MERC_PAGE,
        shot_pages::MERC_REGISTERED_PAGE,
        shot_pages::DYE_PAGE,
        shot_pages::SELECT_MISSION_PAGE,
        shot_pages::BATTLE_BUTTON_PAGE,
        shot_pages::BATTLE_GUIDE_PAGE,
        shot_pages::BATTLE_GUIDE_NAME_PAGE,
        shot_pages::BATTLE_TOURNAMENT_PAGE,
        shot_pages::BATTLE_REGISTER_PAGE,
        shot_pages::BATTLE_WITHDRAW_PAGE,
        mobile::menu::SHOT_BAGS,
        mobile::menu::SHOT_STORAGE,
        mobile::menu::SHOT_UNCLAIMED,
        mobile::menu::SHOT_MISSION,
        mobile::menu::SHOT_GRAPHICS,
        // GWToolbox's effect countdown (`effect_feed::open_shot`).
        EFFECTS_TIMERS_PAGE,
        // The Skills and Attributes window (`skills_feed::open_shot`).
        SKILLS_WINDOW_PAGE,
        // The Hero window (`skills_feed::open_hero_shot`).
        HERO_WINDOW_PAGE,
        HERO_TITLES_PAGE,
        HERO_ACCOUNT_PAGE,
        // The Skills window with its sort menu open.
        SKILLS_MENU_PAGE,
        // The skill template Code and Load dialogs.
        SKILLS_TEMPLATES_PAGE,
        SKILLS_TEMPLATES_LOAD_PAGE,
        SKILLS_TEMPLATES_RENAME_PAGE,
        SKILLS_TEMPLATE_LINK_PAGE,
        // A cinematic's effects (`cinematic::CinematicHost::open_shot`).
        CINEMATIC_PAGE,
        // The defeat dialog (`auto_sends::open_defeat_shot`).
        auto_sends::DEFEAT_PAGE,
        // An invented agent dialogue line.
        agent_dialogue::SHOT_PAGE,
        // An invented hero's unlock blurb.
        unlock_blurb::SHOT_PAGE,
        // The interaction list with invented rows.
        proximity::SHOT_PAGE,
        // The Skills window's described bar (the grip pressed).
        SKILLS_DESCRIBED_PAGE,
        SKILLS_ALL_ATTRIBS_PAGE,
        // The `PvP` equipment window (`inventory_feed::pvp`).
        PVP_ITEM_PAGE,
        // The Armory (`armory_host`).
        ARMORY_PAGE,
        ARMORY_PLAIN_PAGE,
        ARMORY_STYLED_PAGE,
        ARMORY_UNNAMED_PAGE,
        ARMORY_MIX_PAGE,
        ARMORY_SELECTED_PAGE,
        ARMORY_MATCH_PAGE,
        ARMORY_WIDE_PAGE,
        ARMORY_MIN_PAGE,
        // The Skills window's list grouped by warm-up.
        SKILLS_SORT_PAGE,
        // The Inventory dialog with the mock party's posse roster.
        INVENTORY_POSSE_PAGE,
        INVENTORY_SELL_MENU_PAGE,
        INVENTORY_IDENTIFY_MENU_PAGE,
        DOLL_DRESSED_PAGES[0].0,
        DOLL_DRESSED_PAGES[3].0,
        DOLL_DRESSED_PAGES[6].0,
        DOLL_DRESSED_PAGES[7].0,
        // GWToolbox's Alcohol widget and Pcons window.
        ALCOHOL_PAGE,
        PCONS_PAGE,
        PCONS_COLLAPSED_PAGE,
        SALVAGE_ALL_PAGE,
        SALVAGE_ALL_RUNNING_PAGE,
        TRANSACT_PAGE,
        TRANSACT_RUNNING_PAGE,
        FAVOR_PAGE,
        PLAYBOOKS_PAGE,
        PLAYBOOKS_DELETE_PAGE,
        PICKERS_PAGE,
        PLAYBOOK_EDITOR_PAGE,
        PLAYBOOK_EDITOR_ARROWS_PAGE,
        DAMAGE_PAGE,
        DAMAGE_OVERLAY_PAGE,
        DAMAGE_OFFSET_PAGE,
        DAMAGE_CONDITIONS_PAGE,
        // The dressed doll's finer zoom steps.
        DOLL_DRESSED_PAGES[1].0,
        DOLL_DRESSED_PAGES[2].0,
        DOLL_DRESSED_PAGES[4].0,
        DOLL_DRESSED_PAGES[5].0,
        // GWToolbox's title tracker, invented rows.
        TITLE_TRACK_PAGE,
        // GWToolbox's Active Quest Info widget.
        ACTIVE_QUEST_PAGE,
        // GWToolbox's Account Inventory.
        ACCOUNT_INV_PAGE,
        // GWToolbox's Daily Quests.
        DAILY_PAGE,
        // GWToolbox's completed-mission prompt.
        ENTER_PROMPT_PAGE,
        SALVAGE_TIP_PAGE,
        PRICE_TIP_PAGE,
        ITEM_TIP_PAGES[0].0,
        ITEM_TIP_PAGES[1].0,
        ITEM_TIP_PAGES[2].0,
        ITEM_TIP_PAGES[3].0,
        ITEM_TIP_PAGES[4].0,
        PRIEST_ITEMS_PAGE,
        PRIEST_HEROES_PAGE,
        TRAINER_PAGE,
        TRAINER_SHORT_PAGE,
        CHAT_COLOURS_PAGE,
        CHAT_COLOURS_SET_PAGE,
        // GWToolbox's Completion and Audio Settings.
        COMPLETION_PAGE,
        AUDIO_PAGE,
        AUDIO_RESIZED_PAGE,
        AUDIO_AUTO_PAGE,
        AUDIO_AUTO_MANY_PAGE,
        // An Eden row's hover hint.
        OPTIONS_HINT_PAGE,
        // A friend's action menu with the name, a
        // hovered posse doll.
        hud::friends::SHOT_MENU_PAGE,
        // A friend row under the pointer.
        hud::friends::SHOT_HOVER_PAGE,
        INVENTORY_POSSE_HOVER_PAGE,
        // An Options list editor at the top of its page.
        eden_feeds::options::lists::SHOT_PAGE,
        // The Game view's area label.
        hud::GAME_LABEL_SHOT_PAGE,
        // A name tag per category, by the Agent Appearance rules.
        name_tags::RULES_SHOT_PAGE,
        // The reward screen and the Hint window.
        hud::REWARD_SCREEN_SHOT_PAGE,
        hud::HINT_SHOT_PAGE,
        // The skill tome window.
        hud::SKILL_TOME_SHOT_PAGE,
        // The Signet of Capture dialog.
        hud::SKILL_CAPTURE_SHOT_PAGE,
        // `StoC 130`'s skill place dialog.
        hud::SKILL_PLACE_SHOT_PAGE,
        // An NPC dialog's skill option with its skill tip.
        hud::NPC_SKILL_HOVER_SHOT_PAGE,
        // The faction donation page.
        hud::FACTION_SHOT_PAGE,
        // The frame profiler over synthetic frames.
        hud::dev_tools::PROFILER_SHOT_PAGE,
        // The Packet Logger with "Log NPC Dialogs" lines.
        hud::dev_tools::PACKET_LOGGER_SHOT_PAGE,
        // The String Decoder with a decoded string.
        hud::dev_tools::STRING_DECODER_SHOT_PAGE,
        hud::dev_tools::STRING_DECODER_TALL_SHOT_PAGE,
    ],
    // GWToolbox windows opened by their Options switch.
    &tb_window_shots::NAMES,
];
/// The names of the shot pages.
pub(super) const SHOT_PAGES: [&str; eden_client::join::joined_len(SHOT_PAGE_PARTS)] =
    eden_client::join::joined(SHOT_PAGE_PARTS, "");

impl WorldUi {
    /// The shot's names, after its page hook (`crate::ui_shot`, which holds
    /// the string service): the Skills window page's player, and the
    /// template dialog's strings composed from it.
    pub fn shot_names(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        self.skills.shot_name(service);
        self.skills.compose_templates(tree, res, service);
        self.skills.compose_groups(service);
        self.cinematic.strings(service);
        // The Hero window's pages (`hero_window*` shot pages).
        self.skills.compose_account(service);
        let body = self.skills.hero_titles_body();
        let skill_host = &mut self.skill_host;
        self.titles
            .frame(tree, service, body, Some(titles::SHOT_PLAYER), 0, || {
                skill_host.data()
            });
        self.help_frame(tree, res, service);
        self.party_list_frame(tree, res, service);
        self.battle_guide_frame(tree, res, service);
        self.report_frame(tree, res, service);
        // The timers' shot page, in the pass's language.
        self.timers_shot(tree, service);
        // The Game view's label shot page.
        self.game_label_shot(tree, res, service);
        // The name tag rules shot page.
        self.tag_rules_shot_frame(tree, res, service);
        // The title tracker's and the account
        // inventory's shot pages.
        self.title_track_shot(tree, service);
        self.title_track_fit(tree, res);
        self.hud.quests.active_fit(tree, res);
        self.account_inv_shot(tree, service);
        // The Daily Quests shot page.
        self.daily_shot(tree, service);
        // The Completion and Audio Settings shot pages.
        self.completion_shot(tree, service);
        self.completion_fit(tree, res);
        self.audio_shot(tree);
        self.tb_window_shot_frame(tree);
        // The Party Search window's shot page.
        self.party_search_shot(tree, service);
        // The Tournament window's shot page.
        self.hud.auto_tourn.frame(tree, service);
        // The Feat board's shot page.
        self.hud.feat_board.frame(tree, service);
        // The Trade window's shot page (and, past it, the frame that closes the
        // window).
        if self.hud.trade_window.shot || self.hud.trade_window.is_open() {
            self.trade_window_frame(tree, service);
            self.trade_window_measure(tree, res);
        }
        // GWToolbox's GWMarket window's shot page (likewise).
        if self.hud.market_window.shot
            || self.hud.market_window.is_open()
            || self.hud.market_window.shop.shot.is_some()
        {
            self.market_window_frame(tree, service);
        }
        // The material price viewer's shot page.
        if self.hud.material_prices.shot || self.hud.trade_window.is_open() {
            self.material_prices_frame(tree, service, res.strings());
            self.material_prices_measure(tree, res);
        }
        // The salvage tip shot page's texts; the
        // item tip pages' hovered slot or row.
        self.item_tip_shot_frame(tree, service);
        // The Priest hero page's card doll (a shot runs no map
        // view to set the posse subjects).
        if self.priest_items_shot {
            let subjects = self
                .posse_doll_request()
                .into_iter()
                .map(|(id, _)| (id, self.hud.unlock_hero_doll_kind(id)))
                .collect();
            self.posse_dolls.set_subjects(subjects);
        }
        let hud_tip = self.hud.item_tip_owner(tree);
        self.inventory_host.shot_tip_strings(tree, service, hud_tip);
        // The Salvage All prompt's shot page: its item names.
        self.inventory_host.name_salvage_shot(tree, service);
        // The chat colours page's lines out of the log once it ended.
        if std::mem::take(&mut self.chat_colours_clear) {
            let mut sinks = Sinks {
                service,
                strings: res.strings(),
            };
            self.chat.clear_log(tree, &mut sinks);
        }
        // The chat colours page's lines into the log (a shot runs
        // no link frame to pump them).
        if self.chat_colours_shot {
            // The colours as `hud_frame` sets them each world frame (a UI
            // shot runs no world frame).
            let chat_colours =
                eden_client::qol::chat_colours::ChatColours::from_prefs(self.options.prefs());
            self.chat.set_colours(tree, chat_colours);
            service.set_palette(chat_colours.palette());
            let mut sinks = Sinks {
                service,
                strings: res.strings(),
            };
            self.chat.pump(tree, &mut sinks);
        }
        // The friend menu shot page's rows and entries.
        self.hud.friends.shot_strings(tree, service);
    }
}
