//! The world map's tests. Every fixture value is synthetic or the game's; nothing reads an
//! archive or an executable.

#![allow(
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    reason = "bit-exact client arithmetic; small fixture ids"
)]

use crate::maps::transform::{GamePos, Rect4f, Rect4u, WorldMapPos};

use super::{
    AgentSample, PlayerSample, TagContext, TagEnvironment, WorldInputs, WorldMapView, ZoneMapData,
};

mod drag_click;
mod icon;
mod tag_pass;
mod travel;
mod zone;
mod zoom_tags;

/// World 0 (Tyria): bounds `0, 0, 8192, 9216`.
pub(super) const TYRIA: Rect4u = Rect4u {
    x0: 0,
    y0: 0,
    x1: 8192,
    y1: 9216,
};

/// Synthetic loaded-map rect: `±9600` game units, so `(p.x − x0)/96` and
/// `(y1 − p.y)/96` are whole numbers at whole multiples of 96.
pub(super) const MAP: Rect4f = Rect4f {
    x0: -9600.0,
    y0: -9600.0,
    x1: 9600.0,
    y1: 9600.0,
};

/// Synthetic current zone id.
pub(super) const HERE: u32 = 100;

/// Synthetic zone rect on Tyria, 200 × 200 world-map units.
pub(super) const HERE_RECT: Rect4u = Rect4u {
    x0: 1000,
    y0: 1000,
    x1: 1200,
    y1: 1200,
};

/// The frame size the fixtures use: `x` and `y` margins of the cull
/// (`±200/W`, `±100/H`) are then exact.
pub(super) const FRAME: [f32; 2] = [800.0, 400.0];

/// A zone with one rect in both A and B, type 5 (`MissionOutpost`, all three
/// tag bits).
pub(super) fn zone(rect: Rect4u, icon: [u32; 2]) -> ZoneMapData {
    ZoneMapData {
        world: 0,
        kind: 5,
        flags: 0,
        challenge: 0,
        alias: 0,
        icon,
        rect_a: rect,
        rect_b: rect,
    }
}

pub(super) struct Fixture {
    pub(super) world: u32,
    pub(super) bounds: Rect4u,
    pub(super) zones: Vec<ZoneMapData>,
    pub(super) missions: Vec<u32>,
    pub(super) unlocked: Vec<bool>,
    pub(super) mission: u32,
    pub(super) mission_map: u32,
    pub(super) observer: bool,
    pub(super) player: PlayerSample,
    pub(super) env: TagEnvironment,
}

impl Fixture {
    /// Tyria; the player in zone [`HERE`] at game `(0, 0)`, which is
    /// world-map `(1100, 1100)` on [`HERE_RECT`]; that zone's icon at
    /// `(1100, 1100)` and in the world's mission list.
    pub(super) fn new() -> Self {
        let mut zones = vec![ZoneMapData::default(); 900];
        zones[HERE as usize] = zone(HERE_RECT, [1100, 1100]);
        Self {
            world: 0,
            bounds: TYRIA,
            zones,
            missions: vec![HERE],
            unlocked: vec![true; 900],
            mission: HERE,
            mission_map: 0,
            observer: false,
            player: PlayerSample {
                agent: Some(AgentSample {
                    pos: GamePos { x: 0.0, y: 0.0 },
                    facing: 0.0,
                }),
                camera: [0.0, 1.0],
                map_rect: MAP,
            },
            env: TagEnvironment {
                has_ports: true,
                kept_guild_hall: None,
                prebuilt: true,
            },
        }
    }

    pub(super) fn inputs(&self) -> WorldInputs<'_> {
        WorldInputs {
            zones: &self.zones,
            world_missions: &self.missions,
            mission: self.mission,
            mission_map: self.mission_map,
            observer: self.observer,
            player: self.player,
            tag_context: TagContext {
                unlocked: &self.unlocked,
                selected: None,
            },
            tag_environment: self.env,
        }
    }

    /// Open with the last good position `(0, 0)`, then set the frame size.
    pub(super) fn open(&self) -> WorldMapView {
        let mut view = WorldMapView::open(
            self.world,
            self.bounds,
            WorldMapPos::default(),
            &self.inputs(),
        )
        .unwrap();
        view.set_frame_size(FRAME, &self.inputs());
        view
    }

    pub(super) fn set_agent(&mut self, x: f32, y: f32) {
        self.player.agent = Some(AgentSample {
            pos: GamePos { x, y },
            facing: 0.0,
        });
    }

    /// Add zone `m` to the table and the world's list.
    pub(super) fn add(&mut self, m: u32, z: ZoneMapData) {
        self.zones[m as usize] = z;
        self.missions.push(m);
    }
}

/// The next `f32` below `v` (positive `v`).
pub(super) fn below(v: f32) -> f32 {
    f32::from_bits(v.to_bits() - 1)
}

/// The next `f32` above `v` (positive `v`).
pub(super) fn above(v: f32) -> f32 {
    f32::from_bits(v.to_bits() + 1)
}
