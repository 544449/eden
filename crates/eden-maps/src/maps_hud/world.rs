//! The world map on the world's game layer: the client's view model
//! (`eden_client::maps::world_map::WorldMapView`) driven by the frame's mouse
//! (`eden_ui::game::world_map`), its tiles from the exe's tables and the
//! archive, and the player icon with its fades. Opened and closed by the
//! bound action `0x8c` (`OpenWorldMap`; [`OPEN_WORLD_MAP`]).
//!
//! The location tags draw with their hover frames (the pointer between
//! presses, read each tick) and their blinking layers
//! (`eden_client::maps::world_map::icons::blink_opacity`). A press on an enabled
//! tag is the tag's: a single click opens the info panel
//! (`eden_ui::game::world_map_info`), a double click asks to travel; the
//! panel's Travel asks too, Cancel closes it, a zoom-out hides it.
//!
//! The open and close fade the frame over 0.3 s (from opacity 0 to 1 to open, 1
//! to 0 to close, the frame destroyed at the end; a reopen while closing turns
//! the same frame back). The view's opacity is the frame's, which the tree
//! applies to the frame's draws.
//!
//! **OURS:** the info panel and the inset close at once with the map, not with
//! its fade; the continent is the session mission's world (the last unobserved
//! mission: Eden never observes); the continent's missions are every zone row
//! of that world in index order (assumed); clicks are never blocked; the
//! wheel always scrolls; a tag click fires on the press
//! (assumed); the travel tuple's territory and language are the preferred
//! district type's on the session's inputs ([`WorldMapHost::preferred`]: the
//! account's prefs 4/3, the current and home territories, `409`'s language) and
//! a double click's district is 0. **Travel is sent**: a mission request is
//! `CtoS 177 {map, territory, district, language, 1}` through
//! `super::MapsHud::take_orders`; a guild hall's is `CtoS 176 {guild GUID, 1}`.
//! The guild-hall tag kept is the session guild table's hall
//! (`eden_link::guild`): without a guild every guild hall's tag is culled, as
//! the client's are, so its travel cannot be asked. The map closes 0.5 s later
//! as the client does.
//!
//! The tags carry their name labels (`TagDraw::label`, green for the
//! selected quest's map, [`WorldMapHost::selected`]); a landmark's panel
//! lists the port list's ports, and the same list decides whether landmark tags
//! exist at all.
//!
//! Eden-original wiring; the rules are `eden_client::maps::world_map`'s.

use std::collections::HashMap;
use std::time::Instant;

use eden_client::keybinds::KeyAction;
use eden_client::maps::cartography::Cartography;
use eden_client::maps::marker::{self, CustomMarker, RightClick};
use eden_client::maps::overlay::OverlayPrim;
use eden_client::maps::pathing_overlay::PathingOverlay;
use eden_client::maps::world_map::art_fade::ArtFades;
use eden_client::maps::world_map::district;
use eden_client::maps::world_map::draw::TagDraw;
use eden_client::maps::world_map::icons::{MissionBits, blink_opacity, blink_start};
use eden_client::maps::world_map::ports::{ALL_CHAPTERS, PortInputs, port_list};
use eden_client::maps::world_map::tables::MapTables;
use eden_client::maps::world_map::{
    Fade, PlayerSample, Rect4f, TagContext, TagEnvironment, ViewState, WorldInputs, WorldMapPos,
    WorldMapView, inset_rect, mission_tag_flags,
};
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::StringKey;
use eden_ui::game::widgets::scroll_bar::WHEEL_DETENT;
use eden_ui::game::world_map::{
    ControlsSpec, MapControl, MapMenu, MapMenuPoll, WorldMap, WorldMapControls, WorldMapInput,
};
use eden_ui::game::world_map_info::{MapInfo, MapInfoAction};
use eden_ui::game::{Notify, Rect, Resources, TextureRef, Tree};

use super::mission::{Inset, LayerInputs, MissionInputs};
use info::{info_view, open_info, preferred_district, resolved, territory_word};
use markers::QuestMark;
use menu::{
    MENU_PLACE, MENU_REMOVE, MENU_SET_ACTIVE, MENU_TRAVEL, MENU_WIKI, MarkerAction, OpenMenu,
    marker_entries, quest_entries,
};
use overlays::{
    CartoProjected, WorldPathing, mod_fills, mod_lines, place_pathing, place_vanquish,
    project_carto, routing_status,
};
use picture::{Frontier, overlay, picture, world_strips};
use tags::{capture_emblem_file, hit_tag, layer_quads, tag_icon, tag_labels};

pub mod info;
pub mod markers;
pub mod menu;
pub mod overlays;
pub mod picture;
pub mod tags;

/// `OpenWorldMap` (key M, action `0x08c`).
pub const OPEN_WORLD_MAP: KeyAction = KeyAction(0x8c);

/// The bound actions that still work while the map is opaque;
/// every other key does nothing:
/// - `0x8c` `OpenWorldMap`;
/// - `0x12e`, the gamepad back, which toggles the map;
/// - `0x87` (Log Out), `0x8d` and `0xc1` (Options);
/// - `0xae` (Screenshot) and `0xbb`;
/// - `0xb6` (`OpenMissionMap`, the inset) and `0x13a` (zoom).
///
/// Escape is not an action here: it reaches the map's Close, the cancel
/// button. Retail: only M, Esc, F11 and F12 still work,
/// and so does the mouse.
pub const OPAQUE_MAP_ACTIONS: [KeyAction; 9] = [
    OPEN_WORLD_MAP,
    KeyAction(0x12e),
    KeyAction(0x87),
    KeyAction(0x8d),
    KeyAction(0xc1),
    KeyAction(0xae),
    KeyAction(0xbb),
    KeyAction(0xb6),
    KeyAction(0x13a),
];
/// The wheel's flags: the gamepad cursor's bit, which lets it scroll.
const WHEEL_FLAGS: u32 = 2;

/// The right button: its drag scrolls
/// the zoomed-in map, its click opens the marker menu.
pub const RIGHT_BUTTON: u32 = 2;

/// A running frame fade.
#[derive(Clone, Copy, Debug)]
struct Fading {
    fade: Fade,
    elapsed: f32,
}

impl Fading {
    fn value(&self) -> f32 {
        if self.fade.seconds <= 0.0 {
            return self.fade.to;
        }
        let k = (self.elapsed / self.fade.seconds).clamp(0.0, 1.0);
        self.fade.from + (self.fade.to - self.fade.from) * k
    }
}

/// One open map.
#[derive(Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about the open map, not a mode"
)]
struct Open {
    ui: WorldMap,
    /// Close, Leave Guild Hall, Mission Map and the title.
    controls: WorldMapControls,
    /// The elite filters' button and panel, while the
    /// markers' switch is on.
    elite_ui: Option<eden_ui::game::world_map::EliteFilters>,
    /// …and its button was pressed since the last frame.
    elite_pressed: bool,
    /// Their presses since the last frame (the tree's `Activated`).
    pressed: Vec<MapControl>,
    view: WorldMapView,
    missions: Vec<u32>,
    mission: u32,
    size: [f32; 2],
    icon: Option<Fading>,
    seen_fade: Option<Fade>,
    icon_alpha: f32,
    tag: Option<Fading>,
    seen_tag_fade: Option<Fade>,
    tag_alpha: f32,
    last: Instant,
    /// The tags as last drawn (the press hit-test reads them).
    tags: Vec<TagDraw>,
    /// Seconds since the map opened (the blink clock).
    clock: f32,
    /// Per blinking tag, the clock when it began to blink.
    blinks: HashMap<u32, f32>,
    /// The location info panel and, on a landmark, its ports.
    info: Option<(MapInfo, Vec<u32>)>,
    /// Presses the tree reported (a key's default / cancel button),
    /// for the info panel's buttons at the next frame.
    info_presses: Vec<eden_ui::game::FrameId>,
    /// The view was zooming or zoomed out last frame (the zoom-out's
    /// fade of the info panel runs once, at its start).
    was_zooming_out: bool,
    /// The exe's mission names.
    names: MissionNames,
    /// The port list of the world is not empty (whether landmark tags show).
    has_ports: bool,
    /// The mission-map inset, and whether opening the map asked for it (pref
    /// flag `0x46` in instance mode with an icon).
    inset: Option<Inset>,
    inset_pending: bool,
    /// The inset's tinted marker icons.
    tinted: HashMap<(u32, u8), TextureRef>,
    /// The detail chunks' fade-in.
    chunk_fades: eden_client::maps::world_map::draw::ChunkFades,
    /// The tags' art cross-fades (OURS, `ArtFades`).
    art_fades: ArtFades,
    /// The map frame's own cursor art (`eden_client::maps::cursor`),
    /// kept across a running zoom.
    map_cursor: Option<u32>,
}

/// The inset's session inputs, from `super::MapsHud`.
pub struct InsetInputs<'a> {
    /// The mission map's session inputs.
    pub s: MissionInputs,
    /// Its layers' inputs.
    pub l: LayerInputs<'a>,
    /// The shared context zoom.
    pub zoom: &'a mut f32,
}

/// The world map host.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each a per-frame input the host is handed"
)]
pub struct WorldMapHost {
    open: Option<Open>,
    /// The tile thread and the fog grids, kept across
    /// opens.
    tiles: super::tiles::TileCache,
    /// The frame of a closed map while it fades out, with its controls.
    closing: Option<(WorldMap, WorldMapControls)>,
    /// The user's Mission Map press set pref flag `0x46` to this
    /// ([`Self::take_inset_pref`]).
    inset_pref: Option<bool>,
    /// The client's last good player position.
    last_good: WorldMapPos,
    /// `StoC 148`'s mission bits.
    bits: MissionBits,
    /// `bits.unlocked` per mission, for the tag flags.
    unlocked: Vec<bool>,
    /// The selected challenge's mission: the selected quest's map
    /// (`super::MapsHud` sets it each frame).
    pub selected: Option<u32>,
    /// The instance type (`super::MapsHud::mission_map`, set each frame).
    pub mission_map: u32,
    /// The capture boundary (`StoC 283`), once one arrived.
    pub capture_boundary: Option<u32>,
    /// The gamepad input guide's rows (none while the pad is not the
    /// input; the map view sets them each frame).
    pub pad_guide: Vec<eden_client::keybinds::gamepad::input_guide::GuideRow>,
    /// The capture table (`StoC 282` / `283`), the
    /// held towns' alliance emblems.
    pub captures: eden_client::maps::world_map::capture::CaptureTable,
    /// The frontier's control points and strips,
    /// rebuilt when the points change.
    pub frontier: Frontier,
    /// The Cartographer overlay (`super::carto`).
    pub carto: super::carto::CartoDraw,
    /// Its quads and points as last projected, under the
    /// overlay and the view (rect, frame size) they were projected with.
    carto_projected: Option<CartoProjected>,
    /// The hard mode (`StoC 446`, `super::MapsHud::pump_party`).
    pub hard: bool,
    /// The travel requests since `super::MapsHud::take_orders`.
    pub travel: Vec<eden_client::maps::world_map::TravelRequest>,
    /// The prebuilt flag: the played character is a `PvP` one
    /// (`super::MapsHud::set_prebuilt`, from the join).
    pub prebuilt: bool,
    /// The guild table's reads (`super::MapsHud::set_guild`): the travel's
    /// `Guid` and the one guild hall that keeps its tag.
    pub guild: eden_session::session_world::GuildView,
    /// The info panel's `{territory, language, district}` from its district
    /// list (`super::district`, set each frame): the panel's Travel.
    pub panel_district: Option<district::District>,
    /// The preferred district type's session inputs (`super::district`,
    /// set each frame); `None` in the shots.
    pub preferred: Option<district::PreferredInputs>,
    /// Map-mod primitives (the quest path, `super::quest_route`; set each
    /// frame, empty with its world-map switch off).
    pub overlay: Vec<OverlayPrim>,
    /// The selected quest's point on the world map, world-map
    /// units; the custom marker's own point while it is the
    /// active goal. Set each frame.
    pub quest_point: Option<eden_client::maps::world_map::WorldMapPos>,
    /// The player's world-map point, for the quest point's fade (set each
    /// frame).
    pub quest_player: Option<eden_client::maps::world_map::WorldMapPos>,
    /// The quest point's spin angle.
    quest_angle: f32,
    /// A cross-map quest route is in flight (`super::quest_route`, set each
    /// frame): the "Calculating path..." line.
    pub routing: bool,
    /// The session map's pathing overlay while its world map row is on
    /// (`super::pathing`; set each frame; OURS).
    pub pathing: Option<std::sync::Arc<PathingOverlay>>,
    /// Its style (set each frame).
    pub pathing_style: super::pathing::PathingStyle,
    /// It projected into the current zone ([`WorldPathing`]).
    pathing_projected: Option<WorldPathing>,
    /// The Vanquish overlay while its world map row is on (set each frame).
    pub vanquish: Option<super::vanquish::WorldVanquish>,
    /// Its static layer in the zone's world-map units, with the source it
    /// was projected from.
    vanquish_projected: Option<overlays::VanquishProjected>,
    /// The custom marker's menu is offered (the quest-path mod is on; set
    /// each frame).
    pub marker_menu: bool,
    /// A custom marker is placed (set each frame): the menu offers Remove.
    pub marker_placed: bool,
    /// The right press in progress (`eden_client::maps::marker`).
    right: RightClick,
    /// The open context menu and the world-map point it was opened on.
    menu: Option<OpenMenu>,
    /// The marker changes since `super::MapsHud` last took them.
    pub marker_actions: Vec<MarkerAction>,
    /// The quest menu is offered (`EdenPref::WorldMapQuestMenu`; set each frame).
    pub quest_menu: bool,
    /// The quest log's quests as `(id, mapTo)`, the active one first (set
    /// each frame): a right click on a tag whose zone is a quest's `mapTo`
    /// opens that quest's menu.
    pub quests: Vec<(u32, u32)>,
    /// "Set active quest" picks since `super::MapsHud` last took them.
    pub quest_selects: Vec<u32>,
    /// "Travel to nearest outpost" picks (the quest's `mapTo`).
    pub quest_travels: Vec<u32>,
    /// "Guild Wars Wiki" picks (the quest id).
    pub quest_wikis: Vec<u32>,
    /// The Cartographer's menu picks since
    /// `super::MapsHud` last took them.
    pub carto_actions: Vec<super::carto::CartoAction>,
    /// The elite capture locations to draw, as (row of
    /// `ELITE_BOSSES`, the skill's icon; its profession frame's ARGB
    /// when `color_elite_icons_by_profession` gives one), on any continent
    /// (`super::elites`, set when the settings change).
    pub elites: Vec<(usize, u32, Option<u32>)>,
    /// …the marker under the pointer at the last frame.
    pub elite_hover: Option<super::elites::EliteHover>,
    /// …and its text, once `super::elites` made it (a frame later).
    pub elite_tip: Option<(usize, [Option<StringKey>; super::elites::ELITE_TIP_LINES])>,
    /// The settings now (`super::elites`, each frame):
    /// the filter button shows while their switch is on, the panel opens
    /// on them.
    pub elite_settings: eden_client::maps::world_map::elites::Settings,
    /// The wheel zooms between the two states (OURS) rather
    /// than panning (the client's).
    pub wheel_zoom: bool,
    /// …and what the panel's check boxes made of them since
    /// `super::MapsHud` last took it.
    pub elite_write: Option<eden_client::maps::world_map::elites::Settings>,
    /// The Cartographer's switch now (set each frame).
    pub cartographer: bool,
    /// "Show all areas" (`showing_all_outposts`, set
    /// each frame): every tag drawn as unlocked.
    pub show_all: bool,
    /// The panel's map switches pressed since
    /// `super::MapsHud` last took them (Cartographer, Show all areas, Hard
    /// mode).
    pub panel_writes: Vec<(eden_ui::game::world_map::MapSwitch, bool)>,
    /// The panel's locked-area and quest-marker settings
    /// (set each frame).
    pub panel_prefs: PanelPrefs,
    /// The log's other quests, for "Show quest markers
    /// for all quests" (set each frame; empty with the switch off).
    pub other_quests: Vec<QuestMark>,
}

/// GWToolbox's world map panel's locked-area and
/// quest-marker settings (`EdenPref::WorldMap{HighlightLocked, LockedColour,
/// AllQuests, QuestColours, QuestOtherColour, QuestActiveColour}`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent check boxes mirrored from their prefs, one field each"
)]
pub struct PanelPrefs {
    /// `highlight_locked_areas`.
    pub highlight_locked: bool,
    /// `locked_area_highlight_color`, `0xAARRGGBB`.
    pub locked_colour: u32,
    /// The quest module's `draw_quest_path_on_world_map`
    /// (`EdenPref::QuestPathWorldMap`).
    pub quest_path: bool,
    /// `showing_all_quests`.
    pub all_quests: bool,
    /// `apply_quest_colors`.
    pub quest_colours: bool,
    /// The Playbooks window's `draw_on_world_map`
    /// (`EdenPref::PlaybookDrawWorldMap`).
    pub playbooks: bool,
    /// "Show toolbox minimap lines" (`EdenPref::WorldMapToolboxLines`).
    pub toolbox_lines: bool,
    /// The other quests' tint, `0xAARRGGBB`.
    pub other_colour: u32,
    /// The active quest's tint, `0xAARRGGBB`.
    pub active_colour: u32,
}

/// The inputs of one message.
#[allow(
    clippy::too_many_arguments,
    reason = "the message's inputs, each named"
)]
fn inputs<'a>(
    tables: &'a MapTables,
    missions: &'a [u32],
    mission: u32,
    player: PlayerSample,
    unlocked: &'a [bool],
    selected: Option<u32>,
    mission_map: u32,
    has_ports: bool,
    guild_hall: u32,
    prebuilt: bool,
) -> WorldInputs<'a> {
    WorldInputs {
        zones: &tables.zones,
        world_missions: missions,
        mission,
        mission_map,
        observer: false,
        player,
        tag_context: TagContext { unlocked, selected },
        tag_environment: TagEnvironment {
            has_ports,
            kept_guild_hall: Some(guild_hall).filter(|&h| h != eden_link::guild::NO_HALL_MISSION),
            prebuilt,
        },
    }
}

/// The port list of `world` with Eden's session inputs (`ports`' OURS).
fn ports(tables: &MapTables, world: u32, unlocked: &[bool], prebuilt: bool) -> Vec<u32> {
    port_list(
        &tables.zones,
        world,
        &PortInputs {
            observer: false,
            prebuilt,
            chapters: ALL_CHAPTERS,
            unlocked,
        },
    )
}

impl WorldMapHost {
    /// The world map is open.
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// "Show all areas" (`ShowAllOutposts`'s; assumed to act on the client's
    /// locked test): the tags' unlocked bits all set, `None` with the switch
    /// off (the real bits). Travel and the info panel keep the real bits.
    pub(super) fn tag_unlocked(&self, tables: &MapTables) -> Option<Vec<bool>> {
        self.show_all
            .then(|| vec![true; tables.zones.len().max(self.unlocked.len())])
    }

    /// `GetIsMapUnlocked(m)`: `StoC 148`'s unlocked bit (and `153`'s).
    pub fn is_unlocked(&self, mission: u32) -> bool {
        usize::try_from(mission)
            .ok()
            .and_then(|i| self.unlocked.get(i).copied())
            .unwrap_or(false)
    }

    /// The mission bits (`StoC 148`, `250`), for the completed-mission
    /// prompt (`crate::maps_hud::MapsHud::mission_bits_here`).
    pub const fn bits(&self) -> &MissionBits {
        &self.bits
    }

    /// `StoC 148` arrived: the icons and the tag flags follow it.
    pub fn set_bits(&mut self, bits: MissionBits, missions: usize) {
        self.unlocked = bits.unlocked_flags(missions);
        let vanquish = std::mem::take(&mut self.bits.vanquish);
        let challenges = std::mem::take(&mut self.bits.challenges);
        self.bits = MissionBits {
            vanquish,
            challenges,
            ..bits
        };
    }

    /// `StoC 153` (the mission unlock `(m, …)`):
    /// `m`'s bit set in the unlocked array, the array grown to it (a later
    /// `148` replaces the arrays, as [`Self::set_bits`]).
    pub fn unlock(&mut self, mission: u32, missions: usize) {
        /// Bits per word of the array.
        const WORD_BITS: u32 = 32;
        #[allow(clippy::integer_division, reason = "the mission's word")]
        let Ok(word) = usize::try_from(mission / WORD_BITS) else {
            return;
        };
        if self.bits.unlocked.len() <= word {
            self.bits.unlocked.resize(word.saturating_add(1), 0);
        }
        if let Some(w) = self.bits.unlocked.get_mut(word) {
            *w |= 1u32 << (mission % WORD_BITS);
        }
        self.unlocked = self.bits.unlocked_flags(missions);
    }

    /// `StoC 250`: the vanquish bits.
    pub fn set_vanquish(&mut self, words: Vec<u32>) {
        self.bits.vanquish = words;
    }

    /// `StoC 251`: `mission`'s vanquish bit set, the words grown to it.
    pub fn add_vanquish(&mut self, mission: u16) {
        /// Bits per word of the array.
        const WORD_BITS: u16 = 32;
        #[allow(clippy::integer_division, reason = "the mission's word")]
        let word = usize::from(mission / WORD_BITS);
        if self.bits.vanquish.len() <= word {
            self.bits.vanquish.resize(word.saturating_add(1), 0);
        }
        if let Some(w) = self.bits.vanquish.get_mut(word) {
            *w |= 1u32 << (mission % WORD_BITS);
        }
    }

    /// `StoC 75`: the completed-challenge bits.
    pub fn set_challenges(&mut self, words: Vec<u32>) {
        self.bits.challenges = words;
    }

    /// `OpenWorldMap`: opens the map on the session mission's continent, or
    /// closes it. Without a mission or tables nothing opens. `inset_pref` is
    /// pref flag `0x46`: the inset opens at once when the map offers it.
    #[allow(
        clippy::too_many_lines,
        reason = "OpenWorldMap's one build of the Open state, field by field"
    )]
    pub fn toggle(
        &mut self,
        tree: &mut Tree,
        tables: &MapTables,
        mission: Option<u32>,
        player: PlayerSample,
        inset_pref: bool,
    ) {
        if let Some(open) = self.open.take() {
            self.last_good = open.view.last_good_position();
            // The close fades the frame out (`WorldMap::fade_out`); the panel
            // and the inset go now, the frame when its fade ends.
            if let Some((info, _)) = open.info {
                info.close(tree);
            }
            if let Some(inset) = open.inset {
                inset.close(tree);
            }
            if let Some(elite_ui) = open.elite_ui {
                elite_ui.close(tree);
            }
            open.ui.fade_out(tree);
            self.closing = Some((open.ui, open.controls));
            return;
        }
        let Some((mission, zone)) = mission.and_then(|m| Some((m, tables.zone(m)?))) else {
            return;
        };
        let world = zone.world;
        let Some(bounds) = tables.world(world).map(|w| w.bounds) else {
            return;
        };
        let missions: Vec<u32> = tables
            .zones
            .iter()
            .zip(0u32..)
            .filter(|(z, _)| z.world == world)
            .map(|(_, m)| m)
            .collect();
        let has_ports = !ports(tables, world, &self.unlocked, self.prebuilt).is_empty();
        let all = self.tag_unlocked(tables);
        let view = match WorldMapView::open(
            world,
            bounds,
            self.last_good,
            &inputs(
                tables,
                &missions,
                mission,
                player,
                all.as_deref().unwrap_or(&self.unlocked),
                self.selected,
                self.mission_map,
                has_ports,
                self.guild.hall_mission,
                self.prebuilt,
            ),
        ) {
            Ok(view) => view,
            Err(error) => {
                tracing::warn!(%error, "world map: not opened");
                return;
            }
        };
        let icon_alpha = if view.state() == ViewState::ZoomedIn {
            1.0
        } else {
            0.0
        };
        // A map still fading out turns back: it fades in again from its
        // current opacity.
        let (ui, controls) = match self.closing.take() {
            Some((old, controls)) if old.is_live(tree) => {
                old.fade_in(tree);
                (old, controls)
            }
            _ => {
                let ui = WorldMap::open(tree);
                // The controls: Leave Guild Hall in a guild hall, Mission Map
                // with the inset offered.
                let spec = ControlsSpec {
                    guild_hall: zone.is_guild_hall(),
                    mission_map: view.offer_inset(),
                    zone_name: eden_base::game_tables::exe_tables()
                        .0
                        .name_id(u16::try_from(mission).unwrap_or(u16::MAX)),
                    zoomable: view.zoomable(),
                };
                let controls = WorldMapControls::open(tree, &ui, spec);
                (ui, controls)
            }
        };
        self.open = Some(Open {
            ui,
            controls,
            elite_ui: None,
            elite_pressed: false,
            pressed: Vec::new(),
            seen_fade: view.icon_fade(),
            seen_tag_fade: view.tag_fade(),
            view,
            missions,
            mission,
            size: [0.0, 0.0],
            icon: None,
            icon_alpha,
            tag: None,
            tag_alpha: 1.0,
            last: Instant::now(),
            tags: Vec::new(),
            clock: 0.0,
            blinks: HashMap::new(),
            info: None,
            was_zooming_out: false,
            info_presses: Vec::new(),
            names: eden_base::game_tables::exe_tables().0,
            has_ports,
            inset: None,
            inset_pending: inset_pref,
            tinted: HashMap::new(),
            chunk_fades: eden_client::maps::world_map::draw::ChunkFades::default(),
            art_fades: ArtFades::default(),
            map_cursor: None,
        });
    }

    /// A tree notify: a press of one of the open map's own controls is kept
    /// for the next frame ([`Self::frame`]); anything else is ignored.
    pub fn notify(&mut self, n: Notify) {
        // A check box of the filter panel.
        if let Some((toggle, on)) = self
            .open
            .as_ref()
            .and_then(|o| o.elite_ui.as_ref()?.toggled(n))
        {
            use eden_ui::game::world_map::{EliteToggle, MapSwitch};
            // The map switches go to the host; the
            // profession colours are an elite setting.
            match toggle {
                EliteToggle::Map(s) if s != MapSwitch::ProfessionColours => {
                    self.panel_writes.push((s, on));
                }
                _ => {
                    let now = self.elite_write.unwrap_or(self.elite_settings);
                    self.elite_write = Some(toggle.apply(now, on));
                }
            }
            return;
        }
        // The inset's close box closes it as the toggle does (the player icon
        // back, pref `0x46` off).
        if let (Notify::CloseClicked(id), Some(open)) = (n, self.open.as_mut())
            && open.inset.as_ref().is_some_and(|i| i.frame_id() == id)
        {
            open.pressed.push(MapControl::MissionMap);
            return;
        }
        let (Notify::Activated(id), Some(open)) = (n, self.open.as_mut()) else {
            return;
        };
        if open.elite_ui.as_ref().is_some_and(|e| e.is_button(id)) {
            open.elite_pressed = true;
        } else if let Some(control) = open.controls.control(id) {
            open.pressed.push(control);
        } else if open.info.is_some() {
            // Maybe the info panel's Travel / Cancel by key.
            open.info_presses.push(id);
        }
    }

    /// The map is open and its fade-in has ended: 0.3 s after the show. A close ends
    /// it at once.
    pub fn opaque(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|o| o.clock >= eden_ui::game::world_map::FADE_SECONDS)
    }

    /// The Mission Map button's sets of pref flag `0x46` since the last call.
    pub const fn take_inset_pref(&mut self) -> Option<bool> {
        self.inset_pref.take()
    }

    /// Key `0xb6` while the map is open: the inset opens or closes, when
    /// the map offers it (instance mode with an icon);
    /// the user's new state for pref flag `0x46`, or `None` when the key
    /// did nothing. `false` with the map closed: the key is the `U` window's.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the frame's inputs, built per call"
    )]
    pub fn toggle_inset(
        &mut self,
        tree: &mut Tree,
        tables: &MapTables,
        i: InsetInputs<'_>,
    ) -> (bool, Option<bool>) {
        let Some(open) = self.open.as_mut() else {
            return (false, None);
        };
        if !open.view.offer_inset() {
            // The open map swallows the action.
            return (true, None);
        }
        if let Some(inset) = open.inset.take() {
            inset.close(tree);
            return (true, Some(false));
        }
        open.inset_pending = false;
        open.inset = Inset::open(
            tree,
            open.ui.frame,
            Rect::default(),
            tables,
            i.zoom,
            i.s,
            &i.l,
        );
        (true, open.inset.as_ref().map(|_| true))
    }

    /// One frame: the frame's mouse into the view, its size, the frame
    /// advance, then the picture.
    #[allow(
        clippy::too_many_lines,
        clippy::needless_pass_by_value,
        reason = "one world-map frame, in order; the frame's inputs, built per call"
    )]
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        tables: &MapTables,
        player: PlayerSample,
        fog: Option<&Cartography>,
        inset: InsetInputs<'_>,
    ) {
        if self.open.as_ref().is_some_and(|o| !o.ui.is_live(tree)) {
            self.open = None;
        }
        if self.open.is_none()
            && let Some(open_menu) = self.menu.take()
        {
            open_menu.menu.close(tree);
        }
        // The map's own controls.
        let pressed = self
            .open
            .as_mut()
            .map_or_default(|o| std::mem::take(&mut o.pressed));
        for control in pressed {
            match control {
                // The game hides the map.
                MapControl::Close => {
                    self.toggle(tree, tables, None, player, false);
                    return;
                }
                MapControl::LeaveGuildHall => {
                    tracing::info!("world map: Leave Guild Hall");
                    self.travel
                        .push(eden_client::maps::world_map::TravelRequest::LeaveGuildHall);
                }
                MapControl::MissionMap => {
                    let i = InsetInputs {
                        s: inset.s,
                        l: inset.l,
                        zoom: &mut *inset.zoom,
                    };
                    if let (_, Some(on)) = self.toggle_inset(tree, tables, i) {
                        self.inset_pref = Some(on);
                    }
                }
            }
        }
        // "Show all areas" before the open map's borrow.
        let all = self.tag_unlocked(tables);
        let Some(mut open) = self.open.take() else {
            return;
        };
        let now = Instant::now();
        let dt = now.duration_since(open.last).as_secs_f32();
        open.last = now;
        let session = self.preferred;
        let inputs = inputs(
            tables,
            &open.missions,
            open.mission,
            player,
            all.as_deref().unwrap_or(&self.unlocked),
            self.selected,
            self.mission_map,
            open.has_ports,
            self.guild.hall_mission,
            self.prebuilt,
        );
        let rect = tree.rect(open.ui.frame).unwrap_or_default();
        let size = [rect.w, rect.h];
        if size.map(f32::to_bits) != open.size.map(f32::to_bits) {
            let first = open.size == [0.0, 0.0];
            open.size = size;
            open.view.set_frame_size(size, &inputs);
            // The tags exist only for unlocked locations (`148`/`153`): a
            // map with none says why (no outposts drawn).
            if first {
                // The mission and continent too (else an explorable
                // draws only the guild hall's tag); ids, never names.
                tracing::info!(
                    mission = open.mission,
                    world = tables.zone(open.mission).map(|z| z.world),
                    mission_map = self.mission_map,
                    has_ports = open.has_ports,
                    prebuilt = self.prebuilt,
                    unlocked = self.unlocked.iter().filter(|u| **u).count(),
                    of = self.unlocked.len(),
                    bit_words = self.bits.unlocked.len(),
                    tags = open.view.tags().len(),
                    "world map: opened"
                );
            }
        }
        let up = |p: [f32; 2]| [p[0], size[1] - p[1]];
        open.clock += dt;
        for input in open.ui.take_inputs(tree) {
            // A press on an enabled tag is the tag's, not the map's.
            if let WorldMapInput::Down {
                button: 0,
                pos,
                double,
            } = input
                && let Some(tag) = hit_tag(&open.tags, up(pos))
            {
                let (mission, frame) = (tag.mission, tag.frame);
                let flags = mission_tag_flags(&tables.zones, mission, &inputs.tag_context);
                if flags.is_some_and(|f| f & 1 != 0) {
                    if double {
                        let (territory, language) = preferred_district(tables, mission, session);
                        if let Some(request) = open.view.location_double_click(
                            &inputs,
                            mission,
                            territory_word(territory),
                            language,
                        ) {
                            tracing::info!(?request, "world map: travel queued");
                            self.travel.push(request);
                        }
                    } else {
                        let icon = tag_icon(frame);
                        if let Some((old, _)) = open.info.take() {
                            old.close(tree);
                        }
                        open.info = open_info(
                            tree,
                            open.ui.frame,
                            tables,
                            &open.names,
                            (&self.unlocked, self.prebuilt),
                            mission,
                            icon,
                            session,
                        );
                    }
                }
                continue;
            }
            match input {
                WorldMapInput::Down { button, pos, .. } => {
                    if button == RIGHT_BUTTON {
                        self.right.down(pos);
                    }
                    open.view.mouse_down(button, up(pos), true);
                }
                WorldMapInput::Move { pos, buttons } => {
                    self.right.moved(pos);
                    open.view.mouse_move(up(pos), buttons, &inputs);
                }
                WorldMapInput::Up { buttons } => {
                    open.view.mouse_up(buttons);
                    if buttons & (1 << RIGHT_BUTTON) == 0
                        && let Some(pos) = self.right.up()
                    {
                        // GWToolbox's `WM_GW_RBUTTONCLICK` (`WorldMapWidget.cpp:1310`):
                        // a hovered quest's menu at any zoom (Eden's
                        // hover target is the quest's destination tag), the
                        // marker's only zoomed in (`zoom == 1.0f`), the mod on.
                        let world = tables.zone(open.mission).map(|z| z.world);
                        let at = marker::click_point(&open.view, up(pos));
                        let quest = hit_tag(&open.tags, up(pos))
                            .filter(|_| self.quest_menu)
                            .and_then(|t| self.quests.iter().find(|q| q.1 == t.mission).copied());
                        let marker = (self.marker_menu
                            && matches!(open.view.state(), ViewState::ZoomedIn))
                        .then(|| {
                            Some(CustomMarker {
                                world: world?,
                                at: at?,
                            })
                        })
                        .flatten();
                        let mut entries = quest.map_or_else(Vec::new, |_| quest_entries());
                        if marker.is_some() {
                            entries.extend(marker_entries(self.marker_placed));
                        }
                        let mut items: Vec<_> =
                            entries.into_iter().map(|(v, t)| (v, t, true)).collect();
                        // GWToolbox's context-menu
                        // callbacks run with a click point, i.e. zoomed in
                        // (`world_map_click_pos_valid`); the reach is
                        // `ContextMenuItems`' 12 pixels.
                        let carto = self
                            .carto
                            .menu
                            .as_ref()
                            .filter(|_| matches!(open.view.state(), ViewState::ZoomedIn))
                            .and_then(|m| {
                                let a = at?;
                                let px = [pos[0] + super::carto::MENU_NEAR_PX, pos[1]];
                                let b = marker::click_point(&open.view, up(px))?;
                                let click = [a.x, a.y];
                                let near = (b.x - a.x).hypot(b.y - a.y);
                                items.extend(super::carto::menu_entries(m, click, near));
                                Some((click, near))
                            });
                        if let Some(old) = self.menu.take() {
                            old.menu.close(tree);
                        }
                        self.menu =
                            MapMenu::open_items(tree, open.ui.frame, pos, &items).map(|menu| {
                                OpenMenu {
                                    menu,
                                    marker,
                                    quest,
                                    carto,
                                }
                            });
                    }
                }
                // OURS by its switch, else the client's pan.
                WorldMapInput::Wheel(v) if self.wheel_zoom => open.view.wheel_zoom(v, &inputs),
                WorldMapInput::Wheel(v) => {
                    open.view.wheel(v * WHEEL_DETENT, WHEEL_FLAGS, &inputs);
                }
                WorldMapInput::Scroll([x, y]) => {
                    open.view.wheel(y * WHEEL_DETENT, WHEEL_FLAGS, &inputs);
                    open.view
                        .wheel_horizontal(x * WHEEL_DETENT, WHEEL_FLAGS, &inputs);
                }
            }
        }
        if let Some(open_menu) = self.menu.take() {
            let (marker, quest) = (open_menu.marker, open_menu.quest);
            let carto = open_menu.carto;
            open_menu.menu.fit_width(tree, res);
            match open_menu.menu.poll(tree) {
                MapMenuPoll::Open => self.menu = Some(open_menu),
                MapMenuPoll::Picked(MENU_PLACE) => {
                    self.marker_actions.extend(marker.map(MarkerAction::Place));
                }
                MapMenuPoll::Picked(MENU_REMOVE) => self.marker_actions.push(MarkerAction::Remove),
                MapMenuPoll::Picked(MENU_SET_ACTIVE) => {
                    self.quest_selects.extend(quest.map(|q| q.0));
                }
                MapMenuPoll::Picked(MENU_TRAVEL) => {
                    self.quest_travels.extend(quest.map(|q| q.1));
                }
                MapMenuPoll::Picked(MENU_WIKI) => {
                    self.quest_wikis.extend(quest.map(|q| q.0));
                }
                MapMenuPoll::Picked(v) => {
                    self.carto_actions.extend(
                        carto.and_then(|(at, near)| super::carto::menu_action(v, at, near)),
                    );
                }
                MapMenuPoll::Closed => {}
            }
        }
        // The info panel: its buttons, and the zoom-out hides it.
        // The zoom-out fades it out over 0.08 s once, when it starts; a
        // panel a single click opens while zoomed out stays.
        let now_out = matches!(
            open.view.state(),
            ViewState::ZoomingOut | ViewState::ZoomedOut
        );
        let zoom_out_started = zoom_out_start(open.was_zooming_out, now_out);
        open.was_zooming_out = now_out;
        if let Some((mut info, ports)) = open.info.take() {
            for id in std::mem::take(&mut open.info_presses) {
                let _ = info.press(tree, id);
            }
            let zooming_out = zoom_out_started;
            match info.take_action(tree) {
                _ if !info.is_live(tree) => {}
                Some(MapInfoAction::Travel) => {
                    // The panel's `{territory, language, district}`: its
                    // district list's choice, else the seed with district 0.
                    let (territory, language, number) = self
                        .panel_district
                        .filter(|d| d.mission == resolved(tables, info.mission))
                        .map_or_else(
                            || {
                                let (t, l) = preferred_district(tables, info.mission, session);
                                (t, l, 0)
                            },
                            |d| (d.territory, d.language, d.district),
                        );
                    if let Some(request) = open.view.travel(
                        &tables.zones,
                        info.mission,
                        territory_word(territory),
                        language,
                        number,
                    ) {
                        tracing::info!(?request, "world map: travel queued");
                        self.travel.push(request);
                    }
                    info.close(tree);
                }
                Some(MapInfoAction::Cancel) => info.close(tree),
                Some(MapInfoAction::Port(i)) => {
                    if let Some(&port) = ports.get(i) {
                        info.update(tree, &info_view(tables, &open.names, port, session));
                    }
                    open.info = Some((info, ports));
                }
                None if zooming_out => info.close(tree),
                None => open.info = Some((info, ports)),
            }
        }
        let events = open.view.advance(dt, &inputs);
        // A new icon fade starts its curve.
        if open.view.icon_fade() != open.seen_fade {
            open.seen_fade = open.view.icon_fade();
            open.icon = open.seen_fade.map(|fade| Fading { fade, elapsed: 0.0 });
        }
        if let Some(f) = open.icon.as_mut() {
            f.elapsed += dt;
            open.icon_alpha = f.value();
        }
        // The tags' fade likewise.
        if open.view.tag_fade() != open.seen_tag_fade {
            open.seen_tag_fade = open.view.tag_fade();
            open.tag = open.seen_tag_fade.map(|fade| Fading { fade, elapsed: 0.0 });
        }
        if let Some(f) = open.tag.as_mut() {
            f.elapsed += dt;
            open.tag_alpha = f.value();
        }
        open.chunk_fades.advance(dt);
        let mut draw = picture(
            &open.view,
            tables,
            res,
            open.icon_alpha,
            fog,
            Some(&mut open.chunk_fades),
            Some(&mut self.tiles),
        );
        // The draw order: the tiles, then the detail, shadows and clouds,
        // then the tags.
        let overlays = overlay(
            &open.view,
            tables,
            res,
            open.clock,
            Some(&mut self.tiles.loader),
        );
        draw.quads.extend(overlays);
        // The frontier, under the tags.
        draw.strips = world_strips(
            &open.view,
            &mut self.frontier,
            tables,
            self.capture_boundary,
            res,
        );
        draw.strips_at = draw.quads.len();
        // The Cartographer over those layers.
        let (carto_quads, carto_points) =
            project_carto(&self.carto, &mut self.carto_projected, &open.view);
        draw.carto = carto_quads;
        draw.lines = mod_lines(&open.view, player.map_rect, &self.overlay);
        draw.meshes
            .extend(mod_fills(&open.view, player.map_rect, &self.overlay));
        if let Some(v) = &self.vanquish {
            let (fixed, live) =
                place_vanquish(&mut self.vanquish_projected, v, &open.view, player.map_rect);
            draw.vanquish = fixed;
            draw.vanquish_live = live;
        }
        let style = &self.pathing_style;
        draw.pathing = place_pathing(
            &mut self.pathing_projected,
            self.pathing.as_deref(),
            (style.draw(), style.generation, style.ramp),
            &open.view,
            player.map_rect,
        );
        // The quest point on the world map: the left half of 111829, spun, side
        // 24 world-map units (zoom factor assumed 1), faded near the player.
        self.quest_angle = {
            let a = dt * eden_client::maps::mission_map::layers::QUEST_SPIN + self.quest_angle;
            if a < 0.0 {
                a + std::f32::consts::TAU
            } else {
                a
            }
        };
        self.draw_quest_points(&open, res, tables, &mut draw);
        draw.sprites.extend(carto_points);
        draw.status = routing_status(self.routing);
        // Hover: the pointer between presses.
        let pointer = open.ui.pointer(tree);
        let hover = pointer.map(up);
        let (elite_hover, elite_owner) =
            self.draw_elites(&open, tree, res, tables, hover, &mut draw);
        self.elite_hover = elite_hover;
        let names = &open.names;
        open.tags = open.view.tag_draws(
            &tables.zones,
            &self.bits,
            self.mission_map,
            hover,
            self.hard,
            &inputs.tag_context,
            &|m| names.name_id(u16::try_from(m).ok()?),
            &|m| tables.controlling_faction(m, self.capture_boundary),
        );
        self.draw_locked_areas(&open, tables, &mut draw);
        // The info panel's wedge from its current rect
        // to the clicked tag's icon where it is now (OURS, `MapInfo::follow`).
        if let Some((info, _)) = open.info.as_ref() {
            let icon = open
                .tags
                .iter()
                .find(|t| t.mission == info.tag)
                .map(|t| tag_icon(t.frame));
            info.follow(tree, icon);
        }
        self.draw_tips(&open, pointer, size, (elite_hover, elite_owner), &mut draw);
        // The cursor (`eden_client::maps::cursor`): a travel icon's own
        // over an enabled tag, else the map frame's by view state.
        {
            use eden_client::maps::cursor;
            open.map_cursor =
                cursor::map_cursor(open.view.state(), open.view.zoomable(), open.map_cursor);
            let icon = pointer
                .and_then(|p| hit_tag(&open.tags, up(p)))
                .and_then(|t| mission_tag_flags(&tables.zones, t.mission, &inputs.tag_context))
                .and_then(cursor::location_cursor);
            let art = icon.or(open.map_cursor);
            tree.set_cursor(
                open.ui.frame,
                art.map(|file_id| eden_ui::game::cursor::CursorKind::Art {
                    file_id,
                    hotspot: cursor::hotspot(file_id),
                }),
            );
        }
        draw.labels = tag_labels(&open.tags, open.tag_alpha);
        // A tag's blink clock starts when it begins to blink.
        let clock = open.clock;
        let blinking = |t: &TagDraw| t.layers.iter().any(|l| l.blink);
        open.blinks
            .retain(|m, _| open.tags.iter().any(|t| t.mission == *m && blinking(t)));
        for t in open.tags.iter().filter(|t| blinking(t)) {
            open.blinks.entry(t.mission).or_insert(clock);
        }
        // A changed art outside a zoom cross-fades (OURS).
        let zooming = matches!(
            open.view.state(),
            ViewState::ZoomingIn | ViewState::ZoomingOut
        );
        open.art_fades.update(&open.tags, zooming, dt);
        let blinks = &open.blinks;
        let captures = &self.captures;
        // The tags after the quads, cached; the blinking
        // layers apart.
        (draw.tags, draw.tag_blinks) = layer_quads(
            &open.tags,
            res,
            &mut open.tinted,
            open.tag_alpha,
            &open.art_fades,
            (
                |m| {
                    blinks
                        .get(&m)
                        .map_or(1.0, |since| blink_opacity(clock - since, blink_start(m)))
                },
                true,
            ),
            &|m| capture_emblem_file(captures, m),
        );
        // The inset: made when opening the map asked for it, placed every
        // zoomed-in frame; while it exists the player icon is disabled.
        if open.inset_pending && open.inset.is_none() && open.view.offer_inset() {
            open.inset = Inset::open(
                tree,
                open.ui.frame,
                Rect::default(),
                tables,
                inset.zoom,
                inset.s,
                &inset.l,
            );
        }
        open.inset_pending = false;
        if open.inset.as_ref().is_some_and(|i| !i.is_live(tree)) {
            open.inset = None;
        }
        if let Some(i) = open.inset.as_mut() {
            draw.icon = None;
            let zoomed_in = open.view.state() == ViewState::ZoomedIn;
            match inset_place(&open.view, tables, open.mission, inset.s.query) {
                Some((rect, icon)) if zoomed_in => {
                    i.show(tree, true);
                    i.frame(
                        tree,
                        res,
                        &mut open.tinted,
                        tables,
                        dt,
                        rect,
                        icon,
                        inset.s,
                        &inset.l,
                    );
                }
                _ => i.show(tree, false),
            }
        }
        open.ui.set_draw(tree, draw);
        open.controls.place(tree, res);
        open.controls.set_guide_rows(tree, &self.pad_guide);
        // The button while the markers' switch is on;
        // its press opens the panel on the settings now, or closes it.
        // GWToolbox's world map panel: the button is
        // always there; the panel opens on the switches now.
        let settings = eden_ui::game::world_map::PanelSettings {
            elites: self.elite_settings,
            cartographer: self.cartographer,
            show_all: self.show_all,
            hard_mode: (self.mission_map == eden_client::instance::OUTPOST).then_some(self.hard),
            highlight_locked: self.panel_prefs.highlight_locked,
            quest_path: self.panel_prefs.quest_path,
            all_quests: self.panel_prefs.all_quests,
            quest_colours: self.panel_prefs.quest_colours,
            playbooks: self.panel_prefs.playbooks,
            toolbox_lines: self.panel_prefs.toolbox_lines,
        };
        let elite_ui = open
            .elite_ui
            .get_or_insert_with(|| eden_ui::game::world_map::EliteFilters::open(tree, &open.ui));
        if std::mem::take(&mut open.elite_pressed) {
            elite_ui.toggle_panel(tree, settings);
        }
        // Rows that come and go with a switch.
        elite_ui.sync(tree, settings);
        elite_ui.place(tree, res);
        self.open = Some(open);
        if events.close_map {
            self.toggle(tree, tables, None, player, false);
        }
    }
}

/// The inset's frame rect (parent-local, top-down)
/// from the world-map rect through `world_to_frame`,
/// and the zone icon's point inside it (y up).
/// `None` without the zone's row or a valid view.
fn inset_place(
    view: &WorldMapView,
    tables: &MapTables,
    mission: u32,
    query: Rect4f,
) -> Option<(Rect, [f32; 2])> {
    let zone = tables.zone(mission)?;
    let bounds = tables.world(zone.world)?.bounds;
    let r = inset_rect(zone.icon, query, bounds);
    let bl = view.world_to_frame(WorldMapPos { x: r.x0, y: r.y1 })?;
    let tr = view.world_to_frame(WorldMapPos { x: r.x1, y: r.y0 })?;
    #[allow(clippy::cast_precision_loss, reason = "world-map units")]
    let icon = view.world_to_frame(WorldMapPos {
        x: zone.icon[0] as f32,
        y: zone.icon[1] as f32,
    })?;
    let height = view.frame_size()[1];
    let rect = Rect::new(bl[0], height - tr[1], tr[0] - bl[0], tr[1] - bl[1]);
    Some((rect, [icon[0] - bl[0], icon[1] - bl[1]]))
}

/// The zoom-out ran this frame: the view went from in to zooming /
/// zoomed out.
const fn zoom_out_start(was_out: bool, now_out: bool) -> bool {
    now_out && !was_out
}

#[cfg(test)]
mod tests;
