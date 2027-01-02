//! The map surfaces on the world's game layer: the compass frame
//! (`eden_ui::game::compass`), fed each frame from the view the name tags are drawn with
//! (`crate::agent_view::selection::tag_view`): its camera vector and the controlled
//! agent's position, through `eden_client::maps::compass::CompassState`; and its
//! terrain disc (`eden_client::maps::compass::terrain`) from the map's
//! the map rect query (`crate::agent_view::api::map_rect`), the session's mission
//! ([`MapsHud::set_mission`]) and the exe's world-map tables
//! (`eden_client::maps::world_map::tables`).
//!
//! The rotation lock (flag preference 0x5c, General → "Lock compass rotation")
//! is [`MapsHud::rotation_locked`], set each frame from the Options window's
//! model (`crate::map_view`'s world draw; default off, the camera-up
//! compass). **OURS**: Eden never observes. Without a view (no agents, no camera yet) the
//! compass keeps its last origin and facing, as the client does without a
//! viewpoint. The instance type is the join's
//! (`eden_client::instance`: a redirect's mission map kind, or the account
//! join's rule on the zone type; [`MapsHud::mission_map`]); offline it is
//! [`MISSION_MAP`] (`eden_base::world_types::VIEWER_MAP`'s choice). Without a
//! mission (the offline viewer) or a map rect the disc stays black.
//!
//! The per-frame feed is in `frame`, the agent dots in `dots`, the prefs in
//! `prefs`, the message pump in `pump`, and travel and districts in `travel`.
//!
//! Eden-original wiring; the rules are `eden_client::maps::compass`'s and
//! `eden_ui::game::compass`'s.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use eden_client::instance::Instance;
use eden_client::maps::canvas::StrokeCanvas;
use eden_client::maps::cartography::Cartography;
use eden_client::maps::compass::flags::{FlagSlots, Flagging};
use eden_client::maps::compass::{CompassState, GamePos, Rect4f};
use eden_client::maps::mission_map::layers::Markers;
use eden_client::options::PrefId;
use eden_ui::game::Tree;
use eden_ui::game::compass::Compass;
use eden_ui::game::world_map::FogGrid;

pub use eden_base::game_tables::map_forms;

use dots::player_sample;
pub use eden_base::game_tables::map_tables;
use eden_base::world_types::TagView;
use frame::DiscTerrain;
use prefs::MapPrefs;

/// Eden never observes (the observer flag).
const OBSERVER: bool = false;
/// The mission row's flags word, bit `0x20000`: with an explorable instance,
/// the agents reflect in the water ([`MapsHud::reflect_agents`]).
const MISSION_FLAG_REFLECT_AGENTS: u32 = 0x2_0000;

/// The instance type without a join (the offline viewer): explorable
/// (OURS, module docs).
pub const MISSION_MAP: u32 = eden_client::instance::EXPLORABLE;

/// The panel's map switches pressed since the last
/// frame (`presses`, emptied): the Cartographer and "Show all areas" into
/// their prefs, "Hard mode" for the party ([`MapsHud::take_hard_mode`]).
fn panel_writes(
    presses: &mut Vec<(eden_ui::game::world_map::MapSwitch, bool)>,
    prefs: &mut Vec<(PrefId, u32)>,
    hard_mode: &mut Vec<bool>,
) {
    use eden_client::options::EdenPref as P;
    use eden_ui::game::world_map::MapSwitch as S;
    for (switch, on) in std::mem::take(presses) {
        let pref = match switch {
            S::Cartographer => P::CartoEnabled,
            S::ShowAllAreas => P::WorldMapShowAllAreas,
            S::HighlightLocked => P::WorldMapHighlightLocked,
            S::QuestPath => P::QuestPathWorldMap,
            S::AllQuests => P::WorldMapAllQuests,
            S::QuestColours => P::WorldMapQuestColours,
            S::Playbooks => P::PlaybookDrawWorldMap,
            S::ToolboxLines => P::WorldMapToolboxLines,
            S::HardMode => {
                hard_mode.push(on);
                continue;
            }
            S::ProfessionColours => continue,
        };
        prefs.push((PrefId::Eden(pref), u32::from(on)));
    }
}

/// The compass and its per-frame state.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent per-frame latches"
)]
pub struct MapsHud {
    compass: Option<Compass>,
    /// (OURS): the hero flag row under the compass.
    pub compass_flags: Option<eden_ui::game::hero_flags::HeroFlagRow>,
    state: CompassState,
    /// flag preference 0x5c (`eden_feeds::options`' model, handed over each frame).
    pub rotation_locked: bool,
    /// The session's observer flag, handed over each frame: no `Compass`;
    /// the maps go on.
    pub observing: bool,
    /// The viewpoint agent while observing (the `172` agent, handed
    /// over each frame): the mission map's dot highlight.
    pub observed: Option<u32>,
    /// The drawn agents' pick-type test inputs and party sizes
    /// (`crate::world_ui::WorldUi::agent_types`, handed over each frame):
    /// the dots' passes and colours.
    pub agent_types: BTreeMap<u32, eden_base::world_types::AgentType>,
    last: Option<Instant>,
    /// The session's mission (the join's map id), if any.
    mission: Option<u32>,
    /// The session's instance (mission, mission map kind), if any.
    instance: Option<Instance>,
    /// The join's pair.
    pending: Option<(u32, u32)>,
    /// `409 MapData`'s `(mission, mission map kind)`, which rules the instance
    /// type: an observed game's redirect says `2`, its `409` says `1`.
    loaded: Option<(u32, u32)>,
    terrain: DiscTerrain,
    /// The exploration bits (`StoC` 138–140).
    cartography: Cartography,
    /// The Cartographer (`carto`).
    carto: carto::CartoHost,
    /// The Cartographer's settings file was read.
    carto_loaded: bool,
    /// Others' compass strokes and pings (`StoC` 145, 146).
    strokes: StrokeCanvas,
    /// `HaveHos` (the player's bar, set each frame
    /// by `crate::map_view` while the rings are on) and this frame's special
    /// circles (game units).
    pub have_hos: bool,
    range_extra: Vec<(Vec<[f32; 2]>, u32)>,
    /// The user's range circles (set each frame by
    /// `crate::map_view`) and this frame's lines of them (game units,
    /// `0xAARRGGBB`, width px).
    pub user_circles: Vec<eden_client::maps::compass::ranges::UserCircle>,
    range_circles: Vec<(Vec<[f32; 2]>, u32, f32)>,
    /// The active AoE effects' circles (game units,
    /// `crate::world_ui` `aoe_circles`), set each frame by `crate::map_view`.
    pub aoe: Vec<(Vec<[f32; 2]>, u32)>,
    /// The shadow-step mark (set each frame by
    /// `crate::map_view`) and this frame's special circles, for the mission
    /// map and the compass.
    pub shadow_mark: Option<[f32; 2]>,
    range_special: Vec<(Vec<[f32; 2]>, u32)>,
    /// The modifiers held (set each frame by
    /// `crate::map_view`), this frame's targetable agents (id, position,
    /// living) and the presses' target / walk requests
    /// ([`Self::take_compass_clicks`]).
    pub click_mods: eden_client::maps::compass::click_keys::Mods,
    click_agents: Vec<(u32, [f32; 2], bool)>,
    compass_clicks: Vec<CompassClick>,
    /// The Recall target (set each frame by
    /// `crate::map_view`) and this frame's shadow-step marker and lines
    /// (`eden_client::maps::compass::shadow_step`), for the compass.
    pub recall_target: Option<u32>,
    step_lines: Vec<(Vec<[f32; 2]>, u32)>,
    /// GWToolbox's user shapes, read once from
    /// Eden's own `Markers.json` ([`markers_file`]); none: not read yet.
    shapes: Option<eden_client::maps::shapes::Shapes>,
    /// The editor's write generation the shapes
    /// were read at (`options::lists::MARKERS_GENERATION`).
    shapes_generation: u64,
    /// The minimap's symbols this frame (game
    /// units), their clock (`tau`) and its last tick (ms).
    symbols: eden_client::maps::compass::symbols::Triangles,
    /// The playbooks' drawings (game units), set each frame by
    /// `crate::map_view` (`WorldUi::playbook_drawings`).
    pub playbook: Vec<eden_client::maps::overlay::OverlayPrim>,
    symbols_tau: f32,
    symbols_ms: u64,
    /// GWToolbox's drawing sessions, for "Hide GW compass pings"
    /// (`eden_client::qol::compass_pings`).
    compass_pings: eden_client::qol::compass_pings::CompassPings,
    /// The canvas clock's zero (the millisecond clock's stand-in).
    epoch: Option<Instant>,
    /// The world map (`world`).
    world: world::WorldMapHost,
    /// The district lists (`district`): the HUD window and the info
    /// panel's.
    pub district: district::DistrictHost,
    /// The mission map window (`mission`).
    mission_map: mission::MissionMapHost,
    /// The server's `CharMarker`s (`StoC` 141–144).
    markers: Markers,
    /// The party flag point (`StoC 103`).
    party_point: Option<[f32; 2]>,
    /// The active heroes by agent (sorted, as the client's), each with its flag
    /// point (`StoC 114`/`117`/`102`).
    heroes: BTreeMap<u32, [f32; 2]>,
    /// Each active hero agent's `EHero` (`114`), so a hero's next agent
    /// replaces it (`flags::hero_activate`).
    hero_ids: BTreeMap<u32, u16>,
    /// The active quest (`StoC 73`/`83`) and each quest's point.
    active_quest: Option<u32>,
    quest_points: BTreeMap<u32, [f32; 2]>,
    /// The quest locator's phase.
    locator_phase: f32,
    /// The stars on the locator after its point is set.
    quest_stars: quest_stars::QuestStars,
    /// The mission map shows the custom marker as its quest point.
    marker_on_mission_map: bool,
    /// Each quest's `mapTo` (the selected challenge's mission; assumed to be
    /// the quest's target map).
    quest_maps: BTreeMap<u32, u32>,
    /// The map prefs, handed over each frame: the `U` window's reopen (its
    /// row's visible bit, `crate::world_ui::reopen::due`) and the Options
    /// model's (the world map's inset, flag preference 0x46, ...).
    pub prefs: MapPrefs,
    /// The Agent Appearance rules, compiled for the current map the first
    /// time the compass needs them.
    appearance_rules: dots::AppearanceRules,
    /// The instance the `U` window's open state was last restored for.
    restored_for: Option<Instance>,
    /// Pref writes for the Options model ([`MapsHud::take_pref_writes`]).
    pref_writes: Vec<(PrefId, u32)>,
    /// The panel's "Hard mode" presses
    /// ([`MapsHud::take_hard_mode`]).
    hard_mode_presses: Vec<bool>,
    /// The compass's flagging mode and hovered button (`flags`).
    flagging: Flagging,
    /// The compass's flag icons.
    flag_slots: FlagSlots,
    /// A world drop since the last frame (`crate::agent_view::take_flag_point`).
    #[allow(clippy::option_option, reason = "no drop / a refused drop / a point")]
    world_drop: Option<Option<GamePos>>,
    /// The last compass press was a drop: its release is not a click.
    drop_press: bool,
    /// The flag cursor is set on the root.
    flag_cursor: bool,
    /// Game orders (flags `26`/`27`, strokes `43`, travel `177`) for the
    /// link ([`MapsHud::take_orders`]).
    orders: Vec<eden_client::inventory::ItemOrder>,
    /// The marker an observer chose ([`MapsHud::take_marker_choice`]).
    marker_choice: Option<u32>,
    /// The travel confirm (`486`) and the stored travel (`travel_warning`).
    travel_warning: travel_warning::TravelWarning,
    /// Each prop's layer bits from `273 PropState` (a set bit: that layer's
    /// plane closed); a new instance clears them.
    prop_states: BTreeMap<u16, u32>,
    /// Grows whenever `prop_states` changes (the quest path's blocked-plane
    /// feed reads it).
    prop_version: u64,
    /// The map file whose navmesh would not load (not retried).
    navmesh_failed: Option<u32>,
    /// The quest-path mod (`quest_route`).
    quest_route: quest_route::QuestRoute,
    /// Its ribbon on the ground (`ribbon`).
    ribbon: ribbon::QuestRibbon,
    /// The hovered skill's rings on the ground
    /// (`skill_rings`), drawn with the ribbon.
    skill_rings: skill_rings::SkillRings,
    /// …the hovered skill's record (`crate::world_ui` `ring_skill`), set each
    /// frame by `crate::map_view`.
    pub ring_skill: Option<eden_client::skill::SkillRecord>,
    /// The active AoE effects' discs on the ground
    /// (`danger_rings`), drawn with the ribbon.
    danger_rings: danger_rings::DangerRings,
    /// The navmesh's edges on the ground (`navmesh_overlay`), drawn with
    /// the ribbon.
    navmesh_overlay: navmesh_overlay::NavmeshOverlay,
    /// The markers file's shapes on the ground.
    ground_shapes: ground_shapes::GroundShapes,
    /// …the effects and their clock, ms (`crate::world_ui`
    /// `danger_effects`), set each frame by `crate::map_view`.
    pub danger: (Vec<eden_client::danger_rings::DangerEffect>, u64),
    /// The drops' beacons (`loot_beacons`), fed by
    /// `crate::map_view` after the ribbon.
    pub loot_beacons: loot_beacons::LootBeacons,
    /// …the trader-price switches their gold-value rule looks up with, set
    /// each frame by `crate::map_view`.
    pub loot_prices: eden_client::qol::trader_quotes::PriceSwitches,
    /// The quest menu's "Guild Wars Wiki" opener (`wiki`).
    pub wiki: wiki::Wiki,
    /// The capture table's rows and the window
    /// (`faction`).
    faction: faction::FactionHost,
    /// The drawn map is not the session's (`crate::map_view`: a list click,
    /// a replay leg, or the old map while a `StoC 421` map loads), handed
    /// over each frame: the maps show no mission for it
    /// ([`MapsHud::shown_mission`]) and the `U` window closes (OURS: the client
    /// draws only its instance's map; the viewer's own maps have no mission,
    /// `explorer::catalog`'s module docs).
    pub foreign_map: bool,
    /// The player on the world map at the last frame
    /// ([`MapsHud::travel_player_location`]).
    player_wm: Option<[f32; 2]>,
    /// GWToolbox's `pending_map_travel`.
    travel_retry: eden_client::qol::travel::TravelRetry<eden_client::inventory::ItemOrder>,
    /// The server refused a party search since the last call of
    /// [`MapsHud::take_search_refused`].
    search_refused: bool,
    /// The quest travels refused since the last call of
    /// [`MapsHud::take_travel_refusals`], each with the map asked for.
    travel_refusals: Vec<(eden_client::qol::travel::Refusal, u32)>,
    /// The world map's elite capture locations.
    elites: elites::EliteFeed,
    /// The pathing map (`pathing`; OURS, off).
    pathing: pathing::PathingHost,
    /// The Vanquish overlay (`vanquish`; OURS, off).
    vanquish: vanquish::VanquishHost,
    /// "Show walkable terrain"'s grid (a second
    /// Vanquish host whose foes and fog draw nothing).
    walkable: vanquish::VanquishHost,
    /// `GetFoesKilled` / `GetFoesToKill` (`252`), handed over each frame.
    pub vanquish_status: (u32, u32),
    /// The Vanquish navigation's goal had the marker's turn last frame.
    nav_had_turn: bool,
}

impl MapsHud {
    /// The shapes read again after the editor
    /// wrote `Markers.json` (`options::lists::MARKERS_GENERATION`).
    fn refresh_shapes(&mut self) {
        let generation = eden_feeds::options::lists::MARKERS_GENERATION
            .load(std::sync::atomic::Ordering::Relaxed);
        if self.shapes_generation != generation {
            self.shapes = None;
            self.shapes_generation = generation;
        }
    }

    /// The markers file's shapes and the playbooks' drawings on this
    /// map's ground (none outside a map, none in a Domain of Anguish
    /// outpost, none with the In-game rendering module off).
    fn ground_shape_list(&mut self) -> Vec<eden_client::maps::ground_shapes::GroundShape> {
        let Some(map) = self.mission.filter(|_| !self.prefs.world_renderer_off) else {
            return Vec::new();
        };
        let doa_outpost =
            self.mission_map() == 0 && map == eden_client::qol::duping::DOMAIN_OF_ANGUISH;
        self.refresh_shapes();
        let fallback = self.prefs.marker_colour;
        let mut shapes =
            self.shapes
                .get_or_insert_with(markers_file)
                .ground_shapes(map, doa_outpost, fallback);
        // The playbooks' drawings ("Draw playbooks on: Game World"), in the
        // same pipeline (GWToolbox's `GameWorldRenderer`).
        if self.prefs.playbook_draw[2] {
            shapes.extend(eden_client::qol::playbook::ground(&self.playbook));
        }
        shapes
    }

    /// The Vanquish overlay's located foes while it is on (the Vanquish
    /// widget's Ctrl+click line).
    pub fn vanquish_located(&self) -> Option<usize> {
        self.vanquish.located(&self.prefs.vanquish)
    }
}

/// What a compass press asked of the session.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CompassClick {
    /// Target this agent (`ChangeTarget`).
    Target(u32),
    /// Walk the player to this point (`GW::Agents::Move`).
    MoveTo([f32; 2]),
}

impl MapsHud {
    /// The presses' requests since the last call.
    pub fn take_compass_clicks(&mut self) -> Vec<CompassClick> {
        std::mem::take(&mut self.compass_clicks)
    }
}

/// `(+∞, +∞)`: no point.
const NO_POINT: [f32; 2] = [f32::INFINITY; 2];

/// The quest path's primitives for the mission map (and the world map's
/// inset), when its surface switch is on.
fn mission_overlay(
    prefs: eden_client::options::QuestPathPrefs,
    prims: &[eden_client::maps::overlay::OverlayPrim],
) -> &[eden_client::maps::overlay::OverlayPrim] {
    if prefs.mission_map { prims } else { &[] }
}

/// A join's mission map kind for `mission`: the redirect's,
/// else the zone type's rule (`eden_client::instance::join_map`).
pub fn join_mission_map(mission: u32, redirect_map: Option<u32>) -> u32 {
    let kind = map_tables().zone(mission).map_or(0, |z| z.kind);
    eden_client::instance::join_map(redirect_map, kind)
}

impl MapsHud {
    /// Milliseconds on the canvas clock (the millisecond clock: Eden's first call is 0).
    fn clock_ms(&mut self, now: Instant) -> u64 {
        let epoch = *self.epoch.get_or_insert(now);
        u64::try_from(now.saturating_duration_since(epoch).as_millis()).unwrap_or(u64::MAX)
    }

    /// The session's map (`GameJoin::map_id`) and a redirect's
    /// mission map kind (`GameJoin::mission_map`); `None` offline. The
    /// instance type follows (`eden_client::instance::join_map`), then
    /// `409`'s pair ([`MapsHud::settle_instance`]). A new
    /// instance drops the markers and the flag points (Assumed: the server
    /// resends them per instance).
    pub fn set_mission(&mut self, mission: Option<u32>, redirect_map: Option<u32>) {
        let pending = mission.map(|mission| (mission, join_mission_map(mission, redirect_map)));
        if pending != self.pending {
            self.pending = pending;
            self.loaded = None;
        }
        let before = self.instance.map(|i| i.mission);
        self.settle_instance();
        if before != self.instance.map(|i| i.mission) {
            self.drop_heroes();
        }
    }

    /// The current instance: `409`'s pair once it arrived, else the join's.
    /// Both of its words count: the redirect into a guild match names the guild
    /// hall's mission with map 2, and only its `409` names the battle's with 1.
    fn settle_instance(&mut self) {
        let instance = self.pending.map(|join| {
            let (mission, map) = self.loaded.unwrap_or(join);
            Instance { mission, map }
        });
        if self.instance != instance {
            self.markers.clear();
            self.party_point = None;
            for p in self.heroes.values_mut() {
                *p = NO_POINT;
            }
            self.flag_slots.clear();
            self.flagging = Flagging::default();
            self.prop_states.clear();
            self.prop_version = self.prop_version.wrapping_add(1);
            // Assumed: the old map's compass strokes go with it, as the markers
            // do. The exploration grid stays until the new map's `139`/`138`
            // replace it: so the world map keeps its fog through a travel until
            // the loading screen.
            self.strokes = StrokeCanvas::default();
            // `kMapChange` ends the retry (`TravelWindow.cpp`
            // 244–246).
            self.travel_retry.stop();
        }
        self.mission = instance.map(|i| i.mission);
        self.instance = instance;
    }

    /// The session's mission ([`MapsHud::settle_instance`]).
    pub const fn session_mission(&self) -> Option<u32> {
        self.mission
    }

    /// The world map's "Set active quest" picks since the last call,
    /// for the quest log (`crate::world_ui::WorldUi::select_quest`).
    pub fn take_quest_selects(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.world.quest_selects)
    }

    /// The observer mission map's dot presses since the last call,
    /// `(flags, agent)`, for the world UI's selection and viewpoint
    /// (`crate::world_ui::WorldUi::map_dot_pick`).
    pub fn take_dot_picks(&mut self) -> Vec<(u32, u32)> {
        self.mission_map.take_dot_picks()
    }

    /// The drawn map's file and the asset chain
    /// (`crate::map_view`): reads the settings once, starts the continent
    /// bake when the Cartographer is on, and reads the map's ground.
    pub fn set_carto_map(
        &mut self,
        file: Option<u32>,
        source: impl Fn() -> eden_client::maps::cartography::bake::Source,
    ) {
        let profile = eden_base::profile::get();
        if !std::mem::replace(&mut self.carto_loaded, true)
            && let Some(p) = profile
        {
            self.carto.load(p.root());
        }
        // The Options rows rule the settings.
        self.carto.stored.settings = self.prefs.carto;
        if !self.carto.stored.settings.enabled {
            return;
        }
        if let (Some(p), Some(dat)) = (profile, eden_base::profile::game_dat()) {
            let cache = eden_client::setup::cache::cache_dir(p.root());
            self.carto
                .start_bake(source(), &map_tables().zones, cache, &dat);
        }
        self.carto.set_map_file(file, || Some(source()));
    }

    /// The drawn map's file and the asset chain (`crate::map_view`), each
    /// frame: the pathing map's build while a pathing row is on (`pathing`).
    pub fn set_pathing_map(
        &mut self,
        file: Option<u32>,
        source: impl Fn() -> eden_client::maps::cartography::bake::Source,
    ) {
        let on = self.prefs.pathing_compass
            != eden_client::maps::compass::pathing::PathingMode::Off
            || self.prefs.pathing_mission_map
            || self.prefs.pathing_world_map;
        self.pathing.set_map(file, on, &source);
        // The Vanquish overlay's grid reads the same chain; it tracks from the
        // map load, the switch on or off (the switch only shows it).
        let mission_map = self.mission_map();
        self.vanquish.set_map(file, mission_map, true, &source);
        // The walkable terrain's grid, the same chain.
        self.walkable
            .set_map(file, mission_map, self.prefs.terrain.on, &source);
    }

    /// The planner's reader for maps not loaded this session.
    pub fn set_path_source(&mut self, source: eden_pathing::milepath::service::PathSource) {
        self.quest_route.set_path_source(source);
    }

    /// The drawn map's file id, each frame (`crate::map_view`), and its
    /// navmesh and prop tags through `load`, called only when the quest-path
    /// mod or the navmesh overlay is on and the file is new: the planner's `MapLoaded` feed
    /// (`quest_route`). `None`: no map.
    pub fn set_map_file(
        &mut self,
        file: Option<u32>,
        load: impl FnOnce(u32) -> Option<(eden_pathing::PathMap, Vec<(u16, usize)>)>,
    ) {
        let wanted = self.prefs.quest_path.enabled || self.prefs.navmesh_overlay.enabled;
        let Some(file) = file.filter(|_| wanted) else {
            self.quest_route.set_navmesh(None);
            return;
        };
        if self.quest_route.navmesh_file() == Some(file) || self.navmesh_failed == Some(file) {
            return;
        }
        let Some((map, tags)) = load(file) else {
            tracing::warn!(file, "quest path: no navmesh for the map; no routes on it");
            self.navmesh_failed = Some(file);
            self.quest_route.set_navmesh(None);
            return;
        };
        self.quest_route.set_navmesh(Some(quest_route::Navmesh {
            file_id: file,
            map: Arc::new(map),
            // The map's prop tag table (tag to prop index), by the rule the
            // session's navmesh shares.
            tags: eden_pathing::blocked::tag_table(tags),
        }));
    }

    /// The Vanquish overlay's navigation, each frame: the mission map's menu
    /// picks, then its goal as `(point, mission)`, which stands in for the
    /// custom marker this frame and draws through the quest path, the mod
    /// on or not; the goal takes the marker's turn while it shows. OURS
    /// by design: the saved marker's prefs are never written.
    fn vanquish_nav_goal(&mut self) -> Option<([f32; 2], u32)> {
        for on in std::mem::take(&mut self.mission_map.vanquish_nav) {
            self.vanquish.navigate(on);
        }
        let goal = self.vanquish.nav_goal().zip(self.shown_mission());
        if goal.is_some() {
            if !self.nav_had_turn {
                self.quest_route.marker_placed(self.active_quest);
                self.nav_had_turn = true;
            }
            let q = &mut self.prefs.quest_path;
            q.enabled = true;
            q.compass = true;
            q.mission_map = true;
        } else if std::mem::take(&mut self.nav_had_turn) {
            self.quest_route.marker_removed();
        }
        goal
    }

    /// The custom marker's goal (`eden_client::maps::marker`), if one
    /// is placed: its point on the session's zone, else its zone. `map` is
    /// the map rect query.
    /// With the marker's point in the session map's game
    /// units (the goal's is in its own zone's).
    fn marker_goal(
        &self,
        map: Option<[f32; 4]>,
    ) -> Option<(eden_client::quest_path::QuestGoal, Option<[f32; 2]>)> {
        use eden_client::maps::marker::{CustomMarker, Here};
        let marker = CustomMarker::from_prefs(true, self.prefs.quest_path.marker?)?;
        let here = self
            .shown_mission()
            .zip(map)
            .map(|(mission, [x0, y0, x1, y1])| Here {
                mission,
                mission_map: self.mission_map(),
                query: Rect4f { x0, y0, x1, y1 },
            });
        // Another zone's marker becomes a point there once a route
        // read that map's game rect (its legs carry it), so the next route
        // walks the last map to the marker.
        let route = &self.quest_route;
        let rect_of = |map: u32| {
            route
                .map_rect(map)
                .map(|[x0, y0, x1, y1]| Rect4f { x0, y0, x1, y1 })
        };
        let zones = &map_tables().zones;
        let goal = marker.goal(zones, here, &rect_of)?;
        Some((goal, here.and_then(|h| marker.here_point(zones, h))))
    }

    /// The world map's marker menu picks: the marker's four prefs, written
    /// for the Options model (persisted, local only), and the controller told
    /// (GWToolbox's `SetCustomQuestMarker(pos, true)` / `({0, 0})`).
    fn marker_actions(&mut self) {
        use eden_client::options::MARKER_PREFS;
        let mut actions = std::mem::take(&mut self.world.marker_actions);
        actions.append(&mut self.mission_map.marker_actions);
        for action in actions {
            // The user's own marker ends the Vanquish navigation (GWToolbox
            // `OnCustomMarkerChanged`).
            self.vanquish.user_marker_changed();
            let values = match action {
                world::menu::MarkerAction::Place(m) => {
                    self.quest_route.marker_placed(self.active_quest);
                    // Next frame's goal; a marker on another map shows none.
                    self.quest_stars.hush();
                    self.quest_stars
                        .set(eden_client::quest_path::CUSTOM_MARKER, [m.at.x, m.at.y]);
                    let [w, x, y] = m.to_prefs();
                    [1, w, x, y]
                }
                world::menu::MarkerAction::Remove => {
                    self.quest_route.marker_removed();
                    [0, 0, 0, 0]
                }
            };
            for (pref, value) in MARKER_PREFS.into_iter().zip(values) {
                self.pref_writes.push((PrefId::Eden(pref), value));
            }
            // The model comes back next frame; this frame's copy follows now.
            let [on, w, x, y] = values;
            self.prefs.quest_path.marker = (on != 0).then_some([w, x, y]);
        }
    }

    /// The mission the maps show: the session's, unless the drawn map is not
    /// its ([`MapsHud::foreign_map`]).
    fn shown_mission(&self) -> Option<u32> {
        self.mission.filter(|_| !self.foreign_map)
    }

    /// The instance type: the instance's type, or [`MISSION_MAP`]
    /// offline.
    pub fn mission_map(&self) -> u32 {
        self.instance.map_or(MISSION_MAP, |i| i.map)
    }

    /// The session's instance (mission, mission map kind) for the map load's
    /// sound mission and event ids (`crate::audio`); `None` offline.
    pub const fn instance(&self) -> Option<Instance> {
        self.instance
    }

    /// Whether the water's reflection may draw the agents: only when the
    /// instance type is 1 and the mission flags hold `0x20000`. `None` offline
    /// (no session: Eden keeps its earlier reflection, OURS).
    pub fn reflect_agents(&self) -> Option<bool> {
        let instance = self.instance?;
        let mission = u16::try_from(self.mission?).ok()?;
        let (missions, _) = eden_base::game_tables::exe_tables();
        let flags = missions.kind_flags(mission).map_or(0, |(_, flags)| flags);
        Some(
            instance.map == eden_client::instance::EXPLORABLE
                && flags & MISSION_FLAG_REFLECT_AGENTS != 0,
        )
    }

    /// The session instance's type in the name filters' form; `None`
    /// offline (the name tags' input, `eden_base::world_types::NameContext`).
    pub fn instance_map(&self) -> Option<eden_client::agent_text::filter::MissionMap> {
        self.instance.map(Instance::filter_map)
    }

    /// The marker `(id)`'s game position, if the
    /// marker (`141`) is known.
    pub fn marker_point(&self, id: u32) -> Option<[f32; 2]> {
        self.markers
            .iter()
            .find(|&(m, _)| m == id)
            .map(|(_, m)| m.pos)
    }

    /// The prebuilt flag for the world map (the join's played
    /// character is a `PvP` one).
    pub fn set_prebuilt(&mut self, prebuilt: bool) {
        self.world.prebuilt = prebuilt;
    }

    /// The guild table's reads (the guild's GUID),
    /// each frame.
    pub fn set_guild(&mut self, guild: eden_session::session_world::GuildView) {
        self.world.guild = guild;
    }

    /// The character's learnt skills (`None` before the
    /// link's), for the world map's `hide_captured_elites`.
    pub fn set_learned_skills(&mut self, skills: Option<Vec<u32>>) {
        self.elites.set_learned(skills);
    }

    /// Every map's mission, vanquish and unlocked bits
    /// (`StoC 148`, `250`, `153`), for GWToolbox's Completion window.
    pub const fn completion_bits(&self) -> &eden_client::maps::world_map::icons::MissionBits {
        self.world.bits()
    }

    /// `/tp outpost`'s `GamePosToWorldMap(player)`
    /// (`TravelWindow.cpp` 819–826) at the last frame; `None` offline or
    /// without the agent or the zone's rect.
    pub const fn travel_player_location(&self) -> Option<[f32; 2]> {
        self.player_wm
    }

    /// `/custommarker` (`QuestModule::SetCustomQuestMarker`):
    /// `clear` removes the marker; a point places it on the current zone's
    /// world-map world, as the menu's "Place Marker" does (handled with the
    /// menu's picks). **OURS**: GWToolbox's command does not make it the
    /// active quest (`set_active` false); Eden's marker is always the
    /// active goal. Nothing without a zone.
    pub fn custom_marker_command(&mut self, arg: eden_client::qol::cmds_part2::MarkerArg) {
        use eden_client::maps::marker::CustomMarker;
        use eden_client::qol::cmds_part2::MarkerArg;
        let action = match arg {
            MarkerArg::Clear => world::menu::MarkerAction::Remove,
            MarkerArg::At([x, y]) => {
                let Some(world) = self
                    .shown_mission()
                    .and_then(|m| map_tables().zone(m))
                    .map(|z| z.world)
                else {
                    tracing::info!("/custommarker: no zone");
                    return;
                };
                world::menu::MarkerAction::Place(CustomMarker {
                    world,
                    at: eden_client::maps::world_map::WorldMapPos { x, y },
                })
            }
        };
        self.world.marker_actions.push(action);
    }

    /// The world map is open and opaque (`world::WorldMapHost::opaque`):
    /// the game keys stop but [`world::OPAQUE_MAP_ACTIONS`].
    pub fn world_map_opaque(&self) -> bool {
        self.world.opaque()
    }

    /// The world map's gamepad input guide rows (none while the pad is not
    /// the input).
    pub fn set_pad_guide(
        &mut self,
        rows: Vec<eden_client::keybinds::gamepad::input_guide::GuideRow>,
    ) {
        self.world.pad_guide = rows;
    }

    /// A notify the world UI left unclaimed: the world map's own controls
    /// take their presses (`world::WorldMapHost::notify`).
    pub fn notify(&mut self, n: eden_ui::game::Notify) {
        if self.travel_warning.notify(n) {
            return;
        }
        // Its close box and Wiki buttons.
        if self.faction.notify(n) {
            return;
        }
        self.world.notify(n);
    }

    /// The panel's "Hard mode" presses since the last
    /// call, for the party (`CtoS` hard mode).
    pub fn take_hard_mode(&mut self) -> Vec<bool> {
        std::mem::take(&mut self.hard_mode_presses)
    }

    /// The prefs the maps changed since the last call, for the Options
    /// model (window visibility and flag prefs).
    pub fn take_pref_writes(&mut self) -> Vec<(PrefId, u32)> {
        std::mem::take(&mut self.pref_writes)
    }

    /// The mission map window's title hotkey
    /// (`mission::MissionMapHost::set_hotkey`).
    pub fn set_mission_hotkey(&mut self, key: Option<eden_ui::game::text::LabelText>) {
        self.mission_map.set_hotkey(key);
    }

    /// `OpenWorldMap` (`world::OPEN_WORLD_MAP`): opens or closes the map.
    /// `OpenMissionMap` (`mission::OPEN_MISSION_MAP`): opens or closes the
    /// mission map window.
    pub fn toggle_mission_map(
        &mut self,
        tree: &mut Tree,
        view: Option<&TagView>,
        map: Option<[f32; 4]>,
    ) {
        let inputs = self.mission_inputs(view, map);
        let explorable = self.mission_map() != 0;
        self.mission_map.sync_flags(
            self.prefs.hero_numbers,
            explorable,
            self.party_point.unwrap_or(NO_POINT),
            &self.heroes,
        );
        let layers = mission::LayerInputs {
            markers: &self.markers,
            fog: fog_of(&self.cartography),
            party: self.party_point.unwrap_or(NO_POINT),
            heroes: &self.heroes,
            quest: self
                .active_quest
                .and_then(|id| Some((id, *self.quest_points.get(&id)?))),
            // The dots follow at the next frame.
            dots: &[],
            viewpoint: None,
            overlay: mission_overlay(self.prefs.quest_path, &self.quest_route.prims),
            playbook: &[],
            frontier: &[],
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
            // The rings, pings and drawings follow at the next frame.
            range_circles: &[],
            range_extra: &[],
            strokes: None,
            symbols: None,
        };
        // With the world map open, the mission map key is its inset's, or
        // does nothing.
        let (taken, inset) = self.world.toggle_inset(
            tree,
            map_tables(),
            world::InsetInputs {
                s: inputs,
                l: layers,
                zoom: &mut self.mission_map.zoom,
            },
        );
        if let Some(open) = inset {
            self.pref_writes.push((
                PrefId::Flag(eden_client::options::flag::MISSION_MAP_INSET),
                u32::from(open),
            ));
        }
        if !taken {
            self.mission_map.toggle(tree, map_tables(), inputs, &layers);
        }
    }

    /// The mission map's session inputs, from the tag view.
    fn mission_inputs(
        &self,
        view: Option<&TagView>,
        map: Option<[f32; 4]>,
    ) -> mission::MissionInputs {
        let p = player_sample(view, map);
        // An observer's arrow sits at the camera's eye.
        let agent = if self.observing {
            view.map(|v| GamePos {
                x: v.camera.eye[0],
                y: v.camera.eye[1],
            })
        } else {
            p.agent.map(|a| a.pos)
        };
        mission::MissionInputs {
            mission: self.shown_mission(),
            map: self.mission_map(),
            agent,
            observer: self.observing,
            camera: p.camera,
            query: p.map_rect,
        }
    }

    pub fn toggle_world_map(
        &mut self,
        tree: &mut Tree,
        view: Option<&TagView>,
        map: Option<[f32; 4]>,
    ) {
        let player = player_sample(view, map);
        self.world.selected = self
            .active_quest
            .and_then(|id| self.quest_maps.get(&id).copied());
        self.world.mission_map = self.mission_map();
        self.world.toggle(
            tree,
            map_tables(),
            self.shown_mission(),
            player,
            self.prefs.inset,
        );
    }
}

impl MapsHud {
    /// The world map bench's exploration grid
    /// (`ingame_shot`): Tyria's 256 x 288 cells, a band explored, as a
    /// session's `139` / `138` / `140` would leave it.
    pub fn bench_fog(&mut self) {
        let mut fog = Cartography::default();
        if fog.init_start([256, 288], 0).is_ok() {
            fog.init(&[]);
        }
        for y in 100..140 {
            for x in (40..200).step_by(2) {
                fog.update([x, y], 1, [0, 0, 8192, 9216]);
            }
        }
        self.cartography = fog;
    }
}

/// The exploration grid the maps draw their fog with, once one arrived.
fn fog_of(cartography: &Cartography) -> Option<&Cartography> {
    cartography.has_grid().then_some(cartography)
}

pub mod carto;
pub mod district;
pub mod dots;
pub mod elites;
pub mod flags;
pub mod frame;
pub mod mission;
mod pathing;
pub mod prefs;
pub mod pump;
pub mod quest_route;
mod quest_stars;
pub mod ribbon;
pub mod skill_rings;
mod strip;
pub mod travel;
pub mod vanquish;
pub mod wiki;
// GWToolbox's Faction Leaderboard window's host.
mod faction;
// GWToolbox's Danger Rings on the ground.
pub mod danger_rings;
// GWToolbox's navmesh overlay on the ground.
pub mod navmesh_overlay;
// The "draw on terrain" shapes.
pub mod ground_shapes;
// GWToolbox's Loot Beacons in the world.
pub mod loot_beacons;
// The in-world overlays fed for a headless map shot.
pub mod overlay_shot;
/// The fog over a tile's world-map rect, when a grid has arrived; `None`
/// (all explored) offline or before the `139`.
pub fn fog_grid(fog: Option<&Cartography>, wm: [f32; 4]) -> Option<FogGrid> {
    let (cells, alpha) = fog?.alpha_grid(wm);
    Some(FogGrid { cells, alpha })
}

pub mod travel_warning;
// The world map's tile thread and fog grids.
pub mod tiles;

pub mod world;

/// GWToolbox's `Markers.json` format in Eden's
/// local data folder (OURS; as for the builds
/// files: Eden's own copy, never GWToolbox's), at most
/// `builds::json::MAX_INPUT` bytes; none, unreadable or a test build: no
/// shapes.
fn markers_file() -> eden_client::maps::shapes::Shapes {
    // One reader with the editor's.
    eden_feeds::options::lists::read_markers()
}
