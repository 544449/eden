//! One frame of the HUD, and its presses for the world.

use std::collections::BTreeMap;

use eden_client::skillbar::SkillId;
use eden_client::target_bar::{self, TargetFacts, TargetFill, TargetKind};
use eden_client::ui_strings::{StringKey, StringService};
use eden_client::world::AgentKind;
use eden_ui::game::Tree;
use eden_ui::game::party::BarFill;
use eden_ui::game::skill_monitor::{MonitorWindow, RowView};
use eden_ui::game::target::{TargetView, TargetWindow};
use eden_world::agent_view::hud::Identity;

use super::super::{TagView, VIEWER_MAP, VIEWER_MISSION_FLAGS, WorldUi};
use super::HudHost;

/// The most caster animations kept for the agent view (Eden's bound: a view
/// that never takes them cannot grow the list).
const MAX_CAST_VIEWS: usize = 256;

/// The target bar's fill as the party bar draws it: with a status record,
/// the stat fill (its skin, and Deep Wound's 0.8 fill and cap overlay); else
/// the "unavailable" skin. The combo dot is the target's dot frame's.
pub(super) fn bar_fill(status: Option<u32>, fraction: f32) -> BarFill {
    match target_bar::fill(status, fraction) {
        TargetFill::Stat { .. } => BarFill::Stat {
            fraction,
            status: status.unwrap_or(0),
            combo: 0,
        },
        TargetFill::Unavailable => BarFill::Skin {
            skin: target_bar::SKIN_UNAVAILABLE,
            fraction: 1.0,
        },
    }
}

/// The target's facts from its identity and the party feed's record.
pub(super) fn facts(
    identity: Option<&Identity>,
    own_token: Option<u32>,
    player: bool,
    status: Option<u32>,
) -> TargetFacts {
    let kind = match identity.map(|i| i.kind) {
        Some(AgentKind::Gadget(_)) => TargetKind::Gadget,
        Some(AgentKind::Item) => TargetKind::Item,
        _ => TargetKind::Character,
    };
    let relation = identity
        .zip(own_token)
        .filter(|_| kind == TargetKind::Character)
        .map(|(i, own)| target_bar::relation(i.team_token, own, i.model_id, i.class_flags));
    TargetFacts {
        kind,
        relation,
        team_token: identity.map_or(0, |i| i.team_token),
        player,
        status,
    }
}

impl WorldUi {
    /// The caster animations raised since the last call
    /// (`eden_client::casting::CastView`), oldest first.
    pub fn take_cast_views(&mut self) -> Vec<eden_client::casting::CastView> {
        let mut views = std::mem::take(&mut self.hud.cast_views);
        // The alerts they raise (the combat state).
        self.note_alerts(&views);
        // The cinematic's character animations.
        views.extend(self.cinematic.take_casts());
        views
    }
}

impl HudHost {
    /// The windows that size or order by landed text: the quest logs (the
    /// host's and a shot page's) order their rows (`QuestLogWindow::sort`),
    /// the NPC dialog measures its body (`NpcDialog::layout`), the friend
    /// rename dialog its labels (`RenameDialog::relayout`).
    /// `forms`: the archive's forms file.
    pub fn measured_frame(
        &mut self,
        tree: &mut Tree,
        forms: Option<&eden_client::ui_forms::UiForms>,
        res: &mut eden_ui::game::Resources,
    ) {
        self.quests.sort_rows(tree, res);
        self.shot.sort(tree, forms, res);
        self.npc.layout(tree, res);
        // The clocks' buttons, under their measured digits.
        self.mission.layout(tree, res);
        self.friends.measured(tree, res);
        self.upgrade.layout(tree, res);
        self.vendor.measure(tree, res);
        // The Builds windows' buttons.
        self.builds.measure(tree, res);
        // The Hotkeys window's Add buttons.
        self.qol.hotkeys.measure(tree, res);
        // The tome's help and the capture dialog's message
        // wrap once their strings land, every frame.
        self.skill_tome.measure(tree, res);
        self.skill_capture.measure(tree, res);
        // The Day and Night window's status.
        self.day_night.measure(tree, res);
        // The Tournament window's wrapped texts.
        self.auto_tourn.measure(tree, res);
        // The Feat board's description.
        self.feat_board.measure(tree, res);
        // The Packet Logger at its size (its live frame runs in `map_view`).
        self.dev_tools.relayout(tree);
    }
}

impl WorldUi {
    /// The observer's parties HUD (`observed`): its inputs from the drawn
    /// agents — the players' team tokens, the living agents scored, the
    /// observer's camera agent (`172`) and the manual target.
    pub(super) fn observed_frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        agents: &[super::super::TagAgent],
        identities: &BTreeMap<u32, Identity>,
        manual: Option<u32>,
    ) {
        use eden_client::observed_parties::{HudInputs, ScoredAgent};
        let now_ms = self.hud.now_ms();
        let observing = self.hud.observer();
        let follow = self.hud.observer_follow().map(|(agent, _)| agent);
        let party = &self.party_host;
        self.hud.observed.frame(
            tree,
            service,
            now_ms,
            observing,
            |take| {
                let token = |id: u32| identities.get(&id).map_or(0, |i| i.team_token);
                let player_tokens: Vec<u32> = agents
                    .iter()
                    .filter(|a| a.player)
                    .map(|a| token(a.id))
                    .collect();
                let scored: Vec<ScoredAgent> = agents
                    .iter()
                    .filter(|a| {
                        identities
                            .get(&a.id)
                            .is_some_and(|i| i.kind == AgentKind::Living)
                    })
                    .map(|a| ScoredAgent {
                        agent: a.id,
                        token: token(a.id),
                        position: [a.position[0], a.position[1]],
                    })
                    .collect();
                let viewpoint = follow.and_then(|f| {
                    let a = agents.iter().find(|a| a.id == f)?;
                    Some((f, [a.position[0], a.position[1]]))
                });
                take(&HudInputs {
                    player_tokens: &player_tokens,
                    agents: &scored,
                    viewpoint,
                    manual,
                });
            },
            |id| party.party_roster(id),
        );
        // The party window's observe frame (its switch over the same
        // teams' first parties).
        let parties = self.hud.observed.team_parties();
        self.hud.observe_switch.frame(
            tree,
            service,
            self.forms.as_ref(),
            observing,
            parties,
            |id| party.party_roster(id),
        );
        // Every bar compares its agent with the manual target, the observed ones
        // too.
        self.hud.observed.set_selected(tree, manual);
        self.hud.observe_switch.set_selected(tree, manual);
        // The title's hotkey: only while the instance type is 1.
        let explorable =
            self.name_context.map == Some(eden_client::agent_text::filter::MissionMap::Explorable);
        let binds = self.binds.as_ref().filter(|_| explorable);
        let key = || {
            binds.and_then(|b| {
                eden_feeds::skills_feed::hotkey_label(
                    b,
                    eden_ui::game::party::observe::TITLE_HOTKEY_ACTION,
                )
            })
        };
        self.hud.observe_switch.set_hotkey(tree, key);
    }

    /// The upkeep monitor's clicks (`eden_feeds::effect_feed`): a single click
    /// selects the buff's target (the selection a world click makes), a
    /// double click drops the buff (`CtoS 41`), the alert is `CtoS 33` (both
    /// sent). The agent check is the targeting snapshot's (`Targeting::valid`:
    /// the agent is in the world; one frame old).
    pub fn upkeep_actions(&mut self, tree: &mut Tree) {
        use eden_client::buffs::UpkeepAction;
        use eden_client::game_order::GameOrder;
        use eden_client::inventory::ItemOrder;
        // The upkeep tip names the target as the party bars do.
        let party = &self.party_host;
        self.effect_host
            .name_upkeep_targets(tree, |agent| party.name_of(agent));
        let targeting = &self.targeting;
        let mut actions = self
            .effect_host
            .take_upkeep_actions(tree, |a| targeting.valid(a));
        // The pet and hero panels' upkeep rows are the same list class.
        actions.extend(
            self.hud
                .pet
                .take_upkeep_actions(tree, |a| targeting.valid(a)),
        );
        actions.extend(
            self.hud
                .heroes
                .take_upkeep_actions(tree, |a| targeting.valid(a)),
        );
        for action in actions {
            match action {
                UpkeepAction::SelectTarget(agent) => self.selections.push(agent.0),
                UpkeepAction::Drop(buff) => {
                    tracing::info!(buff = buff.0, "upkeep drop (CtoS 41) sent");
                    self.requests
                        .push(super::super::WorldRequest::Item(ItemOrder::CancelBuff {
                            buff_id: buff.0,
                        }));
                }
                UpkeepAction::Alert { caster, buff_id } => {
                    tracing::info!(
                        caster = caster.0,
                        buff = buff_id.0,
                        "upkeep alert (CtoS 33) sent"
                    );
                    self.requests.push(super::super::WorldRequest::game(
                        GameOrder::AlertBuffSource {
                            agent: caster.0,
                            buff: buff_id.0,
                        },
                    ));
                }
            }
        }
    }

    /// A press on the skill monitor's row of `skill`
    /// (`SkillMonitors::row_pressed`): with the alert hold, `CtoS 36
    /// OrderAlertSkillUsage {shown agent, skill}` (sent, as the other
    /// alerts); without, nothing.
    pub fn monitor_press(&mut self, skill: SkillId) {
        use eden_client::game_order::GameOrder;
        let Some((agent, skill)) = self.hud.monitors.row_pressed(skill, self.alert_held()) else {
            return;
        };
        tracing::info!(agent, skill = skill.0, "skill monitor alert (CtoS 36) sent");
        self.requests.push(super::super::WorldRequest::game(
            GameOrder::AlertSkillUsage {
                agent,
                skill: skill.0,
            },
        ));
    }

    /// [`Self::hud_frame`], then the windows placed by their measured texts
    /// once more: the frame may have opened one, or a tree in it, and it is
    /// drawn next.
    pub fn hud_pass(
        &mut self,
        tree: &mut Tree,
        res: &mut eden_ui::game::Resources,
        service: &mut StringService,
        view: Option<&TagView>,
        identities: &BTreeMap<u32, Identity>,
    ) {
        self.hud_frame(tree, service, view, identities);
        self.hud.measured_frame(tree, self.forms.as_ref(), res);
        self.guild_layout(tree, res);
    }

    /// One frame of the HUD: the casts run, the monitors follow, and the
    /// target bar projects the selection (`view`'s `selected` agent).
    #[allow(clippy::too_many_lines, reason = "one HUD frame, in order")]
    pub fn hud_frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        view: Option<&TagView>,
        identities: &BTreeMap<u32, Identity>,
    ) {
        let now = self.hud.now();
        self.hud_windows(tree, service, view);
        // The instance's henchmen (by class flag), `CmdAddHenchman`'s
        // `henchmen_agent_ids`, after the server's list.
        let henchmen = self.party_host.henchmen_with(
            identities
                .iter()
                .filter(|(_, i)| {
                    i.class_flags & eden_client::agent_text::filter::class_flag::MASK_20 != 0
                })
                .map(|(&id, i)| (id, i.primary)),
        );
        self.party_add.set_henchmen(henchmen);
        // The Titles page's `88`s (the page itself follows the book in
        // `WorldUi::name_tags`).
        self.requests.extend(
            self.titles
                .take_orders()
                .into_iter()
                .map(super::super::WorldRequest::Item),
        );
        // The targeting actions' pool (`super::super::targeting`).
        self.targeting.snapshot(
            view,
            identities,
            self.party_host.stats(),
            self.party_host.controlled(),
        );
        let rows = self.skill_host.table();
        // The cast bar takes the controlled agent's
        // warmups; `RemoveMinSkillWarmup` drops its 1.5 s minimum.
        let controlled = self.party_host.controlled();
        let no_minimum = self.options.prefs().get(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::RemoveMinSkillWarmup,
        )) != 0;
        // The controlled agent's executed skills
        // (`kAgentSkillActivated`) for the spirit timers.
        let mut own_casts = Vec::new();
        let target = view.and_then(|v| v.agents.iter().find(|a| a.selected));
        let target = target.map(|a| a.id);
        for usage in self.hud.casts.advance(now, rows) {
            // The Help window's recent skills.
            self.help.met_usage(usage, target);
            self.hud.monitors.apply(usage, now);
            self.hud.skill_history.apply(usage, now, rows);
            self.hud.warmup.apply(usage, controlled, now, no_minimum);
            if let eden_client::casting::SkillUsage::Executed { agent, skill } = usage
                && Some(agent) == controlled
            {
                own_casts.push(skill);
            }
        }
        // The shadow-step mark (`kSkillActivated`
        // of Shadow of Haste / Shadow Walk at the controlled agent's
        // position), kept while either effect is on it.
        {
            use eden_client::maps::compass::ranges::{SHADOW_OF_HASTE, SHADOW_WALK};
            if let Some([x, y, _]) = view.and_then(|v| v.viewpoint) {
                for skill in &own_casts {
                    self.shadow_step.on_cast(skill.0, [x, y]);
                }
            }
            let effect = [SHADOW_OF_HASTE, SHADOW_WALK].iter().any(|&s| {
                self.effect_host
                    .remaining(eden_client::skill::SkillId(s))
                    .is_some()
            });
            self.shadow_step.keep(effect);
            // The Recall line lasts while
            // Recall is on the player and its target is in sight
            // (`DrawRecallLine`'s resets).
            let recall = self
                .effect_host
                .remaining(eden_client::skill::SkillId(
                    eden_client::maps::compass::shadow_step::RECALL,
                ))
                .is_some();
            let target = self.shadow_step.recall.target();
            let seen = view.is_some_and(|v| v.agents.iter().any(|a| Some(a.id) == target));
            self.shadow_step.recall.keep(recall && seen);
        }
        // GWToolbox's "Track nearby spirit timers":
        // the allied living spirits (`Include_SpiritPet |
        // Exclude_DeadSpiritPet`) by their name id, each timed by its
        // skill's duration at the player's attribute level (Vampirism: its
        // title rank).
        {
            use eden_client::agent_text::filter::{Relation, status};
            let on = self.options.prefs().get(eden_client::options::PrefId::Eden(
                eden_client::options::EdenPref::EffectTrackSpirits,
            )) != 0;
            let spirits: Vec<(u32, u32)> = view
                .filter(|_| on)
                .map_or(&[][..], |v| v.agents.as_slice())
                .iter()
                .filter(|a| {
                    self.agent_types.get(&a.id).is_some_and(|t| {
                        t.living
                            && t.ty.relation == Some(Relation::SpiritPet)
                            && t.ty.status & status::DEAD == 0
                    })
                })
                .filter_map(|a| {
                    let id = eden_client::spirit_track::name_id_of(a.name.as_ref()?)?;
                    eden_client::spirit_track::skill_of(id).map(|_| (a.id, id))
                })
                .collect();
            let table = eden_feeds::skill_feed::exe_table();
            let skills = &self.skills;
            let book = self.titles.book();
            let duration = |skill: eden_client::skill::SkillId| {
                let Some(record) = table.as_ref().and_then(|t| t.get(skill)) else {
                    return eden_client::spirit_track::FALLBACK_SECONDS;
                };
                let level = if skill == eden_client::spirit_track::VAMPIRISM {
                    book.track(u32::from(record.title))
                        .and_then(|(inv, _)| book.tier(inv.tier))
                        .map_or(0, |(rank, _)| rank)
                } else {
                    controlled
                        .and_then(|c| skills.attribute_level(c, record.attribute))
                        .unwrap_or(0)
                };
                eden_client::spirit_track::duration(
                    skill,
                    record.param3.at_rank0,
                    record.param3.at_rank15,
                    level,
                    record.const_effect,
                )
            };
            self.effect_host
                .spirits(tree, rows, on, &own_casts, &spirits, duration);
        }
        self.hud.warmup.advance(now);
        // The same steps' caster animations, for the agent view
        // (`eden_world::agent_view::effects::cast`).
        let views = self.hud.casts.take_views();
        self.hud.cast_views.extend(views);
        // The alert's other setters.
        let alerts = self.hud.casts.take_alerts();
        self.note_alert_agents(&alerts);
        let over = self.hud.cast_views.len().saturating_sub(MAX_CAST_VIEWS);
        self.hud.cast_views.drain(..over);
        let agents = view.map_or(&[][..], |v| v.agents.as_slice());
        if !agents.is_empty() {
            self.hud
                .monitors
                .retain(|a| agents.iter().any(|t| t.id == a));
        }
        let selected = agents.iter().find(|a| a.selected);
        self.observed_frame(tree, service, agents, identities, selected.map(|t| t.id));
        // The party bars' selected ring and gold name; the party signal
        // follows the instance type.
        let selected_class = selected
            .and_then(|t| identities.get(&t.id))
            .map_or(0, |i| i.class_flags);
        self.party_host
            .set_selected(tree, selected.map(|t| t.id), selected_class);
        self.party_host
            .set_instance_map(tree, self.name_context.map);
        // GWToolbox's party sort (`party_feed::sort`), a Party Window module
        // switch.
        let party_sort = {
            use eden_client::options::{EdenPref, PrefId};
            let get = |p| self.options.prefs().get(PrefId::Eden(p));
            get(EdenPref::PartySort) != 0 && get(EdenPref::PartyWindowModule) != 0
        };
        // The rules, the Options list's.
        let rules = eden_client::party::sort::rules_from_rows(
            self.options
                .lists()
                .get(eden_client::qol::lists::ListId::PartySort),
        );
        self.party_host.set_sort(tree, party_sort, rules);
        let own_token = self
            .party_host
            .controlled()
            .and_then(|c| identities.get(&c))
            .map(|i| i.team_token);
        let target = selected.map(|t| {
            let record = self.party_host.stats().get(t.id);
            let status = record.map(|h| h.status);
            let f = facts(identities.get(&t.id), own_token, t.player, status);
            (
                t.id,
                f,
                record.map_or(1.0, eden_client::agent_stats::AgentHealth::fraction),
            )
        });
        // A dead target drops unless it is an ally.
        if let Some((agent, f, _)) = target
            && f.status.is_some_and(|s| s & target_bar::status::DEAD != 0)
            && target_bar::clears_on_death(f.relation)
            && f.relation.is_some()
            && !self.hud.deselect.contains(&agent)
        {
            self.hud.deselect.push(agent);
        }
        self.hud.monitors.shown = target.map(|(a, ..)| a);
        // GWToolbox's Health and Distance widgets (`qol`).
        let qol_target = target.map(|(agent, _, fraction)| {
            let max = self.party_host.stats().get(agent).map_or(0, |h| h.max);
            (agent, fraction, max)
        });
        self.qol_frame(tree, service, view, qol_target);
        let view = target.map(|(agent, f, fraction)| {
            let character = f.kind == TargetKind::Character;
            TargetView {
                agent,
                backdrop: target_bar::backdrop(&f, VIEWER_MAP, VIEWER_MISSION_FLAGS),
                fill: bar_fill(f.status, fraction),
                tag: character.then(|| self.party_host.tag_of(agent)).flatten(),
                name: self.party_host.name_of(agent).unwrap_or(StringKey::Id(0)),
                dots: character.then(|| {
                    let combo = self.skill_host.combo_state(agent);
                    target_bar::dots(f.status.unwrap_or(0), combo)
                }),
                dead: f.status.is_some_and(|s| s & target_bar::status::DEAD != 0),
            }
        });
        // Observer mode keeps its own rows for the target, the
        // skill monitor and the cast bar.
        let observing = self.observer();
        let hud = &mut self.hud;
        match (view, hud.target.as_ref()) {
            (Some(v), Some(w)) => {
                // Instant in Eden only: the client pulses the bar on a new agent
                // while shown; Eden switches at full opacity
                // (`TargetWindow::update` drops the old agent's labels).
                hud.target_agent = Some(v.agent);
                w.update(tree, &v);
            }
            (Some(v), None) => {
                // The first show snaps.
                hud.target_agent = Some(v.agent);
                let w = TargetWindow::open(tree, &v);
                if observing {
                    tree.set_hud_key(w.window, eden_ui::game::layout::hud::observer::TARGET);
                }
                hud.target = Some(w);
            }
            (None, _) => {
                hud.target_agent = None;
                if let Some(w) = hud.target.take() {
                    w.close(tree);
                }
            }
        }
        let rows = self.skill_host.table();
        let shown: Vec<RowView> = self
            .hud
            .monitors
            .shown_rows(now)
            .iter()
            .map(|e| RowView::of(e, now, rows))
            .collect();
        match (shown.is_empty(), self.hud.monitor.as_ref()) {
            (false, Some(m)) => m.sync(tree, &shown),
            (false, None) => {
                let m = MonitorWindow::open(tree);
                if observing {
                    tree.set_hud_key(m.frame, eden_ui::game::layout::hud::observer::SKILL_MONITOR);
                }
                m.sync(tree, &shown);
                self.hud.monitor = Some(m);
            }
            (true, _) => {
                if let Some(m) = self.hud.monitor.take() {
                    m.close(tree);
                }
            }
        }
        // The cast bar, its rows at the window's fades.
        let warmup: Vec<RowView> = self
            .hud
            .warmup
            .rows(now)
            .iter()
            .map(|(e, alpha)| RowView {
                alpha: *alpha,
                ..RowView::of(e, now, rows)
            })
            .collect();
        match (warmup.is_empty(), self.hud.warmup_window.as_ref()) {
            (false, Some(w)) => w.sync(tree, &warmup),
            (false, None) => {
                let w = eden_ui::game::skill_warmup::WarmupWindow::open(tree);
                if observing {
                    tree.set_hud_key(w.frame, eden_ui::game::layout::hud::observer::SKILL_WARMUP);
                }
                w.sync(tree, &warmup);
                self.hud.warmup_window = Some(w);
            }
            (true, _) => {
                if let Some(w) = self.hud.warmup_window.take() {
                    w.close(tree);
                }
            }
        }
        // The damage monitor; its rows hold while the player lies dead.
        let dead = !observing
            && self.party_host.controlled().is_some_and(|own| {
                self.party_host
                    .stats()
                    .get(own)
                    .is_some_and(|h| h.status & target_bar::status::DEAD != 0)
            });
        self.hud.damage.frame(tree, now, dead, observing, rows);
    }
}
