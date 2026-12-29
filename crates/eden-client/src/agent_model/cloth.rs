//! The cloth simulation: the client's cloth advance and
//! geometry output, per agent instance, over a model's
//! cloth pieces (`eden_assets::model::cloth_record`).
//!
//! Position Verlet at a fixed 30 Hz, Gauss–Seidel distance constraints
//! (the client's distance constraints, sorted by vertex pair),
//! bone-riding obstacles, the locked prefix
//! re-stamped from the skin after every iteration; the output lerps the
//! last two steps and re-bases the anchor to this frame
//! (`palette[0] * inverse(lerp(anchor))`).
//!
//! The force is the cloth animate's: the map's wind (`crate::map_content::wind`)
//! divided by the piece's scale, plus gravity times it. LOD 1
//! ([`ClothSim::set_lod`]) simulates the record's reduced prefix under its
//! own constraint set, as the client's far cloth does.
//!
//! Deviation: the client's cloth animation divides by the record's scale
//! unguarded (its advance's own `scale == 0 -> 1e-8` guards only the drag
//! term), so a scale of 0 (or a non-finite one) makes the client's force NaN or
//! infinite and its cloth NaN. Eden holds such a piece rigid on its skin
//! instead, with one `warn!` ([`ClothSim::advance`]).

#![allow(
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    reason = "3x4 matrix and Vec3 math on fixed-size arrays (indices 0..3, 0..4),               named as the client's formulas"
)]

use eden_assets::model::cloth_record::{ClothRecord, ObstacleKind};

use tracing::warn;

use crate::props::animation::PaletteRows;

/// The fixed step, seconds.
const STEP: f32 = 0.033_333_335;
/// `STEP²` as the integrator multiplies it.
const STEP_SQ: f32 = 0.001_111_111_3;
/// The `dt`, drag-length and zero-scale epsilon.
const EPS: f32 = 1e-8;
/// Squared anchor travel past which the cloth is moved rigidly.
const TELEPORT_SQ: f32 = 1600.0;
/// Gravity on `+Z` (the game's down), per unit of the piece's scale
/// (the cloth animate).
const GRAVITY: f32 = 980.0;
/// A matrix scale this close to 1 is unscaled.
const UNSCALED: f32 = 1e-5;

type Vec3 = [f32; 3];

/// One cloth piece's simulated state on one agent.
#[derive(Debug, Clone)]
pub struct ClothSim {
    cur: Vec<Vec3>,
    prev: Vec<Vec3>,
    /// Each LOD's constraints (set 0, set 1), sorted by pair, rest lengths
    /// at the current scale.
    edges: [Vec<(usize, usize, f32)>; 2],
    /// The LOD simulated: 1 runs the reduced prefix
    /// ([`ClothRecord::lod`]).
    lod: usize,
    /// Seconds until the next step.
    accum: f32,
    /// The anchor at the last step and the one before.
    anchor: PaletteRows,
    anchor_before: PaletteRows,
    /// The scale the rest lengths are at.
    scale: f32,
    /// Seed from the rest pose at the next step.
    reseed: bool,
    normals: Vec<Vec3>,
    normals_before: Vec<Vec3>,
    /// The rest normals the part's vertices carry (`cloth_part`).
    rest_normals: Vec<Vec3>,
    /// The force came out non-finite and was warned of (held rigid).
    held: bool,
}

const IDENTITY: PaletteRows = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

fn point(m: &PaletteRows, p: Vec3) -> Vec3 {
    let row = |r: &[f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
    [row(&m[0]), row(&m[1]), row(&m[2])]
}

fn direction(m: &PaletteRows, v: Vec3) -> Vec3 {
    let row = |r: &[f32; 4]| r[0] * v[0] + r[1] * v[1] + r[2] * v[2];
    [row(&m[0]), row(&m[1]), row(&m[2])]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn translation(m: &PaletteRows) -> Vec3 {
    [m[0][3], m[1][3], m[2][3]]
}

/// The client's max scale: the longest basis row.
pub(super) fn max_scale(m: &PaletteRows) -> f32 {
    let s = m
        .iter()
        .map(|r| r[0] * r[0] + r[1] * r[1] + r[2] * r[2])
        .fold(0.0_f32, f32::max)
        .sqrt();
    if (s - 1.0).abs() < UNSCALED { 1.0 } else { s }
}

/// The general 3x4 inverse.
fn invert(m: &PaletteRows) -> Option<PaletteRows> {
    let [a, b, c] = [m[0], m[1], m[2]];
    let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0]);
    if det.abs() < EPS {
        return None;
    }
    let inv = 1.0 / det;
    let r = [
        [
            (b[1] * c[2] - b[2] * c[1]) * inv,
            (a[2] * c[1] - a[1] * c[2]) * inv,
            (a[1] * b[2] - a[2] * b[1]) * inv,
        ],
        [
            (b[2] * c[0] - b[0] * c[2]) * inv,
            (a[0] * c[2] - a[2] * c[0]) * inv,
            (a[2] * b[0] - a[0] * b[2]) * inv,
        ],
        [
            (b[0] * c[1] - b[1] * c[0]) * inv,
            (a[1] * c[0] - a[0] * c[1]) * inv,
            (a[0] * b[1] - a[1] * b[0]) * inv,
        ],
    ];
    let t = translation(m);
    let row = |k: usize| {
        let [x, y, z] = r[k];
        [x, y, z, -(x * t[0] + y * t[1] + z * t[2])]
    };
    Some([row(0), row(1), row(2)])
}

fn compose(a: &PaletteRows, b: &PaletteRows) -> PaletteRows {
    let cell = |i: usize, j: usize| {
        a[i][0] * b[0][j]
            + a[i][1] * b[1][j]
            + a[i][2] * b[2][j]
            + if j == 3 { a[i][3] } else { 0.0 }
    };
    [0, 1, 2].map(|i| [0, 1, 2, 3].map(|j| cell(i, j)))
}

fn lerp_rows(a: &PaletteRows, b: &PaletteRows, t: f32) -> PaletteRows {
    [0, 1, 2].map(|i| [0, 1, 2, 3].map(|j| crate::lerp::lerp(a[i][j], b[i][j], t)))
}

fn lerp(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    crate::lerp::lerp3(a, b, t)
}

impl ClothSim {
    /// A piece at rest, seeded from its rest pose at the first step.
    #[must_use]
    pub fn new(record: &ClothRecord) -> Self {
        let sorted = |set: &[(u16, u16, f32)]| {
            let mut edges: Vec<(usize, usize, f32)> = set
                .iter()
                .map(|&(a, b, r)| (usize::from(a), usize::from(b), r))
                .collect();
            edges.sort_by_key(|&(a, b, _)| (a, b));
            edges
        };
        let set1 = record
            .lod
            .as_ref()
            .map_or_else(Vec::new, |lod| sorted(&lod.constraints));
        let normals = crate::geometry::cloth_part::normals(&record.positions, &record.indices);
        Self {
            cur: record.positions.clone(),
            prev: record.positions.clone(),
            edges: [sorted(&record.constraints), set1],
            lod: 0,
            accum: 0.0,
            anchor: IDENTITY,
            anchor_before: IDENTITY,
            scale: 1.0,
            reseed: true,
            normals_before: normals.clone(),
            rest_normals: normals.clone(),
            normals,
            held: false,
        }
    }

    /// The part's palette this frame: [`ClothSim::output`] as one matrix
    /// per vertex ([`vertex_palette`]).
    #[must_use]
    pub fn part_palette(&self, record: &ClothRecord, palette: &[PaletteRows]) -> Vec<PaletteRows> {
        let mut rows = vertex_palette(
            &record.positions,
            &self.rest_normals,
            &self.output(record, palette),
        );
        // At LOD 1 the part draws the reduced triangles only, over the
        // prefix; the rows past it are never read and repeat the anchor.
        let anchor = palette.first().copied().unwrap_or(IDENTITY);
        rows.resize(record.positions.len(), anchor);
        rows
    }

    /// The force the cloth animate hands the piece: `wind / scale`, plus
    /// gravity times its scale on `z`.
    #[must_use]
    pub fn force(record: &ClothRecord, wind: Vec3) -> Vec3 {
        let s = record.scale;
        [wind[0] / s, wind[1] / s, s * GRAVITY + wind[2] / s]
    }

    /// Whether [`ClothSim::advance`] by `dt` steps the piece and reads its
    /// palette: its accumulator runs out. Otherwise `advance` moves the
    /// accumulator only, and any palette does.
    #[must_use]
    pub fn due(&self, dt: f32) -> bool {
        let waits = dt < EPS && !self.reseed;
        let left = self.accum - dt;
        !waits && left.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
    }

    /// Advances by `dt` seconds under `palette` (the piece's group
    /// matrices this frame, world) with obstacles placed by `bone`, in the
    /// map's `wind`. A non-finite force (record scale 0 or non-finite; the
    /// client goes NaN), or an anchor scaled to 0 that frame, holds the piece
    /// rigid on its skin: the locked vertices on their groups, the rest on the
    /// anchor.
    #[allow(
        clippy::too_many_lines,
        reason = "the client's one cloth step, in order"
    )]
    pub fn advance(
        &mut self,
        record: &ClothRecord,
        (dt, wind): (f32, Vec3),
        palette: &[PaletteRows],
        bone: &dyn Fn(u32) -> Option<PaletteRows>,
    ) {
        if dt < EPS && !self.reseed {
            return;
        }
        self.accum -= dt;
        if self.accum > 0.0 {
            return;
        }
        self.accum = (self.accum + STEP).max(0.0);
        let group = |k: usize| {
            record
                .groups
                .get(k)
                .and_then(|&g| group_matrix(palette, g))
                .copied()
        };
        let Some(anchor) = group(0) else {
            return;
        };
        // An anchor scaled to (nearly) 0 never becomes the stored scale: the
        // rest lengths rescaled through it would be 0, and the next ratio
        // `s / 0` would make them NaN for good. That frame holds rigid.
        let degenerate = max_scale(&anchor) < EPS;
        let mut reseeded = false;
        if self.reseed {
            self.anchor = anchor;
            self.anchor_before = anchor;
            self.scale = if degenerate { 1.0 } else { max_scale(&anchor) };
            if (self.scale - 1.0).abs() > EPS {
                for e in self.edges.iter_mut().flatten() {
                    e.2 *= self.scale;
                }
            }
            for (p, c) in self.prev.iter_mut().zip(&mut self.cur) {
                *p = point(&anchor, *p);
                *c = *p;
            }
            self.reseed = false;
            reseeded = true;
        }
        let d = sub(translation(&anchor), translation(&self.anchor));
        if dot(d, d) > TELEPORT_SQ {
            for (p, c) in self.prev.iter_mut().zip(&mut self.cur) {
                *p = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
                *c = *p;
            }
            reseeded = true;
        }
        self.anchor_before = if reseeded { anchor } else { self.anchor };
        self.anchor = anchor;
        let s = max_scale(&anchor);
        if !degenerate && (s - self.scale).abs() > EPS {
            let ratio = s / self.scale;
            for e in self.edges.iter_mut().flatten() {
                e.2 *= ratio;
            }
            self.scale = s;
        }
        let mut force = Self::force(record, wind);
        let travel = dot(d, d).sqrt();
        if !reseeded && travel > EPS {
            let speed = travel / -STEP;
            let divisor = if record.scale == 0.0 {
                EPS
            } else {
                record.scale
            };
            for (f, c) in force.iter_mut().zip(d) {
                *f += (speed * (c / travel)) / divisor;
            }
        }
        let force_finite = force.iter().all(|f| f.is_finite());
        if degenerate || !force_finite {
            if !force_finite && !self.held {
                warn!(scale = record.scale, "cloth force not finite; held rigid");
                self.held = true;
            }
            for (k, (c, rest)) in self.cur.iter_mut().zip(&record.positions).enumerate() {
                let m = if k < record.lock_count {
                    group(k)
                } else {
                    None
                };
                *c = point(&m.unwrap_or(anchor), *rest);
            }
            self.prev.clone_from(&self.cur);
            std::mem::swap(&mut self.normals, &mut self.normals_before);
            self.normals = crate::geometry::cloth_part::normals(&self.cur, self.indices(record));
            return;
        }
        // Integrate into the old buffer, then swap: `cur` is the new step.
        for (p, c) in self.prev.iter_mut().zip(&self.cur) {
            for k in 0..3 {
                p[k] = (c[k] + c[k] - p[k]) + force[k] * STEP_SQ;
            }
        }
        std::mem::swap(&mut self.prev, &mut self.cur);
        let locked: Vec<Vec3> = (0..record.lock_count)
            .map(|k| {
                let rest = record.positions.get(k).copied().unwrap_or_default();
                group(k).map_or(rest, |m| point(&m, rest))
            })
            .collect();
        for _ in 0..record.rigidness {
            self.relax();
            for o in &record.obstacles {
                if let Some(m) = bone(o.bone) {
                    self.collide(&m, o, record.lock_count);
                }
            }
            for (c, l) in self.cur.iter_mut().zip(&locked) {
                *c = *l;
            }
        }
        if reseeded {
            self.prev.clone_from(&self.cur);
        }
        std::mem::swap(&mut self.normals, &mut self.normals_before);
        self.normals = crate::geometry::cloth_part::normals(&self.cur, self.indices(record));
    }

    /// The triangles of the LOD simulated: the record's, or its LOD 1's.
    fn indices<'a>(&self, record: &'a ClothRecord) -> &'a [u16] {
        match (&record.lod, self.lod) {
            (Some(lod), 1) => &lod.indices,
            _ => &record.indices,
        }
    }

    /// The LOD simulated ([`Self::set_lod`]).
    #[must_use]
    pub const fn lod(&self) -> usize {
        self.lod
    }

    /// Switches to cloth LOD `lod` (the graphics cloth's change of LOD), clamped to the
    /// record's LODs: LOD 1 keeps the reduced prefix of the current and last
    /// step; back at LOD 0 every vertex past it is rebuilt in both from the
    /// barycentric table, `w0 * a + w1 * b + w2 * c` in `f32` left to right,
    /// over the LOD 1 positions. Normals follow the LOD's triangles.
    pub fn set_lod(&mut self, record: &ClothRecord, lod: usize) {
        let Some(reduced) = record.lod.as_deref() else {
            return;
        };
        let lod = lod.min(1);
        if lod == self.lod {
            return;
        }
        if lod == 1 {
            self.cur.truncate(reduced.vertex_count);
            self.prev.truncate(reduced.vertex_count);
        } else {
            let from = self.cur.clone();
            let at = |i: u16| from.get(usize::from(i)).copied().unwrap_or_default();
            for (w, [i0, i1, i2]) in &reduced.transitions {
                let (a, b, c) = (at(*i0), at(*i1), at(*i2));
                let p: Vec3 = std::array::from_fn(|k| w[0] * a[k] + w[1] * b[k] + w[2] * c[k]);
                self.cur.push(p);
                self.prev.push(p);
            }
        }
        self.lod = lod;
        self.normals = crate::geometry::cloth_part::normals(&self.cur, self.indices(record));
        self.normals_before.clone_from(&self.normals);
    }

    /// The distance constraints: one in-place pass in stored order.
    fn relax(&mut self) {
        let Some(edges) = self.edges.get(self.lod) else {
            return;
        };
        for &(i0, i1, r) in edges {
            let (Some(&a), Some(&b)) = (self.cur.get(i0), self.cur.get(i1)) else {
                continue;
            };
            let d = sub(b, a);
            let t = dot(d, d) + r * r;
            if t <= 0.0 || r <= 0.0 {
                continue;
            }
            let s = ((r + r) / t).min(1.0) * (t / (r + r) - r) * 0.5;
            if let Some(p) = self.cur.get_mut(i0) {
                *p = [p[0] + d[0] * s, p[1] + d[1] * s, p[2] + d[2] * s];
            }
            if let Some(p) = self.cur.get_mut(i1) {
                *p = [p[0] - d[0] * s, p[1] - d[1] * s, p[2] - d[2] * s];
            }
        }
    }

    /// One obstacle against the free particles.
    fn collide(
        &mut self,
        m: &PaletteRows,
        o: &eden_assets::model::cloth_record::ClothObstacle,
        locks: usize,
    ) {
        let a = point(m, o.a);
        let dir = direction(m, o.b);
        let len = dot(dir, dir).sqrt();
        let dir = if len > 0.0 { dir.map(|c| c / len) } else { dir };
        let r = max_scale(m) * o.radius;
        let push = |d2: f32| r / ((r * r + d2) / (r + r) + EPS);
        for p in self.cur.iter_mut().skip(locks) {
            match o.kind {
                ObstacleKind::Capsule => {
                    let v = sub(*p, a);
                    let t = dot(v, dir);
                    if t >= 0.0 {
                        let res = sub(v, dir.map(|c| c * t));
                        let d2 = dot(res, res);
                        if d2 < r * r {
                            let k = push(d2);
                            *p = [0, 1, 2].map(|i| a[i] + dir[i] * t + res[i] * k);
                        }
                    }
                }
                ObstacleKind::Plane => {
                    let c = dot(a, dir);
                    let v = dot(*p, dir);
                    if v < c {
                        *p = [0, 1, 2].map(|i| p[i] + dir[i] * (c - v));
                    }
                }
                ObstacleKind::Sphere => {
                    let v = sub(*p, a);
                    let d2 = dot(v, v);
                    if d2 < r * r {
                        let k = push(d2);
                        *p = [0, 1, 2].map(|i| a[i] + v[i] * k);
                    }
                }
            }
        }
    }

    /// The geometry output: every vertex's world position and normal this frame
    /// under `palette` — the locked ones skinned, the free ones lerped
    /// between the last two steps and re-based from the lerped anchor to
    /// this frame's (`palette[0] * inverse(lerp(anchor))`), soft-locked ones
    /// blended toward their skin by their weight.
    #[must_use]
    pub fn output(&self, record: &ClothRecord, palette: &[PaletteRows]) -> Vec<(Vec3, Vec3)> {
        let alpha = 1.0 - self.accum / STEP;
        let blended = lerp_rows(&self.anchor_before, &self.anchor, alpha);
        let now = palette.first().copied().unwrap_or(IDENTITY);
        let rebase = invert(&blended).map_or(IDENTITY, |inv| compose(&now, &inv));
        let skin = |k: usize| {
            let rest = record.positions.get(k).copied().unwrap_or_default();
            record
                .groups
                .get(k)
                .and_then(|&g| group_matrix(palette, g))
                .map_or(rest, |m| point(m, rest))
        };
        let soft = record.flags & eden_assets::model::cloth::FLAG_BLOCK_C_PER_VERTEX != 0;
        (0..self.cur.len())
            .map(|i| {
                let normal = lerp(
                    self.normals_before.get(i).copied().unwrap_or_default(),
                    self.normals.get(i).copied().unwrap_or_default(),
                    alpha,
                );
                let normal = direction(&rebase, normal);
                if i < record.lock_count {
                    return (skin(i), normal);
                }
                let sim = point(
                    &rebase,
                    lerp(
                        self.prev.get(i).copied().unwrap_or_default(),
                        self.cur.get(i).copied().unwrap_or_default(),
                        alpha,
                    ),
                );
                let w = record
                    .soft_locks
                    .get(i.saturating_sub(record.lock_count))
                    .copied()
                    .filter(|_| soft)
                    .unwrap_or(0.0);
                (lerp(sim, skin(i), w), normal)
            })
            .collect()
    }
}

/// Per-vertex palette rows placing the rest mesh at `out` (`cloth_part`'s
/// layout: vertex `i` is group `i`): the rotation taking the rest normal to
/// the output one, and the translation to the output position.
#[must_use]
pub fn vertex_palette(
    rest: &[Vec3],
    rest_normals: &[Vec3],
    out: &[(Vec3, Vec3)],
) -> Vec<PaletteRows> {
    rest.iter()
        .zip(rest_normals)
        .zip(out)
        .map(|((&r, &n0), &(p, n1))| {
            let rot = align(n0, n1);
            let rr = direction(&rot, r);
            let mut m = rot;
            for k in 0..3 {
                m[k][3] = p[k] - rr[k];
            }
            m
        })
        .collect()
}

/// The shortest rotation taking unit `a` to the direction of `b`.
fn align(a: Vec3, b: Vec3) -> PaletteRows {
    let lb = dot(b, b).sqrt();
    if lb <= 0.0 || dot(a, a) <= 0.0 {
        return IDENTITY;
    }
    let b = b.map(|c| c / lb);
    let v = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let c = dot(a, b);
    if c <= -1.0 + UNSCALED {
        // Opposite: a half turn about any axis orthogonal to `a`.
        let axis = if a[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let u = [
            a[1] * axis[2] - a[2] * axis[1],
            a[2] * axis[0] - a[0] * axis[2],
            a[0] * axis[1] - a[1] * axis[0],
        ];
        let lu = dot(u, u).sqrt();
        let u = u.map(|x| x / lu);
        return [0, 1, 2].map(|i| {
            [0, 1, 2, 3].map(|j| {
                if j == 3 {
                    0.0
                } else {
                    2.0 * u[i] * u[j] - if i == j { 1.0 } else { 0.0 }
                }
            })
        });
    }
    let k = 1.0 / (1.0 + c);
    let vx = [[0.0, -v[2], v[1]], [v[2], 0.0, -v[0]], [-v[1], v[0], 0.0]];
    [0, 1, 2].map(|i| {
        [0, 1, 2, 3].map(|j| {
            if j == 3 {
                return 0.0;
            }
            let sq: f32 = (0..3).map(|m| vx[i][m] * vx[m][j]).sum();
            (if i == j { 1.0 } else { 0.0 }) + vx[i][j] + sq * k
        })
    })
}

/// Group `group`'s matrix, past the end the last one, as both vertex shaders
/// clamp (`min(group, last)`). **OURS**: the client's geometry output indexes
/// without a check, and a model-space point in a world-space result is a
/// strip across the map.
fn group_matrix(palette: &[PaletteRows], group: u32) -> Option<&PaletteRows> {
    let last = palette.len().checked_sub(1)?;
    palette.get(usize::try_from(group).map_or(last, |g| g.min(last)))
}

#[cfg(test)]
mod tests;
