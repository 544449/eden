//! GWToolbox's chat commands (`Modules/ChatCommands.cpp`
//! `Initialize` 1993–2033, `origin/dev` `090f4ef59`) that map onto what Eden
//! holds. Typed lines are parsed here; the world answers them, never sending
//! the line. A command that sends does so only on the player's typed line,
//! as the client's own `CtoS`.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`ChatCommand::Tick`] | `CmdTick` 857–860: `Tick(!GetIsPlayerTicked)` |
//! | [`ChatCommand::Mode`] | `CmdSetHardMode` 2980–2986 (only when `is_hard_mode_unlocked`), `CmdSetNormalMode` 2988–2991; GWCA `SetHardMode` sends only on a change ([`mode_order`]) |
//! | [`ChatCommand::Leave`] | `CmdLeave` 1489–1494: only when `GetPartySize > 1` |
//! | [`ChatCommand::Morale`] | `CmdMorale` 2344–2353: at 100 the team line [`NO_MORALE_LINE`], else the morale call ([`MORALE_CALL`]) |
//! | [`ChatCommand::Call`] | `CmdCallTarget` 862–868: the target's call ([`TARGET_CALL`]) |
//! | [`ChatCommand::DropBuff`] | `CmdDropBuff` 452–474: the player's first buff of that skill |
//! | [`ChatCommand::Volume`] | `CmdVolume` 2931–2978: one of six volume prefs, 0–100 |
//! | [`ChatCommand::Afk`] | `CmdAfk` 2696–2706: status Away |
//! | [`ChatCommand::Toggle`] | `CmdShow` / `CmdHide` / `CmdToggle` 2597–2694 with `MatchingWindows` 2572–2595 over [`WINDOWS`] |
//! | [`ChatCommand::UseSkill`] | `CmdUseSkill` 1502–1523 (the loop: [`crate::qol::use_skill`]) |
//! | [`ChatCommand::Quest`] | `CmdPingQuest` 1956–1959 (`origin/dev` `ef67cdc8c`): `QuestPing::Init`, its lines `eden_ui::game::quest_ping` |
//! | [`ChatCommand::Target`] | `CmdTarget` 981–1052 (`crate::qol::target_cmd`) |
//! | [`ChatCommand::PingItem`] | `CmdPingEquipment` 2773–2823 over the `PingItem` (`crate::qol::item_ping`) |
//! | [`ChatCommand::Hero`] | `CmdHeroBehaviour` 870–952 (GWCA `SetHeroBehavior` sends on a change; `SetHeroTarget`) |
//! | [`ChatCommand::DropItem`] | `CmdDropItem` 477–518 (`FindItemsBy(Backpack..Bag_2)`, `DropItem`) |
//!
//! **The client's side:** the morale call is `CtoS 35 {7, agent}`; GWCA's
//! `CallTargetType::Morale = 0x7`, `AttackingOrTargetting = 0xA` (the Interact
//! key's `35 {10, target}`, `world_ui::calls`).
//!
//! Source: behaviour transcribed from GWToolbox++ `ChatCommands.cpp` /
//! `.h` and GWCA `AgentMgr.h`, `Constants`; the morale call is the client's.
//! From GWCA: [`enter::ENTER_BUTTON_FLAGS`] (the client's own enter button tests other
//! bits), [`duncan::QUEST`], [`duncan::SEND_CHAT_UNITS`], and `SetHardMode` /
//! `SetHeroBehavior`'s send-on-a-change.

#[cfg(test)]
mod tests;

use crate::options::{EdenPref, value};

/// `CmdMorale`'s line at 100 morale, to the team (`SendChat('#', …)`).
pub const NO_MORALE_LINE: &str = "#I have no Morale Boost or Death Penalty!";
/// Alert id 7: the morale stat's call (`CallTargetType::Morale`).
pub const MORALE_CALL: u8 = 7;
/// Alert id 10: a target's call (`AttackingOrTargetting`).
pub const TARGET_CALL: u8 = 0xA;
/// No morale boost or penalty (`world->morale == 100`).
pub const MORALE_NONE: u32 = 100;
/// `CmdVolume`'s ceiling.
pub const VOLUME_MAX: u32 = 100;

/// GWToolbox's window names (`Name`) Eden builds, each with the switch
/// that shows it (lowercase match by prefix, `MatchingWindows`).
pub const WINDOWS: [(&str, EdenPref); 40] = [
    ("Account Inventory", EdenPref::AccountInvWindow),
    ("Active Quest Info", EdenPref::ActiveQuestWidget),
    ("Alcohol", EdenPref::AlcoholWidget),
    ("Bonds", EdenPref::Bonds),
    ("Builds", EdenPref::BuildsWindow),
    ("Clock", EdenPref::ClockWidget),
    ("Daily Quests", EdenPref::DailyQuestsWindow),
    ("Damage", EdenPref::DamageWindow),
    ("Day and Night", EdenPref::DayNightWindow),
    ("Distance", EdenPref::DistanceWidget),
    ("Door Monitor", EdenPref::DoorMonitorWindow),
    ("Drop Tracker", EdenPref::DropTrackerWindow),
    ("Enemy Window", EdenPref::EnemyWindow),
    ("Exploitable Corpses", EdenPref::CorpseWidget),
    ("Favor Overlay", EdenPref::FavorWidget),
    ("FPS", EdenPref::FpsWidget),
    ("Game Preferences", EdenPref::GamePreferencesWindow),
    ("Gold", EdenPref::GoldWidget),
    ("Health", EdenPref::HealthWidget),
    ("Hero Builds", EdenPref::HeroBuildsWindow),
    ("Latency", EdenPref::LatencyWidget),
    // OURS: `/show material prices`.
    ("Material Prices", EdenPref::MaterialPricesWindow),
    ("Notepad", EdenPref::Notepad),
    ("Objectives", EdenPref::ObjectiveTimer),
    ("Observer Export", EdenPref::ObserverExportWindow),
    ("Observer Parties", EdenPref::ObserverPartyWindow),
    ("Observer Player", EdenPref::ObserverPlayerWindow),
    ("Observer Target", EdenPref::ObserverTargetWindow),
    ("Packet Logger", EdenPref::PacketLoggerWindow),
    ("Party Search", EdenPref::PartySearchWindow),
    ("Party Statistics", EdenPref::SkillStatsWindow),
    ("Pcons", EdenPref::PconsWindow),
    ("Performance", EdenPref::PerformanceWindow),
    ("Reroll", EdenPref::RerollWindow),
    ("Target Info", EdenPref::TargetInfoWindow),
    ("Info", EdenPref::InfoWindow),
    ("Skill List", EdenPref::SkillListWindow),
    ("String Decoder", EdenPref::StringDecoderWindow),
    ("Timer", EdenPref::TimerWidget),
    ("Title Tracker", EdenPref::TitleTracker),
];

/// `CmdToggle`'s action (its last argument).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToggleAction {
    /// None of the words below: flip.
    Toggle,
    /// `on`, `1`, `show` (and `/show`).
    On,
    /// `off`, `0`, `hide` (and `/hide`).
    Off,
}

/// A command parsed from a typed line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatCommand {
    /// `/tick`.
    Tick,
    /// `/ts3` (`Some(3)`), `/ts5` (`Some(5)`), `/ts` (`None`): the
    /// Teamspeak server's lines to party chat.
    Teamspeak(Option<u8>),
    /// `/hm`, `/hardmode` (`true`); `/nm`, `/normalmode` (`false`).
    Mode(bool),
    /// `/leave`.
    Leave,
    /// `/morale`.
    Morale,
    /// `/call`.
    Call,
    /// `/dropbuff <skill>`; `None`: the syntax line.
    DropBuff(Option<u32>),
    /// `/volume [which] <0-100>`; `None`: the syntax line.
    Volume(Option<(u8, u32)>),
    /// `/afk [message]` (the message is not kept: Eden has no AFK reply).
    Afk,
    /// `/useskill <slot|stop|off>` (`CmdUseSkill` 1502–1523,
    /// [`crate::qol::use_skill`]); `None`: the syntax line.
    UseSkill(Option<crate::qol::use_skill::UseSkillArg>),
    /// `/show`, `/hide`, `/toggle`: the first name word (lowercase), or
    /// `None` without one (GWToolbox's main window), and the action.
    Toggle {
        /// `argv[1]`, lowercased.
        name: Option<String>,
        /// What to do.
        action: ToggleAction,
    },
    /// `/tp`, `/to`, `/travel` and their words
    /// (`crate::qol::travel::tp`).
    Travel(Vec<String>),
    /// `/quest`: the active quest's name, current objective and
    /// wiki link to the party chat. Its arguments are ignored, as
    /// `CmdPingQuest` ignores them.
    Quest,
    /// `/target`, `/tgt` (`crate::qol::target_cmd`).
    Target(crate::qol::target_cmd::TargetCommand),
    /// `/pingitem <which>` (`CmdPingEquipment` 2773–2823):
    /// the equipped slots (1-based, `GetItemBySlot`) and `PingItem`'s parts,
    /// in order; `Err(None)` no argument, `Err(Some(word))` an unknown one.
    PingItem(Result<Vec<(u8, u8)>, Option<String>>),
    /// `/hero <avoid|guard|attack|target> [hero_index]
    /// [silent]` (`CmdHeroBehaviour` 870–952); `None`: the syntax line.
    Hero(Option<HeroOrder>),
    /// `/dropitem <model_id> [quantity]` (`CmdDropItem`
    /// 477–518); `None`: the syntax line. A quantity of 0 drops every stack.
    DropItem(Option<(u32, u16)>),
    /// `/withdraw` (`CmdWithdraw`); `None`: the syntax line.
    Withdraw(Option<crate::qol::gold_move::GoldItemArg>),
    /// `/deposit` (`CmdDeposit`); `None`: the syntax line.
    Deposit(Option<crate::qol::gold_move::GoldItemArg>),
    /// `/title`, `/settitle` (`CmdReapplyTitle`): the typed title
    /// (`None`: none; `Some(None)`: not a number, the syntax line).
    Title(Option<Option<u32>>),
    /// `/addhero <search>` (`CmdAddHero`): the rest of the line,
    /// lowercased; `None` without one (it returns).
    AddHero(Option<String>),
    /// `/addhenchman <search>` (`CmdAddHenchman`).
    AddHenchman(Option<String>),
    /// `/marktarget [clear|remove|clearall]`, `/clearmarktarget`
    /// (`AgentAppearanceWindow`'s `CmdMarkTarget`, `CmdClearMarkTarget`).
    MarkTarget(crate::qol::agent_appearance::marks::MarkAction),
    /// `/reroll <profession|name>` (`CmdReroll`,
    /// `crate::qol::reroll::command`): the rest of the line, lowercased.
    Reroll(Option<String>),
    /// `/load <template or file> [hero]` (`CmdLoad`): its
    /// words.
    Load(Vec<String>),
    /// `/pingbuild <file>…` (`CmdPingBuild`).
    PingBuild(Vec<String>),
    /// `/fps [limit]` (`CmdFps` 531–553).
    Fps(FpsArg),
    /// `/resize width height` (`CmdResize` 2868–2883); `None`: the
    /// syntax line.
    Resize(Option<(i32, i32)>),
    /// `/chest`, `/xunlai` (`CmdChest`): the storage window
    /// toggled.
    Chest,
    /// `/disableheroskill <hero> <slot> [1|0]`
    /// (`crate::qol::hero_skill_cmd`); `None`: the syntax line.
    DisableHeroSkill(Option<crate::qol::hero_skill_cmd::DisableHeroSkill>),
    /// `/scwiki [terms]` (`CmdSCWiki` 2705–2721), its words
    /// (`crate::qol::web::scwiki_url`).
    ScWiki(Vec<String>),
    /// `/hom [name|me]` (`CmdHom` 2835–2854), the line
    /// after the command as typed (`crate::qol::web::hom_name`).
    Hom(String),
    /// `/pc <item>` (GWToolbox `TradeWindow.cpp` `CmdPricecheck` 158–173): the
    /// words joined by one space; `None` without any (the syntax line).
    PriceCheck(Option<String>),
    /// `/hero <behaviour> <name> [silent]` (`CmdHeroBehaviour`'s
    /// name arm, 935–950): the order for the hero whose name the search
    /// picks ([`crate::qol::party_add::best_match`]), the search lowercased.
    HeroNamed {
        /// The order; its index is `None`, unused.
        order: HeroOrder,
        /// The name typed.
        search: String,
    },
    /// `/enter [fow|uw]` (`CmdEnterMission` 2293–2342): its first word,
    /// lowercased ([`enter_plan`]).
    Enter(Option<String>),
    /// `/button <label>…` (`CmdButtonPress` 1056–1068): the
    /// labels, in order ([`button_labels`]).
    Button(Vec<String>),
    /// `/chat <all|guild|team|trade|alliance|whisper>`
    /// (`CmdChatTab` 351–383); `None`: the syntax line ([`chat_tab`]).
    ChatTab(Option<crate::chat::ChatTab>),
    /// `/duncan` (`CmdDuncan` 385–405), its arguments ignored
    /// ([`duncan`]).
    Duncan,
    /// `/tb …` (`CmdTB` 2414–2552, [`tb`]).
    Tb(TbCommand),
    /// `/pref <name> [value]` / `/pref list` (`CmdPref`,
    /// `crate::qol::cmds_part2`): the words after the command.
    Pref(Vec<String>),
    /// `/custommarker clear|<x> <y>` (`CmdCustomMarker`);
    /// the words after the command (`crate::qol::cmds_part2::custom_marker`).
    CustomMarker(Vec<String>),
    /// `/config set|get|toggle|load …` (`CmdConfig`,
    /// `crate::qol::config_cmd`): the words after the command.
    Config(Vec<String>),
    /// `/tb_setting <name> [value]`
    /// (`CmdSettingViaChatCommand`, `crate::qol::config_cmd::tb_setting`):
    /// the words after the command.
    TbSetting(Vec<String>),
    /// `/exportskills` (`CmdExportSkills`,
    /// `crate::qol::skill_export`).
    ExportSkills,
    /// `/litecensus [<map id> | all [max]]` (`CmdLiteCensus`,
    /// `crate::qol::lite_census::parse`): the words after the command.
    LiteCensus(Vec<String>),
    /// `/version` (`CmdVersion`, `crate::qol::version_cmd`): three
    /// local lines.
    Version,
    /// `/weather …` and `/climate …`
    /// (`WeatherModule`'s `CmdWeather` / `CmdClimate`,
    /// `crate::weather::command`): the words after the command.
    Weather(crate::weather::command::Command),
    /// (OURS, no GWToolbox command): `/explore` toggles
    /// the explorer view of the live map (`eden-cli`'s `map_view::detached`);
    /// local, nothing is sent. Arguments are ignored.
    Explore,
    /// (OURS, no GWToolbox command): `/bug` arms Eden's triage capture (the
    /// next map click is captured, Esc cancels; `eden-cli`'s `triage`);
    /// local, nothing is sent. Arguments are ignored.
    Bug,
    /// `/cam`, `/camera` (`CameraUnlockModule` `CmdCamera`,
    /// [`crate::qol::cam_cmd`]).
    Cam(crate::qol::cam_cmd::CamCommand),
    /// `/zm` `/zb` `/zc` `/zv` `/vanguard` `/wanted` `/nicholas` `/weekly`
    /// `/today` `/daily` `/dailies` `/tomorrow`
    /// ([`crate::daily_quests::commands`]).
    Daily(crate::daily_quests::commands::DailyCommand),
}

impl ChatCommand {
    /// The optional module whose switch registers this command, when it has
    /// one: while it is off the command is not taken (the line goes on as an
    /// ordinary one), as GWToolbox's disabled module registers none.
    #[must_use]
    pub const fn module(&self) -> Option<EdenPref> {
        match self {
            Self::Cam(_) => Some(EdenPref::CameraUnlockModule),
            _ => None,
        }
    }
}

/// `CmdPingEquipment`'s words: the equipped slots and parts.
fn ping_item(args: &[String]) -> Result<Vec<(u8, u8)>, Option<String>> {
    use crate::qol::item_ping::{
        PART_BOTH as BOTH, PART_DESC as PING_DESC, PART_NAME as PING_NAME,
    };
    let Some(word) = args.first() else {
        return Err(None);
    };
    Ok(match word.to_lowercase().as_str() {
        "weapon" => vec![(1, BOTH)],
        "offhand" | "shield" => vec![(2, BOTH)],
        "chest" => vec![(3, PING_DESC)],
        "legs" => vec![(4, PING_DESC)],
        "head" => vec![(5, PING_DESC)],
        "boots" | "feet" => vec![(6, PING_DESC)],
        "gloves" | "hands" => vec![(7, PING_DESC)],
        "weapons" => vec![(1, BOTH), (2, BOTH)],
        "armor" => vec![
            (5, PING_DESC),
            (3, PING_DESC),
            (7, PING_DESC),
            (4, PING_DESC),
            (6, PING_DESC),
        ],
        "costume" => vec![(8, PING_NAME), (9, PING_NAME)],
        _ => return Err(Some(word.clone())),
    })
}

/// What `/hero` sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroOrder {
    /// `avoid` / `guard` / `attack`: `HeroBehavior` 2 / 1 / 0, for the hero
    /// at `index` (1-based) or every hero.
    Behaviour {
        /// The behaviour.
        mode: u32,
        /// `hero_index`, or all.
        index: Option<u32>,
    },
    /// `target`: the hero's priority target is the selection.
    Target {
        /// `hero_index`, or all.
        index: Option<u32>,
    },
}

/// `HeroBehavior::Fight`.
pub const HERO_FIGHT: u32 = 0;
/// `HeroBehavior::Guard`.
pub const HERO_GUARD: u32 = 1;
/// `HeroBehavior::AvoidCombat`.
pub const HERO_AVOID: u32 = 2;

/// `CmdHeroBehaviour`'s words (a hero by name is [`hero_command`]'s); `silent`
/// is accepted and dropped (Eden filters no hero line).
fn hero(args: &[String]) -> Option<HeroOrder> {
    let mut args: Vec<String> = args.to_vec();
    if args.last().is_some_and(|a| a.to_lowercase() == "silent") {
        args.pop();
    }
    let (first, rest) = args.split_first()?;
    let index = match rest.first() {
        None => None,
        Some(word) => Some(crate::qol::dialog::parse_uint(word, 10)?),
    };
    Some(match first.to_lowercase().as_str() {
        "avoid" => HeroOrder::Behaviour {
            mode: HERO_AVOID,
            index,
        },
        "guard" => HeroOrder::Behaviour {
            mode: HERO_GUARD,
            index,
        },
        "attack" => HeroOrder::Behaviour {
            mode: HERO_FIGHT,
            index,
        },
        "target" => HeroOrder::Target { index },
        _ => return None,
    })
}

/// `/hero`'s command. A second word that is not a number is a hero
/// name (`CmdHeroBehaviour` 935: `ParseUInt` fails → `GetFlaggableHeroNames`);
/// every other line is [`hero`]'s.
fn hero_command(args: &[String]) -> ChatCommand {
    let mut words: Vec<String> = args.to_vec();
    if words.last().is_some_and(|a| a.to_lowercase() == "silent") {
        words.pop();
    }
    let named = match words.as_slice() {
        [first, name, ..] if crate::qol::dialog::parse_uint(name, 10).is_none() => {
            hero(std::slice::from_ref(first)).map(|order| (order, name.to_lowercase()))
        }
        _ => None,
    };
    match named {
        Some((order, search)) => ChatCommand::HeroNamed { order, search },
        None => ChatCommand::Hero(hero(args)),
    }
}

/// `CmdDropItem`'s words.
fn drop_item(args: &[String]) -> Option<(u32, u16)> {
    let model = crate::qol::dialog::parse_uint(args.first()?, 10).filter(|&m| m != 0)?;
    let quantity = match args.get(1) {
        None => 0,
        Some(q) => crate::qol::dialog::parse_uint(q, 10)
            .filter(|&q| q != 0)
            .and_then(|q| u16::try_from(q).ok())?,
    };
    Some((model, quantity))
}

/// `/fps`'s argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpsArg {
    /// No argument: the current limit's line.
    Show,
    /// A limit, `0` (none) or 15-400 ([`fps_limit`]).
    Set(u32),
    /// Not a number: the syntax line.
    Bad,
}

/// `CmdFps`'s clamp: `0` stays `0` (no limit), under 15 is 15, over 400 is
/// 400.
#[must_use]
pub const fn fps_limit(n: u32) -> u32 {
    use crate::options::{FRAME_CAP_MAX, FRAME_CAP_MIN};
    if n == 0 {
        0
    } else if n < FRAME_CAP_MIN {
        FRAME_CAP_MIN
    } else if n > FRAME_CAP_MAX {
        FRAME_CAP_MAX
    } else {
        n
    }
}

/// `CmdFps`: `argv[1]` through `TextUtils::ParseUInt`. GWToolbox, with no
/// argument, flashes the limit and then reads `argv[1]` anyway (past its
/// `argc`); here no argument is the line alone.
fn fps(args: &[String]) -> FpsArg {
    match args.first() {
        None => FpsArg::Show,
        Some(a) => {
            crate::qol::dialog::parse_uint(a, 10).map_or(FpsArg::Bad, |n| FpsArg::Set(fps_limit(n)))
        }
    }
}

/// `CmdResize`: exactly two `TextUtils::ParseInt` numbers.
fn resize(args: &[String]) -> Option<(i32, i32)> {
    match args {
        [w, h] => Some((w.parse().ok()?, h.parse().ok()?)),
        _ => None,
    }
}

/// The words of a typed `/` line (`CommandLineToArgvW` without quoting,
/// **OURS**, as `crate::qol::dialog::parse_command`).
fn argv(typed: &[u16]) -> Option<Vec<String>> {
    let text = String::from_utf16_lossy(typed);
    let rest = text.strip_prefix('/')?;
    let words: Vec<String> = rest
        .split([' ', '\t'])
        .filter(|a| !a.is_empty())
        .map(str::to_owned)
        .collect();
    (!words.is_empty()).then_some(words)
}

/// `CmdVolume`'s pref names (2939–2956).
fn volume_pref(name: &str) -> Option<u8> {
    Some(match name {
        "master" => value::VOL_MASTER,
        "music" => value::VOL_MUSIC,
        "background" => value::VOL_BACKGROUND,
        "effects" => value::VOL_EFFECT,
        "dialog" => value::VOL_DIALOG,
        "ui" => value::VOL_UI,
        _ => return None,
    })
}

/// `CmdVolume` (2931–2978).
fn volume(args: &[String]) -> Option<(u8, u32)> {
    let (pref, amount) = match args {
        [amount] => (value::VOL_MASTER, amount),
        [which, amount] => (volume_pref(which)?, amount),
        _ => return None,
    };
    let v = crate::qol::dialog::parse_uint(amount, 10)?;
    (v <= VOLUME_MAX).then_some((pref, v))
}

/// `CmdToggle`'s last-argument words (2620–2628).
fn toggle(words: &[String], show_hide: Option<ToggleAction>) -> ChatCommand {
    let mut words = words.to_vec();
    let action =
        show_hide.unwrap_or_else(|| match words.last().map(|w| w.to_lowercase()).as_deref() {
            Some("on" | "1" | "show") => {
                words.pop();
                ToggleAction::On
            }
            Some("off" | "0" | "hide") => {
                words.pop();
                ToggleAction::Off
            }
            _ => ToggleAction::Toggle,
        });
    ChatCommand::Toggle {
        name: words.first().map(|w| w.to_lowercase()),
        action,
    }
}

/// `typed` as one of the commands here; `None` for any other line (which
/// goes on as before). Command names match as GWToolbox's table does.
#[must_use]
pub fn parse(typed: &[u16]) -> Option<ChatCommand> {
    let words = argv(typed)?;
    let (name, args) = words.split_first()?;
    Some(match name.to_lowercase().as_str() {
        "tick" => ChatCommand::Tick,
        "hm" | "hardmode" => ChatCommand::Mode(true),
        "nm" | "normalmode" => ChatCommand::Mode(false),
        "leave" => ChatCommand::Leave,
        "morale" => ChatCommand::Morale,
        "call" => ChatCommand::Call,
        "dropbuff" => ChatCommand::DropBuff(
            args.first()
                .and_then(|a| crate::qol::dialog::parse_uint(a, 10)),
        ),
        "volume" => ChatCommand::Volume(volume(args)),
        "afk" => ChatCommand::Afk,
        "useskill" => ChatCommand::UseSkill(crate::qol::use_skill::parse_arg(args)),
        // `CmdShow` / `CmdHide` re-send `/toggle <args> on|off`.
        "show" => toggle(args, Some(ToggleAction::On)),
        "hide" => toggle(args, Some(ToggleAction::Off)),
        "toggle" => {
            if args.is_empty() {
                // "Invalid syntax" (2615–2618): nothing changes.
                return Some(ChatCommand::Toggle {
                    name: Some(String::new()),
                    action: ToggleAction::Toggle,
                });
            }
            toggle(args, None)
        }
        // `CmdTP` (`TravelWindow.cpp` 637–639).
        "tp" | "to" | "travel" => ChatCommand::Travel(args.to_vec()),
        // `{L"quest", CmdPingQuest}` (2002).
        "quest" => ChatCommand::Quest,
        // `{L"target", CmdTarget}`, `{L"tgt", CmdTarget}` (2007–2008).
        "target" | "tgt" => ChatCommand::Target(crate::qol::target_cmd::parse(args)),
        // `{L"pingitem", CmdPingEquipment}`, `{L"hero",
        // CmdHeroBehaviour}`, `{L"dropitem", CmdDropItem}`.
        "pingitem" => ChatCommand::PingItem(ping_item(args)),
        "hero" => hero_command(args),
        "dropitem" => ChatCommand::DropItem(drop_item(args)),
        // `{L"withdraw", CmdWithdraw}`, `{L"deposit", CmdDeposit}` (2018-2019).
        "withdraw" => ChatCommand::Withdraw(crate::qol::gold_move::parse(args)),
        "deposit" => ChatCommand::Deposit(crate::qol::gold_move::parse(args)),
        // `{L"settitle", CmdReapplyTitle}`, `{L"title", …}` (2016-2017).
        "title" | "settitle" => ChatCommand::Title(crate::qol::title_cmd::parse(args)),
        // `{L"addhero", CmdAddHero}`, `{L"addhenchman", CmdAddHenchman}`
        // (2040-2041); `GetRemainingArgsWstr(message, 1)` lowercased.
        "addhero" => ChatCommand::AddHero(rest_lowercase(args)),
        "addhenchman" => ChatCommand::AddHenchman(rest_lowercase(args)),
        // `RerollWindow`'s `CreateCommand(L"reroll", CmdReroll)`.
        "reroll" => ChatCommand::Reroll(rest_lowercase(args)),
        "marktarget" => ChatCommand::MarkTarget(crate::qol::agent_appearance::marks::parse(
            args.first().map(String::as_str),
        )),
        "clearmarktarget" => {
            ChatCommand::MarkTarget(crate::qol::agent_appearance::marks::MarkAction::ClearAll)
        }
        // `{L"load", CmdLoad}`, `{L"pingbuild", CmdPingBuild}` (2012-2013).
        "load" => ChatCommand::Load(args.to_vec()),
        "pingbuild" => ChatCommand::PingBuild(args.to_vec()),
        // `{L"fps", CmdFps}` (2033), `{L"resize", CmdResize}` (2015).
        "fps" => ChatCommand::Fps(fps(args)),
        "resize" => ChatCommand::Resize(resize(args)),
        // `{L"chest", CmdChest}`, `{L"xunlai", CmdChest}` (2003-2009).
        "chest" | "xunlai" => ChatCommand::Chest,
        // `{L"disableheroskill", CmdDisableHeroSkill}` (2025).
        "disableheroskill" => {
            ChatCommand::DisableHeroSkill(crate::qol::hero_skill_cmd::parse(args))
        }
        // `{L"scwiki", CmdSCWiki}` (2011), `{L"hom", CmdHom}` (2032).
        "scwiki" => ChatCommand::ScWiki(args.to_vec()),
        "hom" => ChatCommand::Hom(crate::qol::web::rest_of_line(typed)),
        // `CreateCommand(L"pc", CmdPricecheck)` (`TradeWindow.cpp` 253).
        "pc" => ChatCommand::PriceCheck((!args.is_empty()).then(|| args.join(" "))),
        // `{L"button", CmdButtonPress}`, `{L"chat", CmdChatTab}`, `{L"enter",
        // CmdEnterMission}`, `{L"tb", CmdTB}`, `{L"duncan", CmdDuncan}`
        // (1994–2004).
        "enter" => ChatCommand::Enter(args.first().map(|a| a.to_lowercase())),
        "button" => ChatCommand::Button(button_labels(args)),
        "chat" => ChatCommand::ChatTab(args.first().and_then(|a| chat_tab(a))),
        "duncan" => ChatCommand::Duncan,
        "tb" => ChatCommand::Tb(tb(args)),
        // `TeamspeakModule`'s `CreateCommand(L"ts3")` (350) and
        // `Teamspeak5Module`'s `(L"ts5")` (306); both take `/ts` (349, 305).
        "ts3" => ChatCommand::Teamspeak(Some(3)),
        "ts5" => ChatCommand::Teamspeak(Some(5)),
        "ts" => ChatCommand::Teamspeak(None),
        // `{L"pref", CmdPref}`, `{L"custommarker", CmdCustomMarker}` (2034,
        // 2043).
        "pref" => ChatCommand::Pref(args.to_vec()),
        "custommarker" => ChatCommand::CustomMarker(args.to_vec()),
        // `{L"config", CmdConfig}` (2036).
        "config" => ChatCommand::Config(args.to_vec()),
        // `{settings_via_chat_commands_cmd, ..}` (2755).
        "tb_setting" => ChatCommand::TbSetting(args.to_vec()),
        // `{L"exportskills", CmdExportSkills}` (2022).
        "exportskills" => ChatCommand::ExportSkills,
        // `{L"litecensus", CmdLiteCensus}` (2023).
        "litecensus" => ChatCommand::LiteCensus(args.to_vec()),
        // `{L"version", CmdVersion}` (`0990981f2`); arguments ignored.
        "version" => ChatCommand::Version,
        // `WeatherModule`'s `{L"weather", CmdWeather}`,
        // `{L"climate", CmdClimate}`.
        "weather" => ChatCommand::Weather(crate::weather::command::Command::Weather(args.to_vec())),
        "climate" => ChatCommand::Weather(crate::weather::command::Command::Climate(args.to_vec())),
        // (OURS).
        "explore" => ChatCommand::Explore,
        // (OURS).
        "bug" => ChatCommand::Bug,
        // `CameraUnlockModule`'s `CreateCommand(L"cam", ..)`, `(L"camera", ..)`.
        "cam" | "camera" => ChatCommand::Cam(crate::qol::cam_cmd::parse(args)),
        // `DailyQuests`' `chat_commands` (1725-1770).
        n @ ("zm" | "zb" | "zc" | "zv" | "vanguard" | "wanted" | "nicholas" | "weekly"
        | "today" | "daily" | "dailies" | "tomorrow") => {
            ChatCommand::Daily(crate::daily_quests::commands::parse(n, args)?)
        }
        _ => return None,
    })
}

/// The words after the command, joined by one space and
/// lowercased (`GetRemainingArgsWstr` then `ToLower`); `None` without any.
fn rest_lowercase(args: &[String]) -> Option<String> {
    (!args.is_empty()).then(|| args.join(" ").to_lowercase())
}

/// `cmd_aliases`' defaults, made when the list is empty
/// at load (`ChatCommands::LoadSettings` 1944–1948).
pub const DEFAULT_ALIASES: [(&str, &str); 3] = [
    ("ff", "/resign"),
    ("gh", "/tp gh"),
    ("armor", "/pingitem armor"),
];

/// One chat command alias (`CmdAlias`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandAlias {
    /// The word after `/`.
    pub alias: Vec<u16>,
    /// Its lines.
    pub command: Vec<u16>,
}

/// The aliases list's rows as aliases.
#[must_use]
pub fn command_aliases(rows: &[crate::qol::lists::Row]) -> Vec<CommandAlias> {
    rows.iter()
        .map(|r| CommandAlias {
            alias: crate::qol::lists::text_at(r, 0).encode_utf16().collect(),
            command: crate::qol::lists::text_at(r, 1).encode_utf16().collect(),
        })
        .collect()
}

/// `L'\n'`, `OnSendChat`'s line separator.
const NEWLINE: u16 = b'\n' as u16;

/// `OnSendChat` (`ChatCommands.cpp` 771–797): the indices of the aliases
/// `typed` triggers — a `/` line whose rest, lowercased, equals the alias
/// (as stored: an alias with capitals never matches), with a command of
/// more than one unit. Every match fires, in order (the loop does not stop
/// at the first).
#[must_use]
pub fn matching_aliases(typed: &[u16], aliases: &[CommandAlias]) -> Vec<usize> {
    let Some(rest) = typed.strip_prefix(&[u16::from(b'/')]) else {
        return Vec::new();
    };
    let lowered: Vec<u16> = String::from_utf16_lossy(rest)
        .to_lowercase()
        .encode_utf16()
        .collect();
    aliases
        .iter()
        .enumerate()
        .filter(|(_, a)| a.alias == lowered && a.command.len() > 1)
        .map(|(i, _)| i)
        .collect()
}

/// An alias's lines as `SendChat(tmp[0], &tmp[1])` sends them: split at
/// newlines, each of at least two units (its channel character and text).
#[must_use]
pub fn alias_lines(alias: &CommandAlias) -> Vec<Vec<u16>> {
    alias
        .command
        .split(|&u| u == NEWLINE)
        .filter(|l| l.len() >= 2)
        .map(<[u16]>::to_vec)
        .collect()
}

/// `MatchingWindows`: no name is GWToolbox's main window
/// (`EdenPref::MainWindow`); `all` is every window; a name every window
/// whose lowercase name starts with it (`find(name) == 0`); none for an
/// empty one.
///
/// The windows are [`WINDOWS`] and every window or widget the
/// main window lists by its own switch
/// ([`crate::qol::main_window::elements`], GWToolbox's `Name`s: `/show
/// armory`, `/show agent` - the name is the first word), each switch once. The main window's
/// "Settings" entry has no switch (the host's Options dialog) and is not
/// matched.
#[must_use]
pub fn matching_windows(name: Option<&str>) -> Vec<EdenPref> {
    use crate::qol::main_window::{Target, elements};
    let Some(name) = name else {
        return vec![EdenPref::MainWindow];
    };
    if name.is_empty() {
        return Vec::new();
    }
    let listed = elements().filter_map(|w| match w.target {
        Target::Window(pref) => Some((w.name, pref)),
        Target::Settings => None,
    });
    let mut out = Vec::new();
    for (window, pref) in WINDOWS.iter().copied().chain(listed) {
        if (name == "all" || window.to_lowercase().starts_with(name)) && !out.contains(&pref) {
            out.push(pref);
        }
    }
    out
}

/// `CmdToggle`'s new visibility for a window now `shown`.
#[must_use]
pub const fn toggled(action: ToggleAction, shown: bool) -> bool {
    match action {
        ToggleAction::On => true,
        ToggleAction::Off => false,
        ToggleAction::Toggle => !shown,
    }
}

/// `/hm` / `/nm` through GWCA's `SetHardMode`: the mode to send, `None`
/// when nothing goes (hard mode not unlocked for `/hm`, or already in the
/// asked mode).
#[must_use]
pub const fn mode_order(hard: bool, current: bool, unlocked: bool) -> Option<bool> {
    if hard && !unlocked {
        return None;
    }
    if hard == current { None } else { Some(hard) }
}

// ---------------------------------------------------------------------------
// GWToolbox's `/enter`, `/button`, `/chat`, `/duncan`, `/tb`
// (`ChatCommands.cpp`, `4a71cd0e8`). The rules only; `eden-cli`'s
// `world_ui::chat_cmds::part1` answers them.

/// `CmdButtonPress`'s labels: each word after the command, one pair of
/// surrounding `"` dropped (`CommandLineToArgvW`'s quoting for a label with
/// no space, **OURS**: Eden's `argv` splits at spaces and keeps quotes).
#[must_use]
pub fn button_labels(args: &[String]) -> Vec<String> {
    args.iter()
        .map(|a| {
            a.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(a)
                .to_owned()
        })
        .filter(|a| !a.is_empty())
        .collect()
}

/// `CmdChatTab`'s word (`wcscmp`: exact, so lowercase only) as its tab:
/// `channel` 0 all, 2 guild, 3 team, 4 trade, 1 alliance, 5 whisper, which
/// are [`crate::chat::ChatTab`]'s numbers. `OnChatUI_Callback` (412–440)
/// turns the channel into the chat frame's Shift registration (UI key
/// `0x31` all, `0x35` alliance, `0x32` guild, `0x33` team, `0x34` trade, `3`
/// whisper).
#[must_use]
pub fn chat_tab(word: &str) -> Option<crate::chat::ChatTab> {
    use crate::chat::ChatTab;
    Some(match word {
        "all" => ChatTab::All,
        "guild" => ChatTab::Guild,
        "team" => ChatTab::Party,
        "trade" => ChatTab::Trade,
        "alliance" => ChatTab::Alliance,
        "whisper" => ChatTab::Whisper,
        _ => return None,
    })
}

/// `chat_tab_syntax` (`ChatCommands.cpp:302`), `CmdChatTab`'s `Log::Error`.
pub const CHAT_TAB_SYNTAX: &str =
    "'/chat [all|guild|team|trade|alliance|whisper]' open chat channel.";
/// `button_syntax` (`:340`), `CmdButtonPress`'s `Log::Warning` without a
/// label.
pub const BUTTON_SYNTAX: &str = "'/button [button_label] [button_label...]' e.g. /button \"BtnBuy\" \"BtnAccept\" \"BtnOk\"\nAllows you to interact with UI buttons on-screen if you know the labels";

/// `/enter`'s constants (`CmdEnterMission` 2293–2342).
pub mod enter {
    use std::ops::RangeInclusive;

    /// `Temple_of_the_Ages`, `Zin_Ku_Corridor_outpost`,
    /// `Chantry_of_Secrets_outpost`, `Embark_Beach` (GWCA `MapID`): the
    /// outposts where `/enter` uses a scroll.
    pub const SCROLL_MAPS: [u32; 4] = [138, 284, 393, 857];
    /// `/enter fow`'s item model (`item_id = 22280`).
    pub const FOW_SCROLL: u32 = 22280;
    /// `/enter uw`'s (`3746`).
    pub const UW_SCROLL: u32 = 3746;
    /// `UseItemByModelId(item, 1, 4)`: GWCA bags 1–4 (backpack to bag 2), as
    /// Eden's bag slots (the client's bag slot = GWCA bag − 1).
    pub const CARRIED_SLOTS: RangeInclusive<u8> = 0..=3;
    /// `UseItemByModelId(item, 8, 16)`: GWCA bags 8–16, storage panes 1–9.
    pub const STORAGE_SLOTS: RangeInclusive<u8> =
        crate::inventory::STORAGE_FIRST..=crate::inventory::STORAGE_FIRST + 8;
    /// GWCA `AreaInfo::GetHasEnterButton` (`Map.h:128`): `flags & 0x100 ||
    /// flags & 0x40000` of the map's mission data row
    /// (`crate::ui_missions::FLAGS_OFFSET`).
    pub const ENTER_BUTTON_FLAGS: u32 = 0x100 | 0x4_0000;
    /// `error_use_from_outpost`.
    pub const FROM_OUTPOST: &str = "Use '/enter' to start a mission or elite area from an outpost";
    /// `error_fow_uw_syntax`.
    pub const SCROLL_SYNTAX: &str = "Use '/enter fow' or '/enter uw' to trigger entry";
    /// `error_no_scrolls`.
    pub const NO_SCROLL: &str = "Unable to enter elite area; no scroll found";
    /// `error_not_leading`.
    pub const NOT_LEADING: &str = "Unable to enter mission; you're not party leader";
}

/// What `/enter` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnterInputs {
    /// `GetInstanceType == Outpost`.
    pub outpost: bool,
    /// `GetMapID`, if known.
    pub map: Option<u32>,
    /// The map's mission flags (`GetCurrentMapInfo->flags`); `None`: no
    /// map info.
    pub flags: Option<u32>,
    /// `GetIsLeader`.
    pub leader: bool,
}

/// What `/enter` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnterPlan {
    /// A line ([`enter`]'s), nothing sent.
    Line(&'static str),
    /// Use the first item of this model in the carried bags, else in
    /// storage; neither: [`enter::NO_SCROLL`].
    Scroll(u32),
    /// `EnterChallenge`: the party window's mission button pressed.
    Enter,
    /// `CancelEnterChallenge`: the countdown cancelled
    /// ([`enter_or_cancel`]).
    Cancel,
}

/// `CmdEnterMission`'s last arm: past every guard, with the
/// countdown running (`party->flag & 0x8`,
/// `crate::qol::auto_sends::RedirectOffer::entering`) the enter becomes
/// `CancelEnterChallenge`: GWCA clicks the `MissionStatus` frame's child
/// `{0, 1, 1}`, the party clock's cancel button. It calls the party's redirect
/// cancel: `CtoS 163` with no field.
#[must_use]
pub const fn enter_or_cancel(plan: EnterPlan, entering: bool) -> EnterPlan {
    match plan {
        EnterPlan::Enter if entering => EnterPlan::Cancel,
        other => other,
    }
}

/// `CmdEnterMission` up to the countdown test ([`enter_or_cancel`]).
#[must_use]
pub fn enter_plan(inputs: EnterInputs, arg: Option<&str>) -> EnterPlan {
    if !inputs.outpost {
        return EnterPlan::Line(enter::FROM_OUTPOST);
    }
    if inputs.map.is_some_and(|m| enter::SCROLL_MAPS.contains(&m)) {
        return match arg {
            Some("fow") => EnterPlan::Scroll(enter::FOW_SCROLL),
            Some("uw") => EnterPlan::Scroll(enter::UW_SCROLL),
            _ => EnterPlan::Line(enter::SCROLL_SYNTAX),
        };
    }
    if inputs
        .flags
        .is_none_or(|f| f & enter::ENTER_BUTTON_FLAGS == 0)
    {
        return EnterPlan::Line(enter::FROM_OUTPOST);
    }
    if !inputs.leader {
        return EnterPlan::Line(enter::NOT_LEADING);
    }
    EnterPlan::Enter
}

/// `/duncan`'s constants (`CmdDuncan` 385–405).
pub mod duncan {
    /// GWCA `QuestID::The_Last_Hierophant`.
    pub const QUEST: u32 = 917;
    /// GWToolbox `EncStrings::Quest::TheLastHeirophant` (`EncStrings.h:317`):
    /// the quest's coded name.
    pub const NAME: [u16; 5] = [0x8102, 0x10b5, 0xbc2f, 0xb47f, 0x30a7];
    /// The literal after the name (`\x2\x108\x107 Status: \x1`).
    pub const STATUS: &str = " Status: ";
    /// Without the quest (`GetQuest` null).
    pub const NO_QUEST: &str = "I don't have the quest!";
    /// `objective_names`, in the quest's step order.
    pub const STEPS: [&str; 5] = ["Thommis", "Rand", "Selvetarm", "Forgewight", "Duncan"];
    /// A done step's mark (`L'\x2705'`).
    pub const DONE: char = '\u{2705}';
    /// An open step's (`' '`).
    pub const OPEN: char = ' ';
    /// Between steps (`L", "`).
    pub const SEPARATOR: &str = ", ";
    /// GWCA `Chat::SendChat`: `len > 120 ? 120 : len`.
    pub const SEND_CHAT_UNITS: usize = 120;
}

/// `QuestModule::ParseQuestObjectives`'s `is_complete` per step, read from
/// the quest's decoded status text: the client's `{sc}` steps
/// ([`crate::quest_log::parse_status`]). GWToolbox reads the coded text
/// (`0x2af5` first) instead (assumed: the same steps in the same order).
#[must_use]
pub fn duncan_done(objectives: &str) -> Vec<bool> {
    let chars: Vec<char> = objectives.chars().collect();
    crate::quest_log::parse_status(&chars)
        .iter()
        .map(|s| s.done)
        .collect()
}

/// `CmdDuncan`'s decoded line, the body of `SendChat('#', …)`: the quest's
/// `name`, [`duncan::STATUS`], then [`duncan::NO_QUEST`] (`done` `None`: no
/// such quest) or each step with its mark (`i < objectives.size &&
/// objectives[i].is_completed`); cut at [`duncan::SEND_CHAT_UNITS`].
#[must_use]
pub fn duncan_body(name: &str, done: Option<&[bool]>) -> Vec<u16> {
    let mut line = [name, duncan::STATUS].concat();
    match done {
        None => line.push_str(duncan::NO_QUEST),
        Some(done) => {
            for (i, step) in duncan::STEPS.iter().enumerate() {
                if i > 0 {
                    line.push_str(duncan::SEPARATOR);
                }
                let mark = if done.get(i).copied().unwrap_or(false) {
                    duncan::DONE
                } else {
                    duncan::OPEN
                };
                line.push_str(step);
                line.push_str(" [");
                line.push(mark);
                line.push(']');
            }
        }
    }
    line.encode_utf16().take(duncan::SEND_CHAT_UNITS).collect()
}

/// `/tb`'s parse (`CmdTB` 2414–2552).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TbCommand {
    /// GWToolbox's main window (`MainWindow::visible`): `/tb`, `/tb hide`,
    /// `/tb show`, `/tb toggle` (Eden's `EdenPref::MainWindow`).
    Main(ToggleAction),
    /// `MatchingWindows(argv[1])` ([`matching_windows`], lowercased name):
    /// `/tb <name>` flips them, `/tb <name> hide|show|toggle`.
    Windows {
        /// `argv[1]`, lowercased.
        name: String,
        /// What to do.
        action: ToggleAction,
    },
    /// `/tb reset`: the main window and the settings window (Eden's Options)
    /// back at their default places, the main window hidden, Options open.
    Reset,
    /// `/tb reset all` (**OURS**): every window back at its default place,
    /// once the player says yes.
    ResetAll,
    /// `/tb save [profile]`: Eden's settings into the named profile in its
    /// own profiles folder (the settings share's file, `crate::share`);
    /// without a name a line says Eden saves by itself (**OURS**). The name
    /// as typed.
    Save(Option<String>),
    /// `/tb load [profile]`: the named profile read back.
    Load(Option<String>),
    /// An arm with no Eden counterpart: `mini` / `maxi` (`ImGui` collapse),
    /// `close` / `quit` / `exit` (`SignalTerminate`). A chat line says so
    /// (**OURS**).
    NotPorted,
    /// `/tb <name> <other>`: `Log::Error(tb_syntax)` ([`TB_SYNTAX`]).
    Syntax,
}

/// `tb_syntax` (`ChatCommands.cpp:311`), its lines corrected to what Eden's
/// `/tb` does (**OURS**): a profile needs its name, `reset` uses the default
/// places, `reset all` is added and `quit` / `exit` are left out.
pub const TB_SYNTAX: &str = "'/tb <name>' toggles the window or widget titled <name>.\n'/tb save <profile>' saves Eden's settings to that profile.\n'/tb load <profile>' loads Eden's settings from that profile.\n'/tb reset' hides the main window and opens Options, both at their default places.\n'/tb reset all' puts every window back to its default place.";

/// `CmdTB`'s words: one word is the main window's action, a GWToolbox-only
/// arm, or a window name to flip; two are a window name and its action.
#[must_use]
pub fn tb(args: &[String]) -> TbCommand {
    const COLLAPSE: [&str; 5] = ["mini", "minimize", "collapse", "maxi", "maximize"];
    let word = |i: usize| args.get(i).map(|a| a.to_lowercase());
    // A profile's name is the rest of the line: words joined by one space
    // (`argv` keeps no quotes), so "Raid Night" reads back as typed.
    let rest = || {
        let name = args.get(1..).unwrap_or_default().join(" ");
        (!name.is_empty()).then_some(name)
    };
    match word(0).as_deref() {
        Some("save") => return TbCommand::Save(rest()),
        Some("load") => return TbCommand::Load(rest()),
        _ => {}
    }
    match (word(0), word(1)) {
        (None, _) => TbCommand::Main(ToggleAction::Toggle),
        (Some(a), None) => match a.as_str() {
            "hide" => TbCommand::Main(ToggleAction::Off),
            "show" => TbCommand::Main(ToggleAction::On),
            "toggle" => TbCommand::Main(ToggleAction::Toggle),
            "reset" => TbCommand::Reset,
            "close" | "quit" | "exit" => TbCommand::NotPorted,
            w if COLLAPSE.contains(&w) => TbCommand::NotPorted,
            _ => TbCommand::Windows {
                name: a,
                action: ToggleAction::Toggle,
            },
        },
        (Some(a), Some(b)) => match b.as_str() {
            "hide" => TbCommand::Windows {
                name: a,
                action: ToggleAction::Off,
            },
            "show" => TbCommand::Windows {
                name: a,
                action: ToggleAction::On,
            },
            "toggle" => TbCommand::Windows {
                name: a,
                action: ToggleAction::Toggle,
            },
            w if COLLAPSE.contains(&w) => TbCommand::NotPorted,
            "all" if a == "reset" => TbCommand::ResetAll,
            _ => TbCommand::Syntax,
        },
    }
}

#[cfg(test)]
mod part1_tests;
