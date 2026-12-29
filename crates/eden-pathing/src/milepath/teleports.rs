//! The Crystal Desert teleporters — GWToolbox's `MapSpecificData` and
//! the three steps that put them in the graph.
//!
//! In GWToolbox's `BuildFullGraph` order (:2354–2357):
//!
//! 1. **Before the visibility pass** (`GenerateTeleportGraph`,
//!    `createSinglePointPortal` :1837): each teleporter's enter and exit,
//!    located by [`locate`](super::locate)'s first two tiers (GWToolbox's
//!    `FindClosestTrapezoid`; an end past 50 units from every cell is
//!    skipped, `if (!pt) continue`), becomes a viable point with one portal
//!    paired with itself, appended to its trapezoid's portal list and
//!    carrying the table's plane as its layer (`add_teleport_points`). So
//!    the points are DFS sources and targets, and other sources' funnels pass
//!    through them.
//! 2. **After the symmetrise pass** (:2317–2328): the link enter → exit (and
//!    exit → enter when both ways), length [`LINK_FACTOR`] × the distance,
//!    no blocked plane, appended to the rows.
//! 3. **The A\* heuristic** (`teleport_h`, `TeleporterHeuristic` :2544):
//!    `min(h, the distance to the teleporter end nearest the point)`.
//!
//! # Where Eden differs from GWToolbox (deviation)
//!
//! - **The exit's point.** GWToolbox makes the exit's point at the
//!   **enter's** position (`createSinglePointPortal`),
//!   on the exit's trapezoid, so the link is 0 long and the route leaves the
//!   exit from the wrong place. Eden puts it at the exit.
//!
//! An enter located but an exit not keeps its point without a link, as
//! GWToolbox's early `continue` does.
//!
//! **Data.** The table is GWToolbox's (MIT),
//! `Windows/Pathfinding/MapSpecificData.h` at `origin/dev` `9f86760fe`:
//! GWToolbox-authored coordinates and planes, 21 teleporters on 6 maps, all
//! both ways. Map ids are GWCA's `GW::Constants::MapID` values.

use crate::{MapPoint, PathMap};

use super::query::{distance, locate_near};
use super::service::MapId;
use super::{MileError, PointSet};

/// The link length per unit of distance (`dist * 0.01f`, :2325).
pub const LINK_FACTOR: f32 = 0.01;

/// Which ways a teleporter carries (`Teleport::direction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Enter → exit only.
    OneWay,
    /// Both ways.
    BothWays,
}

/// One teleporter: two map points and its direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Teleport {
    /// Where it is entered.
    pub enter: MapPoint,
    /// Where it leads.
    pub exit: MapPoint,
    /// Which ways.
    pub direction: Direction,
}

/// GWCA `MapID`s of the six maps with teleporters.
pub const THE_SCAR: MapId = MapId(108);
/// `MapID::Diviners_Ascent`.
pub const DIVINERS_ASCENT: MapId = MapId(110);
/// `MapID::Vulture_Drifts`.
pub const VULTURE_DRIFTS: MapId = MapId(111);
/// `MapID::Prophets_Path`.
pub const PROPHETS_PATH: MapId = MapId(113);
/// `MapID::Salt_Flats`.
pub const SALT_FLATS: MapId = MapId(114);
/// `MapID::Skyward_Reach`.
pub const SKYWARD_REACH: MapId = MapId(115);

const fn both(enter: (f32, f32, u32), exit: (f32, f32, u32)) -> Teleport {
    Teleport {
        enter: MapPoint::new(enter.0, enter.1, enter.2),
        exit: MapPoint::new(exit.0, exit.1, exit.2),
        direction: Direction::BothWays,
    }
}

const DIVINERS_ASCENT_TELEPORTS: [Teleport; 2] = [
    both((-14192.0, 19497.0, 17), (-9624.0, 19097.0, 18)),
    both((541.0, 2562.0, 23), (423.0, -2505.0, 22)),
];

const PROPHETS_PATH_TELEPORTS: [Teleport; 4] = [
    both((-6828.0, -10891.0, 9), (-4630.0, -7482.0, 8)),
    both((6465.0, -782.0, 6), (2315.0, -1533.0, 7)),
    both((-8113.0, 9181.0, 11), (-5077.0, 6024.0, 5)),
    both((9929.0, 14956.0, 13), (6330.0, 13056.0, 4)),
];

const THE_SCAR_TELEPORTS: [Teleport; 5] = [
    both((5807.0, -8777.0, 9), (3426.0, -4641.0, 10)),
    both((15973.0, -12318.0, 12), (15606.0, -8047.0, 13)),
    both((-7003.0, 11503.0, 14), (-11239.0, 10515.0, 16)),
    both((-10700.0, -15141.0, 17), (-9460.0, -12226.0, 19)),
    both((-9545.0, -4615.0, 15), (-5002.0, -6079.0, 11)),
];

const SALT_FLATS_TELEPORTS: [Teleport; 3] = [
    both((-14618.0, -1157.0, 11), (-18391.0, 213.0, 4)),
    both((-1455.0, 7539.0, 54), (-3326.0, 3859.0, 55)),
    both((14421.0, 19508.0, 23), (10851.0, 18902.0, 24)),
];

const SKYWARD_REACH_TELEPORTS: [Teleport; 4] = [
    both((-6075.0, -7864.0, 6), (-9354.0, -11209.0, 7)),
    both((9891.0, -14560.0, 17), (7069.0, -11204.0, 18)),
    both((4416.0, 17926.0, 1), (1410.0, 15063.0, 14)),
    both((13219.0, -1557.0, 15), (12171.0, 3409.0, 16)),
];

const VULTURE_DRIFTS_TELEPORTS: [Teleport; 3] = [
    both((-11338.0, 661.0, 9), (-14466.0, 2419.0, 10)),
    both((2365.0, -9348.0, 11), (-1686.0, -9896.0, 12)),
    both((9544.0, 319.0, 17), (12384.0, 2683.0, 18)),
];

/// The teleporters of map `map` (`MapSpecificData::AddTeleportsForMap`);
/// empty for every other map.
#[must_use]
pub fn teleports_for(map: MapId) -> &'static [Teleport] {
    match map {
        DIVINERS_ASCENT => &DIVINERS_ASCENT_TELEPORTS,
        PROPHETS_PATH => &PROPHETS_PATH_TELEPORTS,
        THE_SCAR => &THE_SCAR_TELEPORTS,
        SALT_FLATS => &SALT_FLATS_TELEPORTS,
        SKYWARD_REACH => &SKYWARD_REACH_TELEPORTS,
        VULTURE_DRIFTS => &VULTURE_DRIFTS_TELEPORTS,
        _ => &[],
    }
}

/// One link to append after the symmetrise pass (`DefferedTeleport`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Link {
    pub(super) enter: u32,
    pub(super) exit: u32,
    pub(super) len: f32,
    pub(super) both: bool,
}

/// Step 1: the teleporter points, appended to `points` in table order
/// (enter, then exit), and the links to append later.
///
/// # Errors
///
/// [`MileError::TooManyPoints`] past `u32` ids.
pub(super) fn add_teleport_points(
    points: &mut PointSet,
    map: &PathMap,
    teleports: &[Teleport],
) -> Result<Vec<Link>, MileError> {
    let mut links = Vec::new();
    if teleports.is_empty() {
        return Ok(links);
    }
    let layer = |p: MapPoint| u16::try_from(p.plane).unwrap_or(u16::MAX);
    for t in teleports {
        let Some((_, trap)) = locate_near(map, t.enter) else {
            continue;
        };
        let enter = points.push_single(trap, [t.enter.x, t.enter.y], layer(t.enter))?;
        let Some((_, trap)) = locate_near(map, t.exit) else {
            continue;
        };
        // At the exit (GWToolbox: at the enter).
        let exit = points.push_single(trap, [t.exit.x, t.exit.y], layer(t.exit))?;
        let len = match (points.pos(enter), points.pos(exit)) {
            (Some(a), Some(b)) => distance(a, b) * LINK_FACTOR,
            _ => continue,
        };
        links.push(Link {
            enter,
            exit,
            len,
            both: t.direction == Direction::BothWays,
        });
    }
    let traps = usize::try_from(map.trapezoid_count()).map_err(|_| MileError::TooManyPoints)?;
    points.reindex(traps)?;
    Ok(links)
}

/// `GetSquareDistance`.
fn square_distance(a: [f32; 2], b: MapPoint) -> f32 {
    let (dx, dy) = (a[0] - b.x, a[1] - b.y);
    dx * dx + dy * dy
}

/// `std::min(a, b)`: `b < a ? b : a`.
fn cmin(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

/// Whether some teleporter end is nearest to `goal` (`TeleporterHeuristic`'s
/// `tg`: its exit, or either end when both ways). Computed once per goal.
pub(super) fn has_goal_teleport(teleports: &[Teleport], goal: [f32; 2]) -> bool {
    // `dist_goal > d` from `INFINITY`: set by the first end at a finite
    // distance.
    teleports.iter().any(|t| {
        let mut d = square_distance(goal, t.exit);
        if t.direction == Direction::BothWays {
            d = cmin(d, square_distance(goal, t.enter));
        }
        f32::INFINITY > d
    })
}

/// `TeleporterHeuristic` for point `p`: the distance to its nearest
/// teleporter end (an enter, or either end when both ways); infinite when
/// none is nearest or the goal has none (`goal_has`, from
/// [`has_goal_teleport`]). GWToolbox's teleport graph holds every ordered
/// pair of teleporters (each branch of `GenerateTeleportGraph` pushes both
/// directions), so its `(ts, tg)` lookup succeeds whenever both exist, and
/// the cost is `sqrt(dist_start)` (the rest of the formula is commented out
/// upstream).
pub(super) fn teleport_h(teleports: &[Teleport], goal_has: bool, p: [f32; 2]) -> f32 {
    if !goal_has {
        return f32::INFINITY;
    }
    let mut dist_start = f32::INFINITY;
    let mut found = false;
    for t in teleports {
        let mut d = square_distance(p, t.enter);
        if t.direction == Direction::BothWays {
            d = cmin(d, square_distance(p, t.exit));
        }
        if dist_start > d {
            dist_start = d;
            found = true;
        }
    }
    if found {
        dist_start.sqrt()
    } else {
        f32::INFINITY
    }
}

#[cfg(test)]
mod tests;
