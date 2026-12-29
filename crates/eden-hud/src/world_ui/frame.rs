//! One world frame of the UI on the drawn agents and camera: the named
//! stages in their fixed order (the name tags' own stages are
//! `name_tags`'s).

use eden_client::agent_text::filter::{nearby_mask, show_names_mask};
use eden_client::inventory::naming::{ItemTables, NoTables};
use eden_client::qol::party_names;
use eden_client::skillbar::SkillId;
use eden_client::ui_strings::{StringService, WireText};
use eden_ui::game::{Resources, Tree, work};

use super::{TagAgent, TagView, VIEWER_MAP, VIEWER_MISSION_FLAGS, WorldUi};
use eden_feeds::chat_feed::Sinks;

/// A player's bar name as last built: its source name, its number, whether
/// numbers were on, and the result ([`party_names::bar_name`]).
pub(super) type BarNameMemo = (WireText, u32, bool, Option<WireText>);

/// Past this many remembered bar names (agents that left included) the memo
/// starts again.
const BAR_NAMES_CAP: usize = 1024;

/// [`party_names::bar_name`] for `(agent, player)`; a player's numbered name
/// (a fresh `WireText` each call) is built again only when its source name,
/// its number or the switch changed. A non-player (the
/// summon elites, which read the skill table) is not remembered.
pub(super) fn bar_name_cached(
    memo: &mut std::collections::HashMap<u32, BarNameMemo>,
    (agent, player): (u32, Option<u32>),
    (prefs, numbers_here): (party_names::PartyNamePrefs, bool),
    name: &WireText,
    skill_name_id: impl FnOnce(u32) -> Option<u32>,
) -> Option<WireText> {
    let Some(number) = player else {
        return party_names::bar_name(prefs, numbers_here, None, name, skill_name_id);
    };
    let on = prefs.player_numbers && numbers_here;
    if let Some((source, was, was_on, bar)) = memo.get(&agent)
        && *was == number
        && *was_on == on
        && source == name
    {
        return bar.clone();
    }
    let bar = party_names::bar_name(prefs, numbers_here, player, name, skill_name_id);
    memo.insert(agent, (name.clone(), number, on, bar.clone()));
    bar
}

impl WorldUi {
    /// One world frame of the UI on the drawn agents and camera: the named
    /// stages below, called in this fixed order (each stage's doc says what
    /// it reads from the earlier ones). The values read once at its start
    /// (map, observer, name masks, selection, controlled agent) are passed
    /// to the stages that use them. `None` (no agents, or no camera yet):
    /// every tag goes.
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        view: Option<&TagView>,
    ) {
        let map = self.name_context.map.unwrap_or(VIEWER_MAP);
        let observer = self.observer();
        let show = show_names_mask(self.filter.game_flags(), map, observer);
        let near = nearby_mask(self.filter.prefs(), map, VIEWER_MISSION_FLAGS, observer);
        let agents = view.map_or(&[][..], |v| v.agents.as_slice());
        self.selected = agents.iter().find(|a| a.selected).map(|a| a.id);
        let controlled = self.party_host.controlled();
        self.stage_party_names(tree, service, agents, controlled);
        work::part("party names");
        self.stage_party_windows(tree, res, service);
        work::part("party and template windows");
        let controlled = self.party_host.controlled();
        self.stage_item_windows(tree, res, service, agents, observer, controlled);
        work::part("item windows");
        self.stage_chat_commands(tree, res, service);
        work::part("chat commands");
        self.stage_trade_and_cinematic(tree, res, service, agents);
        work::part("trade and cinematic");
        self.name_tags(tree, res, service, view, map, show, near, controlled);
        work::part("name tags");
        self.stage_tag_lists(tree, res, service, view);
        work::part("enemy and bonds lists");
        self.stage_titles_and_account(tree, res, service, view, controlled);
        work::part("titles and account");
        self.stage_floats(tree, res, service, view);
        work::part("floaters");
        self.place_tags(tree, res, view, agents);
        work::part("placing the name tags");
        // The bubbles over the placed tags.
        self.bubbles_frame(tree, res, service, agents);
        work::part("speech bubbles");
        // GWToolbox's "Save Location Data" (`hud::toolbox_settings`).
        self.toolbox_location_log_frame(res, view);
        // The playstyle warnings' campaign names.
        self.playstyle_names_frame(res);
        // The playbook editor's skill picker's names.
        self.playbook_names_frame(service);
    }

    /// Frame stage 5, the trade window and the cinematic: releases the
    /// closed trade windows' and prompts' wires, the cinematic's subtitles
    /// and skip button, the trade window's partner name. Reads the drawn
    /// agents; runs after the item and chat stages, which may close a trade
    /// window or prompt this frame.
    fn stage_trade_and_cinematic(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        agents: &[TagAgent],
    ) {
        self.inventory_host.release_wires(service);
        // The cinematic's subtitles and skip button (`cinematic`).
        self.cinematic.strings(service);
        self.cinematic.measure(tree, res);
        let partner = self
            .inventory_host
            .trade_partner()
            .and_then(|player| self.party_host.agent_of(player))
            .and_then(|agent| agents.iter().find(|a| a.id == agent))
            .and_then(|a| a.name.as_ref());
        if let Some(name) = partner {
            self.inventory_host.name_trade(tree, service, name);
        }
        self.inventory_host.name_offers(tree, service);
    }

    /// Frame stage 7, the tags' title lines and the Enemy Window / Bonds
    /// lists (`hud::qol`). Reads the drawn agents (`view`); runs after
    /// `name_tags`, whose tags the title lines sit under.
    fn stage_tag_lists(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        view: Option<&TagView>,
    ) {
        // The observer windows' trimmed names, before they are drawn.
        self.qol_observer_names(res.strings());
        let mut sinks = Sinks {
            service,
            strings: res.strings(),
        };
        // The tags' title lines (`hud::qol`).
        self.qol_titles(tree, &mut sinks, view);
        // The Enemy Window and the Bonds widget (`hud::qol`).
        self.qol_lists(tree, &mut sinks, view);
    }

    /// Frame stage 8, the titles and the account: the title tracker, the
    /// account inventory, the Hero window's Titles page, the account
    /// composition. Reads the drawn agents (`view`, the offline player's
    /// kind) and the controlled agent re-read after the party stages.
    fn stage_titles_and_account(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        view: Option<&TagView>,
        controlled: Option<u32>,
    ) {
        // The title tracker and the Titles page's order.
        self.title_track_frame(tree, service);
        self.title_track_fit(tree, res);
        self.hud.quests.active_fit(tree, res);
        // The account inventory's snapshot and window.
        self.account_inv_frame(tree, service);
        // The remembered dialogs left open, once the account's rows are in.
        self.reopen_remembered(tree, res);
        self.help_frame(tree, res, service);
        self.party_list_frame(tree, res, service);
        self.battle_guide_frame(tree, res, service);
        self.report_frame(tree, res, service);
        // The Hero window's Titles page follows the title book (`titles`),
        // built here only: a second per-frame build with another sex (the
        // HUD's read the offline kind, 0 live) re-made every row's wires
        // each frame, so no name, progress or tip text ever landed. The
        // sex: the offline set's player kind, else the
        // live `89` appearance's.
        let me = controlled
            .and_then(|a| self.party_host.player_of(a))
            .and_then(|p| u16::try_from(p).ok());
        let body = self.skills.hero_titles_body();
        let offline_sex = view
            .and_then(|v| {
                let own = v.own?;
                v.agents.iter().find(|a| a.id == own)?.kind.clone()
            })
            .and_then(|kind| match kind {
                eden_client::agent_model::AgentKind::Player { appearance, .. } => {
                    Some(eden_client::ui_creation::appearance_sex(appearance))
                }
                _ => None,
            });
        let sex = offline_sex.unwrap_or_else(|| u32::from(self.controlled_sex));
        let skill_host = &mut self.skill_host;
        self.titles
            .frame(tree, service, body, me, sex, || skill_host.data());
        // A row name that failed to resolve is logged once.
        self.titles.report(res.strings());
        self.skills.compose_account(service);
    }

    /// Frame stage 9, the floaters (`floats`) on the same agents and
    /// camera. Reads the `agent_types` `name_tags` filled this frame.
    fn stage_floats(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        view: Option<&TagView>,
    ) {
        // The floaters, on the same agents and camera (`floats`).
        self.floats.frame(
            tree,
            res,
            service,
            view,
            &self.agent_types,
            self.skill_host.data(),
            self.options.prefs(),
            self.party_host.controlled(),
        );
    }

    /// Frame stage 1, the party bars' and Skills window's names: every drawn
    /// agent's tag name and every session agent's name. Reads the drawn
    /// agents and the controlled agent read at the frame's start; nothing
    /// from an earlier stage.
    fn stage_party_names(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        agents: &[TagAgent],
        controlled: Option<u32>,
    ) {
        // The party bars take the same names (`eden_feeds::party_feed`), every
        // session agent's, drawn or not.
        let mut named = false;
        // GWToolbox's player numbers and summon elites
        // (`eden_client::qol::party_names::bar_name`), on the bars only.
        let switches = self.party_name_switches();
        if self.bar_names.len() > BAR_NAMES_CAP {
            self.bar_names.clear();
        }
        // The drawn agents' names are the session map's (`Live::tag_view`), so
        // the second loop skips them.
        let mut done = eden_core::ids::IdSet::new();
        for agent in agents {
            if let Some(name) = &agent.name {
                done.insert(agent.id);
                let bar = bar_name_cached(
                    &mut self.bar_names,
                    (agent.id, self.party_host.player_of(agent.id)),
                    switches,
                    name,
                    |skill| self.skill_host.table().row(SkillId(skill)).map(|r| r.name),
                );
                named |=
                    self.party_host
                        .name_agent(agent.id, bar.as_ref().unwrap_or(name), service);
                // The Skills window's caption and list title.
                self.skills.name_agent(agent.id, name, service);
            }
        }
        for (&agent, name) in self.name_context.names.iter() {
            if done.contains(&agent) {
                continue;
            }
            let bar = bar_name_cached(
                &mut self.bar_names,
                (agent, self.party_host.player_of(agent)),
                switches,
                name,
                |skill| self.skill_host.table().row(SkillId(skill)).map(|r| r.name),
            );
            named |= self
                .party_host
                .name_agent(agent, bar.as_ref().unwrap_or(name), service);
            if Some(agent) == controlled {
                self.skills.name_agent(agent, name, service);
            }
        }
        if named {
            self.party_host.refresh(tree);
        }
    }

    /// Frame stage 2, the party's windows: the gamepad's party offer and the
    /// Skills window's template dialogs and list groups. Reads the
    /// selection set at the frame's start (`self.selected`, the party offer's
    /// agent) and runs after `stage_party_names`, so the names it composes
    /// are this frame's.
    fn stage_party_windows(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        // The gamepad's party offer.
        self.party_context_frame(tree, service);
        // The template dialogs' composed strings (`skills_feed::templates`),
        // the list groups' composed names.
        self.skills.compose_templates(tree, res, service);
        self.skills.compose_groups(service);
    }

    /// Frame stage 3, the item windows: the HUD Trade button, the trade
    /// prompts, the item tips, the wiki link, the Ctrl+click prints and the
    /// item pings (one skill-table read shared by the tips and pings).
    /// Reads the drawn agents' selection, the observer flag read at the
    /// frame's start and the controlled agent re-read after the party
    /// stages; runs after `stage_party_names`, whose names the trade prompts
    /// show.
    fn stage_item_windows(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        agents: &[TagAgent],
        observer: bool,
        controlled: Option<u32>,
    ) {
        // The HUD Trade button (game control `0x7e`): shown while the
        // selection is a valid trade partner; never while observing (the HUD
        // builds no `BtnTrade` then).
        let target = agents
            .iter()
            .find(|a| a.selected && a.player && Some(a.id) != controlled)
            .map(|a| a.id)
            .filter(|_| !observer);
        self.inventory_host
            .set_trade_target(tree, self.forms.as_ref(), target);
        // The trade window names its partner (the player's coded name):
        // the partner's agent's tag name.
        self.inventory_host.name_prompts(tree, service);
        // The bag pages' header titles (the bags' coded names).
        self.inventory_host
            .name_bags(tree, self.forms.as_ref(), service);
        // The Equip Item picker's item names.
        self.qol_hotkeys_equip_names(service);
        // The weapon bar's slot tip is the same item tip, or its two-item form;
        // so is a merchant / trader row's. The descriptions look attributes
        // and skills up in the exe's tables.
        let hud_tip = self.hud.item_tip_owner(tree);
        let skills = self.skill_host.data();
        let tables: &dyn ItemTables = skills.as_ref().map_or(&NoTables, |s| s);
        self.inventory_host
            .hover_tip(tree, service, hud_tip, tables);
        // The item menu's "Guild Wars Wiki".
        self.inventory_host.wiki_frame(service, tables);
        // The item menu's "Sell Item on GWMarket": `pre` only asked while
        // an item waits.
        if self.inventory_host.market_sell_pending() {
            let pre = self.gold_pre_searing();
            let names = |a: u8| skills.as_ref().and_then(|s| s.attribute_name_id(a));
            self.inventory_host
                .market_sell_frame(service, tables, &names, pre);
        }
        // The Ctrl+click prints' names, then their sends.
        self.ctrl_prints_frame(res);
        // The blocked weapon calls' items into party chat.
        self.item_ping_frame(res, service, tables);
    }

    /// Frame stage 4, the chat commands: `/target <name>` and chat command
    /// parts 1-3. Reads no frame value; runs after the party and item
    /// stages, so the names and items they asked the string service for
    /// this frame are already asked.
    fn stage_chat_commands(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        // `/target <name>` once the names have decoded.
        self.target_search_frame(res, service);
        // Chat commands part 1 (`chat_cmds::part1`).
        self.chat_cmds_part1_frame(tree, res, service);
        // Chat commands part 2 (`chat_cmds::part2`).
        self.chat_cmds_part2_frame(res, service);
        // Chat commands part 3 (`chat_cmds::part3`).
        self.chat_cmds_part3_frame(res, service);
    }
}
