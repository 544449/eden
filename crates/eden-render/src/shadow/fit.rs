//! The light box: fitted to the visible receiver set, and folded into each
//! caster's model matrix.

use super::{
    cull::{KEEP_SLACK, SeenPart},
    math::{
        M4, V3, add, cross, dot, invert, length, mul_matrix, mul_point, narrow, narrow3, normalize,
        scale, sub, widen, widen_matrix,
    },
    settings::ShadowSettings,
    uniform::ShadowFrame,
};
use crate::terrain::pass::CameraRelative;

/// Fits the light box to the visible receiver set, one cascade.
///
/// 1. The 8 corners of the camera frustum between `near` and
///    `settings.distance`; the centre is their mean and the radius the
///    farthest corner. **The sphere, not the corners**, because its size does
///    not change when the camera turns, so neither does a texel's world size.
/// 2. The centre goes to light space and snaps to the texel grid (`floor`), so
///    the box moves in whole texels and a still surface keeps its texel: no
///    swimming as the camera walks. [`SunGrid`]: nor as the sun goes on.
/// 3. Depth runs from `radius + pull` toward the sun to `radius` away from it.
///
/// `sun_travel` is the sun's direction of travel, the client's
/// `(cos a, 0, sin a)`; one pointing up is flipped. `None` for a degenerate
/// camera or sun.
///
/// The corners are unprojected from `camera`'s own matrix rather than rebuilt
/// from a field of view: its fourth row is the view axis (`clip.w = z_view`,
/// `camera.rs`), so depth `d` along a corner ray is exact whatever projection
/// type built it.
#[must_use]
pub fn fit_sun_box(
    camera: &CameraRelative,
    near: f32,
    sun_travel: [f32; 3],
    settings: &ShadowSettings,
) -> Option<ShadowFrame> {
    let far = settings.distance.max(500.0).max(near * 2.0);
    let light = SunGrid::default().toward(sun_travel)?;
    fit_sun_slice(camera, [near, far], (&light, [0.0; 3]), settings, true)
}

/// The sun's axes: right and up across its light, and its travel.
type SunAxes = [V3; 3];

/// Where the texel grids stand in the world, from one fit to the next.
///
/// A grid turns with the sun. Were it to turn round the world's origin, a step
/// of the sun would shift it by many texels at a place far from there, and
/// every edge would crawl. It turns round the place where its box last stood.
/// That place lies on the grid, so a box that has moved on since shifts nothing
/// either. While the sun stands, so do the grids.
#[derive(Debug, Clone, Default)]
pub struct SunGrid {
    /// The sun of the last fit, and its axes.
    sun: Option<([f32; 3], SunAxes)>,
    /// What each box's grid turns round: the whole range's, then the cascades'.
    pivots: [V3; BOXES],
    /// Where each box last stood.
    stood: [V3; BOXES],
}

/// The whole range's box and the cascades'.
const BOXES: usize = MAX_CASCADES + 1;

impl SunGrid {
    /// The axes for `sun_travel`. The ones before are tilted to it, so the grid
    /// does not spin about the light; the first look along the world's Y.
    fn toward(&mut self, sun_travel: [f32; 3]) -> Option<SunAxes> {
        if let Some((sun, axes)) = self.sun
            && sun.map(f32::to_bits) == sun_travel.map(f32::to_bits)
        {
            return Some(axes);
        }
        let mut travel = normalize(widen(sun_travel))?;
        if travel[2] < 0.0 {
            travel = scale(travel, -1.0);
        }
        let tilted = self
            .sun
            .map(|(_, [right, ..])| sub(right, scale(travel, dot(right, travel))))
            .filter(|right| length(*right) > 0.5);
        let across = tilted.unwrap_or_else(|| {
            let up_hint = if travel[1].abs() < 0.95 {
                [0.0, 1.0, 0.0]
            } else {
                [0.0, 0.0, -1.0]
            };
            cross(up_hint, travel)
        });
        let right = normalize(across)?;
        let axes = [right, cross(travel, right), travel];
        if self.sun.is_some() {
            self.pivots = self.stood;
        }
        self.sun = Some((sun_travel, axes));
        Some(axes)
    }

    /// What the grid of `at`'s box turns round.
    fn pivot(&self, at: usize) -> V3 {
        self.pivots.get(at).copied().unwrap_or_default()
    }

    /// `at`'s box stands at `frame`'s.
    fn stands(&mut self, at: usize, frame: &ShadowFrame) {
        if let Some(stood) = self.stood.get_mut(at) {
            *stood = widen(frame.origin);
        }
    }
}

/// [`fit_sun_box`] for one view-depth slice `[near, far]`, run over the whole
/// range and by each cascade over its own split. The `last` cascade also
/// shades what its box holds past `far`. The texel grid goes through `pivot`.
#[must_use]
fn fit_sun_slice(
    camera: &CameraRelative,
    [near, far]: [f32; 2],
    (&[right, up, travel], pivot): (&SunAxes, V3),
    settings: &ShadowSettings,
    last: bool,
) -> Option<ShadowFrame> {
    let view_proj_wide = widen_matrix(camera.view_proj);
    let inverse = invert(view_proj_wide)?;
    let forward = normalize([
        view_proj_wide[0][3],
        view_proj_wide[1][3],
        view_proj_wide[2][3],
    ])?;
    let far = f64::from(far);
    let mut corners = slice_corners(&inverse, forward, [f64::from(near), far])?;
    let mut centre = [0.0_f64; 3];
    for corner in &corners {
        centre = add(centre, scale(*corner, 1.0 / 8.0));
    }
    let radius = corners
        .iter()
        .map(|corner| length(sub(*corner, centre)))
        .fold(0.0_f64, f64::max);
    // Rounded up to a whole unit: the unprojection's rounding moves the radius
    // by ~1e-4 as the camera turns, and the texel grid must not move with it.
    let radius = radius.ceil();
    if !(radius > 1.0 && radius.is_finite()) {
        return None;
    }

    let eye = widen(camera.camera_pos);
    let centre = add(eye, centre);
    let size = f64::from(settings.size.max(1));
    let texel = 2.0 * radius / size;
    let off = sub(centre, pivot);
    let cx = (dot(off, right) / texel).floor() * texel;
    let cy = (dot(off, up) / texel).floor() * texel;
    let cz = dot(off, travel);
    let off = add(add(scale(right, cx), scale(up, cy)), scale(travel, cz));
    let origin = add(pivot, off);

    let pull = f64::from(settings.pull).max(0.0);
    let zn = -radius - pull;
    let zf = radius;
    let depth = zf - zn;
    // Rows: right / r, up / r, l / depth with z = 0 at zn. Column-major out.
    let rows = [
        [right[0] / radius, right[1] / radius, right[2] / radius, 0.0],
        [up[0] / radius, up[1] / radius, up[2] / radius, 0.0],
        [
            travel[0] / depth,
            travel[1] / depth,
            travel[2] / depth,
            -zn / depth,
        ],
        [0.0, 0.0, 0.0, 1.0],
    ];
    // The slice's far side for the last cascade: the box's deepest point in view.
    let reach = if last {
        let along = |axis| dot(forward, axis);
        let across = radius * (along(right).abs() + along(up).abs());
        let lit = (along(travel) * zn).max(along(travel) * zf);
        (dot(sub(origin, eye), forward) + across + lit).max(far) / far
    } else {
        1.0
    };
    for (index, corner) in corners.iter_mut().enumerate() {
        let stretch = if index & 4 == 0 { 1.0 } else { reach };
        *corner = add(eye, scale(*corner, stretch));
    }
    let from_origin = corners.map(|corner| {
        let at = sub(corner, origin);
        [dot(at, right), dot(at, up), dot(at, travel)]
    });
    let slack = if last {
        radius * f64::from(KEEP_SLACK)
    } else {
        0.0
    };
    let margin = SEEN_TEXELS * texel + SEEN_SWAY + slack;
    let seen = SeenPart::of(&from_origin, &corners, margin);
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (c, column) in view_proj.iter_mut().enumerate() {
        for (r, slot) in column.iter_mut().enumerate() {
            *slot = rows
                .get(r)
                .and_then(|row| row.get(c))
                .map_or(0.0, |v| narrow(*v));
        }
    }
    Some(ShadowFrame {
        view_proj,
        origin: narrow3(origin),
        radius: narrow(radius),
        texel_world: narrow(texel),
        axes: [narrow3(right), narrow3(up), narrow3(travel)],
        depth: [narrow(zn), narrow(zf)],
        pancake: settings.pancake,
        seen,
    })
}

/// The corners of the view slice `[near, far]` from the eye, the near four
/// first; `None` for a matrix that is no view.
fn slice_corners(
    inverse: &[[f64; 4]; 4],
    forward: [f64; 3],
    [near, far]: [f64; 2],
) -> Option<[[f64; 3]; 8]> {
    let mut corners = [[0.0_f64; 3]; 8];
    for (index, corner) in corners.iter_mut().enumerate() {
        let ndc_x = if index & 1 == 0 { -1.0 } else { 1.0 };
        let ndc_y = if index & 2 == 0 { -1.0 } else { 1.0 };
        let depth_at = if index & 4 == 0 { near } else { far };
        let point = mul_point(inverse, [ndc_x, ndc_y, 0.5, 1.0]);
        if !(point[3].is_finite() && point[3].abs() > 1e-30) {
            return None;
        }
        let ray = scale([point[0], point[1], point[2]], 1.0 / point[3]);
        let along = dot(ray, forward);
        if along.is_nan() || along <= 1e-9 {
            return None;
        }
        *corner = scale(ray, depth_at / along);
    }
    Some(corners)
}

/// [`SeenPart`]'s margin: the texels a receiver's taps and bias reach past
/// it, at the widest spacing the weather asks for.
const SEEN_TEXELS: f64 = 8.0;

/// [`SeenPart`]'s margin: how far wind moves a caster out of its box, world
/// units.
const SEEN_SWAY: f64 = 48.0;

/// One cascade: its box, the view depth it hands over at, and its bias.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cascade {
    /// The slice's fitted box.
    pub frame: ShadowFrame,
    /// The view depth past which the next cascade takes over (`f32::MAX` on
    /// the last).
    pub far: f32,
    /// Where the blend band toward the next cascade starts.
    pub band: f32,
    /// The single map's biases scale by this: texel ratio times depth-range
    /// ratio (world units per texel are what the sliders were tuned in).
    pub bias_scale: f32,
}

/// The cascade count's ceiling.
pub const MAX_CASCADES: usize = 4;

/// The cascades: the whole-range box (the one the
/// biases were tuned in) and `settings.cascades` slices, split by the PSSM
/// blend of the logarithmic and uniform schemes over `[near, distance]`; each
/// slice after the first starts at its predecessor's blend band, so the band
/// lies in both boxes. One cascade is the single map. `grid` is kept from fit
/// to fit.
#[must_use]
pub fn fit_cascades(
    camera: &CameraRelative,
    near: f32,
    (sun_travel, grid): ([f32; 3], &mut SunGrid),
    settings: &ShadowSettings,
) -> Option<(ShadowFrame, Vec<Cascade>)> {
    let light = grid.toward(sun_travel)?;
    let whole = [near, settings.distance.max(500.0).max(near * 2.0)];
    let full = fit_sun_slice(camera, whole, (&light, grid.pivot(0)), settings, true)?;
    grid.stands(0, &full);
    let n = usize::try_from(settings.cascades)
        .unwrap_or(1)
        .clamp(1, MAX_CASCADES);
    if n == 1 {
        let only = Cascade {
            frame: full,
            far: f32::MAX,
            band: f32::MAX,
            bias_scale: 1.0,
        };
        return Some((full, vec![only]));
    }
    let far = f64::from(settings.distance.max(500.0).max(near * 2.0));
    let near_w = f64::from(near);
    let lambda = f64::from(settings.cascade_lambda.clamp(0.0, 1.0));
    let blend = f64::from(settings.cascade_blend.clamp(0.0, 0.5));
    let count = f64::from(u32::try_from(n).unwrap_or(1));
    let mut splits = vec![near_w; n.saturating_add(1)];
    for (i, split) in splits.iter_mut().enumerate().skip(1) {
        let f = f64::from(u32::try_from(i).unwrap_or(0)) / count;
        let lg = near_w * (far / near_w).powf(f);
        let un = near_w + (far - near_w) * f;
        *split = lambda * lg + (1.0 - lambda) * un;
    }
    // The last cascade alone reaches further.
    if let Some(last) = splits.last_mut() {
        *last = far.max(f64::from(settings.last_distance));
    }
    let full_depth = f64::from(full.depth[1] - full.depth[0]);
    let full_texel = f64::from(full.texel_world);
    let mut cascades = Vec::with_capacity(n);
    for c in 0..n {
        let start = if c == 0 {
            near_w
        } else {
            (splits.get(c).copied()? * (1.0 - blend)).max(near_w)
        };
        let end = splits.get(c.saturating_add(1)).copied()?;
        // Snapped (and biased, below) at its own side.
        let own = ShadowSettings {
            size: settings.cascade_size(c),
            ..*settings
        };
        let last = c.saturating_add(1) == n;
        let at = c.saturating_add(1);
        let slice = [narrow(start), narrow(end)];
        let frame = fit_sun_slice(camera, slice, (&light, grid.pivot(at)), &own, last)?;
        grid.stands(at, &frame);
        let depth = f64::from(frame.depth[1] - frame.depth[0]);
        let scale = f64::from(frame.texel_world) / full_texel * full_depth / depth;
        cascades.push(Cascade {
            frame,
            far: if last { f32::MAX } else { narrow(end) },
            band: if last {
                f32::MAX
            } else {
                narrow(end * (1.0 - blend))
            },
            bias_scale: if scale.is_finite() && scale > 0.0 {
                narrow(scale)
            } else {
                1.0
            },
        });
    }
    Some((full, cascades))
}

/// A frame's light matrix and origin widened once, for the
/// many placements [`WideLight::model_matrix`] folds against the same
/// frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct WideLight {
    light: M4,
    origin: [f32; 3],
}

impl WideLight {
    /// `frame`'s light matrix, widened.
    pub(super) fn of(frame: &ShadowFrame) -> Self {
        Self {
            light: widen_matrix(frame.view_proj),
            origin: frame.origin,
        }
    }

    /// `light * translate(-origin) * model` for this frame, folded in f64 so
    /// a model-local position never meets a world-sized translation in f32.
    pub(super) fn model_matrix(&self, model: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
        let mut shifted = widen_matrix(model);
        if let Some(translation) = shifted.get_mut(3) {
            for (slot, origin) in translation.iter_mut().zip(self.origin) {
                *slot -= f64::from(origin);
            }
        }
        let product = mul_matrix(&self.light, &shifted);
        let mut out = [[0.0_f32; 4]; 4];
        for (dst, src) in out.iter_mut().zip(product) {
            for (d, s) in dst.iter_mut().zip(src) {
                *d = narrow(s);
            }
        }
        out
    }

    /// The light clip `[x0, y0, x1, y1]` the world box `min`..`max` covers:
    /// exact for the box, as the light is orthographic (affine).
    pub(super) fn clip_rect(&self, min: [f32; 3], max: [f32; 3]) -> [f64; 4] {
        let mut mid = [0.0_f64; 3];
        let mut half = [0.0_f64; 3];
        for (k, origin) in self.origin.iter().enumerate() {
            let (lo, hi) = (
                min.get(k).copied().map_or(0.0, f64::from),
                max.get(k).copied().map_or(0.0, f64::from),
            );
            if let (Some(m), Some(h)) = (mid.get_mut(k), half.get_mut(k)) {
                *m = f64::midpoint(lo, hi) - f64::from(*origin);
                *h = (hi - lo).abs() * 0.5;
            }
        }
        let axis = |row: usize| -> (f64, f64) {
            let at = |c: usize| self.light.get(c).and_then(|col| col.get(row)).copied();
            let mut centre = at(3).unwrap_or(0.0);
            let mut reach = 0.0;
            for (k, (m, h)) in mid.iter().zip(half).enumerate() {
                let w = at(k).unwrap_or(0.0);
                centre += w * m;
                reach += w.abs() * h;
            }
            (centre - reach, centre + reach)
        };
        let (x0, x1) = axis(0);
        let (y0, y1) = axis(1);
        [x0, y0, x1, y1]
    }
}
