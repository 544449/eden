//! `EDEN_SHOT`: one frame of a map, rendered with no window and written as PNG.
//!
//! # Why this exists
//!
//! The map viewer can only be looked at by a person at the window. This renders
//! the viewer's own frame — the same content load, the same camera, the same
//! passes in the same order — into an image.
//!
//! # One load path, two surfaces
//!
//! `upload_map` and `aim_map` are written once over [`MapSurface`], which
//! every [`eden_render::WorldFrame`] is ([`eden_render::WindowUi`] and
//! [`eden_render::offscreen_map::OffscreenMap`]). The window and the shot
//! therefore cannot drift apart in what they upload or how they aim.
//!
//! # Usage
//!
//! ```text
//! EDEN_GAME_DAT=<archive> EDEN_MAP=<file id> EDEN_SHOT=<out.png> \
//!     [EDEN_SPAWN=x,y] [EDEN_CAMERA=x,y,z,yaw,pitch,distance] \
//!     [EDEN_CAMERA_EYE=x,y,z,fx,fy,fz[,fov]] [EDEN_SHOT_SIZE=WxH] eden-cli
//! ```
//!
//! `EDEN_SPAWN` stands the camera on the map's own ground at `(x, y)`, at the
//! pose a replay leg opens at — the practical way to a ground-level view.
//! `EDEN_CAMERA` overrides the pose outright with `Orbit::new`'s arguments: the
//! focus in game world space (up is `-Z`), yaw and pitch in **radians**, and the
//! arm length. With neither, the camera is the window's opening pose, which on
//! a large foggy map can be far enough out that the whole frame is haze. The
//! camera used is always printed in `EDEN_CAMERA`'s syntax, so a shot can be
//! nudged from its log line. `EDEN_SHOT_SIZE` defaults to the window's size.
//!
//! `EDEN_CAMERA_EYE` is the same override spelled as a capture report
//! writes a camera (`camera eye (x, y, z)  fwd (x, y, z)`), plus an
//! optional vertical field of view in radians; see [`parse_camera_eye`]. It
//! exists so a client frame can be replayed.
//!
//! `EDEN_SKY=0` draws no sky, for an A/B like `EDEN_SHORE=0`; the comparison
//! tool uses the pair to find the pixels the sky covers.
//!
//! `EDEN_WEATHER=<condition>` (a dev switch; also read by
//! `EDEN_UI_INGAME_SHOT`) draws Eden's weather with that condition (a
//! `/weather` name, e.g. `Heavy Rain`) already settled, since a shot's held
//! clock passes no time; unset or unknown, the weather is off
//! (`crate::map_weather::WEATHER_ENV`).

pub(crate) use crate::map_surface::{
    MapSurface, SKIP_ENV, SKY_ENV, Skip, skip, skip_setting, sky_enabled, sky_setting,
};
pub(crate) use crate::run_env::MAP_SHOT_ENV as SHOT_ENV;

mod overlay_shot;
pub(crate) mod shoot;

pub(crate) use crate::run_env::{CAMERA_ENV, SPAWN_ENV, parse_camera, parse_spawn};

/// The camera override as an eye and a direction. See [`parse_camera_eye`].
pub(crate) const CAMERA_EYE_ENV: &str = "EDEN_CAMERA_EYE";
/// The image size override, `WxH`. See [`parse_size`].
pub(crate) const SIZE_ENV: &str = "EDEN_SHOT_SIZE";

/// The pose a shot is taken from, whichever variable spelled it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShotCamera {
    /// `Orbit::new`'s focus, in game world space.
    pub(crate) focus: [f32; 3],
    /// `Orbit::new`'s yaw, radians.
    pub(crate) yaw: f32,
    /// `Orbit::new`'s pitch, radians.
    pub(crate) pitch: f32,
    /// `Orbit::new`'s arm length.
    pub(crate) distance: f32,
    /// The vertical field of view, radians; `None` keeps the viewer's.
    pub(crate) fov_y: Option<f32>,
}

/// The arm [`CameraEye::to_shot_camera`] puts the focus at. Any positive length
/// gives the same eye and direction; this one is short enough that `f32`
/// rounding of `focus + distance * direction` stays well under a world unit.
const EYE_ARM: f32 = 1_000.0;

/// `EDEN_CAMERA_EYE`, parsed: where the camera is and which way it looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CameraEye {
    /// The eye, game world space.
    pub(crate) eye: [f32; 3],
    /// The view direction, unit length.
    pub(crate) forward: [f32; 3],
    /// The vertical field of view, radians, if one was given.
    pub(crate) fov_y: Option<f32>,
}

impl CameraEye {
    /// The same camera as `Orbit::new`'s arguments.
    ///
    /// **No axis conversion.** A report of `GW::Camera`'s `position` and
    /// `normalize(look_at_target - position)` (a look-at with
    /// `up = (0, 0, -1)`) is in game world space,
    /// and Eden's world space **is** the game's. What remains is
    /// re-expressing a direction as the orbit's angles against
    /// `map_controls::map_basis` (`up = -Z`, yaw `0` = eye due north `+y`,
    /// yaw `π/2` = eye due east `+x`). The orbit's `eye_direction` points from
    /// the focus to the eye, i.e. `-forward`, and is defined as
    /// `cos(pitch)(cos(yaw) north + sin(yaw) east) + sin(pitch) up`, so
    ///
    /// ```text
    /// pitch = asin(-forward · up) = asin(forward.z)
    /// yaw   = atan2(-forward.x, -forward.y)
    /// focus = eye + EYE_ARM * forward
    /// ```
    ///
    /// A camera looking down (the game `+z` is down) has a positive pitch: the eye is
    /// lifted above the focus. `Orbit::new` clamps pitch to `±PITCH_LIMIT`
    /// (0.01 rad short of straight down), which no gameplay camera reaches.
    pub(crate) fn to_shot_camera(self) -> ShotCamera {
        let [fx, fy, fz] = self.forward;
        ShotCamera {
            focus: [
                self.eye[0] + EYE_ARM * fx,
                self.eye[1] + EYE_ARM * fy,
                self.eye[2] + EYE_ARM * fz,
            ],
            // Into `0..τ` as `Orbit` keeps it; `atan2` of a `-0.0` is `-π`.
            yaw: (-fx).atan2(-fy).rem_euclid(std::f32::consts::TAU),
            pitch: fz.clamp(-1.0, 1.0).asin(),
            distance: EYE_ARM,
            fov_y: self.fov_y,
        }
    }
}

/// `EDEN_CAMERA_EYE`: `x,y,z,fx,fy,fz[,fov]`, six or seven finite decimals.
///
/// The eye in game world space and a view direction, exactly as GWToolbox++'s
/// capture report writes `camera eye (x, y, z)  fwd (x, y, z)`. The direction
/// is normalised here: the report rounds it to two decimals, so it is only
/// nearly unit. The seventh value is the **vertical** field of view in
/// radians, which the report does not carry; the client derives it from the
/// diagonal option (see [`crate::map_controls`]).
///
/// # Errors
///
/// A sentence naming what was wrong: not six or seven numbers, a direction
/// too short to normalise, or a field of view outside `(0, π)`.
pub(crate) fn parse_camera_eye(text: &str) -> Result<CameraEye, String> {
    let values: Vec<f32> = text
        .split(',')
        .map(|part| {
            part.trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("{CAMERA_EYE_ENV}: {part:?} is not a finite number"))
        })
        .collect::<Result<_, _>>()?;
    let (eye, direction, fov_y) = match *values.as_slice() {
        [x, y, z, fx, fy, fz] => ([x, y, z], [fx, fy, fz], None),
        [x, y, z, fx, fy, fz, fov] => ([x, y, z], [fx, fy, fz], Some(fov)),
        _ => {
            return Err(format!(
                "{CAMERA_EYE_ENV} wants x,y,z,fx,fy,fz[,fov]; got {} values",
                values.len()
            ));
        }
    };
    if let Some(fov) = fov_y
        && !(fov > 0.0 && fov < std::f32::consts::PI)
    {
        return Err(format!(
            "{CAMERA_EYE_ENV}: fov {fov} is not a vertical field of view in (0, pi) radians"
        ));
    }
    let length = direction.iter().map(|v| v * v).sum::<f32>().sqrt();
    // The report prints the unit direction to two decimals, so anything far
    // from unit length is not one of its cameras.
    if !(0.5..=1.5).contains(&length) {
        return Err(format!(
            "{CAMERA_EYE_ENV}: the direction {direction:?} has length {length}, not about 1"
        ));
    }
    Ok(CameraEye {
        eye,
        forward: direction.map(|v| v / length),
        fov_y,
    })
}

/// The shot's camera from `EDEN_CAMERA` or `EDEN_CAMERA_EYE`, whichever is set.
///
/// # Errors
///
/// Both set, or the one set does not parse.
pub(crate) fn shot_camera(
    orbit: Option<&str>,
    eye: Option<&str>,
) -> Result<Option<ShotCamera>, String> {
    match (orbit, eye) {
        (Some(_), Some(_)) => Err(format!(
            "{CAMERA_ENV} and {CAMERA_EYE_ENV} are both set; they are two spellings of one camera"
        )),
        (Some(text), None) => {
            let (focus, yaw, pitch, distance) = parse_camera(text)?;
            Ok(Some(ShotCamera {
                focus,
                yaw,
                pitch,
                distance,
                fov_y: None,
            }))
        }
        (None, Some(text)) => Ok(Some(parse_camera_eye(text)?.to_shot_camera())),
        (None, None) => Ok(None),
    }
}

/// `EDEN_SHOT_SIZE`: `WxH`, both in `1..=8192`.
///
/// # Errors
///
/// A sentence naming what was wrong.
pub(crate) fn parse_size(text: &str) -> Result<[u32; 2], String> {
    let (w, h) = text
        .trim()
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("{SIZE_ENV} wants WxH, e.g. 1280x720; got {text:?}"))?;
    let side = |part: &str| {
        part.trim()
            .parse::<u32>()
            .ok()
            .filter(|v| (1..=8192).contains(v))
            .ok_or_else(|| format!("{SIZE_ENV}: {part:?} is not a side in 1..=8192"))
    };
    Ok([side(w)?, side(h)?])
}

/// The frame as a window shows it: every alpha forced to 255.
///
/// The readback keeps the framebuffer's alpha, which a swapchain present
/// ignores; left in, a PNG viewer would composite the haze-fogged water and
/// the cleared sky over a checkerboard, which is not what the window shows.
pub(crate) fn opaque(mut pixels: Vec<u8>) -> Vec<u8> {
    for texel in pixels.as_chunks_mut::<4>().0 {
        if let Some(alpha) = texel.get_mut(3) {
            *alpha = u8::MAX;
        }
    }
    pixels
}

/// Whether any pixel differs from the clear colour, which is what separates
/// "the map drew" from "the frame is empty". Quantised the way the target
/// stores the clear.
pub(crate) fn drew_something(pixels: &[u8], clear: [f32; 4]) -> bool {
    let q = |c: f32| {
        // `clear` is a straight colour in 0..=1; the saturating cast is the
        // UNORM store's own clamp.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a 0..=1 colour scaled to 0..=255 and rounded"
        )]
        let byte = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        byte
    };
    let clear = [q(clear[0]), q(clear[1]), q(clear[2])];
    pixels.as_chunks::<4>().0.iter().any(|texel| {
        texel
            .iter()
            .zip(clear)
            .any(|(have, want)| have.abs_diff(want) > 2)
    })
}

#[cfg(test)]
mod tests;
