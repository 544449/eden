//! The CPU ray against a part's mesh, a sprite and a box.

use eden_math::v3::{cross, dot, sub};

/// One part's mesh as `MapProps::part` hands it over: `u16` triangle-list
/// indices, positions (and texcoord 0) inside each vertex; world space, or
/// model space under `transform` (a foliage placement, three 3x4 rows).
#[derive(Debug, Clone, Copy)]
pub struct Mesh<'a> {
    pub stride: usize,
    pub position_at: usize,
    pub uv_at: Option<usize>,
    pub vertices: &'a [u8],
    pub indices: &'a [u8],
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub transform: Option<[[f32; 4]; 3]>,
    /// A posed prop's template: model space under its instance's palette.
    pub skin: Option<Skin<'a>>,
}

/// A posed prop part's skin (`eden_client::props::animation`): one world-space
/// 3x4 per group, and where each vertex keeps its `u32` group index, clamped
/// to the last group as `mesh.vert` clamps it (none: all group 0).
#[derive(Debug, Clone, Copy)]
pub struct Skin<'a> {
    pub palette: &'a [[[f32; 4]; 3]],
    pub group_at: Option<usize>,
}

/// The nearest crossing of a ray with one mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// Distance along the (unit) ray.
    pub t: f32,
    /// Texcoord 0 at the crossing, when the vertex carries one.
    pub uv: Option<[f32; 2]>,
}

/// Slack on each box face, world units: a flat quad's box has zero depth.
const BOX_SLACK: f32 = 0.05;

/// The nearest crossing of `eye + t * dir` (`t > 0`) with `mesh`.
#[allow(
    clippy::many_single_char_names,
    reason = "corners a, b, c and barycentrics u, v, as in Moller-Trumbore"
)]
pub fn ray_mesh(eye: [f32; 3], dir: [f32; 3], mesh: &Mesh<'_>) -> Option<RayHit> {
    ray_box(eye, dir, mesh.min, mesh.max)?;
    let vertex = |index: usize| -> Option<usize> { index.checked_mul(mesh.stride) };
    let floats = |base: usize, at: usize, bytes: usize| -> Option<&[u8]> {
        let start = base.checked_add(at)?;
        mesh.vertices.get(start..start.checked_add(bytes)?)
    };
    let mut best: Option<RayHit> = None;
    for triangle in mesh.indices.as_chunks::<6>().0 {
        let corner = |k: usize| -> Option<usize> {
            let at = k.checked_mul(2)?;
            let pair = triangle.get(at..at.checked_add(2)?)?;
            vertex(usize::from(u16::from_le_bytes(pair.try_into().ok()?)))
        };
        let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
            continue;
        };
        let world = |base: usize, p: [f32; 3]| {
            let rows = match mesh.skin {
                Some(skin) => {
                    let group = skin
                        .group_at
                        .and_then(|at| floats(base, at, 4)?.try_into().ok())
                        .map_or(0, |word| {
                            usize::try_from(u32::from_le_bytes(word)).unwrap_or(usize::MAX)
                        });
                    skin.palette
                        .get(group.min(skin.palette.len().saturating_sub(1)))
                        .copied()
                }
                None => mesh.transform,
            };
            match rows {
                Some(rows) => {
                    rows.map(|r| r[0].mul_add(p[0], r[1].mul_add(p[1], r[2].mul_add(p[2], r[3]))))
                }
                None => p,
            }
        };
        let (Some(pa), Some(pb), Some(pc)) = (
            floats(a, mesh.position_at, 12).map(|p| world(a, vec3(p))),
            floats(b, mesh.position_at, 12).map(|p| world(b, vec3(p))),
            floats(c, mesh.position_at, 12).map(|p| world(c, vec3(p))),
        ) else {
            continue;
        };
        let Some((t, u, v)) = ray_triangle(eye, dir, pa, pb, pc) else {
            continue;
        };
        if best.is_some_and(|best| best.t <= t) {
            continue;
        }
        let uv = mesh.uv_at.and_then(|at| {
            let [ua, ub, uc] = [
                floats(a, at, 8).map(vec2)?,
                floats(b, at, 8).map(vec2)?,
                floats(c, at, 8).map(vec2)?,
            ];
            let w = 1.0 - u - v;
            Some([
                ua[0] * w + ub[0] * u + uc[0] * v,
                ua[1] * w + ub[1] * u + uc[1] * v,
            ])
        });
        best = Some(RayHit { t, uv });
    }
    best
}

/// The first `N` little-endian `f32`s of `bytes` (zero where it is short).
fn floats_of<const N: usize>(bytes: &[u8]) -> [f32; N] {
    let mut out = [0.0_f32; N];
    for (slot, word) in out.iter_mut().zip(bytes.as_chunks::<4>().0.iter()) {
        *slot = f32::from_le_bytes(*word);
    }
    out
}

fn vec3(bytes: &[u8]) -> [f32; 3] {
    floats_of::<3>(bytes)
}

fn vec2(bytes: &[u8]) -> [f32; 2] {
    floats_of::<2>(bytes)
}

/// Möller-Trumbore, two-sided: `(t, u, v)` with `t > 0`, barycentrics on
/// `b` and `c`.
#[allow(clippy::many_single_char_names, reason = "Moller-Trumbore's own names")]
fn ray_triangle(
    eye: [f32; 3],
    dir: [f32; 3],
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
) -> Option<(f32, f32, f32)> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(dir, e2);
    let inverse = dot(e1, p).recip();
    if !inverse.is_finite() {
        return None;
    }
    let s = sub(eye, a);
    let u = dot(s, p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inverse;
    (t > 0.0 && t.is_finite()).then_some((t, u, v))
}

/// The distance along a ray (unit `dir`) to a camera-facing sprite of side
/// `size` centred on `centre`, when the ray passes within the quad's
/// circumradius (`size / sqrt 2`, `scene::particles` `BILLBOARD` corners at
/// half the size); `None` when it misses or the sprite is behind the eye.
pub fn ray_sprite(eye: [f32; 3], dir: [f32; 3], centre: [f32; 3], size: f32) -> Option<f32> {
    let to = sub(centre, eye);
    let t = dot(to, dir);
    if t <= 0.0 {
        return None;
    }
    let off = sub(to, dir.map(|d| d * t));
    (dot(off, off).sqrt() <= size.abs() * std::f32::consts::FRAC_1_SQRT_2).then_some(t)
}

/// The `(enter, leave)` distances of a ray through a box, or `None`.
pub fn ray_box(eye: [f32; 3], dir: [f32; 3], min: [f32; 3], max: [f32; 3]) -> Option<(f32, f32)> {
    let mut enter = 0.0_f32;
    let mut leave = f32::INFINITY;
    for ((e, d), (lo, hi)) in eye.into_iter().zip(dir).zip(min.into_iter().zip(max)) {
        let (lo, hi) = (lo - BOX_SLACK, hi + BOX_SLACK);
        if d == 0.0 {
            if e < lo || e > hi {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo - e) / d, (hi - e) / d);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
        if enter > leave {
            return None;
        }
    }
    Some((enter, leave))
}
