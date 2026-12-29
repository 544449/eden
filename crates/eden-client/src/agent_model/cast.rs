//! The caster's animation on a spell warmup and a fizzle, driven by
//! `crate::casting::CastView`.
//!
//! # The spell warmup's animation
//!
//! `d` is the override time if one is set, else the skill's activation time (`crate::casting`).
//!
//! - `d < 0.1`: no animation.
//! - A skill with flag `0x100` plays a fixed release and loop pair, one for rituals and one
//!   for everything else. Any other takes [`CAST_RELEASE`] by target (the caster or none /
//!   another agent) and by `d`'s band (up to 0.667, up to 1.5, longer), and [`CAST_LOOPS`]
//!   by target.
//! - `off` is the release sequence's trigger-1 offset (0 when it has none). When
//!   `d − off > 0.1` the loop plays until then, and the release follows at its authored rate;
//!   else the release plays alone, scaled so that its trigger falls at `d`.
//!
//! So the release's trigger-1 event lands at `d`. The release states (41–52) end in the alert
//! and the default animation; the loops (35–40) are picked again while they are current.
//!
//! # Fizzle
//!
//! Spell (`0x17`): the pending release goes, and while the agent flags hold
//! [`AGENT_FLAG_ACTION`] the default animation is set. Skill (`0x13`): only when the current
//! state is [`ATTACK_SKILL_STATE`].
//!
//! # What is not here
//!
//! - The warmup of the other skill family (`0x32`): it animates only type 14, through the
//!   attack timing.
//! - Picking the sequence again when the release starts: the stored one plays.
//! - The alert and the effect ghosts (the skill's cast effect, `0x26c`, `0x633`/`0x634`).
//!
//! The state tables are [`CAST_RELEASE`] and [`CAST_LOOPS`].
//! Source: GWCA names, as labels only.

use crate::world::CharAnimation;

/// The spell warmup's instant threshold (`0.1` s): below it nothing animates; the same
/// constant bounds the loop's remainder.
pub const INSTANT_SECONDS: f64 = 0.1;
/// The short band's top (`float` `0.667`).
pub const SHORT_BAND_SECONDS: f32 = 0.667;
/// The middle band's top (`float` `1.5`).
pub const MIDDLE_BAND_SECONDS: f32 = 1.5;
/// Skill flag `0x100`: the fixed ritual-shaped pair instead of the bands.
pub const SKILL_FLAG_FIXED_CAST: u32 = 0x100;
/// Skill type `0x16` (Ritual) picks the first of each fixed pair.
pub const SKILL_TYPE_RITUAL: u32 = 0x16;
/// The fixed pair's release states: ritual, other (base `0x2e`).
pub const FIXED_RELEASE: [CharAnimation; 2] = [0x2e, 0x2f];
/// The fixed pair's loop states: ritual, other (base `0x26`).
pub const FIXED_LOOP: [CharAnimation; 2] = [0x26, 0x27];
/// The model trigger whose offset the release is timed by (trigger 1).
pub const RELEASE_TRIGGER: u8 = 1;
/// Agent flag 1: the spell fizzle restores the default animation
/// only while it is held.
pub const AGENT_FLAG_ACTION: u32 = 0x1;
/// The state the skill fizzle replaces (the attack-skill state).
pub const ATTACK_SKILL_STATE: CharAnimation = 0x2d;
/// The animation set's rate limit: a quotient above it plays at `1.0`
/// (rejection, not saturation).
pub const RATE_LIMIT: f32 = 50.0;

/// The effect table's row count: a warmup plays the skill's cast effect only
/// below it.
pub const EFFECT_LIMIT: u32 = 0x81d;
/// The attack effect a type-14 skill's warmup also plays.
pub const ATTACK_EFFECT: u32 = 0x26c;
/// The skill type of an attack skill.
pub const SKILL_TYPE_ATTACK: u32 = 0x0e;
/// The skill type of a chant.
pub const SKILL_TYPE_CHANT: u32 = 0x1b;
/// A chant's warmup effect below [`MIDDLE_BAND_SECONDS`] (`0x633`)...
pub const CHANT_EFFECT_SHORT: u32 = 0x633;
/// ...and from it on (`1.5 <= d`: a NaN `d` takes the short one).
pub const CHANT_EFFECT_LONG: u32 = 0x634;
/// The class flags whose agents chant visibly (GWCA's hero and henchman bits).
pub const CHANT_CLASS_FLAGS: u32 = 0x30;
/// The name the effect table is found by.
pub const EFFECT_TABLE: &str = "s_effect";
/// One effect table record: `u32 id`, `u32 file`, `u32 tame-content file`,
/// `u32` (top byte 100).
const EFFECT_RECORD_LEN: usize = 0x10;
/// The client's aura table: per aura, its model file.
const AURA_FILES: [u32; 44] = [
    281_627, 39112, 8365, 39628, 39631, 8374, 61618, 14805, 39634, 39637, 73098, 39640, 39643,
    39115, 81420, 8390, 54949, 67550, 39646, 39649, 8390, 8390, 107_551, 15262, 8393, 17374, 8398,
    8403, 8406, 17369, 162_393, 162_398, 162_399, 157_717, 162_402, 162_405, 228_504, 299_447,
    353_486, 353_489, 359_441, 361_130, 368_336, 368_339,
];
/// The point an aura links at when the character's animation table lacks
/// the aura model's own (a key of the model animation tables).
pub const AURA_FALLBACK_POINT: u32 = 0x8EBF;

/// The path-to-id conversion of a two-unit `.dat` name: `n0 + n1 · 0xff00 −
/// 0xff00ff`.
pub(crate) const fn dat_name(name: [u16; 2]) -> u32 {
    (name[0] as u32)
        .wrapping_add((name[1] as u32).wrapping_mul(0xff00))
        .wrapping_sub(0x00ff_00ff)
}

/// The fizzle ghost (`\x57ce\x0100`), shown when a spell (action `0x17`) or a skill (action
/// `0x13`) fizzles, the way a warmup effect is.
pub const FIZZLE_GHOST: u32 = dat_name([0x57ce, 0x0100]);
/// The spell fizzle's sound (`\x8731\x0103`), played at the agent's position; the skill
/// family's fizzle plays none.
pub const FIZZLE_SOUND: u32 = dat_name([0x8731, 0x0103]);
/// The sound effect's play flags (`0x41`).
pub const FIZZLE_SOUND_FLAGS: u32 = 0x41;

/// The first territory whose content is tame (`territory − 5 < 2`).
pub const TAME_TERRITORY_FIRST: i32 = 5;
/// How many territories from [`TAME_TERRITORY_FIRST`] are tame.
pub const TAME_TERRITORY_COUNT: i32 = 2;

/// The tame-content test: the account's home territory is 5 or 6. It picks each effect's tame
/// model ([`EffectTable::file`]).
#[must_use]
pub const fn is_content_tame(home_territory: i32) -> bool {
    let past = home_territory.wrapping_sub(TAME_TERRITORY_FIRST);
    past >= 0 && past < TAME_TERRITORY_COUNT
}

/// The effect table:
/// each effect's model file and its tame-content variant, **read from
/// the game executable at runtime**.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectTable {
    files: Vec<(u32, u32)>,
}

/// Why the effect table was not read.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EffectTableError {
    /// The executable would not read, or is not a PE image this crate reads.
    #[error("Gw.exe: {0}")]
    Program(#[from] eden_exedata::program::ProgramError),
    /// The effect table was not located.
    #[error("Gw.exe: {0}")]
    Table(#[from] eden_exedata::idiom::IdiomError),
    /// The located table is not whole 16-byte records.
    #[error("effect table: stride {stride}, {len} bytes")]
    Shape {
        /// The table's stride.
        stride: u32,
        /// The bytes read.
        len: usize,
    },
}

impl EffectTable {
    /// The table from the executable at `path`.
    ///
    /// # Errors
    ///
    /// [`EffectTableError`] naming the step.
    pub fn from_exe(path: &std::path::Path) -> Result<Self, EffectTableError> {
        Self::read(path, EFFECT_TABLE, EFFECT_RECORD_LEN, true)
    }

    /// The client's aura table (44 auras) in the same shape: no tame column.
    #[must_use]
    pub fn auras() -> &'static Self {
        static AURAS: std::sync::LazyLock<EffectTable> = std::sync::LazyLock::new(|| {
            let files = AURA_FILES.iter().map(|&file| (file, 0)).collect();
            EffectTable { files }
        });
        &AURAS
    }

    /// One `{id, file, …}` table found by the text `name`, `stride`
    /// bytes a record; `tame`: `+8` is the tame-content file.
    fn read(
        path: &std::path::Path,
        name: &str,
        stride: usize,
        tame: bool,
    ) -> Result<Self, EffectTableError> {
        let table = eden_exedata::program::open(path)?.find(name)?;
        let stride_ok = usize::try_from(table.stride).is_ok_and(|s| s == stride);
        if !stride_ok || !table.bytes.len().is_multiple_of(stride) {
            return Err(EffectTableError::Shape {
                stride: table.stride,
                len: table.bytes.len(),
            });
        }
        let word = |r: &[u8], at: usize| {
            r.get(at..at.saturating_add(4))
                .and_then(|b| b.try_into().ok())
                .map_or(0, u32::from_le_bytes)
        };
        let files = table
            .bytes
            .chunks_exact(stride)
            .map(|r| (word(r, 4), if tame { word(r, 8) } else { 0 }))
            .collect();
        Ok(Self { files })
    }

    /// The effect's model: `+8` when `tame` and set, else
    /// `+4` (the tame-content test, [`is_content_tame`]); `None` past
    /// the table or for `0`.
    #[must_use]
    pub fn file(&self, effect: u32, tame: bool) -> Option<u32> {
        let &(file, tame_file) = self.files.get(usize::try_from(effect).ok()?)?;
        let chosen = if tame && tame_file != 0 {
            tame_file
        } else {
            file
        };
        (chosen != 0).then_some(chosen)
    }

    /// Every record as `(id, file, tame file)`, the id its index (`0`:
    /// none in that column).
    pub fn records(&self) -> impl Iterator<Item = (u32, u32, u32)> + '_ {
        (0_u32..)
            .zip(&self.files)
            .map(|(id, &(file, tame))| (id, file, tame))
    }

    /// How many records were read.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether none were.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// The effects a spell or skill warmup shows after [`chant_effect`], in order: the skill's
/// cast effect when `0 < e < 0x81d`, then [`ATTACK_EFFECT`] for an attack skill.
#[must_use]
pub fn warmup_effects(cast_effect: u32, kind: u32) -> Vec<u32> {
    let mut out = Vec::new();
    if cast_effect != 0 && cast_effect < EFFECT_LIMIT {
        out.push(cast_effect);
    }
    if kind == SKILL_TYPE_ATTACK {
        out.push(ATTACK_EFFECT);
    }
    out
}

/// A warmup's first effect: a chant's (skill type `0x1b`) [`CHANT_EFFECT_SHORT`] or
/// [`CHANT_EFFECT_LONG`] by its warmup `d`, when the caster is a player or its class flags
/// hold [`CHANT_CLASS_FLAGS`] (`chanter`); else none.
#[must_use]
pub fn chant_effect(kind: u32, duration: f32, chanter: bool) -> Option<u32> {
    (kind == SKILL_TYPE_CHANT && chanter).then_some(if duration >= MIDDLE_BAND_SECONDS {
        CHANT_EFFECT_LONG
    } else {
        CHANT_EFFECT_SHORT
    })
}

/// `chanter` for [`chant_effect`]: a player (assumed: the `0x3000_0000` model
/// tag, `world::Spawn::model_id`) or a class with [`CHANT_CLASS_FLAGS`].
#[must_use]
pub const fn chants_visibly(model_id: u32, class_flags: u32) -> bool {
    model_id & 0xF000_0000 == 0x3000_0000 || class_flags & CHANT_CLASS_FLAGS != 0
}

/// Every effect a warmup puts on its caster, in order: [`chant_effect`], then
/// [`warmup_effects`].
#[must_use]
pub fn caster_effects(cast_effect: u32, kind: u32, duration: f32, chanter: bool) -> Vec<u32> {
    chant_effect(kind, duration, chanter)
        .into_iter()
        .chain(warmup_effects(cast_effect, kind))
        .collect()
}

/// What a processed spell warmup hands the caster's animator
/// (`crate::casting::CastView::SpellWarmup`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Warmup {
    /// `d`, seconds.
    pub duration: f32,
    /// The target is neither none nor the caster.
    pub foreign_target: bool,
    /// The skill type.
    pub kind: u32,
    /// The skill flags.
    pub flags: u32,
    /// The skill's two animation ids.
    pub animations: [u32; 2],
}

/// A warmup's release state by target row (the caster's own, then a
/// foreign target) and warmup band ([`band`]: middle, long, short).
pub const CAST_RELEASE: [[CharAnimation; 3]; 2] = [[50, 48, 52], [51, 49, 52]];
/// A warmup's loop state by target row (own, foreign).
pub const CAST_LOOPS: [CharAnimation; 2] = [36, 37];

/// The warmup band of `duration` seconds: 2 up to [`SHORT_BAND_SECONDS`], 0 up to
/// [`MIDDLE_BAND_SECONDS`], else 1 (a NaN too).
#[must_use]
#[allow(clippy::bool_to_int_with_if, reason = "a NaN takes band 1")]
pub fn band(duration: f32) -> usize {
    if duration <= SHORT_BAND_SECONDS {
        2
    } else if duration <= MIDDLE_BAND_SECONDS {
        0
    } else {
        1
    }
}

/// The `(release, loop)` pair a warmup plays: the fixed pair under
/// [`SKILL_FLAG_FIXED_CAST`], else [`CAST_RELEASE`] by target row and
/// [`band`], and [`CAST_LOOPS`] by target row.
#[must_use]
pub fn cast_states(
    duration: f32,
    foreign_target: bool,
    kind: u32,
    flags: u32,
) -> (CharAnimation, CharAnimation) {
    if flags & SKILL_FLAG_FIXED_CAST != 0 {
        let i = usize::from(kind != SKILL_TYPE_RITUAL);
        let release = FIXED_RELEASE.get(i).copied().unwrap_or_default();
        let looped = FIXED_LOOP.get(i).copied().unwrap_or_default();
        return (release, looped);
    }
    let row = usize::from(foreign_target);
    let release = CAST_RELEASE
        .get(row)
        .and_then(|r| r.get(band(duration)))
        .copied()
        .unwrap_or_default();
    let looped = CAST_LOOPS.get(row).copied().unwrap_or_default();
    (release, looped)
}

/// Whether a warmup of `duration` animates at all: `!(d < 0.1)` in
/// `double` (a NaN animates).
#[must_use]
pub fn animates(duration: f32) -> bool {
    #[allow(
        clippy::neg_cmp_op_on_partial_ord,
        reason = "the client's unordered compare: a NaN animates"
    )]
    let animates = !(f64::from(duration) < INSTANT_SECONDS);
    animates
}

/// The loop's remainder `f32(d − off)` and whether it is long enough for the
/// loop: `rem > 0.1` in `double`.
#[must_use]
pub fn loop_remainder(duration: f32, trigger_offset: Option<f32>) -> (f32, bool) {
    let off = f64::from(trigger_offset.unwrap_or(0.0));
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the client stores the difference as f32"
    )]
    let rem = (f64::from(duration) - off) as f32;
    (rem, f64::from(rem) > INSTANT_SECONDS)
}

/// The short path's requested duration `f32(natural · d / off)` (`f64`
/// multiply and divide, one `float` store); an offset of `0` gives `+INFINITY`
/// (played at the authored rate).
#[must_use]
pub fn scaled_duration(natural: f32, duration: f32, trigger_offset: Option<f32>) -> f32 {
    let off = f64::from(trigger_offset.unwrap_or(0.0));
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the client stores the quotient as f32"
    )]
    let d = (f64::from(natural) * f64::from(duration) / off) as f32;
    d
}

/// The animation set's rate for a requested `duration` of a sequence `natural` seconds long:
/// `1.0` for `INFINITY`, else `natural / duration`, `1.0` past [`RATE_LIMIT`]. **Eden's**: a
/// quotient that is not finite or not positive (a zero-length sequence, a `0 / 0` duration)
/// plays at `1.0`.
#[must_use]
pub fn rate(natural: f32, duration: f32) -> f32 {
    if duration == f32::INFINITY {
        return 1.0;
    }
    let rate = natural / duration;
    if rate > RATE_LIMIT || !rate.is_finite() || rate <= 0.0 {
        1.0
    } else {
        rate
    }
}

/// The sequence ids an animation `hash` is looked up under for a wield: the ids
/// `hash · 0x17 − 0x20000061 + adjust(c)` for the wield's own character and its order's second
/// and third slots' characters, then `hash · 0x17 − 0x1fffffed`; the first the model's sorted
/// sequence ids hold names its first sequence.
#[must_use]
pub fn can_animate_ids(hash: u32, chars: [u8; 3]) -> [u32; 4] {
    /// The animation table's multiplier and bias (`sequences`).
    const STRIDE: u32 = 0x17;
    /// `- 0x20000061`.
    const BIAS: u32 = 0x2000_0061;
    /// The fourth id's bias, `- 0x1fffffed`.
    const LAST_BIAS: u32 = 0x1fff_ffed;
    let base = hash.wrapping_mul(STRIDE);
    let id = |c: u8| {
        // `c - (c > 'y') - (c == 'z') - (c == 'v' ? 4 : 0) - (c > 'u') - (c > 'j')`.
        /// 4 for `v`.
        const V_ADJUST: u32 = 4;
        let adjust = u32::from(c > b'y')
            .wrapping_add(u32::from(c == b'z'))
            .wrapping_add(if c == b'v' { V_ADJUST } else { 0 })
            .wrapping_add(u32::from(c > b'u'))
            .wrapping_add(u32::from(c > b'j'));
        base.wrapping_sub(BIAS)
            .wrapping_add(u32::from(c))
            .wrapping_sub(adjust)
    };
    let [a, b, c] = chars;
    [id(a), id(b), id(c), base.wrapping_sub(LAST_BIAS)]
}

#[cfg(test)]
mod band_tests {
    use super::{band, cast_states};

    /// Each band edge belongs to the lower band; a NaN takes the long band.
    /// Catches `<` for `<=` at either edge, or a NaN taken as short.
    #[test]
    fn each_band_edge_belongs_to_the_lower_band() {
        assert_eq!(band(0.5), 2);
        assert_eq!(band(0.667), 2);
        assert_eq!(band(0.7), 0);
        assert_eq!(band(1.5), 0);
        assert_eq!(band(1.6), 1);
        assert_eq!(band(f32::NAN), 1);
    }

    /// The pick by target and band: own target 52 / 50 / 48 short to long
    /// with loop 36; a foreign one 52 / 51 / 49 with loop 37; the fixed
    /// flag wins over the bands. Catches the rows or bands swapped.
    #[test]
    fn a_warmup_picks_its_release_by_target_and_band() {
        let own = [0.5, 1.0, 2.0].map(|d| cast_states(d, false, 0, 0));
        assert_eq!(own, [(52, 36), (50, 36), (48, 36)]);
        let foreign = [0.5, 1.0, 2.0].map(|d| cast_states(d, true, 0, 0));
        assert_eq!(foreign, [(52, 37), (51, 37), (49, 37)]);
        assert_eq!(
            cast_states(2.0, true, 0, super::SKILL_FLAG_FIXED_CAST),
            (0x2f, 0x27)
        );
    }
}

#[cfg(test)]
mod fizzle_tests {
    use super::{FIZZLE_GHOST, FIZZLE_SOUND};

    /// The fizzle's ghost and sound are the client's names: `\x57ce\x0100` =
    /// 22223, `\x8731\x0103` = 230194. Fails when the name arithmetic drops its
    /// `0xff00ff` bias.
    #[test]
    fn the_fizzle_ghost_and_sound_are_the_clients_files() {
        assert_eq!(FIZZLE_GHOST, 22_223);
        assert_eq!(FIZZLE_SOUND, 230_194);
    }

    /// Both files are in the retail archive, the ghost a model (`ffna`), the
    /// sound a sound script (`ffna` type 8). A measurement:
    ///
    /// ```text
    /// cargo test -p eden-client -- --ignored retail_the_fizzle
    /// ```
    #[test]
    #[ignore = "retail measurement: needs EDEN_GAME_DAT"]
    fn retail_the_fizzle_files_are_in_the_archive() {
        let Some((_, mut archive)) = super::super::survey::open() else {
            return;
        };
        let ghost = archive.read_plain(FIZZLE_GHOST).expect("the fizzle ghost");
        let sound = archive.read_plain(FIZZLE_SOUND).expect("the fizzle sound");
        println!(
            "fizzle ghost {FIZZLE_GHOST}: {} bytes {:02x?}; sound {FIZZLE_SOUND}: {} bytes {:02x?}",
            ghost.len(),
            ghost.get(..5),
            sound.len(),
            sound.get(..5)
        );
        assert_eq!(ghost.get(..4), Some(&b"ffna"[..]));
        // A sound script (`ffna` type 8).
        assert_eq!(sound.get(..5), Some(&b"ffna\x08"[..]));
    }
}

#[cfg(test)]
mod aura_tests {
    use super::EffectTable;

    /// The client's 44 auras each name a model, with no tame variant: a tame
    /// account sees the same file, and past the table there is none.
    #[test]
    fn every_aura_names_a_model_and_has_no_tame_variant() {
        let auras = EffectTable::auras();
        assert_eq!(auras.len(), 44);
        for (id, file, tame) in auras.records() {
            assert_eq!(tame, 0);
            assert_eq!(auras.file(id, true), Some(file));
        }
        assert_eq!(auras.file(15, false), auras.file(20, false));
        assert_eq!(auras.file(44, false), None);
    }
}
