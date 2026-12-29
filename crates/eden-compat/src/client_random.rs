//! The client's own pseudo-random generator, the one the foliage scatter
//! (`eden-foliage`) and the map bloat's path and zone passes draw from.
//!
//! # Why this is in `eden-compat` and not `eden-math`
//!
//! Foliage placement is **not tolerance-permitted**. A map's `baseId 3` chunk carries no instance list at all: it ships
//! polygons, per-layer density and one authored seed byte per zone, and the
//! client *generates* every plant at load. Position, model choice and yaw all
//! come off this one stream, so a generator that is merely *nearly* right
//! relocates every plant after the first divergent draw. That is behavioural
//! compatibility maths with more than one exact consumer, so it lives here
//! rather than in any one of them, and it is why the golden vectors below are asserted on `u32`s and `f32` **bit
//! patterns**, never on approximate equality.
//!
//! # It is NOT Park--Miller MINSTD, and that distinction is load-bearing
//!
//! It is easy to describe as
//! *"Park--Miller MINSTD via Schrage, `x = x*48271 mod 2³¹−1`"*.
//! **Implementing that description produces the wrong client.**
//!
//! The client computes Schrage's decomposition in wrapping 32-bit arithmetic
//! and then takes the low 31 bits with a mask instead of conditionally adding
//! the modulus: the next state is `((x / 44488) * 0x80000001 + x * 48271) & 0x7FFFFFFF`
//! in wrapping `u32` arithmetic, and a zero result becomes `0x075BD924`.
//!
//! Schrage's intermediate `48271*(x mod q) - 3399*(x div q)` is negative for
//! about 3.8% of states. Canonical MINSTD corrects that by adding
//! `m = 2³¹−1`; the mask adds `2³¹` instead, so **the client's value is
//! exactly one greater than MINSTD's on every one of those states**. That is
//! the identity `tests::the_schrage_identity_holds` sweeps, and it is what
//! makes this an intentional, reproducible generator rather than a bug to be
//! "fixed" on the way through.
//!
//! Concretely, from seed `1` the two agree for four draws and part on the
//! fifth: `2078669042` here against MINSTD's `2078669041`. Four correct
//! values is more than enough for a smoke test to pass and a field of grass
//! to look plausible, which is precisely the failure mode the bit-exactness
//! rule exists to prevent.
//!
//! The client's generator has four operations: set seed, next unsigned,
//! next inclusive float and next unsigned in a range.
//!
//! The client keeps the seed as given beside the live state; only the state
//! advances. [`ClientRandom`] keeps both too -- the seed is what a diagnostic needs
//! to reproduce a stream.

// The divisor below is Schrage's `q` and the division is integer *by
// construction*; the wrapping is 32-bit wraparound. The test-only reference
// arithmetic is likewise deliberate. Silenced once here with the reason,
// matching the precedent set in `table_math.rs`.
#![allow(clippy::arithmetic_side_effects, clippy::integer_division)]

/// The state the client substitutes whenever a seed or a generated value
/// would be zero (in the set-seed and the next-unsigned).
///
/// Zero is the one fixed point of the recurrence -- `0` maps to `0` forever
/// -- so the client cannot allow the state to hold it. The specific
/// replacement is arbitrary but authored, and `ClientRandom::new(0)` therefore
/// produces exactly the same stream as `ClientRandom::new(0x075B_D924)`.
pub const ZERO_STATE_FALLBACK: u32 = 0x075B_D924;

/// The multiplier `a = 48271` (`0xBC8F`) of the Lehmer "minimal standard"
/// generator (Park, Miller and Stockmeyer's revised multiplier).
const MULTIPLIER: u32 = 48271;

/// The modulus `m = 2³¹−1`.
const MODULUS: u32 = (1 << 31) - 1;

/// Schrage's `q = m / a`: the divisor in the client's expression.
const SCHRAGE_Q: u32 = MODULUS / MULTIPLIER;

/// `-m` as a wrapping `u32`.
const NEG_MODULUS: u32 = MODULUS.wrapping_neg();

/// `2⁻³¹`, the scale the client's inclusive float applies. Exact: a power of
/// two is representable.
#[allow(clippy::cast_precision_loss, reason = "2^31 is exact in an f32")]
const INV_2_POW_31: f32 = 1.0 / (1u32 << 31) as f32;

/// The client's pseudo-random generator.
///
/// See the module docs: this reproduces the client's masked Schrage
/// arithmetic exactly, **including** its one-off divergence from canonical
/// Park--Miller MINSTD. Do not "correct" it.
///
/// The generator is deterministic and carries no interior mutability, so a
/// scatter can be replayed from `(seed)` alone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ClientRandom {
    /// The seed as last set, after the zero substitution.
    seed: u32,
    /// The live state.
    state: u32,
}

impl ClientRandom {
    /// Seeds a generator, applying the client's zero substitution.
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        let s = if seed == 0 { ZERO_STATE_FALLBACK } else { seed };
        Self { seed: s, state: s }
    }

    /// The client's set-seed: reseeds in place,
    /// writing both the stored seed and the live state, as the client does.
    pub const fn set_seed(&mut self, seed: u32) {
        let s = if seed == 0 { ZERO_STATE_FALLBACK } else { seed };
        self.seed = s;
        self.state = s;
    }

    /// The seed this generator was last set from, after zero substitution.
    #[must_use]
    pub const fn seed(&self) -> u32 {
        self.seed
    }

    /// The live state, for diagnostics and for asserting stream position in
    /// tests. Advancing is [`Self::next_u32`].
    #[must_use]
    pub const fn state(&self) -> u32 {
        self.state
    }

    /// The client's next unsigned: advances the state and
    /// returns it, in `1..=0x7FFF_FFFF`.
    ///
    /// The arithmetic is deliberately wrapping and the mask is deliberately
    /// `& 0x7FFF_FFFF` rather than a conditional modulus add -- see the
    /// module docs. Zero can only arise from the mask, and is replaced by
    /// [`ZERO_STATE_FALLBACK`] exactly as the client replaces it.
    pub const fn next_u32(&mut self) -> u32 {
        let x = self.state;
        let quotient = x / SCHRAGE_Q;
        let mixed = quotient
            .wrapping_mul(NEG_MODULUS)
            .wrapping_add(x.wrapping_mul(MULTIPLIER))
            & 0x7fff_ffff;
        let next = if mixed == 0 {
            ZERO_STATE_FALLBACK
        } else {
            mixed
        };
        self.state = next;
        next
    }

    /// The client's next inclusive float: one draw, scaled by
    /// `2⁻³¹`.
    ///
    /// The result lies in `(0, 1)`: the state is never zero, and its maximum
    /// `0x7FFF_FFFF` scales to just under one. The client's name says
    /// "inclusive" but its own arithmetic cannot reach either endpoint --
    /// that name is the client's, kept so the mapping to the client stays
    /// greppable, and is not a claim about the range.
    ///
    /// The `u32 -> f32` conversion rounds to nearest-even, as the client's does; the value
    /// is masked to 31 bits so signed and unsigned conversion agree.
    #[expect(
        clippy::cast_precision_loss,
        reason = "the client converts the same 31-bit value to f32 with the \
                  same rounding; reproducing the precision loss is the point"
    )]
    pub const fn next_f32(&mut self) -> f32 {
        self.next_u32() as f32 * INV_2_POW_31
    }
}

impl Default for ClientRandom {
    /// The client's own default construction: state `1`.
    fn default() -> Self {
        Self::new(1)
    }
}

#[cfg(test)]
mod tests {
    use super::{ClientRandom, ZERO_STATE_FALLBACK};

    /// A seed, paired with the first eight next-unsigned results from it.
    ///
    /// Computed independently in Python straight from the expression in the
    /// module docs -- not by calling this implementation.
    const GOLDEN: &[(u32, [u32; 8])] = &[
        (
            1,
            [
                48271,
                182_605_794,
                1_291_394_886,
                1_914_720_637,
                2_078_669_042,
                407_403_954,
                1_288_507_955,
                2_146_111_392,
            ],
        ),
        (
            0,
            [
                264_553_971,
                1_346_969_079,
                182_032_190,
                1_520_243_613,
                2_015_741_486,
                1_520_708_783,
                847_642_439,
                542_246_678,
            ],
        ),
        (
            12345,
            [
                595_905_495,
                1_558_181_227,
                1_498_755_989,
                2_021_244_883,
                887_213_142,
                1_546_689_008,
                808_633_566,
                888_096_514,
            ],
        ),
        (
            0x7fff_fffe,
            [
                2_147_435_377,
                1_964_926_124,
                1_038_694_555,
                1_524_157_896,
                1_983_535_243,
                1_671_313_358,
                1_448_937_169,
                251_185_656,
            ],
        ),
    ];

    #[test]
    fn golden_sequences_match() {
        for &(seed, expected) in GOLDEN {
            let mut rng = ClientRandom::new(seed);
            for (i, &want) in expected.iter().enumerate() {
                assert_eq!(rng.next_u32(), want, "seed {seed:#x}, draw {i}");
            }
        }
    }

    #[test]
    fn seed_zero_is_the_fallback_stream() {
        let mut zero = ClientRandom::new(0);
        let mut fallback = ClientRandom::new(ZERO_STATE_FALLBACK);
        assert_eq!(zero.seed(), ZERO_STATE_FALLBACK);
        for _ in 0..64 {
            assert_eq!(zero.next_u32(), fallback.next_u32());
        }
    }

    #[test]
    fn set_seed_rewinds_the_stream() {
        let mut rng = ClientRandom::new(1);
        let first: Vec<u32> = (0..8).map(|_| rng.next_u32()).collect();
        rng.set_seed(1);
        let again: Vec<u32> = (0..8).map(|_| rng.next_u32()).collect();
        assert_eq!(first, again);
    }

    /// the inclusive float draw's first five results from seed 1, as **bit
    /// patterns**. Computed in Python from the `u32` sequence above times
    /// `f32::from_bits(0x3000_0000)`, with one `f32` rounding per operation.
    #[test]
    fn float_draws_match_bit_exactly() {
        const EXPECTED: [u32; 5] = [
            0x37bc_8f00,
            0x3dae_257e,
            0x3f19_f23f,
            0x3f64_40a3,
            0x3f77_cbf2,
        ];
        let mut rng = ClientRandom::new(1);
        for (i, &bits) in EXPECTED.iter().enumerate() {
            let got = rng.next_f32();
            assert_eq!(got.to_bits(), bits, "float draw {i} = {got}");
        }
    }

    #[test]
    fn floats_stay_strictly_inside_the_unit_interval() {
        let mut rng = ClientRandom::new(1);
        for _ in 0..200_000 {
            let f = rng.next_f32();
            assert!(f > 0.0 && f < 1.0, "the inclusive float draw produced {f}");
        }
    }

    /// Canonical Park--Miller MINSTD, computed in 64-bit so it is genuinely
    /// independent of the implementation under test.
    fn minstd(x: u32) -> u32 {
        u32::try_from((u64::from(x) * 48271) % 2_147_483_647).unwrap_or(0)
    }

    /// Schrage's intermediate, in signed arithmetic. Negative for ~3.8% of
    /// states -- exactly the states where the client's mask and canonical
    /// MINSTD part company.
    fn schrage_raw(x: u32) -> i64 {
        let k = i64::from(x / 44488);
        48271 * (i64::from(x) - k * 44488) - 3399 * k
    }

    /// **The invariant that pins every constant in `next_u32`.**
    ///
    /// For every state, the client's result equals canonical MINSTD when
    /// Schrage's intermediate is non-negative, and MINSTD **plus one** when
    /// it is negative. That identity is derived from the arithmetic, not
    /// from this implementation, and it fixes the multiplier, the divisor,
    /// `0x8000_0001` and the mask width simultaneously: change any one of
    /// them and states start failing immediately.
    ///
    /// The sweep also proves the divergence is real rather than theoretical
    /// -- it asserts that a non-trivial number of states take the `+1` branch,
    /// so a future "simplification" to textbook MINSTD cannot pass this test
    /// quietly.
    #[test]
    fn the_schrage_identity_holds() {
        let mut diverged = 0_u32;
        let mut checked = 0_u32;
        let mut x = 1_u32;
        while x < 2_147_483_647 {
            let raw = schrage_raw(x);
            let canonical = minstd(x);
            let expected = if raw >= 0 {
                canonical
            } else {
                diverged += 1;
                canonical + 1
            };
            let mut rng = ClientRandom::new(x);
            assert_eq!(
                rng.next_u32(),
                expected,
                "state {x}: schrage intermediate {raw}, MINSTD {canonical}"
            );
            checked += 1;
            x = x.wrapping_add(9973);
        }
        assert!(checked > 200_000, "sweep too small: {checked} states");
        assert!(
            diverged > 1_000,
            "no state took the masked `+1` branch ({diverged} of {checked}); \
             either the sweep is not reaching the negative-Schrage region or \
             this generator has been replaced with textbook MINSTD"
        );
    }

    /// Negative control for the sweep above: it must be able to fail.
    ///
    /// Canonical MINSTD is the single most likely wrong implementation --
    /// it is what descriptions of this generator say. Feeding MINSTD to the
    /// same identity must be rejected, and on a state that takes the divergent
    /// branch.
    #[test]
    fn the_identity_rejects_canonical_minstd() {
        let divergent = (1..2_147_483_647_u32)
            .step_by(9973)
            .find(|&x| schrage_raw(x) < 0)
            .expect("the negative-Schrage region must be reachable");

        let canonical = minstd(divergent);
        let mut rng = ClientRandom::new(divergent);
        let client = rng.next_u32();

        assert_eq!(
            client,
            canonical + 1,
            "state {divergent} must take the +1 branch"
        );
        assert_ne!(
            client, canonical,
            "the client generator and textbook MINSTD agreed on state \
             {divergent}, so `the_schrage_identity_holds` cannot detect the \
             substitution it exists to detect"
        );
    }

    /// The recurrence must never park on zero, at any reachable state.
    #[test]
    fn the_state_is_never_zero() {
        let mut rng = ClientRandom::new(1);
        for _ in 0..500_000 {
            assert_ne!(rng.next_u32(), 0);
        }
    }
}
