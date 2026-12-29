//! The HUD windows' shot pages (`EDEN_UI_WORLD_SHOT`, `crate::ui_shot`): each
//! window opened straight from a fixed view, the projection the session's
//! feed would make, so its art, layout and text can be looked at without a
//! live session. Pages are named `hud_*` ([`PAGES`]).
//!
//! **Invented views**, recorded: every text is a client string standing in
//! for a wire one (the shot has no string service for coded text): names
//! are profession names, quest rows and mission lines are the window's own
//! strings. The skills (monitor row, upkeep icons) are the first rows of the
//! game executable beside `EDEN_GAME_DAT`; without it the monitor has no row and the
//! upkeep draws the empty-skill art. The weapon sets' item model file ids (as
//! `StoC 353` `ITEM_GENERAL_INFO` carries them): sword 9451 and shield 9528
//! (material 3), bow 9380, wand 93541 and focus 41031.
//!
//! Eden-original. The views are the HUD hosts' projections
//! (`eden_client::target_bar`, `eden_client::player_stats`).

use eden_client::profession_string_id;
use eden_client::skill::SkillData;
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::bundle::BundleButton;
use eden_ui::game::game_clock::ClockWindow;
use eden_ui::game::hero_panel::CommanderPanel;
use eden_ui::game::inventory::gold::GoldSplit;
use eden_ui::game::item_drop::DropConfirm;
use eden_ui::game::item_split::QuantityBox;
use eden_ui::game::mission::PanelWindow;
use eden_ui::game::quest_log::QuestLogWindow;
use eden_ui::game::skill_monitor::MonitorWindow;
use eden_ui::game::target::TargetWindow;
use eden_ui::game::upkeep::UpkeepUi;
use eden_ui::game::weapon_bar::WeaponBarWindow;
use eden_ui::game::xp_bar::XpBar;
use eden_ui::game::{GameInput, Tree};

pub(crate) use companions::{HERO_ROWS_AGENT, PET_AGENT, PET_MODEL_FILE};
pub(crate) use guild_pages::EMBLEMER_DESIGN;
pub(crate) use open::PAGES;
pub(crate) use status_pages::active_weapons;

mod companions;
mod guild_pages;
mod npc;
mod open;
mod opened;
mod party_pages;
mod shops;
mod status_pages;
mod toolbox_pages;

/// The `hud_destroy_confirm` page.
pub(crate) const DESTROY_CONFIRM_PAGE: &str = "hud_destroy_confirm";

/// The `hud_emblemer` page.
pub(crate) const EMBLEMER_PAGE: &str = "hud_emblemer";

/// The HUD's client strings still undecoded, drawn
/// raw (`StringKey::Plain`: placeholders show as written), one row each in
/// this order: AM, PM, the clock's two templates, the Options clock rows'
/// title and label, and the XP bar's tooltip ids.
const UNDECODED: [u32; 9] = [
    0x660, 0x661, 0x662, 0x18_7b3, 0x13418, 0x13419, 0x306, 0x307, 0x2e3,
];
/// The upkeep tip's two fixed strings, shown on the
/// same page.
const UPKEEP_TIP_STRINGS: [u32; 2] = [
    eden_ui::game::upkeep::TIP_NOT_A_CHARACTER,
    eden_ui::game::upkeep::TIP_FIXED_LINE,
];

/// The clock's templates (with AM/PM, without).
const CLOCK_TEMPLATES: [u32; 2] = [0x662, 0x18_7b3];
/// Known strings for `%str1%`..`%str3%`: "am", "pm", "In-Game Clock".
const SLOT_PROBES: [u32; 3] = [0x660, 0x661, 0x13418];

/// The controlled agent the views name.
const ME: u32 = 1;
/// The target the views name.
const TARGET: u32 = 2;
/// The player's team token (invented).
const OWN_TOKEN: u32 = 1;
/// A foe's team token (invented).
const FOE_TOKEN: u32 = 2;
/// The foe's dagger combo state (2: the list's cell 1).
const FOE_COMBO: u8 = 2;
/// The first skills of the exe's table (the skillbar page's).
const SKILLS: [u32; 3] = [1, 2, 3];
/// The level the experience bar shows, and the XP into it: past 20's first
/// span, so GWToolbox's progress label shows.
const LEVEL: u32 = 20;
const XP_INTO_LEVEL: u32 = 900;
/// The quest ids.
const QUESTS: [u32; 2] = [11, 12];
/// A description paragraph's stand-in: the observer window's help text
/// (text `0x33f`, `observer_window`), several lines in the pane.
const LONG_PARAGRAPH: u32 = 0x33f;
/// The dropped item and its stack.
const DROP_ITEM: u32 = 1;
const DROP_STACK: u16 = 250;
/// The gold carried (12 platinum 345 gold).
const DROP_GOLD: u32 = 12_345;
/// Item models: `(file id, material)`.
const SWORD: (u32, u8) = (9451, 3);
const SHIELD: (u32, u8) = (9528, 3);
const BOW: (u32, u8) = (9380, 0);
const WAND: (u32, u8) = (93_541, 0);
const FOCUS: (u32, u8) = (41_031, 0);

/// The list window a `hud_list_*` page opens.
#[derive(Clone, Copy, Debug)]
enum ListPage {
    /// Observer Player.
    ObserverPlayer,
    /// Observer Target.
    ObserverTarget,
    /// Target Info.
    TargetInfo,
    /// Duping.
    Duping,
}

/// One open window of a page.
#[derive(Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "a shot page's few windows, each held once: no boxing churn"
)]
enum Opened {
    Target(TargetWindow),
    Monitor(MonitorWindow),
    /// The cast bar.
    CastBar(eden_ui::game::skill_warmup::WarmupWindow),
    Xp(XpBar),
    Clock(ClockWindow),
    Panel(PanelWindow),
    Quests(QuestLogWindow),
    Weapons(WeaponBarWindow),
    Upkeep(UpkeepUi),
    Confirm(DropConfirm),
    Quantity(QuantityBox),
    Gold(GoldSplit),
    Bundle(BundleButton),
    Hero(CommanderPanel),
    Pet(eden_ui::game::pet_panel::PetPanel),
    /// The minion list.
    Minions(Box<eden_ui::game::party_minions::MinionWindow>),
    /// The party window on the mobile interface (the placement ends with it).
    MobileParty(Box<eden_ui::game::party::PartyWindow>),
    /// The Announcement window.
    Announcement(Box<eden_ui::game::announcement::AnnouncementWindow>),
    /// The `NotifyText` window (`super::notify_text`).
    NotifyText(eden_ui::game::notify_text::NotifyTextWindow),
    Book(eden_ui::game::book::BookWindow),
    Scroll(eden_ui::game::book::ScrollWindow),
    Container(eden_ui::game::book::ContainerWindow),
    Stat(eden_ui::game::stat_globe::StatWindow),
    Compass(eden_ui::game::compass::Compass),
    MissionFrame(eden_ui::game::party::mission_frame::MissionFrame),
    Tracker(eden_ui::game::quest_log::TaskTracker),
    /// The saved rows a page replaced, put back at its close.
    Rows(Box<eden_ui::game::LayoutFile>),
    Guild(Box<eden_ui::game::guild_window::GuildWindow>),
    Friends(Box<eden_ui::game::friends_window::FriendsWindow>),
    /// The friend rename dialog (`super::friends`).
    Rename(Box<eden_ui::game::friends_window::rename::RenameDialog>),
    Observer(Box<eden_ui::game::observer_window::ObserverWindow>),
    /// The leave-observer prompt (`super::observer`).
    Leave(eden_ui::game::dlg_msg::ConfirmBox),
    /// The observer's parties HUD (`super::observed`).
    Observed(eden_ui::game::observed_parties::ObservedPartiesHud),
    /// The observer's auto-viewpoint box (`super::observe_auto`).
    ObserveAuto(eden_ui::game::observe_auto::ObserveAuto),
    /// The party window while observing (`super::observe_switch`).
    ObserveSwitch(Box<eden_ui::game::party::observe::ObserveWindow>),
    /// A GWToolbox widget (`super::qol`).
    Qol(eden_ui::game::line_widget::LineWidget),
    /// GWToolbox's Notepad window.
    Notepad(eden_ui::game::notepad::NotepadWindow),
    /// GWToolbox's Info window.
    Info(eden_ui::game::info_window::InfoWindow),
    /// GWToolbox's Enemy Window.
    QolList(eden_ui::game::list_window::ListWindow),
    /// The Observer Parties table.
    Table(super::qol_observer::PartiesShot),
    /// GWToolbox's Bonds widget.
    Bonds(eden_ui::game::bonds::BondsGrid),
    /// GWToolbox's Skill Monitor widget.
    SkillHistory(eden_ui::game::skill_history::SkillHistoryWidget),
    /// The damage monitor (`super::damage_monitor`).
    Damage(eden_ui::game::damage_monitor::DamageWindow),
    /// The demo skill bar and its monitor.
    SkillbarDemo(Box<eden_ui::game::skillbar::demo::SkillbarDemo>),
    SkillbarEffects(eden_ui::game::skillbar_effects::SkillbarEffects),
    /// GWToolbox's Drop Tracker.
    DropLog(eden_ui::game::drop_tracker::DropTrackerWindow),
    /// The trash's destroy prompt.
    Destroy(eden_ui::game::inventory::confirm::DestroyConfirm),
    /// GWToolbox's Builds window.
    Builds(eden_ui::game::builds::BuildsWindow),
    /// The Hero Builds team editor.
    HeroEditor(eden_ui::game::hero_team_editor::HeroTeamEditor),
    /// The Playstyle Restrictions window.
    Playstyle(eden_ui::game::playstyle_window::PlaystyleWindow),
    /// GWToolbox's Materials window.
    Materials(Box<super::materials::MaterialsHost>),
    /// The texture-pack drop toast.
    DropToast(eden_ui::game::drop_toast::DropToast),
    /// GWToolbox's Faction Leaderboard window.
    Faction(eden_ui::game::faction_leaderboard_window::LeaderboardWindow),
    /// GWToolbox's Agent Appearance window.
    Appearance(eden_ui::game::agent_appearance_window::AppearanceWindow),
    WeatherEditor(eden_ui::game::weather_window::WeatherEditor),
    /// GWToolbox's Day and Night window.
    DayNight(eden_ui::game::day_night_window::DayNightWindow),
    /// GWToolbox's Travel window.
    Travel(eden_ui::game::travel_window::TravelWindow),
    /// GWToolbox's Reroll window.
    Reroll(eden_ui::game::reroll_window::RerollWindow),
    /// A name tag with its beta-mode badges.
    Badges(Box<super::qol::BadgeShot>),
    /// GWToolbox's Hotkeys window.
    Hotkeys(Box<eden_ui::game::hotkeys_window::HotkeysWindow>),
    /// The client's network status light.
    NetStatus(eden_ui::game::net_status::NetStatus),
    /// GWToolbox's Observer Export window.
    ObserverExport(eden_ui::game::observer_export_window::ObserverExportWindow),
    Vendor(Box<eden_ui::game::vendor::VendorWindow>),
    Salvage(eden_ui::game::salvage::SalvageWindow),
    Upgrade(eden_ui::game::upgrade::UpgradeWindow),
    /// The Score Chart (`super::score_chart`).
    ScoreChart(eden_ui::game::score_chart::ScoreChartWindow),
    /// The NPC dialog (`super::npc`).
    Npc(eden_ui::game::npc_dialog::NpcDialog),
    /// The "open your browser?" box (`super::npc`).
    UrlAsk(eden_ui::game::dlg_msg::AskBox),
    /// The Xunlai storage (`eden_feeds::inventory_feed`).
    Storage(Box<eden_ui::game::inventory::storage::StorageWindow>),
    /// The unclaimed items dialog (`eden_feeds::inventory_feed`).
    Unclaimed(Box<eden_ui::game::inventory::unclaimed::UnclaimedWindow>),
    /// The guild lord's Add Service page (`super::vendor`).
    GuildService(eden_ui::game::vendor::guild_service::GuildServiceWindow),
    /// The Priest of Balthazar's skill page (`super::vendor`).
    UnlockSkill(eden_ui::game::vendor::unlock_skill::UnlockSkillWindow),
    /// The guild emblemer's tabard designer (`super::vendor`).
    Tabard(eden_ui::game::vendor::guild_tabard::TabardWindow),
    /// The Guild Registrar's page (`super::vendor`).
    Registrar(eden_ui::game::vendor::guild_register::GuildRegisterWindow),
    /// The account-name page (`super::vendor`).
    AcctName(eden_ui::game::vendor::acct_name::AcctNameWindow),
    /// The party window with status dots (`super::party_effects`).
    Party(Box<eden_ui::game::party::PartyWindow>),
    /// GWToolbox's Clock widget (`super::clock_host`).
    QolClock(eden_ui::game::clock_widget::ClockWidget),
    /// The Timer widget at its text sizes.
    QolTimer(eden_ui::game::timer_widget::TimerWidget),
    /// GWToolbox's main window.
    QolMain(eden_ui::game::main_window::MainWindow),
    /// A widget's button on the screen.
    BreakoutButton(eden_ui::game::FrameId),
    /// The colour control (its frame).
    QolColour(eden_ui::game::FrameId),
}

/// The open page's windows, and the exe's skill table (read once).
#[derive(Debug, Default)]
pub(crate) struct HudShot {
    opened: Vec<Opened>,
    #[allow(clippy::option_option, reason = "not tried / unreadable / read")]
    skills: Option<Option<SkillData>>,
    /// The language of the texts a page writes itself (`None`: English).
    pub language: Option<Language>,
}

/// The merchant page (**invented**): a Buy page of four rows, profession
/// names standing in for item names (and for the detail's description),
/// the second selected at 3, and the
/// Sell tab beside it; `trader`: the trader's Buy page, idle, the second
/// row selected and Request Quote enabled.
/// The trader shot's checked profession button (profession 3, Monk).
const SHOT_PROFESSION: u8 = 3;

/// The pointer in the middle of `r` (frame units): device-pixel input, as the
/// mouse gives it.
fn hover(tree: &mut Tree, r: eden_ui::game::Rect) {
    let k = tree.scale().px_per_unit;
    let at = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
    let _ = tree.input(GameInput::PointerMoved(at));
}

/// `window` dragged by its caption (grabbed 6 units under its top, mid-way
/// across) until its top-left is at `to`, then dropped: device-pixel input,
/// as the mouse gives it.
fn caption_drag(tree: &mut Tree, window: eden_ui::game::FrameId, to: [f32; 2]) {
    let Some(r) = tree.abs_rect(window) else {
        return;
    };
    // On top, so the press lands on its caption and not on a panel over it.
    tree.raise_top_level(window);
    let k = tree.scale().px_per_unit;
    let grab = [r.x + r.w * 0.5, r.y + 6.0];
    let drop = [grab[0] + to[0] - r.x, grab[1] + to[1] - r.y];
    let px = |p: [f32; 2]| [p[0] * k, p[1] * k];
    tree.input(GameInput::PointerMoved(px(grab)));
    for (pos, pressed) in [(grab, true), (drop, false)] {
        if !pressed {
            tree.input(GameInput::PointerMoved(px(pos)));
        }
        tree.input(GameInput::PointerButton {
            pos: px(pos),
            primary: true,
            pressed,
        });
    }
}

fn name(profession: u8) -> StringKey {
    StringKey::Id(profession_string_id(profession).unwrap_or(0))
}

/// Text `template` with profession names as its `%str%` params (10, 11, …):
/// a confirm sentence's item names (**invented**), as the live hosts
/// compose them with the items' coded names.
fn named(template: u32, professions: &[u8]) -> StringKey {
    let ids: Vec<u32> = professions
        .iter()
        .map(|&p| profession_string_id(p).unwrap_or(0))
        .collect();
    StringKey::nested(template, &ids).unwrap_or(StringKey::Id(template))
}

/// The profession pair template, text `0x2ff` with params 10 = a, `0xb` = b: "a/b"
/// (the Hero window's profession line).
const PROFESSION_PAIR: u32 = 0x2ff;

/// A name longer than the client's 19-character maximum, for the overflow
/// census: "Elementalist/Necromancer" in English, longer in German.
fn long_name() -> StringKey {
    let ids = [6, 4].map(|p| profession_string_id(p).unwrap_or(0));
    StringKey::nested(PROFESSION_PAIR, &ids).unwrap_or_else(|| name(6))
}

impl HudShot {
    /// The exe's skill table, read on first use.
    fn skills(&mut self) -> Option<SkillData> {
        self.skills
            .get_or_insert_with(|| {
                let exe = eden_base::game_exe::program()?;
                SkillData::from_exe(&exe)
                    .map_err(|error| {
                        eden_base::report::ui_demo_report(&format_args!(
                            "hud shot: skill table: {error}"
                        ));
                    })
                    .ok()
            })
            .clone()
    }
}
