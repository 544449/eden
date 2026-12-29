//! What the finish sees the world through (`shaders/day_air.glsl`): the
//! camera, the map's fog and the weather's, the haze and the rays
//! ([`super::DayFinish::air`]).
//!
//! What a fog covers has the hour's colour already, on the ground as in the
//! sky, so the finish changes only the rest. The weather's fog drawn as a
//! volume ([`crate::fog::volume`]) has beams of its own, and no rays are added.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp`
//! (`ProjectShaft`) (MIT).

use vulkano::buffer::BufferContents;

use super::DayFinish;
use crate::render_scale::FinishInputs;
use crate::terrain::pass::CameraRelative;

/// How many constants [`super::DayFinish::air`] holds.
pub const DAY_AIR_CONSTANTS: usize = 5;

/// The sun's half width, as the tangent of its angle.
const DISC: f32 = 0.0055;
/// Farther than anything is drawn.
const ANY_DISTANCE: f32 = 60_000.0;

/// The camera and the fogs a frame was drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AirView {
    /// Its depth is `far + near / w`.
    pub(crate) camera: CameraRelative,
    /// The map's fog: its operands and its colour
    /// ([`crate::light::TerrainEnv::fog_params`]).
    pub(crate) map_fog: [[f32; 4]; 2],
    /// The weather's ([`crate::fog::FogPass::air_terms`]).
    pub(crate) air_fog: Option<[[f32; 4]; 6]>,
}

/// `day_air.glsl`'s block, std140. The paint and the depth are in it, not in
/// the push constants: of a full block of those a driver lost a word.
#[derive(Clone, Copy, Debug, Default, PartialEq, BufferContents)]
#[repr(C)]
pub(crate) struct AirUniform {
    /// [`DayFinish::paint`].
    paint: [[f32; 4]; 3],
    /// The depth's pixels (0: none), 1 to paint, 1 to lay the glow over.
    depth: [f32; 4],
    view: [[f32; 4]; 3],
    constants: [[f32; 4]; DAY_AIR_CONSTANTS],
    disc: [f32; 4],
    map_fog: [[f32; 4]; 2],
    fog: [[f32; 4]; 6],
    /// `x` 1: what glows lights the surfaces around it; then the map fog's
    /// colour far away ([`crate::light::far_haze`]).
    screen: [f32; 4],
    /// Where what keeps its colour is, in uv: the first corner and the last;
    /// nowhere: all 0.
    kept: [f32; 4],
}

impl AirUniform {
    /// The block of `finish` over `inputs`; without a depth nothing is
    /// painted.
    pub(crate) fn of(finish: &DayFinish, inputs: &FinishInputs) -> Self {
        let glows = f32::from(u8::from(inputs.glow.is_some()));
        let kept = inputs.kept.as_ref().map_or([0.0; 4], |kept| kept.within);
        let Some(depth) = &inputs.depth else {
            return Self {
                depth: [0.0, 0.0, 0.0, glows],
                kept,
                ..Self::default()
            };
        };
        let [columns, rows] = depth.size;
        let paints = f32::from(u8::from(finish.paint.is_some()));
        Self {
            paint: finish.paint.unwrap_or_default(),
            depth: [columns, rows, paints, glows],
            screen: {
                let [r, g, b] = crate::light::far_haze(depth.seen.map_fog[1]);
                [f32::from(u8::from(inputs.light.is_some())), r, g, b]
            },
            kept,
            ..Self::new(finish.air, &depth.seen)
        }
    }

    /// The part of `constants` (`None`: neither haze nor rays) for a frame
    /// drawn through `seen`.
    fn new(constants: Option<[[f32; 4]; DAY_AIR_CONSTANTS]>, seen: &AirView) -> Self {
        let view_proj = &seen.camera.view_proj;
        let [
            light,
            hour,
            mist_day,
            mist_night,
            [moon, envelope, glow, gain],
        ] = constants.unwrap_or_default();
        let (disc, share) = in_picture(light, view_proj).unwrap_or_default();

        let [ex, ey, ez] = seen.camera.camera_pos;
        let [_, _, _, kind] = seen.air_fog.map_or([0.0; 4], |[eye, ..]| eye);
        let mut fog = seen.air_fog.unwrap_or_default();
        fog[0] = [ex, ey, ez, kind];
        let volume = kind >= 1.5;
        let mut reach = ANY_DISTANCE;
        if volume {
            // It ends there, and its billows are not this noise.
            reach = crate::fog::volume::FAR;
            fog[1][3] = 0.0;
        }
        let [operands, [red, green, blue, _]] = seen.map_fog;
        let gain = if volume { 0.0 } else { gain * share };
        Self {
            view: view_rows(view_proj),
            constants: [
                light,
                hour,
                mist_day,
                mist_night,
                [moon, envelope, glow, gain],
            ],
            disc,
            map_fog: [operands, [red, green, blue, reach]],
            fog,
            ..Self::default()
        }
    }
}

/// `day_view.glsl`'s rows for a frame drawn through `view_proj` (column-major,
/// the camera at the origin, Z down): the view rays one unit deep, with what
/// makes a depth of its depths.
pub(crate) fn view_rows(view_proj: &[[f32; 4]; 4]) -> [[f32; 4]; 3] {
    let [
        [_, _, az, aw],
        [_, _, bz, bw],
        [_, _, cz, cw],
        [_, _, near, _],
    ] = *view_proj;
    let far = (az * aw + bz * bw + cz * cw) / (aw * aw + bw * bw + cw * cw);
    let rays = crate::day_sky::view_rays(view_proj);
    let [_, _, [x, y, up, _]] = rays;
    // Every ray of the picture is as deep as the one ahead.
    let deep = x * aw + y * bw - up * cw;
    let [[rx, ry, rz, _], [dx, dy, dz, _], ahead] = rays.map(|ray| ray.map(|v| v / deep));
    [[rx, ry, rz, near], [dx, dy, dz, far], ahead]
}

/// Where the light toward `[x, y, up]` stands in the picture of `view_proj`
/// (column-major, the camera at the origin, Z down) and its size there, in uv,
/// and the share of its rays: they go as it leaves the picture. `None` behind
/// the camera.
fn in_picture([x, y, up, _]: [f32; 4], view_proj: &[[f32; 4]; 4]) -> Option<([f32; 4], f32)> {
    let [[ax, ay, _, aw], [bx, by, _, bw], [cx, cy, _, cw], _] = *view_proj;
    let along = |[a, b, c]: [f32; 3]| x * a + y * b - up * c;
    let length = |[a, b, c]: [f32; 3]| (a * a + b * b + c * c).sqrt();
    let (across, down, depth) = ([ax, bx, cx], [ay, by, cy], [aw, bw, cw]);
    let ahead = along(depth) / length(depth);
    if ahead <= 0.01 {
        return None;
    }
    let [u, v] = [across, down].map(|row| 0.5 + 0.5 * along(row) / along(depth));
    let [width, height] = [across, down].map(|row| DISC / ahead * length(row) / length(depth));
    let border = u.min(1.0 - u).min(v.min(1.0 - v));
    let inside = (border / 0.055).clamp(0.0, 1.0);
    let share = inside * inside * (3.0 - 2.0 * inside);
    Some(([u, v, width, height], share))
}

#[cfg(test)]
mod tests;
