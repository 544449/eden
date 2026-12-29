//! The custom map marker (GWToolbox `QuestModule::SetCustomQuestMarker`): a point
//! the player places on the world map, kept in the mod's settings and followed by the quest path
//! as a **local** goal. GWToolbox injects a fake quest `0xFDD` into the client's quest log and
//! patches an assertion to do it; Eden does neither: nothing here reaches the quest log or the
//! wire.
//!
//! | GWToolbox (`9f86760fe`) | Here |
//! |---|---|
//! | `custom_quest_marker_world_pos` (world-map units), saved as two floats (`QuestModule.cpp:799-815`) | [`CustomMarker`], saved as four prefs ([`CustomMarker::to_prefs`]) |
//! | `GetMapIdForLocation(world_pos)`: the map whose world-map bounds hold it (`:687`) | [`zone_at`] |
//! | `WorldMapToGamePos` only when it is the current map (`:688`) | [`CustomMarker::goal`] |
//! | the right click (`WM_GW_RBUTTONCLICK`, `WorldMapWidget.cpp:1310`) | [`RightClick`] |
//! | "Place Marker" only with the map zoomed in (`world_map_context->zoom == 1.0f`, `:1314`) | the host's `ViewState::ZoomedIn` gate |
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT), `origin/dev` `9f86760fe`,
//! `GWToolboxdll/Modules/QuestModule.cpp` and `Widgets/WorldMapWidget.cpp`. The fixed-point
//! storage and the zone pick are Eden's own.

use eden_pathing::MapPoint;
use eden_pathing::milepath::MapId;

use crate::maps::transform::{GamePos, Rect4f, WorldMapPos, mission_world_rect, world_map_to_game};

use crate::maps::world_map::ZoneMapData;
use crate::quest_path::{CUSTOM_MARKER, QuestGoal};

/// The stored coordinates' fixed point: `1 / 16` world-map unit (6 game units).
pub const FIXED_POINT: f32 = 16.0;

/// The client's drag threshold on the world map (`dy² + dx² >= 9`): a right
/// press that moves this far is a drag-scroll, not a click (Assumed: `WM_GW_RBUTTONCLICK`'s own
/// rule is not known).
pub const CLICK_SLOP_SQ: f32 = 9.0;

/// GWToolbox's `GetMapWorldMapBounds` (`Utils/ToolboxUtils.cpp`, 9f86760fe): rect A
/// (`icon_start_x..`) unless its `x0` is 0, then rect B (`..._dupe`); `None` for an all-zero rect.
#[must_use]
pub fn world_bounds(z: &ZoneMapData) -> Option<crate::maps::transform::Rect4u> {
    let r = if z.rect_a.x0 == 0 { z.rect_b } else { z.rect_a };
    (r != crate::maps::transform::Rect4u::default()).then_some(r)
}

/// The session's zone, for [`CustomMarker::goal`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Here {
    /// The session's mission.
    pub mission: u32,
    /// The current map.
    pub mission_map: u32,
    /// The map's rect.
    pub query: Rect4f,
}

/// The placed marker: its world and point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CustomMarker {
    /// The world-map world it was placed on.
    pub world: u32,
    /// The point, world-map units.
    pub at: WorldMapPos,
}

impl CustomMarker {
    /// `(world, x, y)` as stored: the point in [`FIXED_POINT`] steps, rounded.
    #[must_use]
    pub fn to_prefs(self) -> [u32; 3] {
        let fixed = |v: f32| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "`as` saturates to 0..=u32::MAX (NaN → 0)"
            )]
            let n = (v * FIXED_POINT).round() as u32;
            n
        };
        [self.world, fixed(self.at.x), fixed(self.at.y)]
    }

    /// The stored marker, if `on`.
    #[must_use]
    pub fn from_prefs(on: bool, [world, x, y]: [u32; 3]) -> Option<Self> {
        #[allow(clippy::cast_precision_loss, reason = "stored world-map units")]
        let unfix = |n: u32| n as f32 / FIXED_POINT;
        on.then_some(Self {
            world,
            at: WorldMapPos {
                x: unfix(x),
                y: unfix(y),
            },
        })
    }

    /// The point in the session map's game units, whichever zone holds it (the
    /// mission map's quest point and the compass locator are drawn in those units; a goal on
    /// another zone is in that zone's). `None` on another world or a zone without a rect.
    #[must_use]
    pub fn here_point(self, zones: &[ZoneMapData], here: Here) -> Option<[f32; 2]> {
        let z = zones.get(usize::try_from(here.mission).ok()?)?;
        if z.world != self.world {
            return None;
        }
        let zone = mission_world_rect(z.rect_a, z.rect_b, here.mission_map)?;
        let GamePos { x, y } = world_map_to_game(zone, here.query, self.at);
        Some([x, y])
    }

    /// The quest path's goal: on the session's zone (`here`), the point in game units through
    /// that zone's world-map rect and the map's rect. On another zone, the point in that zone's
    /// game units once `rect_of` knows its game rect (GWToolbox routes to the marker's
    /// world position, `QuestModule.cpp` :463 `goal = custom_quest_marker_world_pos`, so the
    /// route walks into the marker's map), through that zone's `GetMapWorldMapBounds`
    /// ([`world_bounds`], the rect its legs are drawn by); before that, the zone alone (its
    /// arrival portal). `None` when no zone holds it.
    #[must_use]
    pub fn goal(
        self,
        zones: &[ZoneMapData],
        here: Option<Here>,
        rect_of: &dyn Fn(u32) -> Option<Rect4f>,
    ) -> Option<QuestGoal> {
        let map = zone_at(zones, self.world, self.at, here.map(|h| h.mission))?;
        let marker = match here.filter(|h| h.mission == map) {
            Some(h) => self
                .here_point(zones, h)
                .map(|[x, y]| MapPoint::new(x, y, 0)),
            None => (|| {
                let zone = world_bounds(zones.get(usize::try_from(map).ok()?)?)?;
                let GamePos { x, y } = world_map_to_game(zone, rect_of(map)?, self.at);
                Some(MapPoint::new(x, y, 0))
            })(),
        };
        Some(QuestGoal {
            quest: CUSTOM_MARKER,
            marker,
            map_to: Some(MapId(map)),
        })
    }
}

/// `GetMapIdForLocation`: the zone of `world` whose world-map rect holds `at`, `prefer` first
/// (the session's zone), then the lowest id; aliases and zones without a rect never.
#[must_use]
pub fn zone_at(
    zones: &[ZoneMapData],
    world: u32,
    at: WorldMapPos,
    prefer: Option<u32>,
) -> Option<u32> {
    let holds = |m: u32| {
        let z = zones.get(usize::try_from(m).ok()?)?;
        if z.world != world || z.flags & crate::maps::world_map::zone::FLAG_ALIAS != 0 {
            return None;
        }
        let r = world_bounds(z)?;
        #[allow(clippy::cast_precision_loss, reason = "world-map units")]
        let inside = (r.x0 as f32) <= at.x
            && at.x <= r.x1 as f32
            && (r.y0 as f32) <= at.y
            && at.y <= r.y1 as f32;
        inside.then_some(m)
    };
    prefer
        .and_then(holds)
        .or_else(|| (0..u32::try_from(zones.len()).unwrap_or(u32::MAX)).find_map(holds))
}

/// A frame point (y up) on `view` as a world-map point (frame to world); `None` on an
/// invalid view rect.
#[must_use]
pub fn click_point(
    view: &crate::maps::world_map::WorldMapView,
    frame: [f32; 2],
) -> Option<WorldMapPos> {
    crate::maps::transform::frame_to_world_map(view.view_rect(), view.frame_size(), frame)
}

/// A right click: a right press released without a drag (the world map's right drag scrolls).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RightClick {
    press: Option<[f32; 2]>,
}

impl RightClick {
    /// The right button went down at `pos`.
    pub fn down(&mut self, pos: [f32; 2]) {
        self.press = Some(pos);
    }

    /// The pointer moved to `pos`: past [`CLICK_SLOP_SQ`] the press is a drag.
    pub fn moved(&mut self, pos: [f32; 2]) {
        if let Some(p) = self.press {
            let (dx, dy) = (pos[0] - p[0], pos[1] - p[1]);
            if dx * dx + dy * dy >= CLICK_SLOP_SQ {
                self.press = None;
            }
        }
    }

    /// The right button went up: the click's point, if it was one.
    pub fn up(&mut self) -> Option<[f32; 2]> {
        self.press.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::transform::Rect4u;

    fn zone(world: u32, a: [u32; 4]) -> ZoneMapData {
        ZoneMapData {
            world,
            rect_a: Rect4u {
                x0: a[0],
                y0: a[1],
                x1: a[2],
                y1: a[3],
            },
            ..ZoneMapData::default()
        }
    }

    #[test]
    fn the_marker_round_trips_through_its_prefs() {
        let m = CustomMarker {
            world: 2,
            at: WorldMapPos {
                x: 1234.5625,
                y: 77.25,
            },
        };
        assert_eq!(CustomMarker::from_prefs(true, m.to_prefs()), Some(m));
        assert_eq!(CustomMarker::from_prefs(false, m.to_prefs()), None);
    }

    #[test]
    fn the_zone_is_the_one_whose_rect_holds_the_point_on_that_world() {
        let zones = vec![
            zone(0, [1, 1, 100, 100]),
            zone(0, [50, 50, 300, 300]),
            zone(1, [1, 1, 1000, 1000]),
        ];
        let at = WorldMapPos { x: 60.0, y: 60.0 };
        assert_eq!(zone_at(&zones, 0, at, None), Some(0));
        assert_eq!(
            zone_at(&zones, 0, at, Some(1)),
            Some(1),
            "the session's first"
        );
        assert_eq!(zone_at(&zones, 1, at, None), Some(2));
        assert_eq!(
            zone_at(&zones, 0, WorldMapPos { x: 400.0, y: 4.0 }, None),
            None
        );
        // `GetMapWorldMapBounds`: rect A unless its `x0` is 0, then rect B.
        let mut b_only = zone(0, [0, 0, 0, 0]);
        b_only.rect_b = Rect4u {
            x0: 500,
            y0: 0,
            x1: 600,
            y1: 50,
        };
        let mut a_from_zero = zone(0, [0, 0, 900, 900]);
        a_from_zero.rect_b = b_only.rect_b;
        let zones = vec![b_only, a_from_zero];
        let at = WorldMapPos { x: 550.0, y: 10.0 };
        assert_eq!(zone_at(&zones, 0, at, Some(1)), Some(1), "B, not A from 0");
        let far = WorldMapPos { x: 100.0, y: 100.0 };
        assert_eq!(zone_at(&zones, 0, far, None), None, "A from 0 is not used");
    }

    #[test]
    fn here_the_goal_is_the_point_elsewhere_the_zone() {
        let zones = vec![zone(0, [100, 100, 200, 200]), zone(0, [300, 100, 400, 200])];
        let query = Rect4f {
            x0: 0.0,
            y0: 0.0,
            x1: 9600.0,
            y1: 9600.0,
        };
        let m = CustomMarker {
            world: 0,
            at: WorldMapPos { x: 110.0, y: 120.0 },
        };
        let here = Some(Here {
            mission: 0,
            mission_map: 0,
            query,
        });
        let unknown = |_: u32| None;
        let g = m.goal(&zones, here, &unknown).expect("a goal");
        // `x = 0 + (110 − 100)·96`, `y = 9600 − (120 − 100)·96`.
        assert_eq!(g.marker, Some(MapPoint::new(960.0, 7680.0, 0)));
        assert_eq!(g.map_to, Some(MapId(0)));
        assert_eq!(g.quest, CUSTOM_MARKER);
        let there = CustomMarker {
            at: WorldMapPos { x: 350.0, y: 150.0 },
            ..m
        };
        let g = there.goal(&zones, here, &unknown).expect("a goal");
        assert_eq!((g.marker, g.map_to), (None, Some(MapId(1))));
    }

    /// **A marker on the next zone is drawn where it was placed.** Its goal is in
    /// that zone's game units (`map_to` 1), so the mission map and compass take
    /// [`CustomMarker::here_point`]: the session zone's units, which the mission map's
    /// `game_to_wm` takes back to the placed point. **Fails if** the goal's point (zone 1's
    /// units, `(4800, 4800)`) is drawn as the session's: world-map `(150, 150)`, 200 units off.
    #[test]
    fn a_marker_on_the_next_zone_is_drawn_where_it_was_placed() {
        let zones = vec![zone(0, [100, 100, 200, 200]), zone(0, [300, 100, 400, 200])];
        let query = Rect4f {
            x0: 0.0,
            y0: 0.0,
            x1: 9600.0,
            y1: 9600.0,
        };
        let here = Here {
            mission: 0,
            mission_map: 0,
            query,
        };
        let m = CustomMarker {
            world: 0,
            at: WorldMapPos { x: 350.0, y: 150.0 },
        };
        let known = |_: u32| Some(query);
        let g = m.goal(&zones, Some(here), &known).expect("a goal");
        assert_eq!(g.map_to, Some(MapId(1)));
        assert_eq!(g.marker, Some(MapPoint::new(4800.0, 4800.0, 0)));
        let p = m.here_point(&zones, here).expect("on this world");
        let first_rect = world_bounds(&zones[0]).expect("a rect");
        let back = crate::maps::transform::game_to_world_map(
            first_rect,
            query,
            GamePos { x: p[0], y: p[1] },
        );
        assert!(
            (back.x - 350.0).abs() < 1e-3 && (back.y - 150.0).abs() < 1e-3,
            "{back:?}"
        );
        let other_world = CustomMarker { world: 1, ..m };
        assert_eq!(other_world.here_point(&zones, here), None);
    }

    /// **A marker on another zone is a point there once its game rect is known**, through
    /// that zone's world-map bounds (the rect its route legs are drawn by), so the route walks
    /// into the marker's map instead of ending at its arrival portal. **Fails if** the other
    /// zone's marker is left `None` with its rect known, or placed through the session zone's
    /// rect.
    #[test]
    fn a_marker_on_another_zone_is_its_point_there() {
        let zones = vec![zone(0, [100, 100, 200, 200]), zone(0, [300, 100, 400, 200])];
        let here = Some(Here {
            mission: 0,
            mission_map: 0,
            query: Rect4f {
                x0: 0.0,
                y0: 0.0,
                x1: 9600.0,
                y1: 9600.0,
            },
        });
        let there = CustomMarker {
            world: 0,
            at: WorldMapPos { x: 350.0, y: 150.0 },
        };
        let rect = |map: u32| {
            (map == 1).then_some(Rect4f {
                x0: -4800.0,
                y0: -4800.0,
                x1: 4800.0,
                y1: 4800.0,
            })
        };
        let g = there.goal(&zones, here, &rect).expect("a goal");
        // `x = −4800 + (350 − 300)·96`, `y = 4800 − (150 − 100)·96`.
        assert_eq!(g.marker, Some(MapPoint::new(0.0, 0.0, 0)));
        assert_eq!(g.map_to, Some(MapId(1)));
    }

    #[test]
    fn a_right_drag_is_not_a_click() {
        let mut c = RightClick::default();
        c.down([10.0, 10.0]);
        c.moved([12.0, 12.0]);
        assert_eq!(c.up(), Some([10.0, 10.0]));
        c.down([10.0, 10.0]);
        c.moved([13.0, 10.0]);
        assert_eq!(c.up(), None);
        assert_eq!(c.up(), None, "no press, no click");
    }
}
