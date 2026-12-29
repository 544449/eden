//! Which parts a record leaves out: the keep radius, the frustum, and why.

use super::fade::model_opacity;
use crate::scene::Scene;

impl Scene {
    /// For the triage capture: what the last record did with part
    /// `id`, from that record's camera; `None` for a dead handle or before
    /// the first record.
    #[must_use]
    pub fn part_verdict(&self, id: crate::scene::types::PartId) -> Option<PartVerdict> {
        let part = self.part(id)?;
        let (view_proj, eye) = self.last_view?;
        let opacity = model_opacity(eye, part);
        Some(
            match part_drop((self.vis.as_ref(), self.cull), part, (&view_proj, eye)) {
                Some(drop) => PartVerdict::Dropped(drop),
                None if opacity >= 1.0 && crate::scene::dx9s::translated(self.dx9s_on, part) => {
                    PartVerdict::Translated
                }
                None if opacity < 1.0 => PartVerdict::Faded(opacity),
                None => PartVerdict::Drawn,
            },
        )
    }
}

/// Why a part left a record's stage draws ([`Scene::part_verdict`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartDrop {
    /// Its hidden flag ([`Scene::set_hidden`]).
    Hidden,
    /// Its model opacity is 0 (the occluder fade, [`Scene::set_opacity`], a
    /// keep or prop fade at its end).
    Faded,
    /// It is an instanced part's template (drawn by its instance list).
    Instanced,
    /// The pipelines it is drawn with are still being built.
    Pending,
    /// Outside its keep radius.
    KeepRadius,
    /// The horizon cull's cells.
    VisCells,
    /// Outside the frustum.
    Frustum,
}

/// What the last record did with one part ([`Scene::part_verdict`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PartVerdict {
    /// Drawn by its stage program (or the prop program) at full opacity.
    Drawn,
    /// Drawn faded, at this opacity.
    Faded(f32),
    /// Drawn by its translated `DX9S` passes (a splice).
    Translated,
    /// Not drawn, and why.
    Dropped(PartDrop),
}

/// Whether `part`'s palette moves vertices outside the box it was loaded with,
/// so that the box says nothing of where it is on screen.
pub(super) fn leaves_box(part: &crate::scene::SubjectPart) -> bool {
    part.palette.is_some() && !part.posed_bounds
}

/// Whether `part` is wholly off the view of `view_proj`; never one that
/// [`leaves_box`].
pub(super) fn out_of_view(view_proj: &[f32; 16], part: &crate::scene::SubjectPart) -> bool {
    !leaves_box(part) && outside_frustum(view_proj, part.bounds.0, part.bounds.1)
}

/// Why `part` leaves the stage draws of a record from `eye` through
/// `view_proj` (in the order the record tests), under the scene's horizon
/// cull `vis` and frustum switch `cull`; `None` when it is drawn there (a part
/// drawn by its translated `DX9S` passes leaves later, as a splice).
pub(in crate::scene) fn part_drop(
    (vis, cull): (Option<&crate::scene::vis::VisPlanes>, bool),
    part: &crate::scene::SubjectPart,
    (view_proj, eye): (&[f32; 16], [f32; 3]),
) -> Option<PartDrop> {
    if part.hidden {
        return Some(PartDrop::Hidden);
    }
    if model_opacity(eye, part) <= 0.0 {
        return Some(PartDrop::Faded);
    }
    if !part.instances.is_empty() {
        return Some(PartDrop::Instanced);
    }
    if part.waits() {
        return Some(PartDrop::Pending);
    }
    // A prop-faded part's keep test is its ramp's (by its origin).
    if part.prop_fade.is_none() && !within_keep(eye, part.keep_radius, part.bounds) {
        return Some(PartDrop::KeepRadius);
    }
    // The horizon cull's normal plane (`scene::vis`).
    if !crate::scene::vis::shows(vis, part.vis_cells, crate::scene::VisPlane::Normal) {
        return Some(PartDrop::VisCells);
    }
    if cull && out_of_view(view_proj, part) {
        return Some(PartDrop::Frustum);
    }
    None
}

/// Whether a part with `keep` is inside it: the horizontal distance from
/// `eye` to its box centre, against the radius (none: always kept).
pub(in crate::scene) fn within_keep(
    eye: [f32; 3],
    keep: Option<f32>,
    (min, max): ([f32; 3], [f32; 3]),
) -> bool {
    let Some(radius) = keep else {
        return true;
    };
    let dx = f64::from(min[0]).midpoint(f64::from(max[0])) - f64::from(eye[0]);
    let dy = f64::from(min[1]).midpoint(f64::from(max[1])) - f64::from(eye[1]);
    let r = f64::from(radius);
    dx.mul_add(dx, dy * dy) < r * r
}

/// Whether every box centre inside `min..max` passes
/// [`within_keep`]: the box's farthest point is inside the radius, in
/// `within_keep`'s own arithmetic (monotone in each distance).
pub(in crate::scene) fn all_within_keep(
    eye: [f32; 3],
    keep: Option<f32>,
    (min, max): ([f32; 3], [f32; 3]),
) -> bool {
    let Some(radius) = keep else {
        return true;
    };
    let far = |k: usize| {
        let e = f64::from(eye.get(k).copied().unwrap_or(0.0));
        let lo = f64::from(min.get(k).copied().unwrap_or(f32::NAN));
        let hi = f64::from(max.get(k).copied().unwrap_or(f32::NAN));
        (lo - e).abs().max((hi - e).abs())
    };
    let (dx, dy) = (far(0), far(1));
    let r = f64::from(radius);
    dx.mul_add(dx, dy * dy) < r * r
}

/// Whether every box inside `min..max` passes
/// [`outside_frustum`]: the corner LEAST along each plane's normal is inside
/// it (`outside_frustum`'s sum is monotone in each coordinate, rounding
/// included, so a box inside this one has its farthest corner no lower).
pub(in crate::scene) fn inside_frustum(
    view_proj: &[f32; 16],
    min: [f32; 3],
    max: [f32; 3],
) -> bool {
    let planes = frustum_planes(view_proj);
    let [min_x, min_y, min_z] = min;
    let [max_x, max_y, max_z] = max;
    planes.iter().all(|&[px, py, pz, pw]| {
        let cx = if px >= 0.0 { min_x } else { max_x };
        let cy = if py >= 0.0 { min_y } else { max_y };
        let cz = if pz >= 0.0 { min_z } else { max_z };
        px.mul_add(cx, py.mul_add(cy, pz.mul_add(cz, pw))) >= 0.0
    })
}

/// Whether the world-space box `min..max` lies wholly outside the view of the
/// column-major `view_proj`: behind the eye, or past one of the four side
/// planes. **Conservative** -- it only answers `true` when every corner is on
/// the outside of one plane -- so a part it keeps may still be off screen, and
/// a part it drops cannot be on it.
///
/// The near and far planes are deliberately not tested: the far plane is the
/// client's 48,000 (`camera.rs`), which a map of +-36,864 barely reaches, and
/// `w >= 0` is the in-front test that holds under any depth convention.
///
/// FMA behind a runtime check only: on a CPU with
/// FMA the body runs compiled for it, its `mul_add`s single instructions
/// instead of the C runtime's `fmaf` calls; a fused multiply-add is exact
/// either way, so both give the same answer.
pub fn outside_frustum(view_proj: &[f32; 16], min: [f32; 3], max: [f32; 3]) -> bool {
    #[cfg(target_arch = "x86_64")]
    if crate::shadow::contact::fma_on() {
        // SAFETY: `fma_on` checked that this CPU has FMA, the only feature
        // `outside_frustum_fma` is compiled for.
        return unsafe { outside_frustum_fma(view_proj, min, max) };
    }
    outside_frustum_body(view_proj, min, max)
}

/// [`outside_frustum_body`] compiled with FMA.
///
/// # Safety
///
/// The CPU must have FMA ([`crate::shadow::contact::fma_on`]).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "fma")]
pub(super) unsafe fn outside_frustum_fma(
    view_proj: &[f32; 16],
    min: [f32; 3],
    max: [f32; 3],
) -> bool {
    outside_frustum_body(view_proj, min, max)
}

/// The five planes a box is tested against: left, right, bottom, top and
/// in-front.
#[allow(
    clippy::inline_always,
    reason = "inlined into the FMA-enabled caller, so the body is compiled with FMA"
)]
#[inline(always)]
fn frustum_planes(view_proj: &[f32; 16]) -> [[f32; 4]; 5] {
    // Column-major, so row r is (m[r], m[4+r], m[8+r], m[12+r]).
    let [a0, a1, _, a3, b0, b1, _, b3, c0, c1, _, c3, d0, d1, _, d3] = *view_proj;
    let (x, y, w) = ([a0, b0, c0, d0], [a1, b1, c1, d1], [a3, b3, c3, d3]);
    let combine = |sign: f32, row: [f32; 4]| {
        let [wx, wy, wz, ww] = w;
        let [rx, ry, rz, rw] = row;
        [
            sign.mul_add(rx, wx),
            sign.mul_add(ry, wy),
            sign.mul_add(rz, wz),
            sign.mul_add(rw, ww),
        ]
    };
    [
        combine(1.0, x),
        combine(-1.0, x),
        combine(1.0, y),
        combine(-1.0, y),
        w,
    ]
}

/// [`outside_frustum`]'s test.
#[allow(
    clippy::inline_always,
    reason = "inlined into the FMA-enabled caller, so the body is compiled with FMA"
)]
#[inline(always)]
pub(super) fn outside_frustum_body(view_proj: &[f32; 16], min: [f32; 3], max: [f32; 3]) -> bool {
    let planes = frustum_planes(view_proj);
    let [min_x, min_y, min_z] = min;
    let [max_x, max_y, max_z] = max;
    planes.iter().any(|&[px, py, pz, pw]| {
        // The box corner furthest along the plane's normal: if even that one
        // is outside, the whole box is.
        let cx = if px >= 0.0 { max_x } else { min_x };
        let cy = if py >= 0.0 { max_y } else { min_y };
        let cz = if pz >= 0.0 { max_z } else { min_z };
        px.mul_add(cx, py.mul_add(cy, pz.mul_add(cz, pw))) < 0.0
    })
}

#[cfg(all(test, target_arch = "x86_64"))]
mod fma_tests {
    use super::{outside_frustum_body, outside_frustum_fma};
    use crate::shadow::contact::fma_on;

    /// **The FMA-compiled `outside_frustum` answers as the plain
    /// body does** (whose `mul_add`s are the C runtime's `fmaf`) over 20,000
    /// random view matrices and boxes at three scales. **Skipped (passes
    /// without testing) on a CPU without FMA**, where only the plain body
    /// can run.
    ///
    /// Fails on: an FMA body that is not the plain body's arithmetic.
    #[test]
    fn the_fma_frustum_test_answers_as_the_plain_one() {
        if !fma_on() {
            return;
        }
        let mut seed = 0xF2_0057_u64;
        let mut next = move || {
            seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            #[expect(clippy::cast_precision_loss, reason = "a test's random fraction")]
            let unit = ((z ^ (z >> 31)) >> 11) as f32 / (1_u64 << 53) as f32;
            unit * 2.0 - 1.0
        };
        let mut dropped = 0_u32;
        for at in 0..20_000_u32 {
            let scale = [1.0_f32, 100.0, 10_000.0][usize::try_from(at % 3).expect("small")];
            let view_proj: [f32; 16] = std::array::from_fn(|_| next() * 2.0);
            let a: [f32; 3] = std::array::from_fn(|_| next() * scale);
            let b: [f32; 3] = std::array::from_fn(|_| next() * scale);
            let min = std::array::from_fn(|k| a[k].min(b[k]));
            let max = std::array::from_fn(|k| a[k].max(b[k]));
            let plain = outside_frustum_body(&view_proj, min, max);
            // SAFETY: `fma_on` returned true above.
            let fused = unsafe { outside_frustum_fma(&view_proj, min, max) };
            assert_eq!(fused, plain, "{view_proj:?} {min:?} {max:?}");
            dropped += u32::from(plain);
        }
        assert!(
            dropped > 1_000 && dropped < 19_000,
            "both answers exercised: {dropped}"
        );
    }
}
