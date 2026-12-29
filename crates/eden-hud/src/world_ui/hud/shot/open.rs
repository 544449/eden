//! The pages by name.

use eden_client::agent_text::filter::Relation;
use eden_client::target_bar::{self, status};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::Tree;
use eden_ui::game::bundle::BundleButton;
use eden_ui::game::inventory::gold::GoldSplit;
use eden_ui::game::item_drop::DropConfirm;
use eden_ui::game::item_split::QuantityBox;
use eden_ui::game::mission::{Panel, PanelWindow, Row};
use eden_ui::game::target::TargetWindow;

use super::npc::{NPC_ANSWERS, NPC_BODY, NPC_HAT_ROUNDS, NPC_HATS, NPC_STYLIST};
use super::shops::{
    collect_view, craft_view, customize_view, sell_view, storage_view, vendor_view,
};
use super::status_pages::{item, target_view};
use super::toolbox_pages::faction_rows;
use super::{
    BOW, CLOCK_TEMPLATES, DESTROY_CONFIRM_PAGE, DROP_GOLD, DROP_ITEM, DROP_STACK, EMBLEMER_PAGE,
    FOCUS, HudShot, ListPage, OWN_TOKEN, Opened, SHIELD, SLOT_PROBES, SWORD, UNDECODED,
    UPKEEP_TIP_STRINGS, WAND, hover, name, named,
};

/// The HUD's shot pages, in the order `WorldUi::shot_pages` lists them.
pub(crate) const PAGES: [&str; 135] = [
    "hud_strings",
    "hud_target",
    // The cast bar.
    "hud_cast_bar",
    "hud_target_tip",
    "hud_target_ally",
    "hud_target_npc",
    "hud_status",
    // The stat bars and the compass under resized saved rows.
    "hud_status_rows",
    "hud_mission",
    // A countdown with its Cancel button; a tournament's with all three.
    "hud_countdown",
    "hud_tournament_wait",
    "hud_quest_log",
    // The task tracker at its place, and on the right half of the screen.
    "hud_task_tracker",
    "hud_quest_confirm",
    "hud_weapon_bar",
    "hud_upkeep",
    "hud_drop_confirm",
    "hud_drop_quantity",
    "hud_drop_gold",
    "hud_bundle",
    "hud_heroes",
    "hud_heroes_snap",
    "hud_hero_rows",
    "hud_pet",
    "hud_pet_rows",
    "hud_guild_roster",
    "hud_guild_status",
    "hud_guild_invites",
    "hud_guild_alliance",
    "hud_guild_unguilded",
    "hud_friends",
    "hud_friends_rename",
    "hud_observer",
    "hud_observer_leave",
    "hud_observed_parties",
    "hud_observe_switch",
    "hud_score_chart",
    "hud_vendor",
    "hud_vendor_sell",
    "hud_trader",
    // The trader grown by half each way, inside the screen.
    "hud_trader_grown",
    "hud_salvage",
    "hud_upgrade",
    "hud_vendor_craft",
    "hud_npc_stylist",
    "hud_npc_hats",
    "hud_npc_answers",
    "hud_url_ask",
    "hud_storage",
    "hud_storage_materials",
    // The desktop's unclaimed items dialog.
    "hud_unclaimed",
    "hud_lord_services",
    "hud_priest_skills",
    "hud_priest_skills_free",
    "hud_emblemer",
    // The Guild Registrar's page (service 8).
    "hud_registrar",
    // The account-name page (service 0) and its confirm.
    "hud_acct_name",
    "hud_acct_name_confirm",
    "hud_vendor_customize",
    "hud_vendor_collect",
    "hud_party_effects",
    // The party window's pets and allies (roster lists 3, 4).
    "hud_party_allies",
    // The minion list, a fake feed.
    "hud_party_minions",
    // The party window's minion frame (the mobile interface, an explorable).
    "hud_party_window_minions",
    // The Announcement window (`StoC 51`), a client paragraph for its text.
    "hud_announcement",
    // The client's NotifyText window.
    "hud_notify_text",
    // The client's Book window (a Bonus Mission Pack book's contents).
    "hud_book",
    "hud_book_page",
    "hud_book_empty",
    "hud_book_turn",
    "hud_book_scroll",
    "hud_book_container",
    // A cipher book's window.
    "hud_book_cipher",
    // GWToolbox's Observer Parties window.
    "hud_qol_observer",
    // Its header's columns menu.
    "hud_qol_observer_menu",
    // GWToolbox's Observer Player window.
    "hud_qol_observer_player",
    // The list windows at their default size,
    // a long name cut to its column.
    "hud_list_observer_player",
    "hud_list_observer_target",
    "hud_list_target_info",
    "hud_list_duping",
    // GWToolbox's Observer Export window.
    "hud_qol_observer_export",
    // GWToolbox's Info window.
    "hud_info_window",
    // Its item section (Dyes / Dye tint).
    "hud_info_window_item",
    // A living agent's animation rows.
    "hud_info_window_agent",
    // GWToolbox's Health and Distance widgets beside the target bar.
    "hud_qol",
    // GWToolbox's Enemy Window and Bonds widget.
    "hud_qol_lists",
    // GWToolbox's Skill Monitor widget.
    "hud_skill_monitor",
    // The client's damage monitor.
    "hud_damage_monitor",
    // GWToolbox's skill bar effect monitor.
    "hud_skillbar_effects",
    // GWToolbox's Drop Tracker.
    "hud_qol_drops",
    // GWToolbox's Builds window.
    "hud_qol_builds",
    // GWToolbox's Travel window.
    "hud_travel",
    // Travel without its title bar, without its
    // close button, auto-sized.
    "hud_travel_no_titlebar",
    "hud_travel_no_close",
    "hud_travel_auto_size",
    // GWToolbox's Reroll window.
    "hud_qol_reroll",
    // A name tag's beta-mode badges.
    "hud_qol_badges",
    // GWToolbox's Hotkeys window.
    "hud_qol_hotkeys",
    // The "Create Hotkey" popup open.
    "hud_qol_hotkeys_create",
    // A Use Item by model, an Action and a Use Item by
    // slot selected.
    "hud_qol_hotkeys_item",
    "hud_qol_hotkeys_action",
    "hud_qol_hotkeys_use_slot",
    // An Equip Item by item, and its picker open.
    "hud_qol_hotkeys_equip",
    "hud_qol_hotkeys_equip_pick",
    // A Hotkey Group selected (open, two members), and one of its members.
    "hud_qol_hotkeys_group",
    "hud_qol_hotkeys_member",
    // The client's network status light and its tip.
    "hud_qol_net_status",
    // The widgets at GWToolbox's text sizes, at 16 px, and
    // GWToolbox's main window.
    "hud_qol_text_sizes",
    "hud_qol_text_small",
    "hud_qol_main_window",
    // The Options colour control and its picker.
    "hud_qol_colour_pick",
    // The trash's destroy prompt
    // (the trash's destroy item), no item named.
    DESTROY_CONFIRM_PAGE,
    // The Hero Builds team editor (`builds::hero_editor`).
    "hud_qol_hero_editor",
    // The player's row edited (its pcons),
    // a build menu open (View, Copy).
    "hud_qol_hero_editor_player",
    // The player's row's reroll icon in Load's
    // place, hovered (its tip).
    "hud_qol_hero_editor_reroll",
    // The hero list open, by profession, with
    // the profession icons.
    "hud_qol_hero_editor_heroes",
    // Target Info with wiki rows and its wiki button.
    "hud_target_info_wiki",
    // The texture-pack drop toast (`game::drop_toast`), an
    // invented pack's "installed" line, no drop.
    "hud_drop_toast",
    // GWToolbox's Faction Leaderboard window, invented rows.
    "hud_faction_leaderboard",
    // GWToolbox's Agent Appearance window, the seeded
    // rules, the first selected, an invented target's readout.
    "hud_qol_agent_appearance",
    // The Playstyle Restrictions window, its
    // campaign order shown, enforced.
    "hud_playstyle",
    // The Agent Appearance window, the rule's colour
    // field's picker open.
    "hud_qol_agent_appearance_pick",
    // GWToolbox's Materials window, no trader, one
    // Price Check queued.
    "hud_materials",
    // The same, the first bundle's image hovered
    // (its tip shows).
    "hud_materials_tip",
    // The same, the first bundle's price text hovered (the conset tip).
    "hud_materials_conset",
    // GWToolbox's weather settings window, the
    // defaults, Heavy Rain and Temperate shown.
    "hud_weather_editor",
    // The same scrolled to its end: the climates, Temperate forced.
    "hud_weather_editor_end",
    // GWToolbox's Day and Night window (`day_night::SHOT_PAGES`).
    super::super::day_night::SHOT_PAGES[0],
    super::super::day_night::SHOT_PAGES[1],
    super::super::day_night::SHOT_PAGES[2],
    super::super::day_night::SHOT_PAGES[3],
    super::super::day_night::SHOT_PAGES[4],
    super::super::day_night::SHOT_PAGES[5],
    super::super::day_night::SHOT_PAGES[6],
    super::super::day_night::SHOT_PAGES[7],
];

impl HudShot {
    /// Opens page `name` (one of [`PAGES`]); `false` when it is not one.
    /// `forms`: the forms file (the gold prompt is placed by one).
    #[allow(clippy::too_many_lines, reason = "one arm per shot page")]
    pub(crate) fn open(&mut self, tree: &mut Tree, forms: Option<&UiForms>, page: &str) -> bool {
        self.close(tree);
        if !PAGES.contains(&page) {
            return false;
        }
        match page {
            "hud_strings" => {
                let text = |key| Row::Text {
                    key,
                    colour: 0xffff_ffff,
                };
                let rows: Vec<Row> = UNDECODED
                    .iter()
                    .chain(&UPKEEP_TIP_STRINGS)
                    .map(|&id| text(StringKey::Plain(id)))
                    .collect();
                // The two clock templates with `%str1%`..`%str3%` filled by
                // three known strings, to place their slots (the second
                // panel: the first is full).
                let templates: Vec<Row> = CLOCK_TEMPLATES
                    .iter()
                    .filter_map(|&t| StringKey::nested(t, &SLOT_PROBES).map(text))
                    .collect();
                for (which, rows) in [(Panel::Status, rows), (Panel::Progress, templates)] {
                    let mut w = PanelWindow::open(tree, which);
                    w.sync(tree, rows, 1.0);
                    self.opened.push(Opened::Panel(w));
                }
            }
            "hud_target" => self.target(tree),
            "hud_cast_bar" => self.cast_bar(tree),
            "hud_target_tip" => {
                self.target(tree);
                // The pointer over the monitor's warmup row's icon.
                let at = self.opened.iter().find_map(|w| match w {
                    Opened::Monitor(m) => tree.abs_rect(m.frame),
                    _ => None,
                });
                if let Some(r) = at {
                    let side = r.w.min(r.h);
                    hover(tree, eden_ui::game::Rect::new(r.x, r.y, side, side));
                }
            }
            "hud_target_ally" => {
                let view = target_view(
                    Relation::Ally,
                    OWN_TOKEN,
                    Some(status::POISONED | status::ENCHANTED),
                    0.45,
                );
                self.opened
                    .push(Opened::Target(TargetWindow::open(tree, &view)));
            }
            "hud_target_npc" => {
                let view = target_view(Relation::Npc, target_bar::token::NON_COMBATANT, None, 1.0);
                self.opened
                    .push(Opened::Target(TargetWindow::open(tree, &view)));
            }
            "hud_status" => self.status(tree),
            "hud_status_rows" => self.status_rows(tree),
            "hud_mission" => self.mission(tree),
            "hud_countdown" => self.countdown(tree, false),
            "hud_tournament_wait" => self.countdown(tree, true),
            "hud_quest_log" => self.quests(tree, false),
            "hud_task_tracker" => self.trackers(tree),
            "hud_quest_confirm" => self.quests(tree, true),
            "hud_weapon_bar" => self.weapons(tree),
            "hud_upkeep" => self.upkeep(tree),
            "hud_drop_confirm" => {
                let w = DropConfirm::open(
                    tree,
                    DROP_ITEM,
                    eden_client::item_drop::text::CONFIRM_TRADED,
                );
                self.opened.push(Opened::Confirm(w));
            }
            "hud_drop_quantity" => {
                let w = QuantityBox::open(tree, DROP_ITEM, DROP_STACK);
                self.opened.push(Opened::Quantity(w));
            }
            "hud_drop_gold" => {
                use eden_client::item_drop::text;
                let w = forms.and_then(|f| {
                    GoldSplit::open(tree, f, text::GOLD_PROMPT, text::GOLD_OK, DROP_GOLD)
                });
                self.opened.extend(w.map(Opened::Gold));
            }
            "hud_bundle" => {
                let w = BundleButton::open(tree);
                w.set_held(tree, true);
                self.opened.push(Opened::Bundle(w));
            }
            "hud_heroes" => self.heroes(tree),
            "hud_heroes_snap" => self.heroes_snap(tree),
            "hud_hero_rows" => self.hero_rows(tree),
            "hud_pet" => self.pet(tree),
            "hud_pet_rows" => self.pet_rows(tree),
            guild if guild.starts_with("hud_guild") => {
                let (view, page, confirm) = super::super::guild::shot_view(guild);
                let mut w = eden_ui::game::guild_window::GuildWindow::open(tree, &view, page);
                w.layout(tree, forms, None);
                if let Some(text) = confirm {
                    w.open_box(
                        tree,
                        text,
                        &eden_client::guild_window::PROMPT_BUTTONS,
                        false,
                    );
                }
                self.opened.push(Opened::Guild(Box::new(w)));
            }
            "hud_friends" | "hud_friends_rename" | "hud_observer" => {
                self.open_social(tree, forms, page);
            }
            "hud_observer_leave" => {
                self.opened
                    .push(Opened::Leave(super::super::observer::open_leave(tree)));
            }
            "hud_observed_parties" => self.observed_parties(tree),
            "hud_observe_switch" => self.observe_switch(tree, forms),
            "hud_party_effects" => self.party_effects(tree, forms),
            "hud_party_allies" => self.party_allies(tree, forms),
            "hud_party_window_minions" => self.party_window_minions(tree, forms),
            "hud_party_minions" => {
                let view = eden_ui::game::party_minions::demo_view();
                let w = eden_ui::game::party_minions::MinionWindow::open(tree, &view);
                self.opened.push(Opened::Minions(Box::new(w)));
            }
            "hud_announcement" => {
                // OURS: a client paragraph stands in for the server's text.
                let text = eden_client::ui_strings::StringKey::Id(0x14f);
                let w = eden_ui::game::announcement::AnnouncementWindow::open(tree, text);
                self.opened.push(Opened::Announcement(Box::new(w)));
            }
            "hud_notify_text" => {
                // OURS: a client paragraph stands in for the server's
                // blurb, shown at once (no timers on a shot page).
                let mut w = eden_ui::game::notify_text::NotifyTextWindow::open(tree);
                let text = eden_client::ui_strings::StringKey::Id(0x14f);
                w.add(
                    tree,
                    eden_ui::game::text::LabelText::Client(eden_ui::game::strings::TextSlot::new(
                        text,
                    )),
                );
                for (_, f) in w.frames() {
                    tree.set_opacity(f, 1.0);
                }
                self.opened.push(Opened::NotifyText(w));
            }
            "hud_book" | "hud_book_page" | "hud_book_empty" | "hud_book_turn" => {
                // OURS: book 20's contents (6 pages: the right page shows
                // its cover and subtitle; page 1 in the book, page 2's item
                // carried), or its page 2 open; client strings stand in for
                // the item's name and the pages' texts the server sends.
                use eden_ui::game::book::{AddPage, BookModel, OpenPage, TocEntry};
                use eden_ui::game::text::LabelText;
                // Short client labels (a title, Buy, Sell, a caption).
                const TITLES: [u32; 5] = [0x337, 0x157f4, 0x3c4, 0x415, 0x34a];
                let Some(def) = eden_client::book::def(20) else {
                    eden_base::report::ui_demo_report(&format_args!("hud shot: no book 20"));
                    return true;
                };
                let side = |s| {
                    eden_client::book::toc_range(s, def.pages)
                        .zip(TITLES.iter().cycle())
                        .map(|(page, &id)| TocEntry {
                            page,
                            title: Some(LabelText::client(id)),
                            add: match page {
                                1 => AddPage::Owned,
                                2 => AddPage::Addable(1),
                                _ => AddPage::Hidden,
                            },
                        })
                        .collect()
                };
                // The open page: page 1 (in the book), or page 2 (not:
                // the empty page, its item carried).
                // The turn: from page 1 back to the contents, held with its
                // fold 205 across; page 1 beside it.
                let turn = page == "hud_book_turn";
                let owned = page == "hud_book_page" || turn;
                let at = if owned { 1 } else { 2 };
                let open = (page != "hud_book").then(|| OpenPage {
                    page: at,
                    title: Some(LabelText::client(TITLES[0])),
                    // A paragraph.
                    body: Some(LabelText::client(0x14f)),
                    picture: eden_client::book::page_image(20, at),
                    owned,
                    add: if owned {
                        AddPage::Owned
                    } else {
                        AddPage::Addable(1)
                    },
                    remove: false,
                });
                let model = BookModel {
                    title: Some(LabelText::client(0x10de9)),
                    image: def.image,
                    subtitle: def.subtitle,
                    left: side(eden_client::book::Side::Left),
                    right: side(eden_client::book::Side::Right),
                    numbered: true,
                    pages: def.pages,
                    open,
                    mission: Some(true),
                    flip_from: None,
                };
                let w = if turn {
                    // Page 1 left for the contents.
                    let to = BookModel {
                        open: None,
                        flip_from: Some(1),
                        ..model.clone()
                    };
                    let w = eden_ui::game::book::BookWindow::open_turning(tree, to, Some(model));
                    w.hold_turn(tree, 410.0);
                    w
                } else {
                    eden_ui::game::book::BookWindow::open(tree, model)
                };
                self.opened.push(Opened::Book(w));
            }
            "hud_book_scroll" => {
                // OURS: a scroll with a client paragraph standing in for
                // its page's text.
                let body = eden_ui::game::text::LabelText::client(0x14f);
                let w = eden_ui::game::book::ScrollWindow::open(tree, Some(body));
                self.opened.push(Opened::Scroll(w));
            }
            "hud_book_container" => {
                // OURS: book 6 with its six pages in it, named by its
                // item's name string.
                use eden_ui::game::book::{ContainerCell, ContainerModel, ContainerWindow};
                const BOOK: u32 = 6;
                const NAME: u32 = 74_700;
                let model = ContainerModel {
                    title: eden_ui::game::text::LabelText::client(NAME),
                    cells: (1..=6)
                        .map(|page| ContainerCell {
                            page,
                            icon: eden_client::book::container_picture(BOOK, page),
                            owned: true,
                            tip: None,
                        })
                        .collect(),
                };
                let w = ContainerWindow::open(tree, &model);
                self.opened.push(Opened::Container(w));
            }
            "hud_qol_observer" => {
                let w = super::super::qol_observer::PartiesShot::open(tree);
                self.opened.push(Opened::Table(w));
            }
            "hud_qol_observer_menu" => {
                let w = super::super::qol_observer::PartiesShot::open_menu(tree);
                self.opened.push(Opened::Table(w));
            }
            // GWToolbox's Observer Player window.
            "hud_qol_observer_player" => {
                use eden_client::eden_text::{EdenText, resolve};
                let title = resolve(
                    EdenText::OptionsObserverPlayerWindow,
                    None,
                    eden_client::ui_strings::Language::ENGLISH,
                );
                let data = self.skills();
                let w = super::super::qol_observer::windows::shot_window(tree, &title, data);
                self.opened.push(Opened::QolList(w));
            }
            "hud_list_observer_player" => self.list_long(tree, ListPage::ObserverPlayer),
            "hud_list_observer_target" => self.list_long(tree, ListPage::ObserverTarget),
            "hud_list_target_info" => self.list_long(tree, ListPage::TargetInfo),
            "hud_list_duping" => self.list_long(tree, ListPage::Duping),
            "hud_target_info_wiki" => self.target_info_wiki(tree),
            // GWToolbox's Observer Export window (English).
            "hud_qol_observer_export" => {
                use eden_client::eden_text::{EdenText, resolve};
                use eden_ui::game::observer_export_window::{
                    ExportTexts, MatchInfo, ObserverExportWindow,
                };
                let en = eden_client::ui_strings::Language::ENGLISH;
                let text = |key| resolve(key, None, en);
                let texts = ExportTexts {
                    title: text(EdenText::OptionsObserverExportWindow),
                    export: text(EdenText::QolObserverExportJson),
                    heading: text(EdenText::QolObserverExportMatchInfo),
                    match_type: text(EdenText::QolObserverExportMatchType),
                    mat_round: text(EdenText::QolObserverExportMatRound),
                    date: text(EdenText::QolObserverExportMatchDate),
                    select: text(EdenText::QolObserverExportSelect),
                };
                // A MAT qualification (**invented**): every row, the longest round.
                let info = MatchInfo {
                    match_type: 4,
                    mat_round: 1,
                    date: "2026-02-22".into(),
                };
                let w = ObserverExportWindow::open(tree, &texts, &info);
                self.opened.push(Opened::ObserverExport(w));
            }
            // The Info window (**invented** values; the
            // widget names are GWToolbox's).
            "hud_info_window" => {
                use eden_ui::game::info_window::{InfoItem, InfoWindow};
                let header = |title: &str, open: bool| InfoItem::Header {
                    title: title.to_owned(),
                    open,
                };
                let field = |label: &str, value: &str| InfoItem::Field {
                    label: label.to_owned(),
                    value: value.to_owned(),
                };
                let button = |label: &str, after: &str, wide: bool| InfoItem::Button {
                    label: label.to_owned(),
                    after: after.to_owned(),
                    wide,
                };
                let mut items: Vec<InfoItem> = eden_client::qol::main_window::WIDGETS
                    .iter()
                    .enumerate()
                    .map(|(i, w)| InfoItem::Check {
                        label: w.name.to_owned(),
                        on: i % 3 == 0,
                    })
                    .collect();
                items.extend([
                    button("Open Xunlai Chest", "", true),
                    header("Camera", false),
                    header("Player", true),
                    field("Is Typing?", "No"),
                    field("Agent ID", "42"),
                    field("X pos", "-1234.50"),
                    field("Y pos", "5678.25"),
                    field("Speed (Relative)", "288.00 (1.00) "),
                    header("Guild Info", true),
                    field("Name", "Guild Name [TAG]"),
                    field("Faction", "1200 (Kurzick)"),
                    header("Effects", true),
                    InfoItem::Text(
                        "id: 7 | attrib level: 12 | skill: 312 | duration: 41".to_owned(),
                    ),
                    header("Buffs", true),
                    InfoItem::Text("id: 241  target: 42".to_owned()),
                    header("Advanced", true),
                    field("Plane", "0"),
                    field("NPC Model File ID", "0x4131"),
                    header("Target", false),
                    header("Map", true),
                    field("Map ID", "248"),
                    field("Map Type", "Outpost"),
                    field("Map District", "1"),
                    header("Advanced", true),
                    field("Mission Complete?", "3"),
                    field("Thumbnail ID", "0"),
                    field("Map Boundaries", "-19200, -16384, 19200, 16384"),
                    field("Map Pos", "1120.00, 760.00"),
                    field("Calculated Pos", "1120.00, 760.00"),
                    header("Dialog", true),
                    field("Last Dialog", "0x84"),
                    InfoItem::Text("Available NPC Dialogs:".to_owned()),
                    button("Send", "", false),
                    field("Icon", "0x0"),
                    header("Quest", true),
                    field("Quest Entry:", "0x565 0x10A 0x8101 0x1 "),
                    header("Resign Log", true),
                    button("Send", "1. Player One - Connected (not resigned)", false),
                    header("Enemy count", false),
                ]);
                let mut w = InfoWindow::open(tree);
                w.set(tree, &items);
                self.opened.push(Opened::Info(w));
            }
            // The item section (**invented** values).
            "hud_info_window_item" => {
                use eden_ui::game::info_window::{InfoItem, InfoWindow};
                let header = |title: &str, open: bool| InfoItem::Header {
                    title: title.to_owned(),
                    open,
                };
                let field = |label: &str, value: &str| InfoItem::Field {
                    label: label.to_owned(),
                    value: value.to_owned(),
                };
                let items = [
                    header("Hovered Item", true),
                    field("Bag/Slot", "1/3"),
                    field("ModelID", "2412"),
                    field("Name", "Dyed Staff"),
                    field("Name (English)", "Dyed Staff"),
                    field("Dyes", "1 2 3 4"),
                    field("Dye tint", "7"),
                    header("Advanced", false),
                    header("Item", false),
                ];
                let mut w = InfoWindow::open(tree);
                w.set(tree, &items);
                self.opened.push(Opened::Info(w));
            }
            // A living agent's "Advanced" rows (**invented** values).
            "hud_info_window_agent" => {
                use eden_ui::game::info_window::{InfoItem, InfoWindow};
                let header = |title: &str, open: bool| InfoItem::Header {
                    title: title.to_owned(),
                    open,
                };
                let field = |label: &str, value: &str| InfoItem::Field {
                    label: label.to_owned(),
                    value: value.to_owned(),
                };
                let items = [
                    header("Target", true),
                    field("Agent ID", "57"),
                    field("Model ID", "1201"),
                    header("Advanced", true),
                    field("Type", "0xDB"),
                    field("Level", "20"),
                    field("Allegiance", "0x3"),
                    field("WeaponType", "2"),
                    field("Animation code", "0x2"),
                    field("Animation id", "0x1A2B"),
                    field("Animation scale", "1.250"),
                    field("Animation length", "0.800"),
                    header("Map", false),
                ];
                let mut w = InfoWindow::open(tree);
                w.set(tree, &items);
                self.opened.push(Opened::Info(w));
            }
            "hud_score_chart" => {
                let w = eden_ui::game::score_chart::ScoreChartWindow::open(tree, 0);
                w.set_view(tree, super::super::score_chart::shot_view());
                w.layout(tree, forms);
                self.opened.push(Opened::ScoreChart(w));
            }
            // The salvage window (**invented**): two upgrade rows and the
            // materials row, profession names standing in for item names.
            "hud_salvage" => {
                let view = eden_ui::game::salvage::SalvageView {
                    prompt: named(eden_ui::game::salvage::text::PROMPT_UPGRADES, &[1]),
                    rows: vec![name(1), name(2), name(3)],
                    selected: Some(0),
                    enabled: true,
                };
                let w = eden_ui::game::salvage::SalvageWindow::open(tree, &view);
                self.opened.push(Opened::Salvage(w));
            }
            // The upgrade window (**invented**): profession names for the
            // component's and the item's in the prompt and for the item's,
            // the Upgrade text for its description, no icon.
            "hud_upgrade" => {
                use eden_ui::game::upgrade::{UpgradeView, UpgradeWindow, text};
                let view = UpgradeView {
                    prompt: named(text::PROMPT, &[3, 1]),
                    name: name(1),
                    description: StringKey::Id(text::TITLE),
                    icon: None,
                };
                self.opened
                    .push(Opened::Upgrade(UpgradeWindow::open(tree, view)));
            }
            "hud_vendor" | "hud_trader" => {
                let w = eden_ui::game::vendor::VendorWindow::open(
                    tree,
                    forms,
                    &vendor_view(page == "hud_trader"),
                );
                self.opened.push(Opened::Vendor(Box::new(w)));
            }
            "hud_trader_grown" => {
                let view = vendor_view(true);
                let mut w = eden_ui::game::vendor::VendorWindow::open(tree, forms, &view);
                // Half again each way, but inside the screen as a grip drag
                // stays (the cursor is clamped to it; `KEEP_WINDOWS_IN_VIEW`).
                if let Some(r) = tree.rect(w.window) {
                    let [sw, sh] = tree.scale().screen;
                    let (gw, gh) = ((r.w * 1.5).min(sw), (r.h * 1.5).min(sh));
                    let x = r.x.min(sw - gw).max(0.0);
                    let y = r.y.min(sh - gh).max(0.0);
                    tree.set_rect(w.window, eden_ui::game::Rect::new(x, y, gw, gh));
                    w.update(tree, forms, &view);
                }
                self.opened.push(Opened::Vendor(Box::new(w)));
            }
            "hud_vendor_craft" => {
                let w = eden_ui::game::vendor::VendorWindow::open(tree, forms, &craft_view());
                self.opened.push(Opened::Vendor(Box::new(w)));
            }
            "hud_vendor_customize" => {
                let w = eden_ui::game::vendor::VendorWindow::open(tree, forms, &customize_view());
                self.opened.push(Opened::Vendor(Box::new(w)));
            }
            "hud_vendor_collect" => {
                let w = eden_ui::game::vendor::VendorWindow::open(tree, forms, &collect_view());
                self.opened.push(Opened::Vendor(Box::new(w)));
            }
            "hud_storage" | "hud_storage_materials" => {
                use eden_ui::game::inventory::storage::StorageWindow;
                let mut w = StorageWindow::open(tree, &storage_view());
                if page == "hud_storage_materials" {
                    w.select_materials(tree);
                    w.update(tree, &storage_view());
                }
                self.opened.push(Opened::Storage(Box::new(w)));
            }
            "hud_unclaimed" => {
                use eden_ui::game::inventory::BagView;
                use eden_ui::game::inventory::unclaimed::UnclaimedWindow;
                /// An **invented** unclaimed bag: 12 slots, 5 items, a gap.
                const SLOTS: usize = 12;
                let items = [SWORD, SHIELD, BOW, WAND, FOCUS];
                let bag = BagView {
                    slots: (0..SLOTS)
                        .map(|i| match i {
                            0..=2 => items.get(i).copied().and_then(item),
                            4 | 5 => i
                                .checked_sub(1)
                                .and_then(|j| items.get(j))
                                .copied()
                                .and_then(item),
                            _ => None,
                        })
                        .collect(),
                    title: None,
                };
                let w = UnclaimedWindow::open(tree, forms, &bag);
                self.opened.push(Opened::Unclaimed(Box::new(w)));
            }
            "hud_vendor_sell" => {
                let mut w = eden_ui::game::vendor::VendorWindow::open(tree, forms, &sell_view());
                // A service error's box and the sale confirm, both open
                // (invented: the client shows one at a time).
                w.show_error(tree, eden_client::vendor::error_text(0, 3));
                w.ask_sell(tree, named(eden_client::vendor::SELL_CONFIRM_TEXT, &[2]));
                self.opened.push(Opened::Vendor(Box::new(w)));
            }
            "hud_npc_stylist" | "hud_npc_hats" => {
                let options = if page == "hud_npc_hats" {
                    NPC_HATS.repeat(NPC_HAT_ROUNDS)
                } else {
                    NPC_STYLIST.to_vec()
                };
                let mut w = eden_ui::game::npc_dialog::NpcDialog::open(
                    tree,
                    forms,
                    StringKey::Id(NPC_BODY),
                );
                for (id, (icon, text)) in (0u32..).zip(options) {
                    w.add_option(tree, icon, StringKey::Id(text), id, u32::MAX);
                }
                self.opened.push(Opened::Npc(w));
            }
            "hud_npc_answers" => {
                let mut w = eden_ui::game::npc_dialog::NpcDialog::open(
                    tree,
                    forms,
                    StringKey::Id(NPC_ANSWERS),
                );
                // A bottom button (icon `0xc`, **invented**): "Cancel".
                let bottom = eden_ui::game::npc_dialog::BOTTOM_ICON;
                w.add_option(tree, bottom, StringKey::Id(0x18), 2, u32::MAX);
                self.opened.push(Opened::Npc(w));
            }
            "hud_url_ask" => {
                let body = StringKey::Id(eden_client::npc_dialog::url_ask::BODY);
                self.opened
                    .push(Opened::UrlAsk(super::super::npc::open_url_ask(tree, body)));
            }
            "hud_lord_services" => self.guild_services(tree, forms),
            "hud_priest_skills" => self.priest_skills(tree, forms, false),
            "hud_priest_skills_free" => self.priest_skills(tree, forms, true),
            EMBLEMER_PAGE => self.emblemer(tree, forms),
            "hud_registrar" => self.registrar(tree, forms),
            "hud_acct_name" => self.acct_name(tree, false),
            "hud_acct_name_confirm" => self.acct_name(tree, true),
            "hud_qol" => self.qol(tree),
            DESTROY_CONFIRM_PAGE => self.opened.push(Opened::Destroy(
                eden_ui::game::inventory::confirm::DestroyConfirm::open(tree, 0),
            )),
            "hud_qol_text_sizes" | "hud_qol_text_small" => {
                let small = page == "hud_qol_text_small";
                let (h, d, t) = super::super::qol::text_size::shot_widgets(tree, small);
                self.target(tree);
                self.opened
                    .extend([Opened::Qol(h), Opened::Qol(d), Opened::QolTimer(t)]);
            }
            "hud_qol_main_window" => {
                let w = super::super::qol::main_window::shot_window(tree);
                let buttons = super::super::qol::main_window::shot_buttons(tree, w.adopted());
                self.opened.push(Opened::QolMain(w));
                self.opened
                    .extend(buttons.into_iter().map(Opened::BreakoutButton));
            }
            "hud_qol_colour_pick" => {
                let b = super::super::qol::colours::shot_open(tree);
                self.opened.push(Opened::QolColour(b));
            }
            "hud_qol_lists" => self.qol_lists(tree, forms),
            "hud_skill_monitor" => self.skill_monitor(tree, forms),
            "hud_damage_monitor" => {
                // **Invented** rows: four skills, one hit three times, one
                // twelve times, the last fading.
                if let Some(table) = self.skills() {
                    let w = super::super::damage_monitor::DamageHost::shot(
                        tree,
                        &table,
                        &[(185, 1, 1.0), (1083, 3, 1.0), (192, 12, 1.0), (288, 1, 0.5)],
                    );
                    self.opened.push(Opened::Damage(w));
                }
            }
            "hud_skillbar_effects" => self.skillbar_effects(tree),
            "hud_qol_drops" => {
                let w = super::super::drop_tracker::shot_window(tree);
                self.opened.push(Opened::DropLog(w));
            }
            "hud_qol_builds" => {
                let w = super::super::builds::shot_window(tree);
                self.opened.push(Opened::Builds(w));
            }
            "hud_playstyle" => {
                let p = eden_client::qol::playstyle::Profile {
                    enforce_campaign_order: true,
                    ..eden_client::qol::playstyle::Profile::default()
                };
                let mut w = eden_ui::game::playstyle_window::PlaystyleWindow::open(tree, &p);
                w.set_enforce(tree, true);
                self.opened.push(Opened::Playstyle(w));
            }
            "hud_materials" | "hud_materials_tip" | "hud_materials_conset" => {
                use super::super::materials::ShotHover;
                let mut w = super::super::materials::MaterialsHost::shot(tree);
                if page == "hud_materials_tip" {
                    w.hover_first(tree, ShotHover::Image);
                } else if page == "hud_materials_conset" {
                    w.hover_first(tree, ShotHover::Price);
                }
                self.opened.push(Opened::Materials(Box::new(w)));
            }
            "hud_drop_toast" => {
                let line = eden_feeds::options::lists::drop_line(
                    eden_client::ui_strings::Language::ENGLISH,
                    std::path::Path::new("pack.tpf"),
                    &eden_feeds::options::lists::Refused::default(),
                );
                let root = tree.root();
                let w = eden_ui::game::drop_toast::DropToast::open(tree, root, &line);
                self.opened.push(Opened::DropToast(w));
            }
            "hud_qol_hero_editor" | "hud_qol_hero_editor_player" | "hud_qol_hero_editor_reroll" => {
                let data = self.skills();
                let player = page == "hud_qol_hero_editor_player";
                let reroll = page == "hud_qol_hero_editor_reroll";
                let w = super::super::builds::hero_editor_shot(tree, data.as_ref(), player, reroll);
                self.opened.push(Opened::HeroEditor(w));
            }
            "hud_qol_hero_editor_heroes" => {
                let data = self.skills();
                let w = super::super::builds::hero_editor_heroes_shot(tree, data.as_ref());
                self.opened.push(Opened::HeroEditor(w));
            }
            "hud_weather_editor" | "hud_weather_editor_end" => {
                let end = page == "hud_weather_editor_end";
                let w = super::super::weather_editor::shot_window(tree, end);
                self.opened.push(Opened::WeatherEditor(w));
            }
            page if super::super::day_night::SHOT_PAGES.contains(&page) => {
                let w = super::super::day_night::shot_window(tree, page);
                self.opened.push(Opened::DayNight(w));
            }
            "hud_qol_agent_appearance" => {
                let w = super::super::qol_appearance::shot_window(
                    tree,
                    self.language.unwrap_or(Language::ENGLISH),
                );
                self.opened.push(Opened::Appearance(w));
            }
            "hud_qol_agent_appearance_pick" => {
                let mut w = super::super::qol_appearance::shot_window(
                    tree,
                    self.language.unwrap_or(Language::ENGLISH),
                );
                if let Some(field) = tree.parent(w.edits[0]) {
                    let _ = w.notify(tree, eden_ui::game::Notify::Activated(field));
                }
                self.opened.push(Opened::Appearance(w));
            }
            "hud_faction_leaderboard" => {
                let w = eden_ui::game::faction_leaderboard_window::LeaderboardWindow::open(
                    tree,
                    &faction_rows(),
                );
                self.opened.push(Opened::Faction(w));
            }
            "hud_travel" => {
                let w = super::super::travel::shot_window(tree);
                self.opened.push(Opened::Travel(w));
            }
            "hud_travel_no_titlebar" | "hud_travel_no_close" | "hud_travel_auto_size" => {
                use eden_client::options::{PrefId, toolbox_window as f};
                let w = super::super::travel::shot_window(tree);
                let (field, on) = match page {
                    "hud_travel_no_titlebar" => (f::TITLEBAR, 0),
                    "hud_travel_no_close" => (f::CLOSE, 0),
                    _ => (f::AUTO_SIZE, 1),
                };
                let travel = eden_ui::game::toolbox::slot_of(eden_ui::game::toolbox::key::TRAVEL);
                eden_ui::game::toolbox::apply_layout(tree, |p| match p {
                    PrefId::ToolboxWindow(slot, at) if Some(slot) == travel && at == field => on,
                    PrefId::ToolboxWindow(_, at) => f::default(at).unwrap_or(0),
                    _ => 0,
                });
                self.opened.push(Opened::Travel(w));
            }
            "hud_qol_reroll" => {
                let w = super::super::reroll::shot_window(tree);
                self.opened.push(Opened::Reroll(w));
            }
            "hud_qol_badges" => {
                let w = super::super::qol::BadgeShot::open(tree);
                self.opened.push(Opened::Badges(Box::new(w)));
            }
            "hud_qol_hotkeys"
            | "hud_qol_hotkeys_create"
            | "hud_qol_hotkeys_item"
            | "hud_qol_hotkeys_action"
            | "hud_qol_hotkeys_use_slot"
            | "hud_qol_hotkeys_equip"
            | "hud_qol_hotkeys_equip_pick"
            | "hud_qol_hotkeys_group"
            | "hud_qol_hotkeys_member" => {
                let selected = match page {
                    "hud_qol_hotkeys_group" => 1,
                    "hud_qol_hotkeys_member" => 2,
                    "hud_qol_hotkeys_item" => 4,
                    "hud_qol_hotkeys_action" => 5,
                    "hud_qol_hotkeys_use_slot" => 6,
                    "hud_qol_hotkeys_equip" | "hud_qol_hotkeys_equip_pick" => 7,
                    _ => 0,
                };
                let w = super::super::qol_hotkeys::shot_window(tree, selected);
                // The "Create Hotkey" popup open.
                if page == "hud_qol_hotkeys_create" {
                    w.toggle_create_menu(tree);
                }
                if page == "hud_qol_hotkeys_equip_pick" {
                    w.toggle_equip_picker(tree);
                }
                self.opened.push(Opened::Hotkeys(Box::new(w)));
            }
            "hud_qol_net_status" => {
                for w in super::super::qol_net_status::shot_open(tree) {
                    self.opened.push(Opened::NetStatus(w));
                }
            }
            _ => {}
        }
        true
    }
}
