//! The Cartographer on the world map and the Mission Map. This module holds the
//! session state: the continent bake (baked off the UI thread, cached per
//! archive), the loaded map's ground, the custom points and the declined squares,
//! and the settings. It runs the engine ([`eden_client::maps::cartographer`]) each
//! frame. Both maps draw the result through one shared projection,
//! [`CartoDraw::quads`].
//!
//! The two strings live in `<profile>/cartographer.txt`, as `key=value`
//! lines under GWToolbox's own keys (`CartographerWidget`'s `LoadSettings`):
//! `custom_points`, `declined_cells`. the settings are the
//! Options rows (`EdenPref::Carto*`, `crate::maps_hud::prefs::MapPrefs::carto`),
//! handed over each frame; the file still writes their keys, and reading
//! them changes nothing (the rows overwrite them).
//!
//! Colours and alphas are GWToolbox's (`kFogColor`, `kTargetColor`,
//! `kCurrentTileColor`, `kUncoverableColor`, `kGlitchOnlyColor`,
//! `kFogPointColor`, `kStandColor`, `kGridColor`, `kGridDotColor`, `kFogMaxAlpha` 135 with
//! 15 steps).
//!
//! Source: GWToolbox `CartographerWidget.cpp` (`upstream/dev`
//! 2026-11-07).

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "square indices and corner counts of small, finite grids"
)]

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use eden_client::maps::cartographer::{
    self as engine, Choice, ContinentView, CustomPoint, Fog, FogSkip, MapScope, Settings,
    StandCell, Target,
};
use eden_client::maps::cartography::Cartography;
use eden_client::maps::cartography::bake::{
    self, ContinentMasks, MapGround, Placement, SQUARE, Square,
};
use eden_client::maps::transform::Rect4u;
use eden_client::maps::world_map::{Rect4f, ZoneMapData};
use eden_pathing::TrapId;
use eden_ui::game::world_map::{FogGrid, MapQuad, MapSprite};
use eden_ui::game::{Blend, WHITE};

use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::lenient;

use eden_base::saved_file::write;

/// `kFogColor`.
const FOG: [u8; 3] = [0x50, 0xff, 0x78];
/// `kTargetColor`.
const TARGET: [u8; 3] = [255, 190, 64];
/// `kCurrentTileColor`.
const CURRENT: [u8; 3] = [120, 185, 255];
/// `kUncoverableColor`.
const UNCOVERABLE: [u8; 3] = [150, 150, 150];
/// `kGlitchOnlyColor`.
const GLITCH_ONLY: [u8; 3] = [255, 205, 55];
/// `kFogPointColor`.
const POINT: [u8; 3] = [64, 220, 255];
/// `kStandColor`.
const STAND: [u8; 3] = [255, 236, 170];
/// `kGridColor` / `kGridDotColor`: white at these alphas.
const GRID_ALPHA: u8 = 40;
const GRID_DOT_ALPHA: u8 = 70;
/// `DrawGrid`: no grid below this square side, no dots below the second
/// (screen pixels).
const GRID_MIN_STEP: f32 = 3.0;
const GRID_DOT_MIN_STEP: f32 = 12.0;
/// `AddCircleFilled`'s 1.5 radius: the dot's side, screen pixels (a square:
/// OURS, the cached layer draws rects).
const GRID_DOT_SIDE: f32 = 3.0;
/// `kFogMaxAlpha`.
const FOG_MAX_ALPHA: f32 = 135.0;
/// `kFogSubdivisions`.
const FOG_STEPS: u32 = 4;
/// The custom point diamond's half diagonal, frame units (GWToolbox's 6 px).
const POINT_RADIUS: f32 = 6.0;
/// The settings file's name in the profile root.
pub const FILE: &str = "cartographer.txt";
/// The most bytes read of it.
const MAX_FILE_BYTES: u64 = 4 << 20;

/// The settings file's contents.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stored {
    /// The settings.
    pub settings: Settings,
    /// The custom points.
    pub points: Vec<CustomPoint>,
    /// The squares declined forever.
    pub declined: BTreeSet<Square>,
}

impl Stored {
    /// Parses the file's text; unknown keys and bad values keep the defaults.
    pub fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            let flag = value == "1" || value.eq_ignore_ascii_case("true");
            let s = &mut out.settings;
            match key {
                "enabled" => s.enabled = flag,
                "show_whole_continent" => s.whole_continent = flag,
                "allow_gate_glitch" => s.gate_glitch = flag,
                "show_uncoverable" => s.show_uncoverable = flag,
                "show_unexpected" => s.show_unexpected = flag,
                "birds_eye" => s.birds_eye = flag,
                "show_stand_cells" => s.show_stand_cells = flag,
                "show_grid" => s.show_grid = flag,
                "set_quest_marker" => s.set_quest_marker = flag,
                "custom_points" => out.points = engine::parse_points(value),
                "declined_cells" => out.declined = engine::parse_declined(value),
                _ => {}
            }
        }
        out
    }

    /// The file's text.
    pub fn text(&self) -> String {
        let s = &self.settings;
        let b = |v: bool| u8::from(v);
        format!(
            "enabled={}\nshow_whole_continent={}\nallow_gate_glitch={}\nshow_uncoverable={}\n\
             show_unexpected={}\nbirds_eye={}\nshow_stand_cells={}\nshow_grid={}\n\
             set_quest_marker={}\ncustom_points={}\ndeclined_cells={}\n",
            b(s.enabled),
            b(s.whole_continent),
            b(s.gate_glitch),
            b(s.show_uncoverable),
            b(s.show_unexpected),
            b(s.birds_eye),
            b(s.show_stand_cells),
            b(s.show_grid),
            b(s.set_quest_marker),
            engine::serialize_points(&self.points),
            engine::serialize_declined(&self.declined),
        )
    }
}

/// What both maps draw, in world-map units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CartoDraw {
    /// Coverable fog squares with their 5 × 5 corner alphas (top row first);
    /// shared while the fog holds (equal by pointer first).
    pub fog: Arc<Vec<(Square, Vec<u8>)>>,
    /// Uncoverable fog squares.
    pub uncoverable: Arc<Vec<(Square, FogSkip)>>,
    /// The map's squares `[x0, y0, x1, y1]` (half-open) under the grid
    /// (`show_grid`).
    pub grid: Option<[i32; 4]>,
    /// The squares to stand in and their strength, `min(reveals, 9)`
    /// (`show_stand_cells`).
    pub stand: Vec<(Square, i32)>,
    /// Screen pixels per frame unit (the interface size), for GWToolbox's
    /// pixel sizes; 0 (unset): 1.
    pub px_per_unit: f32,
    /// The player's square.
    pub player: Option<Square>,
    /// The target square to stand in.
    pub target: Option<Square>,
    /// The custom points, and whether each is the current target.
    pub points: Vec<([f32; 2], bool)>,
    /// What the maps' context menus offer; `None`
    /// while the Cartographer is off or the map has no world-map place
    /// (GWToolbox's `map_on_world_map`).
    pub menu: Option<CartoMenu>,
}

/// The state GWToolbox's `ContextMenuItems` reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CartoMenu {
    /// The current target.
    pub target: Option<Target>,
    /// The custom points, world map.
    pub points: Vec<[f32; 2]>,
    /// `map_fog_cells`: the coverable fog squares in this map's rect (0
    /// before the bake).
    pub map_fog: u32,
    /// `BuildStatusText`'s case.
    pub status: CartoStatus,
}

/// GWToolbox's `BuildStatusText` cases, in its order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CartoStatus {
    /// No target and a fog point nothing reachable credits (`blocked_point`),
    /// or a custom target with no goal (`no_goal`).
    NoGoal,
    /// No target, no coverable fog on this map (`map_fog_cells == 0`).
    NothingLeft,
    /// No target while the map's probe runs (`!probe->complete`).
    #[default]
    Scanning,
    /// No target otherwise.
    NothingReachable,
    /// `arrived` on a fog point's stand square.
    ArrivedPoint,
    /// `arrived` on the suggested square.
    Arrived,
    /// A fog point's stand square, `tenths` of a thousand units away toward
    /// `dir` (`CompassDir`'s index, E first).
    StandPoint {
        /// The distance, 0.1k-unit steps (`%.1fk`).
        tenths: u32,
        /// `CompassDir`'s index.
        dir: u8,
    },
    /// Heading to a fog point (`Waypoint` / `Elsewhere`).
    Heading {
        /// See [`CartoStatus::StandPoint`].
        tenths: u32,
        /// See [`CartoStatus::StandPoint`].
        dir: u8,
        /// On another map (`GoalKind::Elsewhere`).
        elsewhere: bool,
    },
    /// The suggested square.
    Stand {
        /// See [`CartoStatus::StandPoint`].
        tenths: u32,
        /// See [`CartoStatus::StandPoint`].
        dir: u8,
        /// The squares it uncovers.
        reveals: u32,
        /// `blocked_point`.
        blocked: bool,
    },
}

/// `kGwinchesPerWorldMapUnit`.
const GAME_INCHES_PER_WM: f32 = 96.0;

/// `CompassDir(from, to)`: `round(atan2(dy, dx) / (π/4))` into E, SE, S, SW,
/// W, NW, N, NE (world-map y grows south).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rounded octant"
)]
fn compass_dir(from: [f32; 2], to: [f32; 2]) -> u8 {
    let idx =
        ((to[1] - from[1]).atan2(to[0] - from[0]) / std::f32::consts::FRAC_PI_4).round() as i32;
    (idx + 8).rem_euclid(8) as u8
}

/// The distance as `%.1fk` units: tenths of a thousand game units.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a short, positive distance"
)]
fn tenths(from: [f32; 2], to: [f32; 2]) -> u32 {
    ((to[0] - from[0]).hypot(to[1] - from[1]) * GAME_INCHES_PER_WM / 100.0).round() as u32
}

/// `BuildStatusText`'s case: `target`, the player's world-map point and
/// square, `blocked_point`, this map's fog squares (`None` before the bake)
/// and whether the map's probe is done.
pub fn status(
    target: Option<Target>,
    player: Option<[f32; 2]>,
    blocked: bool,
    map_fog: Option<u32>,
    complete: bool,
) -> CartoStatus {
    let Some(t) = target else {
        return if blocked {
            CartoStatus::NoGoal
        } else if map_fog == Some(0) {
            CartoStatus::NothingLeft
        } else if !complete {
            CartoStatus::Scanning
        } else {
            CartoStatus::NothingReachable
        };
    };
    let Some(p) = player else {
        return CartoStatus::Scanning;
    };
    let here = engine::square_at(p);
    match t {
        Target::Stand { cell, .. } if cell == here => return CartoStatus::Arrived,
        Target::Custom {
            goal: engine::Goal::Stand { cell, .. },
            ..
        } if cell == here => return CartoStatus::ArrivedPoint,
        _ => {}
    }
    let Some(goal) = t.goal_wm() else {
        return CartoStatus::NoGoal;
    };
    let (tenths, dir) = (tenths(p, goal), compass_dir(p, goal));
    match t {
        Target::Custom {
            goal: engine::Goal::Stand { .. },
            ..
        } => CartoStatus::StandPoint { tenths, dir },
        Target::Custom { goal: g, .. } => CartoStatus::Heading {
            tenths,
            dir,
            elsewhere: g == engine::Goal::Elsewhere,
        },
        Target::Stand { reveals, .. } => CartoStatus::Stand {
            tenths,
            dir,
            reveals: u32::try_from(reveals).unwrap_or(0),
            blocked,
        },
    }
}

/// The status row's text (`BuildStatusText`'s strings).
fn status_key(s: CartoStatus) -> eden_client::ui_strings::StringKey {
    use eden_client::eden_text::EdenText as T;
    use eden_client::ui_strings::StringKey;
    const DIRS: [T; 8] = [
        T::CartoDirE,
        T::CartoDirSe,
        T::CartoDirS,
        T::CartoDirSw,
        T::CartoDirW,
        T::CartoDirNw,
        T::CartoDirN,
        T::CartoDirNe,
    ];
    let plain = |text| StringKey::Eden { text, num: None };
    let args = |text, tenths: u32, dir: u8, n: u32, tail| StringKey::EdenArgs {
        text,
        nums: [
            tenths.checked_div(10).unwrap_or(0),
            tenths.checked_rem(10).unwrap_or(0),
            n,
        ],
        strs: [DIRS.get(usize::from(dir)).copied(), tail],
    };
    match s {
        CartoStatus::NoGoal => plain(T::CartoStatusNoGoal),
        CartoStatus::NothingLeft => plain(T::CartoStatusNothingLeft),
        CartoStatus::Scanning => plain(T::CartoStatusScanning),
        CartoStatus::NothingReachable => plain(T::CartoStatusNothingReachable),
        CartoStatus::ArrivedPoint => plain(T::CartoStatusArrivedPoint),
        CartoStatus::Arrived => plain(T::CartoStatusArrived),
        CartoStatus::StandPoint { tenths, dir } => {
            args(T::CartoStatusStandPoint, tenths, dir, 0, None)
        }
        CartoStatus::Heading {
            tenths,
            dir,
            elsewhere,
        } => args(
            T::CartoStatusHeading,
            tenths,
            dir,
            0,
            elsewhere.then_some(T::CartoStatusAnotherMap),
        ),
        CartoStatus::Stand {
            tenths,
            dir,
            reveals,
            blocked,
        } => args(
            if reveals == 1 {
                T::CartoStatusStandOne
            } else {
                T::CartoStatusStandMany
            },
            tenths,
            dir,
            reveals,
            blocked.then_some(T::CartoStatusBlocked),
        ),
    }
}

/// A Cartographer change from a map's context menu, applied at the next
/// frame (GWToolbox's `GameThread::Enqueue`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CartoAction {
    /// `SkipCurrentTarget(false)`: skip the suggestion on this map, or
    /// remove the target's custom point.
    Skip,
    /// `SkipCurrentTarget(true)`: decline the suggestion forever.
    Decline,
    /// `RemoveCustomPointNear`.
    RemoveNear {
        /// The click, world map.
        at: [f32; 2],
        /// The reach, world-map units.
        max: f32,
    },
    /// `AddCustomPoint`.
    Add([f32; 2]),
    /// `ClearCustomPoints`.
    Clear,
}

/// The menus' values, past the marker and quest entries' (`super::world`).
pub const MENU_CARTO_HEADER: u32 = 0x100;
/// See [`MENU_CARTO_HEADER`].
pub const MENU_CARTO_LEFT: u32 = 0x101;
/// See [`MENU_CARTO_HEADER`].
pub const MENU_CARTO_SKIP: u32 = 0x102;
/// See [`MENU_CARTO_HEADER`].
pub const MENU_CARTO_NEVER: u32 = 0x103;
/// See [`MENU_CARTO_HEADER`].
pub const MENU_CARTO_REMOVE: u32 = 0x104;
/// See [`MENU_CARTO_HEADER`].
pub const MENU_CARTO_ADD: u32 = 0x105;
/// See [`MENU_CARTO_HEADER`].
pub const MENU_CARTO_CLEAR: u32 = 0x106;
/// See [`MENU_CARTO_HEADER`].
pub const MENU_CARTO_STATUS: u32 = 0x107;
/// `ContextMenuItems`' reach for a point under the click: 12 pixels.
pub const MENU_NEAR_PX: f32 = 12.0;

/// `ContextMenuItems`' rows for a right click at `click` (world map), a
/// point within `near` counting as under it: the header, the status and
/// the squares left (greyed), then Skip / Never suggest on the suggestion
/// (Remove this fog point on any point while a fog point is the target),
/// else Remove fog point on a point, else Add fog point here; Clear all with
/// more than one point.
pub fn menu_entries(
    menu: &CartoMenu,
    click: [f32; 2],
    near: f32,
) -> Vec<(u32, eden_client::ui_strings::StringKey, bool)> {
    use eden_client::eden_text::EdenText as T;
    use eden_client::ui_strings::StringKey;
    let key = |text| StringKey::Eden { text, num: None };
    let num = |text, n| StringKey::Eden { text, num: Some(n) };
    let mut out = vec![
        (MENU_CARTO_HEADER, key(T::OptionsCartoHeader), false),
        (MENU_CARTO_STATUS, status_key(menu.status), false),
    ];
    if menu.map_fog > 0 {
        out.push((MENU_CARTO_LEFT, num(T::MapCartoLeft, menu.map_fog), false));
    }
    let within = |p: [f32; 2]| (p[0] - click[0]).hypot(p[1] - click[1]) <= near;
    let point_here = menu.points.iter().any(|&p| within(p));
    let custom = matches!(menu.target, Some(Target::Custom { .. }));
    let on_suggestion = matches!(menu.target,
        Some(Target::Stand { cell, .. }) if engine::square_at(click) == cell);
    // `target.custom && point_here >= 0`: on any point while a fog point is the
    // target, and the pick removes the target (`SkipTargetImpl`).
    if on_suggestion || (custom && point_here) {
        let skip = if custom {
            T::MapCartoRemoveThis
        } else {
            T::MapCartoSkip
        };
        out.push((MENU_CARTO_SKIP, key(skip), true));
        if !custom {
            out.push((MENU_CARTO_NEVER, key(T::MapCartoNever), true));
        }
    } else if point_here {
        out.push((MENU_CARTO_REMOVE, key(T::MapCartoRemove), true));
    } else {
        out.push((MENU_CARTO_ADD, key(T::MapCartoAdd), true));
    }
    if menu.points.len() > 1 {
        let n = u32::try_from(menu.points.len()).unwrap_or(u32::MAX);
        out.push((MENU_CARTO_CLEAR, num(T::MapCartoClear, n), true));
    }
    out
}

/// The action of a picked [`menu_entries`] row.
pub const fn menu_action(value: u32, click: [f32; 2], near: f32) -> Option<CartoAction> {
    match value {
        MENU_CARTO_SKIP => Some(CartoAction::Skip),
        MENU_CARTO_NEVER => Some(CartoAction::Decline),
        MENU_CARTO_REMOVE => Some(CartoAction::RemoveNear {
            at: click,
            max: near,
        }),
        MENU_CARTO_ADD => Some(CartoAction::Add(click)),
        MENU_CARTO_CLEAR => Some(CartoAction::Clear),
        _ => None,
    }
}

/// The corner alphas of a fog square (`BakeFogCell`): the explored share at
/// each corner (`ExploredAtCorner`), bilinear over 4 × 4, quantised to 15
/// steps, scaled to 255 (the quad's own alpha is `kFogMaxAlpha`).
fn fog_alphas(grid: &Cartography, (cx, cy): Square) -> Vec<u8> {
    let explored = |x: i32, y: i32| f32::from(u8::from(grid.explored(i64::from(x), i64::from(y))));
    let corner = |x: i32, y: i32| {
        (explored(x - 1, y - 1) + explored(x, y - 1) + explored(x - 1, y) + explored(x, y)) * 0.25
    };
    let (tl, tr) = (corner(cx, cy), corner(cx + 1, cy));
    let (bl, br) = (corner(cx, cy + 1), corner(cx + 1, cy + 1));
    let steps = FOG_STEPS as f32;
    let mut out = Vec::with_capacity(25);
    for j in 0..=FOG_STEPS {
        let v = j as f32 / steps;
        for i in 0..=FOG_STEPS {
            let u = i as f32 / steps;
            let e = (tl + (tr - tl) * u) * (1.0 - v) + (bl + (br - bl) * u) * v;
            let q = ((1.0 - e) * 15.0).round() / 15.0;
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "0..=255"
            )]
            out.push((q * 255.0).round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

/// the rectangle add's outline of `f` at `thickness`, inside it: top, bottom, then
/// the two sides between them.
fn edge(f: [f32; 4], thickness: f32) -> [[f32; 4]; 4] {
    let [x0, y0, x1, y1] = f;
    let t = thickness.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
    [
        [x0, y1 - t, x1, y1],
        [x0, y0, x1, y0 + t],
        [x0, y0 + t, x0 + t, y1 - t],
        [x1 - t, y0 + t, x1, y1 - t],
    ]
}

/// `DrawGrid`: the boundaries of squares `[x0, y0, x1, y1]` as 1-pixel lines
/// (`kGridColor`), none when a square is under 3 pixels on a side; a dot at
/// each square's centre (`kGridDotColor`) from 12 pixels. `px`: frame units
/// per screen pixel. `rect` projects a square; `push` takes a frame rect and
/// its alpha.
#[allow(clippy::many_single_char_names, reason = "corner names")]
fn grid_quads(
    [x0, y0, x1, y1]: [i32; 4],
    px: f32,
    rect: &dyn Fn(Square) -> Option<[f32; 4]>,
    push: &mut dyn FnMut([f32; 4], u8),
) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (Some(a), Some(b)) = (rect((x0, y0)), rect((x1 - 1, y1 - 1))) else {
        return;
    };
    let (step_x, step_y) = (a[2] - a[0], a[3] - a[1]);
    if step_x < GRID_MIN_STEP * px || step_y < GRID_MIN_STEP * px {
        return;
    }
    let (left, bottom) = (a[0].min(b[0]), a[1].min(b[1]));
    let (right, top) = (a[2].max(b[2]), a[3].max(b[3]));
    let half = 0.5 * px;
    for i in 0..=(x1 - x0) {
        let x = left + i as f32 * step_x;
        push([x - half, bottom, x + half, top], GRID_ALPHA);
    }
    for j in 0..=(y1 - y0) {
        let y = bottom + j as f32 * step_y;
        push([left, y - half, right, y + half], GRID_ALPHA);
    }
    if step_x < GRID_DOT_MIN_STEP * px || step_y < GRID_DOT_MIN_STEP * px {
        return;
    }
    let r = GRID_DOT_SIDE * 0.5 * px;
    for j in 0..(y1 - y0) {
        let y = bottom + (j as f32 + 0.5) * step_y;
        for i in 0..(x1 - x0) {
            let x = left + (i as f32 + 0.5) * step_x;
            push([x - r, y - r, x + r, y + r], GRID_DOT_ALPHA);
        }
    }
}

impl CartoDraw {
    /// The quads and sprites, through `project` (world map → frame, y up).
    pub fn quads(
        &self,
        project: &dyn Fn([f32; 2]) -> Option<[f32; 2]>,
    ) -> (Vec<MapQuad>, Vec<MapSprite>) {
        // Frame units per screen pixel.
        let px = if self.px_per_unit > 0.0 {
            self.px_per_unit.recip()
        } else {
            1.0
        };
        let rect = |(cx, cy): Square| {
            let a = project([cx as f32 * SQUARE, cy as f32 * SQUARE])?;
            let b = project([(cx + 1) as f32 * SQUARE, (cy + 1) as f32 * SQUARE])?;
            Some([
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[0].max(b[0]),
                a[1].max(b[1]),
            ])
        };
        let quad = |frame: [f32; 4], [r, g, b]: [u8; 3], a: u8, fog: Option<FogGrid>| MapQuad {
            texture: WHITE,
            frame,
            uv: [0.0, 0.0, 1.0, 1.0],
            colour: [r, g, b, a],
            fog,
            blend: Blend::Alpha,
        };
        let mut quads = Vec::new();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "135"
        )]
        let fog_alpha = FOG_MAX_ALPHA as u8;
        for (sq, alpha) in self.fog.iter() {
            if let Some(f) = rect(*sq) {
                let grid = FogGrid {
                    cells: [FOG_STEPS, FOG_STEPS],
                    alpha: alpha.clone(),
                };
                quads.push(quad(f, FOG, fog_alpha, Some(grid)));
            }
        }
        if let Some(g) = self.grid {
            grid_quads(g, px, &rect, &mut |f, a| {
                quads.push(quad(f, [255; 3], a, None));
            });
        }
        for &(sq, why) in self.uncoverable.iter() {
            let colour = if why == FogSkip::GlitchOnly {
                GLITCH_ONLY
            } else {
                UNCOVERABLE
            };
            if let Some(f) = rect(sq) {
                quads.push(quad(f, colour, 60, None));
            }
        }
        // `DrawStandCells`: shaded by strength, with an edge (`DrawCell`).
        for &(sq, strength) in &self.stand {
            if let Some(f) = rect(sq) {
                let alpha =
                    |base: i32, per: i32| u8::try_from(base + per * strength).unwrap_or(255);
                quads.push(quad(f, STAND, alpha(10, 6), None));
                for e in edge(f, px) {
                    quads.push(quad(e, STAND, alpha(60, 12), None));
                }
            }
        }
        if let Some(f) = self.player.and_then(rect) {
            quads.push(quad(f, CURRENT, 28, None));
        }
        if let Some(f) = self.target.and_then(rect) {
            quads.push(quad(f, TARGET, 110, None));
        }
        let sprites = self
            .points
            .iter()
            .filter_map(|&(wm, current)| {
                let at = project(wm)?;
                let [r, g, b] = POINT;
                Some(MapSprite {
                    texture: WHITE,
                    at,
                    side: POINT_RADIUS * std::f32::consts::SQRT_2 * if current { 1.4 } else { 1.0 },
                    angle: std::f32::consts::FRAC_PI_4,
                    uv: [0.0, 0.0, 1.0, 1.0],
                    colour: [r, g, b, 255],
                })
            })
            .collect();
        (quads, sprites)
    }
}

/// A change to the custom marker (`QuestModule::SetCustomQuestMarker(goal,
/// true)` / `ClearCustomQuestMarker`), world map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MarkerOut {
    /// Place it at the point and make it the active goal.
    Set([f32; 2]),
    /// Remove it.
    Clear,
}

/// GWToolbox's `set_quest_marker` bookkeeping (`marker_placed`,
/// `marker_point`, `marker_goal`): the marker the Cartographer placed. The
/// custom marker is shared, so one that is no longer at `goal` is not
/// touched.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarkerSync {
    placed: bool,
    /// The fog point it was placed for.
    point: [f32; 2],
    /// Where it was placed.
    goal: [f32; 2],
    /// The off-rect note was logged on this map (`warned_stand_off_rect`).
    warned: bool,
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

impl MarkerSync {
    /// `MarkerStillOurs`: the marker `now` is where it was placed.
    fn ours(&self, now: Option<[f32; 2]>) -> bool {
        now.is_some_and(|n| dist2(n, self.goal) < 1.0)
    }

    /// `ReleaseQuestMarker`.
    pub fn release(&mut self, now: Option<[f32; 2]>) -> Option<MarkerOut> {
        let ours = self.placed && self.ours(now);
        self.placed = false;
        ours.then_some(MarkerOut::Clear)
    }

    /// `SyncQuestMarker`: a custom target's goal gets the marker (`on`),
    /// unless it is a stand square outside the map's world-map rect `zone`
    /// (there the marker would turn into a travel marker); anything else
    /// releases it. The same point keeps its marker, moving with the goal
    /// only while it is still ours, so a marker cleared by hand stays
    /// cleared. `now`: the custom marker's point.
    pub fn sync(
        &mut self,
        on: bool,
        target: Option<Target>,
        zone: Rect4u,
        now: Option<[f32; 2]>,
    ) -> Vec<MarkerOut> {
        let mut out = Vec::new();
        let custom = target.filter(|_| on).and_then(|t| match t {
            Target::Custom { wm, goal } => Some((wm, goal, t.goal_wm()?)),
            Target::Stand { .. } => None,
        });
        let Some((wm, goal, g)) = custom else {
            out.extend(self.release(now));
            return out;
        };
        if matches!(goal, engine::Goal::Stand { .. }) && !routable(zone, g) {
            if !std::mem::replace(&mut self.warned, true) {
                tracing::debug!(
                    "cartographer: stand square outside this map's world-map rect; no marker"
                );
            }
            out.extend(self.release(now));
            return out;
        }
        if self.placed && dist2(self.point, wm) < 1.0 {
            if dist2(g, self.goal) < 1.0 || !self.ours(now) {
                return out;
            }
        } else {
            out.extend(self.release(now));
        }
        *self = Self {
            placed: true,
            point: wm,
            goal: g,
            warned: self.warned,
        };
        out.push(MarkerOut::Set(g));
        out
    }
}

/// `StandRoutable`: inside the map's world-map rect (`ImRect::Contains`);
/// any point when the rect is under a unit wide or high.
fn routable(z: Rect4u, [x, y]: [f32; 2]) -> bool {
    let [x0, y0, x1, y1] = [z.x0, z.y0, z.x1, z.y1].map(|v| v as f32);
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return true;
    }
    x >= x0 && y >= y0 && x < x1 && y < y1
}

/// The loaded map's part of the state.
#[derive(Debug)]
struct Loaded {
    /// Its file.
    file: u32,
    /// Its ground.
    ground: Arc<MapGround>,
    /// The stand cells, for the placement and reachable set they were
    /// built with.
    cells: Option<(Placement, BTreeMap<Square, StandCell>)>,
}

/// A stand in the target's square: which target, and since when.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Visit {
    /// The custom point stood for; `None`: a suggested square.
    point: Option<[f32; 2]>,
    /// The square.
    square: Square,
    /// When the player came into it.
    since: Instant,
}

/// The arrival clock of `CartographerWidget::Update`: `player` stands in
/// `target`'s square. After [`engine::CREDIT_WAIT`] with fog still to credit
/// there, the squares only the wide radius reaches go into `strict`; a
/// suggested square with none of them goes into `skipped`, and the target is
/// chosen again. Leaving the square or another target starts it anew.
fn judge(
    (visit, target): (&mut Option<Visit>, &mut Option<Target>),
    (strict, skipped): (&mut BTreeSet<Square>, &mut BTreeSet<Square>),
    (grid, rect, cells): (&Cartography, [i32; 4], &BTreeMap<Square, StandCell>),
    radius: i32,
    player: Square,
    now: Instant,
) {
    let Some((t, square)) = target.and_then(|t| Some((t, t.stand()?))) else {
        *visit = None;
        return;
    };
    if square != player {
        *visit = None;
        return;
    }
    let point = matches!(t, Target::Custom { .. }).then(|| t.wm());
    let held = visit.filter(|v| v.point == point && v.square == square);
    let since = held.map_or(now, |v| v.since);
    *visit = Some(Visit {
        point,
        square,
        since,
    });
    if now.saturating_duration_since(since) <= engine::CREDIT_WAIT {
        return;
    }
    let scope = MapScope {
        rect,
        cells,
        strict,
    };
    let suggested = point.is_none();
    if suggested && engine::score(grid, &scope, square, radius) <= 0 {
        return;
    }
    let failed = engine::uncredited(grid, &scope, &t, radius);
    *visit = None;
    if suggested {
        *target = None;
        if failed.is_empty() && radius > engine::REVEAL_RADIUS {
            skipped.insert(square);
        }
    }
    strict.extend(failed);
}

/// The Cartographer's session state.
#[derive(Debug, Default)]
pub struct CartoHost {
    /// Settings, points, declined squares.
    pub stored: Stored,
    /// The settings file, once the profile is known.
    path: Option<PathBuf>,
    /// Whether that file did not read: then not saved over.
    held: Held,
    /// The bake, once it arrived.
    masks: Option<Arc<Vec<ContinentMasks>>>,
    /// The bake thread's answer.
    baking: Option<Receiver<Vec<ContinentMasks>>>,
    /// The loaded map's ground.
    loaded: Option<Loaded>,
    /// The ground thread's answer.
    loading: Option<(u32, Receiver<Option<MapGround>>)>,
    /// The map file whose ground would not read: not read again each frame
    /// while it is drawn.
    ground_failed: Option<u32>,
    /// Squares skipped on this map.
    skipped: BTreeSet<Square>,
    /// Squares demoted to normal range on this map.
    strict: BTreeSet<Square>,
    /// The stand in the target's square ([`judge`]).
    visit: Option<Visit>,
    /// The current target.
    pub target: Option<Target>,
    /// This frame's drawing.
    pub draw: CartoDraw,
    /// The menus' picks since the last frame.
    pub actions: Vec<CartoAction>,
    /// The custom marker's point, world map, given each frame.
    pub marker_now: Option<[f32; 2]>,
    /// The marker changes for the host to apply.
    pub marker_out: Vec<MarkerOut>,
    /// The marker the Cartographer placed.
    marker: MarkerSync,
    /// `set_quest_marker` last frame (its `on_change` syncs).
    marker_setting: Option<bool>,
    /// The last fog under its inputs (the continent's took
    /// ~2 ms a frame with the world map open).
    fog_memo: Option<FogMemo>,
}

/// A fog and what it was built from.
#[derive(Debug)]
struct FogMemo {
    masks: Arc<Vec<ContinentMasks>>,
    /// `(grid generation, continent, glitch, range, map rect, radius)`.
    key: (u64, u32, bool, [i32; 4], [i32; 4], i32),
    fog: Arc<Vec<(Square, Vec<u8>)>>,
    uncoverable: Arc<Vec<(Square, FogSkip)>>,
    /// The coverable squares in the map's rect.
    left: u32,
}

impl CartoHost {
    /// Reads `<root>/cartographer.txt` (absent: the defaults).
    pub fn load(&mut self, root: &Path) {
        let path = root.join(FILE);
        self.stored = self
            .held
            .load(&path, MAX_FILE_BYTES, lenient(Stored::parse))
            .unwrap_or_default();
        self.path = Some(path);
    }

    /// Writes the settings file. Once a held file reads, its points and
    /// squares replace the ones of this session.
    pub fn save(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        match self
            .held
            .before_save(path, MAX_FILE_BYTES, lenient(Stored::parse))
        {
            Saved::Unreadable(_) => {}
            Saved::Loaded(on_disk) => {
                self.stored = Stored {
                    settings: self.stored.settings,
                    ..on_disk
                };
            }
            Saved::Absent => write(path, &self.stored.text()),
        }
    }

    /// Starts the continent bake on its own thread (the cache answers at
    /// once when it holds this archive's bake).
    pub fn start_bake(
        &mut self,
        source: bake::Source,
        zones: &[ZoneMapData],
        cache_dir: PathBuf,
        dat: &Path,
    ) {
        if self.baking.is_some() || self.masks.is_some() {
            return;
        }
        let zones = zones.to_vec();
        let Some(key) = bake::dat_key(dat) else {
            // The path only at DEBUG.
            tracing::warn!("cartographer: no Gw.dat key; no bake");
            tracing::debug!(dat = %dat.display(), "cartographer: the Gw.dat without a key");
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("cartographer-bake".into())
            .spawn(move || {
                let files: BTreeMap<u32, u32> =
                    eden_pathing::milepath::service::default_map_files()
                        .into_iter()
                        .map(|(m, f)| (m.0, f))
                        .collect();
                let (masks, took) = bake::load_or_bake(&cache_dir, key, || {
                    bake::bake_source(&zones, &files, source.as_ref())
                });
                if let Some(took) = took {
                    tracing::info!(?took, "cartographer: baked the continents");
                }
                let _ = tx.send(masks);
            });
        match spawned {
            Ok(_) => self.baking = Some(rx),
            Err(error) => tracing::warn!(%error, "cartographer: the bake thread would not start"),
        }
    }

    /// The drawn map's file: its ground is read on a thread when new.
    pub fn set_map_file(
        &mut self,
        file: Option<u32>,
        source: impl FnOnce() -> Option<bake::Source>,
    ) {
        let Some(file) = file.filter(|_| self.stored.settings.enabled) else {
            return;
        };
        if self.loaded.as_ref().is_some_and(|l| l.file == file)
            || self.loading.as_ref().is_some_and(|(f, _)| *f == file)
            || self.ground_failed == Some(file)
        {
            return;
        }
        let Some(source) = source() else {
            return;
        };
        // The client resets `warned_stand_off_rect` per map.
        self.marker.warned = false;
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("cartographer-ground".into())
            .spawn(move || {
                let _ = tx.send(bake::ground_of(source.as_ref(), file));
            });
        if spawned.is_ok() {
            self.loading = Some((file, rx));
        }
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.baking {
            match rx.try_recv() {
                Ok(m) => {
                    self.masks = Some(Arc::new(m));
                    self.baking = None;
                }
                Err(TryRecvError::Disconnected) => self.baking = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((file, rx)) = &self.loading {
            match rx.try_recv() {
                Ok(ground) => {
                    let file = *file;
                    self.loading = None;
                    if ground.is_none() {
                        self.ground_failed = Some(file);
                    }
                    self.skipped.clear();
                    self.strict.clear();
                    self.target = None;
                    self.loaded = ground.map(|g| Loaded {
                        file,
                        ground: Arc::new(g),
                        cells: None,
                    });
                }
                Err(TryRecvError::Disconnected) => {
                    self.ground_failed = self.loading.take().map(|(f, _)| f);
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// The menus' picks (GWToolbox's `SkipTargetImpl`,
    /// `RemoveCustomPointNear`, `AddCustomPointImpl`, `ClearCustomPoints`).
    fn apply(&mut self, actions: Vec<CartoAction>, grid: &Cartography) {
        let mut changed = false;
        for action in actions {
            match action {
                CartoAction::Skip | CartoAction::Decline => {
                    match self.target {
                        Some(Target::Custom { wm, .. }) => {
                            changed |= engine::remove_point_near(&mut self.stored.points, wm, 1.0);
                        }
                        Some(Target::Stand { cell, .. }) if action == CartoAction::Decline => {
                            changed |= self.stored.declined.insert(cell);
                        }
                        Some(Target::Stand { cell, .. }) => {
                            self.skipped.insert(cell);
                        }
                        None => continue,
                    }
                    self.target = None;
                }
                CartoAction::RemoveNear { at, max } => {
                    changed |= engine::remove_point_near(&mut self.stored.points, at, max);
                    self.drop_lost_custom_target();
                }
                CartoAction::Add(wm) => {
                    let p = engine::add_point(&mut self.stored.points, grid, wm);
                    changed = true;
                    // "Taking the target over now points the marker at the
                    // fog you asked about"; `choose` resolves its goal.
                    self.target = Some(Target::Custom {
                        wm: p.wm,
                        goal: engine::Goal::None,
                    });
                }
                CartoAction::Clear => {
                    changed |= !self.stored.points.is_empty();
                    self.stored.points.clear();
                    self.drop_lost_custom_target();
                }
            }
        }
        if changed {
            self.save();
        }
    }

    /// When GWToolbox runs `SyncQuestMarker`: `ClearTarget` (the target
    /// went away in the menu picks, `before` → `applied`, or in the choice),
    /// a custom target's refresh (`RefreshCustomTargetStand`, every update)
    /// and the setting's `on_change`. A suggested square leaves the marker
    /// alone.
    fn sync_marker(
        &mut self,
        before: Option<Target>,
        applied: Option<Target>,
        on: bool,
        zone: Rect4u,
    ) {
        let now = self.marker_now;
        let cleared =
            (before.is_some() && applied.is_none()) || (applied.is_some() && self.target.is_none());
        if cleared {
            self.marker_out.extend(self.marker.release(now));
        }
        let toggled = self.marker_setting.replace(on).is_some_and(|was| was != on);
        if toggled || matches!(self.target, Some(Target::Custom { .. })) {
            let out = self.marker.sync(on, self.target, zone, now);
            self.marker_out.extend(out);
        }
    }

    /// A custom target whose point is gone is dropped (`ClearTarget`).
    fn drop_lost_custom_target(&mut self) {
        if let Some(Target::Custom { wm, .. }) = self.target
            && !self
                .stored
                .points
                .iter()
                .any(|p| (p.wm[0] - wm[0]).hypot(p.wm[1] - wm[1]) < 1.0)
        {
            self.target = None;
        }
    }

    /// Sets the masks directly (shots and tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_masks(&mut self, masks: Vec<ContinentMasks>) {
        self.masks = Some(Arc::new(masks));
    }

    /// Sets the loaded map's ground directly (shots and tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ground(&mut self, file: u32, ground: MapGround) {
        self.loaded = Some(Loaded {
            file,
            ground: Arc::new(ground),
            cells: None,
        });
    }

    /// One frame: `zone` is the session's zone row, `game` its
    /// the map rect query, `player` the player's game position and plane;
    /// `world_map_open` widens the fog to the continent.
    #[allow(clippy::too_many_lines, reason = "one Cartographer frame, in order")]
    pub fn frame(
        &mut self,
        grid: Option<&Cartography>,
        zone: Option<&ZoneMapData>,
        game: Option<Rect4f>,
        player: Option<([f32; 2], u32)>,
        world_map_open: bool,
    ) {
        self.poll();
        let px_per_unit = self.draw.px_per_unit;
        self.draw = CartoDraw {
            px_per_unit,
            ..CartoDraw::default()
        };
        let actions = std::mem::take(&mut self.actions);
        let settings = self.stored.settings;
        if !settings.enabled {
            // `SetEnabled(false)`: `ReleaseQuestMarker`.
            self.target = None;
            self.marker_out.extend(self.marker.release(self.marker_now));
            return;
        }
        let (Some(grid), Some(zone), Some(game)) = (grid, zone, game) else {
            return;
        };
        let at = Placement {
            zone: bake::world_map_bounds(zone),
            game,
        };
        let player_wm = player.map(|(p, _)| at.to_world_map(p));
        if engine::prune_points(&mut self.stored.points, grid) > 0 {
            self.save();
        }
        let before = self.target;
        self.apply(actions, grid);
        let applied = self.target;
        let radius = settings.reveal_radius();
        let masks = self.masks.clone();
        let continent = masks
            .as_ref()
            .and_then(|m| m.iter().find(|c| c.continent == zone.world));
        // The fog: the map's rect, or the whole continent with the world map open.
        let map_rect = engine::map_squares(&at);
        self.draw.grid = settings.show_grid.then_some(map_rect);
        let mut map_fog = None;
        if let (Some(c), Some(masks)) = (continent, masks.as_ref()) {
            let range = if settings.whole_continent && world_map_open {
                ContinentView {
                    masks: c,
                    glitch: settings.gate_glitch,
                }
                .range()
            } else {
                map_rect
            };
            let key = (
                grid.generation(),
                c.continent,
                settings.gate_glitch,
                range,
                map_rect,
                radius,
            );
            if self
                .fog_memo
                .as_ref()
                .is_none_or(|m| m.key != key || !Arc::ptr_eq(&m.masks, masks))
            {
                let view = ContinentView {
                    masks: c,
                    glitch: settings.gate_glitch,
                };
                let Fog {
                    coverable,
                    uncoverable,
                } = engine::fog(grid, &view, range, radius);
                let [x0, y0, x1, y1] = map_rect;
                let left = coverable
                    .iter()
                    .filter(|&&(x, y)| (x0..x1).contains(&x) && (y0..y1).contains(&y))
                    .count();
                self.fog_memo = Some(FogMemo {
                    masks: Arc::clone(masks),
                    key,
                    fog: Arc::new(
                        coverable
                            .into_iter()
                            .map(|sq| (sq, fog_alphas(grid, sq)))
                            .collect(),
                    ),
                    uncoverable: Arc::new(uncoverable),
                    left: u32::try_from(left).unwrap_or(u32::MAX),
                });
            }
            if let Some(m) = &self.fog_memo {
                map_fog = Some(m.left);
                // `show_fog`.
                if settings.show_fog {
                    self.draw.fog = Arc::clone(&m.fog);
                }
                if settings.show_uncoverable {
                    self.draw.uncoverable = Arc::clone(&m.uncoverable);
                }
            }
        }
        self.draw.player = player_wm.map(engine::square_at);
        // The loaded map's stand cells, once per map (the walk from the
        // player's trapezoid, the map's gates blocking).
        if let Some(l) = self.loaded.as_mut()
            && l.cells.as_ref().is_none_or(|(p, _)| *p != at)
            && let Some((pos, plane)) = player
        {
            let path = &l.ground.path;
            // The given plane, else the first that holds the point.
            let seeds: Vec<TrapId> = eden_pathing::find_trapezoid(path, pos[0], pos[1], plane)
                .or_else(|| {
                    (0..)
                        .map_while(|p| path.plane(p).map(|_| p))
                        .find_map(|p| eden_pathing::find_trapezoid(path, pos[0], pos[1], p))
                })
                .into_iter()
                .collect();
            if !seeds.is_empty() {
                // Not the gate the player stands in: at zone-in it stands on
                // the arrival gate, which would block every first step.
                let gates = bake::gates_outside(&l.ground.gates, [pos[0], pos[1]]);
                let live: HashSet<TrapId> = bake::reachable(path, &seeds, &gates);
                l.cells = Some((at, engine::stand_cells(path, &live, &at, map_rect)));
            }
        }
        let empty = BTreeMap::new();
        let cells = self
            .loaded
            .as_ref()
            .and_then(|l| l.cells.as_ref())
            .map_or(&empty, |(_, c)| c);
        let mut blocked = false;
        if let Some(player_wm) = player_wm {
            judge(
                (&mut self.visit, &mut self.target),
                (&mut self.strict, &mut self.skipped),
                (grid, map_rect, cells),
                radius,
                engine::square_at(player_wm),
                Instant::now(),
            );
            let choice = Choice {
                grid,
                scope: MapScope {
                    rect: map_rect,
                    cells,
                    strict: &self.strict,
                },
                at: &at,
                player: player_wm,
                radius,
                points: &self.stored.points,
                declined: &self.stored.declined,
                skipped: &self.skipped,
            };
            self.target = engine::choose(&choice, self.target);
            // `blocked_point`, a fog point nothing reachable
            // on this map credits (`ResolveGoal == None`).
            blocked = self.stored.points.iter().any(|p| {
                engine::resolve_goal(grid, &choice.scope, &at, p.wm, player_wm, radius)
                    == engine::Goal::None
            });
        }
        self.draw.target = self.target.and_then(|t| t.stand());
        // `DrawStandCells`: every reachable square that credits fog, but the
        // declined ones and the suggestion (drawn on top).
        if settings.show_stand_cells {
            let scope = MapScope {
                rect: map_rect,
                cells,
                strict: &self.strict,
            };
            let suggested = match self.target {
                Some(Target::Stand { cell, .. }) => Some(cell),
                _ => None,
            };
            self.draw.stand = cells
                .iter()
                .filter(|&(cell, sc)| {
                    sc.reachable && !self.stored.declined.contains(cell) && suggested != Some(*cell)
                })
                .filter_map(|(&cell, _)| {
                    let n = engine::score(grid, &scope, cell, radius);
                    (n > 0).then_some((cell, n.min(9)))
                })
                .collect();
        }
        self.sync_marker(before, applied, settings.set_quest_marker, at.zone);
        let current = match self.target {
            Some(Target::Custom { wm, .. }) => Some(wm),
            _ => None,
        };
        self.draw.points = self
            .stored
            .points
            .iter()
            .map(|p| {
                let near = |c: [f32; 2]| (c[0] - p.wm[0]).hypot(c[1] - p.wm[1]) < 1.0;
                (p.wm, current.is_some_and(near))
            })
            .collect();
        // `probe->complete`: the bake and this map's stand squares are in.
        let complete = continent.is_some()
            && self
                .loaded
                .as_ref()
                .is_some_and(|l| l.cells.as_ref().is_some_and(|(p, _)| *p == at));
        self.draw.menu = Some(CartoMenu {
            target: self.target,
            points: self.stored.points.iter().map(|p| p.wm).collect(),
            map_fog: map_fog.unwrap_or(0),
            status: status(self.target, player_wm, blocked, map_fog, complete),
        });
    }
}

#[cfg(test)]
mod tests;
