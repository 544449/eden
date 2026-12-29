//! The player icon.

use crate::maps::transform::{
    GamePos, Rect4f, Rect4u, WorldMapPos, game_to_world_map, world_map_to_frame,
};
use eden_compat::table_inv_sqrt;

use super::view::{WorldInputs, WorldMapView};
use super::zone::mission_icon_position;

/// The player icon is 32 × 32 frame units, placed at its centre minus 16.
const ICON_HALF: f32 = 16.0;

/// The controlled agent, when the client accepts it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentSample {
    /// The agent's position, game units.
    pub pos: GamePos,
    /// The agent's facing, radians. **The icon does not use it**: it turns
    /// with the camera. Carried so that the inputs are
    /// the client's, GWToolbox's `rotation_angle` included.
    pub facing: f32,
}

/// The player inputs of the player's world position and
/// the player icon, sampled for one message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerSample {
    /// `None` when the controlled agent does not validate.
    pub agent: Option<AgentSample>,
    /// The camera vector's `x`, `y`.
    pub camera: [f32; 2],
    /// The loaded map's rect, game units.
    pub map_rect: Rect4f,
}

/// The player icon's placement, set only while the zone rect is
/// non-degenerate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconPlacement {
    /// `world_to_frame(pos) − (16, 16)`, frame units.
    pub frame_pos: [f32; 2],
    /// The camera vector normalised by the client's inverse square root.
    pub direction: [f32; 2],
    /// Message `0x59`'s texture rows, rotating about `(0.5, 0.5)`:
    /// `{v.y, v.x, 0, ((1 − v.y) − v.x)·0.5}`, `{−v.x, v.y, 0, ((1 − v.y) + v.x)·0.5}`.
    pub uv: [[f32; 4]; 2],
}

/// `x0 < x1 && y0 < y1`, unsigned: the zone rect is drawable.
pub(super) fn rect_is_valid(r: Rect4u) -> bool {
    r.x0 < r.x1 && r.y0 < r.y1
}

impl WorldMapView {
    /// The player's world position: `(0, 0)` observing; the zone icon in
    /// instance mode; the agent through the map's world position, kept as the
    /// last good value; else the last good value. The transform is called only
    /// on an available (non-degenerate) zone rect; on a degenerate one the
    /// result is its origin, which is what the client's transform returns
    /// there.
    pub(super) fn player_position(&mut self, inputs: &WorldInputs<'_>) -> WorldMapPos {
        if inputs.observer {
            return WorldMapPos::default();
        }
        if self.instance_mode {
            return mission_icon_position(inputs.zones, inputs.mission, inputs.mission_map)
                .unwrap_or_default();
        }
        if let Some(agent) = inputs.player.agent {
            self.last_good = if rect_is_valid(self.zone_rect) {
                game_to_world_map(self.zone_rect, inputs.player.map_rect, agent.pos)
            } else {
                WorldMapPos {
                    x: super::u32_f32(self.zone_rect.x0),
                    y: super::u32_f32(self.zone_rect.y0),
                }
            };
        }
        self.last_good
    }

    /// The player icon: the
    /// position always; the placement and rotation only on a
    /// non-degenerate zone rect, rotated by the **camera** vector through
    /// the client's inverse square root (no length threshold).
    pub(super) fn update_player_icon(&mut self, inputs: &WorldInputs<'_>) {
        let pos = self.player_position(inputs);
        let [cx, cy] = inputs.player.camera;
        let k = table_inv_sqrt(cy * cy + cx * cx);
        let v = [cx * k, k * cy];
        self.player_location = pos;
        if !rect_is_valid(self.zone_rect) {
            return;
        }
        let view = self.view_rect_now();
        if let Some(f) = world_map_to_frame(view, self.frame_size, pos) {
            let [vx, vy] = v;
            self.icon = Some(IconPlacement {
                frame_pos: [f[0] - ICON_HALF, f[1] - ICON_HALF],
                direction: v,
                uv: [
                    [vy, vx, 0.0, ((1.0 - vy) - vx) * 0.5],
                    [-vx, vy, 0.0, f32::midpoint(1.0 - vy, vx)],
                ],
            });
        }
    }
}
