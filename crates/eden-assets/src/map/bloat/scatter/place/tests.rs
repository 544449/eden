//! Unit tests for the prop placement's precision and the coarser-mip test.

#![allow(
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::float_cmp,
    reason = "test fixtures of known sizes; the client stores f32; exact compares"
)]

use std::collections::HashSet;

use eden_compat::client_random::ClientRandom;

use super::super::{ChunkMap, ChunkProp, ChunkSlot, IntensityRounding, Populate};
use super::{coarser_hit, position, quantised_scale, store};
use crate::map::WorldRect;

/// **A candidate's offsets stay in `f64` until each is added**
/// (`f32(o)` is added to `(jx · extent + x0)`). Fails on the offset rounded to
/// `f32` before the `+ r` (the `f32` form), or the origin added after the
/// jitter on `x` (the `y` association).
#[test]
fn a_candidate_keeps_its_offsets_in_f64() {
    let (span, r, extent) = (123.456_f32, 7.3_f32, 384.0_f64);
    let (jitter, origin) = ([0.6_f32, 0.8_f32], [-1536.0_f32, 2304.0_f32]);
    let mut rng = ClientRandom::new(1);
    let mut differs = 0;
    for _ in 0..2000 {
        let (u, v) = (rng.next_f32(), rng.next_f32());
        let o = [
            f64::from(u) * f64::from(span) + f64::from(r),
            f64::from(v) * f64::from(span) + f64::from(r),
        ];
        let got = position(jitter, extent, origin, o);
        let want_x = ((f64::from(jitter[0]) * extent + f64::from(origin[0]))
            + f64::from(o[0] as f32)) as f32;
        let want_y = ((extent * f64::from(jitter[1]) + f64::from(origin[1]))
            + f64::from(o[1] as f32)) as f32;
        assert_eq!(got.map(f32::to_bits), [want_x.to_bits(), want_y.to_bits()]);
        // The `f32` form every op rounding.
        #[allow(clippy::cast_possible_truncation, reason = "the f32 form")]
        let f32_rounded = (u * span + r + origin[0]) + jitter[0] * (extent as f32);
        differs += usize::from(got[0].to_bits() != f32_rounded.to_bits());
    }
    assert!(differs > 0, "the stream never separates the two forms");
}

/// **The scale is the float-to-int of `f32(t · 250)`, times `0.004`, with the map's
/// rounding**: `t = 1.25` gives exactly 312.5 steps, which the
/// two client generations round to 313 and 312. Fails on a rounding not the
/// map's, `· 0.004` as an `f64` constant, or the `t` not stored.
#[test]
fn the_scale_rounds_with_the_maps_generation() {
    let away = quantised_scale(0.5, 1.5, IntensityRounding::HalfAway);
    let even = quantised_scale(0.5, 1.5, IntensityRounding::HalfEven);
    assert_eq!(
        away.to_bits(),
        store(313.0 * f64::from(0.004_f32)).to_bits()
    );
    assert_eq!(
        even.to_bits(),
        store(312.0 * f64::from(0.004_f32)).to_bits()
    );
    assert_eq!(
        quantised_scale(0.25, 0.0, IntensityRounding::HalfAway),
        store(188.0 * f64::from(0.004_f32))
    );
}

/// A map with chunk maps for every mip, windows at the origin.
fn populate() -> Populate {
    let rect = WorldRect {
        min_x: -6144.0,
        min_y: -6144.0,
        max_x: 6144.0,
        max_y: 6144.0,
    };
    let mut maps: Vec<ChunkMap> = (0..=4)
        .map(|m| ChunkMap::new(rect, m, IntensityRounding::HalfAway, 1))
        .collect();
    for map in &mut maps {
        map.origin = [map.range[0], map.range[1]];
    }
    Populate {
        maps,
        recorded: HashSet::new(),
        out: Vec::new(),
    }
}

/// Puts `props` (in this order, `mask`) into mip `m`'s chunk `c`.
fn put(pop: &mut Populate, m: usize, c: [i32; 2], props: &[[f32; 2]], mask: u8) {
    let map = &mut pop.maps[m];
    let at = map.slot(c).expect("in the window");
    map.slots[at] = Some(ChunkSlot {
        props: props
            .iter()
            .map(|&[x, y]| ChunkProp {
                x,
                y,
                exclusion: 20.0,
            })
            .collect(),
        mask,
    });
}

/// **The parent chunk is halved toward zero**: chunk −1 at mip 2 has
/// parent 0 at mip 3, not −1 (a signed divide by 2). A prop within its
/// exclusion plus `r` hits; one just beyond does not. Fails on a floor halving
/// (`>> 1`), or `<=` for `<`.
#[test]
fn the_parent_chunk_is_halved_toward_zero() {
    let p = [-100.0, 100.0];
    let mut pop = populate();
    put(&mut pop, 3, [0, 0], &[[-100.0, 129.0]], 1);
    // 29 < 20 + 10: hit.
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [-1, 0]), Ok(true));
    let mut pop = populate();
    put(&mut pop, 3, [0, 0], &[[-100.0, 130.0]], 1);
    // 30 is not < 30.
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [-1, 0]), Ok(false));
    let mut pop = populate();
    put(&mut pop, 3, [-1, 0], &[[-100.0, 101.0]], 1);
    // Quadrant (1, 0) looks south, not west: -1 is never read.
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [-1, 0]), Ok(false));
}

/// **One neighbour by quadrant, by the client's index**: an even-even chunk
/// reads its parent's west neighbour's `props[mask & 1]` when slot 1 is
/// taken; an odd-even chunk its south neighbour's first prop when slot 0 is
/// taken; odd rows none. Fails when every neighbour prop is tested, the slot
/// bit is ignored or the index is taken by slot.
#[test]
fn one_neighbour_by_quadrant() {
    let p = [800.0, 800.0];
    // Chunk (2, 2) at mip 2 (quadrant 0): parent (1, 1); west neighbour
    // (0, 1). With slots 0 and 1 taken, the client reads props[1].
    let mut pop = populate();
    put(
        &mut pop,
        3,
        [0, 1],
        &[[805.0, 800.0], [5000.0, 5000.0]],
        0b11,
    );
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [2, 2]), Ok(false));
    let mut pop = populate();
    put(
        &mut pop,
        3,
        [0, 1],
        &[[5000.0, 5000.0], [805.0, 800.0]],
        0b11,
    );
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [2, 2]), Ok(true));
    // Slot 1 free: nothing read.
    let mut pop = populate();
    put(&mut pop, 3, [0, 1], &[[805.0, 800.0]], 0b01);
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [2, 2]), Ok(false));
    // Slot 1 alone: its prop is props[0].
    let mut pop = populate();
    put(&mut pop, 3, [0, 1], &[[805.0, 800.0]], 0b10);
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [2, 2]), Ok(true));
    // Chunk (3, 2) (quadrant 1): parent (1, 1); south neighbour (1, 0),
    // its first prop when slot 0 is taken.
    let mut pop = populate();
    put(&mut pop, 3, [1, 0], &[[805.0, 800.0]], 0b01);
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [3, 2]), Ok(true));
    let mut pop = populate();
    put(&mut pop, 3, [1, 0], &[[805.0, 800.0]], 0b10);
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [3, 2]), Ok(false));
    // Chunk (2, 3) (quadrant 2): no neighbour.
    let mut pop = populate();
    put(&mut pop, 3, [0, 1], &[[805.0, 800.0], [805.0, 800.0]], 0b11);
    assert_eq!(coarser_hit(&pop, p, 10.0, 2, [2, 3]), Ok(false));
}

use super::{DOWN, lean};

/// A normal tilted along `+x`: `(0.3, 0, −1)` normalised.
fn tilted() -> [f32; 3] {
    super::normalize([0.3, 0.0, -1.0])
}

/// **The lean's yaw vector is `(cos, sin, 0)`**. At yaw 0 on a normal tilted
/// along `x`, `t = n × (1, 0, 0)` has no `z`, so `B.y = 0` and `B.x` carries
/// the tilt. Fails on `(sin, cos, 0)`: there `B.y` is the tilt and `B.x` is 0.
#[test]
fn lean_yaw_vector_is_cos_then_sin() {
    let n = tilted();
    let b = lean(n, false, 0.0);
    assert_eq!(b[1], 0.0, "B.y = t.z = n.x·sin 0");
    assert!(b[0] > 0.1, "B.x = u.z carries the tilt: {b:?}");
    assert_eq!(b[2], n[2], "B.z is the normal's z");
}

/// **The soft lean (`0x20`) renormalises `0.35·n − (0, 0, 0.65)`**
/// (`f32` constants widened): its `B.z` is that
/// vector's `z`, nearer upright than the full lean's.
#[test]
fn lean_soft_arm_damps_the_normal() {
    let n = tilted();
    let full = lean(n, false, 0.0);
    let soft = lean(n, true, 0.0);
    let (x, z) = (0.35 * f64::from(n[0]), 0.35 * f64::from(n[2]) - 0.65);
    let want = z / (x * x + z * z).sqrt();
    assert!(
        (f64::from(soft[2]) - want).abs() < 5e-3,
        "{soft:?} vs {want}"
    );
    assert!(
        soft[2] < full[2],
        "soft is nearer (0, 0, -1): {soft:?} {full:?}"
    );
    assert!(soft[0].abs() < full[0].abs());
}

/// **`t = 0` keeps the upright vector** (the exact compare with 0 falls through to
/// the default arm): a vertical normal along the yaw direction.
#[test]
fn lean_zero_cross_is_upright() {
    assert_eq!(lean([1.0, 0.0, 0.0], false, 0.0), DOWN);
}
