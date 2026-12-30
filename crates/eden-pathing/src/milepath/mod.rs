//! `MilePath`: GWToolbox++'s visibility graph over the reflex corners of the
//! client's trapezoid navmesh, for the quest path and multi-map routes.
//!
//! A **mod**, not client behaviour: nothing here is sent, and nothing here is
//! read by the navmesh queries, eden-client's world or the session. `MilePath` reads
//! [`PathMap`](crate::PathMap) and the pathing locate functions and
//! writes only its own values.
//!
//! | Part | Here |
//! |---|---|
//! | points: `GetTrapezoidNeighbours`, `linkTrapezoids`, `createPortalPair` | [`points`] |
//! | visibility graph: `VisGraphWorker`, the symmetrise pass | [`visgraph`] |
//! | one-shot query: `AStar::Search`, `ComputeVisibleEdges`, `BuildPath` | [`query`] |
//! | goal tree: the re-plan fast path (Eden's own) | [`tree`] |
//! | teleporters: `MapSpecificData`, `GenerateTeleportGraph` | [`teleports`] |
//! | a goal on unreachable ground, moved: `SnapToReachable` | `reach`, `service::unreachable` |
//! | planner service: the `milepath-planner` thread (Eden's own) | [`service`] |
//! | multi-map router: `BuildPortalGraph`, `LazySP`, `BuildCrossMapRoute` | [`route`] |
//! | bench harness (`#[cfg(test)]`, retail `#[ignore]`) | `bench` |
//!
//! # Where Eden's rules replace GWToolbox's
//!
//! - **The skip flag:** `PORTAL_FLAG_SKIP` is tested on the source-side portal, as the
//!   client's search does ([`crate::search`]); GWToolbox tests the
//!   partner. Retail sets the flag on no portal.
//! - **Portal pairing** is [`PathMap`](crate::PathMap)'s (the
//!   client loader's), not GWToolbox's linear `shared_id` scan.
//! - A cell with a non-finite coordinate is linked to nothing (GWToolbox
//!   would emit NaN points). Retail has none (the points retail test counts
//!   them).
//!
//! # Bounds on untrusted input
//!
//! The input is a [`PathMap`](crate::PathMap) the parser and the
//! pairing pass have range-checked; every lookup here is checked again.
//! **Minimum input**: a map with no planes builds an empty set. **Maximum
//! allocation**: [`points::NEIGHBOURS_PER_TRAPEZOID`] neighbour entries per
//! trapezoid (12 bytes each) past which the build is refused, one stamp
//! (`u32`) per trapezoid, and per neighbour entry at most one portal pair
//! (two points of 16 bytes and two portals of 22 bytes). **Invalid input**:
//! NaN and infinite coordinates, dangling links and unpaired portals produce
//! fewer pairs, never a panic.
//!
//! Source: algorithms and constants transcribed from GWToolbox++ (MIT),
//! `origin/dev` `9f86760fe`,
//! `GWToolboxdll/Windows/Pathfinding/Pathing.cpp` (`GetTrapezoidNeighbours`,
//! `isNeighbourOf`, `linkTrapezoids`, `createPortalPair`, `GeneratePortals`)
//! and `MathUtility.cpp` (`onSegment`, `between`, `Cross`). The data layout
//! (structure of arrays, CSR) is Eden's own.

pub mod points;
pub mod query;
mod reach;
pub mod route;
pub mod service;
pub mod teleports;
pub mod tree;
pub mod visgraph;

#[cfg(test)]
mod bench;

pub use points::{LINK_TOLERANCE, NEIGHBOURS_PER_TRAPEZOID, PointSet};
pub use query::{End, MileOutcome, MileRoute, QueryStats, Scratch, find, locate};
pub use service::{
    Answer, Leg, MAX_CACHED_MAPS, MapId, MilePlanner, PathId, Planner, PlannerConfig, PlannerCore,
    Request, Response, RouteGoal, RouteOutcome, ServiceStats,
};
pub use teleports::{Direction, LINK_FACTOR, Teleport, teleports_for};
pub use tree::{GoalTree, Stale, TreeStats};
pub use visgraph::{BuildLimits, BuildStats, MileGraph, SetId};

/// Why a `MilePath` structure cannot be built.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MileError {
    /// The trapezoid neighbour lists passed their cap (a hostile map whose
    /// portal runs span whole planes).
    #[error("more than {cap} trapezoid neighbour entries")]
    TooManyNeighbours {
        /// The cap that was passed.
        cap: usize,
    },
    /// More points or portals than a `u32` id can name.
    #[error("more points than a u32 id can name")]
    TooManyPoints,
    /// More distinct blocked-plane sets than a [`visgraph::SetId`] can name.
    #[error("more blocked-plane sets than a u16 id can name")]
    TooManySets,
    /// The build's cancel flag was set; no partial graph escapes.
    #[error("cancelled")]
    Cancelled,
    /// A visibility-graph worker panicked, or none could be spawned.
    #[error("a visibility-graph worker failed")]
    WorkerFailed,
}
