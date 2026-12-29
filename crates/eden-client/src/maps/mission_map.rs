//! The mission map (`U`) as a pure view model: the view's
//! rects, its clamp, the zoom, the follow spring and drag-pan, the frame ↔
//! world-map transform, and what one frame draws (detail chunks or the
//! isolated image, and the player arrow), in frame units.
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | Availability per zone: `None` (both rects zero, not isolated), `View`, `Isolated` | | |
//! | Isolated = observer, or `mission_map != 0 && flags & 0x40000` and an isolated image; the zoom is forced to 2.5 | | |
//! | A zone with no rect but an isolated image (guild halls, Polymock) is isolated too, unfogged | the compass's picture and frame | OURS |
//! | `map_rect` = the mission world rect (A/B with fallback); `bounds` = the continent's rect, or `map_rect` when disjoint; isolated: both `{0, 0, w/96, h/96}` of the rect | | |
//! | Clamp: `clamp_view_centre(bounds, dims, zoom, p)` | `crate::maps::transform` | |
//! | Zoom: keys ±0.5, wheel `delta/240`, clamp `[1, 3.5]`, then the position is set with `(target, snap)` | | |
//! | Each frame: player moved `> 0.0004` (wm²) → follow with the spring unless the 1 s drag timer runs; the spring's period 1.0 | | |
//! | Each frame, observer: a drag holds 6 s; otherwise re-centre (eased) only when the followed point leaves the view less `min(span)·0.125` on each side | | |
//! | Observer: always isolated (even with no image id); the arrow is file 158487; the followed point is the camera's (the caller's) | | |
//! | Any press no layer takes starts the drag; any release ends it; a move pans with held bit 0, and with held bit 1 (middle) zooms by `(y − lastY)·0.25` (`y` frame-normalised, up), pan first | | |
//! | Keys `0x139` → zoom `+0.5`, `0x13a` → `−0.5`; no keyboard key produces them by default: they are **gamepad buttons 8 and 7** | | |
//! | Drag-pan: `pos += F2W(last) − F2W(now)`, snap | | |
//! | `frame → wm`: `wm.x = dims.x·(1/z)·0.5·f.x + pos.x`, `wm.y = −f.y·dims.y·(1/z)·0.5 + pos.y`, `f` normalised, y up | | Assumed: `f ∈ [−1, 1]` about the centre |
//! | One world-map unit is `zoom` frame units; sprites constant on screen | | |
//! | The arrow: the compass mesh, rows `(v.y, v.x)`, `(−v.x, v.y)` from the camera vector, drawn only on a valid zone rect | | |
//!
//! Markers, flags and the quest point are [`layers`]'.
//!
//! Observer mode's agent dots are [`layers::agent_dots`] (drawn by the
//! `eden-cli` host while observing). Not built: the dots' viewpoint
//! highlight, the marker highlight and their sends (`CtoS 66`/`67`), the
//! flag-by-drop (it sends `CtoS 26`/`27`). The model's observer
//! branch (isolated image, arrow, prepare) is still fed `false`.

use crate::maps::transform::{
    CompassFacing, GamePos, Rect4f, Rect4u, WorldMapPos, clamp_view_centre, clamp_zoom,
    game_to_world_map, mission_world_rect,
};

pub mod layers;

use crate::maps::clouds::{DETAIL_FILE, OverlayBlend, OverlayQuad};
use crate::maps::compass::ObserverSpring;
use crate::maps::world_map::ZoneMapData;
use crate::maps::world_map::draw::{CHUNK_SIDE, PARCHMENT_TEXELS, TileLayer, TileQuad};
use crate::maps::world_map::tables::MapTables;

/// The mission table's team-map bit.
pub const FLAG_TEAM_MAP: u32 = 0x4_0000;
/// The detail model's texture scale divisor (`min(cx, cy)·512 / 192`,
/// `maps::clouds`).
pub const DETAIL_DIVISOR: f32 = 192.0;
/// The frame model's inset per parchment cell past the first, world-map units
/// (`(max(cx, cy) − 1)·4.0`).
pub const FRAME_INSET_STEP: f32 = 4.0;
/// The frame model's edge where the vis bounds meet the world's (85.0).
pub const FRAME_WIDTH: f32 = 85.0;
/// …and where they do not (16.0).
pub const FRAME_WIDTH_APART: f32 = 16.0;

/// The model frame `(inner, width, outer)`'s inputs, world-map units
/// (`[x0, y0, x1, y1]`, y down): a ramp `width` wide inside `inner`'s
/// edges, opaque at `inner` and clear at the ramp's inner edge, and opaque
/// from `inner` out to `outer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelFrame {
    /// The ramp's outer edge.
    pub inner: [f32; 4],
    /// The ramp's width.
    pub width: f32,
    /// The opaque band's outer edge.
    pub outer: [f32; 4],
}

/// The zoom an isolated map starts at.
pub const ISOLATED_ZOOM: f32 = 2.5;
/// The key step.
pub const KEY_ZOOM_STEP: f32 = 0.5;
/// The wheel's zoom per unit (`0.004166667`, one 120-unit notch = 0.5).
pub const WHEEL_ZOOM: f32 = 0.004_166_667;
/// The follow threshold, world-map units squared.
pub const MOVE_THRESHOLD_SQ: f32 = 0.0004;
/// The drag's follow suppression, seconds.
pub const DRAG_HOLD: f32 = 1.0;
/// The spring's period.
pub const SPRING_PERIOD: f32 = 1.0;
/// An observer's drag hold, seconds.
pub const OBSERVER_DRAG_HOLD: f32 = 6.0;
/// An observer's re-centre margin, as a fraction of the smaller view span.
pub const OBSERVER_MARGIN: f32 = 0.125;
/// The middle-drag zoom per frame-normalised unit of `y`.
pub const DRAG_ZOOM: f32 = 0.25;
/// The zoom-in key (`+0.5`): gamepad button 8.
pub const KEY_ZOOM_IN: u32 = 0x139;
/// The zoom-out key (`−0.5`): gamepad button 7.
pub const KEY_ZOOM_OUT: u32 = 0x13a;
/// The arrow's file outside observer mode.
pub const ARROW_TEXTURE: u32 = 23_867;
/// The arrow's file in observer mode.
pub const OBSERVER_ARROW_TEXTURE: u32 = 158_487;
/// Held-mask bits (`1 << button`).
const HELD_PAN: u32 = 1;
/// See [`HELD_PAN`]: the middle button.
const HELD_ZOOM: u32 = 2;
/// Game units per world-map unit (the isolated rect's divisor).
const UNIT: f32 = 96.0;

/// The arrow mesh (the compass's): vertices and UVs.
pub use crate::maps::compass::{ARROW_UVS, ARROW_VERTICES};

/// What the `U` window shows for a zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    /// Both rects zero and no image: the client opens on a collapsed
    /// point; Eden shows the window with nothing in it.
    None,
    /// The detail chunks around `rect`.
    View {
        /// The mission world rect.
        rect: Rect4u,
    },
    /// One authored image.
    Isolated {
        /// Its file id.
        image: u32,
    },
}

///The predicate and the rect choice, for a non-observer.
#[must_use]
pub fn availability(zone: &ZoneMapData, isolated_image: u32, mission_map: u32) -> Availability {
    availability_as(zone, isolated_image, mission_map, false)
}

/// [`availability`] with the observer flag: an observer always gets the isolated layer.
///
/// OURS: a zone with no rect but an authored image (the guild halls) gets that
/// image too; the client has no mission map picture there.
#[must_use]
pub fn availability_as(
    zone: &ZoneMapData,
    isolated_image: u32,
    mission_map: u32,
    observer: bool,
) -> Availability {
    if observer || (mission_map != 0 && zone.flags & FLAG_TEAM_MAP != 0 && isolated_image != 0) {
        return Availability::Isolated {
            image: isolated_image,
        };
    }
    match mission_world_rect(zone.rect_a, zone.rect_b, mission_map) {
        Some(rect) => Availability::View { rect },
        // OURS: the image the client's own compass draws there.
        None if isolated_image != 0 => Availability::Isolated {
            image: isolated_image,
        },
        None => Availability::None,
    }
}

/// Fog on the mission map only off outposts and off team maps.
#[must_use]
pub const fn history_visible(mission_map: u32, flags: u32) -> bool {
    mission_map != 0 && flags & FLAG_TEAM_MAP == 0
}

/// The mission map's view.
#[derive(Clone, Debug)]
pub struct MissionMap {
    /// What it shows.
    pub availability: Availability,
    /// The fog is drawn.
    pub history: bool,
    /// The world.
    pub world: u32,
    /// The game ↔ world-map origin.
    pub map_rect: Rect4u,
    /// The pan clamp.
    pub bounds: Rect4u,
    /// Frame size, frame units.
    pub dims: [f32; 2],
    /// `cur` is the view centre, world-map units.
    spring: ObserverSpring,
    target: WorldMapPos,
    cached_player: WorldMapPos,
    last_player: WorldMapPos,
    follow_timer: f32,
    drag: Option<[f32; 2]>,
    /// Whether the client was observing when the window was made.
    pub observer: bool,
    /// The world map's inset: zoom 1.0, and [`MissionMap::set_position`] ignores its point and
    /// snaps to the zone rect's centre.
    pub inset: bool,
}

fn centre(r: Rect4u) -> WorldMapPos {
    #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
    let p = WorldMapPos {
        x: r.x0.wrapping_add(r.x1) as f32 * 0.5,
        y: r.y0.wrapping_add(r.y1) as f32 * 0.5,
    };
    p
}

fn as_game(p: WorldMapPos) -> GamePos {
    GamePos { x: p.x, y: p.y }
}

impl MissionMap {
    /// Opens the map for a zone, with `bounds` the continent's rect and `query` the loaded map's
    /// rect. An isolated map forces `zoom` to 2.5.
    #[must_use]
    pub fn open(
        zone: &ZoneMapData,
        isolated_image: u32,
        mission_map: u32,
        continent: Rect4u,
        query: Rect4f,
        player: Option<GamePos>,
        zoom: &mut f32,
    ) -> Self {
        Self::open_as(
            zone,
            isolated_image,
            mission_map,
            continent,
            query,
            player,
            zoom,
            false,
        )
    }

    /// [`MissionMap::open`] with the observer flag; an observer's
    /// `player` is the camera's position.
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "the constructor's inputs, each named"
    )]
    pub fn open_as(
        zone: &ZoneMapData,
        isolated_image: u32,
        mission_map: u32,
        continent: Rect4u,
        query: Rect4f,
        player: Option<GamePos>,
        zoom: &mut f32,
        observer: bool,
    ) -> Self {
        let availability = availability_as(zone, isolated_image, mission_map, observer);
        let (map_rect, bounds) = if let Availability::Isolated { .. } = availability {
            *zoom = ISOLATED_ZOOM;
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "floor of a map size"
            )]
            let r = Rect4u {
                x0: 0,
                y0: 0,
                x1: ((query.x1 - query.x0) / UNIT).floor() as u32,
                y1: ((query.y1 - query.y0) / UNIT).floor() as u32,
            };
            (r, r)
        } else {
            let mut map_rect =
                mission_world_rect(zone.rect_a, zone.rect_b, mission_map).unwrap_or_default();
            if map_rect == Rect4u::default() {
                let [x, y] = zone.icon;
                map_rect = Rect4u {
                    x0: x,
                    y0: y,
                    x1: x,
                    y1: y,
                };
            }
            let disjoint = continent.x1 <= map_rect.x0
                || map_rect.x1 <= continent.x0
                || continent.y1 <= map_rect.y0
                || map_rect.y1 <= continent.y0;
            (map_rect, if disjoint { map_rect } else { continent })
        };
        let c = centre(map_rect);
        let mut map = Self {
            availability,
            // The fog grid is the continent's; an isolated image is not on it.
            history: history_visible(mission_map, zone.flags)
                && !matches!(availability, Availability::Isolated { .. }),
            world: zone.world,
            map_rect,
            bounds,
            dims: [1.0, 1.0],
            spring: ObserverSpring {
                period: SPRING_PERIOD,
                cur: [c.x, c.y],
                vel: [0.0, 0.0],
            },
            target: c,
            cached_player: c,
            last_player: c,
            follow_timer: 0.0,
            drag: None,
            observer,
            inset: false,
        };
        let p = map.player_position(player, query);
        map.last_player = p;
        map.set_position(p, true, *zoom);
        map
    }

    /// The player's world-space position: the agent through the transform
    /// (a valid zone rect only), else the cached value.
    pub fn player_position(&mut self, agent: Option<GamePos>, query: Rect4f) -> WorldMapPos {
        if let Some(a) = agent
            && self.map_rect.x0 < self.map_rect.x1
            && self.map_rect.y0 < self.map_rect.y1
        {
            self.cached_player = game_to_world_map(self.map_rect, query, a);
        }
        self.cached_player
    }

    /// The last player position, world-map units.
    #[must_use]
    pub fn player(&self) -> WorldMapPos {
        self.cached_player
    }

    /// A game position on this map's world-map frame.
    #[must_use]
    pub fn game_to_wm(&self, p: [f32; 2], query: Rect4f) -> WorldMapPos {
        game_to_world_map(self.map_rect, query, GamePos { x: p[0], y: p[1] })
    }

    /// The inverse: a drop's
    /// world-map point → game units.
    #[must_use]
    pub fn wm_to_game(&self, wm: WorldMapPos, query: Rect4f) -> GamePos {
        crate::maps::transform::world_map_to_game(self.map_rect, query, wm)
    }

    /// Whether the map is isolated.
    #[must_use]
    pub const fn isolated(&self) -> bool {
        matches!(self.availability, Availability::Isolated { .. })
    }

    /// The view centre.
    #[must_use]
    pub fn position(&self) -> WorldMapPos {
        WorldMapPos {
            x: self.spring.cur[0],
            y: self.spring.cur[1],
        }
    }

    /// The world map's inset over the same zone ([`MissionMap::open_as`],
    /// then [`MissionMap::inset`]): the view snaps to the zone rect's
    /// centre and stays there. `zoom` is the shared context zoom, which an
    /// isolated map still writes (a client quirk); the inset
    /// draws at [`MissionMap::INSET_ZOOM`].
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "the constructor's inputs, each named"
    )]
    pub fn open_inset(
        zone: &ZoneMapData,
        isolated_image: u32,
        mission_map: u32,
        continent: Rect4u,
        query: Rect4f,
        player: Option<GamePos>,
        zoom: &mut f32,
        observer: bool,
    ) -> Self {
        let mut map = Self::open_as(
            zone,
            isolated_image,
            mission_map,
            continent,
            query,
            player,
            zoom,
            observer,
        );
        map.inset = true;
        map.set_position(map.target, true, Self::INSET_ZOOM);
        map
    }

    /// The inset's zoom.
    pub const INSET_ZOOM: f32 = 1.0;

    /// Moves the view to `pos`: the window clamps it and snaps on request; the inset ignores `pos`
    /// and snaps to the zone rect's centre.
    pub fn set_position(&mut self, pos: WorldMapPos, snap: bool, zoom: f32) {
        if self.inset {
            self.target = centre(self.map_rect);
            self.spring.cur = [self.target.x, self.target.y];
            self.spring.vel = [0.0, 0.0];
            return;
        }
        self.target = clamp_view_centre(self.bounds, self.dims, zoom, pos);
        if snap {
            self.spring.cur = [self.target.x, self.target.y];
            self.spring.vel = [0.0, 0.0];
        }
    }

    /// Sets the frame size and re-clamps the view.
    pub fn set_dims(&mut self, dims: [f32; 2], zoom: f32) {
        self.dims = dims;
        self.set_position(self.target, true, zoom);
    }

    /// A zoom step (`±0.5` keys, `delta/240` wheel): clamp, store, snap.
    pub fn zoom_by(&mut self, delta: f32, zoom: &mut f32) {
        *zoom = clamp_zoom(*zoom + delta);
        self.set_position(self.target, true, *zoom);
    }

    /// The gamepad cursor's scroll, to the right and up, 120 a notch: the
    /// view moves by it and snaps. The zoom stays.
    pub fn scroll(&mut self, [right, up]: [f32; 2], zoom: f32) {
        let pos = self.position();
        let to = WorldMapPos {
            x: pos.x + right,
            y: pos.y - up,
        };
        self.set_position(to, true, zoom);
    }

    /// One frame; `agent` is the followed point (an observer's: the camera's).
    pub fn prepare(&mut self, dt: f32, agent: Option<GamePos>, query: Rect4f, zoom: f32) {
        let p = self.player_position(agent, query);
        let (dx, dy) = (p.x - self.last_player.x, p.y - self.last_player.y);
        let moved = dx * dx + dy * dy > MOVE_THRESHOLD_SQ;
        self.last_player = p;
        if self.follow_timer != 0.0 {
            self.follow_timer = (self.follow_timer - dt).max(0.0);
        }
        self.spring.step(dt, as_game(self.target));
        if self.drag.is_some() {
            if self.observer {
                self.follow_timer = OBSERVER_DRAG_HOLD;
            } else if moved {
                self.follow_timer = DRAG_HOLD;
            }
        } else if self.observer {
            let span = [self.dims[0] / zoom, self.dims[1] / zoom];
            let m = span[0].min(span[1]) * OBSERVER_MARGIN;
            let pos = self.position();
            let inside = |v: f32, c: f32, s: f32| c - s * 0.5 + m <= v && v <= c + s * 0.5 - m;
            let outside = !(inside(p.x, pos.x, span[0]) && inside(p.y, pos.y, span[1]));
            if outside && self.follow_timer == 0.0 {
                self.set_position(p, false, zoom);
            }
        } else if moved && self.follow_timer == 0.0 {
            self.set_position(p, false, zoom);
        }
    }

    /// A key: [`KEY_ZOOM_IN`] / [`KEY_ZOOM_OUT`] step the zoom by `±0.5`; `false` for any other
    /// key.
    pub fn key(&mut self, key: u32, zoom: &mut f32) -> bool {
        let step = match key {
            KEY_ZOOM_IN => KEY_ZOOM_STEP,
            KEY_ZOOM_OUT => -KEY_ZOOM_STEP,
            _ => return false,
        };
        self.zoom_by(step, zoom);
        true
    }

    /// The arrow's file.
    #[must_use]
    pub const fn arrow_texture(&self) -> u32 {
        if self.observer {
            OBSERVER_ARROW_TEXTURE
        } else {
            ARROW_TEXTURE
        }
    }

    /// A frame-normalised point (`[−1, 1]`, y up) → world map.
    #[must_use]
    pub fn frame_to_wm(&self, f: [f32; 2], zoom: f32) -> WorldMapPos {
        let inv = 1.0 / zoom;
        let pos = self.position();
        WorldMapPos {
            x: self.dims[0] * inv * 0.5 * f[0] + pos.x,
            y: -f[1] * self.dims[1] * inv * 0.5 + pos.y,
        }
    }

    /// A press no layer took: drag begins at `f` (frame-normalised).
    pub fn drag_begin(&mut self, f: [f32; 2]) {
        self.drag = Some(f);
    }

    /// The pointer moved while dragging, `held` the button mask: held bit 0 pans (the world point
    /// under the cursor stays there), held bit 1 zooms by `(f.y − last.y)·0.25`; then `f` becomes
    /// the last point.
    pub fn drag_to(&mut self, f: [f32; 2], held: u32, zoom: &mut f32) {
        let Some(last) = self.drag else {
            return;
        };
        if held & HELD_PAN != 0 {
            let a = self.frame_to_wm(last, *zoom);
            let b = self.frame_to_wm(f, *zoom);
            let pos = self.position();
            let to = WorldMapPos {
                x: pos.x + (a.x - b.x),
                y: pos.y + (a.y - b.y),
            };
            self.set_position(to, true, *zoom);
        }
        if held & HELD_ZOOM != 0 {
            self.zoom_by((f[1] - last[1]) * DRAG_ZOOM, zoom);
        }
        self.drag = Some(f);
    }

    /// Whether a drag runs.
    #[must_use]
    pub const fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Mouse up: the drag ends.
    pub fn drag_end(&mut self) {
        self.drag = None;
    }

    /// World map → frame units, top-down, origin the frame's top-left.
    #[must_use]
    pub fn wm_to_frame(&self, w: WorldMapPos, zoom: f32) -> [f32; 2] {
        let pos = self.position();
        let span = [self.dims[0] / zoom, self.dims[1] / zoom];
        [
            (w.x - (pos.x - span[0] * 0.5)) * zoom,
            (w.y - (pos.y - span[1] * 0.5)) * zoom,
        ]
    }

    /// This frame's pictures, frame units **top-down** (`[x0, y0, x1, y1]`
    /// with `y0` the top): the detail chunks over the view (`View`), or the
    /// isolated image over `{0, 0, size}` (`isolated_size` its texels).
    #[must_use]
    pub fn tiles(
        &self,
        tables: &MapTables,
        zoom: f32,
        isolated_size: Option<[u32; 2]>,
    ) -> Vec<TileQuad> {
        let span = [self.dims[0] / zoom, self.dims[1] / zoom];
        let pos = self.position();
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
            let a = self.wm_to_frame(WorldMapPos { x: x0, y: y0 }, zoom);
            let b = self.wm_to_frame(WorldMapPos { x: x1, y: y1 }, zoom);
            [a[0], a[1], b[0], b[1]]
        };
        #[allow(clippy::cast_precision_loss, reason = "world-map units")]
        let f = |v: u32| v as f32;
        match self.availability {
            Availability::None => Vec::new(),
            Availability::Isolated { image } => isolated_size
                .map(|[w, h]| TileQuad {
                    layer: TileLayer::Detail,
                    file: Some(image),
                    wm: [0.0, 0.0, f(w), f(h)],
                    frame: rect(0.0, 0.0, f(w), f(h)),
                    uv: [0.0, 0.0, 1.0, 1.0],
                    alpha: 1.0,
                })
                .into_iter()
                .collect(),
            Availability::View { .. } => {
                let Some(wd) = tables.world(self.world) else {
                    return Vec::new();
                };
                let side = f(CHUNK_SIDE);
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "clamped to the grid"
                )]
                let cells = |lo: f32, hi: f32, n: u32| {
                    let c = |v: f32| v.max(0.0).min(f(n)) as u32;
                    c((lo / side).floor())..c((hi / side).ceil())
                };
                let (x0, x1) = (pos.x - span[0] * 0.5, pos.x + span[0] * 0.5);
                let (y0, y1) = (pos.y - span[1] * 0.5, pos.y + span[1] * 0.5);
                let mut out = Vec::new();
                // The parchment is pushed before the chunks, so a fogged or
                // unloaded chunk shows the parchment, not black.
                if wd.parchment[0] > 0 {
                    let width = f(wd.chunk[0]) * side;
                    let tile = width / f(wd.parchment[0]);
                    let inset = 0.5 / f(PARCHMENT_TEXELS);
                    let visible = |lo: f32, hi: f32, a: f32, b: f32| lo < b && a < hi;
                    for py in 0..wd.parchment[1] {
                        for px in 0..wd.parchment[0] {
                            let (wx, wy) = (f(px) * tile, f(py) * tile);
                            if !visible(wx, wx + tile, x0, x1) || !visible(wy, wy + tile, y0, y1) {
                                continue;
                            }
                            out.push(TileQuad {
                                layer: TileLayer::Parchment,
                                file: tables.parchment_file(self.world, [px, py]),
                                wm: [wx, wy, wx + tile, wy + tile],
                                frame: rect(wx, wy, wx + tile, wy + tile),
                                uv: [inset, inset, 1.0 - inset, 1.0 - inset],
                                alpha: 1.0,
                            });
                        }
                    }
                }
                for cy in cells(y0, y1, wd.chunk[1]) {
                    for cx in cells(x0, x1, wd.chunk[0]) {
                        let Some(file) = tables.chunk_file(self.world, [cx, cy]) else {
                            continue;
                        };
                        let (wx, wy) = (f(cx) * side, f(cy) * side);
                        out.push(TileQuad {
                            layer: TileLayer::Detail,
                            file: Some(file),
                            wm: [wx, wy, wx + side, wy + side],
                            frame: rect(wx, wy, wx + side, wy + side),
                            uv: [0.0, 0.0, 1.0, 1.0],
                            alpha: 1.0,
                        });
                    }
                }
                out
            }
        }
    }

    /// The detail overlay (file [`DETAIL_FILE`]), drawn after the tiles: grey 1, drawn `dst · (1 −
    /// tex)` (op 15, `maps::clouds`). One continent quad, `uv = wm / (cx·512) · scale`, cut into
    /// texture repeats over the view; frame units **top-down** as [`Self::tiles`]. `View` only.
    #[must_use]
    pub fn detail_overlay(&self, tables: &MapTables, zoom: f32) -> Vec<OverlayQuad> {
        let Availability::View { .. } = self.availability else {
            return Vec::new();
        };
        let Some(wd) = tables.world(self.world) else {
            return Vec::new();
        };
        #[allow(clippy::cast_precision_loss, reason = "world-map units")]
        let f = |v: u32| v as f32;
        let side = f(CHUNK_SIDE);
        let width = f(wd.chunk[0]) * side;
        let extent = [width, f(wd.chunk[1]) * side];
        let scale = f(wd.chunk[0].min(wd.chunk[1])) * side / DETAIL_DIVISOR;
        if width <= 0.0 || scale <= 0.0 {
            return Vec::new();
        }
        let span = [self.dims[0] / zoom, self.dims[1] / zoom];
        let pos = self.position();
        let x0 = (pos.x - span[0] * 0.5).max(0.0);
        let x1 = (pos.x + span[0] * 0.5).min(extent[0]);
        let y0 = (pos.y - span[1] * 0.5).max(0.0);
        let y1 = (pos.y + span[1] * 0.5).min(extent[1]);
        if x1 <= x0 || y1 <= y0 {
            return Vec::new();
        }
        let tex = |w: f32| w / width * scale;
        let world = |t: f32| t / scale * width;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "cell indices of a clamped view"
        )]
        let cells = |a: f32, b: f32| (a.floor() as i64)..(b.ceil() as i64);
        let mut out = Vec::new();
        for j in cells(tex(y0), tex(y1)) {
            for i in cells(tex(x0), tex(x1)) {
                #[allow(clippy::cast_precision_loss, reason = "small cell indices")]
                let (fi, fj) = (i as f32, j as f32);
                let wx0 = world(fi).max(x0);
                let wx1 = world(fi + 1.0).min(x1);
                let wy0 = world(fj).max(y0);
                let wy1 = world(fj + 1.0).min(y1);
                if wx1 <= wx0 || wy1 <= wy0 {
                    continue;
                }
                let a = self.wm_to_frame(WorldMapPos { x: wx0, y: wy0 }, zoom);
                let b = self.wm_to_frame(WorldMapPos { x: wx1, y: wy1 }, zoom);
                out.push(OverlayQuad {
                    file: DETAIL_FILE,
                    blend: OverlayBlend::Darken,
                    strength: 1.0,
                    frame: [a[0], a[1], b[0], b[1]],
                    uv: [tex(wx0) - fi, tex(wy0) - fj, tex(wx1) - fi, tex(wy1) - fj],
                });
            }
        }
        out
    }

    /// The frame `(inner, width, outer)`: `outer` the vis bounds (the pan clamp), `inner` those
    /// inset by `(max(parchment cx, cy) − 1)·4`, `width` 85 when the vis bounds meet the world's
    /// bounds, else 16. `None` off `View` or without the world row.
    #[must_use]
    pub fn frame_model(&self, tables: &MapTables) -> Option<ModelFrame> {
        let Availability::View { .. } = self.availability else {
            return None;
        };
        let wd = tables.world(self.world)?;
        #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
        let f = |v: u32| v as f32;
        let b = self.bounds;
        let outer = [f(b.x0), f(b.y0), f(b.x1), f(b.y1)];
        let inset = f(wd.parchment[0].max(wd.parchment[1]).saturating_sub(1)) * FRAME_INSET_STEP;
        let inner = [
            outer[0] + inset,
            outer[1] + inset,
            outer[2] - inset,
            outer[3] - inset,
        ];
        let w = wd.bounds;
        let meets = f(w.x0).max(outer[0]) < f(w.x1).min(outer[2])
            && f(w.y0).max(outer[1]) < f(w.y1).min(outer[3]);
        Some(ModelFrame {
            inner,
            width: if meets {
                FRAME_WIDTH
            } else {
                FRAME_WIDTH_APART
            },
            outer,
        })
    }

    /// The player arrow: its pivot (frame units, top-down) and rows, or
    /// `None` on an invalid zone rect. `camera` is the camera's view direction `x, y`.
    #[must_use]
    pub fn arrow(&self, zoom: f32, camera: [f32; 2]) -> Option<MissionArrow> {
        let r = self.map_rect;
        if !(r.x0 < r.x1 && r.y0 < r.y1) {
            return None;
        }
        let v = CompassFacing::INITIAL.update(camera[0], camera[1]);
        Some(MissionArrow {
            at: self.wm_to_frame(self.cached_player, zoom),
            u: [v.y, v.x],
            v: [-v.x, v.y],
        })
    }
}

/// The arrow's placement: the compass mesh ([`ARROW_VERTICES`], frame
/// units at any zoom) through rows `u`, `v` (y up), at `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MissionArrow {
    /// The pivot, frame units, top-down.
    pub at: [f32; 2],
    /// Row `U`.
    pub u: [f32; 2],
    /// Row `V`.
    pub v: [f32; 2],
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exact in f32")]
mod tests {
    use super::*;

    fn zone(a: Rect4u, b: Rect4u) -> ZoneMapData {
        ZoneMapData {
            rect_a: a,
            rect_b: b,
            icon: [700, 800],
            ..ZoneMapData::default()
        }
    }

    const CONTINENT: Rect4u = Rect4u {
        x0: 0,
        y0: 0,
        x1: 8192,
        y1: 9216,
    };
    const QUERY: Rect4f = Rect4f {
        x0: 0.0,
        y0: 0.0,
        x1: 9600.0,
        y1: 9600.0,
    };

    #[test]
    fn a_zone_with_no_rect_is_none_and_collapses_on_its_icon() {
        let z = zone(Rect4u::default(), Rect4u::default());
        let mut zoom = 1.0;
        let m = MissionMap::open(&z, 0, 1, CONTINENT, QUERY, None, &mut zoom);
        assert_eq!(m.availability, Availability::None);
        assert_eq!((m.map_rect.x0, m.map_rect.x1), (700, 700));
        assert!(
            m.arrow(1.0, [0.0, 1.0]).is_none(),
            "no arrow on a degenerate rect"
        );
    }

    #[test]
    fn a_team_map_with_an_image_is_isolated_at_zoom_2_5() {
        let mut z = zone(Rect4u::default(), Rect4u::default());
        z.flags = FLAG_TEAM_MAP;
        let mut zoom = 1.0;
        let m = MissionMap::open(&z, 1234, 1, CONTINENT, QUERY, None, &mut zoom);
        assert_eq!(m.availability, Availability::Isolated { image: 1234 });
        assert_eq!(zoom, ISOLATED_ZOOM);
        assert_eq!((m.map_rect.x1, m.map_rect.y1), (100, 100));
        // In an outpost the same row with a rect shows the continent.
        let r = Rect4u {
            x0: 100,
            y0: 100,
            x1: 300,
            y1: 300,
        };
        z.rect_a = r;
        z.rect_b = r;
        let mut zoom = 1.0;
        let o = MissionMap::open(&z, 1234, 0, CONTINENT, QUERY, None, &mut zoom);
        assert_eq!(o.availability, Availability::View { rect: r });
    }

    /// A guild hall (no rect, an authored image) shows the compass's image with
    /// the player on it, unfogged. **Fails if** the hall falls through to the
    /// empty window, or the continent's fog is laid over the image.
    #[test]
    fn a_guild_hall_shows_the_compass_image() {
        let z = zone(Rect4u::default(), Rect4u::default());
        let at = Some(GamePos {
            x: 4800.0,
            y: 4800.0,
        });
        for mission_map in [0, 1] {
            let mut zoom = 1.0;
            let m = MissionMap::open(&z, 1234, mission_map, CONTINENT, QUERY, at, &mut zoom);
            assert_eq!(m.availability, Availability::Isolated { image: 1234 });
            assert!(!m.history, "no continent fog on the image");
            let p = m.player();
            assert!((p.x - 50.0).abs() < 1e-3 && (p.y - 50.0).abs() < 1e-3);
            assert!(m.arrow(zoom, [0.0, 1.0]).is_some(), "the player arrow");
            let tiles = m.tiles(&MapTables::default(), zoom, Some([128, 128]));
            assert_eq!(tiles.len(), 1);
            assert_eq!(tiles[0].file, Some(1234));
        }
    }

    /// One 120-unit notch is half a zoom step; the clamp holds.
    #[test]
    fn the_wheel_zooms_by_delta_over_240() {
        let r = Rect4u {
            x0: 100,
            y0: 100,
            x1: 300,
            y1: 300,
        };
        let mut zoom = 1.0;
        let mut m = MissionMap::open(&zone(r, r), 0, 1, CONTINENT, QUERY, None, &mut zoom);
        m.zoom_by(120.0 * WHEEL_ZOOM, &mut zoom);
        assert!((zoom - 1.5).abs() < 1e-5);
        m.zoom_by(100.0, &mut zoom);
        assert_eq!(zoom, 3.5);
    }

    /// The gamepad's stick moves the view right and up (up is the smaller
    /// `y`) at once and leaves the zoom; the inset ignores it.
    /// Catches a flipped axis, a zoom, and an eased move.
    #[test]
    fn the_stick_scrolls_and_does_not_zoom() {
        let r = Rect4u {
            x0: 1000,
            y0: 1000,
            x1: 3000,
            y1: 3000,
        };
        let mut zoom = 1.0;
        let mut m = MissionMap::open(&zone(r, r), 0, 1, CONTINENT, QUERY, None, &mut zoom);
        m.set_dims([256.0, 256.0], zoom);
        m.set_position(
            WorldMapPos {
                x: 2000.0,
                y: 2000.0,
            },
            true,
            zoom,
        );
        m.scroll([30.0, 12.0], zoom);
        assert_eq!(
            m.position(),
            WorldMapPos {
                x: 2030.0,
                y: 1988.0
            }
        );
        assert_eq!(zoom, 1.0);
    }

    /// The map follows a moving player through the spring, unless a drag
    /// held it within the last second.
    #[test]
    fn follow_eases_and_a_drag_holds_it() {
        let r = Rect4u {
            x0: 1000,
            y0: 1000,
            x1: 2000,
            y1: 2000,
        };
        let mut zoom = 1.0;
        let at = |x: f32| Some(GamePos { x, y: 4800.0 });
        let mut m = MissionMap::open(&zone(r, r), 0, 1, CONTINENT, QUERY, at(4800.0), &mut zoom);
        m.set_dims([256.0, 256.0], zoom);
        let start = m.position();
        // The spring steps before the new target is set, so
        // the view starts moving on the next frame.
        m.prepare(0.1, at(4800.0 + 960.0), QUERY, zoom);
        assert_eq!(m.position(), start);
        m.prepare(0.1, at(4800.0 + 960.0), QUERY, zoom);
        let after = m.position();
        assert!(
            after.x > start.x && after.x < start.x + 10.0,
            "eased, not snapped"
        );
        m.drag_begin([0.0, 0.0]);
        m.prepare(0.1, at(4800.0 + 1920.0), QUERY, zoom);
        m.drag_end();
        m.prepare(0.1, at(4800.0 + 2880.0), QUERY, zoom);
        assert!(m.follow_timer > 0.0, "the drag's hold still runs");
    }

    /// World 0 as `CONTINENT`: a 16 × 18 chunk grid, a 4 × 4 parchment grid.
    fn world_tables() -> MapTables {
        MapTables {
            worlds: vec![crate::maps::world_map::tables::WorldData {
                chunk: [16, 18],
                parchment: [4, 4],
                bounds: CONTINENT,
                ..Default::default()
            }],
            ..MapTables::default()
        }
    }

    /// A normal window on a zone in the continent's middle, 400 × 300 at
    /// zoom 1.
    fn view_map(zoom: &mut f32) -> MissionMap {
        let r = Rect4u {
            x0: 4200,
            y0: 4200,
            x1: 4600,
            y1: 4600,
        };
        let mut m = MissionMap::open(&zone(r, r), 0, 1, CONTINENT, QUERY, None, zoom);
        m.set_dims([400.0, 300.0], *zoom);
        m
    }

    /// The parchment is pushed before the chunks, so a fogged or missing chunk
    /// shows the parchment (a missing parchment cell is solid black, `file:
    /// None`). **Fails if** there is no parchment under the view, or it comes
    /// after the chunks.
    #[test]
    fn the_view_draws_the_parchment_under_the_chunks() {
        let mut zoom = 1.0;
        let m = view_map(&mut zoom);
        let tiles = m.tiles(&world_tables(), zoom, None);
        let parchment: Vec<&TileQuad> = tiles
            .iter()
            .filter(|q| q.layer == TileLayer::Parchment)
            .collect();
        assert_eq!(parchment.len(), 1, "one 2048-unit cell holds the view");
        assert_eq!(parchment[0].wm, [4096.0, 4096.0, 6144.0, 6144.0]);
        let first_detail = tiles.iter().position(|q| q.layer == TileLayer::Detail);
        let last_parchment = tiles.iter().rposition(|q| q.layer == TileLayer::Parchment);
        assert!(
            first_detail.is_none_or(|d| last_parchment.is_some_and(|p| p < d)),
            "the parchment first"
        );
    }

    /// The frame model frames the vis bounds (the continent) with an 85-unit
    /// ramp inside an opaque band `(max(4, 4) − 1)·4 = 12` wide, 16 when the
    /// bounds miss the world's. **Fails if** there is no frame on a normal map,
    /// or the band or width is not the client's.
    #[test]
    fn the_view_frames_the_vis_bounds() {
        let mut zoom = 1.0;
        let m = view_map(&mut zoom);
        let mut tables = world_tables();
        let frame = m.frame_model(&tables).expect("a frame");
        assert_eq!(frame.outer, [0.0, 0.0, 8192.0, 9216.0]);
        assert_eq!(frame.inner, [12.0, 12.0, 8180.0, 9204.0]);
        assert_eq!(frame.width, FRAME_WIDTH);
        if let Some(w) = tables.worlds.first_mut() {
            w.bounds = Rect4u {
                x0: 20_000,
                y0: 20_000,
                x1: 30_000,
                y1: 30_000,
            };
        }
        assert_eq!(
            m.frame_model(&tables).map(|f| f.width),
            Some(FRAME_WIDTH_APART)
        );
    }

    /// The detail model (72168, op 15, grey 1) lies
    /// over the view, cut into texture repeats of `16·512 / (16·512/192)` =
    /// 192 units. **Fails if** it is not drawn on the mission map.
    #[test]
    fn the_view_draws_the_detail_model_over_the_tiles() {
        let mut zoom = 1.0;
        let m = view_map(&mut zoom);
        let quads = m.detail_overlay(&world_tables(), zoom);
        assert!(!quads.is_empty(), "expected some");
        assert!(quads.iter().all(|q| q.file == DETAIL_FILE
            && q.blend == OverlayBlend::Darken
            && q.strength == 1.0));
        // 400 × 300 units at zoom 1 over 192-unit repeats: 3–4 by 2–3.
        assert!((6..=12).contains(&quads.len()), "{}", quads.len());
    }
}
