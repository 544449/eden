//! The frustum-inverse and view matrices a pick ray is cast through, built
//! from Eden's camera.
//!
//! **Eden's, not the client's**: the client's stacks hold its own camera. The
//! shapes are the client's (`eden_render::camera`'s notes
//! on the transform frustum, whose only depth term is `1/zFar`):
//!
//! ```text
//! F = | w 0 0 0 | w, h: the far plane's half-extents (FitHeight:
//!     | 0 h 0 0 | h = zFar·tan(fov/2), w = aspect·h)
//!     | 0 0 zFar 0 | maps (x·s, y·s, s) to view space
//!
//! V = rows (right, up, forward | −row·eye) world → view
//! ```
//!
//! so the near point (`s = 2^-10`) sits `zFar / 1024` in front of the eye, and
//! the ray starts there. The basis is the one `eden_render::camera::view_ray`
//! uses, so the pick and the picture agree on which pixel is which.

use eden_compat::Mat3x4;
use eden_compat::pick::{Matrix, PickRay, ndc_from_pixel, pick_ray};
use eden_math::v3::{cross, dot, sub};

/// The camera a click was made through, game world space (`−Z` up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickCamera {
    /// The eye.
    pub eye: [f32; 3],
    /// What it looks at.
    pub target: [f32; 3],
    /// World up, `(0, 0, −1)` for the game.
    pub up: [f32; 3],
    /// The vertical field of view, radians.
    pub fov_y_radians: f32,
    /// Width over height.
    pub aspect: f32,
    /// The far plane (the client's is 48,000).
    pub far: f32,
}

impl PickCamera {
    /// `F`, the frustum inverse. `None` for a degenerate field of view,
    /// aspect or far plane.
    #[must_use]
    pub fn frustum(&self) -> Option<Mat3x4> {
        let h = self.far * (self.fov_y_radians * 0.5).tan();
        let w = self.aspect * h;
        [h, w, self.far]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
            .then_some([
                [w, 0.0, 0.0, 0.0],
                [0.0, h, 0.0, 0.0],
                [0.0, 0.0, self.far, 0.0],
            ])
    }

    /// `V`, world to view. `None` where the eye is the target or the view is
    /// along `up`.
    #[must_use]
    pub fn view(&self) -> Option<Matrix> {
        let forward = unit(sub(self.target, self.eye))?;
        let right = unit(cross(self.up, forward))?;
        let up = cross(forward, right);
        let row = |a: [f32; 3]| [a[0], a[1], a[2], -dot(a, self.eye)];
        Some(Matrix {
            rows: [row(right), row(up), row(forward)],
            flags: 0,
        })
    }

    /// The pick ray at `ndc` (`+y` up).
    #[must_use]
    pub fn ray(&self, ndc: [f32; 2]) -> Option<PickRay> {
        pick_ray(&self.frustum()?, &self.view()?, ndc)
    }

    /// The window pixel's NDC through the client's chain
    /// ([`ndc_from_pixel`]), for a game view covering a `window`-sized
    /// window at UI scale 1.
    #[must_use]
    pub fn pixel_ndc(pixel: [u32; 2], window: [u32; 2]) -> [f32; 2] {
        #[allow(clippy::cast_precision_loss, reason = "a window size, exact in f32")]
        let [w, h] = window.map(|v| v as f32);
        ndc_from_pixel(pixel, window, [w, h], [0.0, 0.0, w, h])
    }
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = dot(v, v).sqrt();
    (len.is_finite() && len > 0.0).then(|| [v[0] / len, v[1] / len, v[2] / len])
}
