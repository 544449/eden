//! The world map shot's pages: [`WorldShot`], the page specs, the quest
//! routes they draw and the error scan over the run's log.

use eden_client::maps::compass::GamePos;
use eden_client::ui_forms::UiForms;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::{Notify, Resources, Tree};

use super::mission::bridge_vanquish;
use super::{BRIDGE_MISSION, BridgeMap, TURNED, bridge_map, carto_draw, synthetic_fog};
use crate::ui_demo::Content;

/// The mission the world 0 pages centre on.
const WORLD_MISSION: u32 = 10;

/// One world-map page: where it centres, zoomed in,
/// the hard mode, the port list build non-empty (landmark tags
/// exist), the info panel.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each a page's independent switch"
)]
pub(super) struct WorldPage {
    pub(super) stem: &'static str,
    at: PageAt,
    pub(super) zoomed_in: bool,
    hard: bool,
    ports: bool,
    info: PageInfo,
    /// The quest-path mod on, with a quest marker north-east of the player.
    quest_path: bool,
    /// The quest path's extras on top.
    quest_extra: QuestExtra,
    /// The pathing map's pages: the bridge map ([`bridge_map`]), the row
    /// off (`Some(false)`) or on.
    pathing: Option<bool>,
}

/// A world page's quest QOL extra.
#[derive(Clone, Copy, PartialEq, Eq)]
enum QuestExtra {
    None,
    /// A cross-map route in flight, "Calculating path...".
    Calculating,
    /// The marker menu open at the player's south-east, Remove offered.
    MarkerMenu,
    /// A real route on mission 10's navmesh ([`real_route`]).
    RealRoute,
    /// The quest menu on a quest's destination tag, with the marker's
    /// entries under it (zoomed in, the mod on).
    QuestMenu,
    /// The marker's entries, then the Cartographer's
    /// rows on its target point (an **invented** state: a custom target,
    /// two points, 12 squares left).
    CartoMenu,
    /// The Vanquish overlay's world map row on, on the bridge map.
    Vanquish,
    /// `EDEN_SHOT_PLAYBOOK`'s drawings round the player ("Show playbooks").
    Playbook,
}

/// Mission 10's map file, the shots' fixture.
const MISSION_10_FILE: u32 = 13_531;

/// A real route for the shots: mission 10's navmesh from `EDEN_GAME_DAT`, the player on the
/// ground cell nearest the map's centre and the quest marker on the farthest ground cell within
/// 7000 units, planned by the real `MilePlanner` thread through `QuestRoute` (frames every
/// 40 ms until the route lands, at most 10 s). `(primitives, the map's query rect, player)`.
pub(super) fn real_route() -> Option<(
    Vec<eden_client::maps::overlay::OverlayPrim>,
    eden_client::maps::world_map::Rect4f,
    GamePos,
)> {
    let dat = crate::launcher::profile::game_dat()?;
    let loader = eden_client::map_content::geometry::MapLoader::open_legacy_archive(
        std::path::Path::new(&dat),
    )
    .ok()?;
    let map = loader.path_map(MISSION_10_FILE).ok()?;
    let r = map.rect()?;
    let rect = eden_client::maps::world_map::Rect4f {
        x0: r.min_x,
        y0: r.min_y,
        x1: r.max_x,
        y1: r.max_y,
    };
    let (me, goal) = crate::maps_hud::ribbon::route_ends(&map)?;
    let player = GamePos { x: me[0], y: me[1] };
    let (prims, ms) = crate::maps_hud::ribbon::plan(MISSION_10_FILE, map, me, goal);
    let Some(eden_client::maps::overlay::OverlayPrim::Polyline(l)) = prims.first() else {
        println!("  real route: none in 10 s");
        return None;
    };
    println!(
        "  real route: {} points after {ms} ms, player {me:?}, goal {goal:?}",
        l.points.len()
    );
    Some((prims, rect, player))
}

/// The cross-map route's page: one frame of a quest whose goal is another map (no marker,
/// `map_to` the next mission), so its `Route` is still in flight.
fn quest_routing(mission: u32, player: GamePos) -> bool {
    use std::collections::BTreeMap;
    let points = BTreeMap::from([(101, [f32::INFINITY; 2])]);
    let maps = BTreeMap::from([(101, mission + 1)]);
    let prefs = eden_client::options::QuestPathPrefs {
        enabled: true,
        ..eden_client::options::OptionsPrefs::new().quest_path()
    };
    let mut route = crate::maps_hud::quest_route::QuestRoute::stand_in();
    let props = BTreeMap::new();
    route.frame(
        prefs,
        0,
        crate::maps_hud::quest_route::QuestInputs {
            mission: Some(mission),
            player: Some(eden_pathing::MapPoint::new(player.x, player.y, 0)),
            points: &points,
            maps: &maps,
            active: Some(101),
            marker: None,
            prop_states: &props,
            prop_version: 0,
        },
    );
    route.routing
}

/// The quest path's primitives for a shot: the mod on, quest 101 active
/// with its marker at `player + offset`, through the real controller and
/// the stand-in planner (two frames: the request, then its answer).
pub(super) fn quest_prims(
    mission: u32,
    player: GamePos,
    offset: [f32; 2],
) -> Vec<eden_client::maps::overlay::OverlayPrim> {
    use std::collections::BTreeMap;
    let marker = [player.x + offset[0], player.y + offset[1]];
    let points = BTreeMap::from([(101, marker)]);
    let maps = BTreeMap::from([(101, mission)]);
    let prefs = eden_client::options::QuestPathPrefs {
        enabled: true,
        ..eden_client::options::OptionsPrefs::new().quest_path()
    };
    let mut route = crate::maps_hud::quest_route::QuestRoute::stand_in();
    let props = BTreeMap::new();
    for t in [0, 40] {
        route.frame(
            prefs,
            t,
            crate::maps_hud::quest_route::QuestInputs {
                mission: Some(mission),
                player: Some(eden_pathing::MapPoint::new(player.x, player.y, 0)),
                points: &points,
                maps: &maps,
                active: Some(101),
                marker: None,
                prop_states: &props,
                prop_version: 0,
            },
        );
    }
    route.prims
}

/// The info panel a page opens.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PageInfo {
    None,
    Mission,
    Landmark,
}

/// The mission a page's view opens on (the player at its rect's centre).
#[derive(Clone, Copy, Debug)]
enum PageAt {
    /// [`WORLD_MISSION`].
    World0,
    /// The continent's first mission with a rect B.
    FirstMission(u32),
    /// This mission.
    Mission(u32),
}

/// `The_Jade_Quarry_Luxon_outpost` (`eden_client::faction_warn::LUXON_MAPS`).
pub(super) const JADE_QUARRY_LUXON: u32 = 295;

/// Tyria's alias to Boreal Station (`0x2a3`): the "Asura Gate" travel
/// button (lists 45 / 46).
const ASURA_GATE_TYRIA: u32 = 0x2f4;

const fn page(stem: &'static str, at: PageAt, hard: bool) -> WorldPage {
    WorldPage {
        stem,
        at,
        zoomed_in: true,
        hard,
        ports: false,
        info: PageInfo::None,
        quest_path: false,
        quest_extra: QuestExtra::None,
        pathing: None,
    }
}

/// Cantha and Elona (worlds 2 and 4), Chapters 2 and 3.
const CANTHA: u32 = 2;

const ELONA: u32 = 4;

/// The world map's pages: zoomed out on world 0 (no player position),
/// zoomed in on mission 10 with the player at its rect's centre, then the
/// zoomed-in page with the info panel (the map info record) open on mission 10 and on
/// the world's first landmark (the port list form, landmark tags on); then
/// hard mode on world 0 (the vanquish banners) and Cantha and Elona zoomed
/// in on their first mission, normal and hard; then zoomed in on Tyria's
/// Asura Gate (an alias button); then the one tag the error-token scan
/// ([`error_scan`]) finds, mission 883 in world 9.
pub(super) const WORLD_PAGE_SPECS: [WorldPage; 22] = [
    WorldPage {
        zoomed_in: false,
        ..page("world_out", PageAt::World0, false)
    },
    page("world_in", PageAt::World0, false),
    WorldPage {
        info: PageInfo::Mission,
        ..page("world_info", PageAt::World0, false)
    },
    WorldPage {
        ports: true,
        info: PageInfo::Landmark,
        ..page("world_info_ports", PageAt::World0, false)
    },
    page("world_in_hard", PageAt::World0, true),
    page("world2_in", PageAt::FirstMission(CANTHA), false),
    page("world2_in_hard", PageAt::FirstMission(CANTHA), true),
    // The Jade Sea's Luxon / Kurzick markers.
    page(
        "world2_jade_sea_in",
        PageAt::Mission(JADE_QUARRY_LUXON),
        false,
    ),
    page("world4_in", PageAt::FirstMission(ELONA), false),
    page("world4_in_hard", PageAt::FirstMission(ELONA), true),
    WorldPage {
        ports: true,
        ..page(
            "world_asura_gate_in",
            PageAt::Mission(ASURA_GATE_TYRIA),
            false,
        )
    },
    page("world9_error_in", PageAt::Mission(ERROR_SCAN_HIT), false),
    WorldPage {
        quest_path: true,
        ..page("world_in_quest_path", PageAt::World0, false)
    },
    WorldPage {
        quest_extra: QuestExtra::Calculating,
        ..page("world_in_calculating", PageAt::World0, false)
    },
    WorldPage {
        quest_path: true,
        quest_extra: QuestExtra::MarkerMenu,
        ..page("world_in_marker_menu", PageAt::World0, false)
    },
    WorldPage {
        quest_extra: QuestExtra::RealRoute,
        ..page("world_in_real_route", PageAt::World0, false)
    },
    WorldPage {
        quest_extra: QuestExtra::QuestMenu,
        ..page("world_in_quest_menu", PageAt::World0, false)
    },
    // The pathing map (OURS): zoomed in on the demo map's zone at its
    // bridge, the row off and on.
    WorldPage {
        pathing: Some(false),
        ..page("world_pathing_off", PageAt::Mission(BRIDGE_MISSION), false)
    },
    WorldPage {
        pathing: Some(true),
        ..page("world_pathing_on", PageAt::Mission(BRIDGE_MISSION), false)
    },
    // The Vanquish overlay's world map row on (OURS).
    WorldPage {
        pathing: Some(false),
        quest_extra: QuestExtra::Vanquish,
        ..page("world_vanquish_on", PageAt::Mission(BRIDGE_MISSION), false)
    },
    WorldPage {
        quest_path: true,
        quest_extra: QuestExtra::CartoMenu,
        ..page("world_in_carto_menu", PageAt::World0, false)
    },
    WorldPage {
        quest_extra: QuestExtra::Playbook,
        ..page("world_in_playbook", PageAt::World0, false)
    },
];

/// Mission 883 (world 9, type 13): the icon pick's default arm.
const ERROR_SCAN_HIT: u32 = 883;

/// The world map's pages, as file stems.
#[allow(clippy::indexing_slicing, reason = "a const loop over the specs")]
const WORLD_PAGES: [&str; WORLD_PAGE_SPECS.len()] = {
    let mut stems = [""; WORLD_PAGE_SPECS.len()];
    let mut i = 0;
    while i < stems.len() {
        stems[i] = WORLD_PAGE_SPECS[i].stem;
        i += 1;
    }
    stems
};

/// The kind of a mission.
const KIND_MISSION: u32 = 5;

/// The alias bit of a zone's flags.
const FLAG_ALIAS: u32 = 0x0800_0000;

/// The zone table's tags that would draw the error token
/// in detail style, every location unlocked, no bits: printed per `(world,
/// displayed type, hard)` with their missions.
fn error_scan(tables: &eden_client::maps::world_map::tables::MapTables) {
    use eden_client::maps::world_map::icons::{IconInputs, MissionBits, NO_FACTION, icon_layers};
    use eden_client::maps::world_map::{TagContext, mission_tag_flags};
    /// The hard-mode icon flag bit for type-2 zones, and that type.
    const FLAG_HARD_ICON: u32 = 0x1000_0000;
    const KIND_HARD_ICON: u32 = 2;
    let bits = MissionBits::default();
    let unlocked = vec![true; tables.zones.len()];
    let ctx = TagContext {
        unlocked: &unlocked,
        selected: None,
    };
    let mut hits: std::collections::BTreeMap<(u32, u32, bool), Vec<u32>> =
        std::collections::BTreeMap::default();
    for (m, md) in (0u32..).zip(&tables.zones) {
        let flags = mission_tag_flags(&tables.zones, m, &ctx).unwrap_or(0);
        for hard in [false, true] {
            let icon = flags & 2 != 0
                || (md.kind == KIND_HARD_ICON && md.flags & FLAG_HARD_ICON != 0 && hard);
            let layers = icon_layers(&IconInputs {
                mission: m,
                md,
                marker: false,
                hover: false,
                hard,
                bits: &bits,
                faction: NO_FACTION,
            });
            if icon
                && layers
                    .iter()
                    .any(eden_client::maps::world_map::icons::ImageToken::is_error)
            {
                let ty = eden_client::maps::world_map::icons::displayed_type(m, md, &bits);
                hits.entry((md.world, ty, hard)).or_default().push(m);
            }
        }
    }
    println!(
        "  error-token scan: {} (world, type, hard) groups",
        hits.len()
    );
    for ((world, ty, hard), missions) in &hits {
        println!("  error token: world {world}, type {ty}, hard {hard}: {missions:?}");
    }
}

/// The world map pages ([`WORLD_PAGE_SPECS`]).
pub(super) struct WorldShot {
    map: eden_ui::game::world_map::WorldMap,
    info: Option<eden_ui::game::world_map_info::MapInfo>,
    /// Every control the world map can make, on mission 10's name.
    controls: eden_ui::game::world_map::WorldMapControls,
    /// The marker menu a page opened (closed at the next page).
    menu: Option<eden_ui::game::world_map::MapMenu>,
    /// The elite filters, on the last page.
    elite: Option<eden_ui::game::world_map::EliteFilters>,
    /// The pathing pages' map, read once.
    #[allow(
        clippy::option_option,
        reason = "a read-once cache: None = not read yet, Some(None) = read, no bridge map"
    )]
    bridge: Option<Option<BridgeMap>>,
}

impl WorldShot {
    pub(super) fn build(
        tree: &mut Tree,
        _res: &mut Resources,
        _forms: Option<UiForms>,
    ) -> Box<dyn Content> {
        let map = eden_ui::game::world_map::WorldMap::open_opaque(tree);
        let controls = eden_ui::game::world_map::WorldMapControls::open(
            tree,
            &map,
            eden_ui::game::world_map::ControlsSpec {
                guild_hall: true,
                mission_map: true,
                zone_name: crate::ui_pregame::exe_tables().0.name_id(10),
                zoomable: true,
            },
        );
        Box::new(Self {
            map,
            info: None,
            controls,
            menu: None,
            elite: None,
            bridge: None,
        })
    }

    /// Pages 2 and 3: the panel for `mission`, its icon at the map's
    /// centre-left (map-local, y up).
    fn open_info(&mut self, tree: &mut Tree, mission: u32, unlocked: &[bool]) {
        let rect = tree.rect(self.map.frame).unwrap_or_default();
        let names = crate::ui_pregame::exe_tables().0;
        let opened = crate::maps_hud::world::info::open_info(
            tree,
            self.map.frame,
            crate::maps_hud::map_tables(),
            &names,
            (unlocked, false),
            mission,
            [rect.w * 0.25, rect.h * 0.5],
            None,
        );
        println!(
            "  info panel for mission {mission}: {}",
            opened
                .as_ref()
                .map_or("NONE".to_owned(), |(_, p)| format!("{} ports", p.len()))
        );
        self.info = opened.map(|(info, _)| info);
    }
}

impl Content for WorldShot {
    fn on_notify(&mut self, _tree: &mut Tree, _res: &mut Resources, _notify: Notify) {}

    fn reset(&mut self, _tree: &mut Tree, _res: &mut Resources) {}

    fn load_viewports(&mut self, _viewports: Option<&mut UiViewports>) {}

    /// The panel is placed each frame, as the world
    /// map host does (its parts wait at the origin until their text lands).
    fn after_input(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(elite) = self.elite.as_ref() {
            elite.place(tree, res);
        }
    }

    fn shot_pages(&self) -> &'static [&'static str] {
        &WORLD_PAGES
    }

    #[allow(clippy::too_many_lines, reason = "one shot page's scene, in order")]
    fn shot_page(&mut self, tree: &mut Tree, res: &mut Resources, page: usize) {
        use eden_client::maps::world_map::{
            AgentSample, PlayerSample, Rect4f, TagContext, TagEnvironment, WorldInputs,
            WorldMapPos, WorldMapView,
        };
        let Some(spec) = WORLD_PAGE_SPECS.get(page) else {
            return;
        };
        let tables = crate::maps_hud::map_tables();
        if page == 0 {
            error_scan(tables);
            for (m, z) in (0u32..).zip(&tables.zones) {
                if z.flags & FLAG_ALIAS != 0 {
                    println!(
                        "  alias {m:#x}: world {}, kind {}, icon {:?}, -> {:#x}, name {:?}",
                        z.world,
                        z.kind,
                        z.icon,
                        z.alias,
                        crate::ui_pregame::exe_tables()
                            .0
                            .name_id(u16::try_from(m).unwrap_or(u16::MAX))
                    );
                }
            }
        }
        let mission = match spec.at {
            PageAt::World0 => Some(WORLD_MISSION),
            PageAt::FirstMission(w) => (0u32..).zip(&tables.zones).find_map(|(m, z)| {
                (z.world == w && z.kind == KIND_MISSION && z.rect_b.x1 > z.rect_b.x0).then_some(m)
            }),
            PageAt::Mission(m) => Some(m),
        };
        let Some((mission, zone)) = mission.and_then(|m| Some((m, tables.zone(m)?))) else {
            println!("world page {page}: no mission for {:?}", spec.at);
            return;
        };
        let world = zone.world;
        let missions: Vec<u32> = (0u32..)
            .zip(&tables.zones)
            .filter(|(_, z)| z.world == world)
            .map(|(m, _)| m)
            .collect();
        let r = zone.rect_b;
        // An alias row has no rect (its zone rect is `{icon, icon}`): one
        // cell, so the player maps onto the icon.
        // The real-route page: the navmesh's own rect and the player on it.
        let real = if spec.quest_extra == QuestExtra::RealRoute && mission == 10 {
            real_route()
        } else {
            None
        };
        let bridge = if spec.pathing.is_some() {
            let Some(b) = self.bridge.get_or_insert_with(bridge_map).as_ref() else {
                println!("pathing pages: no Gw.dat, the pages show no map");
                return;
            };
            Some(b)
        } else {
            None
        };
        let map = real.as_ref().map_or(
            Rect4f {
                x0: 0.0,
                y0: 0.0,
                x1: (r.x1 - r.x0).max(1) as f32 * 96.0,
                y1: (r.y1 - r.y0).max(1) as f32 * 96.0,
            },
            |(_, rect, _)| *rect,
        );
        let map = bridge.map_or(map, |b| {
            let [x0, y0, x1, y1] = b.rect;
            Rect4f { x0, y0, x1, y1 }
        });
        let player = PlayerSample {
            agent: spec.zoomed_in.then_some(AgentSample {
                pos: real.as_ref().map_or(
                    bridge.map_or(
                        GamePos {
                            x: map.x1 * 0.5,
                            y: map.y1 * 0.5,
                        },
                        |b| b.at,
                    ),
                    |(_, _, p)| *p,
                ),
                facing: 0.0,
            }),
            camera: TURNED,
            map_rect: map,
        };
        let unlocked = vec![true; tables.zones.len()];
        let inputs = WorldInputs {
            zones: &tables.zones,
            world_missions: &missions,
            mission,
            mission_map: crate::maps_hud::MISSION_MAP,
            observer: false,
            player,
            tag_context: TagContext {
                unlocked: &unlocked,
                selected: None,
            },
            tag_environment: TagEnvironment {
                has_ports: spec.ports,
                kept_guild_hall: None,
                prebuilt: false,
            },
        };
        let Some(bounds) = tables.world(world).map(|w| w.bounds) else {
            return;
        };
        let Ok(mut view) = WorldMapView::open(world, bounds, WorldMapPos::default(), &inputs)
        else {
            return;
        };
        let rect = tree.rect(self.map.frame).unwrap_or_default();
        view.set_frame_size([rect.w, rect.h], &inputs);
        view.advance(0.0, &inputs);
        println!(
            "world page {page} ({}): world {world}, mission {mission}, hard {}, state {:?}, blend {}",
            spec.stem,
            spec.hard,
            view.state(),
            view.blend()
        );
        let fog = synthetic_fog(zone.rect_b);
        let mut draw = crate::maps_hud::world::picture::picture(
            &view,
            tables,
            res,
            1.0,
            Some(&fog),
            None,
            None,
        );
        // The detail, shadow and cloud models 30 s after the view opened.
        let overlays = crate::maps_hud::world::picture::overlay(&view, tables, res, 30.0, None);
        println!("  {} overlay quads", overlays.len());
        for file in [72_168, 72_304, 78_881, 78_880] {
            if let Some(image) = res.pixels(file) {
                let n = (image.rgba.len() / 4).max(1) as u64;
                let sum = |k: usize| -> u64 {
                    image
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| u64::from(p[k]))
                        .sum::<u64>()
                        / n
                };
                println!(
                    "  file {file}: {}x{}, mean rgba {} {} {} {}",
                    image.width,
                    image.height,
                    sum(0),
                    sum(1),
                    sum(2),
                    sum(3)
                );
            }
        }
        draw.quads.extend(overlays);
        if let Some(b) = bridge.filter(|_| spec.quest_extra == QuestExtra::Vanquish)
            && let Some((v, _)) = bridge_vanquish(b.at, res)
        {
            let (fixed, live) = crate::maps_hud::world::overlays::place_vanquish(
                &mut None,
                &v,
                &view,
                player.map_rect,
            );
            draw.vanquish = fixed;
            draw.vanquish_live = live;
        }
        if let Some(b) = bridge.filter(|_| spec.pathing == Some(true)) {
            let started = std::time::Instant::now();
            draw.pathing = crate::maps_hud::world::overlays::place_pathing(
                &mut None,
                Some(&b.overlay),
                (
                    eden_client::maps::pathing_overlay::draw::DrawStyle::default(),
                    0,
                    None,
                ),
                &view,
                player.map_rect,
            );
            println!(
                "  pathing: {} triangles, {} outline edges, scale {:?}, {:.3} ms",
                draw.pathing.as_ref().map_or(0, |p| p.draw.fill.len() / 3),
                draw.pathing.as_ref().map_or(0, |p| p.draw.outline.len()),
                draw.pathing.as_ref().map(|p| p.scale),
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        if spec.quest_path
            && let Some(agent) = player.agent
        {
            let prims = quest_prims(mission, agent.pos, [4000.0, 2500.0]);
            draw.lines =
                crate::maps_hud::world::overlays::mod_lines(&view, player.map_rect, &prims);
            println!("  quest path: {} lines", draw.lines.len());
        }
        if let Some(menu) = self.menu.take() {
            menu.close(tree);
        }
        if let Some(agent) = player.agent {
            match spec.quest_extra {
                QuestExtra::None | QuestExtra::Vanquish => {}
                QuestExtra::Playbook => {
                    use crate::maps_hud::world::overlays::{mod_fills, mod_lines};
                    let prims =
                        crate::maps_hud::overlay_shot::shot_playbook([agent.pos.x, agent.pos.y]);
                    draw.lines = mod_lines(&view, player.map_rect, &prims);
                    draw.meshes = mod_fills(&view, player.map_rect, &prims);
                    println!(
                        "  playbook: {} lines, {} fills",
                        draw.lines.len(),
                        draw.meshes.len()
                    );
                }
                QuestExtra::RealRoute => {
                    if let Some((prims, ..)) = &real {
                        draw.lines = crate::maps_hud::world::overlays::mod_lines(
                            &view,
                            player.map_rect,
                            prims,
                        );
                        println!("  real route: {} lines", draw.lines.len());
                    }
                }
                QuestExtra::Calculating => {
                    let routing = quest_routing(mission, agent.pos);
                    draw.status = crate::maps_hud::world::overlays::routing_status(routing);
                    println!("  routing: {routing}");
                }
                QuestExtra::MarkerMenu | QuestExtra::QuestMenu => {
                    let rect = tree.rect(self.map.frame).unwrap_or_default();
                    let at = [rect.w * 0.5 + 40.0, rect.h * 0.5 + 30.0];
                    let mut entries = if spec.quest_extra == QuestExtra::QuestMenu {
                        crate::maps_hud::world::menu::quest_entries()
                    } else {
                        Vec::new()
                    };
                    entries.extend(crate::maps_hud::world::menu::marker_entries(true));
                    self.menu =
                        eden_ui::game::world_map::MapMenu::open(tree, self.map.frame, at, &entries);
                    println!("  map menu: {} entries", entries.len());
                }
                QuestExtra::CartoMenu => {
                    let rect = tree.rect(self.map.frame).unwrap_or_default();
                    let at = [rect.w * 0.5 + 40.0, rect.h * 0.5 + 30.0];
                    let point = [1000.0, 1000.0];
                    let menu = crate::maps_hud::carto::CartoMenu {
                        target: Some(eden_client::maps::cartographer::Target::Custom {
                            wm: point,
                            goal: eden_client::maps::cartographer::Goal::Elsewhere,
                        }),
                        points: vec![point, [2000.0, 1000.0]],
                        map_fog: 12,
                        status: crate::maps_hud::carto::status(
                            Some(eden_client::maps::cartographer::Target::Custom {
                                wm: point,
                                goal: eden_client::maps::cartographer::Goal::Elsewhere,
                            }),
                            Some([1000.0, 1040.0]),
                            false,
                            Some(12),
                            true,
                        ),
                    };
                    let mut items: Vec<_> = crate::maps_hud::world::menu::marker_entries(true)
                        .into_iter()
                        .map(|(v, t)| (v, t, true))
                        .collect();
                    items.extend(crate::maps_hud::carto::menu_entries(&menu, point, 8.0));
                    self.menu = eden_ui::game::world_map::MapMenu::open_items(
                        tree,
                        self.map.frame,
                        at,
                        &items,
                    );
                    if let Some(menu) = &self.menu {
                        menu.fit_width(tree, res);
                    }
                    println!("  map menu: {} entries", items.len());
                }
            }
        }
        // Every location unlocked; by `m % 4`, normal and hard alike: both
        // bits (medal 3), the secondary (1), the primary (2), none (0).
        // Every other zone vanquished.
        let bits = eden_client::maps::world_map::icons::MissionBits {
            primary: vec![0x5555_5555; 32],
            secondary: vec![0x3333_3333; 32],
            hard_primary: vec![0x5555_5555; 32],
            hard_secondary: vec![0x3333_3333; 32],
            unlocked: vec![u32::MAX; 32],
            vanquish: vec![0x5555_5555; 32],
            ..Default::default()
        };
        // On the Jade Sea page, an **invented**
        // capture table: every Cantha location held, emblems `1 + m % 40`.
        let mut captures = eden_client::maps::world_map::capture::CaptureTable::default();
        if matches!(spec.at, PageAt::Mission(JADE_QUARRY_LUXON)) {
            for (m, z) in tables.zones.iter().enumerate() {
                let Ok(m) = u32::try_from(m) else {
                    continue;
                };
                if z.world == 2 {
                    let emblem = u16::try_from(1 + m % 40).unwrap_or(1);
                    captures.add(
                        m,
                        eden_client::maps::world_map::capture::CaptureEntry { faction: 1, emblem },
                    );
                }
            }
            // An invented front line: the contested towns (1..=18) split at 9,
            // as a mid-campaign boundary would.
            captures.finalize(9);
        }
        let (tags, labels) = crate::maps_hud::world::tags::tag_quads(
            &view,
            tables,
            res,
            &bits,
            spec.hard,
            &inputs.tag_context,
            1.0,
            &captures,
        );
        println!("  {} tag layers, {} labels", tags.len(), labels.len());
        // The frontier under the tags.
        draw.strips = crate::maps_hud::world::picture::world_strips(
            &view,
            &mut None,
            tables,
            captures.boundary(),
            res,
        );
        draw.strips_at = draw.quads.len();
        println!("  {} frontier strips", draw.strips.len());
        // The Cartographer on the Jade Sea page.
        if let PageAt::Mission(m @ JADE_QUARRY_LUXON) = spec.at {
            let (q, s) = carto_draw(m, true, None).quads(&|wm| {
                view.world_to_frame(eden_client::maps::world_map::WorldMapPos {
                    x: wm[0],
                    y: wm[1],
                })
            });
            draw.quads.extend(q);
            draw.sprites.extend(s);
        }
        draw.quads.extend(tags);
        draw.labels = labels;
        println!(
            "  {} quads, icon {:?}",
            draw.quads.len(),
            draw.icon.map(|i| i.at)
        );
        self.map.set_draw(tree, draw);
        self.controls.place(tree, res);
        // The pad as the input: the world map's input guide.
        let guide: Vec<_> = (0..)
            .map_while(|i| {
                eden_client::keybinds::gamepad::input_guide::definition(
                    i,
                    eden_client::keybinds::gamepad::input_guide::WORLD_MAP,
                    0,
                )
            })
            .collect();
        self.controls.set_guide_rows(tree, &guide);
        // The last page shows the elite filters'
        // button with its panel open (every switch but two on);
        // with the map switches, Hard mode as in an outpost;
        // "Show all areas" on, so "Highlight locked
        // areas" shows, and the quest switches.
        if let Some(elite) = self.elite.take() {
            elite.close(tree);
        }
        if page + 1 == WORLD_PAGE_SPECS.len() {
            let mut elite = eden_ui::game::world_map::EliteFilters::open(tree, &self.map);
            elite.toggle_panel(
                tree,
                eden_ui::game::world_map::PanelSettings {
                    elites: eden_client::maps::world_map::elites::Settings {
                        show: true,
                        professions: eden_client::maps::world_map::elites::PROFESSIONS_ALL & !0b100,
                        campaigns: eden_client::maps::world_map::elites::CAMPAIGNS_ALL & !0b10,
                        hide_captured: true,
                        profession_colours: true,
                    },
                    cartographer: true,
                    show_all: true,
                    hard_mode: Some(false),
                    highlight_locked: true,
                    quest_path: true,
                    all_quests: true,
                    quest_colours: false,
                    playbooks: true,
                    toolbox_lines: true,
                },
            );
            elite.place(tree, res);
            self.elite = Some(elite);
        }
        if let Some(info) = self.info.take() {
            info.close(tree);
        }
        match spec.info {
            PageInfo::Mission => self.open_info(tree, mission, &unlocked),
            PageInfo::Landmark => {
                let landmark = (0u32..)
                    .zip(&tables.zones)
                    .find(|(_, z)| {
                        z.world == world
                            && z.flags & crate::maps_hud::world::info::FLAG_LANDMARK != 0
                    })
                    .map(|(m, _)| m);
                match landmark {
                    Some(m) => self.open_info(tree, m, &unlocked),
                    None => println!("  no landmark in world {world}"),
                }
            }
            PageInfo::None => {}
        }
    }
}
