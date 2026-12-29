//! The nearest unlocked outpost to a map (GWToolbox `TravelWindow::GetNearestOutpost`): where
//! "Travel to nearest outpost" goes for a quest's `map_to`.
//!
//! | GWToolbox (`9f86760fe`, `Windows/TravelWindow.cpp`) | Here |
//! |---|---|
//! | `IsValidOutpost` (`:141-160`): not Gate of Anguish's elite map; `HasMapDisplayInfo` (thumbnail, name and label point); not `IsExcludedMapInfo` (name `3`, flags `0x5000000` both, flag `0x80000000`); type City, Challenge, Competitive/Cooperative/Elite mission, Mission outpost or Outpost | [`Outposts::is_valid`] |
//! | `GetMapLabelPos` (`:763-776`): the `x, y` point, else rect A's centre, else rect B's | [`label_point`] |
//! | `GetNearestOutpost` (`:812-888`): `map_to` itself when a valid unlocked outpost; else breadth-first over the adjacency table, the shallowest unlocked valid outpost, ties to the larger party size, then the shorter same-continent label distance, then table order; else the nearest by label distance (`GetNearestOutpostToLocation` `:779-800`: unlocked, valid, on the world map, the same continent and campaign) | [`Outposts::nearest`] |
//!
//! **The adjacency table is GWToolbox-authored data** (`Constants/MapAdjacency.h`, MIT, last
//! changed `8efd3b8a7e`), carried as `nearest/adjacency.txt` with its provenance header.
//! It is GWToolbox's hand-made map graph, not the client's; Eden ports it as is.
//! The `AreaInfo` fields come from Eden's own exe read (`super::tables`).
//!
//! The table is a compiled-in text; [`Adjacency::parse`] refuses a malformed line and keeps at
//! most [`MAX_NEIGHBOURS`] neighbours per map and ids below [`MAX_MAP_ID`].
//!
//! Source: rules transcribed from GWToolbox++ (MIT) `origin/dev` `9f86760fe`
//! (`TravelWindow.cpp`, `Utils/ToolboxUtils.cpp` `HasMapDisplayInfo` / `IsExcludedMapInfo`).

use std::collections::{BTreeMap, VecDeque};
use std::sync::OnceLock;

use super::tables::MapTables;
use super::zone::ZoneMapData;

/// The table text.
const TABLE: &str = include_str!("nearest/adjacency.txt");

/// A map id the parser accepts (GWCA `MapID::Count` is `0x373`; the exe has 888 rows).
pub const MAX_MAP_ID: u32 = 0x1000;
/// Neighbours per map the parser keeps.
pub const MAX_NEIGHBOURS: usize = 64;

/// `GW::Constants::MapID::Gate_of_Anguish_elite_mission`.
const GATE_OF_ANGUISH_ELITE: u32 = 451;
/// GWToolbox's `placeholder_map_name_id`.
const PLACEHOLDER_NAME: u32 = 0x3;
/// `bogus_area_info_flags` (e.g. the "wrong" Augury Rock, map 119).
const BOGUS_FLAGS: u32 = 0x0500_0000;
/// `debug_area_info_flag`.
const DEBUG_FLAG: u32 = 0x8000_0000;
/// `AreaInfo::GetIsOnWorldMap`: hidden when set.
const FLAG_HIDDEN: u32 = 0x20;

/// GWCA `RegionType`s `IsValidOutpost` accepts: Mission outpost 5, Cooperative 6, Competitive 7,
/// Elite 8, Challenge 9, Outpost 10, City 13.
const OUTPOST_TYPES: [u32; 7] = [5, 6, 7, 8, 9, 10, 13];

/// Why the table would not parse.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AdjacencyError {
    /// A line that is not `map: id id …` with ids below [`MAX_MAP_ID`].
    #[error("adjacency line {line}: malformed")]
    Malformed {
        /// 1-based.
        line: usize,
    },
}

/// The map graph: each map's neighbours, in GWToolbox's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adjacency {
    neighbours: BTreeMap<u32, Vec<u32>>,
}

impl Adjacency {
    /// Parses `map: id id …` lines; `#` comments and blank lines are skipped; a map's first line
    /// keeps it (`GetNeighbors` returns the first match).
    ///
    /// # Errors
    ///
    /// [`AdjacencyError::Malformed`] on a line that will not parse.
    pub fn parse(text: &str) -> Result<Self, AdjacencyError> {
        let mut neighbours = BTreeMap::new();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = || AdjacencyError::Malformed {
                line: i.saturating_add(1),
            };
            let (map, rest) = line.split_once(':').ok_or_else(bad)?;
            let id = |s: &str| s.parse::<u32>().ok().filter(|&n| n < MAX_MAP_ID);
            let map = id(map.trim()).ok_or_else(bad)?;
            let list = rest
                .split_whitespace()
                .map(|s| id(s).ok_or_else(bad))
                .take(MAX_NEIGHBOURS)
                .collect::<Result<Vec<_>, _>>()?;
            neighbours.entry(map).or_insert(list);
        }
        Ok(Self { neighbours })
    }

    /// The compiled-in table (empty, with a warning, if it would not parse).
    pub fn builtin() -> &'static Self {
        static TABLE_PARSED: OnceLock<Adjacency> = OnceLock::new();
        TABLE_PARSED.get_or_init(|| {
            Self::parse(TABLE).unwrap_or_else(|error| {
                tracing::warn!(%error, "nearest outpost: the adjacency table did not parse");
                Self::default()
            })
        })
    }

    /// `map`'s neighbours.
    #[must_use]
    pub fn neighbours(&self, map: u32) -> &[u32] {
        self.neighbours.get(&map).map_or(&[], Vec::as_slice)
    }

    /// How many maps have neighbours.
    #[must_use]
    pub fn len(&self) -> usize {
        self.neighbours.len()
    }

    /// No map has neighbours.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.neighbours.is_empty()
    }
}

/// `GetMapLabelPos`: the label point, world-map units, `None` when it is `x == 0`.
#[must_use]
pub fn label_point(z: &ZoneMapData) -> Option<[f32; 2]> {
    #[allow(clippy::cast_precision_loss, reason = "world-map units")]
    let f = |v: u32| v as f32;
    let centre = |r: crate::maps::transform::Rect4u| {
        [
            f(r.x0) + (f(r.x1) - f(r.x0)) / 2.0,
            f(r.y0) + (f(r.y1) - f(r.y0)) / 2.0,
        ]
    };
    let mut p = [f(z.icon[0]), f(z.icon[1])];
    if p[0] == 0.0 {
        p = centre(z.rect_a);
    }
    if p[0] == 0.0 {
        p = centre(z.rect_b);
    }
    (p[0] != 0.0).then_some(p)
}

/// The outposts the player can travel to: the exe tables, the unlocked bits (`StoC 148/153`)
/// and the adjacency table.
#[derive(Clone, Copy)]
pub struct Outposts<'a> {
    /// The maps' exe tables.
    pub tables: &'a MapTables,
    /// `GetIsMapUnlocked(m)`.
    pub unlocked: &'a dyn Fn(u32) -> bool,
    /// The map graph.
    pub adjacency: &'a Adjacency,
}

impl std::fmt::Debug for Outposts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Outposts").finish_non_exhaustive()
    }
}

impl Outposts<'_> {
    fn zone(&self, m: u32) -> Option<&ZoneMapData> {
        self.tables.zone(m)
    }

    fn row(&self, m: u32) -> Option<[u32; 3]> {
        self.tables.outposts.get(usize::try_from(m).ok()?).copied()
    }

    /// `IsValidOutpost`.
    #[must_use]
    pub fn is_valid(&self, m: u32) -> bool {
        if m == GATE_OF_ANGUISH_ELITE {
            return false;
        }
        let (Some(z), Some([_, _, name])) = (self.zone(m), self.row(m)) else {
            return false;
        };
        let thumbnail = usize::try_from(m)
            .ok()
            .and_then(|i| self.tables.thumbnails.get(i).copied())
            .unwrap_or(0);
        let display = thumbnail != 0 && name != 0 && (z.icon[0] != 0 || z.icon[1] != 0);
        let excluded = name == PLACEHOLDER_NAME
            || z.flags & BOGUS_FLAGS == BOGUS_FLAGS
            || z.flags & DEBUG_FLAG != 0;
        display && !excluded && OUTPOST_TYPES.contains(&z.kind)
    }

    fn usable(&self, m: u32) -> bool {
        self.is_valid(m) && (self.unlocked)(m)
    }

    /// `GetNearestOutpost(map_to)`; `None` when no unlocked outpost is found.
    #[must_use]
    pub fn nearest(&self, map_to: u32) -> Option<u32> {
        if self.usable(map_to) {
            return Some(map_to);
        }
        let count = u32::try_from(self.tables.zones.len()).unwrap_or(u32::MAX);
        let origin = self.zone(map_to);
        let origin_pos = origin.and_then(label_point);
        let mut depth: BTreeMap<u32, u32> = BTreeMap::from([(map_to, 0)]);
        let mut queue = VecDeque::from([map_to]);
        // (map, depth, party size, distance)
        let mut best: Option<(u32, u32, u32, f32)> = None;
        while let Some(current) = queue.pop_front() {
            let d = depth.get(&current).copied().unwrap_or(0);
            if best.is_some_and(|b| d > b.1) {
                break;
            }
            if current != map_to && self.usable(current) {
                let party = self.row(current).map_or(0, |[_, p, _]| p);
                let dist = match (origin, origin_pos, self.zone(current)) {
                    (Some(o), Some(op), Some(c)) if c.world == o.world => {
                        label_point(c).map_or(f32::MAX, |p| dist(op, p))
                    }
                    _ => f32::MAX,
                };
                let better = match best {
                    None => true,
                    Some((_, bd, bp, bdist)) => {
                        (d == bd && party > bp) || (d == bd && party == bp && dist < bdist)
                    }
                };
                if better {
                    best = Some((current, d, party, dist));
                }
            }
            for &n in self.adjacency.neighbours(current) {
                if n < count && !depth.contains_key(&n) {
                    depth.insert(n, d.saturating_add(1));
                    queue.push_back(n);
                }
            }
        }
        if let Some((m, ..)) = best {
            return Some(m);
        }
        self.nearest_to_location(map_to, label_point(origin?)?)
    }

    /// `GetNearestOutpostToLocation(origin, pos)`: the nearest unlocked valid outpost on the
    /// world map, on `origin`'s continent and campaign, by label distance.
    #[must_use]
    pub fn nearest_to_location(&self, origin: u32, pos: [f32; 2]) -> Option<u32> {
        let origin_zone = self.zone(origin)?;
        let [campaign, ..] = self.row(origin)?;
        let count = u32::try_from(self.tables.zones.len()).unwrap_or(u32::MAX);
        let mut best: Option<(u32, f32)> = None;
        for map in 0..count {
            if !self.usable(map) {
                continue;
            }
            let (Some(zone), Some([their_campaign, ..])) = (self.zone(map), self.row(map)) else {
                continue;
            };
            if zone.flags & FLAG_HIDDEN != 0
                || zone.world != origin_zone.world
                || their_campaign != campaign
            {
                continue;
            }
            let Some(label) = label_point(zone) else {
                continue;
            };
            let distance = dist(pos, label);
            if best.is_none_or(|(_, b)| distance < b) {
                best = Some((map, distance));
            }
        }
        best.map(|(map, _)| map)
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::transform::Rect4u;

    const EXPLORABLE: u32 = 2;
    const OUTPOST: u32 = 10;
    const CITY: u32 = 13;

    fn zone(kind: u32, icon: [u32; 2]) -> ZoneMapData {
        ZoneMapData {
            kind,
            icon,
            ..ZoneMapData::default()
        }
    }

    /// Five maps: 0 an explorable, 1–3 outposts, 4 an explorable beyond 3.
    fn tables() -> MapTables {
        MapTables {
            zones: vec![
                zone(EXPLORABLE, [100, 100]),
                zone(OUTPOST, [110, 100]),
                zone(CITY, [190, 100]),
                zone(OUTPOST, [400, 100]),
                zone(EXPLORABLE, [500, 100]),
            ],
            thumbnails: vec![1; 5],
            outposts: vec![[1, 8, 7]; 5],
            ..MapTables::default()
        }
    }

    #[test]
    fn the_table_parses_and_refuses_a_bad_line() {
        let a = Adjacency::builtin();
        assert!(a.len() > 300, "{}", a.len());
        assert_eq!(a.neighbours(10), &[43], "Bloodstone Fen → Silverwood");
        assert!(Adjacency::parse("10: 43\nx: 1\n").is_err());
        assert!(Adjacency::parse("10: 99999\n").is_err());
        let first = Adjacency::parse("10: 1\n10: 2\n").expect("parses");
        assert_eq!(first.neighbours(10), &[1], "the first line keeps the map");
    }

    #[test]
    fn an_unlocked_outpost_is_its_own_nearest() {
        let t = tables();
        let adjacency = Adjacency::parse("").expect("empty");
        let o = Outposts {
            tables: &t,
            unlocked: &|_| true,
            adjacency: &adjacency,
        };
        assert_eq!(o.nearest(3), Some(3));
    }

    #[test]
    fn the_shallowest_outpost_wins_then_the_larger_party_then_the_closer() {
        let mut t = tables();
        let adjacency = Adjacency::parse("0: 4 1\n4: 3\n1: 2\n").expect("parses");
        let all = |_: u32| true;
        let o = Outposts {
            tables: &t,
            unlocked: &all,
            adjacency: &adjacency,
        };
        // Depth 1: only 1 (4 is explorable).
        assert_eq!(o.nearest(0), Some(1));
        // 1 locked: depth 2 has 3 (via 4) and 2 (via 1); same party: 2 is closer to 0.
        let not_1 = |m: u32| m != 1;
        let o = Outposts {
            unlocked: &not_1,
            ..o
        };
        assert_eq!(o.nearest(0), Some(2));
        // A larger party beats the distance.
        t.outposts[3] = [1, 12, 7];
        let o = Outposts {
            tables: &t,
            unlocked: &not_1,
            adjacency: &adjacency,
        };
        assert_eq!(o.nearest(0), Some(3));
    }

    #[test]
    fn an_unreachable_map_falls_back_to_the_label_distance() {
        let t = tables();
        let adjacency = Adjacency::parse("").expect("empty");
        let o = Outposts {
            tables: &t,
            unlocked: &|_| true,
            adjacency: &adjacency,
        };
        assert_eq!(o.nearest(4), Some(3), "400 is nearer 500 than 190");
        let none = |_: u32| false;
        let o = Outposts {
            unlocked: &none,
            ..o
        };
        assert_eq!(o.nearest(4), None);
    }

    #[test]
    fn invalid_outposts_are_skipped() {
        let mut t = tables();
        t.zones[1].flags = BOGUS_FLAGS;
        t.outposts[2] = [1, 8, PLACEHOLDER_NAME];
        t.thumbnails[3] = 0;
        let o = Outposts {
            tables: &t,
            unlocked: &|_| true,
            adjacency: Adjacency::builtin(),
        };
        assert!(!o.is_valid(0), "explorable");
        assert!(!o.is_valid(1), "bogus flags");
        assert!(!o.is_valid(2), "placeholder name");
        assert!(!o.is_valid(3), "no thumbnail");
        let mut z = zone(OUTPOST, [0, 0]);
        z.rect_a = Rect4u {
            x0: 10,
            y0: 10,
            x1: 30,
            y1: 50,
        };
        assert_eq!(label_point(&z), Some([20.0, 30.0]));
    }
}
