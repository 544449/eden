//! The doll's camera and lights: rest view, zoom, turn.

use eden_client::lerp::{lerp, lerp3};
use eden_render::ScenePose;
use eden_render::light::{DirectionalLight, LightRig, rig_uniform_from_scene};
use eden_ui::game::{ViewportEvent, ViewportId};

use super::WHEEL_UNITS_PER_NOTCH;

/// Radians of yaw per unit of horizontal drag on the doll.
const YAW_PER_DX: f32 = -0.002;

/// Zoom per unit of drag or wheel on the doll (`0.001 × 2`).
const ZOOM_PER_UNIT: f32 = 0.002;

/// The eye's distance from the target.
pub(super) const EYE_DISTANCE: f32 = 110.0;

/// The horizontal share of [`EYE_DISTANCE`] at zoom 0.
pub(super) const EYE_HORIZONTAL_AT_0: f32 = 0.992_546_14;

/// The eye's height above the target at zoom 0 (−Z is up).
pub(super) const EYE_RISE_AT_0: f32 = -13.405_627;

/// The target's height above the feet at zoom 0.
pub(super) const TARGET_RISE_AT_0: f32 = -34.0;

/// 52°: the fov at zoom 0.
pub(super) const FOV_AT_0: f32 = 0.907_571_26;

/// The zoomed fov never goes under 10°.
pub(super) const MIN_ZOOM_FOV: f32 = 0.174_532_94;

/// The key and fill colours (colour bytes, B, G, R: [`bgr`]), their scales and
/// the key's ambient (the doll's).
pub(super) const KEY_BGR: [u8; 3] = [134, 164, 209];

const KEY_SCALE: f32 = 0.5205;

const AMBIENT_BGR: [u8; 3] = [112, 98, 98];

pub(super) const FILL_BGR: [u8; 3] = [255, 205, 125];

const FILL_SCALE: f32 = 0.484_848;

/// The doll's camera state: yaw and zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DollCamera {
    /// Radians. The eye is at `target + (cos, sin) × distance`.
    pub yaw: f32,
    /// `0..=1`: 0 is the whole figure at 52°, 1 the zoomed-in point.
    pub zoom: f32,
    /// A zoom preset's target and fov, the zoom-0 end in place of the
    /// figure's; `None` until a preset is set (`Doll::zoom`).
    pub rest: Option<RestView>,
    /// The doll's input preset and that preset's target and fov: the zoom-1
    /// end in place of Eden's head (`Doll::zoom_in`); `None` for a doll
    /// with no input preset.
    pub near: Option<(u32, RestView)>,
}

/// A zoom preset's view: the target and the fov.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RestView {
    /// Game world space (`−Z` up).
    pub target: [f32; 3],
    /// Vertical, radians.
    pub fov: f32,
}

/// A character-select card's light: every slot's model takes the shared
/// character zone, and the card sets none of its own: `eden_render::light::KEY`
/// (× 0.347) and `FILL` (× 0.323) over the ambient bytes `70 62 62` × 1.
/// Assumed: the environment has no character zone of its own for the backdrop
/// the ring draws over.
pub fn card_rig() -> LightRig {
    rig_uniform_from_scene(
        &[eden_render::light::KEY, eden_render::light::FILL],
        bgr(AMBIENT_BGR),
    )
}

/// The doll's key light direction: a level vector 14.5° off the view direction,
/// turned 29° (`cos` 0.87384945, `sin` 0.48619658) about an axis made from it.
pub(super) fn key_direction(cos_yaw: f32, sin_yaw: f32) -> [f32; 3] {
    const K: f32 = 0.126_150_55; // 1 − cos
    const C: f32 = 0.873_849_45;
    const S: f32 = 0.486_196_58;
    let vx = sin_yaw * 0.251_147_9 + cos_yaw * -0.967_948_73;
    let vy = sin_yaw * -0.967_948_73 - cos_yaw * 0.251_147_9;
    let vz = 0.0_f32;
    // The axis: (0, −vy, vx), normalised.
    let len = (vy * vy + vx * vx).sqrt();
    if len == 0.0 {
        return [vx, vy, vz];
    }
    let (a0, a1, a2) = (0.0, -vy / len, vx / len);
    [
        (a1 * a0 * K - a2 * S) * vz + (a1 * a1 * K + C) * vx + vy * (a2 * a1 * K + a0 * S),
        (a2 * a0 * K + a1 * S) * vz + (a2 * a1 * K - a0 * S) * vx + vy * (a2 * a2 * K + C),
        (a0 * a0 * K + C) * vz + (a1 * a0 * K + a2 * S) * vx + vy * (a2 * a0 * K - a1 * S),
    ]
}

/// A colour as RGB 0–1: its bytes are B, G, R
/// (`eden_assets::pregame::device_rgb`).
pub(super) fn bgr([b, g, r]: [u8; 3]) -> [f32; 3] {
    [r, g, b].map(|v| f32::from(v) / 255.0)
}

impl DollCamera {
    /// Applies one viewport event for `id`; returns whether the camera moved.
    pub fn apply(&mut self, id: ViewportId, ev: ViewportEvent) -> bool {
        let before = *self;
        match ev {
            // The doll turns on the primary drag alone,
            // as before the other buttons reached a viewport.
            ViewportEvent::Drag {
                id: e,
                delta,
                buttons,
            } if e == id && buttons & eden_ui::game::DRAG_LEFT != 0 => {
                self.yaw += delta[0] * YAW_PER_DX;
                self.zoom = (self.zoom + delta[1] * ZOOM_PER_UNIT).clamp(0.0, 1.0);
            }
            ViewportEvent::Wheel { id: e, delta } if e == id => {
                self.zoom =
                    (self.zoom + delta * WHEEL_UNITS_PER_NOTCH * ZOOM_PER_UNIT).clamp(0.0, 1.0);
            }
            _ => {}
        }
        *self != before
    }

    /// The pose and fov for a subject whose bounds are `(min, max)` in game
    /// world space (−Z up, so `max.z` is the feet). The zoom-0 end is the
    /// preset's ([`Self::rest`]) when one was set.
    pub fn frame(self, bounds: ([f32; 3], [f32; 3])) -> (ScenePose, f32) {
        let (min, max) = bounds;
        let centre = [f32::midpoint(min[0], max[0]), f32::midpoint(min[1], max[1])];
        let feet = max[2];
        let height = (max[2] - min[2]).abs();
        // **Pending** (the client's preset table): the zoomed-in point and radius.
        // Eden's: the top sixth of the figure (the head), radius a sixth.
        let head = [centre[0], centre[1], min[2] + height / 6.0];
        let radius = height / 6.0;
        let z = self.zoom;
        let out = self.rest.unwrap_or(RestView {
            target: [centre[0], centre[1], feet + TARGET_RISE_AT_0],
            fov: FOV_AT_0,
        });
        // With an input preset the zoom-1 end is the preset's target and fov.
        let (head, zoom_fov) = match self.near {
            Some((_, near)) => (near.target, near.fov),
            None => (head, (2.0 * radius.atan2(EYE_DISTANCE)).max(MIN_ZOOM_FOV)),
        };
        let target = lerp3(out.target, head, z);
        let (s, c) = self.yaw.sin_cos();
        let reach = lerp(EYE_DISTANCE * EYE_HORIZONTAL_AT_0, EYE_DISTANCE, z);
        // **Pending**: the zoom eye height; level at zoom 1.
        let rise = lerp(EYE_RISE_AT_0, 0.0, z);
        let eye = [
            target[0] + c * reach,
            target[1] + s * reach,
            target[2] + rise,
        ];
        (ScenePose { eye, target }, lerp(out.fov, zoom_fov, z))
    }

    /// The doll's two lights at this yaw, over its key light's ambient.
    pub fn rig(self) -> LightRig {
        let (s, c) = self.yaw.sin_cos();
        rig_uniform_from_scene(
            &[
                DirectionalLight {
                    colour: bgr(KEY_BGR),
                    intensity: KEY_SCALE,
                    direction: key_direction(c, s),
                },
                DirectionalLight {
                    colour: bgr(FILL_BGR),
                    intensity: FILL_SCALE,
                    direction: [-c, -s, 0.0],
                },
            ],
            bgr(AMBIENT_BGR),
        )
    }
}
