use super::{
    CANDIDATE_SLOTS, ClientRandom, Distribution, FoliageTables, LayerId, ScatterEntry, ScatterEnv,
    ScatterLayer, ScatteredProp, ZoneId, cell_seed, distribution_value, place_props, select_model,
    value_noise,
};

/// The tables these tests scatter with, made up here
/// (the client's are read from its executable at run time,
/// `FoliageTables::find`): 256 4-decimal values in `[0, 1)` and a
/// stratified jitter that is not the client's.
fn t() -> &'static FoliageTables {
    static TABLES: std::sync::OnceLock<FoliageTables> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let mut noise = [0.0; 256];
        for (i, v) in (0_u32..).zip(noise.iter_mut()) {
            *v = ((i * 7907 + 1234) % 10_000) as f32 / 10_000.0;
        }
        FoliageTables {
            noise,
            jitter: [[0.0, 0.2], [0.2, 0.4], [0.4, 0.6], [0.6, 0.8], [0.8, 0.0]],
        }
    })
}

#[test]
fn the_seed_mix_matches_the_expression() {
    // zone_seed ^ (mip << 12) ^ (cx << 24) ^ (cy << 20)
    assert_eq!(cell_seed(0, 0, [0, 0]), 0);
    assert_eq!(cell_seed(7, 0, [0, 0]), 7);
    assert_eq!(cell_seed(0, 1, [0, 0]), 0x0000_1000);
    assert_eq!(cell_seed(0, 0, [1, 0]), 0x0100_0000);
    assert_eq!(cell_seed(0, 0, [0, 1]), 0x0010_0000);
    assert_eq!(
        cell_seed(3, 2, [5, 9]),
        3 ^ 0x2000 ^ 0x0500_0000 ^ 0x0090_0000
    );
    // Negative chunk coordinates are reinterpreted, not sign-extended
    // into a wider type: the client shifts a raw 32-bit word.
    assert_eq!(cell_seed(0, 0, [-1, 0]), 0xff00_0000);
}

#[test]
fn value_noise_is_a_table_lookup_at_lattice_points() {
    // scale 1.0 with integer coords lands exactly on a lattice point, so
    // the bilinear blend must return the table entry unchanged.
    for y in 0..16_i32 {
        for x in 0..16_i32 {
            let got = value_noise(t(), x, y, 1.0);
            let want = t().noise[((y * 16) + x) as usize];
            assert_eq!(got.to_bits(), want.to_bits(), "noise({x}, {y}, 1.0)");
        }
    }
}

#[test]
fn value_noise_wraps_the_table_on_both_axes() {
    assert_eq!(
        value_noise(t(), 16, 16, 1.0).to_bits(),
        value_noise(t(), 0, 0, 1.0).to_bits()
    );
    assert_eq!(
        value_noise(t(), -16, 32, 1.0).to_bits(),
        value_noise(t(), 0, 0, 1.0).to_bits()
    );
}

/// Only `Uniform` costs a draw. This is the property that makes the
/// stream position depend on the *layer*, not just on how many
/// candidates were accepted.
#[test]
fn only_the_uniform_distribution_consumes_a_draw() {
    for (dist, expect_advance) in [
        (Distribution::Uniform, true),
        (Distribution::TwoOctave, false),
        (Distribution::DoubleNoise, false),
        (Distribution::ScaledNoise, false),
        (Distribution::Flat, false),
    ] {
        let mut rng = ClientRandom::new(12345);
        let before = rng.state();
        let _ = distribution_value(t(), dist, [3, 4], &mut rng);
        assert_eq!(
            rng.state() != before,
            expect_advance,
            "{dist:?} draw accounting"
        );
    }
}

#[test]
fn distribution_values_can_exceed_one_and_refuse_a_cell() {
    // The whole point of the noise arms: `2.5 * noise` reaches above 1.0,
    // which rejects the cell outright. Find a lattice point where it does.
    let mut rng = ClientRandom::new(1);
    let any_above_one = (0..64)
        .any(|i| distribution_value(t(), Distribution::ScaledNoise, [i, i * 3], &mut rng) > 1.0);
    assert!(
        any_above_one,
        "ScaledNoise never exceeded 1.0, so the patchiness mechanism is \
         not reproduced"
    );
}

#[test]
fn model_pick_selects_the_first_edge_not_exceeded() {
    let cdf = [0.25_f32, 0.5, 1.0];
    assert_eq!(select_model(0.0, &cdf), 0);
    assert_eq!(select_model(0.25, &cdf), 0);
    assert_eq!(select_model(0.26, &cdf), 1);
    assert_eq!(select_model(0.5, &cdf), 1);
    assert_eq!(select_model(0.9, &cdf), 2);
    assert_eq!(select_model(1.0, &cdf), 2);
    // Weights that do not reach the draw clamp to the last entry.
    assert_eq!(select_model(0.99, &[0.1, 0.2]), 1);
    assert_eq!(select_model(0.5, &[]), 0);
}

/// An environment that accepts everything, so the test observes the draw
/// order rather than the gates.
struct AcceptAll;
impl ScatterEnv for AcceptAll {
    fn zone_contains_circle(&self, _zone: ZoneId, _p: [f32; 2], _r: f32) -> bool {
        true
    }
    fn intersects_coarser_mip(&self, _p: [f32; 2], _r: f32, _m: u32, _c: [i32; 2]) -> bool {
        false
    }
    fn place_flags(&self, _p: [f32; 2], _r: f32, _pp: f32, _f: u32) -> u32 {
        0
    }
    fn ground_altitude(&self, _p: [f32; 2]) -> Option<f32> {
        Some(0.0)
    }
}

/// Rejects every candidate at the terrain gate, so no prop is placed but
/// the draws up to and including the model pick still happen.
struct RejectAtGate;
impl ScatterEnv for RejectAtGate {
    fn zone_contains_circle(&self, _zone: ZoneId, _p: [f32; 2], _r: f32) -> bool {
        true
    }
    fn intersects_coarser_mip(&self, _p: [f32; 2], _r: f32, _m: u32, _c: [i32; 2]) -> bool {
        false
    }
    fn place_flags(&self, _p: [f32; 2], _r: f32, _pp: f32, _f: u32) -> u32 {
        2
    }
    fn ground_altitude(&self, _p: [f32; 2]) -> Option<f32> {
        Some(0.0)
    }
}

const CDF: [f32; 2] = [0.5, 1.0];
const FLAGS: [u32; 2] = [0, 0];

fn layer(mip: u32, distribution: Distribution, scale_range: f32) -> ScatterLayer<'static> {
    ScatterLayer {
        mip,
        radius: 8.0,
        density: 1.0,
        scale_range,
        distribution,
        model_cdf: &CDF,
        model_flags: &FLAGS,
    }
}

fn entry(seed: u32, mip: u32, dist: Distribution, scale_range: f32) -> ScatterEntry<'static> {
    ScatterEntry {
        zone: ZoneId(0),
        zone_seed: seed,
        place_param: 0.0,
        chunk_class: 3,
        layer_id: LayerId(0),
        layer: layer(mip, dist, scale_range),
    }
}

fn scatter_once(entries: &[ScatterEntry<'_>], mip: u32) -> Vec<ScatteredProp> {
    let mut out = Vec::new();
    place_props(
        t(),
        mip,
        [0, 0],
        [0.0, 0.0, 96.0, 96.0],
        entries,
        &AcceptAll,
        &mut out,
    );
    out
}

/// The headline compatibility property: change the authored seed byte and
/// the whole field moves.
#[test]
fn a_different_zone_seed_produces_a_different_field() {
    let a = scatter_once(&[entry(3, 1, Distribution::Uniform, 0.25)], 1);
    let b = scatter_once(&[entry(4, 1, Distribution::Uniform, 0.25)], 1);
    assert_ne!(a, b, "the zone seed must steer the whole stream");
}

#[test]
fn ground_layers_never_vary_scale() {
    for p in scatter_once(&[entry(11, 0, Distribution::Uniform, 0.9)], 0) {
        assert_eq!(p.scale, 1.0, "mip 0 must keep scale 1.0");
    }
}

#[test]
fn a_zero_scale_range_skips_the_scale_draw() {
    // Two layers identical but for `scale_range`. The first prop's yaw is
    // drawn before the scale, so it must agree; if the scale draw were
    // taken unconditionally, later props would diverge.
    let varying = scatter_once(&[entry(21, 2, Distribution::Uniform, 0.5)], 2);
    let fixed = scatter_once(&[entry(21, 2, Distribution::Uniform, 0.0)], 2);
    assert!(!varying.is_empty() && !fixed.is_empty());
    assert_eq!(
        varying[0].yaw.to_bits(),
        fixed[0].yaw.to_bits(),
        "yaw is drawn before scale, so the first prop's yaw cannot depend \
         on whether a scale draw follows"
    );
    assert_eq!(fixed[0].scale, 1.0);
    assert!(
        varying.len() != fixed.len()
            || varying
                .iter()
                .zip(&fixed)
                .any(|(a, b)| a.yaw.to_bits() != b.yaw.to_bits()),
        "the extra scale draw must shift the stream for a later candidate"
    );
}

#[test]
fn the_flat_distribution_places_every_candidate_at_its_slot_offset() {
    let props = scatter_once(&[entry(5, 1, Distribution::Flat, 0.0)], 1);
    assert_eq!(props.len(), CANDIDATE_SLOTS, "Flat accepts every slot");
    for p in &props {
        let j = t().jitter[p.slot as usize];
        // radius + span, with span = 96*0.4 - 16 = 22.4
        let expected_x = (8.0 + 22.4_f32 + 0.0) + j[0] * 96.0;
        assert!(
            (p.position[0] - expected_x).abs() < 1e-3,
            "slot {} x = {}, expected {expected_x}",
            p.slot,
            p.position[0]
        );
    }
}

/// Slots are shared across entries within a cell, in the order given.
#[test]
fn a_taken_slot_is_skipped_by_later_entries() {
    let entries = [
        entry(5, 1, Distribution::Flat, 0.0),
        entry(6, 1, Distribution::Flat, 0.0),
    ];
    let props = scatter_once(&entries, 1);
    assert_eq!(
        props.len(),
        CANDIDATE_SLOTS,
        "the first entry takes all five slots; the second must find none"
    );
    let mut slots: Vec<u8> = props.iter().map(|p| p.slot).collect();
    slots.sort_unstable();
    assert_eq!(slots, [0, 1, 2, 3, 4]);
}

#[test]
fn a_gate_rejection_places_nothing() {
    let mut out = Vec::new();
    let n = place_props(
        t(),
        1,
        [0, 0],
        [0.0, 0.0, 96.0, 96.0],
        &[entry(9, 1, Distribution::Flat, 0.0)],
        &RejectAtGate,
        &mut out,
    );
    assert_eq!(n, 0);
    assert_eq!(out, []);
}

#[test]
fn a_plane_pinned_model_ignores_terrain() {
    struct NoTerrain;
    impl ScatterEnv for NoTerrain {
        fn zone_contains_circle(&self, _zone: ZoneId, _p: [f32; 2], _r: f32) -> bool {
            true
        }
        fn intersects_coarser_mip(&self, _p: [f32; 2], _r: f32, _m: u32, _c: [i32; 2]) -> bool {
            false
        }
        fn place_flags(&self, _p: [f32; 2], _r: f32, _pp: f32, _f: u32) -> u32 {
            0
        }
        fn ground_altitude(&self, _p: [f32; 2]) -> Option<f32> {
            None // every terrain query fails
        }
    }
    const PLANE_FLAGS: [u32; 2] = [0x40, 0x40];
    let e = ScatterEntry {
        zone: ZoneId(0),
        zone_seed: 2,
        place_param: -123.5,
        chunk_class: 3,
        layer_id: LayerId(0),
        layer: ScatterLayer {
            mip: 1,
            radius: 8.0,
            density: 1.0,
            scale_range: 0.0,
            distribution: Distribution::Flat,
            model_cdf: &CDF,
            model_flags: &PLANE_FLAGS,
        },
    };
    let mut out = Vec::new();
    place_props(
        t(),
        1,
        [0, 0],
        [0.0, 0.0, 96.0, 96.0],
        &[e],
        &NoTerrain,
        &mut out,
    );
    assert_eq!(out.len(), CANDIDATE_SLOTS);
    for p in &out {
        assert_eq!(p.position[2], -123.5, "0x40 must pin z to the zone plane");
    }
}

#[test]
fn yaw_stays_inside_one_turn() {
    for p in scatter_once(&[entry(31, 2, Distribution::Uniform, 0.3)], 2) {
        assert!(p.yaw > 0.0 && p.yaw < super::TAU_F32, "yaw {}", p.yaw);
    }
}

/// **Bit `0x800` halves the scale draw's range: the flagged model takes
/// `u`, the unflagged one `2u`, from the SAME draw.**
///
/// `Flat` at density `1.0` places all five slots and spends exactly four
/// draws per slot -- acceptance, model pick, yaw, scale -- whatever the
/// flags say, so both runs walk one stream and the expected `u` is read
/// straight off a second [`ClientRandom`] with the same seed. `scale_range` is
/// `0.3`, not a power of two, so `2u` cannot land on the same 1/250 tick
/// as `u` by aliasing.
///
/// Fails on the flag test inverted (`& 0x800 != 0`), the doubling dropped or
/// applied to both, or a scale draw taken from a different stream position for
/// one of the two flag values. `quantise_scale`'s own arithmetic is not pinned:
/// the expected values go through the same function, so this pins which `u`
/// reaches it, not what it does with it.
#[test]
fn the_half_range_flag_scales_the_same_draw_by_one_and_not_two() {
    const HALF: [u32; 2] = [0x800, 0x800];
    const FULL: [u32; 2] = [0, 0];
    const SEED: u32 = 29;
    const MIP: u32 = 2;
    const RANGE: f32 = 0.3;

    let run = |flags: &'static [u32; 2]| {
        let e = ScatterEntry {
            layer: ScatterLayer {
                model_flags: flags,
                ..layer(MIP, Distribution::Flat, RANGE)
            },
            ..entry(SEED, MIP, Distribution::Flat, RANGE)
        };
        scatter_once(&[e], MIP)
    };
    let half = run(&HALF);
    let full = run(&FULL);
    assert_eq!(half.len(), CANDIDATE_SLOTS, "Flat places every slot");
    assert_eq!(full.len(), CANDIDATE_SLOTS, "Flat places every slot");

    let mut rng = ClientRandom::new(cell_seed(SEED, MIP, [0, 0]));
    for slot in 0..CANDIDATE_SLOTS {
        let _accept = rng.next_f32();
        let _pick = rng.next_f32();
        let yaw = rng.next_f32() * super::TAU_F32;
        let u = rng.next_f32();
        let (h, f) = (&half[slot], &full[slot]);
        assert_eq!(
            (h.yaw.to_bits(), f.yaw.to_bits()),
            (yaw.to_bits(), yaw.to_bits()),
            "slot {slot}: both runs must be on the same draw, or the scale \
             comparison below compares two different u"
        );
        assert_eq!(
            h.scale.to_bits(),
            super::quantise_scale(RANGE, u).to_bits(),
            "slot {slot}: a 0x800 model takes u = {u} unscaled"
        );
        assert_eq!(
            f.scale.to_bits(),
            super::quantise_scale(RANGE, u + u).to_bits(),
            "slot {slot}: a model without 0x800 takes 2u = {}",
            u + u
        );
        // The fixture's premise: at this u the two readings really differ,
        // so a swapped flag cannot pass by coincidence.
        assert_ne!(
            h.scale.to_bits(),
            f.scale.to_bits(),
            "slot {slot}: u = {u} is too small to separate u from 2u"
        );
    }
}

#[test]
fn scale_is_quantised_to_250ths() {
    for p in scatter_once(&[entry(41, 2, Distribution::Uniform, 0.5)], 2) {
        let ticks = p.scale / 0.004;
        assert!(
            (ticks - ticks.round()).abs() < 1e-2,
            "scale {} is not a multiple of 0.004",
            p.scale
        );
    }
}

/// **The map-load noise rounds each bilinear row once**: `f32(a + (b − a)·f)`
/// with the difference and product in `f64`, against an independent
/// computation; over a lattice sweep it differs from the single-precision
/// [`value_noise`] somewhere. Fails on the rows rounded per operation, the
/// fractions not stored, or the blend's order.
#[test]
fn the_bloat_noise_rounds_each_row_once() {
    let table = |x: i32, y: i32| f64::from(t().noise[(((y & 15) * 16) + (x & 15)) as usize]);
    let mut differs = 0;
    for ix in -40..40 {
        for iy in [-7, 3, 29] {
            for scale in [0.5_f32, 0.125] {
                let fx = (f64::from(ix as f32) * f64::from(scale)) as f32;
                let fy = (f64::from(scale) * f64::from(iy as f32)) as f32;
                let (cx, cy) = (fx.floor() as i32, fy.floor() as i32);
                let rx = f64::from(fx - cx as f32);
                let ry = f64::from(fy - cy as f32);
                let row = |y: i32| {
                    let (a, b) = (table(cx, y), table(cx + 1, y));
                    f64::from((a + (b - a) * rx) as f32)
                };
                let (bottom, top) = (row(cy), row(cy + 1));
                let want = (bottom + (top - bottom) * ry) as f32;
                let got = super::value_noise_f64(t(), ix, iy, scale);
                assert_eq!(got.to_bits(), want.to_bits(), "({ix}, {iy}) at {scale}");
                differs += usize::from(got.to_bits() != value_noise(t(), ix, iy, scale).to_bits());
            }
        }
    }
    assert!(differs > 0, "the sweep never separates the precisions");
}
