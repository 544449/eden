//! The two tables the foliage scatter reads, found in the installed client's
//! executable at run time ([`FoliageTables::find`]); the repo carries none of
//! their bytes (no client assets in the repo).
//!
//! Both are **data**, not code: a single wrong entry moves plants without
//! moving anything else.
//!
//! * The 16x16 value-noise table: 1,024
//!   bytes, 256 `f32`, row-major `[y * 16 + x]`, every entry an authored
//!   4-decimal constant in `[0, 1)`.
//! * The five sub-cell candidate offsets (40 bytes, 5 x two `f32`), fractions
//!   of the cell extent; the placement offers every cell exactly these five
//!   slots. Each axis is a permutation of the fifths `{0.0, 0.2, 0.4, 0.6,
//!   0.8}`.

/// The module's two tables, found in the installed client's executable at run
/// time.
///
/// Not by address, which moves between client versions. So
/// [`FoliageTables::find`] scans for the table's shape: 256 consecutive
/// 4-byte-aligned `f32`, each an authored 4-decimal value in `[0, 1)`
/// (`is_authored`), at least `NOISE_MIN_DISTINCT` of them distinct (which a
/// zero-filled run is not), with the jitter table (`is_jitter`) at most
/// `JITTER_MAX_GAP` words before it. Exactly one such place, or nothing: a
/// second match is ambiguous and answers `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct FoliageTables {
    /// The 16x16 value-noise table, row-major: entry `[y * 16 + x]`.
    pub noise: [f32; NOISE_LEN],
    /// The five sub-cell candidate offsets.
    pub jitter: [[f32; 2]; JITTER_SLOTS],
}

/// The noise table's entries.
pub(crate) const NOISE_LEN: usize = 256;
/// The jitter table's slots (two `f32` each).
pub(crate) const JITTER_SLOTS: usize = 5;
/// The jitter table's `f32`.
const JITTER_WORDS: usize = 10;
/// Distinct bit patterns a noise candidate must hold (the table has 256
/// entries; a zero or padding run has one).
const NOISE_MIN_DISTINCT: usize = 200;
/// Words (4 bytes) the jitter table may end before the noise table.
const JITTER_MAX_GAP: usize = 4;
/// The jitter's values are `k / JITTER_STEPS`, `k < JITTER_STEPS`.
const JITTER_STEPS: u8 = 5;
/// The noise entries' decimal places, as a scale.
const AUTHORED_SCALE: f64 = 10_000.0;

impl FoliageTables {
    /// The tables in `exe` (a client executable's bytes), or `None` when
    /// there is not exactly one place that has both.
    #[must_use]
    pub fn find(exe: &[u8]) -> Option<Self> {
        let (words, _) = exe.as_chunks::<4>();
        let values: Vec<f32> = words.iter().map(|w| f32::from_le_bytes(*w)).collect();
        // How many authored values run from each word on.
        let mut run = vec![0_usize; values.len().saturating_add(1)];
        for i in (0..values.len()).rev() {
            if values.get(i).copied().is_some_and(is_authored) {
                let next = run.get(i.saturating_add(1)).copied().unwrap_or(0);
                if let Some(slot) = run.get_mut(i) {
                    *slot = next.saturating_add(1);
                }
            }
        }
        let mut found = None;
        for start in 0..values.len() {
            if run.get(start).copied().unwrap_or(0) < NOISE_LEN {
                continue;
            }
            let Some(noise) = values.get(start..start.saturating_add(NOISE_LEN)) else {
                continue;
            };
            let distinct: std::collections::BTreeSet<u32> =
                noise.iter().map(|v| v.to_bits()).collect();
            if distinct.len() < NOISE_MIN_DISTINCT {
                continue;
            }
            let jitter = (0..=JITTER_MAX_GAP).find_map(|gap| {
                let first = start.checked_sub(gap.saturating_add(JITTER_WORDS))?;
                let jitter = is_jitter(values.get(first..first.saturating_add(JITTER_WORDS))?)?;
                Some((jitter, first))
            });
            let Some((jitter, first)) = jitter else {
                continue;
            };
            if let Some((_, seen)) = found {
                if seen == first {
                    // The same tables seen from a later start: an authored
                    // word after the noise table extends its run.
                    continue;
                }
                return None;
            }
            let mut table = [0.0; NOISE_LEN];
            table.copy_from_slice(noise);
            found = Some((
                Self {
                    noise: table,
                    jitter,
                },
                first,
            ));
        }
        found.map(|(tables, _)| tables)
    }
}

/// An authored noise entry: in `[0, 1)` with four decimals, so quantising to
/// 1/10000 and back reproduces its exact bits.
fn is_authored(v: f32) -> bool {
    if !(0.0..1.0).contains(&v) {
        return false;
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the quantised value is in [0, 1], an f32 round trip"
    )]
    let quantised = ((f64::from(v) * AUTHORED_SCALE).round() / AUTHORED_SCALE) as f32;
    quantised.to_bits() == v.to_bits()
}

/// Ten `f32` as the jitter table: each axis a permutation of the fifths
/// `{0.0, 0.2, 0.4, 0.6, 0.8}`.
fn is_jitter(words: &[f32]) -> Option<[[f32; 2]; JITTER_SLOTS]> {
    let mut out = [[0.0; 2]; JITTER_SLOTS];
    let mut seen = [[false; JITTER_SLOTS]; 2];
    for (slot, pair) in out.iter_mut().enumerate() {
        for (axis, value) in pair.iter_mut().enumerate() {
            let v = *words.get(slot.checked_mul(2)?.checked_add(axis)?)?;
            let k = (0..JITTER_STEPS)
                .find(|&k| v.to_bits() == (f32::from(k) / f32::from(JITTER_STEPS)).to_bits())?;
            let mark = seen.get_mut(axis)?.get_mut(usize::from(k))?;
            if *mark {
                return None;
            }
            *mark = true;
            *value = v;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{FoliageTables, NOISE_LEN};

    /// **Authored words after the noise table do not make it a second
    /// match.** A synthetic image: a non-authored word, the jitter table,
    /// 256 distinct authored noise values, four `0.0` words (authored too),
    /// a non-authored end. Each start one to four words later also passes the
    /// run, distinct-value and jitter tests, against the same jitter table.
    /// Fails when counted as another place: `None`, foliage off.
    #[test]
    #[allow(clippy::float_cmp, reason = "the table's own bits, found again")]
    fn the_tables_seen_from_a_later_start_are_one_match() {
        let jitter = [0.0, 0.4, 0.2, 0.8, 0.4, 0.0, 0.6, 0.2, 0.8, 0.6_f32];
        #[allow(clippy::cast_precision_loss, reason = "small integers")]
        let noise: Vec<f32> = (1..=NOISE_LEN)
            .map(|k| ((k as f64) / 10_000.0) as f32)
            .collect();
        let mut words = vec![5.0_f32];
        words.extend_from_slice(&jitter);
        words.extend_from_slice(&noise);
        words.extend_from_slice(&[0.0; 4]);
        words.push(5.0);
        let bytes: Vec<u8> = words.iter().flat_map(|v| v.to_le_bytes()).collect();
        let found = FoliageTables::find(&bytes).expect("one place");
        assert_eq!(found.noise[..], noise[..]);
        assert_eq!(found.jitter[1], [0.2, 0.8]);
    }

    /// FNV-1a 64 over the found jitter's then noise's bytes (little-endian
    /// `f32`), taken from the installed exe: it pins every bit without the repo
    /// carrying them.
    const TABLES_FNV: u64 = 0x70bb_2ddf_081e_fc21;

    /// The installed client's executable (the game executable beside
    /// `EDEN_GAME_DAT`) holds exactly one place with
    /// both tables, and they hash to `TABLES_FNV`.
    #[test]
    #[ignore = "requires the installed Gw.exe"]
    fn the_installed_exe_holds_the_foliage_tables_once() {
        let exe = std::env::var_os("EDEN_GAME_DAT")
            .map(|dat| std::path::PathBuf::from(dat).with_file_name("Gw.exe"));
        let Some(Ok(bytes)) = exe.as_ref().map(std::fs::read) else {
            // `EDEN_REQUIRE_GAME_DAT=1` turns the skip into a failure.
            assert!(
                std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none_or(|v| v != "1"),
                "EDEN_REQUIRE_GAME_DAT=1 and the retail archive is not reachable"
            );
            let reason = exe.as_ref().map_or_else(
                || "EDEN_GAME_DAT not set".to_owned(),
                |exe| format!("{} not present or locked", exe.display()),
            );
            println!("SKIPPED -- NOT A PASS: {reason}");
            return;
        };
        let found = FoliageTables::find(&bytes).expect("one place with both tables");
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let words = found.jitter.iter().flatten().chain(found.noise.iter());
        for byte in words.flat_map(|v| v.to_le_bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        assert_eq!(hash, TABLES_FNV);
    }
}
