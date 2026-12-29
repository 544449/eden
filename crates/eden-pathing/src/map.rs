//! The static half of the navmesh: a parsed `Path` chunk plus the two things
//! the client derives from it at load — the **runtime trapezoid ids** and the
//! **portal pairs**.
//!
//! Nothing here is traversability. Blocking is live server state and lives in
//! [`super::BlockedPlanes`], passed beside this map to every query
//! (`eden_assets::map::path`'s module docs: geometry is static, traversability
//! is not).
//!
//! # Runtime trapezoid ids
//!
//! The client's loader numbers trapezoids with **one counter across every
//! plane**; the
//! search's node array is indexed by it (`OpenTyria` `PathAddNode`:
//! `nodes[trap->trap_id]`). [`TrapId`] is that counter: plane `p`'s trapezoid
//! `i` is `plane_start[p] + i`.
//!
//! # Portal pairing
//!
//! As the client's loader pairs them: for each plane in order, each portal in
//! order, look up `(neighbour_plane << 16) | shared_id`; if found, link both
//! ways (the client refuses a partner that is already paired); then insert
//! self under `(own_plane << 16) | shared_id`. Two cases **refuse the map**
//! ([`PathMapError`]): a partner already paired (the client refuses it) and a key
//! inserted twice (the client's hash-table duplicate-key behaviour is not
//! known; retail has none, `retail_point_location_and_query_smoke` counts). An
//! unpaired portal is never crossed: the search and the walk read the
//! *partner's* trapezoid run, and there is none.
//!
//! # The map rect
//!
//! The walk's final-point gate and the obstacle point query use the map's
//! world rect (the Map Parameters chunk's rect — another chunk than this one):
//! [`PathMap::with_rect`]. Without one the gate passes every point and the
//! obstacle query finds nothing.
//!
//! # Allocation
//!
//! `plane_start` is one `u32` per plane plus one; the pair table one
//! `Option<PortalRef>` (8 bytes) per portal. Both are bounded by the parsed
//! chunk, whose own heap is bounded by `3 × input` (`path.rs`).

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use eden_assets::map::{PathChunk, Plane, Portal, Trapezoid, WorldRect};

/// A trapezoid's runtime id: the loader's counter across every plane.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct TrapId(pub u32);

/// A portal, by plane and index into that plane's [`Plane::portals`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PortalRef {
    /// The plane holding the portal.
    pub plane: u16,
    /// Index into that plane's portals.
    pub index: u16,
}

/// What the pairing pass produced.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PairingStats {
    /// Portals that found a partner.
    pub paired: u32,
    /// Portals left without one.
    pub unpaired: u32,
}

/// Why a [`PathChunk`] cannot become a [`PathMap`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PathMapError {
    /// More planes than a `u16` portal field can name.
    #[error("{planes} planes; a portal names planes by u16")]
    TooManyPlanes {
        /// How many the chunk holds.
        planes: usize,
    },
    /// A plane with more portals than a `u16` trapezoid field can name.
    #[error("a plane holds {portals} portals; a trapezoid names them by u16")]
    TooManyPortals {
        /// How many that plane holds.
        portals: usize,
    },
    /// The runtime id counter would pass `u32::MAX`.
    #[error("more trapezoids than the runtime id counter can number")]
    TooManyTrapezoids,
    /// A portal's partner is already paired (the client refuses it).
    #[error("portal {index} of plane {plane}: its partner is already paired")]
    PartnerTaken {
        /// The portal's plane.
        plane: u16,
        /// The portal's index.
        index: u16,
    },
    /// Two portals of one plane share a pairing key; what the client's hash
    /// table does then is not known.
    #[error("portal {index} of plane {plane}: its pairing key is already taken")]
    DuplicateKey {
        /// The portal's plane.
        plane: u16,
        /// The portal's index.
        index: u16,
    },
}

/// A parsed `Path` chunk ready to query: static geometry only.
#[derive(Clone, Debug)]
pub struct PathMap {
    chunk: PathChunk,
    /// First runtime id of each plane, then the total: `planes + 1` entries.
    plane_start: Vec<u32>,
    /// Per plane, per portal: its partner.
    pairs: Vec<Vec<Option<PortalRef>>>,
    stats: PairingStats,
    rect: Option<WorldRect>,
}

impl PathMap {
    /// Numbers the trapezoids and pairs the portals, as the client's loader
    /// does.
    ///
    /// # Errors
    ///
    /// [`PathMapError`] when a count exceeds the width of the client's field
    /// that names it, or the portals do not pair one-to-one. The parser has
    /// already range-checked every index.
    pub fn new(chunk: PathChunk) -> Result<Self, PathMapError> {
        let planes = chunk.planes.len();
        if u16::try_from(planes).is_err() {
            return Err(PathMapError::TooManyPlanes { planes });
        }
        let mut plane_start = Vec::with_capacity(planes.saturating_add(1));
        let mut next = 0_u32;
        for plane in &chunk.planes {
            plane_start.push(next);
            let count = u32::try_from(plane.trapezoids.len())
                .map_err(|_| PathMapError::TooManyTrapezoids)?;
            next = next
                .checked_add(count)
                .ok_or(PathMapError::TooManyTrapezoids)?;
            if u16::try_from(plane.portals.len()).is_err() {
                return Err(PathMapError::TooManyPortals {
                    portals: plane.portals.len(),
                });
            }
        }
        plane_start.push(next);
        let (pairs, stats) = pair_portals(&chunk.planes)?;
        Ok(Self {
            chunk,
            plane_start,
            pairs,
            stats,
            rect: None,
        })
    }

    /// The map's world rect (the Map Parameters chunk's), for the walk's
    /// final-point gate and the obstacle point query.
    #[must_use]
    pub const fn with_rect(mut self, rect: WorldRect) -> Self {
        self.rect = Some(rect);
        self
    }

    /// The map's world rect, if one was given.
    #[must_use]
    pub const fn rect(&self) -> Option<WorldRect> {
        self.rect
    }

    /// The parsed chunk.
    #[must_use]
    pub const fn chunk(&self) -> &PathChunk {
        &self.chunk
    }

    /// What the pairing pass met.
    #[must_use]
    pub const fn pairing(&self) -> PairingStats {
        self.stats
    }

    /// How many trapezoids across every plane.
    #[must_use]
    pub fn trapezoid_count(&self) -> u32 {
        self.plane_start.last().copied().unwrap_or(0)
    }

    /// Plane `plane`, if it exists.
    #[must_use]
    pub fn plane(&self, plane: u32) -> Option<&Plane> {
        self.chunk.planes.get(usize::try_from(plane).ok()?)
    }

    /// The runtime id of plane `plane`'s trapezoid `index`.
    #[must_use]
    pub fn trap_id(&self, plane: u32, index: u32) -> Option<TrapId> {
        let p = usize::try_from(plane).ok()?;
        let start = *self.plane_start.get(p)?;
        let end = *self.plane_start.get(p.checked_add(1)?)?;
        let id = start.checked_add(index)?;
        (id < end).then_some(TrapId(id))
    }

    /// The plane and trapezoid a runtime id names.
    #[must_use]
    pub fn trapezoid(&self, id: TrapId) -> Option<(u32, &Trapezoid)> {
        if id.0 >= self.trapezoid_count() {
            return None;
        }
        // The last plane whose start is <= id; empty planes share a start
        // with their successor, and `partition_point` skips past them.
        let p = self
            .plane_start
            .partition_point(|&start| start <= id.0)
            .checked_sub(1)?;
        let start = *self.plane_start.get(p)?;
        let plane = self.chunk.planes.get(p)?;
        let local = usize::try_from(id.0.checked_sub(start)?).ok()?;
        Some((u32::try_from(p).ok()?, plane.trapezoids.get(local)?))
    }

    /// A portal and its partner, by plane and index.
    #[must_use]
    pub fn portal(&self, plane: u32, index: u16) -> Option<(&Portal, Option<PortalRef>)> {
        let p = usize::try_from(plane).ok()?;
        let portal = self.chunk.planes.get(p)?.portals.get(usize::from(index))?;
        let pair = *self.pairs.get(p)?.get(usize::from(index))?;
        Some((portal, pair))
    }

    /// The runtime ids of the trapezoids a portal's run covers, in its own
    /// plane.
    pub fn portal_trapezoids(&self, portal: PortalRef) -> impl Iterator<Item = TrapId> + '_ {
        let plane = u32::from(portal.plane);
        self.chunk
            .planes
            .get(usize::from(portal.plane))
            .and_then(|p| {
                let run = p.portals.get(usize::from(portal.index))?;
                p.portal_trapezoids(run)
            })
            .unwrap_or(&[])
            .iter()
            .filter_map(move |&index| self.trap_id(plane, index))
    }
}

/// The pairing table's key: `(plane << 16) | shared_id`.
fn pair_key(plane: u16, shared_id: u16) -> u32 {
    (u32::from(plane) << u16::BITS) | u32::from(shared_id)
}

/// Per plane, per portal: its partner.
type Pairs = Vec<Vec<Option<PortalRef>>>;

/// The loader's pairing pass.
fn pair_portals(planes: &[Plane]) -> Result<(Pairs, PairingStats), PathMapError> {
    let mut pairs: Pairs = planes.iter().map(|p| vec![None; p.portals.len()]).collect();
    let mut table: HashMap<u32, PortalRef> = HashMap::new();
    let mut stats = PairingStats::default();
    for (p, plane) in planes.iter().enumerate() {
        let (Ok(own), Ok(_)) = (u16::try_from(p), u16::try_from(plane.portals.len())) else {
            continue;
        };
        for (i, portal) in plane.portals.iter().enumerate() {
            let Ok(index) = u16::try_from(i) else {
                continue;
            };
            let me = PortalRef { plane: own, index };
            let key = pair_key(portal.neighbour_plane, portal.shared_id);
            if let Some(&partner) = table.get(&key) {
                if slot(&pairs, partner).is_some_and(Option::is_some) {
                    return Err(PathMapError::PartnerTaken { plane: own, index });
                }
                set(&mut pairs, partner, me);
                set(&mut pairs, me, partner);
            }
            match table.entry(pair_key(own, portal.shared_id)) {
                Entry::Occupied(_) => {
                    return Err(PathMapError::DuplicateKey { plane: own, index });
                }
                Entry::Vacant(slot) => {
                    slot.insert(me);
                }
            }
        }
    }
    for pair in pairs.iter().flatten() {
        if pair.is_some() {
            stats.paired = stats.paired.saturating_add(1);
        } else {
            stats.unpaired = stats.unpaired.saturating_add(1);
        }
    }
    Ok((pairs, stats))
}

fn slot(pairs: &[Vec<Option<PortalRef>>], at: PortalRef) -> Option<&Option<PortalRef>> {
    pairs.get(usize::from(at.plane))?.get(usize::from(at.index))
}

fn set(pairs: &mut [Vec<Option<PortalRef>>], at: PortalRef, to: PortalRef) {
    if let Some(s) = pairs
        .get_mut(usize::from(at.plane))
        .and_then(|p| p.get_mut(usize::from(at.index)))
    {
        *s = Some(to);
    }
}
