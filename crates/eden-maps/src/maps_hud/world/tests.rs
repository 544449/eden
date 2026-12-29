use eden_client::maps::world_map::draw::TileLayer;
use eden_client::maps::world_map::icons::MissionBits;
use eden_client::maps::world_map::tables::{MapTables, WorldData};
use eden_client::maps::world_map::{PlayerSample, Rect4f, Rect4u, WorldMapPos, WorldMapView};

use super::super::tiles::TileCache;
use super::{WorldMapHost, inputs};

/// Tyria's bounds.
const TYRIA: Rect4u = Rect4u {
    x0: 0,
    y0: 0,
    x1: 8192,
    y1: 9216,
};
/// Zone kinds: an outpost, an explorable area.
const OUTPOST: u32 = 10;
const EXPLORABLE: u32 = 2;

/// Three Tyrian zones: two outposts and an explorable area.
fn tables() -> MapTables {
    let zone = |kind, at: u32| {
        let rect = Rect4u {
            x0: at.saturating_sub(100),
            y0: at.saturating_sub(100),
            x1: at.saturating_add(100),
            y1: at.saturating_add(100),
        };
        eden_client::maps::world_map::ZoneMapData {
            kind,
            icon: [at, at],
            rect_a: rect,
            rect_b: rect,
            ..Default::default()
        }
    };
    MapTables {
        worlds: vec![WorldData {
            bounds: TYRIA,
            ..Default::default()
        }],
        zones: vec![
            zone(OUTPOST, 1000),
            zone(OUTPOST, 2000),
            zone(EXPLORABLE, 3000),
        ],
        ..Default::default()
    }
}

/// The tags the map makes on opening over mission 0 with `host`'s bits.
fn opened_tags(host: &WorldMapHost, t: &MapTables) -> Vec<u32> {
    let missions = [0, 1, 2];
    let player = PlayerSample {
        agent: None,
        camera: [0.0, 1.0],
        map_rect: Rect4f::default(),
    };
    let i = inputs(
        t,
        &missions,
        0,
        player,
        &host.unlocked,
        None,
        0,
        false,
        0,
        false,
    );
    let mut view = WorldMapView::open(0, TYRIA, WorldMapPos::default(), &i).expect("opens");
    view.set_frame_size([1024.0, 768.0], &i);
    view.tags().iter().map(|t| t.mission).collect()
}

/// `148`'s fifth array decides which locations have a tag; a `153`
/// adds one. Fails when the unlocked bits are read from the first array.
#[test]
fn the_unlocked_bits_decide_the_tags() {
    let t = tables();
    let mut host = WorldMapHost::default();
    assert!(opened_tags(&host, &t).is_empty(), "nothing unlocked");
    host.set_bits(
        MissionBits {
            primary: vec![0b010],
            unlocked: vec![0b101],
            ..Default::default()
        },
        t.zones.len(),
    );
    assert_eq!(opened_tags(&host, &t), [0, 2]);
    host.unlock(1, t.zones.len());
    assert_eq!(opened_tags(&host, &t), [0, 1, 2]);
}

/// The tiles in view are asked of the tile thread first, the coarse ones
/// under them before all, and the ring around them after. Fails when the ring
/// is asked for first: a player who downloads the tiles looks at an empty map
/// until the ones nobody sees are here.
#[test]
fn the_tiles_in_view_are_asked_for_before_the_ring() {
    let mut t = MapTables {
        zones: tables().zones,
        ..MapTables::from_mission_rows(&[])
    };
    // Where Tyria has a chunk in every cell.
    t.zones[2].rect_a = Rect4u {
        x0: 4700,
        y0: 4700,
        x1: 4900,
        y1: 4900,
    };
    let side = 200.0 * 96.0;
    let player = PlayerSample {
        agent: Some(eden_client::maps::world_map::AgentSample {
            pos: eden_client::maps::compass::GamePos {
                x: side * 0.5,
                y: side * 0.5,
            },
            facing: 0.0,
        }),
        camera: [0.0, 1.0],
        map_rect: Rect4f {
            x0: 0.0,
            y0: 0.0,
            x1: side,
            y1: side,
        },
    };
    let i = inputs(&t, &[2], 2, player, &[], None, 0, false, 0, false);
    let mut view = WorldMapView::open(0, TYRIA, WorldMapPos::default(), &i).expect("opens");
    view.set_frame_size([1024.0, 768.0], &i);
    let quads = view.tile_quads(&t);
    let details = quads.iter().filter(|q| q.layer == TileLayer::Detail);
    assert!(details.count() > 1, "zoomed in on the player");
    let mut seen = std::collections::BTreeSet::new();
    let in_view: Vec<u32> = quads
        .iter()
        .filter_map(|q| q.file)
        .filter(|file| seen.insert(*file))
        .collect();

    let (jobs, asked) = std::sync::mpsc::channel();
    let (_finished, done) = std::sync::mpsc::channel();
    let mut tiles = TileCache::over(jobs, done);
    let mut res = eden_ui::game::test_support::resources();
    res.set_decode_budget(Some(8));
    super::picture(&view, &t, &mut res, 1.0, None, None, Some(&mut tiles));
    let asked: Vec<u32> = asked.try_iter().collect();
    assert_eq!(asked.get(..in_view.len()), Some(&in_view[..]));
    assert!(asked.len() > in_view.len(), "then the ring");
}

/// In an instance below the continent the map opens with the inset (pref
/// `0x46` on); its close box's `CloseClicked` closes it as the toggle does:
/// the inset gone, the pref written off. Fails without the `CloseClicked` arm
/// of `notify`.
#[test]
fn the_inset_close_box_closes_the_inset() {
    use eden_ui::game::{Notify, ScaleInputs, Tree, UiScale, UiScaleLevel};
    let mut t = tables();
    // The explorable rect below Tyria's bounds: instance mode.
    t.zones[2].rect_b = Rect4u {
        x0: 2900,
        y0: 9300,
        x1: 3100,
        y1: 9500,
    };
    let mut res = eden_ui::game::test_support::resources();
    let mut tree = Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ));
    let query = Rect4f {
        x0: 0.0,
        y0: 0.0,
        x1: 200.0 * 96.0,
        y1: 200.0 * 96.0,
    };
    let agent = eden_client::maps::compass::GamePos {
        x: query.x1 * 0.5,
        y: query.y1 * 0.5,
    };
    let player = PlayerSample {
        agent: Some(eden_client::maps::world_map::AgentSample {
            pos: agent,
            facing: 0.0,
        }),
        camera: [0.0, 1.0],
        map_rect: query,
    };
    let mut host = WorldMapHost {
        mission_map: eden_client::instance::EXPLORABLE,
        ..WorldMapHost::default()
    };
    host.unlock(2, t.zones.len());
    let markers = eden_client::maps::mission_map::layers::Markers::default();
    let heroes = std::collections::BTreeMap::new();
    let carto = super::super::carto::CartoDraw::default();
    let mut zoom = 1.0;
    let mut frame = |host: &mut WorldMapHost, tree: &mut Tree| {
        host.frame(
            tree,
            &mut res,
            &t,
            player,
            None,
            super::InsetInputs {
                s: super::MissionInputs {
                    mission: Some(2),
                    map: eden_client::instance::EXPLORABLE,
                    agent: Some(agent),
                    observer: false,
                    camera: [0.0, 1.0],
                    query,
                },
                l: super::LayerInputs {
                    party: [0.0, 0.0],
                    ..super::LayerInputs::empty(&markers, &heroes, &carto)
                },
                zoom: &mut zoom,
            },
        );
    };
    host.toggle(&mut tree, &t, Some(2), player, true);
    frame(&mut host, &mut tree);
    let inset = host
        .open
        .as_ref()
        .and_then(|o| o.inset.as_ref())
        .map(super::Inset::frame_id)
        .expect("the pref opens the inset");
    host.notify(Notify::CloseClicked(inset));
    frame(&mut host, &mut tree);
    assert!(
        host.open.as_ref().is_some_and(|o| o.inset.is_none()),
        "the inset closed, the map open"
    );
    assert_eq!(host.take_inset_pref(), Some(false), "pref 0x46 off");
}

/// Opened in a guild hall the map has Leave
/// Guild Hall, whose press asks `CtoS 178` once and keeps the map open;
/// Close's press closes it. Outside a guild hall there is no such
/// button. Fails when the button is made unconditionally, or the unclaimed
/// press is dropped.
#[test]
fn the_map_buttons_leave_the_guild_hall_and_close() {
    use eden_client::maps::world_map::TravelRequest;
    use eden_ui::game::world_map::code;
    use eden_ui::game::{Notify, ScaleInputs, Tree, UiScale, UiScaleLevel};
    /// The guild hall zone kind.
    const GUILD_HALL: u32 = 4;
    let mut t = tables();
    t.zones[1].kind = GUILD_HALL;
    let mut res = eden_ui::game::test_support::resources();
    let mut tree = Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ));
    let player = PlayerSample {
        agent: None,
        camera: [0.0, 1.0],
        map_rect: Rect4f::default(),
    };
    let mut host = WorldMapHost::default();
    let mut zoom = 1.0;
    let markers = eden_client::maps::mission_map::layers::Markers::default();
    let heroes = std::collections::BTreeMap::new();
    let mut frame = |host: &mut WorldMapHost, tree: &mut Tree, zoom: &mut f32| {
        host.frame(
            tree,
            &mut res,
            &t,
            player,
            None,
            super::InsetInputs {
                s: super::MissionInputs {
                    mission: None,
                    map: 0,
                    agent: None,
                    observer: false,
                    camera: [0.0, 1.0],
                    query: Rect4f::default(),
                },
                l: super::LayerInputs {
                    party: [0.0, 0.0],
                    ..super::LayerInputs::empty(
                        &markers,
                        &heroes,
                        &super::super::carto::CartoDraw::default(),
                    )
                },
                zoom,
            },
        );
    };
    host.toggle(&mut tree, &t, Some(0), player, false);
    let map = host.open.as_ref().expect("open").ui.frame;
    assert_eq!(tree.child(map, code::LEAVE_GUILD_HALL), None, "an outpost");
    host.toggle(&mut tree, &t, None, player, false);
    frame(&mut host, &mut tree, &mut zoom);
    host.closing = None;
    host.toggle(&mut tree, &t, Some(1), player, false);
    let map = host.open.as_ref().expect("open").ui.frame;
    let leave = tree.child(map, code::LEAVE_GUILD_HALL).expect("child 1");
    host.notify(Notify::Activated(leave));
    frame(&mut host, &mut tree, &mut zoom);
    assert_eq!(host.travel, [TravelRequest::LeaveGuildHall]);
    assert!(host.open.is_some(), "the map stays open");
    let close = tree.child(map, code::CLOSE).expect("child 0");
    host.notify(Notify::Activated(close));
    frame(&mut host, &mut tree, &mut zoom);
    assert!(host.open.is_none(), "Close closes the map");
}

/// The travel tuple's `{territory, language}` is
/// the preferred district type on the session's inputs, not Eden's
/// fixed `(0, 0)`: a European account's prefs travel to Europe; a pref
/// past 6 falls back to the current territory. Fails when the session inputs
/// are ignored.
#[test]
fn the_travel_district_is_the_preferred_one() {
    use eden_client::maps::world_map::district::PreferredInputs;
    /// Europe and one of its outpost languages.
    const EUROPE: i32 = 2;
    const LANGUAGE: u32 = 3;
    let t = tables();
    let session = PreferredInputs {
        pref_territory: 2,
        pref_language: LANGUAGE,
        current: EUROPE,
        home: EUROPE,
        mission_language: 0,
        kind: None,
    };
    assert_eq!(
        super::info::preferred_district(&t, 0, Some(session)),
        (EUROPE, LANGUAGE)
    );
    let past = PreferredInputs {
        pref_territory: 7,
        ..session
    };
    assert_eq!(super::info::preferred_district(&t, 0, Some(past)).0, EUROPE);
    assert_eq!(
        super::info::preferred_district(&t, 0, None),
        (0, 0),
        "shots"
    );
}

/// Continent travel: the landmark's panel lists
/// the unlocked chapter ports of the *other* continents, and its
/// Travel with a port selected asks for that port. Fails when the landmark's
/// own world's port is kept.
#[test]
fn a_landmark_lists_the_other_continents_ports() {
    use eden_client::maps::world_map::TravelRequest;
    use eden_client::maps::world_map::ports::CHAPTER_PORTS;

    /// The Lion's Arch landmark's row (type 21, `0x10000`), invented.
    const LANDMARK: u32 = 3;
    let [gtob, lion, kaineng, kamadan, ..] = CHAPTER_PORTS.map(Option::unwrap_or_default);
    let mut t = tables();
    let rows = usize::try_from(kamadan).unwrap() + 1;
    t.zones
        .resize(rows, eden_client::maps::world_map::ZoneMapData::default());
    let set = |t: &mut MapTables, m: u32, world, kind, flags| {
        let z = &mut t.zones[usize::try_from(m).unwrap()];
        z.world = world;
        z.kind = kind;
        z.flags = flags;
    };
    set(&mut t, LANDMARK, 0, 21, super::info::FLAG_LANDMARK);
    set(&mut t, lion, 0, 13, 0);
    set(&mut t, kaineng, 2, 13, 0);
    set(&mut t, kamadan, 4, 13, 0);
    set(&mut t, gtob, 3, 13, 0);
    let all = vec![true; rows];
    assert_eq!(
        super::info::panel_ports(&t, LANDMARK, &all, false),
        [kamadan, kaineng, gtob],
        "chapters 5..1, then chapter 0's; not Lion's Arch"
    );
    assert!(
        super::info::panel_ports(&t, lion, &all, false).is_empty(),
        "not a landmark"
    );
    let mut locked = all.clone();
    locked[usize::try_from(kaineng).unwrap()] = false;
    assert_eq!(
        super::info::panel_ports(&t, LANDMARK, &locked, false),
        [kamadan, gtob]
    );

    let mut host = WorldMapHost::default();
    host.set_bits(
        MissionBits {
            unlocked: vec![u32::MAX; 15],
            ..Default::default()
        },
        rows,
    );
    let missions = [0, 1, 2];
    let player = PlayerSample {
        agent: None,
        camera: [0.0, 1.0],
        map_rect: Rect4f::default(),
    };
    let i = inputs(
        &t,
        &missions,
        0,
        player,
        &host.unlocked,
        None,
        0,
        false,
        0,
        false,
    );
    let mut view = WorldMapView::open(0, TYRIA, WorldMapPos::default(), &i).expect("opens");
    assert_eq!(
        view.travel(&t.zones, kaineng, 2, 0, 0),
        Some(TravelRequest::Mission {
            mission: kaineng,
            territory: 2,
            language: 0,
            district: 0,
        })
    );
    assert_eq!(view.travel(&t.zones, LANDMARK, 2, 0, 0), None, "a landmark");
}

/// The world map and a Cantha zone's Mission
/// Map both draw the shared frontier (one strip per region, each with
/// its texture), and neither draws it off Cantha. **Fails if** either
/// map drops the strips or the Cantha gate is lost.
#[test]
fn both_maps_draw_the_cantha_frontier() {
    use crate::maps_hud::mission::pane_strips;
    use eden_client::maps::mission_map::MissionMap;
    use eden_client::maps::world_map::frontier::{FRONTIER_WORLD, STRIP_FILES};
    use eden_client::ui_art::UiImage;
    use eden_ui::game::Resources;
    let mut t = tables();
    // A Kurzick town between two Luxon ones, 200 apart.
    for (m, z) in t.zones.iter_mut().enumerate() {
        z.world = FRONTIER_WORLD;
        z.icon = [1000 + 200 * u32::try_from(m).unwrap(), 1000];
    }
    t.factions = vec![[0, 1], [0, 0], [0, 1]];
    let mut res = eden_ui::game::test_support::resources();
    for file_id in STRIP_FILES {
        res.insert_image(UiImage {
            file_id,
            width: 1,
            height: 1,
            rgba: std::sync::Arc::from([0xff_u8; 4]),
        });
    }
    let missions = [0, 1, 2];
    let unlocked = [true; 3];
    let player = PlayerSample {
        agent: None,
        camera: [0.0, 1.0],
        map_rect: Rect4f::default(),
    };
    let i = inputs(
        &t, &missions, 0, player, &unlocked, None, 0, false, 0, false,
    );
    let open = |world| {
        let mut v = WorldMapView::open(world, TYRIA, WorldMapPos::default(), &i).expect("opens");
        v.set_frame_size([1024.0, 768.0], &i);
        v
    };
    let mut cache = None;
    let world = super::picture::world_strips(&open(FRONTIER_WORLD), &mut cache, &t, None, &mut res);
    assert_eq!(world.len(), 2, "a strip per region");
    assert_ne!(world[0].texture, world[1].texture);
    assert!(world.iter().all(|s| !s.indices.is_empty()));
    assert_eq!(
        super::picture::world_strips(&open(0), &mut cache, &t, None, &mut res),
        []
    );

    let strips = super::picture::frontier_strips(&mut cache, &t, None);
    let mut zoom = 1.0;
    let query = Rect4f {
        x0: 0.0,
        y0: 0.0,
        x1: 9216.0,
        y1: 6144.0,
    };
    let mut map = MissionMap::open(
        &t.zones[1],
        0,
        crate::maps_hud::MISSION_MAP,
        TYRIA,
        query,
        None,
        &mut zoom,
    );
    map.set_dims([400.0, 300.0], zoom);
    assert!(!map.isolated());
    let pane = |res: &mut Resources, t: &MapTables, m| {
        pane_strips(&map, t, Some(m), &strips, res, zoom, 300.0)
    };
    assert_eq!(pane(&mut res, &t, 1).len(), 2, "the Mission Map too");
    let mut tyria = t.clone();
    tyria.zones[1].world = 0;
    assert_eq!(pane(&mut res, &tyria, 1), [], "off Cantha");
}

/// The zoom-out hides the info panel once, as the zoom-out starts; while the
/// map stays zoomed out a panel opened there stays. Fails when the panel is
/// closed on every zoomed-out frame.
#[test]
fn only_the_zoom_out_start_hides_the_info_panel() {
    use super::zoom_out_start;
    assert!(zoom_out_start(false, true), "zooming out from in: hide");
    assert!(!zoom_out_start(true, true), "still out: a new panel stays");
    assert!(!zoom_out_start(false, false));
    assert!(!zoom_out_start(true, false));
}

/// The pathing map on the world map: a zone with both rects zero has no
/// place there and draws nothing; a zone with one
/// draws the whole map, past its rect. Fails when a zero rect places the mesh
/// at the origin, or the map is cut at the zone rect.
#[test]
fn a_zone_with_both_rects_zero_draws_no_pathing_map() {
    use eden_assets::map::path::Trapezoid;
    use eden_client::maps::pathing_overlay::{HeightSource, assemble, plane_mesh};
    // A square larger than the 9600 x 9600 map.
    let square = Trapezoid {
        neighbours: [Trapezoid::NO_NEIGHBOUR; 4],
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: -2000.0,
        x_top_right: 12_000.0,
        y_top: 12_000.0,
        x_bottom_left: -2000.0,
        x_bottom_right: 12_000.0,
        y_bottom: -2000.0,
    };
    let (mesh, _) = plane_mesh(0, None, &[square], HeightSource::Terrain, &|_, _| 0.0);
    let overlay = assemble(1, vec![mesh]);
    let map = Rect4f {
        x0: 0.0,
        y0: 0.0,
        x1: 9600.0,
        y1: 9600.0,
    };
    assert_eq!(
        super::overlays::pathing_on_world(
            Rect4u::default(),
            map,
            &overlay,
            eden_client::maps::pathing_overlay::draw::DrawStyle::default()
        ),
        None
    );
    let zone = Rect4u {
        x0: 1000,
        y0: 2000,
        x1: 1100,
        y1: 2100,
    };
    let got = super::overlays::pathing_on_world(
        zone,
        map,
        &overlay,
        eden_client::maps::pathing_overlay::draw::DrawStyle::default(),
    )
    .expect("a zone rect");
    assert_ne!(got.fill, Vec::<[f32; 2]>::new());
    // 9600 game units are the 100-unit rect: the square's -2000 and 12000
    // land at about -21 and 125.
    let xs = || got.fill.iter().map(|p| p[0]);
    let lo = xs().fold(f32::INFINITY, f32::min);
    let hi = xs().fold(f32::NEG_INFINITY, f32::max);
    assert!(
        lo < -20.0 && hi > 120.0,
        "not cut at the zone rect: {lo}..{hi}"
    );
    assert_eq!(got.fill.len(), 6, "two whole triangles");
}

/// The Vanquish layer on the world map shades nothing (like
/// GWToolbox): no frame quad and no grid image, only the border and the
/// frontier lines. Fails when the frame dims the continent round the zone, or
/// the grid image's dark box covers it.
#[test]
fn the_world_vanquish_layer_draws_lines_and_no_shading() {
    use eden_client::maps::vanquish_overlay::draw::{VanquishColours, projected, static_draw};
    use eden_client::maps::vanquish_overlay::grid::ExploreGrid;
    // 78-unit cells: x -156..7644, y 780..8580 in the 9600 map.
    let mut grid = ExploreGrid::default();
    grid.x0 = -2;
    grid.y0 = 10;
    grid.w = 100;
    grid.h = 100;
    let d = static_draw(&grid, &VanquishColours::default());
    let map = Rect4f {
        x0: 0.0,
        y0: 0.0,
        x1: 9600.0,
        y1: 9600.0,
    };
    let zone = Rect4u {
        x0: 1000,
        y0: 2000,
        x1: 1100,
        y1: 2100,
    };
    let to_wm = |p: [f32; 2]| {
        eden_client::maps::overlay::game_to_world(zone, map, p)
            .map_or([0.0, 0.0], |m| [m.x - 1000.0, m.y - 2000.0])
    };
    let whole = projected(&d, &to_wm);
    assert!(
        whole.fill.len() > 6,
        "the uncut layer has the image and the frame"
    );
    let got = super::overlays::vanquish_on_world(&d, &to_wm);
    assert!(
        got.fill.is_empty() && got.fill_rgba.is_empty(),
        "no shading"
    );
    assert_eq!(
        (got.ground_len, got.ground_uv.len()),
        (0, 0),
        "no grid image"
    );
    assert_eq!(got.outline, whole.outline, "the border and frontier kept");
}

/// The world map's Vanquish projection is kept for its source layer (held,
/// compared by identity), zone and map rect: another layer, zone or rect
/// projects again. **Fails if** the key is the source's address alone (a
/// new layer at a freed address, or another zone, is served the old one).
#[test]
fn the_vanquish_projection_follows_its_layer_zone_and_rect() {
    use super::overlays::vanquish_cached;
    use eden_client::maps::pathing_overlay::draw::PathingDraw;
    use std::sync::Arc;
    let layer = Arc::new(PathingDraw::default());
    let rect = [1_u32, 2, 3, 4];
    let cache = (
        Arc::clone(&layer),
        TYRIA,
        rect,
        Arc::new(PathingDraw::default()),
    );
    assert!(vanquish_cached(Some(&cache), &layer, TYRIA, rect));
    let other = Rect4u { x1: 4096, ..TYRIA };
    assert!(
        !vanquish_cached(Some(&cache), &layer, other, rect),
        "another zone"
    );
    assert!(
        !vanquish_cached(Some(&cache), &layer, TYRIA, [0; 4]),
        "another rect"
    );
    let next = Arc::new(PathingDraw::default());
    assert!(
        !vanquish_cached(Some(&cache), &next, TYRIA, rect),
        "another layer"
    );
    assert!(Arc::strong_count(&layer) > 1, "the source is held");
}
