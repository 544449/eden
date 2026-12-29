//! The mission map shot's pages: [`MissionShot`] and its Vanquish pages.

use eden_client::maps::compass::GamePos;
use eden_client::ui_forms::UiForms;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::{Notify, Resources, Tree};

use super::world::{JADE_QUARRY_LUXON, quest_prims, real_route};
use super::{
    BRIDGE_MAP_FILE, BridgeMap, GRADIENT, TURNED, bridge_gradient, bridge_map, carto_draw,
    shot_row_state, synthetic_fog,
};
use crate::ui_demo::Content;

/// The mission map window on mission 10, the player at its rect's centre,
/// zoom 1 and 2.
pub(super) struct MissionShot {
    window: eden_ui::game::mission_map::MissionMapWindow,
    /// The row on its border, seven heroes (kept open).
    _flags: eden_ui::game::hero_flags::HeroFlagRow,
    /// The pathing pages' map, read once.
    #[allow(
        clippy::option_option,
        reason = "a read-once cache: None = not read yet, Some(None) = read, no bridge map"
    )]
    bridge: Option<Option<BridgeMap>>,
    /// The Vanquish overlay's skull button (pages 9 and 10: unlit, lit).
    skull: eden_ui::game::vanquish_button::VanquishButton,
}

impl MissionShot {
    pub(super) fn build(
        tree: &mut Tree,
        _res: &mut Resources,
        _forms: Option<UiForms>,
    ) -> Box<dyn Content> {
        // Titled as the host titles it.
        let name = crate::ui_pregame::exe_tables().0.name_id(10);
        let window = eden_ui::game::mission_map::MissionMapWindow::open(tree, name);
        // The title hotkey, the client's defaults.
        window.set_title_hotkey(
            tree,
            crate::skills_feed::hotkey_label(
                &crate::agent_view::input::key_binds(),
                crate::maps_hud::mission::OPEN_MISSION_MAP.0,
            ),
        );
        let mut flags = eden_ui::game::hero_flags::HeroFlagRow::on_mission_map(tree, &window);
        flags.set(tree, 7, shot_row_state);
        let skull = eden_ui::game::vanquish_button::VanquishButton::on_mission_map(tree, &window);
        Box::new(Self {
            window,
            _flags: flags,
            bridge: None,
            skull,
        })
    }
}

impl Content for MissionShot {
    fn on_notify(&mut self, _tree: &mut Tree, _res: &mut Resources, _notify: Notify) {}

    fn reset(&mut self, _tree: &mut Tree, _res: &mut Resources) {}

    fn load_viewports(&mut self, _viewports: Option<&mut UiViewports>) {}

    fn shot_pages(&self) -> &'static [&'static str] {
        &[
            "mission_z1",
            "mission_z2",
            "mission_quest_path",
            "mission_real_route",
            "mission_edge",
            // The Jade Quarry (Luxon)'s window with
            // the frontier (an invented boundary 9, as the world page's).
            "mission_jade_quarry_frontier",
            // The pathing map (OURS): the demo map at its bridge, zoom 2,
            // row off and on.
            "mission_pathing_off",
            "mission_pathing_on",
            // With the height gradient.
            "mission_pathing_gradient",
            // The Vanquish overlay (OURS, a GWToolbox mod): the bridge map,
            // row off / on with a foe alive and one last-known.
            "mission_vanquish_off",
            "mission_vanquish_on",
            // The minimap's range rings around the
            // player, a ping and a drawing.
            "mission_minimap_layers",
        ]
    }

    #[allow(
        clippy::too_many_lines,
        clippy::many_single_char_names,
        reason = "one arm per shot page, as the other shots; rects and byte pairs"
    )]
    fn shot_page(&mut self, tree: &mut Tree, res: &mut Resources, page: usize) {
        use eden_client::maps::mission_map::MissionMap;
        use eden_client::maps::world_map::Rect4f;
        // Pages 6 and 7: the demo map's bridge.
        let bridge = if page >= 6 {
            let Some(b) = self.bridge.get_or_insert_with(bridge_map).as_ref() else {
                println!("pathing pages: no Gw.dat, the pages show no map");
                return;
            };
            Some(b)
        } else {
            None
        };
        // Page 5 is a Cantha zone's, with the frontier.
        let mission: u32 = match (page, bridge.and_then(|b| b.mission)) {
            (5, _) => JADE_QUARRY_LUXON,
            (_, Some(m)) => m,
            _ => 10,
        };
        // Page 2 with pref `0x67` `DialogPinning` on: the pin.
        self.window.show_pin(tree, page == 1);
        let tables = crate::maps_hud::map_tables();
        let Some(zone) = tables.zone(mission) else {
            return;
        };
        let r = zone.rect_b;
        // Page 3: the real route, on the navmesh's own rect.
        let real = if page == 3 { real_route() } else { None };
        let query = real.as_ref().map_or(
            Rect4f {
                x0: 0.0,
                y0: 0.0,
                x1: (r.x1 - r.x0) as f32 * 96.0,
                y1: (r.y1 - r.y0) as f32 * 96.0,
            },
            |(_, rect, _)| *rect,
        );
        let query = bridge.map_or(query, |b| {
            let [x0, y0, x1, y1] = b.rect;
            Rect4f { x0, y0, x1, y1 }
        });
        let agent = real.as_ref().map_or(
            GamePos {
                x: query.x1 * 0.5,
                y: query.y1 * 0.5,
            },
            |(_, _, p)| *p,
        );
        let agent = bridge.map_or(agent, |b| b.at);
        let continent = tables.world(zone.world).map_or_default(|w| w.bounds);
        // The Vanquish pages zoomed all the way in: the fog's squares crisp.
        let mut zoom = match page {
            9.. => 3.5,
            1 | 6.. => 2.0,
            _ => 1.0,
        };
        let mut map = MissionMap::open(
            zone,
            tables.isolated_image(mission),
            crate::maps_hud::MISSION_MAP,
            continent,
            query,
            Some(agent),
            &mut zoom,
        );
        let rect = tree.rect(self.window.content).unwrap_or_default();
        map.set_dims([rect.w, rect.h], zoom);
        map.prepare(0.0, Some(agent), query, zoom);
        if page == 4 {
            // The view at the continent's west edge
            // (the clamp holds it in), north of the zone: the frame model's
            // ramp and the parchment under the unexplored chunks.
            #[allow(clippy::cast_precision_loss, reason = "world-map units")]
            let west = eden_client::maps::world_map::WorldMapPos {
                x: continent.x0 as f32,
                y: zone.rect_b.y0 as f32,
            };
            map.set_position(west, true, zoom);
        }
        // Page 5's grid is unexplored but for the
        // zone's centre, so the Cartographer has fog to suggest.
        let fog = if page == 5 {
            let mut f = eden_client::maps::cartography::Cartography::default();
            f.init_start([256, 288], 0).expect("dims");
            let c = [(r.x0 + r.x1) / 64, (r.y0 + r.y1) / 64];
            f.update(c, 1, [r.x0, r.y0, r.x1, r.y1]);
            f
        } else {
            synthetic_fog(zone.rect_b)
        };
        let mut draw =
            crate::maps_hud::mission::picture(&map, tables, res, zoom, TURNED, rect.h, Some(&fog));
        if page == 2 {
            // The quest-path mod: the marker north-east of the player.
            let prims = quest_prims(mission, agent, [query.x1 * 0.3, query.y1 * 0.35]);
            draw.lines = crate::maps_hud::mission::mod_lines(&map, rect.h, zoom, query, &prims);
        }
        if let Some((prims, ..)) = &real {
            draw.lines = crate::maps_hud::mission::mod_lines(&map, rect.h, zoom, query, prims);
        }
        self.skull.set(tree, page >= 9, page == 10);
        if let Some(b) = bridge.filter(|_| page == 10) {
            vanquish_page(&map, query, zoom, rect.h, b.at, res, &mut draw);
        }
        if let Some(b) = bridge.filter(|_| (7..=8).contains(&page)) {
            let (style, ramp) = if page == 8 {
                (GRADIENT, bridge_gradient(b, res))
            } else {
                (
                    eden_client::maps::pathing_overlay::draw::DrawStyle::default(),
                    None,
                )
            };
            let started = std::time::Instant::now();
            let p = crate::maps_hud::mission::pathing_on_pane(&map, query, &b.overlay, style);
            println!(
                "  pathing: {} triangles, {} outline edges, {:.3} ms",
                p.as_ref().map_or(0, |p| p.fill.len() / 3),
                p.as_ref().map_or(0, |p| p.outline.len()),
                started.elapsed().as_secs_f64() * 1000.0
            );
            draw.pathing = p.map(|p| eden_ui::game::world_map::MapPathing {
                ramp,
                ..crate::maps_hud::mission::place_on_pane(
                    &map,
                    rect.h,
                    zoom,
                    std::sync::Arc::new(p),
                )
            });
        }
        if page == 5 {
            let mut cache = None;
            let strips =
                crate::maps_hud::world::picture::frontier_strips(&mut cache, tables, Some(9));
            draw.strips = crate::maps_hud::mission::pane_strips(
                &map,
                tables,
                Some(mission),
                &strips,
                res,
                zoom,
                rect.h,
            );
            draw.strips_at = draw.quads.len();
            println!("  {} frontier strips", draw.strips.len());
            // The Cartographer on the same window.
            let h = rect.h;
            let (q, s) = carto_draw(mission, false, Some(&fog)).quads(&|wm| {
                let f = map.wm_to_frame(
                    eden_client::maps::world_map::WorldMapPos { x: wm[0], y: wm[1] },
                    zoom,
                );
                Some([f[0], h - f[1]])
            });
            draw.quads.extend(q);
            draw.sprites.extend(s);
        }
        if page == 11 {
            let h = rect.h;
            let game = |p: [f32; 2]| {
                let f = map.wm_to_frame(map.game_to_wm(p, query), zoom);
                [f[0], h - f[1]]
            };
            // The list's default circles.
            for (points, rgba, width_px) in eden_client::maps::compass::ranges::user_lines(
                &eden_client::maps::compass::ranges::default_user_circles(),
                [agent.x, agent.y],
                None,
            ) {
                draw.lines.push(eden_client::maps::overlay::SurfaceLine {
                    points: points.into_iter().map(&game).collect(),
                    width_px,
                    rgba,
                });
            }
            // Heart of Shadow on the bar and a foe
            // targeted 800 west (the HoS circle and line away from it), its
            // chain-aggro circle given an alpha (hidden at the default).
            let foe = eden_client::maps::compass::ranges::RangeTarget {
                pos: [agent.x - 800.0, agent.y],
                enemy: true,
                ally: false,
                dead: false,
            };
            let colours = eden_client::maps::compass::ranges::SpecialColours {
                chain: 0xFF99_4444,
                ..eden_client::maps::compass::ranges::SpecialColours::default()
            };
            for (points, rgba) in eden_client::maps::compass::ranges::special_lines(
                ([agent.x, agent.y], false),
                true,
                Some(foe),
                true,
                colours,
            ) {
                draw.lines.push(eden_client::maps::overlay::SurfaceLine {
                    points: points.into_iter().map(&game).collect(),
                    width_px: 1.0,
                    rgba,
                });
            }
            let mut canvas = eden_client::maps::canvas::StrokeCanvas::default();
            let word = |dx: f32, dy: f32| {
                let k = eden_client::maps::canvas::quantize(GamePos {
                    x: agent.x + dx,
                    y: agent.y + dy,
                });
                let [a, b] = k.x.to_le_bytes();
                let [c, d] = k.y.to_le_bytes();
                u32::from_le_bytes([a, b, c, d])
            };
            canvas.add_points(
                1,
                1,
                &[
                    word(-600.0, 300.0),
                    word(-300.0, 600.0),
                    word(0.0, 700.0),
                    word(400.0, 500.0),
                ],
                0,
            );
            canvas.add_ping(
                GamePos {
                    x: agent.x + 700.0,
                    y: agent.y - 400.0,
                },
                eden_client::maps::canvas::PING_RED,
            );
            canvas.advance(0.5);
            crate::maps_hud::mission::strokes_and_pings(
                &canvas,
                100_000,
                [0xFFFF_FFFF, 0x68FF_0000],
                &game,
                res,
                &mut draw,
            );
            // The symbols: the active quest near,
            // another far east (its edge arrow), all quests drawn.
            // The other quests' colour at alpha 0x80
            // (at GWToolbox's alpha-0 default it would draw nothing).
            let symbols = eden_client::maps::compass::symbols::symbols(
                &[
                    (1, [agent.x + 900.0, agent.y + 600.0]),
                    (2, [agent.x + 9000.0, agent.y - 1500.0]),
                ],
                Some(1),
                true,
                [agent.x, agent.y],
                (1.0, eden_client::maps::compass::symbols::COMPASS_RANGE),
                1.0,
                eden_client::maps::compass::symbols::SymbolColours {
                    other: 0x8000_6400,
                    ..eden_client::maps::compass::symbols::SymbolColours::default()
                },
            );
            draw.meshes
                .push(crate::maps_hud::mission::symbol_mesh(&symbols, &game));
        }
        println!(
            "mission page {page}: {:?}, {} quads, arrow {:?}, {} lines",
            map.availability,
            draw.quads.len(),
            draw.arrow.map(|a| a.at),
            draw.lines.len()
        );
        self.window.set_draw(tree, draw);
    }
}

/// The Vanquish pages' fixture: the bridge map's grid built from the player
/// at `at` (one sweep: the 5000 round it explored), its static layer and
/// registered image, a foe alive 800 east and one last-known 1500
/// south-west. `None` without the archive.
pub(super) fn bridge_vanquish(
    at: GamePos,
    res: &mut Resources,
) -> Option<(
    crate::maps_hud::vanquish::WorldVanquish,
    eden_ui::game::TextureRef,
)> {
    use eden_client::maps::vanquish_overlay::draw::{VanquishColours, static_draw};
    use eden_client::maps::vanquish_overlay::grid::{ExploreGrid, GridInputs, reachable_from};
    use eden_client::maps::vanquish_overlay::{FoeSample, VanquishTracker};
    let dat = crate::launcher::profile::game_dat()?;
    let loader = eden_client::map_content::geometry::MapLoader::open_legacy_archive(
        std::path::Path::new(&dat),
    )
    .ok()?;
    let ground = eden_client::maps::cartography::bake::ground_of(
        loader.asset_source().as_ref(),
        BRIDGE_MAP_FILE,
    )?;
    let p = [at.x, at.y];
    let inputs = GridInputs {
        path: std::sync::Arc::new(ground.path),
        player: Some((p, 0)),
        gates: ground.gates,
        blocked: eden_pathing::BlockedPlanes::default(),
    };
    let reachable = reachable_from(&inputs);
    let mut grid = ExploreGrid::build(&inputs.path, &reachable);
    grid.sweep(p);
    let foe = |id: u32, pos: [f32; 2]| FoeSample {
        id,
        pos,
        facing: 2.0,
        ty: eden_client::agent_text::filter::CharType {
            type_word: eden_client::agent_text::filter::LIVING_TYPE_WORD,
            relation: Some(eden_client::agent_text::filter::Relation::Enemy),
            status: 0,
            class_flags: 0,
            player: false,
            state_word: 0,
        },
    };
    let mut tracker = VanquishTracker::default();
    let near = [p[0] + 800.0, p[1] + 100.0];
    let gone = [p[0] - 1500.0, p[1] - 1100.0];
    tracker.update(1, Some(p), false, &[foe(1, near), foe(2, gone)]);
    tracker.update(1, Some(p), false, &[foe(1, near)]);
    let colours = VanquishColours::default();
    let (size, rgba) = grid.image(colours.grid());
    let image = res.register_nearest(size, rgba.into());
    println!(
        "  vanquish: grid {} x {}, {} reachable trapezoids, foes {:?}",
        grid.w,
        grid.h,
        reachable.len(),
        tracker.counts()
    );
    Some((
        crate::maps_hud::vanquish::WorldVanquish {
            static_draw: std::sync::Arc::new(static_draw(&grid, &colours)),
            tracker,
            player: Some(p),
            colours,
        },
        image,
    ))
}

/// The mission map's Vanquish overlay page ([`bridge_vanquish`]), the `252`
/// counts 40 killed / 60 to go.
#[allow(clippy::too_many_arguments, reason = "the page's inputs")]
fn vanquish_page(
    map: &eden_client::maps::mission_map::MissionMap,
    query: eden_client::maps::world_map::Rect4f,
    zoom: f32,
    height: f32,
    at: GamePos,
    res: &mut Resources,
    draw: &mut eden_ui::game::world_map::WorldMapDraw,
) {
    use eden_client::maps::vanquish_overlay::draw::{markers, projected};
    let Some((v, image)) = bridge_vanquish(at, res) else {
        return;
    };
    let to_wm = |q: [f32; 2]| {
        let w = map.game_to_wm(q, query);
        [w.x, w.y]
    };
    let wm = projected(&v.static_draw, &to_wm);
    draw.vanquish = Some(eden_ui::game::world_map::MapPathing {
        ramp: Some(image),
        ..crate::maps_hud::mission::place_on_pane(map, height, zoom, std::sync::Arc::new(wm))
    });
    let to_frame = |q: [f32; 2]| {
        let [x, y] = map.wm_to_frame(map.game_to_wm(q, query), zoom);
        [x, height - y]
    };
    draw.vanquish_live = Some(eden_ui::game::world_map::MapPathing {
        draw: std::sync::Arc::new(markers(&v.tracker, &to_frame, v.player, &v.colours, 1.0)),
        scale: [1.0, 1.0],
        offset: [0.0, 0.0],
        ramp: None,
    });
    draw.status = eden_client::maps::vanquish_overlay::label(v.tracker.counts(), (40, 60)).map(
        |(text, nums)| eden_client::ui_strings::StringKey::EdenArgs {
            text,
            nums,
            strs: [None, None],
        },
    );
}
