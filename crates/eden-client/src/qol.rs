//! GWToolbox's quality-of-life rules: what each switch decides, apart from
//! any window. The composition root (`eden-cli`'s `world_ui::hud::qol` and
//! `qol_window`) feeds them and draws the results.
//!
//! | here | GWToolbox `origin/dev` `090f4ef59` |
//! |---|---|
//! | [`attention`] | `GameSettings.cpp` 78–91 (`SetWindowTitle`), 803–814, 1194–1199, 2352–2372; `ChatSettings.cpp` 171–200; `GuiUtils.cpp` 236–252 |
//! | [`floaters`] | `GameSettings.cpp` 955–982 (`kAgentOverheadNumber`), 1948–1966 |
//! | [`lines`] | `GameSettings.cpp` 780–799, 1637–1698, 2165–2188, 2299–2320 |
//! | [`widgets`] | `Widgets/HealthWidget.cpp` `Draw`, `Widgets/DistanceWidget.cpp` `Draw` |
//! | [`QolPrefs::hides_item_description`] | `ItemTooltipModule.cpp` 343–351, 476–479 |
//! | [`clock`] | `Widgets/ClockWidget.cpp` `Draw`; `ChatSettings.cpp` 544–556 with GWCA `ChatMgr.cpp` 130–153 |
//! | [`lockpicks`] | `GameSettings.cpp` 2497–2504, 1991 |
//! | [`resign`] | `ResignLogModule.cpp` 61–143, 192 |
//! | [`QolPrefs::combine_floaters`] | `GameSettings.cpp` 983–992 |
//! | [`QolPrefs::hides_skill_row`] | `GameSettings.cpp` 156–163 |
//! | [`enemies`] | `Windows/EnemyWindow.cpp` |
//! | [`bonds`] | `Widgets/BondsWidget.cpp` |
//! | [`merchant`] | `Modules/InventoryManager.cpp` 892–906, 2742–2757 |
//! | [`corpses`] | `Widgets/ExploitableCorpseWidget.cpp` |
//! | [`command_list`] | none (OURS) |
//! | [`chat_filter`] | `Modules/ChatFilter.cpp` `ShouldIgnore` |
//! | [`drops`] | `Modules/ItemDrops.cpp`, `Windows/DropTrackerWindow.cpp` |
//! | [`hide_names`] | `Modules/Obfuscator.cpp` |
//! | [`storage_move`] | `Modules/InventoryManager.cpp` 243–453, 2555–2635 |
//! | [`lazy_chest`] | `Modules/GameSettings.cpp` 679–770 |
//! | [`builds`] | `Windows/BuildsWindow.cpp`, `Windows/HeroBuildsWindow.cpp`, `Utils/TeamBuild.cpp` |
//! | [`reroll`] | `Windows/RerollWindow.cpp` |
//! | [`salvage_info`], [`QolPrefs::show_salvage_info`] | `Modules/ItemTooltipModule.cpp` 49, 137–175, 357 |
//! | [`popups`] | `Modules/GameSettings.cpp` 1473–1474, 1712, 1889; `Modules/ChatSettings.cpp` 369–372, 577 |
//! | [`attention::FocusPrefs`] | `GameSettings.cpp` 816–830, 1198, 1714, 2369; `GuiUtils.cpp` 253–261 |
//! | [`name_colours`] | `GameSettings.cpp` `OnAgentNameTag`; `AgentAppearanceWindow.cpp` `ApplyNameTagColor` |
//! | [`QolPrefs::server_info`] | `Widgets/ServerInfoWidget.cpp` (the region only) |
//! | [`transmo`] | `Modules/TransmoModule.cpp` |
//! | [`social`], [`QolPrefs::tick_is_toggle`] | `Modules/GameSettings.cpp` 671–676, 1182, 1227, 1824–1855, 1916, 2094–2145, 2191–2211 |
//!
//! Nothing here sends: every rule reads what the session already holds and
//! produces local text or a decision.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT; `GWToolboxdll/...`). GWCA names here
//! are labels only; `clock`'s GWCA-derived format is recorded in `clock`.

pub mod attention;
// GWToolbox's automatic senders (decisions; the root sends).
pub mod auto_sends;
// GWToolbox's Backup module: the settings folder's ZIP archives.
pub mod backup;
// The beta modes after creation (badges, summary bits).
pub mod beta_modes;
pub mod bonds;
// GWToolbox's BountyKillTrackerWidget counting rule.
pub mod bounty_kills;
// The chat commands (the world answers them).
pub mod chat_commands;
// Every chat command as data, for the chat box's suggestions.
pub mod command_list;
// The `/useskill` loop.
pub mod builds;
pub mod chat_colours;
pub mod chat_filter;
pub mod clock;
pub mod collector_dance;
pub mod corpses;
pub mod use_skill;
// The `/dialog` (GWToolbox's DialogModule).
pub mod dialog;
pub mod drops;
// GWToolbox's DoorMonitorWindow rules.
pub mod door_monitor;
pub mod enemies;
pub mod floaters;
pub mod hide_names;
pub mod lazy_chest;
pub mod lines;
pub mod lockpicks;
pub mod merchant;
pub mod name_title;
// GWToolbox's Notepad tabs.
pub mod notepad;
// The match export.
pub mod observer_export;
pub mod observer_stats;
// GWToolbox's PacketLoggerWindow rules.
pub mod packet_logger;
// GWToolbox's PerformanceWindow rules.
pub mod performance;
// GWToolbox's Playstyle Restrictions profile.
pub mod playstyle;
// GWToolbox's Playbooks: per-map guides.
pub mod playbook;
// GWToolbox's skill and profession pickers' rules.
pub mod skill_picker;
// GWToolbox's Agent Appearance rules.
pub mod agent_appearance;
// GWToolbox's StringDecoderWindow rules.
pub mod string_decoder;
// The Party Search window.
pub mod party_search;
pub mod reroll;
pub mod resign;
pub mod salvage_info;
pub mod social;
pub mod special_npcs;
// The party window's player names and numbers.
pub mod party_names;
// The Ctrl+click prints to team chat.
pub mod ctrl_prints;
pub mod gold_move;
// The Gold and FPS widgets.
pub mod gold_fps;
pub mod party_add;
pub mod storage_move;
pub mod title_cmd;
// GWToolbox's `/cam`.
pub mod cam_cmd;
// GWToolbox's `ToastNotifications`.
pub mod toast;
// The trader quotes (GWToolbox's PriceCheckerModule).
pub mod trader_quotes;
// The material price viewer's rules.
pub mod material_prices;
pub mod travel;
// The VendorFix (a test: Eden has no window cache to repair).
pub mod vendor_fix;
// GWToolbox's "Save Location Data".
pub mod location_log;
// The confirmation and chat-draft switches (the hint popups have no
// Eden surface yet).
pub mod popups;
pub mod widgets;
// The name tag colours, the transmo.
pub mod hotkeys;
pub mod name_colours;
pub mod server_info;
pub mod transmo;
// The client's network status light.
pub mod net_status;
// The agents a click or a hover may pick (the agent type test).
pub mod select_guard;
// Each widget's saved place (GWToolbox's layout file).
pub mod widget_layout;
// The widgets' text sizes and GWToolbox's main window.
pub mod main_window;
pub mod text_size;
// GWToolbox's colours (`0xAARRGGBB`) and the picker's maths.
pub mod colour;
// GWToolbox's `auto_url` (`ChatSettings.cpp` 599).
pub mod auto_url;
// GWToolbox's list settings and the Health widget's thresholds.
pub mod health;
pub mod lists;
// The Game view's full-screen label.
pub mod game_label;
// The reward screen.
pub mod reward_screen;
// The Hint window and GWToolbox's seen list.
pub mod hints;
// The shorthand weapon ping.
pub mod item_ping;
// `/target` and the hotkeys' `Target` kind.
pub mod target_cmd;
// GWToolbox's TargetInfoWindow (the wiki search and parse).
pub mod target_info;
// The Info window's message-log rings.
pub mod message_log;
// The hotkeys' `FlagHero` and `EquipItem` kinds.
pub mod equip_hotkey;
pub mod flag_hotkey;
// The hotkeys' `CommandPet` kind.
pub mod pet_hotkey;
// The hotkeys' `Toggle` Clicker and CoinDrop.
pub mod toggle_hotkey;
// `/disableheroskill`.
pub mod hero_skill_cmd;
// `/scwiki` and `/hom`'s URLs and the hom answer.
// The account-inventory recap in the item tooltip.
pub mod account_recap;
// `ChatSettings`' speech-bubble and NPC / whisper redirects.
pub mod chat_redirect;
// Chat commands part 2 (`/pref`, `/custommarker`).
pub mod cmds_part2;
// "Hide GW compass pings".
pub mod compass_pings;
// `/config` over Eden's switches.
pub mod config_cmd;
// `/litecensus`' `LITE` chunk census.
pub mod lite_census;
// `/exportskills`' `skills.json`.
pub mod skill_export;
// `/version`'s lines.
pub mod version_cmd;
pub mod web;
// The Nicholas section of the item tooltip.
pub mod nicholas_tip;
// The sections on a hovered ground item's name tag.
pub mod item_tag;
// GWToolbox's friend list whisper redirect / temporary friend.
pub mod offline_whisper;
// GWToolbox's Duping window.
pub mod duping;
// GWToolbox's Materials window.
pub mod materials;
// GWToolbox's bulk trader transaction (Ctrl on "Request Quote").
pub mod bulk_transact;
// GWToolbox's AoE effect tracker (the minimap / mission map circles).
pub mod aoe_effects;
// GWToolbox's Faction Leaderboard window (the town table's rows).
pub mod faction_leaderboard;

#[cfg(test)]
mod tests;

use crate::options::{EdenPref, OptionsPrefs, PrefId};

/// A skill-list row's known bits (`GameSettings.cpp` 160: `wParam[1] & 0x3`).
pub const KNOWN_SKILL_FLAGS: u32 = 0x3;

/// Every quality-of-life switch as the Options model holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct QolPrefs {
    /// [`EdenPref::WindowTitle`].
    pub window_title: bool,
    /// The taskbar flash's causes.
    pub flash: attention::FlashPrefs,
    /// [`EdenPref::HealthWidget`], unless hidden here.
    pub health: widgets::WidgetPrefs,
    /// [`EdenPref::DistanceWidget`].
    pub distance: widgets::WidgetPrefs,
    /// The floating-number filters.
    pub floaters: floaters::FloaterFilter,
    /// The friend and player chat lines.
    pub lines: lines::LinePrefs,
    /// [`EdenPref::HideSkillDescExplorable`].
    pub hide_skill_desc_explorable: bool,
    /// [`EdenPref::HideSkillDescOutpost`].
    pub hide_skill_desc_outpost: bool,
    /// [`EdenPref::HideItemDescExplorable`].
    pub hide_item_desc_explorable: bool,
    /// [`EdenPref::HideItemDescOutpost`].
    pub hide_item_desc_outpost: bool,
    /// The chat timestamps' format.
    pub chat_stamps: clock::StampPrefs,
    /// The clock widget.
    pub clock: clock::ClockPrefs,
    /// [`EdenPref::HideStorePromo`].
    pub hide_store_promo: bool,
    /// [`EdenPref::LastToResign`].
    pub last_to_resign: bool,
    /// [`EdenPref::Notepad`].
    pub notepad: bool,
    /// [`EdenPref::LockpickLine`].
    pub lockpick_line: bool,
    /// [`EdenPref::CombineFloaters`].
    pub combine_floaters: bool,
    /// [`EdenPref::HideKnownSkills`].
    pub hide_known_skills: bool,
    /// The Enemy Window.
    pub enemies: enemies::EnemyPrefs,
    /// The Bonds widget.
    pub bonds: bonds::BondPrefs,
    /// The merchant filters.
    pub merchant: merchant::MerchantPrefs,
    /// The Exploitable Corpses widget.
    pub corpses: corpses::CorpsePrefs,
    /// The chat filter's categories.
    pub chat_filter: chat_filter::ChatFilterPrefs,
    /// The drop tracker.
    pub drops: drops::DropPrefs,
    /// The Obfuscator.
    pub hide_names: hide_names::HidePrefs,
    /// The Ctrl+click storage moves.
    pub storage: storage_move::StoragePrefs,
    /// [`EdenPref::LazyChestLooting`].
    pub lazy_chest_looting: bool,
    /// [`EdenPref::BuildsWindow`].
    pub builds_window: bool,
    /// [`EdenPref::HeroBuildsWindow`].
    pub hero_builds_window: bool,
    /// [`EdenPref::PartySpecialNpcs`].
    pub special_npcs: bool,
    /// The party window's names and removals ([`party_names`]).
    pub party_names: party_names::PartyNamePrefs,
    /// [`EdenPref::ChatBlockInactiveChannels`].
    pub block_inactive_channels: bool,
    /// [`EdenPref::ShowSalvageInfo`].
    pub show_salvage_info: bool,
    /// [`EdenPref::ShowAccountInventory`] ([`account_recap`]).
    pub show_account_inventory: bool,
    /// The invitation switches (GWToolbox's and Eden's groups).
    pub invites: social::InvitePrefs,
    /// The away / online switches.
    pub away: social::AwayPrefs,
    /// [`EdenPref::RememberOnlineStatus`].
    pub remember_online_status: bool,
    /// [`EdenPref::TickIsToggle`].
    pub tick_is_toggle: bool,
    /// [`EdenPref::SkipGoldSellConfirm`].
    pub skip_gold_sell_confirm: bool,
    /// [`EdenPref::ClearChatOnHide`].
    pub clear_chat_on_hide: bool,
    /// `ChatSettings`' redirects ([`chat_redirect`]).
    pub redirects: chat_redirect::RedirectPrefs,
    /// The foreground switches.
    pub focus: attention::FocusPrefs,
    /// [`EdenPref::ServerInfoWidget`].
    pub server_info: bool,
}

impl QolPrefs {
    /// The switches in `prefs`.
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one line per switch")]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        let mut out = Self {
            window_title: on(EdenPref::WindowTitle),
            flash: attention::FlashPrefs {
                zoning: on(EdenPref::FlashZoning),
                cinematic: on(EdenPref::FlashCinematic),
                trade: on(EdenPref::FlashTrade),
                name_ping: on(EdenPref::FlashNamePing),
            },
            health: widgets::WidgetPrefs {
                shown: on(EdenPref::HealthWidget),
                hide_in_outpost: on(EdenPref::HealthHideOutpost),
            },
            distance: widgets::WidgetPrefs {
                shown: on(EdenPref::DistanceWidget),
                hide_in_outpost: on(EdenPref::DistanceHideOutpost),
            },
            floaters: floaters::FloaterFilter {
                faction: on(EdenPref::BlockFactionFloat),
                experience: on(EdenPref::BlockXpFloat),
                zero_experience: on(EdenPref::BlockZeroXpFloat),
                zero: on(EdenPref::BlockZeroFloat),
                damage_received: on(EdenPref::BlockDamageReceivedFloat),
                damage_dealt: on(EdenPref::BlockDamageDealtFloat),
                heals_received: on(EdenPref::BlockHealReceivedFloat),
                heals_given: on(EdenPref::BlockHealGivenFloat),
            },
            lines: lines::LinePrefs {
                friend_login: on(EdenPref::FriendLogin),
                friend_logout: on(EdenPref::FriendLogout),
                friend_join_outpost: on(EdenPref::FriendJoinOutpost),
                friend_leave_outpost: on(EdenPref::FriendLeaveOutpost),
                player_join_party: on(EdenPref::PlayerJoinParty),
                player_leave_party: on(EdenPref::PlayerLeaveParty),
                player_join_outpost: on(EdenPref::PlayerJoinOutpost),
                player_leave_outpost: on(EdenPref::PlayerLeaveOutpost),
            },
            hide_skill_desc_explorable: on(EdenPref::HideSkillDescExplorable),
            hide_skill_desc_outpost: on(EdenPref::HideSkillDescOutpost),
            hide_item_desc_explorable: on(EdenPref::HideItemDescExplorable),
            hide_item_desc_outpost: on(EdenPref::HideItemDescOutpost),
            chat_stamps: clock::StampPrefs {
                h24: on(EdenPref::ChatTimestamp24h),
                seconds: on(EdenPref::ChatTimestampSeconds),
            },
            clock: clock::ClockPrefs {
                shown: on(EdenPref::ClockWidget),
                h24: on(EdenPref::ClockWidget24h),
                seconds: on(EdenPref::ClockWidgetSeconds),
            },
            hide_store_promo: on(EdenPref::HideStorePromo),
            last_to_resign: on(EdenPref::LastToResign),
            notepad: on(EdenPref::Notepad),
            lockpick_line: on(EdenPref::LockpickLine),
            combine_floaters: on(EdenPref::CombineFloaters),
            hide_known_skills: on(EdenPref::HideKnownSkills),
            enemies: enemies::EnemyPrefs {
                shown: on(EdenPref::EnemyWindow),
                level: on(EdenPref::EnemyLevel),
                last_skill: on(EdenPref::EnemyLastSkill),
                range: prefs.get(PrefId::Eden(EdenPref::EnemyRange)),
                hp_percent: prefs.get(PrefId::Eden(EdenPref::EnemyHpPercent)),
                last_skill_ms: prefs.get(PrefId::Eden(EdenPref::EnemyLastSkillMs)),
            },
            bonds: bonds::BondPrefs {
                shown: on(EdenPref::Bonds),
                click_drop: on(EdenPref::BondsClickDrop),
                click_cast: on(EdenPref::BondsClickCast),
                allies: on(EdenPref::BondsAllies),
                hide_in_outpost: on(EdenPref::BondsHideOutpost),
                offset: prefs.get(PrefId::Eden(EdenPref::BondsOffset)),
                background: prefs.get(PrefId::Eden(EdenPref::BondsBackground)),
                low_attribute: prefs.get(PrefId::Eden(EdenPref::BondsLowAttributeOverlay)),
                enabled: prefs.get(PrefId::Eden(EdenPref::BondsEnabled)),
                overlay: on(EdenPref::BondsOverlayParty),
                weapon_spells: on(EdenPref::BondsWeaponSpells),
            },
            merchant: merchant::MerchantPrefs {
                unsellable: on(EdenPref::MerchantHideUnsellable),
                weapon_sets: on(EdenPref::MerchantHideWeaponSets),
                golds: on(EdenPref::MerchantHideGolds),
            },
            corpses: corpses::CorpsePrefs {
                shown: on(EdenPref::CorpseWidget),
                only_with_skill: on(EdenPref::CorpseOnlyWithSkill),
                range: prefs.get(PrefId::Eden(EdenPref::CorpseRange)),
            },
            chat_filter: chat_filter::ChatFilterPrefs {
                self_drop_rare: on(EdenPref::ChatHideSelfDropRare),
                self_drop_common: on(EdenPref::ChatHideSelfDropCommon),
                ally_drop_rare: on(EdenPref::ChatHideAllyDropRare),
                ally_drop_common: on(EdenPref::ChatHideAllyDropCommon),
                ally_pickup_rare: on(EdenPref::ChatHideAllyPickupRare),
                ally_pickup_common: on(EdenPref::ChatHideAllyPickupCommon),
                player_pickup_rare: on(EdenPref::ChatHidePlayerPickupRare),
                player_pickup_common: on(EdenPref::ChatHidePlayerPickupCommon),
                guild_announcement: on(EdenPref::ChatHideGuildAnnouncement),
                hoh: on(EdenPref::ChatHideHoh),
                favor: on(EdenPref::ChatHideFavor),
                playing_for: on(EdenPref::ChatHidePlayingFor),
                title: on(EdenPref::ChatHideTitle),
                faction: on(EdenPref::ChatHideFaction),
                item_cannot_be_used: on(EdenPref::ChatHideItemCannotBeUsed),
                invalid_target: on(EdenPref::ChatHideInvalidTarget),
                inventory_full: on(EdenPref::ChatHideInventoryFull),
                opening_chests: on(EdenPref::ChatHideOpeningChests),
                already_identified: on(EdenPref::ChatHideAlreadyIdentified),
                not_enough_energy: on(EdenPref::ChatHideNotEnoughEnergy),
                skill_points: on(EdenPref::ChatHideSkillPoints),
                pvp: on(EdenPref::ChatHidePvp),
                nine_rings: on(EdenPref::ChatHideNineRings),
                lunars: on(EdenPref::ChatHideLunars),
                challenge: on(EdenPref::ChatHideChallenge),
                no_one_hears: on(EdenPref::ChatHideNoOneHears),
                away: on(EdenPref::ChatHideAway),
                salvage: on(EdenPref::ChatHideSalvage),
                ashes: on(EdenPref::ChatHideAshes),
                targeting_mine: on(EdenPref::ChatHideTargetingMine),
                targeting_others: on(EdenPref::ChatHideTargetingOthers),
            },
            drops: drops::DropPrefs {
                tracking: on(EdenPref::DropTracking),
                window: on(EdenPref::DropTrackerWindow),
                icon_size: prefs.get(PrefId::Eden(EdenPref::DropTrackerIconSize)),
            },
            hide_names: hide_names::HidePrefs {
                enabled: on(EdenPref::HideNames),
                rename_friends: on(EdenPref::HideNamesFriends),
                rename_others: on(EdenPref::HideNamesOthers),
                rename_self: on(EdenPref::HideNamesSelf),
            },
            storage: storage_move::StoragePrefs {
                ctrl_click: on(EdenPref::StorageCtrlClick),
                to_current_pane: on(EdenPref::StorageToCurrentPane),
                materials_to_current_pane: on(EdenPref::StorageMaterialsToCurrentPane),
                identify_all_on_ctrl_click: on(EdenPref::IdentifyAllCtrlClick),
                salvage_all_on_ctrl_click: on(EdenPref::SalvageAllCtrlClick),
                trade_on_double_click: on(EdenPref::TradeOnDoubleClick),
                trade_on_alt_click: on(EdenPref::TradeOnAltClick),
            },
            lazy_chest_looting: on(EdenPref::LazyChestLooting),
            builds_window: on(EdenPref::BuildsWindow),
            hero_builds_window: on(EdenPref::HeroBuildsWindow),
            special_npcs: on(EdenPref::PartySpecialNpcs),
            party_names: party_names::PartyNamePrefs {
                player_numbers: on(EdenPref::PartyPlayerNumbers),
                elite_summons: on(EdenPref::PartyEliteSummons),
                remove_dead_imperials: on(EdenPref::PartyRemoveDeadImperials),
            },
            block_inactive_channels: on(EdenPref::ChatBlockInactiveChannels),
            show_salvage_info: on(EdenPref::ShowSalvageInfo),
            show_account_inventory: on(EdenPref::ShowAccountInventory),
            invites: social::InvitePrefs {
                invites: on(EdenPref::AutoAcceptInvites),
                join_requests: on(EdenPref::AutoAcceptJoinRequests),
                friends: on(EdenPref::AutoAcceptFriends),
                guild: on(EdenPref::AutoAcceptGuild),
                alliance: on(EdenPref::AutoAcceptAlliance),
            },
            away: social::AwayPrefs {
                away: on(EdenPref::AutoSetAway),
                delay_minutes: prefs.get(PrefId::Eden(EdenPref::AutoSetAwayDelay)),
                online: on(EdenPref::AutoSetOnline),
            },
            remember_online_status: on(EdenPref::RememberOnlineStatus),
            tick_is_toggle: on(EdenPref::TickIsToggle),
            skip_gold_sell_confirm: on(EdenPref::SkipGoldSellConfirm),
            clear_chat_on_hide: on(EdenPref::ClearChatOnHide),
            redirects: chat_redirect::RedirectPrefs {
                npc_bubbles_as_chat: on(EdenPref::NpcBubblesAsChat),
                npc_dialog_to_emote: on(EdenPref::NpcDialogToEmote),
                whisper_echo_to_whisper: on(EdenPref::WhisperEchoToWhisper),
            },
            focus: attention::FocusPrefs {
                launch: on(EdenPref::FocusLaunch),
                zoning: on(EdenPref::FocusZoning),
                trade: on(EdenPref::FocusTrade),
            },
            server_info: on(EdenPref::ServerInfoWidget),
        };
        // GWToolbox's optional modules that are off do nothing.
        if !on(EdenPref::ChatFilterModule) {
            out.chat_filter = chat_filter::ChatFilterPrefs::NONE;
            out.block_inactive_channels = false;
        }
        if !on(EdenPref::ItemFilterModule) {
            out.drops.tracking = false;
        }
        if !on(EdenPref::ItemTooltipModule) {
            out.show_salvage_info = false;
            out.show_account_inventory = false;
            out.hide_item_desc_explorable = false;
            out.hide_item_desc_outpost = false;
        }
        if !on(EdenPref::PartyWindowModule) {
            out.special_npcs = false;
            out.party_names.player_numbers = false;
            out.party_names.elite_summons = false;
            out.party_names.remove_dead_imperials = false;
        }
        out
    }

    /// GWToolbox's `hide_known_skills` (`GameSettings.cpp` 156–163): every
    /// skill-list row whose flags carry a known bit (`& 0x3`) is blocked.
    #[must_use]
    pub const fn hides_skill_row(&self, flags: u32) -> bool {
        self.hide_known_skills && flags & KNOWN_SKILL_FLAGS != 0
    }

    /// `ItemTooltipModule::OnGetItemDescription` (`ItemTooltipModule.cpp`
    /// 343–351): an item's description is dropped in an outpost or an
    /// explorable area as its switch says, unless Alt is held; `None` while
    /// loading.
    #[must_use]
    pub const fn hides_item_description(&self, outpost: Option<bool>, alt_held: bool) -> bool {
        let hide = match outpost {
            Some(true) => self.hide_item_desc_outpost,
            Some(false) => self.hide_item_desc_explorable,
            None => false,
        };
        hide && !alt_held
    }

    /// GWToolbox's `OnSetFrameSkillDescription` (`GameSettings.cpp` 377–378):
    /// a skill tip's description is blanked in an outpost or an explorable
    /// area as its switch says, unless Alt is held (`GetKeyState(VK_MENU)`).
    /// `outpost`: `None` while loading (neither switch applies).
    #[must_use]
    pub const fn hides_skill_description(&self, outpost: Option<bool>, alt_held: bool) -> bool {
        let hide = match outpost {
            Some(true) => self.hide_skill_desc_outpost,
            Some(false) => self.hide_skill_desc_explorable,
            None => false,
        };
        hide && !alt_held
    }
}
