//! The maps' frame: the compass fed from the tag view (origin, facing,
//! terrain disc, dots, strokes and overlays), the world map's feed and the
//! mission map's symbols.

use std::sync::Arc;
use std::time::Instant;

use eden_client::maps::compass::terrain::{CompassTerrain, TerrainArt, TerrainSource};
use eden_client::maps::compass::{
    CompassBasis, CompassInput, GamePos, Rect4f, facing_arrow, rose_transform,
};
use eden_client::maps::overlay::{self, OverlayPrim, SurfaceFill, SurfaceLine};
use eden_client::maps::world_map::tables::MapTables;
use eden_client::options::PrefId;
use eden_client::ui_art::UiImage;
use eden_client::ui_strings::StringService;
use eden_ui::game::compass::{Compass, CompassModel, canvas_of, canvas_rect};
use eden_ui::game::content::TexTransform;
use eden_ui::game::{Resources, TextureRef, Tree};

use super::dots::{dots, mission_dots, player_sample, viewpoint_agent};
use super::{
    MapsHud, NO_POINT, OBSERVER, carto, fog_of, map_tables, markers_file, mission, mission_overlay,
    panel_writes, quest_route, travel_warning, vanquish, world,
};
use eden_base::world_types::TagView;
use eden_client::maps::marker::CustomMarker;

/// The terrain's art: the exe's chunk grid, the archive's images.
struct Art<'a> {
    tables: &'a MapTables,
    res: &'a mut Resources,
}

impl TerrainArt for Art<'_> {
    fn chunk_file(&self, world: u32, cell: [u32; 2]) -> Option<u32> {
        self.tables.chunk_file(world, cell)
    }

    fn image(&mut self, file_id: u32) -> Option<Arc<UiImage>> {
        self.res.pixels(file_id)
    }
}

/// The disc's terrain and its registered texture.
#[derive(Debug, Default)]
pub struct DiscTerrain {
    terrain: CompassTerrain,
    texture: Option<(u64, TextureRef)>,
    /// The mission, instance type and map rect the window was filled for.
    filled_for: Option<(u32, u32, [u32; 4])>,
}

impl DiscTerrain {
    /// The map model's update: refills on a window change (or a new map),
    /// re-registers the texture after a refill, and returns the disc's
    /// texture and transform. `mission_map` is the instance type.
    #[allow(clippy::too_many_arguments, reason = "the update's inputs, each named")]
    pub fn update(
        &mut self,
        res: &mut Resources,
        tables: &MapTables,
        mission: u32,
        mission_map: u32,
        map: [f32; 4],
        origin: GamePos,
        basis: CompassBasis,
    ) -> Option<(TextureRef, TexTransform)> {
        let key = (mission, mission_map, map.map(f32::to_bits));
        if self.filled_for != Some(key) {
            self.terrain.reset();
            self.filled_for = Some(key);
        }
        let zone = tables.zone(mission)?;
        let source = TerrainSource::for_zone(
            tables.isolated_image(mission),
            zone.world,
            zone.rect_a,
            zone.rect_b,
            mission_map,
        );
        let rect = Rect4f {
            x0: map[0],
            y0: map[1],
            x1: map[2],
            y1: map[3],
        };
        self.terrain
            .update(origin, rect, source, &mut Art { tables, res });
        let image = self.terrain.image()?;
        let generation = self.terrain.generation();
        if self.texture.is_none_or(|(g, _)| g != generation) {
            if let Some((_, old)) = self.texture.take() {
                res.free(old);
            }
            let tex = res.register(image.size, Arc::clone(&image.rgba));
            self.texture = Some((generation, tex));
        }
        let (_, tex) = self.texture?;
        let t = self.terrain.transform(origin, basis, rect)?;
        Some((
            tex,
            TexTransform {
                u: t.u,
                v: t.v,
                scale: t.scale,
            },
        ))
    }
}

impl MapsHud {
    /// One frame: opens the compass if the tree has none (a new world
    /// layer), steps its state on `view`, and hands the frame its model.
    /// `map` is the map rect query, if the map has one.
    #[allow(clippy::too_many_lines, reason = "one compass frame, in order")]
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        view: Option<&TagView>,
        map: Option<[f32; 4]>,
    ) {
        let now = Instant::now();
        let dt = self
            .last
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        let now_ms = self.clock_ms(now);
        self.keep_compass_open(tree);
        let agent = view
            .and_then(|v| v.viewpoint)
            .map(|[x, y, _]| GamePos { x, y });
        let camera = view.map_or([0.0, 0.0], |v| {
            let c = v.camera;
            [c.target[0] - c.eye[0], c.target[1] - c.eye[1]]
        });
        let input = CompassInput {
            dt,
            camera,
            viewpoint_agent: agent,
            viewpoint_marker: None,
            rotation_locked: self.rotation_locked,
            observer: OBSERVER,
        };
        let basis = self.state.update(&input);
        let rect = self
            .compass
            .as_ref()
            .and_then(|c| tree.rect(c.frame))
            .unwrap_or_default();
        let canvas = canvas_of(canvas_rect(rect));
        let origin = self.state.origin;
        let mission_map = self.mission_map();
        let mouse = self
            .compass
            .as_ref()
            .map_or_default(|c| c.take_inputs(tree));
        // The agents a Target press may pick (not
        // the viewpoint's own).
        self.click_agents = view.map_or_default(|v| {
            let me = viewpoint_agent(v);
            v.agents
                .iter()
                .filter(|a| Some(a.id) != me)
                .map(|a| {
                    let living = self.agent_types.get(&a.id).is_none_or(|t| t.living);
                    (a.id, [a.position[0], a.position[1]], living)
                })
                .collect()
        });
        let buttons = self.flag_frame(tree, &mouse, rect, agent, camera, mission_map, now_ms);
        self.pathing.frame(
            res,
            self.prefs.pathing_look,
            &self.prop_states,
            self.prop_version,
        );
        // The Vanquish overlay tracks in every explorable area.
        let explorable = self.vanquish_here();
        self.vanquish.frame(
            res,
            &self.prefs.vanquish,
            true,
            explorable,
            view,
            &self.agent_types,
            (&self.prop_states, self.prop_version),
            now,
        );
        // GWToolbox's terrain overlay draws in any
        // loaded map, outposts too.
        self.walkable.frame(
            res,
            &self.prefs.terrain,
            false,
            true,
            view,
            &self.agent_types,
            (&self.prop_states, self.prop_version),
            now,
        );
        // The pathing map instead of the terrain: the disc stays black.
        let pathing_mode = self.prefs.pathing_compass;
        let terrain_shown =
            pathing_mode != eden_client::maps::compass::pathing::PathingMode::Replace;
        let terrain = self
            .shown_mission()
            .zip(map)
            .filter(|_| terrain_shown)
            .and_then(|(mission, map)| {
                self.terrain
                    .update(res, map_tables(), mission, mission_map, map, origin, basis)
            });
        let filter_map = self
            .instance_map()
            .unwrap_or(eden_base::world_types::VIEWER_MAP);
        // "Hide GW compass agents" drops the dots; the target ring stays. The
        // rules, compiled once (the rules file's, else the seeded ones). An
        // edit in the window recompiles them. A map change too (a rule's map
        // ids, its outpost-only switch).
        let mission = self.mission.unwrap_or(0);
        let outpost =
            self.instance.is_some() && self.mission_map() == eden_client::instance::OUTPOST;
        let rules = self
            .prefs
            .agent_appearance
            .map(|defaults| (self.appearance_rules.get(mission, outpost).0, defaults));
        let (mut dots, ring, mut markers) = view.map_or_else(Default::default, |v| {
            dots(
                v,
                &self.agent_types,
                (origin, basis),
                (self.rotation_locked, rules),
                (filter_map, self.prefs.show_hidden_npcs),
            )
        });
        if self.prefs.hide_compass_agents {
            dots = Vec::default();
            markers = eden_client::maps::compass::symbols::Triangles::default();
        }
        // "Reduce agent ping spam".
        self.strokes.reduce_ping_spam = self.prefs.reduce_ping_spam;
        self.strokes.advance(dt);
        if let Some(v) = view {
            self.strokes.follow_agents(|id| {
                v.agents.iter().find(|a| a.id == id).map(|a| GamePos {
                    x: a.position[0],
                    y: a.position[1],
                })
            });
        }
        let side = [canvas.side, canvas.side];
        let nav_goal = self.vanquish_nav_goal();
        let quest_prefs = self.prefs.quest_path;
        let (marker, marker_here) = match nav_goal {
            Some(([x, y], mission)) => (
                Some(eden_client::quest_path::QuestGoal {
                    quest: eden_client::quest_path::CUSTOM_MARKER,
                    marker: Some(eden_pathing::MapPoint::new(x, y, 0)),
                    map_to: Some(eden_pathing::milepath::service::MapId(mission)),
                }),
                Some(Some([x, y])),
            ),
            None => self.marker_goal(map).unzip(),
        };
        // The session map's own rect, for legs that come back to it.
        if let (Some(mission), Some(rect)) = (self.shown_mission(), map) {
            self.quest_route.set_map_rect(mission, rect);
        }
        self.quest_route.frame(
            quest_prefs,
            now_ms,
            quest_route::QuestInputs {
                mission: self.shown_mission(),
                player: view.and_then(|v| {
                    let [x, y, _] = v.viewpoint?;
                    Some(eden_pathing::MapPoint::new(x, y, v.viewpoint_plane))
                }),
                points: &self.quest_points,
                maps: &self.quest_maps,
                active: self.active_quest,
                marker,
                prop_states: &self.prop_states,
                prop_version: self.prop_version,
            },
        );
        let prims = &self.quest_route.prims;
        let mut lines = if quest_prefs.compass {
            eden_client::maps::overlay::on_compass_sized(prims, origin, basis, canvas.side)
        } else {
            Vec::new()
        };
        // The AoE circles on the compass (a switch), cut at the disc as the
        // quest path.
        if self.prefs.compass_aoe {
            let aoe: Vec<OverlayPrim> = self
                .aoe
                .iter()
                .map(|(points, rgba)| compass_line(points.clone(), *rgba, 1.0))
                .collect();
            lines.extend(overlay::on_compass(&aoe, origin, basis));
        }
        // The range circles on the compass (a switch), cut at the disc.
        if self.prefs.compass_ranges {
            let prims: Vec<OverlayPrim> = self
                .range_circles
                .iter()
                .map(|(p, rgba, w)| compass_line(p.clone(), *rgba, *w))
                .chain(
                    self.range_special
                        .iter()
                        .map(|(p, rgba)| compass_line(p.clone(), *rgba, 1.0)),
                )
                .collect();
            lines.extend(overlay::on_compass(&prims, origin, basis));
        }
        // GWToolbox's hero flag circles.
        {
            #[allow(clippy::cast_precision_loss, reason = "at most 200 tenths")]
            let width = self.prefs.flag_circles.1 as f32 / 10.0;
            let prims: Vec<OverlayPrim> = self
                .flag_slots
                .circles(self.prefs.flag_circles.0)
                .into_iter()
                .map(|(points, rgba)| compass_line(points, rgba, width))
                .collect();
            lines.extend(overlay::on_compass(&prims, origin, basis));
        }
        // The shadow-step marker and lines.
        if !self.step_lines.is_empty() {
            let prims: Vec<OverlayPrim> = self
                .step_lines
                .iter()
                .map(|(points, rgba)| compass_line(points.clone(), *rgba, 1.0))
                .collect();
            lines.extend(overlay::on_compass(&prims, origin, basis));
        }
        // The markers file's shapes on the compass
        // (`CustomRenderer::Render`), cut at the disc.
        if let Some(map) = self.mission {
            let doa_outpost =
                self.mission_map() == 0 && map == eden_client::qol::duping::DOMAIN_OF_ANGUISH;
            self.refresh_shapes();
            let shapes = self.shapes.get_or_insert_with(markers_file);
            let prims: Vec<OverlayPrim> = shapes
                .minimap_lines(map, doa_outpost, self.prefs.marker_colour)
                .into_iter()
                .map(|(points, rgba)| compass_line(points, rgba, 1.0))
                .collect();
            lines.extend(overlay::on_compass(&prims, origin, basis));
        }
        // The playbooks' drawings ("Draw playbooks on: Minimap"), cut at
        // the disc, their fills under the lines.
        let fills = if self.prefs.playbook_draw[0] {
            let (outlines, fills) = playbook_on_compass(&self.playbook, origin, basis, canvas.side);
            lines.extend(outlines);
            fills
        } else {
            Vec::new()
        };
        // The quest locator on the active goal (GWToolbox's custom
        // marker is the active quest's marker while it has the turn).
        self.locator_phase =
            eden_client::maps::compass::locator::step_phase(self.locator_phase, dt);
        let marker_turn = self
            .quest_route
            .marker_is_active(self.active_quest, marker.is_some());
        let goal_point = if marker_turn {
            marker_here.flatten()
        } else {
            self.active_quest
                .and_then(|id| self.quest_points.get(&id).copied())
        };
        // The mission map's quest marker follows the same goal: the custom
        // marker while it has the turn, the active quest's point again after.
        if marker_turn && let Some(p) = goal_point {
            self.mission_map
                .on_quest_point(eden_client::quest_path::CUSTOM_MARKER, p);
            self.marker_on_mission_map = true;
        } else if std::mem::take(&mut self.marker_on_mission_map) {
            self.mission_map
                .on_quest_removed(eden_client::quest_path::CUSTOM_MARKER);
            if let Some((id, p)) = self
                .active_quest
                .and_then(|id| Some((id, *self.quest_points.get(&id)?)))
            {
                self.mission_map.on_quest_point(id, p);
            }
        }
        // "Hide GW compass quest marker" drops the
        // client's locator.
        let locator = goal_point
            .filter(|_| !self.prefs.hide_quest_locator)
            .filter(|p| p.iter().all(|v| v.is_finite()))
            .zip(agent)
            .map(|([x, y], _)| {
                eden_client::maps::compass::locator::QuestLocator::at(
                    GamePos { x, y },
                    origin,
                    basis,
                    self.locator_phase,
                )
            });
        // A set point's stars and sound, on the goal the locator shows; a
        // point that arrives while the map loads starts neither.
        let shown = if locator.is_none() || self.foreign_map {
            None
        } else if marker_turn {
            Some(eden_client::quest_path::CUSTOM_MARKER)
        } else {
            self.active_quest
        };
        if self.quest_stars.frame(shown, dt)
            && let Some(compass) = self.compass.as_ref()
        {
            let file_id = eden_client::maps::compass::quest_effect::EFFECT_SOUND;
            compass.play(tree, eden_ui::game::UiSound { file_id });
        }
        let pathing = self.pathing.on_compass(pathing_mode, origin, basis);
        // The Vanquish overlay on the compass (off by default).
        let vanquish = self
            .vanquish
            .compass_layer(&self.prefs.vanquish)
            .map(|l| vanquish::on_compass(&l, origin, basis, canvas.side));
        // GWToolbox's minimap symbols on the compass,
        // around the compass origin (the quests' points, the active first).
        let symbols = self.prefs.compass_symbols.map_or_default(|(colours, all)| {
            use eden_client::maps::compass::symbols as sym;
            let quests: Vec<(u32, [f32; 2])> =
                self.quest_points.iter().map(|(&id, &p)| (id, p)).collect();
            let t = sym::symbols(
                &quests,
                self.active_quest,
                all,
                [origin.x, origin.y],
                (sym::COMPASS_ZOOM, eden_client::maps::compass::COMPASS_REACH),
                self.symbols_tau,
                colours,
            );
            sym::on_compass(&t, origin, basis)
        });
        let model = CompassModel {
            symbols,
            pathing,
            vanquish,
            locator,
            quest_effect: self.quest_stars.effect(),
            lines,
            fills,
            dots,
            markers,
            ring,
            ribbons: self.strokes.ribbons(origin, basis, side, now_ms),
            pings: self.strokes.ping_draws(origin, basis, side),
            rose: rose_transform(basis),
            arrow: facing_arrow(
                self.rotation_locked,
                agent,
                origin,
                basis,
                self.state.facing,
                [canvas.side, canvas.side],
                OBSERVER,
            ),
            terrain,
            buttons,
            flags: self.flag_slots.draws(origin, basis),
            numbered_flags: self.prefs.hero_numbers,
            // GWToolbox's minimap "Background"
            // where the pathing map replaces the terrain.
            disc_colour: (pathing_mode
                == eden_client::maps::compass::pathing::PathingMode::Replace)
                .then(|| eden_client::qol::colour::rgba(self.prefs.map_background)),
        };
        if let Some(compass) = self.compass.as_ref() {
            compass.set_model(tree, model);
        }
        // "Hero flagging" "Background".
        if let Some(row) = self.compass_flags.as_ref() {
            row.set_background(
                tree,
                eden_client::qol::colour::rgba(self.prefs.flag_controls_background),
            );
        }
        let player = player_sample(view, map);
        self.player_wm = self.player_world_pos(&player);
        self.feed_world_map(marker, marker_turn, map);
        // The mission map's symbols and rings: before `fog` borrows the
        // cartography (nothing between here and the layers reads them).
        self.update_mission_symbols(view, now_ms);
        let fog = fog_of(&self.cartography);
        let inputs = self.mission_inputs(view, map);
        // The minimap's agents layer dots every agent
        // outside observer mode too.
        let dots = view
            .filter(|_| self.observing || self.prefs.minimap_agents)
            .map_or_default(|v| mission_dots(v, &self.agent_types, filter_map));
        // The Cartographer, shared by both maps.
        let zone = self.instance.and_then(|i| map_tables().zone(i.mission));
        let player_at = view.and_then(|v| v.viewpoint).map(|[x, y, _]| ([x, y], 0));
        let game = map.map(|[x0, y0, x1, y1]| Rect4f { x0, y0, x1, y1 });
        let world_open = self.world.is_open();
        self.carto.stored.settings = self.prefs.carto;
        // The maps' menu picks.
        self.carto.actions.append(&mut self.world.carto_actions);
        self.carto
            .actions
            .append(&mut self.mission_map.carto_actions);
        // `set_quest_marker`: the custom marker's point in, its changes out
        // (applied with the menus' marker picks, `QuestModule`'s).
        self.carto.marker_now = self
            .prefs
            .quest_path
            .marker
            .and_then(|m| CustomMarker::from_prefs(true, m))
            .map(|m| [m.at.x, m.at.y]);
        // GWToolbox's pixel sizes at the interface size.
        self.carto.draw.px_per_unit = tree.scale().px_per_unit;
        self.carto.frame(fog, zone, game, player_at, world_open);
        self.world.carto.clone_from(&self.carto.draw);
        for out in std::mem::take(&mut self.carto.marker_out) {
            self.world.marker_actions.push(match (out, zone) {
                (carto::MarkerOut::Set([x, y]), Some(z)) => {
                    world::menu::MarkerAction::Place(CustomMarker {
                        world: z.world,
                        at: eden_client::maps::world_map::WorldMapPos { x, y },
                    })
                }
                (carto::MarkerOut::Set(_), None) => continue,
                (carto::MarkerOut::Clear, _) => world::menu::MarkerAction::Remove,
            });
        }
        // The frontier, shared with the world map.
        let frontier = world::picture::frontier_strips(
            &mut self.world.frontier,
            map_tables(),
            self.world.capture_boundary,
        );
        let explorable = self.mission_map() != 0;
        self.mission_map.sync_flags(
            self.prefs.hero_numbers,
            explorable,
            self.party_point.unwrap_or(NO_POINT),
            &self.heroes,
        );
        let layers = mission::LayerInputs {
            markers: &self.markers,
            fog,
            party: self.party_point.unwrap_or(NO_POINT),
            heroes: &self.heroes,
            quest: self
                .active_quest
                .and_then(|id| Some((id, *self.quest_points.get(&id)?))),
            dots: &dots,
            viewpoint: self.observed,
            overlay: mission_overlay(self.prefs.quest_path, &self.quest_route.prims),
            playbook: if self.prefs.playbook_draw[1] {
                &self.playbook
            } else {
                &[]
            },
            frontier: &frontier,
            carto: &self.carto.draw,
            pathing: self
                .pathing
                .overlay()
                .filter(|_| self.prefs.pathing_mission_map),
            pathing_style: {
                let s = self.pathing.style();
                (s.draw(), s.generation, s.ramp)
            },
            vanquish: self
                .vanquish
                .mission_layer(&self.prefs.vanquish, self.vanquish_status),
            terrain: self.walkable.mission_layer(&self.prefs.terrain, (0, 0)),
            dots_pick: self.observing || self.prefs.click_target,
            // The minimap's range rings, its pings and
            // drawings. The user's circles.
            range_circles: if self.prefs.mission_ranges {
                &self.range_circles
            } else {
                &[]
            },
            strokes: self.prefs.mission_pings.then_some((
                &self.strokes,
                now_ms,
                self.prefs.line_colours,
            )),
            range_extra: &self.range_extra,
            // The minimap's symbols.
            symbols: self.prefs.mission_symbols.map(|_| &self.symbols),
        };
        // The markers' rows and the hovered one's text.
        self.elites.frame(
            (self.prefs.elites, self.prefs.hd_ui),
            eden_feeds::skill_feed::exe_table,
            &mut self.world,
            service,
        );
        // The filter panel reads the settings and
        // writes the three prefs its check boxes change.
        self.world.elite_settings = self.prefs.elites;
        // The wheel's switch.
        self.world.wheel_zoom = self.prefs.wheel_zoom;
        if let Some(new) = self.world.elite_write.take() {
            use eden_client::options::EdenPref as P;
            for (pref, value) in [
                (P::WorldMapEliteProfessions, new.professions),
                (P::WorldMapEliteCampaigns, new.campaigns),
                (P::WorldMapEliteHideCaptured, u32::from(new.hide_captured)),
                (
                    P::WorldMapEliteProfColours,
                    u32::from(new.profession_colours),
                ),
            ] {
                self.pref_writes.push((PrefId::Eden(pref), value));
            }
        }
        // The panel's map switches.
        self.world.cartographer = self.prefs.carto.enabled;
        self.world.show_all = self.prefs.show_all_areas;
        self.world.panel_prefs = self.prefs.panel;
        self.world.frame(
            tree,
            res,
            map_tables(),
            player,
            fog,
            world::InsetInputs {
                s: inputs,
                l: layers,
                zoom: &mut self.mission_map.zoom,
            },
        );
        // The panel's map switches.
        panel_writes(
            &mut self.world.panel_writes,
            &mut self.pref_writes,
            &mut self.hard_mode_presses,
        );
        // An observer's marker presses, `CtoS 67`.
        for marker in self.mission_map.take_marker_picks() {
            self.marker_choice = Some(marker);
            if let Ok(marker) = u8::try_from(marker) {
                self.orders.push(eden_client::inventory::ItemOrder::Game(
                    eden_client::game_order::GameOrder::SetViewpointMarker { marker },
                ));
            }
        }
        if let Some(on) = self.world.take_inset_pref() {
            self.pref_writes.push((
                PrefId::Flag(eden_client::options::flag::MISSION_MAP_INSET),
                u32::from(on),
            ));
        }
        // The district lists, after the world map (its info panel's list).
        self.district.set_language(u32::from(service.language().0));
        let panel = self.world.info_district(map_tables());
        self.district.frame(tree, res, panel);
        self.world.panel_district = self.district.panel_choice();
        for d in self.district.take_travels() {
            self.orders.push(eden_client::inventory::ItemOrder::Game(
                eden_client::game_order::GameOrder::TravelMission {
                    mission: u16::try_from(d.mission).unwrap_or(u16::MAX),
                    territory: d.territory.to_le_bytes()[0],
                    district: u16::try_from(d.district).unwrap_or(u16::MAX),
                    language: u8::try_from(d.language).unwrap_or(u8::MAX),
                    flag: 1,
                },
            ));
        }
        // `486`'s box: Yes sends the stored travel with flag 0; No resets
        // the district list's wait (`travel_warning`).
        match self
            .travel_warning
            .frame(tree, Some(eden_client::party::PARTY_WARNINGS))
        {
            Some(travel_warning::Answer::Travel(c)) => self
                .orders
                .push(eden_client::inventory::ItemOrder::Game(*c)),
            Some(travel_warning::Answer::Reset) => self.district.redirection_reset(),
            None => {}
        }
        // A map that is not the session's: the `U` window goes (its pref is
        // kept) and comes back with the session's map.
        if self.foreign_map {
            self.mission_map.close(tree);
            self.restored_for = None;
        }
        // The `U` window's open state comes back with a new map,
        // once the drawn map is the instance's (its own map rect query).
        if self.instance.is_some()
            && map.is_some()
            && !self.foreign_map
            && self.restored_for != self.instance
        {
            self.restored_for = self.instance;
            self.mission_map.close(tree);
            self.mission_map
                .restore(self.prefs.mission_open, tree, map_tables(), inputs, &layers);
        }
        self.mission_map.show_pin(tree, self.prefs.pinning);
        self.mission_map
            .frame(tree, res, service, map_tables(), dt, inputs, &layers);
        // The Vanquish overlay's skull button flips its row.
        let explorable = self.vanquish_here();
        let on = self.prefs.vanquish.on;
        if self.mission_map.sync_vanquish_button(tree, explorable, on) {
            self.pref_writes.push((
                PrefId::Eden(eden_client::options::EdenPref::VanquishOverlay),
                u32::from(!on),
            ));
        }
        self.marker_actions();
        self.quest_menu_travels(map_tables());
        self.quest_menu_wikis();
        self.faction_frame(tree, res);
    }

    /// The Vanquish overlay and its button have a use here: an explorable
    /// area the player is in, not a match being observed.
    pub(super) fn vanquish_here(&self) -> bool {
        !self.observing && self.mission_map() != eden_client::instance::OUTPOST
    }

    /// The compass and its hero flag row: closed while observing, else
    /// opened if the tree has none (a new world layer).
    fn keep_compass_open(&mut self, tree: &mut Tree) {
        if self.observing {
            if let Some(c) = self.compass.take() {
                c.close(tree);
            }
            if let Some(r) = self.compass_flags.take() {
                r.close(tree);
            }
        } else {
            if !self.compass.as_ref().is_some_and(|c| c.is_live(tree)) {
                self.compass = Some(Compass::open(tree));
            }
            if !self.compass_flags.as_ref().is_some_and(|r| r.is_live(tree)) {
                let root = tree.root();
                self.compass_flags = Some(eden_ui::game::hero_flags::HeroFlagRow::open(
                    tree,
                    root,
                    [0.0, 0.0],
                    None,
                    eden_ui::game::hero_flags::Align::Centre,
                ));
            }
        }
    }

    /// The world map's quest point, quests, overlays and switches for this
    /// frame, from the session's quests and prefs.
    fn feed_world_map(
        &mut self,
        marker: Option<eden_client::quest_path::QuestGoal>,
        marker_turn: bool,
        map: Option<[f32; 4]>,
    ) {
        let quest_prefs = self.prefs.quest_path;
        self.world.selected = self
            .active_quest
            .and_then(|id| self.quest_maps.get(&id).copied());
        // The world map's quest point: the custom marker's own point
        // (and its zone selected) while it has the turn, else the active
        // quest's point when it is on this map.
        let wm = |p: [f32; 2]| eden_client::maps::world_map::WorldMapPos { x: p[0], y: p[1] };
        self.world.quest_player = self.player_wm.map(wm);
        self.world.quest_point = if marker_turn {
            self.world.selected = marker.and_then(|m| m.map_to).map(|m| m.0);
            self.prefs
                .quest_path
                .marker
                .and_then(|p| eden_client::maps::marker::CustomMarker::from_prefs(true, p))
                .map(|m| m.at)
        } else {
            let here = self.instance.and_then(|i| map_tables().zone(i.mission));
            self.active_quest
                .and_then(|id| self.quest_points.get(&id).copied())
                .filter(|p| p.iter().all(|v| v.is_finite()))
                .zip(here.zip(map))
                .and_then(|([x, y], (zone, [x0, y0, x1, y1]))| {
                    eden_client::qol::travel::player_on_world_map(
                        zone,
                        self.mission_map(),
                        eden_client::maps::world_map::Rect4f { x0, y0, x1, y1 },
                        GamePos { x, y },
                    )
                })
                .map(wm)
        };
        self.world.mission_map = self.mission_map();
        self.world.preferred = Some(self.district.preferred_inputs());
        self.world.overlay = if quest_prefs.world_map {
            self.quest_route.prims.clone()
        } else {
            Vec::new()
        };
        // The navmesh overlay's whole mesh, flat (GWToolbox's world map lines).
        if self.world.is_open() {
            let edges = self.navmesh_overlay.world_lines(self.prefs.navmesh_overlay);
            self.world.overlay.extend(edges);
        }
        // "Show toolbox minimap lines": the markers file's lines of this
        // map, each its own width.
        if self.world.is_open()
            && self.prefs.panel.toolbox_lines
            && let Some(map) = self.mission
        {
            self.refresh_shapes();
            let shapes = self.shapes.get_or_insert_with(markers_file);
            self.world.overlay.extend(shapes.world_lines(map));
        }
        // The playbooks' drawings ("Show playbooks").
        if self.prefs.panel.playbooks {
            self.world.overlay.extend(self.playbook.iter().cloned());
        }
        self.world.routing = quest_prefs.world_map && self.quest_route.routing;
        self.world.pathing = self
            .pathing
            .shared()
            .filter(|_| self.prefs.pathing_world_map);
        self.world.pathing_style.clone_from(self.pathing.style());
        self.world.vanquish = self.vanquish.world_layer(&self.prefs.vanquish);
        self.world.marker_menu = quest_prefs.enabled;
        self.world.marker_placed = quest_prefs.marker.is_some();
        self.mission_map.marker_menu = quest_prefs.enabled;
        self.mission_map.marker_placed = quest_prefs.marker.is_some();
        self.world.quest_menu = quest_prefs.world_map_quest_menu;
        self.feed_world_quests(map);
    }

    /// [`Self::feed_world_map`]'s quests: by `mapTo`, the active one first,
    /// and the log's others (their points through the current zone; `map`
    /// the world map's rect).
    fn feed_world_quests(&mut self, map: Option<[f32; 4]>) {
        let wm = |p: [f32; 2]| eden_client::maps::world_map::WorldMapPos { x: p[0], y: p[1] };
        let active = self.active_quest;
        self.world.quests = active
            .into_iter()
            .chain(
                self.quest_maps
                    .keys()
                    .copied()
                    .filter(|&id| Some(id) != active),
            )
            .filter_map(|id| Some((id, *self.quest_maps.get(&id)?)))
            .filter(|&(_, map_to)| map_to != 0)
            .collect();
        // The log's other quests for "Show quest markers
        // for all quests", their points through the current zone (as the
        // active one's above).
        self.world.other_quests = if self.prefs.panel.all_quests {
            let here = self.instance.map(|i| i.mission);
            let zone = here.and_then(|m| map_tables().zone(m));
            self.quest_maps
                .iter()
                .filter(|&(&id, &map_to)| Some(id) != active && map_to != 0)
                .map(|(id, &map_to)| world::markers::QuestMark {
                    map_to,
                    at: self
                        .quest_points
                        .get(id)
                        .filter(|p| p.iter().all(|v| v.is_finite()))
                        .zip(zone.zip(map))
                        .and_then(|(&[x, y], (zone, [x0, y0, x1, y1]))| {
                            eden_client::qol::travel::player_on_world_map(
                                zone,
                                self.mission_map(),
                                eden_client::maps::world_map::Rect4f { x0, y0, x1, y1 },
                                GamePos { x, y },
                            )
                        })
                        .map(wm),
                    here: here == Some(map_to),
                })
                .collect()
        } else {
            Vec::new()
        };
    }

    /// The mission map's minimap symbols and its special range circles.
    fn update_mission_symbols(&mut self, view: Option<&TagView>, now_ms: u64) {
        // The minimap's symbols for the mission map
        // (zoom 1, as `RenderMinimapLayers`), around the drawn viewpoint.
        let symbols_ms = now_ms.saturating_sub(self.symbols_ms);
        self.symbols_ms = now_ms;
        #[allow(clippy::cast_precision_loss, reason = "a frame's ms")]
        let dt_s = symbols_ms.min(1000) as f32 / 1000.0;
        self.symbols_tau = eden_client::maps::compass::symbols::advance_tau(self.symbols_tau, dt_s);
        self.symbols = match (self.prefs.mission_symbols, view.and_then(|v| v.viewpoint)) {
            (Some((colours, all)), Some([x, y, _])) => {
                let quests: Vec<(u32, [f32; 2])> =
                    self.quest_points.iter().map(|(&id, &p)| (id, p)).collect();
                eden_client::maps::compass::symbols::symbols(
                    &quests,
                    self.active_quest,
                    all,
                    [x, y],
                    (1.0, eden_client::maps::compass::symbols::COMPASS_RANGE),
                    self.symbols_tau,
                    colours,
                )
            }
            _ => eden_client::maps::compass::symbols::Triangles::default(),
        };
        // The special circles around the player and
        // the target (`RangeRenderer::Render`).
        self.range_circles.clear();
        // Also for the compass.
        let ranges = self.prefs.mission_ranges || self.prefs.compass_ranges;
        self.range_special = match view.filter(|_| ranges) {
            Some(v) => {
                use eden_client::agent_text::filter::{Relation, status};
                let typed = |id: u32| self.agent_types.get(&id).map(|t| t.ty);
                let dead = |id: u32| typed(id).is_some_and(|t| t.status & status::DEAD != 0);
                let me = viewpoint_agent(v);
                let target = v
                    .agents
                    .iter()
                    .find(|a| a.selected && Some(a.id) != me)
                    .map(|a| {
                        let rel = typed(a.id).and_then(|t| t.relation);
                        eden_client::maps::compass::ranges::RangeTarget {
                            pos: [a.position[0], a.position[1]],
                            enemy: rel == Some(Relation::Enemy),
                            ally: rel == Some(Relation::Ally),
                            dead: dead(a.id),
                        }
                    });
                // The user's circles (`Render`'s
                // first loop), on the player or the target.
                if let Some([x, y, _]) = v.viewpoint {
                    self.range_circles = eden_client::maps::compass::ranges::user_lines(
                        &self.user_circles,
                        [x, y],
                        target.as_ref().map(|t| t.pos),
                    );
                }
                let mut special = v.viewpoint.map_or_default(|[x, y, _]| {
                    eden_client::maps::compass::ranges::special_lines(
                        ([x, y], me.is_some_and(dead)),
                        self.have_hos,
                        target,
                        self.mission_map() != 0,
                        self.prefs.range_colours,
                    )
                });
                // The shadow-step circle (`Render` 348-352).
                special.extend(eden_client::maps::compass::ranges::shadow_step_line(
                    self.shadow_mark,
                    self.prefs.range_colours.shadow,
                ));
                special
            }
            None => Vec::new(),
        };
        // `PingsLinesRenderer`'s marker, the
        // mark-to-player line and the Recall line, on the compass whatever
        // the range switches (GWToolbox draws them with its pings).
        self.step_lines = view.map_or_default(|v| {
            use eden_client::maps::compass::shadow_step::{marker, recall_line, step_line};
            let player = v.viewpoint.map(|[x, y, _]| [x, y]);
            let target = self.recall_target.and_then(|id| {
                v.agents
                    .iter()
                    .find(|a| a.id == id)
                    .map(|a| [a.position[0], a.position[1]])
            });
            let colours = self.prefs.step_colours;
            let mut lines = marker(self.shadow_mark, colours.mark);
            lines.extend(step_line(self.shadow_mark, player, colours.line));
            lines.extend(recall_line(target, player, colours));
            lines
        });
        self.range_extra = if self.prefs.mission_ranges {
            self.range_special.clone()
        } else {
            Vec::new()
        };
        // GWToolbox's "Effects" on the mission map.
        if self.prefs.mission_effects {
            self.range_extra.extend(self.aoe.iter().cloned());
        }
        // The user lines of this map
        // (`EnqueueMinimapLines`).
        self.refresh_shapes();
        let shapes = self.shapes.get_or_insert_with(markers_file);
        if let Some(map) = self.mission {
            self.range_extra.extend(shapes.mission_lines(map));
        }
    }
}

/// The playbooks' `drawings` on a compass canvas `side` frame units across:
/// their outlines, as wide as their cards say there, and their fills.
pub fn playbook_on_compass(
    drawings: &[OverlayPrim],
    origin: GamePos,
    basis: CompassBasis,
    side: f32,
) -> (Vec<SurfaceLine>, Vec<SurfaceFill>) {
    (
        overlay::on_compass_sized(drawings, origin, basis, side),
        overlay::fills_on_compass(drawings, origin, basis),
    )
}

/// A compass overlay line through `points` (game units), `width_px` wide.
fn compass_line(points: Vec<[f32; 2]>, rgba: u32, width_px: f32) -> OverlayPrim {
    OverlayPrim::Polyline(overlay::Polyline {
        points,
        planes: Vec::new(),
        space: overlay::Space::Game,
        width: eden_client::maps::line_width::LineWidth::pixels(width_px),
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::qol::playbook::{Card, Entry, EntryKind, Playbook, drawings};

    /// A playbook's line on the compass is as wide as its card there, and a
    /// thin one a pixel. **Fails if** every line is a pixel wide.
    #[test]
    fn a_playbook_line_keeps_its_thickness_on_the_compass() {
        let line = |thickness| Card {
            kind: EntryKind::Line,
            points: vec![[-500.0, 0.0], [500.0, 0.0]],
            thickness,
            ..Card::default()
        };
        let entry = Entry {
            file_name: "a.json".to_owned(),
            playbook: Playbook {
                cards: vec![line(200), line(1)],
                ..Playbook::default()
            },
        };
        let (at, north) = (GamePos { x: 0.0, y: 0.0 }, CompassBasis { x: 0.0, y: 1.0 });
        let (lines, _) = playbook_on_compass(&drawings(&[&entry]), at, north, 245.0);
        // 1000 game units long and 200 wide: a fifth of its length.
        let long = (lines[0].points[1][0] - lines[0].points[0][0]).abs() * 245.0;
        assert!(lines[0].width_px > 2.0, "{}", lines[0].width_px);
        assert!((lines[0].width_px - long / 5.0).abs() < 1e-2, "{long}");
        assert!((lines[1].width_px - 1.0).abs() < 1e-6);
    }
}
