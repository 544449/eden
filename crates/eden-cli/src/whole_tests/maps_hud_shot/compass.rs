//! The compass shot's pages: [`CompassShot`] and its synthetic dots.

use eden_client::maps::compass::flags::FlagLayout;
use eden_client::maps::compass::pathing::PathingMode;
use eden_client::maps::compass::{
    CompassBasis, CompassFacing, GamePos, facing_arrow, rose_transform,
};
use eden_client::ui_forms::UiForms;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::compass::{Compass, CompassModel, canvas_of, canvas_rect};
use eden_ui::game::{Notify, Resources, Tree};

use super::mission::bridge_vanquish;
use super::world::{quest_prims, real_route};
use super::{
    BridgeMap, GRADIENT, TURNED, bridge_gradient, bridge_map, hero_buttons, shot_row_none,
    shot_row_state,
};
use crate::ui_demo::Content;

/// The pages, as file stems.
pub(super) const PAGES: [&str; 26] = [
    "compass_turned",
    "compass_locked",
    "compass_terrain",
    "compass_heroes3",
    "compass_heroes7",
    "compass_heroes7_client",
    "compass_quest_path",
    "compass_real_route",
    // The arc, and the row and arc with no flag placed.
    "compass_heroes7_arc",
    "compass_heroes7_none",
    "compass_heroes7_arc_none",
    // The pathing map (OURS) at the demo map's bridge: row off, over the
    // terrain, instead of it.
    "compass_pathing_off",
    "compass_pathing_over",
    "compass_pathing_replace",
    // The height gradient, over the terrain and instead of it.
    "compass_pathing_gradient",
    "compass_pathing_gradient_replace",
    // The Vanquish overlay's compass row on (OURS), at the bridge.
    "compass_vanquish",
    // Page 6 with the other quests' colour given
    // an alpha (GWToolbox's defaults draw no other-quest star: alpha 0).
    "compass_quest_colours",
    // The range circles on the compass (`EdenCompassRanges`,
    // OURS): the list's defaults, Heart of Shadow and a foe 800 west.
    "compass_ranges",
    // The shadow-step marker and line, and a
    // Recall line to a target near compass range (GWToolbox's defaults).
    "compass_shadow_step",
    // Hero flag circles (a hero flag and the
    // party's) over a disc in the "Map background" colour (no terrain, as
    // with the pathing map replacing it).
    "compass_hero_flags",
    // The flag buttons hidden (7 heroes).
    "compass_flags_hidden",
    // Page 2's agents and two hidden NPCs (a
    // minipet north-east, an invisible NPC west), "Show hidden NPCs" on.
    "compass_hidden_npcs",
    // `EDEN_SHOT_PLAYBOOK`'s drawings round the player (outlines, fills cut
    // at the disc), over page 2's terrain.
    "compass_playbook",
    // Page 2's agents as the seeded Agent Appearance rules draw them
    // (GWToolbox's markers: shapes, sizes, the target's border).
    "compass_appearance",
    // The stars of a newly set quest point, half a second in, on the rim's
    // arrow.
    "compass_quest_effect",
];

pub(super) struct CompassShot {
    compass: Compass,
    terrain: crate::maps_hud::frame::DiscTerrain,
    /// The pathing pages' map, read once.
    #[allow(
        clippy::option_option,
        reason = "a read-once cache: None = not read yet, Some(None) = read, no bridge map"
    )]
    bridge: Option<Option<BridgeMap>>,
    /// The row under the compass.
    flags: eden_ui::game::hero_flags::HeroFlagRow,
}

impl CompassShot {
    pub(super) fn build(
        tree: &mut Tree,
        _res: &mut Resources,
        _forms: Option<UiForms>,
    ) -> Box<dyn Content> {
        let root = tree.root();
        Box::new(Self {
            compass: Compass::open(tree),
            terrain: crate::maps_hud::frame::DiscTerrain::default(),
            bridge: None,
            flags: eden_ui::game::hero_flags::HeroFlagRow::open(
                tree,
                root,
                [0.0, 0.0],
                None,
                eden_ui::game::hero_flags::Align::Centre,
            ),
        })
    }

    /// Page 2's terrain: the first world-0 zone with a rect B and no
    /// isolated image, the map rect its rect's size in game units, the
    /// origin at its centre.
    fn terrain(
        &mut self,
        res: &mut Resources,
        basis: CompassBasis,
    ) -> Option<(
        eden_ui::game::TextureRef,
        eden_ui::game::content::TexTransform,
    )> {
        let tables = crate::maps_hud::map_tables();
        let (mission, zone) = tables.zones.iter().enumerate().find(|(m, z)| {
            z.world == 0
                && z.rect_b.x1 > z.rect_b.x0 + 100
                && z.rect_b.y1 > z.rect_b.y0 + 100
                && tables.isolated_image(u32::try_from(*m).unwrap_or(0)) == 0
        })?;
        #[allow(clippy::cast_precision_loss, reason = "world-map units")]
        let map = [
            0.0,
            0.0,
            (zone.rect_b.x1 - zone.rect_b.x0) as f32 * 96.0,
            (zone.rect_b.y1 - zone.rect_b.y0) as f32 * 96.0,
        ];
        let at = GamePos {
            x: map[2] * 0.5,
            y: map[3] * 0.5,
        };
        println!("terrain page: mission {mission}, rect B {:?}", zone.rect_b);
        self.terrain.update(
            res,
            tables,
            u32::try_from(mission).ok()?,
            crate::maps_hud::MISSION_MAP,
            map,
            at,
            basis,
        )
    }
}

impl CompassShot {
    /// Page 16: the Vanquish overlay on the compass over the bridge's terrain.
    fn vanquish_page(
        &mut self,
        res: &mut Resources,
        basis: CompassBasis,
        model: CompassModel,
    ) -> CompassModel {
        let Some(b) = self.bridge.get_or_insert_with(bridge_map).as_ref() else {
            return model;
        };
        let at = b.at;
        let terrain = b.mission.and_then(|mission| {
            self.terrain.update(
                res,
                crate::maps_hud::map_tables(),
                mission,
                crate::maps_hud::MISSION_MAP,
                b.rect,
                at,
                basis,
            )
        });
        let Some((v, image)) = bridge_vanquish(at, res) else {
            return model;
        };
        let layer = crate::maps_hud::vanquish::VanquishLayer {
            static_draw: &v.static_draw,
            image: Some(image),
            tracker: &v.tracker,
            player: v.player,
            colours: v.colours,
            status: (0, 0),
            navigating: false,
        };
        let side = 244.5;
        let v = crate::maps_hud::vanquish::on_compass(&layer, at, basis, side);
        CompassModel {
            terrain,
            vanquish: Some(v),
            ..model
        }
    }

    /// Pages 11-15: the bridge's surroundings, the pathing map off, over
    /// the terrain disc, instead of it; then with the height gradient.
    fn pathing_page(
        &mut self,
        res: &mut Resources,
        basis: CompassBasis,
        (mode, gradient): (PathingMode, bool),
        model: CompassModel,
    ) -> CompassModel {
        let Some(b) = self.bridge.get_or_insert_with(bridge_map).as_ref() else {
            println!("pathing pages: no Gw.dat, the pages show no map");
            return model;
        };
        let terrain = match (mode, b.mission) {
            (PathingMode::Replace, _) | (_, None) => None,
            (_, Some(mission)) => self.terrain.update(
                res,
                crate::maps_hud::map_tables(),
                mission,
                crate::maps_hud::MISSION_MAP,
                b.rect,
                b.at,
                basis,
            ),
        };
        let (style, ramp) = if gradient {
            (GRADIENT, bridge_gradient(b, res))
        } else {
            (
                eden_client::maps::pathing_overlay::draw::DrawStyle::default(),
                None,
            )
        };
        let started = std::time::Instant::now();
        let pathing = (mode != PathingMode::Off).then(|| {
            eden_client::maps::compass::pathing::on_compass(&b.overlay, b.at, basis, style)
        });
        if let Some(p) = &pathing {
            println!(
                "pathing page {mode:?}: {} triangles, {} outline edges, {:.3} ms",
                p.fill.len() / 3,
                p.outline.len(),
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        CompassModel {
            terrain,
            pathing: pathing.map(|p| (p, ramp)),
            ..model
        }
    }
}

impl Content for CompassShot {
    fn on_notify(&mut self, _tree: &mut Tree, _res: &mut Resources, _notify: Notify) {}

    fn reset(&mut self, _tree: &mut Tree, _res: &mut Resources) {}

    fn load_viewports(&mut self, _viewports: Option<&mut UiViewports>) {}

    fn shot_pages(&self) -> &'static [&'static str] {
        &PAGES
    }

    /// Page 0: unlocked, the camera turned 30° (the letters turn); page 1:
    /// locked north-up with the arrow along the camera; page 2: page 0 over
    /// a zone's terrain.
    #[allow(clippy::too_many_lines, reason = "the shot pages in order, each named")]
    fn shot_page(&mut self, tree: &mut Tree, res: &mut Resources, page: usize) {
        let facing = CompassFacing::INITIAL.update(TURNED[0], TURNED[1]);
        let locked = page == 1;
        let basis: CompassBasis = facing.basis(locked);
        let rect = tree.rect(self.compass.frame).unwrap_or_default();
        let side = canvas_of(canvas_rect(rect)).side;
        self.flags.set(tree, 0, shot_row_state);
        let at = GamePos { x: 0.0, y: 0.0 };
        let model = CompassModel {
            rose: rose_transform(basis),
            arrow: facing_arrow(locked, Some(at), at, basis, facing, [side, side], false),
            terrain: if page == 2 {
                self.terrain(res, basis)
            } else {
                None
            },
            ..CompassModel::default()
        };
        let model = if page == 2 || page == 22 {
            let (dots, ring) = synthetic_dots(basis, page == 22);
            // A received stroke (a loop south-east of the player), played back,
            // and a received ping to the north-west, half a second old.
            let mut strokes = eden_client::maps::canvas::StrokeCanvas::default();
            let knot = |x: i16, y: i16| u32::from(x as u16) | (u32::from(y as u16) << 16);
            let loop_knots: Vec<u32> = (0..12u8)
                .map(|i| {
                    let a = f32::from(i) * 0.5;
                    knot(
                        (12.0 + 8.0 * a.cos()) as i16,
                        (-10.0 + 6.0 * a.sin()) as i16,
                    )
                })
                .collect();
            strokes.add_points(2, 7, &loop_knots, 0);
            strokes.add_ping(
                GamePos {
                    x: -2000.0,
                    y: 1500.0,
                },
                0xFFFF_0000,
            );
            strokes.advance(0.5);
            let side = [canvas_of(canvas_rect(rect)).side; 2];
            CompassModel {
                dots,
                ring,
                ribbons: strokes.ribbons(at, basis, side, 1000),
                pings: strokes.ping_draws(at, basis, side),
                ..model
            }
        } else if let Some((heroes, layout, any)) = match page {
            3 => Some((3, FlagLayout::Row, true)),
            4 => Some((7, FlagLayout::Row, true)),
            5 => Some((7, FlagLayout::Client, true)),
            8 => Some((7, FlagLayout::Arc, true)),
            9 => Some((7, FlagLayout::Row, false)),
            10 => Some((7, FlagLayout::Arc, false)),
            21 => Some((7, FlagLayout::Hidden, true)),
            _ => None,
        } {
            // `EdenPref::CompassFlagLayout`: the client's buttons on the
            // compass, Eden's row under it or its arc round the rim.
            let flag_row = layout != FlagLayout::Client;
            if layout == FlagLayout::Arc {
                self.flags.place_arc(tree, rect);
                eden_ui::game::hero_flags::keep_under(tree, self.flags.frame, self.compass.frame);
            } else {
                let [x, y] = eden_ui::game::compass::bezel_bottom(rect);
                self.flags
                    .place(tree, [x, y + eden_ui::game::hero_flags::COMPASS_GAP]);
            }
            let n = if flag_row && layout != FlagLayout::Hidden {
                heroes
            } else {
                0
            };
            if any {
                self.flags.set(tree, n, shot_row_state);
            } else {
                self.flags.set(tree, n, shot_row_none);
            }
            CompassModel {
                buttons: (!flag_row).then(|| hero_buttons(heroes)),
                ..model
            }
        } else if page == 6 || page == 17 {
            // The quest-path mod: a marker 6000 north-east (past the disc,
            // so the line is cut at the rim) and one 1500 south-west, over
            // page 2's terrain.
            let mut prims = quest_prims(10, at, [4200.0, 4300.0]);
            prims.extend(quest_prims(10, at, [-1200.0, -900.0]));
            CompassModel {
                lines: eden_client::maps::overlay::on_compass(&prims, at, basis),
                terrain: self.terrain(res, basis),
                // The locator on the far marker (the rim's arrow).
                locator: Some(eden_client::maps::compass::locator::QuestLocator::at(
                    GamePos {
                        x: 4200.0,
                        y: 4300.0,
                    },
                    at,
                    basis,
                    0.0,
                )),
                // GWToolbox's symbols on both markers
                // (the far one's edge arrow), all quests.
                // Page 6 at GWToolbox's defaults (the
                // other quests' colour `0x00006400` has alpha 0: no star, as
                // `draw_quest_marker`'s "Skip invisible quests"); page 17
                // with that colour at alpha 0x80.
                symbols: {
                    use eden_client::maps::compass::symbols as sym;
                    let defaults = sym::SymbolColours::default();
                    let colours = if page == 17 {
                        sym::SymbolColours {
                            other: 0x8000_6400,
                            ..defaults
                        }
                    } else {
                        defaults
                    };
                    let t = sym::symbols(
                        &[(1, [4200.0, 4300.0]), (2, [-1200.0, -900.0])],
                        Some(1),
                        true,
                        [at.x, at.y],
                        (sym::COMPASS_ZOOM, eden_client::maps::compass::COMPASS_REACH),
                        1.0,
                        colours,
                    );
                    sym::on_compass(&t, at, basis)
                },
                ..model
            }
        } else if page == 23 {
            let prims = crate::maps_hud::overlay_shot::shot_playbook([at.x, at.y]);
            let (lines, fills) =
                crate::maps_hud::frame::playbook_on_compass(&prims, at, basis, side);
            CompassModel {
                lines,
                fills,
                terrain: self.terrain(res, basis),
                ..model
            }
        } else if page == 18 {
            // As the mission map's page 11, on the compass
            // (`MapsHud`'s `compass_ranges` arm), over page 2's terrain.
            use eden_client::maps::compass::ranges;
            use eden_client::maps::overlay::{OverlayPrim, Polyline, Space, on_compass};
            let line = |points: Vec<[f32; 2]>, rgba: u32, width_px: f32| {
                OverlayPrim::Polyline(Polyline {
                    points,
                    planes: Vec::new(),
                    space: Space::Game,
                    width: eden_client::maps::line_width::LineWidth::pixels(width_px),
                    rgba,
                })
            };
            let foe = ranges::RangeTarget {
                pos: [at.x - 800.0, at.y],
                enemy: true,
                ally: false,
                dead: false,
            };
            let colours = ranges::SpecialColours {
                chain: 0xFF99_4444,
                ..ranges::SpecialColours::default()
            };
            let prims: Vec<OverlayPrim> =
                ranges::user_lines(&ranges::default_user_circles(), [at.x, at.y], None)
                    .into_iter()
                    .map(|(p, rgba, w)| line(p, rgba, w))
                    .chain(
                        ranges::special_lines(
                            ([at.x, at.y], false),
                            true,
                            Some(foe),
                            true,
                            colours,
                        )
                        .into_iter()
                        .map(|(p, rgba)| line(p, rgba, 1.0)),
                    )
                    .collect();
            CompassModel {
                lines: on_compass(&prims, at, basis),
                terrain: self.terrain(res, basis),
                ..model
            }
        } else if page == 19 {
            // As `MapsHud`'s `step_lines`.
            use eden_client::maps::compass::shadow_step::{
                StepColours, marker, recall_line, step_line,
            };
            use eden_client::maps::overlay::{OverlayPrim, Polyline, Space, on_compass};
            let c = StepColours::default();
            let me = [at.x, at.y];
            let mark = Some([at.x + 1500.0, at.y + 1200.0]);
            let mut lines = marker(mark, c.mark);
            lines.extend(step_line(mark, Some(me), c.line));
            lines.extend(recall_line(Some([at.x - 4500.0, at.y]), Some(me), c));
            let prims: Vec<OverlayPrim> = lines
                .into_iter()
                .map(|(points, rgba)| {
                    OverlayPrim::Polyline(Polyline {
                        points,
                        planes: Vec::new(),
                        space: Space::Game,
                        width: eden_client::maps::line_width::LineWidth::pixels(1.0),
                        rgba,
                    })
                })
                .collect();
            CompassModel {
                lines: on_compass(&prims, at, basis),
                terrain: self.terrain(res, basis),
                ..model
            }
        } else if page == 20 {
            // As `MapsHud`'s circles and disc.
            use eden_client::maps::compass::flags::FlagSlots;
            use eden_client::maps::overlay::{OverlayPrim, Polyline, Space, on_compass};
            let mut slots = FlagSlots::default();
            slots.set(
                0,
                GamePos {
                    x: at.x + 1200.0,
                    y: at.y + 900.0,
                },
                &[],
            );
            slots.set(
                1,
                GamePos {
                    x: at.x - 1500.0,
                    y: at.y - 600.0,
                },
                &[],
            );
            let prims: Vec<OverlayPrim> = slots
                .circles(0xFF66_6677)
                .into_iter()
                .map(|(points, rgba)| {
                    OverlayPrim::Polyline(Polyline {
                        points,
                        planes: Vec::new(),
                        space: Space::Game,
                        width: eden_client::maps::line_width::LineWidth::pixels(2.0),
                        rgba,
                    })
                })
                .collect();
            CompassModel {
                lines: on_compass(&prims, at, basis),
                flags: slots.draws(at, basis),
                disc_colour: Some([20, 30, 60, 200]),
                terrain: None,
                ..model
            }
        } else if page == 7 {
            // A real route on mission 10's navmesh, around the player.
            let lines = real_route().map_or_else(Vec::new, |(prims, _, player)| {
                eden_client::maps::overlay::on_compass(&prims, player, basis)
            });
            println!("compass page 7: {} real-route lines", lines.len());
            CompassModel { lines, ..model }
        } else if page == 16 {
            self.vanquish_page(res, basis, model)
        } else if page == 24 {
            let (_, ring) = synthetic_dots(basis, false);
            CompassModel {
                markers: appearance_markers(basis),
                ring,
                terrain: self.terrain(res, basis),
                ..model
            }
        } else if page == 25 {
            use eden_client::maps::compass::{locator::QuestLocator, quest_effect::QuestEffect};
            let point = GamePos {
                x: 4200.0,
                y: 4300.0,
            };
            CompassModel {
                locator: Some(QuestLocator::at(point, at, basis, 0.0)),
                quest_effect: (0..30)
                    .try_fold(QuestEffect::default(), |e, _| e.advance(1.0 / 60.0)),
                terrain: self.terrain(res, basis),
                ..model
            }
        } else if let Some(&page_mode) = [
            (PathingMode::Off, false),
            (PathingMode::Over, false),
            (PathingMode::Replace, false),
            (PathingMode::Over, true),
            (PathingMode::Replace, true),
        ]
        .get(page.wrapping_sub(11))
        {
            self.pathing_page(res, basis, page_mode, model)
        } else {
            model
        };
        self.compass.set_model(tree, model);
    }
}

/// Page 24: page 2's agents' markers under the seeded Agent Appearance
/// rules (the tear by default, size 100, the target's border 50), each
/// turned a different way.
fn appearance_markers(basis: CompassBasis) -> eden_client::maps::compass::symbols::Triangles {
    use eden_client::maps::compass::{markers, symbols};
    use eden_client::qol::agent_appearance::{
        CircleStyle, Defaults, Rules, Shape, default_rules, resolve,
    };
    let agents = page_agents();
    let rules = Rules::compile(default_rules(100.0), 0, false);
    let defaults = Defaults {
        shape: Shape::Tear,
        color: 0xFFFF_FFFF,
        agent_border: 0.0,
        target_border: 50.0,
        size: 100.0,
        damaged_modifier: 0x0050_5050,
        circle: CircleStyle::default(),
    };
    let target = Some(3);
    let mut t = symbols::Triangles::default();
    for (k, a) in (0u8..).zip(&agents) {
        if a.ty.class_flags & eden_client::agent_text::filter::class_flag::NEVER != 0 {
            continue;
        }
        let matched = rules.matches(&eden_client::maps::dots::appearance_key(
            a,
            target,
            (0, 0, 0),
        ));
        let appearance = resolve(&matched, &defaults, Some(a.id) == target, false);
        let (sin, cos) = (f32::from(k) * 0.9).sin_cos();
        markers::appearance(&mut t, [a.pos.x, a.pos.y], [cos, sin], &appearance);
    }
    symbols::on_compass(&t, GamePos { x: 0.0, y: 0.0 }, basis)
}

/// Page 2's agents, with the relations Eden cannot feed yet: an ally, two
/// foes (one dead, one targeted), an NPC, a spirit, around the origin.
fn synthetic_dots(
    basis: CompassBasis,
    show_hidden: bool,
) -> (
    Vec<eden_client::maps::dots::Dot>,
    Option<eden_client::maps::dots::TargetRing>,
) {
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::maps::dots::{DotFrame, gather};
    let o = 0.0;
    gather(
        &page_agents(),
        &DotFrame {
            origin: GamePos { x: o, y: o },
            basis,
            viewpoint: Some(1),
            rotation_locked: false,
            target: Some(3),
            map: MissionMap::Explorable,
            party_size: 1,
            show_hidden,
        },
    )
}

/// Page 2's agents (two of them hidden NPCs).
fn page_agents() -> [eden_client::maps::dots::DotAgent; 8] {
    use eden_client::agent_text::filter::{CharType, LIVING_TYPE_WORD, Relation, status};
    use eden_client::maps::dots::DotAgent;
    let agent = |id: u32, x: f32, y: f32, relation: Relation, dead: bool| DotAgent {
        id,
        pos: GamePos { x, y },
        ty: CharType {
            type_word: LIVING_TYPE_WORD,
            relation: Some(relation),
            status: if dead { status::DEAD } else { 0 },
            class_flags: if dead {
                eden_client::agent_text::filter::class_flag::DEAD_SELECTABLE
            } else {
                0
            },
            ..CharType::default()
        },
        party_size: None,
    };
    // An NPC no client pass draws (`NEVER`).
    let hidden = |id: u32, x: f32, y: f32| {
        let mut a = agent(id, x, y, Relation::Npc, false);
        a.ty.class_flags |= eden_client::agent_text::filter::class_flag::NEVER;
        a
    };
    let o = 0.0;
    [
        agent(1, o, o, Relation::Ally, false),
        agent(2, 1500.0, 900.0, Relation::Ally, false),
        agent(3, -2000.0, 2500.0, Relation::Enemy, false),
        agent(4, -2300.0, 2200.0, Relation::Enemy, true),
        agent(5, 3000.0, -1500.0, Relation::Npc, false),
        agent(6, 600.0, -900.0, Relation::SpiritPet, false),
        hidden(7, 1100.0, 1700.0),
        hidden(8, -2600.0, -300.0),
    ]
}
