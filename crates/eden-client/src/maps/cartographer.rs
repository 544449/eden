//! The Cartographer: GWToolbox's
//! `CartographerWidget` on Eden's data. It suggests the unexplored
//! world-map squares that can still give Cartographer credit, and where to
//! stand to credit them. It also keeps the player's custom points.
//! The data comes from the continent bake ([`crate::maps::cartography::bake`]), the
//! fog grid ([`crate::maps::cartography::Cartography`]) and the loaded map's navmesh.
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | A fog square is drawn when it is in the grid, unexplored and creditable (the bake's `creditable`, or `creditable_glitched` with the glitch setting), and is not one of the two never-crediting squares | `CartographerWidget.cpp` `RebuildFog`, `FogCellCoverable`, `kNeverCredits` | port |
//! | An uncoverable square's reason: never credits; glitch only; past the map boundary (standable ground in reach); unreachable (any ground in reach); else no ground | `WhyNotCoverable` | port |
//! | A stand square of the loaded map: a navmesh trapezoid touches it (`navmesh`); a **reachable** one does (`reachable`), with its footing (the clipped overlap's centroid, else an edge point) | `EnsureNavCells`, `FootingInCell`, `Pathing.cpp` `TrapezoidOverlapsBox` | port |
//! | A stand square's score: the unexplored squares within the reveal radius (1, or 3 with Bird's Eye) that it can credit: within 1, inside the map's rect + 1; farther, inside the map's rect, not demoted, and with navmesh ground around | `ScoreStandCell`, `CellCreditableFrom`, `CellQualifies` | port |
//! | The target: the nearest custom point that resolves to a goal, else the stand square with the best `reveals / (distance in squares + 2)`, skipping declined and skipped squares; the current target stays unless it became ineligible or a candidate is nearer than 0.7 × its distance² | `CartographerWidget::Update` | port |
//! | Standing [`CREDIT_WAIT`] in the target's square without its credit: the fog squares past the normal radius it was scored on are demoted (`strict`); with none left the square is skipped on this map; a custom point is demoted itself when its stand square is past the normal radius | `CartographerWidget::Update` | port |
//! | A custom point snaps to its square's centre and replaces a point on the same square; it remembers whether it was placed on fog, and a fog point is removed once its square is explored | `AddCustomPointImpl`, `PruneUncoveredPoints` | port |
//! | The points' text `x:y:f` (one decimal, `f` 1 for fog), comma-joined; declined squares `cx:cy` | `SerializePoints`, `ParsePoints`, `SerializeDeclined`, `ParseDeclined` | port (GWToolbox's format) |
//! | `show_stand_cells` (on): every reachable square that credits fog but the declined ones and the suggestion, shaded by `min(score, 9)`; `show_grid` (off): the map rect's square boundaries, hidden under 3 px a square, centre dots from 12 px | `DrawStandCells`, `DrawGrid` | port (eden-cli `maps_hud::carto`) |
//! | `set_quest_marker` (on): a custom target's goal gets the custom marker (made active); the same point keeps it, following a moved goal only while it is still ours; a stand square off the map's world-map rect, a suggestion, the target cleared, the setting or the widget off release it, never touching a marker that moved | `SyncQuestMarker`, `ReleaseQuestMarker`, `MarkerStillOurs` | port (eden-cli `maps_hud::carto`) |
//! | Squares are the fog grid's: `⌊wm / 32⌋` on both axes | [`crate::maps::cartography::bake`] module docs | Eden (GWToolbox's rows are `⌈y/32⌉ − 1` in its shifted frame) |
//!
//! Source: transcribed from GWToolbox `GWToolboxdll/Widgets/CartographerWidget.cpp` and
//! `CartographerInternal.h` (`upstream/dev`).

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "square indices from finite world-map floats, rings of radius ≤ 3"
)]

use std::collections::{BTreeMap, BTreeSet, HashSet};

use eden_assets::map::Trapezoid;
use eden_pathing::{PathMap, TrapId};

use crate::maps::cartography::Cartography;
use crate::maps::cartography::bake::{ContinentMasks, Mask, Placement, SQUARE, Square};

/// The normal reveal radius (`kRevealRadius`).
pub const REVEAL_RADIUS: i32 = 1;
/// The reveal radius with a Bird's Eye Compass (`kRevealRadiusBec`).
pub const REVEAL_RADIUS_BEC: i32 = 3;
/// The hysteresis: a candidate replaces the target when its distance² is
/// under this share of the target's.
pub const HYSTERESIS: f32 = 0.7;
/// How long a stand in the target's square may take to credit.
pub const CREDIT_WAIT: std::time::Duration = std::time::Duration::from_secs(15);
/// The squares that never credit (`kNeverCredits`: the undercity stopped
/// counting), `(continent, cx, cy)`.
pub const NEVER_CREDITS: [(u32, i32, i32); 2] = [(2, 104, 42), (2, 105, 42)];

/// The settings (`DrawSettingsInternal`, `DrawWorldMapOptions`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each field is one GWToolbox checkbox"
)]
pub struct Settings {
    /// The widget is on.
    pub enabled: bool,
    /// Draw the fog over the whole continent while the world map is open
    /// (`show_whole_continent`, on), else the current map's rect.
    pub whole_continent: bool,
    /// Count squares only a gate glitch reaches (`allow_gate_glitch`, off).
    pub gate_glitch: bool,
    /// Mark the fog nothing can credit (`show_uncoverable`, on).
    pub show_uncoverable: bool,
    /// Mark explored squares no ground explains (`show_unexpected`, off).
    pub show_unexpected: bool,
    /// A Bird's Eye Compass is equipped: the reveal radius is 3.
    pub birds_eye: bool,
    /// Draw the remaining fog (`show_fog`, on).
    pub show_fog: bool,
    /// Draw the squares worth standing in (`show_stand_cells`, on).
    pub show_stand_cells: bool,
    /// Draw the 32 × 32 square boundaries (`show_grid`, off).
    pub show_grid: bool,
    /// Put the custom marker on a fog point's stand square
    /// (`set_quest_marker`, on).
    pub set_quest_marker: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            whole_continent: true,
            gate_glitch: false,
            show_uncoverable: true,
            show_unexpected: false,
            birds_eye: false,
            show_fog: true,
            show_stand_cells: true,
            show_grid: false,
            set_quest_marker: true,
        }
    }
}

impl Settings {
    /// The settings out of the Options prefs (`EdenPref::Carto*`,
    /// GWToolbox's keys and defaults).
    #[must_use]
    pub fn from_prefs(get: impl Fn(crate::options::EdenPref) -> u32) -> Self {
        use crate::options::EdenPref as P;
        let on = |p| get(p) != 0;
        Self {
            enabled: on(P::CartoEnabled),
            whole_continent: on(P::CartoWholeContinent),
            gate_glitch: on(P::CartoGateGlitch),
            show_uncoverable: on(P::CartoShowUncoverable),
            show_unexpected: on(P::CartoShowUnexpected),
            birds_eye: on(P::CartoBirdsEye),
            show_fog: on(P::CartoShowFog),
            show_stand_cells: on(P::CartoShowStandCells),
            show_grid: on(P::CartoShowGrid),
            set_quest_marker: on(P::CartoSetQuestMarker),
        }
    }

    /// `RevealRadius`.
    #[must_use]
    pub const fn reveal_radius(&self) -> i32 {
        if self.birds_eye {
            REVEAL_RADIUS_BEC
        } else {
            REVEAL_RADIUS
        }
    }
}

/// The square holding world-map point `wm`.
#[must_use]
pub fn square_at(wm: [f32; 2]) -> Square {
    (
        (wm[0] / SQUARE).floor() as i32,
        (wm[1] / SQUARE).floor() as i32,
    )
}

/// A square's centre (`CreditCellCenterWorldMap`).
#[must_use]
pub fn square_centre((cx, cy): Square) -> [f32; 2] {
    [
        cx as f32 * SQUARE + SQUARE * 0.5,
        cy as f32 * SQUARE + SQUARE * 0.5,
    ]
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

/// The squares of a Chebyshev ring of radius `r` around `c`, with their
/// offsets (`ForEachInRing`'s order: rows, then columns).
fn ring((cx, cy): Square, r: i32) -> impl Iterator<Item = (Square, i32, i32)> {
    (-r..=r).flat_map(move |dy| (-r..=r).map(move |dx| ((cx + dx, cy + dy), dx, dy)))
}

/// Whether the fog grid holds `sq` and it is unexplored.
fn foggy(grid: &Cartography, (cx, cy): Square) -> bool {
    let [w, h] = grid.dims();
    cx >= 0
        && cy >= 0
        && i64::from(cx) < i64::from(w)
        && i64::from(cy) < i64::from(h)
        && !grid.explored(i64::from(cx), i64::from(cy))
}

/// One custom point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CustomPoint {
    /// World-map position (a square's centre).
    pub wm: [f32; 2],
    /// Placed on fog: removed once its square is explored.
    pub was_fog: bool,
}

/// `SerializePoints`.
#[must_use]
pub fn serialize_points(points: &[CustomPoint]) -> String {
    points
        .iter()
        .map(|p| format!("{:.1}:{:.1}:{}", p.wm[0], p.wm[1], u8::from(p.was_fog)))
        .collect::<Vec<_>>()
        .join(",")
}

/// `ParsePoints`: a token without the flag was placed on fog; a malformed
/// token is skipped.
#[must_use]
pub fn parse_points(text: &str) -> Vec<CustomPoint> {
    text.split(',')
        .filter_map(|tok| {
            let mut f = tok.trim().split(':');
            let x = f.next()?.parse::<f32>().ok()?;
            let y = f.next()?.parse::<f32>().ok()?;
            let was_fog = f
                .next()
                .and_then(|v| v.parse::<i32>().ok())
                .is_none_or(|v| v != 0);
            (x.is_finite() && y.is_finite()).then_some(CustomPoint {
                wm: [x, y],
                was_fog,
            })
        })
        .collect()
}

/// `SerializeDeclined`.
#[must_use]
pub fn serialize_declined(declined: &BTreeSet<Square>) -> String {
    declined
        .iter()
        .map(|(x, y)| format!("{x}:{y}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// `ParseDeclined`.
#[must_use]
pub fn parse_declined(text: &str) -> BTreeSet<Square> {
    text.split(',')
        .filter_map(|tok| {
            let (x, y) = tok.trim().split_once(':')?;
            Some((x.parse().ok()?, y.parse().ok()?))
        })
        .collect()
}

/// `AddCustomPointImpl`: snaps `wm` to its square's centre, replaces a
/// point on the same square, and returns the new point.
pub fn add_point(points: &mut Vec<CustomPoint>, grid: &Cartography, wm: [f32; 2]) -> CustomPoint {
    let sq = square_at(wm);
    let p = CustomPoint {
        wm: square_centre(sq),
        was_fog: foggy(grid, sq),
    };
    points.retain(|q| square_at(q.wm) != sq);
    points.push(p);
    p
}

/// `FindCustomPointNear` + `RemoveCustomPointAt`: removes the point nearest
/// `wm` within `max_dist`; whether one was removed.
pub fn remove_point_near(points: &mut Vec<CustomPoint>, wm: [f32; 2], max_dist: f32) -> bool {
    let best = points
        .iter()
        .enumerate()
        .map(|(i, p)| (i, dist2(p.wm, wm)))
        .filter(|&(_, d)| d <= max_dist * max_dist)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((i, _)) = best {
        points.remove(i);
    }
    best.is_some()
}

/// `PruneUncoveredPoints`: drops the fog points whose square is explored;
/// how many.
pub fn prune_points(points: &mut Vec<CustomPoint>, grid: &Cartography) -> usize {
    let before = points.len();
    points.retain(|p| {
        !(p.was_fog && !foggy(grid, square_at(p.wm)) && in_grid(grid, square_at(p.wm)))
    });
    before - points.len()
}

fn in_grid(grid: &Cartography, (cx, cy): Square) -> bool {
    let [w, h] = grid.dims();
    cx >= 0 && cy >= 0 && i64::from(cx) < i64::from(w) && i64::from(cy) < i64::from(h)
}

/// Why a fog square nothing can credit is so (`FogSkip`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FogSkip {
    /// Standable ground in reach, clipped by its map's rect.
    PastMapBoundary,
    /// No ground in reach at all.
    NoGroundInRange,
    /// Only a gate glitch reaches it.
    GlitchOnly,
    /// Ground in reach, none of it walkable from an entrance.
    Unreachable,
    /// One of [`NEVER_CREDITS`].
    NeverCredits,
}

/// A continent's masks as the overlay reads them (`ContinentMask`).
#[derive(Clone, Copy, Debug)]
pub struct ContinentView<'a> {
    /// The masks.
    pub masks: &'a ContinentMasks,
    /// The glitch setting.
    pub glitch: bool,
}

impl ContinentView<'_> {
    fn credit(&self) -> &Mask {
        if self.glitch {
            &self.masks.creditable_glitched
        } else {
            &self.masks.creditable
        }
    }

    fn raw(&self) -> &Mask {
        if self.glitch {
            &self.masks.standable_glitched
        } else {
            &self.masks.standable
        }
    }

    fn never_credits(&self, (cx, cy): Square) -> bool {
        NEVER_CREDITS.contains(&(self.masks.continent, cx, cy))
    }

    /// `FogCellCoverable`.
    #[must_use]
    pub fn coverable(&self, sq: Square) -> bool {
        !self.never_credits(sq) && self.credit().get(sq)
    }

    /// `WhyNotCoverable` at reveal radius `r`.
    #[must_use]
    pub fn why_not(&self, sq: Square, r: i32) -> FogSkip {
        if self.never_credits(sq) {
            return FogSkip::NeverCredits;
        }
        if !self.credit().get(sq) && self.masks.creditable_glitched.get(sq) {
            return FogSkip::GlitchOnly;
        }
        if ring(sq, r).any(|(n, ..)| self.raw().get(n)) {
            return FogSkip::PastMapBoundary;
        }
        if ring(sq, r).any(|(n, ..)| self.masks.standable_any.get(n)) {
            return FogSkip::Unreachable;
        }
        FogSkip::NoGroundInRange
    }

    /// The continent's square range `[x0, x1) × [y0, y1)` (the credit mask's).
    #[must_use]
    pub fn range(&self) -> [i32; 4] {
        let m = self.credit();
        [m.x0, m.y0, m.x0 + m.width, m.y0 + m.height]
    }
}

/// The fog to draw (`RebuildFog`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fog {
    /// Unexplored squares something can credit.
    pub coverable: Vec<Square>,
    /// Unexplored squares nothing can, with why (no-ground squares left out).
    pub uncoverable: Vec<(Square, FogSkip)>,
}

/// `RebuildFog` over the squares `[x0, x1) × [y0, y1)`.
#[must_use]
pub fn fog(grid: &Cartography, view: &ContinentView<'_>, range: [i32; 4], r: i32) -> Fog {
    let [x0, y0, x1, y1] = range;
    let mut out = Fog::default();
    for cy in y0..y1 {
        for cx in x0..x1 {
            let sq = (cx, cy);
            if !foggy(grid, sq) {
                continue;
            }
            if view.coverable(sq) {
                out.coverable.push(sq);
            } else {
                let why = view.why_not(sq, r);
                if why != FogSkip::NoGroundInRange {
                    out.uncoverable.push((sq, why));
                }
            }
        }
    }
    out
}

/// A map's rect in squares, `[x0, y0, x1, y1)` (`EnsureMapRect`).
#[must_use]
pub fn map_squares(at: &Placement) -> [i32; 4] {
    let z = at.zone;
    let lo = |v: u32| (v as f32 / SQUARE).floor() as i32;
    let hi = |v: u32| (v as f32 / SQUARE).ceil() as i32;
    [lo(z.x0), lo(z.y0), hi(z.x1), hi(z.y1)]
}

/// One square of the loaded map (`StandCell`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StandCell {
    /// A reachable trapezoid touches it: the player can be sent there.
    pub reachable: bool,
    /// Any trapezoid touches it.
    pub navmesh: bool,
    /// Where to stand, game units.
    pub pos: [f32; 2],
    /// The unexplored squares it would credit ([`score`]).
    pub reveals: i32,
}

/// The clipped overlap of `t` and a box: its centroid, else an edge point
/// below the box's max (`TrapezoidOverlapsBox`'s `out_point`).
#[must_use]
pub fn footing(t: &Trapezoid, min: [f32; 2], max: [f32; 2]) -> Option<[f32; 2]> {
    if t.x_top_left.min(t.x_bottom_left) > max[0]
        || t.x_top_right.max(t.x_bottom_right) < min[0]
        || t.y_bottom > max[1]
        || t.y_top < min[1]
    {
        return None;
    }
    let mut poly = vec![
        [t.x_top_left, t.y_top],
        [t.x_top_right, t.y_top],
        [t.x_bottom_right, t.y_bottom],
        [t.x_bottom_left, t.y_bottom],
    ];
    for (on_y, limit, above) in [
        (false, min[0], true),
        (false, max[0], false),
        (true, min[1], true),
        (true, max[1], false),
    ] {
        let coord = |p: [f32; 2]| if on_y { p[1] } else { p[0] };
        let inside = |p: [f32; 2]| {
            if above {
                coord(p) >= limit
            } else {
                coord(p) <= limit
            }
        };
        let mut out = Vec::with_capacity(poly.len() + 1);
        for (i, &a) in poly.iter().enumerate() {
            let b = poly.get((i + 1) % poly.len()).copied().unwrap_or(a);
            if inside(a) {
                out.push(a);
            }
            if inside(a) != inside(b) {
                let da = coord(a) - limit;
                let k = da / (da - (coord(b) - limit));
                out.push([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]);
            }
        }
        poly = out;
    }
    let edge = || {
        poly.iter().enumerate().find_map(|(i, &a)| {
            let b = poly.get((i + 1) % poly.len()).copied().unwrap_or(a);
            let mid = [f32::midpoint(a[0], b[0]), f32::midpoint(a[1], b[1])];
            if a[0] < max[0] && a[1] < max[1] {
                Some(a)
            } else {
                (mid[0] < max[0] && mid[1] < max[1]).then_some(mid)
            }
        })
    };
    if poly.len() < 3 {
        return edge();
    }
    let (mut area2, mut c) = (0.0_f32, [0.0_f32; 2]);
    for (i, &a) in poly.iter().enumerate() {
        let b = poly.get((i + 1) % poly.len()).copied().unwrap_or(a);
        let cross = a[0] * b[1] - b[0] * a[1];
        area2 += cross;
        c[0] += (a[0] + b[0]) * cross;
        c[1] += (a[1] + b[1]) * cross;
    }
    if area2.abs() < 1e-3 {
        return edge();
    }
    Some([c[0] / (3.0 * area2), c[1] / (3.0 * area2)])
}

/// `EnsureNavCells`: the loaded map's squares within `range`
/// (`[x0, y0, x1, y1)`), from its navmesh and the `reachable` trapezoids.
#[must_use]
pub fn stand_cells<S: std::hash::BuildHasher>(
    path: &PathMap,
    reachable: &HashSet<TrapId, S>,
    at: &Placement,
    range: [i32; 4],
) -> BTreeMap<Square, StandCell> {
    let [rx0, ry0, rx1, ry1] = range;
    let mut out: BTreeMap<Square, StandCell> = BTreeMap::new();
    let ids = (0..)
        .map_while(|p| path.plane(p).map(|plane| (p, plane.trapezoids.len())))
        .flat_map(|(p, n)| (0..n).filter_map(move |i| path.trap_id(p, u32::try_from(i).ok()?)));
    for id in ids {
        let Some((_, t)) = path.trapezoid(id) else {
            continue;
        };
        let live = reachable.contains(&id);
        let a = at.to_world_map([t.x_top_left.min(t.x_bottom_left), t.y_bottom]);
        let b = at.to_world_map([t.x_top_right.max(t.x_bottom_right), t.y_top]);
        let lo = |v: f32| (v / SQUARE).ceil() as i32 - 1;
        let hi = |v: f32| (v / SQUARE).floor() as i32;
        for cy in lo(a[1].min(b[1])).max(ry0)..=hi(a[1].max(b[1])).min(ry1 - 1) {
            for cx in lo(a[0].min(b[0])).max(rx0)..=hi(a[0].max(b[0])).min(rx1 - 1) {
                let cell = out.entry((cx, cy)).or_default();
                if cell.navmesh && (!live || cell.reachable) {
                    continue;
                }
                let ca = at.to_game([cx as f32 * SQUARE, cy as f32 * SQUARE]);
                let cb = at.to_game([(cx + 1) as f32 * SQUARE, (cy + 1) as f32 * SQUARE]);
                let min = [ca[0].min(cb[0]), ca[1].min(cb[1])];
                let max = [ca[0].max(cb[0]), ca[1].max(cb[1])];
                let Some(foot) = footing(t, min, max) else {
                    continue;
                };
                cell.navmesh = true;
                if live {
                    cell.reachable = true;
                    cell.pos = foot;
                }
            }
        }
    }
    out.retain(|_, c| c.navmesh);
    out
}

/// What [`score`] and the target choice need of the loaded map.
#[derive(Clone, Copy, Debug)]
pub struct MapScope<'a> {
    /// The map's rect in squares ([`map_squares`]).
    pub rect: [i32; 4],
    /// Its stand cells.
    pub cells: &'a BTreeMap<Square, StandCell>,
    /// Squares a wide visit failed to credit (`probe->strict`).
    pub strict: &'a BTreeSet<Square>,
}

impl MapScope<'_> {
    fn in_rect(&self, (cx, cy): Square, slack: i32) -> bool {
        let [x0, y0, x1, y1] = self.rect;
        cx >= x0 - slack && cx < x1 + slack && cy >= y0 - slack && cy < y1 + slack
    }

    /// `CellCreditableFrom(dx, dy, f)`.
    #[must_use]
    pub fn creditable_from(&self, dx: i32, dy: i32, f: Square) -> bool {
        if dx.abs() <= REVEAL_RADIUS && dy.abs() <= REVEAL_RADIUS {
            return self.in_rect(f, crate::maps::cartography::bake::BOUNDARY_SLACK);
        }
        self.in_rect(f, 0)
            && !self.strict.contains(&f)
            && ring(f, 1).any(|(n, ..)| self.cells.get(&n).is_some_and(|c| c.navmesh))
    }
}

/// `ScoreStandCell`: the unexplored squares within `r` of `cell` it can
/// credit; 0 for an unreachable square.
#[must_use]
pub fn score(grid: &Cartography, scope: &MapScope<'_>, cell: Square, r: i32) -> i32 {
    if !scope.cells.get(&cell).is_some_and(|c| c.reachable) {
        return 0;
    }
    let n = ring(cell, r)
        .filter(|&(f, dx, dy)| foggy(grid, f) && scope.creditable_from(dx, dy, f))
        .count();
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The fog squares farther than the normal radius that a stand in `target`'s
/// square should have credited within `r`: a stand of [`CREDIT_WAIT`] that did
/// not demotes them ([`MapScope::strict`]).
#[must_use]
pub fn uncredited(
    grid: &Cartography,
    scope: &MapScope<'_>,
    target: &Target,
    r: i32,
) -> Vec<Square> {
    let wide = |dx: i32, dy: i32| dx.abs().max(dy.abs()) > REVEAL_RADIUS;
    match *target {
        Target::Stand { cell, .. } => ring(cell, r)
            .filter(|&(f, dx, dy)| {
                wide(dx, dy) && foggy(grid, f) && scope.creditable_from(dx, dy, f)
            })
            .map(|(f, ..)| f)
            .collect(),
        Target::Custom {
            wm,
            goal: Goal::Stand { cell, .. },
        } => {
            let f = square_at(wm);
            let far = wide(cell.0 - f.0, cell.1 - f.1);
            far.then_some(f).into_iter().collect()
        }
        Target::Custom { .. } => Vec::new(),
    }
}

/// What the player is sent to (`Target`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// A custom point: its position and where to go for it.
    Custom {
        /// The point.
        wm: [f32; 2],
        /// The goal.
        goal: Goal,
    },
    /// A stand square and the footing to walk to (world map).
    Stand {
        /// The square.
        cell: Square,
        /// The footing, world map.
        wm: [f32; 2],
        /// The squares it credits.
        reveals: i32,
    },
}

impl Target {
    /// Where the player is being sent (`TargetGoal`), world map; `None`
    /// when nothing reachable credits it.
    #[must_use]
    pub fn goal_wm(&self) -> Option<[f32; 2]> {
        match *self {
            Self::Stand { wm, .. } => Some(wm),
            Self::Custom { wm, goal } => match goal {
                Goal::Stand { wm: s, .. } => Some(s),
                Goal::Waypoint | Goal::Elsewhere => Some(wm),
                Goal::None => None,
            },
        }
    }

    /// The square to stand in, if it sends the player to one.
    #[must_use]
    pub const fn stand(&self) -> Option<Square> {
        match *self {
            Self::Stand { cell, .. }
            | Self::Custom {
                goal: Goal::Stand { cell, .. },
                ..
            } => Some(cell),
            Self::Custom { .. } => None,
        }
    }

    /// The target's own point: the custom point, or the footing.
    #[must_use]
    pub const fn wm(&self) -> [f32; 2] {
        match *self {
            Self::Stand { wm, .. } | Self::Custom { wm, .. } => wm,
        }
    }
}

/// A custom point's goal (`GoalKind`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// Nothing reachable on this map credits it.
    None,
    /// Off this map: travel toward the point.
    Elsewhere,
    /// Already explored: walk to the point itself.
    Waypoint,
    /// Stand at `wm` (square `cell`).
    Stand {
        /// The stand square.
        cell: Square,
        /// Its footing, world map.
        wm: [f32; 2],
    },
}

/// `ResolveGoal` + `ResolveStandWorldPos`: the reachable stand square
/// nearest `from` within the normal reveal ring of the point's square
/// (then the Bird's Eye ring when it qualifies).
#[must_use]
pub fn resolve_goal(
    grid: &Cartography,
    scope: &MapScope<'_>,
    at: &Placement,
    point: [f32; 2],
    from: [f32; 2],
    r: i32,
) -> Goal {
    let f = square_at(point);
    if !foggy(grid, f) && in_grid(grid, f) {
        return Goal::Waypoint;
    }
    let try_ring = |covered: i32, radius: i32| {
        ring(f, radius)
            .filter(|&(_, dx, dy)| dx.abs().max(dy.abs()) > covered)
            .filter_map(|(n, ..)| {
                let c = scope.cells.get(&n).filter(|c| c.reachable)?;
                let wm = at.to_world_map(c.pos);
                Some((n, wm, dist2(wm, from)))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
    };
    let qualifies = scope.in_rect(f, 0) && !scope.strict.contains(&f);
    let found = try_ring(-1, REVEAL_RADIUS).or_else(|| {
        (r > REVEAL_RADIUS && qualifies)
            .then(|| try_ring(REVEAL_RADIUS, r))
            .flatten()
    });
    if let Some((cell, wm, _)) = found {
        return Goal::Stand { cell, wm };
    }
    if scope.in_rect(f, 0) {
        Goal::None
    } else {
        Goal::Elsewhere
    }
}

/// The inputs of [`choose`].
#[derive(Clone, Copy, Debug)]
pub struct Choice<'a> {
    /// The fog grid.
    pub grid: &'a Cartography,
    /// The loaded map.
    pub scope: MapScope<'a>,
    /// Its placement.
    pub at: &'a Placement,
    /// The player, world map.
    pub player: [f32; 2],
    /// The reveal radius.
    pub radius: i32,
    /// The custom points.
    pub points: &'a [CustomPoint],
    /// Squares declined forever.
    pub declined: &'a BTreeSet<Square>,
    /// Squares skipped on this map.
    pub skipped: &'a BTreeSet<Square>,
}

/// The target choice of `CartographerWidget::Update`, given the current
/// one: custom points first (nearest that resolves), else the best-valued
/// stand square; the current target is kept by the hysteresis.
#[must_use]
pub fn choose(c: &Choice<'_>, current: Option<Target>) -> Option<Target> {
    let mut order: Vec<&CustomPoint> = c.points.iter().collect();
    order.sort_by(|a, b| dist2(a.wm, c.player).total_cmp(&dist2(b.wm, c.player)));
    let custom = order.into_iter().find_map(|p| {
        let goal = resolve_goal(c.grid, &c.scope, c.at, p.wm, c.player, c.radius);
        (goal != Goal::None).then_some(Target::Custom { wm: p.wm, goal })
    });
    let candidate = custom.or_else(|| {
        let mut best: Option<(f32, Target)> = None;
        for (&cell, sc) in c.scope.cells {
            if !sc.reachable || c.skipped.contains(&cell) || c.declined.contains(&cell) {
                continue;
            }
            let reveals = score(c.grid, &c.scope, cell, c.radius);
            if reveals <= 0 {
                continue;
            }
            let wm = c.at.to_world_map(sc.pos);
            let value = reveals as f32 / (dist2(wm, c.player).sqrt() / SQUARE + 2.0);
            if best.as_ref().is_none_or(|(v, _)| value > *v) {
                best = Some((value, Target::Stand { cell, wm, reveals }));
            }
        }
        best.map(|(_, t)| t)
    })?;
    let Some(cur) = current else {
        return Some(candidate);
    };
    let same = match (cur, candidate) {
        (Target::Custom { wm: a, .. }, Target::Custom { wm: b, .. }) => dist2(a, b) < 1.0,
        (Target::Stand { cell: a, .. }, Target::Stand { cell: b, .. }) => a == b,
        _ => false,
    };
    if same {
        return Some(candidate);
    }
    if matches!(
        (cur, candidate),
        (Target::Stand { .. }, Target::Custom { .. })
    ) {
        return Some(candidate);
    }
    let eligible = match cur {
        Target::Custom { wm, .. } => c.points.iter().any(|p| dist2(p.wm, wm) < 1.0),
        Target::Stand { cell, .. } => {
            !c.skipped.contains(&cell)
                && !c.declined.contains(&cell)
                && score(c.grid, &c.scope, cell, c.radius) > 0
        }
    };
    if eligible && dist2(candidate.wm(), c.player) >= HYSTERESIS * dist2(cur.wm(), c.player) {
        return Some(cur);
    }
    Some(candidate)
}

#[cfg(test)]
mod tests;
