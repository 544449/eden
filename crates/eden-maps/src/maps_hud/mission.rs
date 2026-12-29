//! The mission map window on the world's game layer: the client's model
//! (`eden_client::maps::mission_map`) driven by the window's mouse, its detail
//! chunks or isolated image from the exe's tables and the archive, the
//! flags, the server's markers, the selected quest's point and the player
//! arrow (`eden_client::maps::mission_map::layers`, drawn in that order).
//! Opened and closed by the bound action `0xb6` (`OpenMissionMap`, key `U`;
//! [`OPEN_MISSION_MAP`]) or its close box. The same map window serves the
//! world map's inset ([`Inset`]).
//!
//! - **Mouse**: a press a marker does not take starts the drag, whatever the
//!   button; a move pans with button 0 held and zooms with the middle button
//!   held (`Δy·0.25`); any release ends it. Between presses the pointer hovers:
//!   a shown marker under it gets its name tip.
//! - **Open state**: a window preference, set by its open and cleared by its
//!   close; a new map re-opens the window when it is set and its Start menu
//!   item is usable there (`crate::world_ui::reopen::due`,
//!   [`MissionMapHost::restore`]).
//!
//! The session zoom starts at 1.0.
//!
//! Eden's tree passes the wheel in notches (1.0 each); a notch is 120 units,
//! and the zoom changes by units / 240
//! ([`wheel_zoom`]); the zoom keys `0x139`/`0x13a` are the gamepad's buttons 8
//! and 7, and Eden has no gamepad, so nothing produces them (the model's
//! `MissionMap::key` takes them). A press on a shown marker is taken: the
//! nearest shown marker whose centre is less than [`MARKER_HIT_RADIUS`] away
//! (`13 / zoom` world-map units) is hit. The tip follows the hover each frame
//! (the client re-places it when the hovered marker changes); while a compass
//! flag is being placed the next primary press is its drop
//! (`MissionMapHost::take_flag_drop`), handed to the compass, whose order is
//! sent; Eden never observes.
//!
//! Eden-original wiring; the rules are `eden_client::maps::mission_map`'s.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use eden_client::agent_text::names::wire_name;
use eden_client::keybinds::KeyAction;
use eden_client::maps::cartography::Cartography;
use eden_client::maps::compass::flags::ButtonHit;
use eden_client::maps::compass::{GamePos, Rect4f};
use eden_client::maps::marker::{CustomMarker, RightClick};
use eden_client::maps::mission_map::layers::{
    self, FLAG_TEXTURE, Markers, QUEST_SIDE, QUEST_TEXTURE, QuestPoint, SPRITE_SIDE, Waypoints,
};
use eden_client::maps::mission_map::{MissionMap, WHEEL_ZOOM};
use eden_client::maps::overlay::{self, OverlayPrim, SurfaceLine};
use eden_client::maps::pathing_overlay::PathingOverlay;
use eden_client::maps::pathing_overlay::draw::{self as pmap, ConvexClip, DrawStyle, PathingDraw};
use eden_client::maps::world_map::tables::MapTables;
use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::hero_flags::{HeroFlagRow, TileState};
use eden_ui::game::mission_map::MissionMapWindow;
use eden_ui::game::widgets::scroll_bar::WHEEL_DETENT;
use eden_ui::game::world_map::{
    MapArrow, MapMenu, MapMenuPoll, MapQuad, MapSprite, MapTip, WorldMap, WorldMapDraw,
    WorldMapInput,
};
use eden_ui::game::{Blend, FrameId, Rect, Resources, TextureRef, Tree};

/// `OpenMissionMap` (key U, action `0x0b6`).
pub const OPEN_MISSION_MAP: KeyAction = KeyAction(0xb6);
/// The world map's inset child.
pub const INSET_CHILD: u32 = 7;
/// Wire names kept for the tips before they are all released.
const MAX_TIPS: usize = 64;
/// The zoom of a wheel turn of `notches` as Eden's tree passes it
/// (`GameInput::Wheel`, one notch = 1.0): 120 units a notch ([`WHEEL_DETENT`],
/// as the chat log reads it) times 1/240, so one notch is `+0.5`.
fn wheel_zoom(notches: f32) -> f32 {
    notches * WHEEL_DETENT * WHEEL_ZOOM
}

/// A marker's hit radius, frame units (`13 / zoom`
/// world-map units).
const MARKER_HIT_RADIUS: f32 = 13.0;

/// One frame's session inputs.
#[derive(Clone, Copy, Debug)]
pub struct MissionInputs {
    /// The session's mission.
    pub mission: Option<u32>,
    /// The instance type (`eden_client::instance`).
    pub map: u32,
    /// What the player's world position reads: the controlled agent's
    /// position, or an observer's camera eye.
    pub agent: Option<GamePos>,
    /// The observer flag.
    pub observer: bool,
    /// The camera vector's `x, y`.
    pub camera: [f32; 2],
    /// The map rect query.
    pub query: Rect4f,
}

/// What the layers read from the session (`super::MapsHud`'s state).
#[derive(Clone, Copy, Debug)]
pub struct LayerInputs<'a> {
    /// The `CharMarker`s.
    pub markers: &'a Markers,
    /// The exploration grid, once one arrived.
    pub fog: Option<&'a Cartography>,
    /// The party flag point.
    pub party: [f32; 2],
    /// The active heroes' flag points, by agent.
    pub heroes: &'a BTreeMap<u32, [f32; 2]>,
    /// The selected quest and its point, if any.
    pub quest: Option<(u32, [f32; 2])>,
    /// Observer mode's agent dots (`layers::agent_dots`); also the
    /// minimap's agents layer (`MissionMapWidget::draw_agents`); empty
    /// otherwise.
    pub dots: &'a [layers::MapDot],
    /// The dots pick (observer mode: a dot's press;
    /// else "Click to target": a left click without a drag, the nearest dot).
    pub dots_pick: bool,
    /// The viewpoint agent: the dot the highlight sits on.
    pub viewpoint: Option<u32>,
    /// Map-mod primitives (the quest path, `super::quest_route`).
    pub overlay: &'a [OverlayPrim],
    /// The playbooks' drawings while "Draw playbooks on: Mission Map" is on
    /// (`eden_client::qol::playbook::drawings`), game units.
    pub playbook: &'a [OverlayPrim],
    /// The Factions frontier strips
    /// (`super::world::picture::frontier_strips`), drawn on a Cantha zone's window.
    pub frontier: &'a [eden_client::maps::world_map::frontier::Strip],
    /// The Cartographer overlay (`super::carto`).
    pub carto: &'a super::carto::CartoDraw,
    /// The pathing map's overlay while its mission map row is on
    /// (`super::pathing`), and how it is drawn.
    pub pathing: Option<&'a PathingOverlay>,
    /// The pathing map's style, its generation (a change re-projects) and
    /// its ramp image ([`super::pathing::PathingHost`]).
    pub pathing_style: (DrawStyle<'a>, u64, Option<TextureRef>),
    /// The Vanquish overlay while it and its mission map row are on
    /// (`super::vanquish`).
    pub vanquish: Option<super::vanquish::VanquishLayer<'a>>,
    /// "Show walkable terrain"'s grid, drawn (its
    /// static layer only) when the Vanquish overlay is not.
    pub terrain: Option<super::vanquish::VanquishLayer<'a>>,
    /// The minimap's range rings
    /// (`MissionMapWidget::draw_ranges`). The
    /// user's circles (`eden_client::maps::compass::ranges::user_lines`): game
    /// units, `0xAARRGGBB`, width px.
    pub range_circles: &'a [(Vec<[f32; 2]>, u32, f32)],
    /// The special circles and the `HoS` line
    /// (`eden_client::maps::compass::ranges::special_lines`), game units.
    pub range_extra: &'a [(Vec<[f32; 2]>, u32)],
    /// The minimap's pings and drawings
    /// (`MissionMapWidget::draw_pings`): the compass's canvas and the
    /// session clock, milliseconds.
    /// With GWToolbox's drawings and pings colours
    /// (ARGB, `EdenPref::MinimapDrawingsColour` / `MinimapPingsColour`).
    pub strokes: Option<(&'a eden_client::maps::canvas::StrokeCanvas, u64, [u32; 2])>,
    /// The minimap's symbols
    /// (`MissionMapWidget::draw_symbols`), game units.
    pub symbols: Option<&'a eden_client::maps::compass::symbols::Triangles>,
}

/// A drawing's width on the mission map, frame units (the compass ribbon's
/// `2 · 1.92`).
const STROKE_WIDTH: f32 = 3.84;
/// The compass disc's diameter in game units: a ping ring of scale 1 spans
/// it (`eden_ui::game::compass::DISC_RADIUS` = `COMPASS_REACH`).
const RING_SPAN: f32 = 2.0 * eden_client::maps::compass::COMPASS_REACH;

/// One map window's model and stateful layers.
struct Pane {
    map: MissionMap,
    size: [f32; 2],
    /// The waypoints layer, when built.
    waypoints: Option<Waypoints>,
    /// The map view's quest point.
    quest: QuestPoint,
    /// The Cartographer projected on this pane, kept while it and the view hold
    /// ([`CartoProjection`]).
    carto: std::cell::RefCell<Option<CartoProjection>>,
    /// The pathing map in world-map units, kept while the overlay, the map
    /// rect and the style hold ([`PathingProjection`]); a pan or zoom only
    /// places it again.
    pathing: std::cell::RefCell<Option<PathingProjection>>,
    /// The Vanquish overlay's static layer in world-map units, kept while
    /// its source layer (held) and the query rect hold.
    vanquish: std::cell::RefCell<Option<VanquishCache>>,
}

/// The Vanquish static layer's source layer (held, so its address cannot be
/// reused by a later layer), its query rect, and its projection.
type VanquishCache = (Arc<PathingDraw>, [u32; 4], Arc<PathingDraw>);

/// Whether `cache` holds the projection of `source` for `query`.
fn vanquish_cached(
    cache: Option<&VanquishCache>,
    source: &Arc<PathingDraw>,
    query: [u32; 4],
) -> bool {
    cache.is_some_and(|(held, q, _)| Arc::ptr_eq(held, source) && *q == query)
}

/// The pathing map projected for one map: what it was projected from (the
/// overlay's map and size, the map rect, the map rect query, the style's
/// generation) and the result, `None` on a pane with no zone rect.
struct PathingProjection {
    key: ([u32; 2], [u32; 4], [u32; 4], u64),
    draw: Option<Arc<PathingDraw>>,
}

/// The Cartographer's quads and points as projected for one view, and what they
/// were projected from: the overlay, two projected points (the view's offset
/// and scale) and the pane's height.
struct CartoProjection {
    key: (super::carto::CartoDraw, [[u32; 2]; 2], u32),
    quads: eden_ui::game::world_map::SharedQuads,
    points: Vec<eden_ui::game::world_map::MapSprite>,
}

impl Pane {
    /// The layers a map window starts with over `map`.
    fn new(map: MissionMap, mission_map: u32, l: &LayerInputs<'_>) -> Self {
        // The waypoint layer: an explorable map with active heroes (Eden
        // has no henchmen state).
        let waypoints =
            (mission_map != 0 && !l.heroes.is_empty()).then(|| Waypoints::seed(l.party, l.heroes));
        let mut quest = QuestPoint::default();
        if let Some((id, pt)) = l.quest {
            quest.set(id, pt);
        }
        Self {
            map,
            size: [0.0, 0.0],
            waypoints,
            quest,
            carto: std::cell::RefCell::new(None),
            pathing: std::cell::RefCell::new(None),
            vanquish: std::cell::RefCell::new(None),
        }
    }

    /// Whether explored history shows, by the
    /// session's instance type now, not the one the window was opened on: a
    /// window opened (or rebuilt) before the new instance's type arrived kept
    /// an outpost's "no fog" in the explorable after it.
    fn sync_history(&mut self, tables: &MapTables, s: MissionInputs) {
        if let Some(zone) = s.mission.and_then(|m| tables.zone(m)) {
            self.map.history = eden_client::maps::mission_map::history_visible(s.map, zone.flags);
        }
    }

    /// When the content size changed.
    fn resize(&mut self, size: [f32; 2], zoom: f32) {
        if size.map(f32::to_bits) != self.size.map(f32::to_bits) {
            self.size = size;
            self.map.set_dims(size, zoom);
        }
    }

    /// The picture with every layer: tiles, flags, markers, quest point,
    /// arrow.
    fn draw(
        &self,
        tables: &MapTables,
        res: &mut Resources,
        tinted: &mut HashMap<(u32, u8), TextureRef>,
        zoom: f32,
        s: MissionInputs,
        l: &LayerInputs<'_>,
    ) -> WorldMapDraw {
        let height = self.size[1];
        let mut draw = picture(&self.map, tables, res, zoom, s.camera, height, l.fog);
        // The frontier over the tiles, under the
        // markers.
        draw.strips = pane_strips(&self.map, tables, s.mission, l.frontier, res, zoom, height);
        draw.strips_at = draw.quads.len();
        // The Cartographer over the tiles and strips.
        // Projected again only when it or the view moved, and drawn as a cached
        // layer of its own (`draw.carto`).
        let map = &self.map;
        let project = |wm: [f32; 2]| {
            let f = map.wm_to_frame(
                eden_client::maps::world_map::WorldMapPos { x: wm[0], y: wm[1] },
                zoom,
            );
            [f[0], height - f[1]]
        };
        let key = (
            l.carto.clone(),
            [project([0.0, 0.0]), project([1.0, 1.0])].map(|p| p.map(f32::to_bits)),
            height.to_bits(),
        );
        let mut cached = self.carto.borrow_mut();
        if cached.as_ref().is_none_or(|c| c.key != key) {
            let (quads, points) = l.carto.quads(&|wm| Some(project(wm)));
            *cached = Some(CartoProjection {
                key,
                quads: eden_ui::game::world_map::SharedQuads(quads.into()),
                points,
            });
        }
        let (carto_quads, carto_points) = cached
            .as_ref()
            .map_or_default(|c| (c.quads.clone(), c.points.clone()));
        drop(cached);
        draw.carto = carto_quads;
        let (style, generation, ramp) = l.pathing_style;
        draw.pathing = self
            .pathing_draw(l.pathing, (style, generation), zoom, s.query)
            .map(|p| eden_ui::game::world_map::MapPathing { ramp, ..p });
        if let Some(v) = l.vanquish {
            self.vanquish_draw(&v, zoom, s.query, &mut draw);
        } else if let Some(t) = l.terrain {
            // The shade and border alone.
            self.vanquish_static(&t, zoom, s.query, &mut draw);
        }
        let sprites = Sprites {
            map: &self.map,
            zoom,
            height,
            query: s.query,
        };
        let shown = shown_markers(&self.map, l, s.query);
        if let Some(w) = self.waypoints.as_ref() {
            sprites.flags(w, &shown, res, &mut draw.sprites);
        }
        sprites.markers(&shown, res, tinted, &mut draw.sprites);
        // The agent-dots layer after the markers, before the quest point
        // (the client's draw order), observer mode only.
        sprites.dots(l.dots, res, &mut draw.sprites);
        sprites.highlight(l.dots, l.viewpoint, res, &mut draw.sprites);
        // The quest point is drawn last;
        // an isolated window (every observer's) has none.
        if !self.map.isolated() {
            sprites.quest(&self.quest, res, &mut draw.sprites);
        }
        // The custom points over the markers.
        draw.sprites.extend(carto_points);
        draw.lines = mod_lines(&self.map, height, zoom, s.query, l.overlay);
        draw.lines
            .extend(mod_lines(&self.map, height, zoom, s.query, l.playbook));
        draw.meshes
            .extend(mod_fills(&self.map, height, zoom, s.query, l.playbook));
        // The minimap's layers on the mission map.
        let game = |p: [f32; 2]| sprites.at(self.map.game_to_wm(p, s.query));
        for (points, rgba, width_px) in l.range_circles {
            draw.lines.push(SurfaceLine {
                points: points.iter().map(|&p| game(p)).collect(),
                width_px: *width_px,
                rgba: *rgba,
            });
        }
        for (points, rgba) in l.range_extra {
            draw.lines.push(SurfaceLine {
                points: points.iter().map(|&p| game(p)).collect(),
                width_px: 1.0,
                rgba: *rgba,
            });
        }
        if let Some((canvas, now_ms, colours)) = l.strokes {
            strokes_and_pings(canvas, now_ms, colours, &game, res, &mut draw);
        }
        if let Some(t) = l.symbols {
            draw.meshes.push(symbol_mesh(t, &game));
        }
        draw
    }
}

/// The symbols' triangles placed by `game`.
#[expect(clippy::many_single_char_names, reason = "the colour's a, r, g, b")]
pub fn symbol_mesh(
    t: &eden_client::maps::compass::symbols::Triangles,
    game: &impl Fn([f32; 2]) -> [f32; 2],
) -> eden_ui::game::world_map::MapMesh {
    eden_ui::game::world_map::MapMesh {
        positions: t.positions.iter().map(|&p| game(p)).collect(),
        colours: t
            .colours
            .iter()
            .map(|c| {
                let [a, r, g, b] = c.to_be_bytes();
                [r, g, b, a]
            })
            .collect(),
    }
}

/// A drawing's colour (`DrawDrawings`): GWToolbox's
/// `color_drawings` RGB, its alpha as the ceiling of the knot's fade
/// (Eden's compass fade scaled, for GWToolbox's own 2 s ramp).
pub fn drawing_argb(colour: u32, knot_alpha: u8) -> u32 {
    let max = colour >> 24;
    let alpha = u32::from(knot_alpha)
        .saturating_mul(max)
        .checked_div(255)
        .unwrap_or(0);
    (colour & 0x00FF_FFFF) | alpha << 24
}

/// A ping's colour (`PingsLinesRenderer::Render`
/// 282-287): its own RGB with `color_pings`' alpha, or `color_pings` for a
/// ping of no colour; the fade scales that alpha.
pub fn ping_rgba(ping: u32, pings: u32, fade: f32) -> [u8; 4] {
    let base = if ping == 0 {
        pings
    } else {
        (ping & 0x00FF_FFFF) | (pings & 0xFF00_0000)
    };
    let [a, r, g, b] = base.to_be_bytes();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let a = (f32::from(a) * fade.clamp(0.0, 1.0)).round() as u8;
    [r, g, b, a]
}

/// The compass's strokes (a line per knot pair, the
/// later knot's alpha) and pings (the ring sprite, spanning the compass disc
/// over its scale, and the dot) placed by `game`; in GWToolbox's
/// minimap colours `[drawings, pings]` (ARGB).
pub fn strokes_and_pings(
    canvas: &eden_client::maps::canvas::StrokeCanvas,
    now_ms: u64,
    [drawings, pings]: [u32; 2],
    game: &impl Fn([f32; 2]) -> [f32; 2],
    res: &mut Resources,
    draw: &mut WorldMapDraw,
) {
    use eden_client::maps::canvas::{PING_DOT, PING_DOT_SCALE, PING_RING, knot_alpha};
    for stroke in canvas.strokes() {
        for pair in stroke.knots.windows(2) {
            let [a, b] = pair else {
                continue;
            };
            let alpha = knot_alpha(b, stroke.player, now_ms);
            draw.lines.push(SurfaceLine {
                points: vec![game([a.pos.x, a.pos.y]), game([b.pos.x, b.pos.y])],
                width_px: STROKE_WIDTH,
                rgba: drawing_argb(drawings, alpha),
            });
        }
    }
    for p in canvas.pings() {
        let (ring_alpha, ring_scale, dot_alpha) = p.fade();
        let at = game([p.pos.x, p.pos.y]);
        if let Some((texture, _)) = res.image(PING_RING) {
            let edge = game([p.pos.x + RING_SPAN / ring_scale.max(f32::EPSILON), p.pos.y]);
            draw.sprites.push(MapSprite {
                texture,
                at,
                side: (edge[0] - at[0]).hypot(edge[1] - at[1]),
                angle: 0.0,
                uv: [0.0, 0.0, 1.0, 1.0],
                colour: ping_rgba(p.colour, pings, ring_alpha),
            });
        }
        if let Some((texture, _)) = res.image(PING_DOT) {
            draw.sprites.push(MapSprite {
                texture,
                at,
                side: PING_DOT_SCALE,
                angle: 0.0,
                uv: [0.0, 0.0, 1.0, 1.0],
                colour: ping_rgba(p.colour, pings, dot_alpha),
            });
        }
    }
}

impl Pane {
    /// The pathing map placed on this pane: projected ([`pathing_on_pane`])
    /// only when the overlay, the map rect, the query rect or the style
    /// changed, then placed for the view, so a pan or zoom moves the cached
    /// layer (`MapPathing`'s `moved_by`) instead of projecting again. The
    /// ramp is the caller's.
    fn pathing_draw(
        &self,
        overlay: Option<&PathingOverlay>,
        (style, generation): (DrawStyle<'_>, u64),
        zoom: f32,
        query: Rect4f,
    ) -> Option<eden_ui::game::world_map::MapPathing> {
        let overlay = overlay?;
        let r = self.map.map_rect;
        let key = (
            [
                overlay.map,
                u32::try_from(overlay.stats.trapezoids).unwrap_or(u32::MAX),
            ],
            [r.x0, r.y0, r.x1, r.y1],
            [query.x0, query.y0, query.x1, query.y1].map(f32::to_bits),
            generation,
        );
        let mut cached = self.pathing.borrow_mut();
        if cached.as_ref().is_none_or(|c| c.key != key) {
            let draw = pathing_on_pane(&self.map, query, overlay, style).map(Arc::new);
            *cached = Some(PathingProjection { key, draw });
        }
        let draw = cached.as_ref()?.draw.clone()?;
        Some(place_on_pane(&self.map, self.size[1], zoom, draw))
    }
}

impl Pane {
    /// The Vanquish overlay on this pane (a GWToolbox mod): its static layer
    /// projected into world-map units once per layer and query rect, placed
    /// like the pathing map (a pan moves the cached layer); the markers and
    /// ring in frame units every frame; the count label in the status slot.
    fn vanquish_draw(
        &self,
        v: &super::vanquish::VanquishLayer<'_>,
        zoom: f32,
        query: Rect4f,
        draw: &mut WorldMapDraw,
    ) {
        if !self.vanquish_static(v, zoom, query, draw) {
            return;
        }
        let height = self.size[1];
        let to_frame = |p: [f32; 2]| {
            let [x, y] = self.map.wm_to_frame(self.map.game_to_wm(p, query), zoom);
            [x, height - y]
        };
        let live = eden_client::maps::vanquish_overlay::draw::markers(
            v.tracker, &to_frame, v.player, &v.colours, 1.0,
        );
        draw.vanquish_live = Some(eden_ui::game::world_map::MapPathing {
            draw: Arc::new(live),
            scale: [1.0, 1.0],
            offset: [0.0, 0.0],
            ramp: None,
        });
        draw.status = eden_client::maps::vanquish_overlay::label(v.tracker.counts(), v.status).map(
            |(text, nums)| StringKey::EdenArgs {
                text,
                nums,
                strs: [None, None],
            },
        );
    }

    /// The overlay's static layer (the grid image, the shade, the border and
    /// the frontier), projected into world-map units once per layer and query
    /// rect and placed like the pathing map; `false` without a map rect.
    /// Also "Show walkable terrain"'s whole draw.
    fn vanquish_static(
        &self,
        v: &super::vanquish::VanquishLayer<'_>,
        zoom: f32,
        query: Rect4f,
        draw: &mut WorldMapDraw,
    ) -> bool {
        let r = self.map.map_rect;
        if !(r.x0 < r.x1 && r.y0 < r.y1) {
            return false;
        }
        let query_key = [query.x0, query.y0, query.x1, query.y1].map(f32::to_bits);
        let mut cached = self.vanquish.borrow_mut();
        if !vanquish_cached(cached.as_ref(), v.static_draw, query_key) {
            let to_wm = |p: [f32; 2]| {
                let w = self.map.game_to_wm(p, query);
                [w.x, w.y]
            };
            let wm = eden_client::maps::vanquish_overlay::draw::projected(v.static_draw, &to_wm);
            *cached = Some((Arc::clone(v.static_draw), query_key, Arc::new(wm)));
        }
        if let Some((_, _, wm)) = cached.as_ref() {
            draw.vanquish = Some(eden_ui::game::world_map::MapPathing {
                ramp: v.image,
                ..place_on_pane(&self.map, self.size[1], zoom, Arc::clone(wm))
            });
        }
        true
    }
}

/// The mission map menu's "Navigate to closest enemy" value.
pub const MENU_VANQUISH_NAVIGATE: u32 = 0x200;
/// Its "Stop navigating" value.
pub const MENU_VANQUISH_STOP: u32 = 0x201;

/// The Vanquish overlay's menu entry: Stop while navigating, else Navigate.
fn vanquish_entry(navigating: bool) -> (u32, StringKey, bool) {
    use eden_client::eden_text::EdenText as T;
    let (value, text) = if navigating {
        (MENU_VANQUISH_STOP, T::MapVanquishStop)
    } else {
        (MENU_VANQUISH_NAVIGATE, T::MapVanquishNavigate)
    };
    (value, StringKey::Eden { text, num: None }, true)
}

/// `draw` (world-map units) placed on a pane `height` tall at `zoom`:
/// `MissionMap::wm_to_frame`, y flipped to frame-local y up - axis-aligned,
/// read off two points.
pub fn place_on_pane(
    map: &MissionMap,
    height: f32,
    zoom: f32,
    draw: Arc<PathingDraw>,
) -> eden_ui::game::world_map::MapPathing {
    let at = |x: f32, y: f32| {
        let [fx, fy] = map.wm_to_frame(eden_client::maps::world_map::WorldMapPos { x, y }, zoom);
        [fx, height - fy]
    };
    let (f0, f1) = (at(0.0, 0.0), at(1.0, 1.0));
    eden_ui::game::world_map::MapPathing {
        draw,
        scale: [f1[0] - f0[0], f1[1] - f0[1]],
        offset: f0,
        ramp: None,
    }
}

/// GWToolbox's mission map shadow, game units (`MissionMapWidget.cpp`
/// `RenderMinimapLayers`: `shadow_gwinches = 180`, toward the map's south).
const PATHING_SHADOW_GAME: f32 = 180.0;

/// The pathing map of the whole map in world-map units (`game_to_wm`),
/// independent of the view: the window clips it (the map window clips at its
/// rect), and `place_on_pane` puts it on the pane. The shadow lies
/// [`PATHING_SHADOW_GAME`] to the south. `None` without a zone rect
/// (nothing is placed on a zero rect).
pub fn pathing_on_pane(
    map: &MissionMap,
    query: Rect4f,
    overlay: &PathingOverlay,
    style: DrawStyle<'_>,
) -> Option<PathingDraw> {
    let r = map.map_rect;
    if !(r.x0 < r.x1 && r.y0 < r.y1) {
        return None;
    }
    let to_wm = |p: [f32; 2]| {
        let w = map.game_to_wm(p, query);
        [w.x, w.y]
    };
    let o = to_wm([0.0, 0.0]);
    let south = to_wm([0.0, -PATHING_SHADOW_GAME]);
    Some(pmap::draw(
        overlay,
        overlay.bounds?,
        &to_wm,
        &ConvexClip::default(),
        [south[0] - o[0], south[1] - o[1]],
        style,
    ))
}

/// The map-mod lines on a mission map `height` tall, frame-local y up; none
/// without a zone rect (nothing is placed on a zero
/// rect).
pub fn mod_lines(
    map: &MissionMap,
    height: f32,
    zoom: f32,
    query: Rect4f,
    prims: &[OverlayPrim],
) -> Vec<SurfaceLine> {
    let r = map.map_rect;
    if prims.is_empty() || !(r.x0 < r.x1 && r.y0 < r.y1) {
        return Vec::new();
    }
    let world = |w| {
        let [x, y] = map.wm_to_frame(w, zoom);
        Some([x, height - y])
    };
    let game = |p: [f32; 2]| world(map.game_to_wm(p, query));
    overlay::on_frame(prims, &game, &world)
}

/// The map-mod fills (the playbooks' filled drawings) on a mission map,
/// placed as [`mod_lines`] places a line.
pub fn mod_fills(
    map: &MissionMap,
    height: f32,
    zoom: f32,
    query: Rect4f,
    prims: &[OverlayPrim],
) -> Vec<eden_ui::game::world_map::MapMesh> {
    let r = map.map_rect;
    if prims.is_empty() || !(r.x0 < r.x1 && r.y0 < r.y1) {
        return Vec::new();
    }
    let game = |p: [f32; 2]| {
        let [x, y] = map.wm_to_frame(map.game_to_wm(p, query), zoom);
        Some([x, height - y])
    };
    fill_meshes(overlay::fills_on_frame(prims, &game))
}

/// Fills as the map windows' coloured triangles.
pub fn fill_meshes(fills: Vec<overlay::SurfaceFill>) -> Vec<eden_ui::game::world_map::MapMesh> {
    fills
        .into_iter()
        .map(|f| {
            let [a, r, g, b] = f.rgba.to_be_bytes();
            eden_ui::game::world_map::MapMesh {
                colours: vec![[r, g, b, a]; f.triangles.len()],
                positions: f.triangles,
            }
        })
        .collect()
}

struct Open {
    ui: MissionMapWindow,
    /// The hero flag row on its bottom-right border.
    flags: HeroFlagRow,
    /// The Vanquish overlay's skull button on its bottom-left (a GWToolbox mod).
    skull: eden_ui::game::vanquish_button::VanquishButton,
    pane: Pane,
    /// The pointer between presses, content-local, top-down.
    hover: Option<[f32; 2]>,
}

impl std::fmt::Debug for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Open")
            .field("size", &self.pane.size)
            .finish_non_exhaustive()
    }
}

/// The mission map host.
#[derive(Debug)]
pub struct MissionMapHost {
    open: Option<Open>,
    /// Outlives the window.
    pub zoom: f32,
    /// Tinted marker icons by `(file, colour id)`.
    tinted: HashMap<(u32, u8), TextureRef>,
    /// The markers' names as wire strings, by their coded units.
    tips: HashMap<Vec<u16>, StringKey>,
    /// A compass flag is being placed: the next primary press on the map is
    /// its drop (`super::MapsHud` sets it each frame).
    pub flag_drop: bool,
    /// The drop since the last [`MissionMapHost::take_flag_drop`]: the game
    /// point, `None` when outside the map rect query (refused).
    #[allow(clippy::option_option, reason = "no drop / a refused drop / a point")]
    dropped: Option<Option<GamePos>>,
    /// The dot presses since the last [`MissionMapHost::take_dot_picks`]:
    /// `(flags, agent)` (`layers::DOT_PICK_SINGLE` / `_DOUBLE`).
    picks: Vec<(u32, u32)>,
    /// An observer's marker presses since the last
    /// [`MissionMapHost::take_marker_picks`]: `CtoS 67`'s marker ids.
    marker_picks: Vec<u32>,
    /// The custom marker's menu is offered (the quest-path mod is on;
    /// `super::MapsHud` sets it each frame).
    pub marker_menu: bool,
    /// A custom marker is placed: the menu offers Remove.
    pub marker_placed: bool,
    /// The right press in progress.
    right: RightClick,
    /// "Click to target"'s left click, a press
    /// released without a drag (GWToolbox's `left_clicking`).
    left: RightClick,
    /// The open marker menu and the world-map point it was opened on, with
    /// a point's reach for the Cartographer's rows.
    menu: Option<(MapMenu, CustomMarker, f32)>,
    /// The marker changes since `super::MapsHud` last took them.
    pub marker_actions: Vec<super::world::menu::MarkerAction>,
    /// The Cartographer's menu picks since
    /// `super::MapsHud` last took them.
    pub carto_actions: Vec<super::carto::CartoAction>,
    /// The Vanquish overlay's menu picks since the host read them: `true`
    /// "Navigate to closest enemy", `false` "Stop navigating".
    pub vanquish_nav: Vec<bool>,
    /// The title hotkey ([`OPEN_MISSION_MAP`]), given to each window it opens.
    hotkey: Option<eden_ui::game::text::LabelText>,
}

impl Default for MissionMapHost {
    fn default() -> Self {
        Self {
            open: None,
            zoom: 1.0,
            tinted: HashMap::new(),
            tips: HashMap::new(),
            flag_drop: false,
            dropped: None,
            picks: Vec::new(),
            marker_picks: Vec::new(),
            marker_menu: false,
            marker_placed: false,
            right: RightClick::default(),
            left: RightClick::default(),
            menu: None,
            marker_actions: Vec::new(),
            carto_actions: Vec::new(),
            vanquish_nav: Vec::new(),
            hotkey: None,
        }
    }
}

impl MissionMapHost {
    /// The window's title hotkey, the key bound to
    /// [`OPEN_MISSION_MAP`] (`None`: unbound). As on the Friends and Guild
    /// windows, the client's caption is `Mission Map (<map>) [U]`. Applied when
    /// a window opens, as those windows do.
    pub fn set_hotkey(&mut self, key: Option<eden_ui::game::text::LabelText>) {
        self.hotkey = key;
    }

    /// The window, titled with the zone name `name` and the hotkey.
    fn open_ui(&self, tree: &mut Tree, name: Option<u32>) -> MissionMapWindow {
        let ui = MissionMapWindow::open(tree, name);
        ui.set_title_hotkey(tree, self.hotkey.clone());
        ui
    }

    /// The flag drop since the last call.
    #[allow(clippy::option_option, reason = "no drop / a refused drop / a point")]
    pub fn take_flag_drop(&mut self) -> Option<Option<GamePos>> {
        self.dropped.take()
    }

    /// The flag row's clicks since the last call.
    /// The Vanquish overlay's skull button: shown in an explorable area,
    /// lit while the overlay is on; `true` when it was clicked since the last
    /// call (the host flips the pref).
    pub fn sync_vanquish_button(&mut self, tree: &mut Tree, shown: bool, on: bool) -> bool {
        let Some(o) = self.open.as_ref() else {
            return false;
        };
        o.skull.set(tree, shown, on);
        o.skull.take_click(tree)
    }

    pub fn take_flag_clicks(&mut self, tree: &mut Tree) -> Vec<(ButtonHit, bool)> {
        self.open
            .as_ref()
            .map_or_else(Vec::new, |o| o.flags.take_clicks(tree))
    }

    /// The flag row's buttons and their states.
    pub fn set_flag_row(
        &mut self,
        tree: &mut Tree,
        heroes: usize,
        state: impl Fn(ButtonHit) -> TileState,
    ) {
        if let Some(o) = self.open.as_mut() {
            o.flags.set(tree, heroes, state);
        }
    }

    /// The dot presses since the last call, `(flags, agent)`.
    pub fn take_dot_picks(&mut self) -> Vec<(u32, u32)> {
        std::mem::take(&mut self.picks)
    }

    /// An observer's marker presses since the last call (`CtoS 67`).
    pub fn take_marker_picks(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.marker_picks)
    }

    /// The window's pin while pref `0x67` `DialogPinning` is set.
    pub fn show_pin(&self, tree: &mut Tree, pinning: bool) {
        if let Some(open) = &self.open {
            open.ui.show_pin(tree, pinning);
        }
    }

    /// Opens or closes the window (the user's `U`). Without a mission or its
    /// row nothing opens.
    pub fn toggle(
        &mut self,
        tree: &mut Tree,
        tables: &MapTables,
        s: MissionInputs,
        l: &LayerInputs<'_>,
    ) {
        if let Some(open) = self.open.take() {
            self.close_menu(tree);
            open.ui.close(tree);
            return;
        }
        self.open_window(tree, tables, s, l);
    }

    /// Creates the window.
    fn open_window(
        &mut self,
        tree: &mut Tree,
        tables: &MapTables,
        s: MissionInputs,
        l: &LayerInputs<'_>,
    ) {
        let Some((mission, zone)) = s.mission.and_then(|m| Some((m, tables.zone(m)?))) else {
            return;
        };
        let continent = tables.world(zone.world).map_or_default(|w| w.bounds);
        // An observer's window is isolated, with arrow 158487,
        // and follows the camera.
        let map = MissionMap::open_as(
            zone,
            tables.isolated_image(mission),
            s.map,
            continent,
            s.query,
            s.agent,
            &mut self.zoom,
            s.observer,
        );
        let name = u16::try_from(mission)
            .ok()
            .and_then(|m| eden_base::game_tables::exe_tables().0.name_id(m));
        let ui = self.open_ui(tree, name);
        let flags = HeroFlagRow::on_mission_map(tree, &ui);
        let skull = eden_ui::game::vanquish_button::VanquishButton::on_mission_map(tree, &ui);
        self.open = Some(Open {
            ui,
            flags,
            skull,
            pane: Pane::new(map, s.map, l),
            hover: None,
        });
    }

    /// The window goes with the map it showed (a new instance rebuilds the
    /// game view); not the user's choice, so the pref is kept.
    pub fn close(&mut self, tree: &mut Tree) {
        self.close_menu(tree);
        if let Some(open) = self.open.take() {
            open.ui.close(tree);
        }
    }

    /// The marker menu goes with the window.
    fn close_menu(&mut self, tree: &mut Tree) {
        if let Some((menu, ..)) = self.menu.take() {
            menu.close(tree);
        }
    }

    /// Restores the window on a new map: opens it when `open`
    /// and it is closed.
    pub fn restore(
        &mut self,
        open: bool,
        tree: &mut Tree,
        tables: &MapTables,
        s: MissionInputs,
        l: &LayerInputs<'_>,
    ) {
        if open && self.open.is_none() {
            self.open_window(tree, tables, s, l);
        }
    }

    /// The party flag moved.
    pub fn on_party_flag(&mut self, p: [f32; 2]) {
        if let Some(w) = self.open.as_mut().and_then(|o| o.pane.waypoints.as_mut()) {
            w.on_party(p);
        }
    }

    /// Each frame: `EdenPref::HeroFlagNumbers` into the open pane's flags,
    /// and the flag layer built once heroes are active
    /// (a pane opened at zone-in, before the
    /// instance's `114`s, never had it, so no flag ever showed). The client
    /// builds the layer only as the window opens.
    pub fn sync_flags(
        &mut self,
        numbered: bool,
        explorable: bool,
        party: [f32; 2],
        heroes: &BTreeMap<u32, [f32; 2]>,
    ) {
        let Some(o) = self.open.as_mut() else {
            return;
        };
        if o.pane.waypoints.is_none() && explorable && !heroes.is_empty() {
            o.pane.waypoints = Some(Waypoints::seed(party, heroes));
        }
        if let Some(w) = o.pane.waypoints.as_mut() {
            w.numbered = numbered;
        }
    }

    /// A hero's flag moved.
    pub fn on_hero_flag(&mut self, agent: u32, p: [f32; 2], heroes: &BTreeMap<u32, [f32; 2]>) {
        if let Some(w) = self.open.as_mut().and_then(|o| o.pane.waypoints.as_mut()) {
            w.on_hero(agent, p, heroes);
        }
    }

    /// The selected quest's point.
    pub fn on_quest_point(&mut self, quest: u32, p: [f32; 2]) {
        if let Some(o) = self.open.as_mut() {
            o.pane.quest.set(quest, p);
        }
    }

    /// A quest went; its point goes if it is the one shown.
    pub fn on_quest_removed(&mut self, quest: u32) {
        if let Some(o) = self.open.as_mut().filter(|o| o.pane.quest.quest == quest) {
            o.pane.quest.reset();
        }
    }

    /// A marker name's wire key, submitted once.
    fn tip_key(&mut self, coded: &[u16], service: &mut StringService) -> Option<StringKey> {
        if let Some(k) = self.tips.get(coded) {
            return Some(*k);
        }
        let wire = wire_name(coded)?;
        if self.tips.len() >= MAX_TIPS {
            for k in std::mem::take(&mut self.tips).into_values() {
                if let StringKey::Wire(h) = k {
                    service.release(h);
                }
            }
        }
        let k = StringKey::Wire(service.submit_wire(wire));
        self.tips.insert(coded.to_vec(), k);
        Some(k)
    }

    /// One frame: the close box, the size, the mouse, the frame prepare,
    /// then the picture.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "the frame's inputs, each named; one window frame, in order"
    )]
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        tables: &MapTables,
        dt: f32,
        s: MissionInputs,
        l: &LayerInputs<'_>,
    ) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        if !open.ui.is_live(tree) {
            self.open = None;
            return;
        }
        if open.ui.take_closed(tree) {
            self.close_menu(tree);
            if let Some(open) = self.open.take() {
                open.ui.close(tree);
            }
            return;
        }
        let zoom = &mut self.zoom;
        let rect = tree.rect(open.ui.content).unwrap_or_default();
        let size = [rect.w, rect.h];
        open.pane.resize(size, *zoom);
        open.pane.sync_history(tables, s);
        let norm = |p: [f32; 2]| {
            let w = size[0].max(1.0);
            let h = size[1].max(1.0);
            [p[0] / w * 2.0 - 1.0, 1.0 - p[1] / h * 2.0]
        };
        let map = &mut open.pane.map;
        let shown = shown_markers(map, l, s.query);
        // The pick: the nearest shown
        // marker strictly within `13 / zoom` world-map units of the pointer,
        // i.e. 13 frame units (a sprite is `32 / zoom` units, 32 frame units).
        let hit = |map: &MissionMap, zoom: f32, pos: [f32; 2]| {
            let mut best = (None, MARKER_HIT_RADIUS * MARKER_HIT_RADIUS);
            for (i, (_, wm, _)) in shown.iter().enumerate() {
                let c = map.wm_to_frame(*wm, zoom);
                let d = (pos[0] - c[0]).powi(2) + (pos[1] - c[1]).powi(2);
                if d < best.1 {
                    best = (Some(i), d);
                }
            }
            best.0
        };
        for input in open.ui.take_inputs(tree) {
            match input {
                // Placing a compass flag: the press is the drop, accepted
                // inside the map rect query (`x0 ≤ x < x1`, `y0 ≤ y < y1`).
                WorldMapInput::Down { pos, button: 0, .. } if self.flag_drop => {
                    let g = map.wm_to_game(map.frame_to_wm(norm(pos), *zoom), s.query);
                    let q = s.query;
                    let inside = q.x0 <= g.x && g.x < q.x1 && q.y0 <= g.y && g.y < q.y1;
                    self.dropped = Some(inside.then_some(g));
                    open.hover = None;
                }
                WorldMapInput::Down {
                    pos,
                    button,
                    double,
                } => {
                    // The layers last to first: the dots (observer
                    // only, any button), then the markers; a layer that takes
                    // the press keeps it from the drag.
                    // Outside observer mode a dot's
                    // press is not a pick: "Click to target" picks on the
                    // left button's release without a drag (below).
                    let dot = layers::dot_hit(
                        l.dots,
                        |d| map.wm_to_frame(map.game_to_wm([d.pos.x, d.pos.y], s.query), *zoom),
                        pos,
                    )
                    .filter(|_| s.observer);
                    if button == 0 && !s.observer && l.dots_pick {
                        self.left.down(pos);
                    }
                    if let Some(agent) = dot {
                        let flags = if double {
                            layers::DOT_PICK_DOUBLE
                        } else {
                            layers::DOT_PICK_SINGLE
                        };
                        self.picks.push((flags, agent));
                    } else {
                        // The marker menu's right press (the mod's; a dot's
                        // press is the dot's).
                        if button == super::world::RIGHT_BUTTON {
                            self.right.down(pos);
                            // A left button still held is no pick any more.
                            self.left = RightClick::default();
                        }
                        match hit(map, *zoom, pos) {
                            None => map.drag_begin(norm(pos)),
                            // An observer's marker press
                            // also sends `CtoS 67 OrderSetViewpointMarker
                            // {id}`.
                            Some(i) if s.observer => {
                                if let Some(&id) = shown_marker_ids(map, l, s.query).get(i) {
                                    self.marker_picks.push(id);
                                }
                            }
                            Some(_) => {}
                        }
                    }
                    open.hover = None;
                }
                WorldMapInput::Move { pos, buttons } if map.dragging() => {
                    self.right.moved(pos);
                    self.left.moved(pos);
                    map.drag_to(norm(pos), buttons, zoom);
                }
                WorldMapInput::Move { pos, buttons: 0 } => open.hover = Some(pos),
                WorldMapInput::Up { buttons } => {
                    map.drag_end();
                    // GWToolbox's "Click to target"
                    // (`MissionMapWidget.cpp` 767): a left click without a
                    // drag targets the nearest agent.
                    if buttons & 1 == 0
                        && let Some(pos) = self.left.up()
                        && let Some(agent) = layers::nearest_dot(
                            l.dots,
                            |d| map.wm_to_frame(map.game_to_wm([d.pos.x, d.pos.y], s.query), *zoom),
                            pos,
                        )
                    {
                        self.picks.push((layers::DOT_PICK_SINGLE, agent));
                    }
                    // GWToolbox's mission-map "Place Marker"
                    // (`MissionMapWidget.cpp:238-248`), the mod on; then
                    // the Cartographer's rows (`OnMissionMapContextMenu`), it on.
                    if buttons & (1 << super::world::RIGHT_BUTTON) == 0
                        && let Some(pos) = self.right.up()
                        && (self.marker_menu || l.carto.menu.is_some() || l.vanquish.is_some())
                        && let Some(world) = s.mission.and_then(|m| tables.zone(m)).map(|z| z.world)
                    {
                        if let Some((old, ..)) = self.menu.take() {
                            old.close(tree);
                        }
                        let at = map.frame_to_wm(norm(pos), *zoom);
                        let px = [pos[0] + super::carto::MENU_NEAR_PX, pos[1]];
                        let b = map.frame_to_wm(norm(px), *zoom);
                        let near = (b.x - at.x).hypot(b.y - at.y);
                        let mut items: Vec<_> = if self.marker_menu {
                            super::world::menu::marker_entries(self.marker_placed)
                        } else {
                            Vec::new()
                        }
                        .into_iter()
                        .map(|(v, t)| (v, t, true))
                        .collect();
                        if let Some(m) = l.carto.menu.as_ref() {
                            items.extend(super::carto::menu_entries(m, [at.x, at.y], near));
                        }
                        // The Vanquish overlay's entry while it is on
                        // (`VanquishMapOverlayWidget::ContextMenuItems`).
                        if let Some(v) = l.vanquish {
                            items.push(vanquish_entry(v.navigating));
                        }
                        self.menu = MapMenu::open_items(tree, open.ui.content, pos, &items)
                            .map(|m| (m, CustomMarker { world, at }, near));
                    }
                }
                WorldMapInput::Wheel(v) => map.zoom_by(wheel_zoom(v), zoom),
                WorldMapInput::Scroll(by) => map.scroll(by.map(|v| v * WHEEL_DETENT), *zoom),
                WorldMapInput::Move { .. } => {}
            }
        }
        if let Some((menu, marker, near)) = self.menu.take() {
            use super::world::menu::MarkerAction;
            menu.fit_width(tree, res);
            match menu.poll(tree) {
                MapMenuPoll::Open => self.menu = Some((menu, marker, near)),
                MapMenuPoll::Picked(super::world::menu::MENU_PLACE) => {
                    self.marker_actions.push(MarkerAction::Place(marker));
                }
                MapMenuPoll::Picked(super::world::menu::MENU_REMOVE) => {
                    self.marker_actions.push(MarkerAction::Remove);
                }
                MapMenuPoll::Picked(MENU_VANQUISH_NAVIGATE) => self.vanquish_nav.push(true),
                MapMenuPoll::Picked(MENU_VANQUISH_STOP) => self.vanquish_nav.push(false),
                MapMenuPoll::Picked(v) => {
                    let at = [marker.at.x, marker.at.y];
                    self.carto_actions
                        .extend(super::carto::menu_action(v, at, near));
                }
                MapMenuPoll::Closed => {}
            }
        }
        // The drag's grab cursor (89821, hotspot `{6, 6}`);
        // releasing restores the default cursor.
        {
            use eden_client::maps::cursor::{GRAB, GRAB_HOTSPOT};
            let grab = eden_ui::game::cursor::CursorKind::Art {
                file_id: GRAB,
                hotspot: GRAB_HOTSPOT,
            };
            tree.set_cursor(open.ui.content, map.dragging().then_some(grab));
        }
        let pointer = WorldMap {
            frame: open.ui.content,
        }
        .pointer(tree);
        if pointer.is_none() {
            open.hover = None;
        }
        let hovered = open
            .hover
            .and_then(|p| Some((p, hit(map, *zoom, p)?)))
            .and_then(|(p, i)| Some((p, shown.get(i)?.0.name.clone())));
        map.prepare(dt, s.agent, s.query, *zoom);
        open.pane.quest.advance(dt);
        let mut draw = open.pane.draw(tables, res, &mut self.tinted, *zoom, s, l);
        if let Some((p, name)) = hovered
            && let Some(key) = self.tip_key(&name, service)
        {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a frame position in whole units"
            )]
            let at = [p[0].round() as i32, p[1].round() as i32];
            draw.tip = Some(MapTip {
                at,
                key,
                more: [None; 2],
                owner: None,
                profession: None,
            });
        }
        if let Some(open) = self.open.as_ref() {
            open.ui.set_draw(tree, draw);
        }
    }
}

/// The world map's inset (the map window over the
/// viewport mission, zoom 1, centred on the zone). Its frame follows the zone's
/// inset rect through world-to-frame mapping, with the icon's frame point for
/// the callout. It wears the dialog chrome (captionless skin, close box); a
/// click on the close box closes it as the toggle does. Where the frame runs
/// past a screen edge the client shrinks the view to the visible part and
/// centres it there; at the inset's zoom 1 that is the same picture as the whole
/// view under the screen clip, which Eden draws (the client also asks only the
/// visible part's chunks: not reproduced).
pub struct Inset {
    ui: WorldMap,
    pane: Pane,
    shown: bool,
}

impl std::fmt::Debug for Inset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inset")
            .field("frame", &self.ui.frame)
            .finish_non_exhaustive()
    }
}

impl Inset {
    /// The inset over `parent` at `rect` (parent-local, top-down), for the
    /// session's mission; `None` without its row. `zoom` is the shared
    /// context zoom an isolated map writes.
    pub fn open(
        tree: &mut Tree,
        parent: FrameId,
        rect: Rect,
        tables: &MapTables,
        zoom: &mut f32,
        s: MissionInputs,
        l: &LayerInputs<'_>,
    ) -> Option<Self> {
        let mission = s.mission?;
        let zone = tables.zone(mission)?;
        let continent = tables.world(zone.world).map_or_default(|w| w.bounds);
        let map = MissionMap::open_inset(
            zone,
            tables.isolated_image(mission),
            s.map,
            continent,
            s.query,
            s.agent,
            zoom,
            false,
        );
        Some(Self {
            ui: WorldMap::open_child(tree, parent, rect, INSET_CHILD),
            pane: Pane::new(map, s.map, l),
            shown: true,
        })
    }

    /// The inset's frame.
    pub const fn frame_id(&self) -> FrameId {
        self.ui.frame
    }

    /// Whether the frame is still the inset's.
    pub fn is_live(&self, tree: &mut Tree) -> bool {
        self.ui.is_live(tree)
    }

    /// Shows or hides the frame.
    pub fn show(&mut self, tree: &mut Tree, shown: bool) {
        if self.shown != shown {
            self.shown = shown;
            tree.set_visible(self.ui.frame, shown);
        }
    }

    /// One frame: placed at `rect`, the icon at `icon` (frame-local, y up),
    /// prepared and drawn. The inset takes no input (its viewport ignores
    /// every position and zoom).
    #[allow(clippy::too_many_arguments, reason = "the frame's inputs, each named")]
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        tinted: &mut HashMap<(u32, u8), TextureRef>,
        tables: &MapTables,
        dt: f32,
        rect: Rect,
        icon: [f32; 2],
        s: MissionInputs,
        l: &LayerInputs<'_>,
    ) {
        self.ui.set_rect(tree, rect);
        let _ = self.ui.take_inputs(tree);
        let zoom = MissionMap::INSET_ZOOM;
        // The map fills the dialog's client area, inside the chrome.
        let content = eden_ui::game::world_map::content_rect(
            rect,
            eden_ui::game::world_map::INSET_DIALOG_STYLE,
        );
        self.pane.resize([content.w, content.h], zoom);
        self.pane.sync_history(tables, s);
        self.pane.map.prepare(dt, s.agent, s.query, zoom);
        self.pane.quest.advance(dt);
        let mut draw = self.pane.draw(tables, res, tinted, zoom, s, l);
        draw.inset_icon = Some(icon);
        self.ui.set_draw(tree, draw);
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        self.ui.close(tree);
    }
}

/// The markers shown: `(marker, wm, game position)`.
/// [`shown_markers`]' ids, in the same order.
fn shown_marker_ids(map: &MissionMap, l: &LayerInputs<'_>, query: Rect4f) -> Vec<u32> {
    l.markers
        .iter()
        .filter_map(|(id, m)| {
            let wm = map.game_to_wm(m.pos, query);
            layers::marker_shown(m, map.isolated(), wm, l.fog).then_some(id)
        })
        .collect()
}

fn shown_markers<'a>(
    map: &MissionMap,
    l: &LayerInputs<'a>,
    query: Rect4f,
) -> Vec<(
    &'a layers::CharMarker,
    eden_client::maps::world_map::WorldMapPos,
    [f32; 2],
)> {
    l.markers
        .iter()
        .filter_map(|(_, m)| {
            let wm = map.game_to_wm(m.pos, query);
            layers::marker_shown(m, map.isolated(), wm, l.fog).then_some((m, wm, m.pos))
        })
        .collect()
}

/// Sprite placement on the window (frame units, y up).
struct Sprites<'a> {
    map: &'a MissionMap,
    zoom: f32,
    height: f32,
    query: Rect4f,
}

impl Sprites<'_> {
    fn at(&self, wm: eden_client::maps::world_map::WorldMapPos) -> [f32; 2] {
        let f = self.map.wm_to_frame(wm, self.zoom);
        [f[0], self.height - f[1]]
    }

    /// The waypoints layer's render: flags 0–3 (0–7 numbered).
    fn flags(
        &self,
        w: &Waypoints,
        shown: &[(
            &layers::CharMarker,
            eden_client::maps::world_map::WorldMapPos,
            [f32; 2],
        )],
        res: &mut Resources,
        out: &mut Vec<MapSprite>,
    ) {
        let Some((texture, _)) = res.image(FLAG_TEXTURE) else {
            return;
        };
        let near: Vec<[f32; 2]> = shown.iter().map(|(_, _, p)| *p).collect();
        for (i, p) in w.drawn() {
            let on_marker = layers::on_marker(p, &near);
            // Heroes 4-7's own numbered flag.
            let own = (i >= layers::FLAG_COUNT)
                .then(|| res.numbered_flag(u8::try_from(i).unwrap_or(7), on_marker))
                .flatten();
            let (texture, uv) = own.map_or((texture, layers::flag_uv(i, on_marker)), |(t, _)| {
                (t, [0.0, 0.0, 1.0, 1.0])
            });
            out.push(MapSprite {
                texture,
                at: self.at(self.map.game_to_wm(p, self.query)),
                side: SPRITE_SIDE,
                angle: 0.0,
                uv,
                colour: [0xff; 4],
            });
        }
    }

    /// The markers layer: each shown marker's tinted icon.
    fn markers(
        &self,
        shown: &[(
            &layers::CharMarker,
            eden_client::maps::world_map::WorldMapPos,
            [f32; 2],
        )],
        res: &mut Resources,
        tinted: &mut HashMap<(u32, u8), TextureRef>,
        out: &mut Vec<MapSprite>,
    ) {
        for (m, wm, _) in shown {
            let Some(texture) = marker_texture(res, tinted, m.file, m.colour) else {
                continue;
            };
            out.push(MapSprite {
                texture,
                at: self.at(*wm),
                side: SPRITE_SIDE,
                angle: 0.0,
                uv: [0.0, 0.0, 1.0, 1.0],
                colour: [0xff; 4],
            });
        }
    }

    /// The agent-dots layer: each dot's sprite of
    /// 50465 (`u` half by `STYLE_ALT`, `v ∈ [0, DOT_V]`), `7 / zoom`
    /// world-map units half side, in its colour.
    fn dots(&self, dots: &[layers::MapDot], res: &mut Resources, out: &mut Vec<MapSprite>) {
        use eden_client::maps::dots::{DOT_TEXTURE, DOT_V, STYLE_ALT};
        let Some((texture, _)) = res.image(DOT_TEXTURE) else {
            return;
        };
        for d in dots {
            let u0 = if d.style & STYLE_ALT != 0 { 0.5 } else { 0.0 };
            let [a, r, g, b] = d.colour.to_be_bytes();
            out.push(MapSprite {
                texture,
                at: self.at(self.map.game_to_wm([d.pos.x, d.pos.y], self.query)),
                side: 2.0 * layers::DOT_HALF_SIDE,
                angle: 0.0,
                uv: [u0, 0.0, u0 + 0.5, DOT_V],
                colour: [r, g, b, a],
            });
        }
    }

    /// The highlight, 50466, over the viewpoint agent's
    /// dot ([`layers::viewpoint_highlight`]), `3 · 7 / zoom` world-map
    /// units a side, after the dots. Assumed: white.
    fn highlight(
        &self,
        dots: &[layers::MapDot],
        viewpoint: Option<u32>,
        res: &mut Resources,
        out: &mut Vec<MapSprite>,
    ) {
        let Some((d, uv)) = layers::viewpoint_highlight(dots, viewpoint) else {
            return;
        };
        let Some((texture, _)) = res.image(layers::DOT_HIGHLIGHT_TEXTURE) else {
            return;
        };
        out.push(MapSprite {
            texture,
            at: self.at(self.map.game_to_wm([d.pos.x, d.pos.y], self.query)),
            side: layers::DOT_HIGHLIGHT_SCALE * layers::DOT_HALF_SIDE,
            angle: 0.0,
            uv,
            colour: [0xff; 4],
        });
    }

    /// Draws the quest point.
    fn quest(&self, q: &QuestPoint, res: &mut Resources, out: &mut Vec<MapSprite>) {
        let (Some(p), Some((texture, _))) = (q.pos, res.image(QUEST_TEXTURE)) else {
            return;
        };
        let wm = self.map.game_to_wm(p, self.query);
        out.push(MapSprite {
            texture,
            at: self.at(wm),
            side: QUEST_SIDE * self.zoom,
            // Spun by the point's angle: counter-clockwise by
            // `−angle` with y up.
            angle: -q.angle,
            uv: [0.0, 0.0, 0.5, 1.0],
            colour: [0xff, 0xff, 0xff, QuestPoint::alpha(wm, self.map.player())],
        });
    }
}

/// The icon, tinted by a colour shift to `colour` once per `(file,
/// colour)`.
pub fn marker_texture(
    res: &mut Resources,
    tinted: &mut HashMap<(u32, u8), TextureRef>,
    file: u32,
    colour: u8,
) -> Option<TextureRef> {
    let Some(m) = layers::colour_shift(colour) else {
        return Some(res.image(file)?.0);
    };
    if let Some(t) = tinted.get(&(file, colour)) {
        return Some(*t);
    }
    let image = res.pixels(file)?;
    let mut rgba = image.rgba.to_vec();
    layers::adjust_colours(&mut rgba, &m);
    let t = res.register([image.width, image.height], Arc::from(rgba));
    tinted.insert((file, colour), t);
    Some(t)
}

/// The model frame's edge, world-map units.
const ISOLATED_EDGE: f32 = 32.0;

/// The isolated image's frame: a 32×32 one-byte ramp (row `r` = `255 −
/// ⌊r/31·255⌋`, sampled from texel centre to texel centre) on 8 quads: a band
/// [`ISOLATED_EDGE`] wide inside each side of the map's bounds, opaque at the
/// bounds and clear at the band's inner edge (the bands overlap at the
/// corners), and opaque from the bounds out to the view. The ramp is alpha over
/// black. Frame-local, y up, as [`picture`]'s quads.
#[allow(clippy::many_single_char_names, reason = "the map rect's terms")]
fn isolated_frame(map: &MissionMap, zoom: f32, height: f32, white: TextureRef) -> Vec<MapQuad> {
    use eden_client::maps::world_map::WorldMapPos;
    let b = map.bounds;
    #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
    let (lt, rb) = (
        map.wm_to_frame(
            WorldMapPos {
                x: b.x0 as f32,
                y: b.y0 as f32,
            },
            zoom,
        ),
        map.wm_to_frame(
            WorldMapPos {
                x: b.x1 as f32,
                y: b.y1 as f32,
            },
            zoom,
        ),
    );
    let [l, t] = lt;
    let [r, bottom] = rb;
    let [w, h] = map.dims;
    // The view: from the bounds out to the frame's edges.
    let outer = [0.0_f32.min(l), 0.0_f32.min(t), w.max(r), h.max(bottom)];
    model_frame(
        [l, t, r, bottom],
        ISOLATED_EDGE * zoom,
        outer,
        (height, white),
    )
}

/// The map view's frame model
/// ([`MissionMap::frame_model`]) over the vis bounds: an 85-unit ramp
/// inside the continent's edge after an opaque band, black, as
/// [`isolated_frame`]'s model frame.
fn view_frame(
    map: &MissionMap,
    tables: &MapTables,
    zoom: f32,
    (height, white): (f32, TextureRef),
) -> Vec<MapQuad> {
    use eden_client::maps::world_map::WorldMapPos;
    let Some(frame) = map.frame_model(tables) else {
        return Vec::new();
    };
    let to_frame = |r: [f32; 4]| {
        let a = map.wm_to_frame(WorldMapPos { x: r[0], y: r[1] }, zoom);
        let b = map.wm_to_frame(WorldMapPos { x: r[2], y: r[3] }, zoom);
        [a[0], a[1], b[0], b[1]]
    };
    model_frame(
        to_frame(frame.inner),
        frame.width * zoom,
        to_frame(frame.outer),
        (height, white),
    )
}

/// The model frame `(inner, e, outer)` in frame units, top-down
/// `[x0, top, x1, bottom]`: bands `e` wide inside `inner`'s sides, opaque
/// at `inner` and clear at their inner edge, and opaque from `inner` out to
/// `outer`; black (module docs of [`isolated_frame`]). Drawn y up.
fn model_frame(
    inner: [f32; 4],
    e: f32,
    outer: [f32; 4],
    (height, white): (f32, TextureRef),
) -> Vec<MapQuad> {
    use eden_ui::game::world_map::FogGrid;
    let [l, t, r, bottom] = inner;
    let [ol, ot, or, ob] = outer;
    if !(l < r && t < bottom) {
        return Vec::new();
    }
    // `[x0, top, x1, bottom]` (top-down) and the corner alphas, the top
    // row first: TL, TR, BL, BR.
    let opaque = [0xff; 4];
    let rects: [([f32; 4], [u8; 4]); 8] = [
        ([l, t, l + e, bottom], [0xff, 0, 0xff, 0]),
        ([r - e, t, r, bottom], [0, 0xff, 0, 0xff]),
        ([l, t, r, t + e], [0xff, 0xff, 0, 0]),
        ([l, bottom - e, r, bottom], [0, 0, 0xff, 0xff]),
        ([ol, ot, or, t], opaque),
        ([ol, bottom, or, ob], opaque),
        ([ol, t, l, bottom], opaque),
        ([r, t, or, bottom], opaque),
    ];
    rects
        .into_iter()
        .filter(|([x0, y0, x1, y1], _)| x0 < x1 && y0 < y1)
        .map(|([x0, top, x1, bot], alpha)| MapQuad {
            texture: white,
            frame: [x0, height - bot, x1, height - top],
            uv: [0.0, 0.0, 1.0, 1.0],
            colour: [0, 0, 0, 0xff],
            fog: Some(FogGrid {
                cells: [1, 1],
                alpha: alpha.to_vec(),
            }),
            blend: Blend::Alpha,
        })
        .collect()
}

/// The frontier placed on a Cantha zone's
/// (not isolated) window, through the world map's shared path
/// (`super::world::picture::map_strips`); none elsewhere. The client draws the
/// frontier on the world map only.
pub fn pane_strips(
    map: &MissionMap,
    tables: &MapTables,
    mission: Option<u32>,
    frontier: &[eden_client::maps::world_map::frontier::Strip],
    res: &mut Resources,
    zoom: f32,
    height: f32,
) -> Vec<eden_ui::game::world_map::MapStrip> {
    let cantha = mission
        .and_then(|m| tables.zone(m))
        .is_some_and(|z| z.world == eden_client::maps::world_map::frontier::FRONTIER_WORLD);
    if !cantha || map.isolated() {
        return Vec::new();
    }
    super::world::picture::map_strips(frontier, res, |wm| {
        let f = map.wm_to_frame(wm, zoom);
        Some([f[0], height - f[1]])
    })
}

/// The model's tiles and arrow as the shared map frame draws them (y up).
pub fn picture(
    map: &MissionMap,
    tables: &MapTables,
    res: &mut Resources,
    zoom: f32,
    camera: [f32; 2],
    height: f32,
    fog: Option<&Cartography>,
) -> WorldMapDraw {
    use eden_client::maps::clouds::OverlayBlend;
    use eden_client::maps::world_map::draw::TileLayer;
    let isolated = match map.availability {
        eden_client::maps::mission_map::Availability::Isolated { image } => res.image(image),
        _ => None,
    };
    let quads: Vec<MapQuad> = map
        .tiles(tables, zoom, isolated.map(|(_, size)| size))
        .into_iter()
        .filter_map(|q| {
            // A parchment cell with no file is solid black.
            let (texture, colour) = match q.file {
                Some(file) => (res.image(file)?.0, [0xff; 4]),
                None if q.layer == TileLayer::Parchment => (res.white(), [0, 0, 0, 0xff]),
                None => return None,
            };
            let [x0, top, x1, bottom] = q.frame;
            Some(MapQuad {
                texture,
                frame: [x0, height - bottom, x1, height - top],
                uv: q.uv,
                colour,
                // As the client builds its alpha grids: the detail chunks carry the fog, the
                // parchment under them does not.
                fog: (map.history && q.layer == TileLayer::Detail)
                    .then(|| super::fog_grid(fog, q.wm))
                    .flatten(),
                blend: Blend::Alpha,
            })
        })
        .collect();
    let mut quads = quads;
    // The detail overlay, then the frame, over the
    // tiles (`MissionMap::detail_overlay`,
    // `MissionMap::frame_model`).
    quads.extend(
        map.detail_overlay(tables, zoom)
            .into_iter()
            .filter_map(|q| {
                let (texture, _) = res.image(q.file)?;
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "0..=255"
                )]
                let b = (q.strength.clamp(0.0, 1.0) * 255.0).round() as u8;
                let (colour, blend) = match q.blend {
                    OverlayBlend::Alpha => ([0xff, 0xff, 0xff, b], Blend::Alpha),
                    OverlayBlend::Darken => ([b; 4], Blend::Darken),
                };
                let [x0, top, x1, bottom] = q.frame;
                Some(MapQuad {
                    texture,
                    frame: [x0, height - bottom, x1, height - top],
                    uv: q.uv,
                    colour,
                    fog: None,
                    blend,
                })
            }),
    );
    quads.extend(view_frame(map, tables, zoom, (height, res.white())));
    if isolated.is_some() {
        quads.extend(isolated_frame(map, zoom, height, res.white()));
    }
    let arrow = map.arrow(zoom, camera).and_then(|a| {
        Some(MapArrow {
            texture: res.image(map.arrow_texture())?.0,
            at: [a.at[0], height - a.at[1]],
            u: a.u,
            v: a.v,
        })
    });
    WorldMapDraw {
        quads,
        arrow,
        // The frontier strips (set by the frame).
        strips_at: usize::MAX,
        ..WorldMapDraw::default()
    }
}

pub mod menu_shot;

#[cfg(test)]
mod tests;
