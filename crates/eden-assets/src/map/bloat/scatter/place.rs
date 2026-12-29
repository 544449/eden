//! The client's prop placement at the bloat's precision, its placement writer
//! (capture half only) and the higher-mip-level prop intersection.
//!
//! # Precision
//!
//! | step | where it rounds |
//! |---|---|
//! | box, span | `f32(extent · 0.4f)`, `f32(box − 2r)`: single roundings, as `f32` |
//! | density | `density · n` (exact) against the draw |
//! | offsets | `draw · span + r` kept in `f64`; `x = f32((jx · extent + x0) + f32(xo))`, `y = f32((extent · jy + y0) + f32(yo))` |
//! | noise | [`eden_foliage::value_noise_f64`] |
//! | scale | `f32(1 + v·(u − 1))`, `f32(· 250)`, float-to-int, `f32(n · 0.004f)` |
//! | coarser-mip test | `f32(p − q)` per axis, `f32(dx² + dy²)` against `f32(f32(e + r)²)` |

use eden_compat::client_random::ClientRandom;
use eden_foliage::{CANDIDATE_SLOTS, Distribution, cell_seed, distribution_value_f64};

use super::ground::{PLACE_REJECT, normalize};
use super::{
    ChunkProp, ChunkSlot, MAX_MIP, Populate, ScatterError, World, ZonePlacement, chunk_size,
    round_i32, store,
};
use crate::map::ZoneLayer;

/// The placement's box: `extent · 0.4` (`0.4f` widened).
const BOX: f32 = 0.4;
/// The scale quantum's inverse.
const SCALE_STEPS: f64 = 250.0;
/// The scale quantum (`0.004f` widened).
const SCALE_STEP: f32 = 0.004;
/// The zone/chunk intersect: the zone covers the chunk (no containment test).
const CLASS_CONTAINS: u32 = 3;
/// Model flag: the prop sits on the zone's plane (`z` = its `place`).
const FLAG_ZONE_PLANE: u32 = 0x40;
/// The zones' transform's second vector on the flat and upright arms.
const DOWN: [f32; 3] = [0.0, 0.0, -1.0];
/// Model flag: upright (the transform's first arm; wins over the leans).
const FLAG_UPRIGHT: u32 = 0x8;
/// Model flag: lean onto the ground normal.
const FLAG_LEAN: u32 = 0x4;
/// Model flag: lean part way (`0.35 · n − (0, 0, 0.65)`, renormalised).
const FLAG_LEAN_SOFT: u32 = 0x20;
/// The soft lean's normal weight (`0.35f` widened).
const LEAN_WEIGHT: f32 = 0.35;
/// The soft lean's down bias (`0.65f` widened).
const LEAN_DOWN: f32 = 0.65;
/// The writer's yaw factor (`2π` as `f32`, widened).
const TURN: f64 = 6.283_185_482_025_146_5;
/// Model flag: never recorded.
const FLAG_NO_RECORD: u32 = 0x2;
/// Model flag: the scale draw is not doubled.
const FLAG_HALF_RANGE: u32 = 0x800;

/// One `{zone, layer, class}` entry the chunk populate hands the prop placement.
pub(super) struct Entry<'a> {
    /// The zone, by import index.
    pub zone: usize,
    /// The layer.
    pub layer: &'a ZoneLayer,
    /// The zone/chunk intersect's verdict.
    pub class: u32,
}

/// One chunk's placement (the prop placement): every entry reseeds and walks the
/// five shared slots. Returns what the chunk-props set stores; `record` is the
/// sink's "first time this chunk" (records are appended to `pop.out`).
#[allow(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "the prop placement statement for statement: its draw order is the specification"
)]
pub(super) fn place_props(
    world: &mut World<'_, '_>,
    pop: &mut Populate,
    m: u32,
    c: [i32; 2],
    entries: &[Entry<'_>],
    record: bool,
) -> Result<ChunkSlot, ScatterError> {
    let cell = f64::from(chunk_size(m));
    #[allow(
        clippy::cast_precision_loss,
        reason = "the client's int → float; exact"
    )]
    let (x0, y0) = (
        store(f64::from(c[0] as f32) * cell),
        store(f64::from(c[1] as f32) * cell),
    );
    let x1 = store(f64::from(x0) + cell);
    let extent = f64::from(store(f64::from(x1) - f64::from(x0)));
    let bx = store(extent * f64::from(BOX));
    let mut taken = [false; CANDIDATE_SLOTS];
    let mut slot_out = ChunkSlot::default();
    for e in entries {
        let Some((built, place)) = world.zones.get(e.zone).map(|z| (z.built, z.place)) else {
            continue;
        };
        let seed = u32::from(built.seed);
        let layer = e.layer;
        let r = layer.radius;
        let r64 = f64::from(r);
        let mut rng = ClientRandom::new(cell_seed(seed, m, c));
        let span = f64::from(store(f64::from(bx) - (r64 + r64)));
        #[allow(
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            reason = "the client's xor"
        )]
        let lattice = [(seed ^ c[0] as u32) as i32, (seed ^ c[1] as u32) as i32];
        let dist = Distribution::from_u32(u32::from(layer.distribution))
            .ok_or(ScatterError::Distribution(layer.distribution))?;
        for (slot, jitter) in world.tables.jitter.iter().enumerate() {
            if taken.get(slot).copied().unwrap_or(true) {
                continue;
            }
            let n = distribution_value_f64(world.tables, dist, lattice, &mut rng);
            if 1.0 < n {
                continue;
            }
            if f64::from(layer.density) * f64::from(n) < f64::from(rng.next_f32()) {
                continue;
            }
            let (xo, yo) = if matches!(dist, Distribution::Flat) {
                (span + r64, span + r64)
            } else {
                let xo = f64::from(rng.next_f32()) * span + r64;
                (xo, f64::from(rng.next_f32()) * span + r64)
            };
            let [px, py] = position(*jitter, extent, [x0, y0], [xo, yo]);
            if e.class != CLASS_CONTAINS && !built.bsp.contains_circle([px, py], r) {
                continue;
            }
            if m < MAX_MIP && coarser_hit(pop, [px, py], r, m, c)? {
                continue;
            }
            let pick = rng.next_f32();
            let count = layer.model_cdf.len();
            if count == 0 {
                return Err(ScatterError::NoModels);
            }
            let model = layer
                .model_cdf
                .iter()
                .position(|&edge| pick <= edge)
                .unwrap_or(count.saturating_sub(1));
            let flags = layer.model_flags.get(model).copied().unwrap_or(0);
            if world.ground.place_flags([px, py], r, place, flags)? & PLACE_REJECT != 0 {
                continue;
            }
            // The writer: the yaw draw always; off the ground mip the scale
            // draw unless the variance is zero, and the record.
            let yaw = store(f64::from(rng.next_f32()) * TURN);
            if m != 0 {
                let v = layer.scale_variance;
                #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
                let scale = if v == 0.0 {
                    1.0
                } else {
                    let mut u = rng.next_f32();
                    if flags & FLAG_HALF_RANGE == 0 {
                        u += u;
                    }
                    quantised_scale(v, u, world.rounding)
                };
                let radius = store(f64::from(scale) * f64::from(world.model_radius(layer, model)));
                #[allow(clippy::float_cmp, reason = "the client's compare with 0")]
                if record && flags & FLAG_NO_RECORD == 0 && radius != 0.0 {
                    pop.out.push(ZonePlacement {
                        name: usize::try_from(layer.model_name_base)
                            .unwrap_or(usize::MAX)
                            .saturating_add(model),
                        x: px,
                        y: py,
                        z: if flags & FLAG_ZONE_PLANE == 0 {
                            world.altitude.at([px, py])
                        } else {
                            place
                        },
                        b: second_vector(&world.ground, [px, py], flags, yaw)?,
                        flags,
                        radius,
                        scale,
                    });
                }
            }
            slot_out.props.push(ChunkProp {
                x: px,
                y: py,
                exclusion: layer.radius_secondary,
            });
            slot_out.mask |= 1 << slot;
            if let Some(t) = taken.get_mut(slot) {
                *t = true;
            }
        }
    }
    Ok(slot_out)
}

/// The zones' transform's second vector. Upright (`0x8`) or neither lean:
/// [`DOWN`]. A lean (`0x4`, else `0x20` softened): `n` = the ground normal (the
/// terrain geometry-normal query), `a = (cos yaw, sin yaw, 0)`, `t = norm(n ×
/// a)`, `u = norm(t × n)`, giving `(u.z, t.z, n.z)`; [`DOWN`] when `t` is zero.
fn second_vector(
    ground: &super::ground::Ground<'_>,
    p: [f32; 2],
    flags: u32,
    yaw: f32,
) -> Result<[f32; 3], ScatterError> {
    if flags & FLAG_UPRIGHT != 0 || flags & (FLAG_LEAN | FLAG_LEAN_SOFT) == 0 {
        return Ok(DOWN);
    }
    Ok(lean(ground.normal(p)?, flags & FLAG_LEAN == 0, yaw))
}

/// [`second_vector`]'s lean arms over the ground normal `n`; `soft` for the
/// `0x20` arm.
#[allow(
    clippy::many_single_char_names,
    reason = "the client's vectors n, a, t, u"
)]
fn lean(mut n: [f32; 3], soft: bool, yaw: f32) -> [f32; 3] {
    if soft {
        let k = f64::from(LEAN_WEIGHT);
        let [x, y, z] = n.map(f64::from);
        n = normalize([
            store(k * x),
            store(y * k),
            store(k * z - f64::from(LEAN_DOWN)),
        ]);
    }
    let w = f64::from(yaw);
    let t = normalize(cross(n, [store(w.cos()), store(w.sin()), 0.0]));
    #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
    if t.iter().all(|&v| v == 0.0) {
        return DOWN;
    }
    let u = normalize(cross(t, n));
    [u[2], t[2], n[2]]
}

/// The client's cross product: `a × b`, each component `f32(p − q)` of exact products.
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let [ax, ay, az] = a.map(f64::from);
    let [bx, by, bz] = b.map(f64::from);
    [
        store(ay * bz - az * by),
        store(az * bx - ax * bz),
        store(ax * by - ay * bx),
    ]
}

/// A candidate's position: the offsets `o` kept in `f64`, each stored
/// `f32` only when added, `x = f32((jx · extent + x0) + f32(ox))` and
/// `y = f32((extent · jy + y0) + f32(oy))`.
fn position(jitter: [f32; 2], extent: f64, origin: [f32; 2], o: [f64; 2]) -> [f32; 2] {
    [
        store((f64::from(jitter[0]) * extent + f64::from(origin[0])) + f64::from(store(o[0]))),
        store((extent * f64::from(jitter[1]) + f64::from(origin[1])) + f64::from(store(o[1]))),
    ]
}

/// The writer's scale: `t = f32(1 + v·(u − 1))`,
/// The float-to-int of `f32(t · 250)`, times `0.004f`, stored `f32`.
fn quantised_scale(v: f32, u: f32, rounding: super::IntensityRounding) -> f32 {
    let t = store(1.0 + f64::from(v) * (f64::from(u) - 1.0));
    let steps = round_i32(store(f64::from(t) * SCALE_STEPS), rounding);
    #[allow(clippy::cast_precision_loss, reason = "the client's int → f32 store")]
    let steps = f64::from(steps as f32);
    store(steps * f64::from(SCALE_STEP))
}

/// Whether `prop` lies within its layer's exclusion plus `r` of `p`
/// (the client's compare).
fn hit(p: [f32; 2], prop: &ChunkProp, r: f64) -> bool {
    let dx = f64::from(store(f64::from(p[0]) - f64::from(prop.x)));
    let dy = f64::from(store(f64::from(p[1]) - f64::from(prop.y)));
    let reach = f64::from(store(f64::from(prop.exclusion) + r));
    store(dx * dx + dy * dy) < store(reach * reach)
}

/// The higher-mip-level prop intersection: for each coarser mip,
/// the parent chunk (halved toward zero) — every prop the chunk map holds
/// for it — then, by the finer chunk's quadrant, one neighbour's prop: the
/// south neighbour's first prop when slot 0 is taken (quadrant 1), the west
/// neighbour's slot-1 prop by the client's index (quadrant 0).
#[allow(
    clippy::many_single_char_names,
    reason = "the client's point p, radius r, mip m and chunk c, x, y"
)]
fn coarser_hit(
    pop: &Populate,
    p: [f32; 2],
    r: f32,
    m: u32,
    c: [i32; 2],
) -> Result<bool, ScatterError> {
    let r = f64::from(r);
    let [mut x, mut y] = c;
    for mm in m.saturating_add(1)..=MAX_MIP {
        let quadrant = (x & 1) | ((y & 1) << 1);
        x = x.wrapping_div(2);
        y = y.wrapping_div(2);
        let Some(map) = pop.maps.get(usize::try_from(mm).unwrap_or(usize::MAX)) else {
            continue;
        };
        if let Some(slot) = map.props([x, y])?
            && slot.props.iter().any(|q| hit(p, q, r))
        {
            return Ok(true);
        }
        let neighbour = match quadrant {
            1 if map.range[1] < y => map
                .props([x, y.wrapping_sub(1)])?
                .filter(|s| s.mask & 1 != 0)
                .and_then(|s| s.props.first()),
            0 if map.range[0] < x => map
                .props([x.wrapping_sub(1), y])?
                .filter(|s| s.mask & 2 != 0)
                .and_then(|s| s.props.get(usize::from(s.mask & 1 != 0))),
            _ => None,
        };
        if neighbour.is_some_and(|q| hit(p, q, r)) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
