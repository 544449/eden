//! The world and its interface drawn into the window.

use eden_ui::game::work;

use super::MapView;

/// The frame's UI for the renderer: the textures owed (`pending`, then the
/// game layer's, then egui's) and the meshes, the game layer under egui's
/// panels as the game window draws them.
///
/// `epaint_adapter`'s Trap 1: `TexturesDelta` debug-asserts
/// emptiness on drop, so the delta is MOVED out of `output` and consumed by
/// the adapter. A borrow would leave `output` holding a full delta and panic
/// when it drops.
pub(super) fn ui_draw(
    ctx: &egui::Context,
    output: &mut egui::FullOutput,
    (gw, layers): (
        Option<&eden_ui::game::GameFrame>,
        &mut crate::epaint_adapter::LayerMeshes,
    ),
    pending: crate::epaint_adapter::UiTextures,
) -> (
    crate::epaint_adapter::UiTextures,
    crate::epaint_adapter::UiFrame,
) {
    use crate::epaint_adapter::{UiFrame, UiTextures};
    let mut textures = pending;
    if let Some(gw) = gw {
        textures.append(UiTextures::from_game_ui(gw));
    }
    textures.append(UiTextures::from_delta(std::mem::take(
        &mut output.textures_delta,
    )));
    let ppp = output.pixels_per_point;
    let primitives = ctx.tessellate(std::mem::take(&mut output.shapes), ppp);
    let frame = match gw {
        Some(gw) => {
            let mut frame = UiFrame::from_game_ui_with(gw, layers);
            frame.append(UiFrame::from_primitives(&primitives, ppp));
            frame
        }
        None => UiFrame::from_primitives(&primitives, ppp),
    };
    (textures, frame)
}

/// A server paint on a map prop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PropPaint {
    /// `271 PropColor`: the colour id (`0` reverts).
    Colour { tag: u16, colour: u8 },
    /// `272 PropTeam`: the team's colour id, `None` for team `0`; a guild
    /// party's cape (the party tabard).
    Team {
        tag: u16,
        colour: Option<u8>,
        tabard: Option<eden_client::tabard::GuildTabard>,
    },
}

/// `m`'s prop paint, if it is a `271` or a `272`; a `272`'s team
/// resolves through `team_colour` (the tabard callback: the team's first
/// party's colour, `0` while the table has none).
pub(super) fn prop_paint(
    m: &eden_link::game::MapMessage,
    team_party: &dyn Fn(u32) -> Option<(u32, Option<eden_client::tabard::GuildTabard>)>,
) -> Option<PropPaint> {
    match *m {
        eden_link::game::MapMessage::PropColor { tag, color } => {
            Some(PropPaint::Colour { tag, colour: color })
        }
        eden_link::game::MapMessage::PropTeam { tag, team } => {
            let party = (team != 0).then(|| team_party(team)).flatten();
            Some(PropPaint::Team {
                tag,
                colour: (team != 0).then(|| {
                    party.map_or(0, |(colour, _)| u8::try_from(colour).unwrap_or(u8::MAX))
                }),
                tabard: party.and_then(|(_, tabard)| tabard),
            })
        }
        _ => None,
    }
}

impl MapView {
    /// The game-UI Armory's frame (`crate::armory_host`, OURS): the main
    /// window's switches, the controlled character and its drawn kind into the
    /// window, and the previews it asked for run on the session's world.
    /// Nothing is sent.
    pub(super) fn armory_frame(&mut self) {
        use crate::armory_host::ArmoryRequest;
        use crate::ui_flow::session_world::SessionWorld;
        // The main window's Armory button
        // (`EdenPref::ArmoryWindow`).
        let mut armory = self.armory_switch;
        self.world_ui(|ui, tree, res| {
            use eden_client::options::EdenPref;
            let want = ui.follow_switch(EdenPref::ArmoryWindow, &mut armory, ui.armory_open());
            if want != ui.armory_open() {
                ui.toggle_armory(tree, res);
            }
        });
        self.armory_switch = armory;
        let subject = self
            .session_world
            .as_ref()
            .and_then(SessionWorld::armory_view);
        let agent = self.world_ui(|ui, _, _| ui.armory_agent()).flatten();
        let key = agent.and_then(|agent| {
            self.session_world
                .as_ref()
                .and_then(|world| world.agent_key(agent))
        });
        let links = agent
            .and_then(|agent| {
                self.session_world
                    .as_ref()
                    .map(|world| world.agent_links(agent))
            })
            .unwrap_or_default();
        let requests = self
            .world_ui(|ui, tree, _| ui.armory_frame(tree, subject, (key, links)))
            .unwrap_or_default();
        let Some(world) = self.session_world.as_ref() else {
            return;
        };
        for request in requests {
            match request {
                ArmoryRequest::Apply(data) => {
                    world.armory_apply(data);
                }
                ArmoryRequest::Clear(slot) => world.armory_clear(slot),
                ArmoryRequest::Reset => world.armory_reset(),
                ArmoryRequest::Restyle(change) => {
                    world.armory_restyle(change);
                }
            }
        }
    }

    /// One prop paint onto the map's props now, when the drawn
    /// map is the session's and the scene is up; else kept for the next
    /// bind (`PropClock::server_colour` / `server_team`).
    pub(super) fn paint_prop(&mut self, paint: PropPaint) {
        let foreign = self.foreign_map();
        let scene = self
            .renderer
            .as_mut()
            .and_then(eden_render::WindowUi::scene);
        let props = self
            .content
            .as_ref()
            .filter(|_| !foreign)
            .map(|content| &*content.props);
        let target = props.zip(scene);
        match paint {
            PropPaint::Colour { tag, colour } => {
                self.clock.props.server_colour(tag, colour, target);
            }
            // A guild party's emblem, rendered for the blit-2 copy.
            PropPaint::Team {
                tag,
                colour,
                tabard,
            } => {
                let emblem = colour.zip(tabard).and_then(|(colour, tabard)| {
                    let key = eden_client::tabard::TeamTabard {
                        colour: u32::from(colour),
                        tabard: Some(tabard),
                    }
                    .ui_key(0);
                    let image = self
                        .loaders
                        .loader
                        .team_emblem(u32::from(colour), &tabard)?;
                    Some((key, std::sync::Arc::new(image)))
                });
                let paint = colour.map(|colour| crate::prop_clock::TeamPaint { colour, emblem });
                self.clock
                    .props
                    .server_team_paint(tag, paint.as_ref(), target);
            }
        }
    }

    /// The game layer's draw half: the name tags (`WorldUi::name_tags`) for
    /// this frame's agents, as they moved, through the camera they were
    /// drawn with; then the layer's draw list.
    #[allow(clippy::too_many_lines, reason = "one world frame, step by step")]
    pub(super) fn world_draw(&mut self) -> Option<eden_ui::game::GameFrame> {
        let mut view = crate::agent_view::selection::tag_view(self.content.as_ref());
        // One records map for the tags and the HUD.
        let identities =
            std::rc::Rc::new(crate::agent_view::hud::identities(self.content.as_ref()));
        let agent_clicks = crate::agent_view::selection::take_agent_clicks(self.content.as_ref());
        // The interaction-dialog close's input.
        let world_input = crate::agent_view::input::take_world_input(self.content.as_ref());
        self.maps_hud.foreign_map = self.foreign_map();
        // GWToolbox's `hide_captured_elites` reads the
        // character's learnt skills, only while it is on.
        let elites = self.maps_hud.prefs.elites;
        if elites.show && elites.hide_captured {
            let learned = self.world_ui(|ui, _, _| ui.player_learned()).flatten();
            self.maps_hud.set_learned_skills(learned);
        }
        // `HaveHos` for the mission map's rings.
        if self.maps_hud.prefs.mission_ranges || self.maps_hud.prefs.compass_ranges {
            let bar = self
                .world_ui(|ui, _, _| ui.player_bar_skills())
                .unwrap_or_default();
            self.maps_hud.have_hos = eden_client::maps::compass::ranges::have_hos(&bar);
        }
        // The mission map's title hotkey, `[U]`.
        self.maps_hud
            .set_mission_hotkey(crate::skills_feed::hotkey_label(
                &self.binds,
                crate::maps_hud::mission::OPEN_MISSION_MAP.0,
            ));
        // The quest path's planner feed (`maps_hud::quest_route`): the map's
        // navmesh and prop tags, loaded only when the mod is on and the map new.
        // The planner reads maps not visited this session (once).
        if !self.path_source_set {
            self.path_source_set = true;
            let loaders = std::sync::Arc::clone(&self.loaders);
            self.maps_hud
                .set_path_source(eden_pathing::milepath::service::PathSource(
                    std::sync::Arc::new(move |file| {
                        let (map, rect) = loaders.loader.path_map_and_rect(file).ok()?;
                        Some((map, rect?))
                    }),
                ));
        }
        let loader = &self.loaders.loader;
        // The Cartographer's map and asset chain.
        self.maps_hud
            .set_carto_map(self.content.as_ref().map(|c| c.file_id), || {
                loader.asset_source()
            });
        // The pathing map's overlay (`maps_hud::pathing`) and the Vanquish
        // overlay's grid (`maps_hud::vanquish`), while a row is on.
        self.maps_hud
            .set_pathing_map(self.content.as_ref().map(|c| c.file_id), || {
                loader.asset_source()
            });
        self.maps_hud
            .set_map_file(self.content.as_ref().map(|c| c.file_id), |id| {
                Some((loader.path_map(id).ok()?, loader.prop_tags(id)))
            });
        work::part("the maps' sources");
        let overlay = self.overlay.as_mut()?;
        let maps = &mut self.maps_hud;
        let orders = &mut self.world_orders;
        let map_rect = crate::agent_view::api::map_rect(self.content.as_ref());
        let content = self.content.as_ref();
        let names = crate::agent_view::hud::session_names(content);
        // GWToolbox's timers' clock (`world_ui::hud::timers`).
        let timer_clock = self
            .session_world
            .as_ref()
            .and_then(crate::ui_flow::session_world::SessionWorld::timer_clock);
        // The Vanquish overlay's label reads the `252` counts.
        maps.vanquish_status = timer_clock.map_or((0, 0), |c| c.vanquish);
        // The engine, for the blocked sounds.
        let audio = self.audio.as_ref();
        // The class records "Add current target" reads.
        let session_world = self.session_world.as_ref();
        overlay.with_content_strings(|ui: &mut crate::world_ui::WorldUi, tree, res, service| {
            if let Some(v) = view.as_mut() {
                ui.name_ground_items(v, &identities);
            }
            // The armed agents (Agent Appearance).
            ui.set_armed(
                session_world
                    .map_or_default(crate::ui_flow::session_world::SessionWorld::armed_agents),
            );
            // The session's half of the tags: the instance type, the
            // records (the relation), every agent's name.
            ui.set_name_context(crate::world_ui::NameContext {
                map: maps.instance_map(),
                identities: std::rc::Rc::clone(&identities),
                own: ui
                    .controlled_agent()
                    .and_then(|own| crate::agent_view::hud::session_identity(content, own)),
                names,
            });
            // The bangs' quest bit.
            ui.set_quest_npcs(crate::agent_view::selection::quest_npcs(content));
            work::part("the agents' data");
            ui.frame(tree, res, service, view.as_ref());
            // The client's network status light.
            ui.qol_net_status_frame(tree, timer_clock.map(|c| c.ping));
            // The Timer and Latency widgets.
            // The Vanquish overlay's located foes for the widget's line.
            ui.set_vanquish_located(maps.vanquish_located());
            ui.set_hard_mode_task(maps.hard_mode_task());
            ui.timers_frame(tree, service, timer_clock);
            // The tags' typing: the compass dots and the selection rings'
            // consider colours (next frame's rings) read the same.
            maps.agent_types.clone_from(ui.agent_types());
            let own_dead =
                eden_client::char_bar::TYPE_OWN_CHARACTER | eden_client::char_bar::TYPE_DEAD;
            crate::agent_view::selection::set_agent_looks(
                content,
                maps.instance_map(),
                ui.agent_types()
                    .iter()
                    .map(|(&id, t)| {
                        let look = crate::agent_view::selection::AgentLook {
                            consider: t.consider,
                            name_flags: t.word,
                            type_bits: t.ty.status & own_dead,
                            health: t.health,
                            living: t.living,
                            // The click's pick-type test.
                            refused: !eden_client::qol::select_guard::selectable(
                                ui.observer(),
                                &t.ty,
                                t.object,
                            ),
                        };
                        (id, look)
                    })
                    .collect(),
                eden_client::char_bar::BarSize::of(ui.option_prefs()),
            );
            maps.rotation_locked = ui
                .option_prefs()
                .flag(eden_client::options::flag::LOCK_COMPASS);
            maps.prefs = crate::maps_hud::prefs::MapPrefs::of(ui.option_prefs());
            // The map window's open state is its row's visible bit.
            maps.prefs.mission_open = ui.map_window_due(tree);
            // The active AoE effects' circles.
            maps.aoe = ui.aoe_circles();
            // The hovered skill, for its rings.
            maps.ring_skill = ui.ring_skill(tree);
            // The active AoE effects, for their discs.
            maps.danger = ui.danger_effects();
            // The name rules' list.
            maps.loot_beacons.set_rows(ui.loot_rows());
            // …and the trader-price switches of their gold-value rule.
            maps.loot_prices = eden_client::qol::trader_quotes::PriceSwitches::from_prefs(
                ui.option_prefs(),
                ui.qol_melandrus_accord(),
            );
            // The user's range circles.
            maps.user_circles = ui.range_circles();
            // The playbooks' drawings.
            maps.playbook = ui.playbook_drawings();
            // The shadow-step mark.
            maps.shadow_mark = ui.shadow_step_mark();
            // The Recall target.
            maps.recall_target = ui.recall_target();
            // The modifiers a compass press reads.
            maps.click_mods = ui.compass_mods();
            maps.observing = ui.observer();
            maps.observed = ui.observer_follow().map(|(agent, _)| agent);
            // The world map's buttons: presses the world UI left unclaimed.
            for n in ui.take_unclaimed() {
                maps.notify(n);
            }
            // The quest QOL hand-offs: the quest log's double clicks
            // to the maps' travel, the world map's "Set active quest" back.
            maps.quest_log_travels(ui.take_quest_travels());
            if let Some((quest, by_hand)) = ui.take_quest_picked() {
                maps.quest_chosen(quest, by_hand);
            }
            work::part("timers and the maps' data");
            maps.frame(tree, res, service, view.as_ref(), map_rect);
            work::part("compass and maps");
            // F10: the quest path's ribbon on the ground, into the agent view.
            let pick = crate::agent_view::api::map_pick(content);
            let fed = maps.feed_ribbon(pick, view.as_ref(), tree.scale().device[1]);
            crate::agent_view::selection::set_quest_ribbon(content, &fed.line, fed.occludes);
            crate::agent_view::selection::set_ground_rings(content, &fed.rings);
            // The drops' beams and rings, into the agent view.
            let drops = || crate::agent_view::api::loot_drops(content);
            let (beams, rings) = maps.feed_loot(drops, pick, view.as_ref(), res, service);
            crate::agent_view::api::set_loot_beacons(content, beams, rings);
            work::part("quest path and drops");
            for quest in maps.take_quest_selects() {
                ui.select_quest(quest);
            }
            // The observer mission map's dot presses.
            for (flags, agent) in maps.take_dot_picks() {
                ui.map_dot_pick(flags, agent);
            }
            // The opaque map stops the game keys.
            ui.set_world_map_opaque(maps.world_map_opaque());
            // `/tp gh` and `/tp stop` to the maps.
            let tp = ui.take_tp_maps();
            if tp.guild_hall {
                maps.tp_guild_hall();
            }
            if tp.stop {
                maps.stop_travel_retry();
            }
            // `/custommarker` to the maps' marker.
            for arg in ui.take_custom_markers() {
                maps.custom_marker_command(arg);
            }
            // The `FlagHero` hotkeys' flags, through the
            // compass's own orders.
            for flag in ui.take_flag_hotkeys() {
                maps.flag_hotkey(&flag);
            }
            let sent_from = orders.len();
            // The maps' orders, for the shell to send (`take_world_orders`).
            orders.extend(maps.take_orders());
            ui.travels_refused(maps.take_travel_refusals());
            let travel_here = (maps.travel_here(), maps.travel_player_location());
            orders.extend(ui.travel_frame(tree, res, service, travel_here, &|m| {
                maps.travel_unlocked(m)
            }));
            work::part("travel window");
            // The Daily Quests window's clicks.
            orders.extend(ui.daily_frame(tree, service, maps.travel_here(), &|m| {
                maps.travel_unlocked(m)
            }));
            // The mission bits, and the prompt's answer.
            ui.enter_prompt_frame(tree, maps.mission_bits_here());
            work::part("daily quests and enter prompt");
            // The Completion window's record and window, the Audio Settings window.
            ui.completion_frame(tree, service, maps.completion_bits());
            // The Completion window's hero portraits.
            ui.completion_portraits(res);
            ui.completion_fit(tree, res);
            work::part("completion window");
            ui.qol_main_measure(tree, res);
            // The Game view's full-screen label.
            ui.game_label_frame(tree, res, service, maps.label_here());
            // The refillers' names from their items.
            ui.pcon_names_frame(res, service);
            ui.audio_frame(
                tree,
                audio.map(|a| -> &crate::world_ui::audio_settings::Sound { &**a }),
            );
            work::part("map label and audio settings");
            // The Playstyle Restrictions window.
            ui.playstyle_frame(tree);
            // Its skill bar rules.
            ui.playstyle_skillbars();
            work::part("playstyle rules");
            // The dialog watch and body decode.
            ui.npc_speech_frame(res, service);
            work::part("npc speech");
            // `/transmo add` and "Add current target".
            ui.qol_transmo_add_frame(tree, res, service, &|m| {
                session_world.and_then(|w| w.class_record(m))
            });
            // The Agent Appearance rows' encoded names, decoded.
            ui.qol_appearance_names(res, service);
            // The Objective Timer's month names.
            ui.timers_months(res);
            work::part("agent appearance names");
            ui.party_search_answer(maps);
            ui.party_search_frame(tree, service, maps.party_search_here());
            work::part("party search");
            // GWToolbox's dev-tool windows.
            ui.packet_logger_dialogs(service);
            ui.packet_logger_frame(tree, timer_clock.and_then(|c| c.instance_ms));
            work::part("packet logger");
            ui.string_decoder_frame(tree, service);
            ui.performance_frame(tree);
            work::part("string decoder and performance");
            ui.skill_list_frame(tree);
            work::part("skill list");
            ui.door_monitor_frame(tree);
            ui.game_prefs_frame(tree);
            work::part("door monitor and game settings");
            // GWToolbox's Trade window.
            ui.trade_window_frame(tree, service);
            ui.trade_window_measure(tree, res);
            work::part("trade window");
            // The material price viewer (OURS).
            ui.material_prices_frame(tree, service, res.strings());
            ui.material_prices_measure(tree, res);
            work::part("material prices window");
            // GWToolbox's GWMarket window.
            ui.market_window_frame(tree, service);
            work::part("market window");
            // GWToolbox's Target Info window.
            ui.target_info_frame(tree, res, service, &|agent| {
                session_world.and_then(|w| w.equipment_ids(agent))
            });
            work::part("target info window");
            // The props near the target, when asked.
            if let Some(at) = ui.info_props_from() {
                // The client's area radius (skill table; GWToolbox/GWCA use 322).
                let props = content.map_or_default(|c| c.props.instances_near(at, 312.0));
                ui.set_info_props(props);
            }
            // The Info window's agents, read from the world.
            let facts = ui
                .info_agents()
                .into_iter()
                .map(|a| (a, crate::agent_view::hud::info_agent_facts(content, a)))
                .collect();
            ui.set_info_facts(facts);
            // The player's point, for the final-room check.
            let me = ui.own_hud_agent();
            ui.set_pcons_player_xy(me.and_then(|a| crate::agent_view::hud::agent_xy(content, a)));
            // GWToolbox's Info window.
            let copied = ui.info_window_frame(
                tree,
                res,
                service,
                (maps.travel_here(), maps.travel_player_location()),
                (
                    maps.district_number(),
                    maps.map_bounds(),
                    content.map(|c| c.file_id),
                ),
            );
            if let Some(line) = copied {
                eden_platform::Clipboard::write(&mut self.clipboard, line);
            }
            work::part("info window");
            // The Server Info widget's region line, the `/transmo` orders.
            ui.qol_server_info(tree, maps.party_search_here());
            crate::agent_view::qol_transmo(content, &ui.take_transmo_orders());
            // A name tag's own hover.
            crate::agent_view::selection::set_tag_under(content, ui.tag_under(tree));
            work::part("server info and tag hover");
            // The Reroll window and a reroll's follow-ups.
            let here = (maps.travel_here(), maps.party_search_here());
            orders.extend(ui.reroll_frame(tree, service, here, &|m| maps.travel_unlocked(m)));
            ui.reroll_fit(tree, res);
            work::part("reroll window");
            // This frame's travels, for the district-full
            // retry (`kTravel`).
            maps.note_travels(orders.get(sent_from..).unwrap_or_default());
            for (id, value) in maps.take_pref_writes() {
                ui.set_option_pref(id, value);
            }
            // The panel's "Hard mode" box.
            for on in maps.take_hard_mode() {
                ui.hard_mode_request(on);
            }
            ui.hud_pass(tree, res, service, view.as_ref(), &identities);
            work::part("hud frame");
            // The casts' animations onto the casters' models.
            crate::agent_view::effects::cast(content, &ui.take_cast_views());
            // Close the interaction dialogs before the clicks' own sends.
            if world_input {
                ui.close_interaction_dialogs(tree);
            }
            // After the frame's targeting snapshot.
            ui.world_clicks(&agent_clicks);
        });
        work::part("casts and world clicks");
        Some(overlay.draw())
    }

    /// The dev settings' scene switches after the egui pass (OURS): the
    /// props shown or hidden (`PropClock::show_props`).
    pub(super) fn dev_frame(&mut self) {
        // The Dev menu's "Explorer view" box.
        if self.dev.explorer_view != self.detached() {
            self.set_detached(self.dev.explorer_view);
        }
        if let Some(scene) = self
            .renderer
            .as_mut()
            .and_then(eden_render::WindowUi::scene)
        {
            self.clock.props.show_props(scene, self.dev.props);
        }
    }
}
