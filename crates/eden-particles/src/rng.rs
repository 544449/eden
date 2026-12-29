//! The random stream every particle spawn draws from, and the two
//! samplers built on it.
//!
//! # Why this is not in `eden-math`
//!
//! This is not a random number generator Eden chose; it is the MSVC C runtime's
//! `rand()`, reproduced because the particle spawner's behaviour is
//! defined by the exact sequence of values it consumes and by **which draws
//! happen at all**. A better generator
//! would be a different simulation. That makes it a compatibility quirk,
//! which is what `eden-math` refuses and this crate exists for.
//!
//! # There are two game RNGs in Eden. Picking the wrong one is silent.
//!
//! [`eden_compat::ClientRandom`] has an **authored, per-zone seed** and drives foliage and
//! prop scatter. It *is* bit-exactly reproducible, because the seed is in the
//! archive — and reproducing it exactly is **required**, since the archive
//! ships no instance list and one divergent draw relocates every plant.
//!
//! [`MsvcRand`] — this one — is the C runtime's `rand()`, with a **global,
//! process-wide** state shared by every particle cloud, every lightning bolt
//! and the star and ring bursts. It is **not** reproducible against a
//! *retail run*, but see below: the reason is stream sharing, not randomness.
//!
//! Both now live in Eden. **The distinguishing question is what shares the stream: a
//! per-object authored seed ⇒ [`eden_compat::client_random`] ⇒ bit-exactness *required*; one
//! global stream shared across subsystems ⇒ `MsvcRand` ⇒ statistical equivalence only.**
//! Nothing scatter-related may use this module, and nothing particle-related may use
//! [`eden_compat::client_random`].
//!
//! # There is no seed to parse, and none is derived at load
//!
//! Neither the model file's cloud nor its emitter export carries a seed, so
//! **an emitter seed field in a parsed type would be invented** —
//! `eden_assets::particles::EmitterRecord` has none, deliberately.
//! Reproducibility here is a *behavioural* question, not a parsing one.
//!
//! # The generator
//!
//! The MSVC CRT's `rand()`: `x = x*0x343FD + 0x269EC3`, return
//! `(x >> 16) & 0x7FFF` (**15 bits**, `u01` scale `1/32767`).
//!
//! # What reproducing the generator does and does not buy
//!
//! It buys the ability to *test* the sampler's shape and the spawner's draw
//! discipline against a fixed sequence. It does **not** buy frame-for-frame
//! agreement with a running client, and nothing here should be read as
//! promising that: the stream is a single process-wide state shared between
//! every particle cloud, every lightning bolt and the star and ring burst
//! effects, and the number of draws per spawn is data-dependent
//! and unbounded (two rejection loops).
//!
//! **The seed is `1`**, the CRT's default. Its first draws are therefore
//! `41, 18467, 6334, …` — the sequence the
//! tests below already pin.
//!
//! So the generator is **deterministic from process start** and Eden's own
//! runs can legitimately be bit-deterministic. Statistical equivalence remains
//! the rule, because the *shared stream's draw order* depends on whole-process
//! frame timing, so only agreement with a **retail run** is unreachable — not
//! determinism itself.

//!
//! Design for statistical equivalence. Test against a pinned seed.

use eden_compat::table_math::table_sqrt;

use super::Range2f;

/// `rand()` as the Microsoft C runtime implements it.
///
/// ```text
/// state = state * 0x343FD + 0x269EC3;
/// return (state >> 16) & 0x7FFF;
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MsvcRand {
    state: u32,
}

impl MsvcRand {
    /// The LCG multiplier, `0x343FD`.
    pub const MULTIPLIER: u32 = 0x0003_43FD;

    /// The LCG increment, `0x269EC3`.
    pub const INCREMENT: u32 = 0x0026_9EC3;

    /// `RAND_MAX`. The output is 15 bits, so draws land in `0..=32767`
    /// **inclusive** — which means `u01()` can return exactly `1.0`.
    pub const MAX: u32 = 0x7FFF;

    /// What the MSVC CRT initialises `_holdrand` to when a thread's data
    /// block is created, and therefore the stream's start.
    pub const INITIAL_STATE: u32 = 1;

    /// A generator with an explicit state. `MsvcRand::new(MsvcRand::INITIAL_STATE)`
    /// is the MSVC start-of-thread stream.
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    /// The raw LCG state, for tests and for saving/restoring a stream.
    #[must_use]
    pub const fn state(self) -> u32 {
        self.state
    }

    /// One `rand()` call: advance the state, return the middle 15 bits.
    #[allow(
        clippy::should_implement_trait,
        reason = "named after the C function it reproduces; this is not an iterator"
    )]
    pub fn next(&mut self) -> u32 {
        self.state = self
            .state
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::INCREMENT);
        (self.state >> 16) & Self::MAX
    }

    /// `rand() / 32767.0f` — `u01`, closed on both ends.
    ///
    /// Not used directly by any spawn path: every call site folds the divide
    /// into a larger expression whose association matters (see [`Self::draw`]).
    /// Provided because the shape of the value is worth being able to name.
    pub fn unit(&mut self) -> f32 {
        #[allow(
            clippy::cast_precision_loss,
            reason = "0..=32767 is exactly representable in f32"
        )]
        let r = self.next() as f32;
        r / 32767.0
    }

    /// Draws a value from a [`Range2f`] as the game does:
    /// `min + (rand() * range) / 32767.0`, **and skips the draw entirely when
    /// `range` is zero**.
    ///
    /// Two things here are load-bearing and neither is obvious:
    ///
    /// 1. **The zero-range short-circuit is not an optimisation.** It removes
    ///    a `rand()` call, which shifts every subsequent value in the shared
    ///    stream. An implementation that always draws and then multiplies by
    ///    zero produces the right value and the wrong stream.
    /// 2. **The multiply comes before the divide**:
    ///    `((float)r * range) / 32767.0 + min`, not `min + range * (r /
    ///    32767.0)`. Those round differently.
    pub fn draw(&mut self, range: Range2f) -> f32 {
        if range.range == 0.0 {
            return range.min;
        }
        #[allow(
            clippy::cast_precision_loss,
            reason = "0..=32767 is exactly representable in f32"
        )]
        let r = self.next() as f32;
        (r * range.range) / 32767.0 + range.min
    }
}

/// `2 / 32767`, the constant that maps a 15-bit draw onto `[-1, 1]`.
pub const TWO_OVER_RAND_MAX: f32 = 6.103_702e-5;

/// The random sphere selection — **two entirely different
/// distributions**, selected by whether `range.min` is zero.
///
/// - **`min == 0`, `range != 0`: a uniform point in a solid ball** of radius
///   `range`, by rejection over the enclosing cube. Radial density therefore
///   goes as `r^2` — most points are near the surface — and the magnitude
///   varies.
/// - **`min != 0`: a uniform *direction*** (rejection over the unit ball, then
///   normalise) times a magnitude drawn uniformly from `[min, min+range]`.
/// - **both zero: the origin, and zero draws.**
///
/// The common authored case for `randomVelocity` is `min == 0`, so an
/// implementation that always normalises is visibly wrong for exactly the
/// case that occurs most.
///
/// # Draw discipline
///
/// Three draws per rejection iteration, assigned to `z`, `y`, `x` **in that
/// order**. The magnitude draw in the `min != 0` branch is a fourth, taken only
/// when `range != 0`. Expected iterations are `6/pi ~= 1.91`, so ~5.7 draws on
/// average, with no upper bound.
///
/// # Why the normalisation uses the table square root
///
/// The branch uses the 256-entry table square root
/// ([`eden_compat::table_math::table_sqrt`]), not a
/// hardware square root. It carries a systematic error of about +0.4 % (`table_sqrt(2.0)`
/// returns `1.419785` against a true `1.414214`), so every direction drawn
/// this way is slightly short or long of unit length in a way a real square
/// root would not reproduce.
#[allow(
    clippy::neg_cmp_op_on_partial_ord,
    reason = "the client's rejection tests are negated comparisons, so a NaN length keeps the sample rather than retrying; `partial_cmp` would change that"
)]
pub fn random_in_sphere(rng: &mut MsvcRand, range: Range2f) -> [f32; 3] {
    #[allow(
        clippy::cast_precision_loss,
        reason = "0..=32767 is exactly representable in f32"
    )]
    fn draw_unit_cube(rng: &mut MsvcRand, scale: f32, offset: f32) -> ([f32; 3], f32) {
        // Order matters: the first call's result lands in z, the last in x.
        let r0 = rng.next() as f32;
        let r1 = rng.next() as f32;
        let r2 = rng.next() as f32;
        let z = r0 * scale - offset;
        let y = r1 * scale - offset;
        let x = r2 * scale - offset;
        ([x, y, z], z * z + y * y + x * x)
    }

    if range.min != 0.0 {
        // Uniform direction, then a magnitude from the range.
        let (mut v, len2) = loop {
            let (v, len2) = loop {
                let (v, len2) = draw_unit_cube(rng, TWO_OVER_RAND_MAX, 1.0);
                if len2 != 0.0 {
                    break (v, len2);
                }
            };
            if !(len2 > 1.0) {
                break (v, len2);
            }
        };
        let length = table_sqrt(len2);
        v[0] /= length;
        v[1] /= length;
        v[2] /= length;
        let magnitude = rng.draw(range);
        // Divide first and multiply second, as two separate
        // roundings; do not fold them into one scale factor.
        [v[0] * magnitude, v[1] * magnitude, magnitude * v[2]]
    } else if range.range != 0.0 {
        // Uniform point in a solid ball of radius `range`.
        let radius = range.range;
        let scale = (radius + radius) / 32767.0;
        loop {
            let (v, len2) = draw_unit_cube(rng, scale, radius);
            // Reject while radius^2 < len2, i.e. keep len2 <= radius^2.
            if !(radius * radius < len2) {
                return v;
            }
        }
    } else {
        [0.0, 0.0, 0.0]
    }
}

/// The random hemisphere selection — a sphere sample flipped onto
/// the side of `axis`.
///
/// Draw once from [`random_in_sphere`], then negate the whole vector
/// if `dot(axis, v) < 0`. **A dot product of exactly zero keeps the vector
/// unflipped**, and the negation is written `0.0 - x`, which differs from `-x`
/// only in the sign of a zero. Consumes no extra draws.
///
/// Used only by emitter shape 2, with `axis` set to the model vertex's normal.
#[must_use]
pub fn random_in_hemisphere(rng: &mut MsvcRand, range: Range2f, axis: [f32; 3]) -> [f32; 3] {
    let v = random_in_sphere(rng, range);
    if axis[2] * v[2] + axis[0] * v[0] + axis[1] * v[1] < 0.0 {
        [0.0 - v[0], 0.0 - v[1], 0.0 - v[2]]
    } else {
        v
    }
}

#[cfg(test)]
// Comparisons here are against exact constants (zero, the table) or carry an
// explicit tolerance where the comment says so.
#[allow(clippy::float_cmp)]
mod tests {
    use super::{MsvcRand, TWO_OVER_RAND_MAX, random_in_hemisphere, random_in_sphere};
    use crate::Range2f;

    #[test]
    fn the_lcg_constants_are_msvc_rands() {
        // A golden sequence that passes under a wrong constant is worse than
        // no test, so pin the constants themselves as well as the output.
        assert_eq!(MsvcRand::MULTIPLIER, 0x0003_43FD);
        assert_eq!(MsvcRand::INCREMENT, 0x0026_9EC3);
        assert_eq!(MsvcRand::MAX, 0x7FFF);
        assert_eq!(TWO_OVER_RAND_MAX.to_bits(), (2.0_f32 / 32767.0).to_bits());
    }

    #[test]
    fn the_first_ten_draws_from_seed_one_are_the_msvc_sequence() {
        // The canonical MSVC `rand()` output for `_holdrand == 1`. This is
        // the assertion that distinguishes a correct port from one that has
        // the right constants but the wrong shift, mask, or state ordering:
        // taking `(s >> 16) & 0x7FFF` of the *pre*-update state, or masking
        // to 16 bits, or using a 31-bit output, all give different values
        // here while still "returning numbers".
        let mut rng = MsvcRand::new(MsvcRand::INITIAL_STATE);
        let drawn: Vec<u32> = (0..10).map(|_| rng.next()).collect();
        assert_eq!(
            drawn,
            vec![
                41, 18467, 6334, 26500, 19169, 15724, 11478, 29358, 26962, 24464
            ]
        );
        // And the state after those ten draws, which pins the update rule
        // independently of the output extraction.
        assert_eq!(rng.state(), 0xDF90_722B);
    }

    #[test]
    fn a_zero_range_draw_consumes_no_randomness() {
        // The single most consequential property in this file: an authored
        // zero removes a draw, so two clouds differing only in a zeroed field
        // desynchronise everything that draws after them.
        let mut rng = MsvcRand::new(1);
        let value = rng.draw(Range2f {
            min: 4.25,
            range: 0.0,
        });
        assert_eq!(value.to_bits(), 4.25_f32.to_bits());
        assert_eq!(
            rng.state(),
            1,
            "the generator must not have been advanced at all"
        );

        let mut rng = MsvcRand::new(1);
        let _ = rng.draw(Range2f {
            min: 4.25,
            range: 1.0,
        });
        assert_ne!(rng.state(), 1, "a non-zero range must consume one draw");
    }

    #[test]
    fn a_draw_lands_inside_its_range_including_both_endpoints() {
        let range = Range2f {
            min: -3.0,
            range: 8.0,
        };
        let mut rng = MsvcRand::new(99);
        for _ in 0..5_000 {
            let v = rng.draw(range);
            assert!((-3.0..=5.0).contains(&v), "{v} escaped [min, min+range]");
        }
    }

    /// A state whose next `rand()` is `target`.
    fn state_drawing(target: u32) -> u32 {
        (0..=u32::MAX)
            .find(|&s| MsvcRand::new(s).next() == target)
            .unwrap()
    }

    #[test]
    fn a_file_pair_is_min_and_max_so_its_draw_ends_at_the_max() {
        // The file's pair is `{min, max}`; the range keeps `max - min`.
        // With `{1.5, 2.0}` the width
        // (0.5), the max and the min all differ, and `max != 2 * min`, so a
        // reader that took the file's 2.0 as the width would end at 3.5.
        let range = Range2f::from_min_max(1.5, 2.0);
        assert_eq!(range, Range2f::new(1.5, 0.5));
        assert_eq!(range.max(), 2.0);
        assert_eq!(MsvcRand::new(state_drawing(0)).draw(range), 1.5);
        assert_eq!(
            MsvcRand::new(state_drawing(MsvcRand::MAX)).draw(range),
            2.0,
            "rand() == RAND_MAX lands exactly on the file's max"
        );
    }

    #[test]
    fn a_fully_zero_range_sphere_sample_is_the_origin_and_draws_nothing() {
        let mut rng = MsvcRand::new(1);
        let v = random_in_sphere(&mut rng, Range2f::default());
        assert_eq!(v, [0.0, 0.0, 0.0]);
        assert_eq!(rng.state(), 1);
    }

    #[test]
    fn a_zero_min_sphere_sample_fills_a_solid_ball_not_a_shell() {
        // min == 0 is the common authored case, and it is the one an
        // implementation that "just normalises" gets wrong: the radius must
        // vary across the whole ball, not sit on the surface.
        let radius = 2.0;
        let range = Range2f {
            min: 0.0,
            range: radius,
        };
        let mut rng = MsvcRand::new(2024);
        let mut near_centre = 0_u32;
        for _ in 0..4_000 {
            let v = random_in_sphere(&mut rng, range);
            let len2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
            assert!(len2 <= radius * radius + 1e-4, "escaped the ball: {len2}");
            if len2 < (radius * 0.5) * (radius * 0.5) {
                near_centre = near_centre.saturating_add(1);
            }
        }
        // Uniform in volume puts 1/8 of the samples inside half the radius.
        // A shell sampler would put none there at all.
        assert!(
            (300..=700).contains(&near_centre),
            "expected ~1/8 of 4000 samples inside r/2, got {near_centre}"
        );
    }

    #[test]
    fn a_nonzero_min_sphere_sample_is_a_direction_times_a_magnitude() {
        let range = Range2f {
            min: 3.0,
            range: 0.0,
        };
        let mut rng = MsvcRand::new(77);
        for _ in 0..2_000 {
            let v = random_in_sphere(&mut rng, range);
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            // The tolerance is wide on purpose: the normalisation uses
            // the table square root, whose ~0.4% error is a property to keep,
            // not a defect to tighten away.
            assert!(
                (2.94..=3.06).contains(&len),
                "magnitude {len} is not ~min when range == 0"
            );
        }
    }

    #[test]
    fn the_table_sqrt_bias_is_present_and_is_not_a_rounding_error() {
        // Guards the choice of `table_sqrt` over `f32::sqrt` in the direction
        // branch. If someone swaps in the real square root, magnitudes stop
        // being biased and this fails -- which is the point.
        let range = Range2f {
            min: 1.0,
            range: 0.0,
        };
        let mut rng = MsvcRand::new(5);
        let mut sum = 0.0_f64;
        let n = 2_000;
        for _ in 0..n {
            let v = random_in_sphere(&mut rng, range);
            sum += f64::from((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt());
        }
        let mean = sum / f64::from(n);
        assert!(
            mean < 0.999,
            "the table sqrt over-estimates lengths, so normalised vectors come out short; mean was {mean}"
        );
    }

    #[test]
    fn a_hemisphere_sample_never_opposes_its_axis_and_costs_no_extra_draws() {
        let range = Range2f {
            min: 1.0,
            range: 0.0,
        };
        let axis = [0.0, 0.0, 1.0];
        let mut a = MsvcRand::new(31);
        let mut b = MsvcRand::new(31);
        for _ in 0..1_000 {
            let v = random_in_hemisphere(&mut a, range, axis);
            let _ = random_in_sphere(&mut b, range);
            assert!(v[2] >= 0.0, "flipped onto the wrong side of the axis");
        }
        assert_eq!(
            a.state(),
            b.state(),
            "the hemisphere wrapper must consume exactly the sphere's draws"
        );
    }

    #[test]
    fn a_rejection_sample_consumes_a_variable_number_of_draws() {
        // The reason bit-exact replay is unreachable: the draw count per
        // spawn is not a constant, so a single differing authored field
        // shifts the whole stream.
        let range = Range2f {
            min: 0.0,
            range: 1.0,
        };
        let mut counts = std::collections::BTreeSet::new();
        let mut rng = MsvcRand::new(4);
        for _ in 0..200 {
            let before = rng.state();
            let _ = random_in_sphere(&mut rng, range);
            // Count how many draws were taken by replaying the LCG forward.
            let mut probe = MsvcRand::new(before);
            let mut n = 0_u32;
            while probe.state() != rng.state() {
                let _ = probe.next();
                n = n.saturating_add(1);
                assert!(n < 1_000, "runaway replay");
            }
            counts.insert(n);
        }
        assert!(
            counts.len() > 1,
            "expected a variable draw count from the rejection loop, saw only {counts:?}"
        );
        assert!(
            counts.iter().all(|n| n % 3 == 0),
            "the sampler draws three at a time: {counts:?}"
        );
    }
}
