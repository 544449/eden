//! Footstep sounds: which of a model's sounds a
//! step plays, from the foot, the agent's footstep class and the ground's
//! land type; and the intrinsic sounds, the same token-table shape
//! ([`IntrinsicSounds`]: a projectile's landing).
//!
//! - A step's land type is the tile flags at the agent (`& 0x3C`), unless
//!   status bit `0x4000` is set off mission `0x2a5`
//!   (then `0x20`, or `0x24` with status `0x8000`); a land type of 0 becomes
//!   `0xC` on a prop plane, else 4. The class is the agent's, else (0) the
//!   character class's when its flags carry
//!   `0x2030`. Then the footstep sound, the armour foley (not built) and the footprint.
//! - The footstep sound: class 0 counts as 2; `i = foot + (class + (tile −
//!   1)·10)·2 − 2`, kept when `< 240`; the token is [`FOOTSTEP_TOKENS`] at `i`;
//!   one of the model's sounds for that token at `Rand % n`,
//!   played with flags `0x41 | (local ? 0x2000 : 0)`.
//!
//! The class is the agent's **primary profession**, ten professions to the
//! table's ten classes.
//!
//! **Eden's**: a player's class is its appearance word's profession
//! ([`class_of_appearance`]); an NPC's is 0 (→ 2: the character class table's
//! value is not known); every agent stands on plane 0; the status bits `0x4000`
//! / `0x400000` are not modelled (the `0x2000` "local" flag is never set).

use std::path::Path;

use eden_exedata::pe::PeImage;

/// The token table's entries.
pub const TOKENS: usize = 0xF0;
/// The play flags: type 1 (effects).
pub const PLAY_FLAGS: u32 = 0x41;
/// Added when the agent's status bit `0x400000` is set.
pub const PLAY_FLAG_LOCAL: u32 = 0x2000;
/// The land type a 0 becomes on a prop plane.
pub const LAND_ON_PLANE: u32 = 0xC;
/// ... and on the terrain.
pub const LAND_ON_TERRAIN: u32 = 4;
/// The class a footstep reads for a class of 0.
const DEFAULT_CLASS: u32 = 2;
/// Tokens per land tile: ten classes, two feet.
const PER_TILE: u32 = 10;

/// Why a contact table was not read.
#[derive(Debug, thiserror::Error)]
pub enum FootstepTableError {
    /// The executable would not read or parse.
    #[error("Gw.exe: {0}")]
    Exe(String),
    /// The table load was not found exactly once.
    #[error("the table load: {0} matches")]
    Scan(usize),
    /// The table's bytes are not in the image.
    #[error("the table is not readable")]
    Table,
}

/// The footstep sound tokens (sound-file name hashes a model's sound list
/// is keyed by): one row of 20 per land tile 1..=12, each row class 1..=10,
/// foot 0 then foot 1 ([`footstep_token`]).
#[rustfmt::skip]
pub const FOOTSTEP_TOKENS: [u32; TOKENS] = [
    // Tile 1.
    0xd519_7425, 0xd519_74af, 0xd519_7636, 0xd519_76c0, 0xd519_7214,
    0xd519_729e, 0xd519_639d, 0xd519_6427, 0xd519_618c, 0xd519_6216,
    0xd519_65ae, 0xd519_6638, 0xd519_5d6a, 0xd519_5df4, 0xd519_829c,
    0xd519_8326, 0xd519_7c69, 0xd519_7cf3, 0xd519_808b, 0xd519_8115,
    // Tile 2.
    0x3634_eaa8, 0x3634_eb32, 0x3634_ecb9, 0x3634_ed43, 0x3634_e897,
    0x3634_e921, 0x3634_da20, 0x3634_daaa, 0x3634_d80f, 0x3634_d899,
    0x3634_dc31, 0x3634_dcbb, 0x3634_d3ed, 0x3634_d477, 0x3634_f91f,
    0x3634_f9a9, 0x3634_f2ec, 0x3634_f376, 0x3634_f70e, 0x3634_f798,
    // Tile 3.
    0x9f2f_07c6, 0x9f2f_0850, 0x9f2f_09d7, 0x9f2f_0a61, 0x9f2f_05b5,
    0x9f2f_063f, 0x9f2e_f73e, 0x9f2e_f7c8, 0x9f2e_f52d, 0x9f2e_f5b7,
    0x9f2e_f94f, 0x9f2e_f9d9, 0x9f2e_f10b, 0x9f2e_f195, 0x9f2f_163d,
    0x9f2f_16c7, 0x9f2f_100a, 0x9f2f_1094, 0x9f2f_142c, 0x9f2f_14b6,
    // Tile 4.
    0xc645_f321, 0xc645_f3ab, 0xc645_f532, 0xc645_f5bc, 0xc645_f110,
    0xc645_f19a, 0xc645_e299, 0xc645_e323, 0xc645_e088, 0xc645_e112,
    0xc645_e4aa, 0xc645_e534, 0xc645_dc66, 0xc645_dcf0, 0xc646_0198,
    0xc646_0222, 0xc645_fb65, 0xc645_fbef, 0xc645_ff87, 0xc646_0011,
    // Tile 5.
    0x3179_e5cb, 0x3179_e655, 0x3179_e7dc, 0x3179_e866, 0x3179_e3ba,
    0x3179_e444, 0x3179_d543, 0x3179_d5cd, 0x3179_d332, 0x3179_d3bc,
    0x3179_d754, 0x3179_d7de, 0x3179_cf10, 0x3179_cf9a, 0x3179_f442,
    0x3179_f4cc, 0x3179_ee0f, 0x3179_ee99, 0x3179_f231, 0x3179_f2bb,
    // Tile 6.
    0x4f16_52c4, 0x4f16_534e, 0x4f16_54d5, 0x4f16_555f, 0x4f16_50b3,
    0x4f16_513d, 0x4f16_423c, 0x4f16_42c6, 0x4f16_402b, 0x4f16_40b5,
    0x4f16_444d, 0x4f16_44d7, 0x4f16_3c09, 0x4f16_3c93, 0x4f16_613b,
    0x4f16_61c5, 0x4f16_5b08, 0x4f16_5b92, 0x4f16_5f2a, 0x4f16_5fb4,
    // Tile 7.
    0x4fb0_99fd, 0x4fb0_9a87, 0x4fb0_9c0e, 0x4fb0_9c98, 0x4fb0_97ec,
    0x4fb0_9876, 0x4fb0_8975, 0x4fb0_89ff, 0x4fb0_8764, 0x4fb0_87ee,
    0x4fb0_8b86, 0x4fb0_8c10, 0x4fb0_8342, 0x4fb0_83cc, 0x4fb0_a874,
    0x4fb0_a8fe, 0x4fb0_a241, 0x4fb0_a2cb, 0x4fb0_a663, 0x4fb0_a6ed,
    // Tile 8.
    0x36eb_9990, 0x36eb_9a1a, 0x36eb_9ba1, 0x36eb_9c2b, 0x36eb_977f,
    0x36eb_9809, 0x36eb_8908, 0x36eb_8992, 0x36eb_86f7, 0x36eb_8781,
    0x36eb_8b19, 0x36eb_8ba3, 0x36eb_82d5, 0x36eb_835f, 0x36eb_a807,
    0x36eb_a891, 0x36eb_a1d4, 0x36eb_a25e, 0x36eb_a5f6, 0x36eb_a680,
    // Tile 9.
    0x5475_d4db, 0x5475_d565, 0x5475_d6ec, 0x5475_d776, 0x5475_d2ca,
    0x5475_d354, 0x5475_c453, 0x5475_c4dd, 0x5475_c242, 0x5475_c2cc,
    0x5475_c664, 0x5475_c6ee, 0x5475_be20, 0x5475_beaa, 0x5475_e352,
    0x5475_e3dc, 0x5475_dd1f, 0x5475_dda9, 0x5475_e141, 0x5475_e1cb,
    // Tile 10.
    0x36fb_0255, 0x36fb_02df, 0x36fb_0466, 0x36fb_04f0, 0x36fb_0044,
    0x36fb_00ce, 0x36fa_f1cd, 0x36fa_f257, 0x36fa_efbc, 0x36fa_f046,
    0x36fa_f3de, 0x36fa_f468, 0x36fa_eb9a, 0x36fa_ec24, 0x36fb_10cc,
    0x36fb_1156, 0x36fb_0a99, 0x36fb_0b23, 0x36fb_0ebb, 0x36fb_0f45,
    // Tile 11.
    0xe5ac_3288, 0xe5ac_3312, 0xe5ac_3499, 0xe5ac_3523, 0xe5ac_3077,
    0xe5ac_3101, 0xe5ac_2200, 0xe5ac_228a, 0xe5ac_1fef, 0xe5ac_2079,
    0xe5ac_2411, 0xe5ac_249b, 0xe5ac_1bcd, 0xe5ac_1c57, 0xe5ac_40ff,
    0xe5ac_4189, 0xe5ac_3acc, 0xe5ac_3b56, 0xe5ac_3eee, 0xe5ac_3f78,
    // Tile 12: tile 2's tokens.
    0x3634_eaa8, 0x3634_eb32, 0x3634_ecb9, 0x3634_ed43, 0x3634_e897,
    0x3634_e921, 0x3634_da20, 0x3634_daaa, 0x3634_d80f, 0x3634_d899,
    0x3634_dc31, 0x3634_dcbb, 0x3634_d3ed, 0x3634_d477, 0x3634_f91f,
    0x3634_f9a9, 0x3634_f2ec, 0x3634_f376, 0x3634_f70e, 0x3634_f798,
];

/// The footstep sound's token for `foot` (0 or 1), the agent's footstep
/// `class` and land `tile` (`land >> 2`); `None` for tile 0 or an index past
/// the table.
#[must_use]
pub fn footstep_token(foot: u32, class: u32, tile: u32) -> Option<u32> {
    if tile == 0 {
        return None;
    }
    let class = if class == 0 { DEFAULT_CLASS } else { class };
    let i = class
        .checked_add(tile.checked_sub(1)?.checked_mul(PER_TILE)?)?
        .checked_mul(2)?
        .checked_add(foot)?
        .checked_sub(2)?;
    FOOTSTEP_TOKENS.get(usize::try_from(i).ok()?).copied()
}

/// The draw a step's variant takes (one of the model's sound list at
/// `Rand % n`, the first when there is one).
#[derive(Debug, Default)]
pub struct FootstepSounds {
    rand: crate::footprints::Rand,
}

impl FootstepSounds {
    /// The random stream at the client's seed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The file one step of `model`'s plays: `foot` 0 or 1, the agent's
    /// footstep `class` ([`class_of_appearance`]), `land_type` at the agent (`&
    /// 0x3C`), `on_plane` for a prop plane; `None` when the model has no sound
    /// for it.
    pub fn step(
        &mut self,
        model: &crate::agent_model::AgentModel,
        foot: u32,
        class: u32,
        land_type: u32,
        on_plane: bool,
    ) -> Option<u32> {
        let token = footstep_token(foot, class, land_tile(land_type, on_plane))?;
        let sounds = model.sounds(token);
        let n = u32::try_from(sounds.len()).ok()?;
        let i = match n {
            0 => return None,
            1 => 0,
            n => self.rand.next().checked_rem(n)?,
        };
        sounds.get(usize::try_from(i).ok()?).copied()
    }
}

/// Intrinsic sound 0: the sound where a projectile lands.
pub const INTRINSIC_LAND: u32 = 0;
/// Intrinsic sounds 2..=4: the victim's pain, by the hit's size
/// ([`pain_intrinsic`]).
pub const INTRINSIC_PAIN: [u32; 3] = [2, 3, 4];

/// The pain sound for a health change of `damage` (a fraction of the bar,
/// negative for a hit) and a random `roll` in `[0, 1)`: none for `damage == 0`
/// or `−2·damage <= roll`; else intrinsic 2, 3 from `−0.25`, 4 from `−0.5`. It
/// plays at the victim, local by status bit `0x400000`.
#[must_use]
pub fn pain_intrinsic(damage: f32, roll: f32) -> Option<u32> {
    #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
    if damage == 0.0 || damage * -2.0 <= roll {
        return None;
    }
    let [light, heavy, worst] = INTRINSIC_PAIN;
    Some(if damage <= -0.5 {
        worst
    } else if damage <= -0.25 {
        heavy
    } else {
        light
    })
}

/// The intrinsic sound tokens by intrinsic, [`INTRINSIC_LAND`] (0) through
/// the worst pain (4).
pub const INTRINSIC_TOKENS: [u32; 5] = [
    0x300f_0aa8,
    0xc093_3155,
    0x9d24_0aa8,
    0x4fa5_75c2,
    0x7f99_cf5d,
];

/// An intrinsic sound: the token at `which` in [`INTRINSIC_TOKENS`], the
/// model's sounds for `(model, token)`, one of them at `Rand % n`, played with
/// flags `0x2041` when local, else `0x41`.
#[derive(Debug, Clone, Default)]
pub struct IntrinsicSounds {
    rand: crate::footprints::Rand,
}

impl IntrinsicSounds {
    /// The random stream at the client's seed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The random float: `Rand · 2.3283063e-10`
    /// on this table's own stream (the client's is one global).
    pub fn roll(&mut self) -> f32 {
        /// `2^-32`.
        const SCALE: f32 = 2.328_306_3e-10;
        #[allow(
            clippy::cast_precision_loss,
            reason = "the client's (float)(uint) conversion"
        )]
        let r = self.rand.next() as f32;
        r * SCALE
    }

    /// The token for intrinsic `which`; `None` past the table.
    #[must_use]
    pub fn token(&self, which: u32) -> Option<u32> {
        INTRINSIC_TOKENS.get(usize::try_from(which).ok()?).copied()
    }

    /// The file intrinsic `which` of `model` plays; `None` when the model
    /// has no sound for it.
    pub fn sound(&mut self, model: &crate::agent_model::AgentModel, which: u32) -> Option<u32> {
        let sounds = model.sounds(self.token(which)?);
        let n = u32::try_from(sounds.len()).ok()?;
        let i = match n {
            0 => return None,
            1 => 0,
            n => self.rand.next().checked_rem(n)?,
        };
        sounds.get(usize::try_from(i).ok()?).copied()
    }
}

/// The one match of `scan` in `.text`: its offset into the code, the code,
/// and the four bytes after it as an address.
fn scan_once<'a>(
    image: &PeImage<'a>,
    scan: &[Option<u8>],
) -> Result<((usize, &'a [u8]), u32), FootstepTableError> {
    let base = image.image_base();
    let text = image
        .sections()
        .find(|s| s.name_str() == Some(".text"))
        .ok_or_else(|| FootstepTableError::Exe("no .text section".to_owned()))?;
    let text_va = base.saturating_add(u64::from(text.virtual_address));
    let code = image
        .read_va(text_va, text.virtual_size.min(text.raw_size))
        .map_err(|e| FootstepTableError::Exe(e.to_string()))?;
    let len = scan.len().saturating_add(4);
    let found: Vec<(usize, u32)> = code
        .windows(len)
        .enumerate()
        .filter(|(_, w)| {
            scan.iter()
                .zip(w.iter())
                .all(|(want, got)| want.is_none_or(|b| b == *got))
        })
        .map(|(at, w)| (at, u32_at(w, scan.len())))
        .collect();
    let [(at, table)] = found.as_slice() else {
        return Err(FootstepTableError::Scan(found.len()));
    };
    Ok(((*at, code), *table))
}

/// The `.dat` file a `wchar_t*` name at `va` encodes: two units and a NUL;
/// `None` for anything else.
fn name_file(image: &PeImage<'_>, va: u32) -> Option<u32> {
    let units = image.read_va(u64::from(va), 6).ok()?;
    let [a0, a1, b0, b1, n0, n1] = <[u8; 6]>::try_from(units).ok()?;
    if [n0, n1] != [0, 0] {
        return None;
    }
    let (a, b) = (u16::from_le_bytes([a0, a1]), u16::from_le_bytes([b0, b1]));
    eden_assets::map::FileId::from_encoded_pair(a, b).map(eden_assets::map::FileId::get)
}

/// `count` little-endian words at `va`.
fn read_words(image: &PeImage<'_>, va: u32, count: u32) -> Result<Vec<u32>, FootstepTableError> {
    let raw = image
        .read_va(u64::from(va), count.saturating_mul(4))
        .map_err(|_| FootstepTableError::Table)?;
    Ok(raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32_at(w, 0))
        .collect())
}

/// The search pattern for the contact table: `data` and `count` come with it.
/// One match expected.
const CONTACT_BUILD_SCAN: [Option<u8>; 23] = [
    Some(0x68),
    None,
    None,
    None,
    None,
    Some(0x6A),
    None,
    Some(0xB9),
    None,
    None,
    None,
    None,
    Some(0xE8),
    None,
    None,
    None,
    None,
    Some(0xBA),
    Some(0x10),
    Some(0x00),
    Some(0x00),
    Some(0x00),
    Some(0xB9),
];

/// The search pattern for the source-0 token pairs: two tokens per material
/// bit.
const CONTACT_PAIRS_SCAN: [Option<u8>; 8] = [
    Some(0xE8),
    None,
    None,
    None,
    None,
    Some(0x8D),
    Some(0x3C),
    Some(0xC5),
];

/// The search pattern for the three contact-blow model names (`wchar_t*`; blows
/// 2, 1 and 0 in byte order). One match expected.
const CONTACT_BLOW_SCAN: [Option<u8>; 20] = [
    Some(0x83),
    Some(0xE9),
    Some(0x00),
    Some(0x74),
    None,
    Some(0x83),
    Some(0xE9),
    Some(0x01),
    Some(0x74),
    None,
    Some(0x83),
    Some(0xE9),
    Some(0x01),
    Some(0x0F),
    Some(0x85),
    None,
    None,
    None,
    None,
    Some(0xBF),
];

/// Where blows 1 and 0's names sit after [`CONTACT_BLOW_SCAN`]'s match:
/// `EB ?? BF name1` at `+24`, `EB ?? BF name0` at `+31`.
const CONTACT_BLOW_NAMES_AT: [(usize, usize); 2] = [(24, 27), (31, 34)];

/// The contact-blow values.
pub const CONTACT_BLOWS: usize = 3;

/// The miss sound's file.
pub const MISS_SOUND: u32 = crate::agent_model::cast::dat_name([0x3e45, 0x0104]);
/// The miss sound's script variable for the source (the attacker's weapon
/// sound).
pub const MISS_VAR_SOURCE: u32 = 0x590b_a63d;
/// The miss sound's script variable for the miss kind.
pub const MISS_VAR_KIND: u32 = 0x590b_c47e;
/// The miss sound's script variable for the high bit position of the victim's
/// material mask.
pub const MISS_VAR_MATERIAL: u32 = 0x590b_c668;
/// The blow shown for miss kind 0.
pub const MISS_BLOW: usize = 1;

/// The miss sound's play flags: `1`, `0x2001` when local.
#[must_use]
pub const fn miss_play_flags(local: bool) -> u32 {
    if local { 0x2001 } else { 1 }
}

/// The miss sound's three script variables: source, miss kind, and
/// the high bit position of `mask` (the highest set bit's index; `mask` is never 0,
/// [`material_mask`]).
#[must_use]
pub fn miss_vars(source: u32, kind: u32, mask: u32) -> [(u32, i32); 3] {
    let high = 31_u32.saturating_sub(mask.leading_zeros());
    let int = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    [
        (MISS_VAR_SOURCE, int(source)),
        (MISS_VAR_KIND, int(kind)),
        (MISS_VAR_MATERIAL, int(high)),
    ]
}

/// The contact hit's blow: `(flags & 1) << 1` — 0 a plain hit, 2 a critical.
#[must_use]
pub const fn contact_blow(critical: bool) -> usize {
    if critical { 2 } else { 0 }
}

/// The model per contact blow, read from the game executable at `game_exe`;
/// `None` where a name did not decode.
///
/// # Errors
///
/// [`FootstepTableError`]: the exe would not read, or the scan refuses
/// rather than guesses.
pub fn read_contact_blow_files(
    game_exe: &Path,
) -> Result<[Option<u32>; CONTACT_BLOWS], FootstepTableError> {
    let bytes = eden_exedata::file::read_exe(game_exe)
        .map_err(|e| FootstepTableError::Exe(e.to_string()))?;
    contact_blow_files(&bytes)
}

/// [`read_contact_blow_files`] over an executable already in memory.
///
/// # Errors
///
/// As [`read_contact_blow_files`].
pub fn contact_blow_files(
    game_image: &[u8],
) -> Result<[Option<u32>; CONTACT_BLOWS], FootstepTableError> {
    let image = PeImage::parse(game_image).map_err(|e| FootstepTableError::Exe(e.to_string()))?;
    let ((at, code), last_blow) = scan_once(&image, &CONTACT_BLOW_SCAN)?;
    let mut names = [last_blow; CONTACT_BLOWS];
    for (blow, (jmp, name)) in (0..2).rev().zip(CONTACT_BLOW_NAMES_AT) {
        let jmp_at = at.saturating_add(jmp);
        if code.get(jmp_at) != Some(&0xEB) || code.get(jmp_at.saturating_add(2)) != Some(&0xBF) {
            return Err(FootstepTableError::Table);
        }
        if let Some(slot) = names.get_mut(blow) {
            *slot = u32_at(code, at.saturating_add(name));
        }
    }
    Ok(names.map(|va| name_file(&image, va)))
}

/// The contact sound's per-voice script variables (each set to 1, only when
/// true): a critical hit's ([`CONTACT_VAR_CRITICAL`])
/// and a hit on a victim at no health ([`CONTACT_VAR_DEAD`]).
#[must_use]
pub const fn contact_vars(critical: bool, dead: bool) -> &'static [(u32, i32)] {
    match (critical, dead) {
        (false, false) => &[],
        (true, false) => &[(CONTACT_VAR_CRITICAL, 1)],
        (false, true) => &[(CONTACT_VAR_DEAD, 1)],
        (true, true) => &[(CONTACT_VAR_CRITICAL, 1), (CONTACT_VAR_DEAD, 1)],
    }
}

/// The pairs read: one per material bit (ten).
const CONTACT_MATERIAL_BITS: u32 = 10;

/// The search pattern for the per-source default names. One match expected.
const CONTACT_DEFAULTS_SCAN: [Option<u8>; 7] = [
    Some(0x85),
    Some(0xC9),
    Some(0x75),
    None,
    Some(0x8B),
    Some(0x0C),
    Some(0xB5),
];

/// The per-source defaults read: sources `0..=14`, the range
/// `contact_source_of_damage` and `Wield` give. 8..=14 are the damage types'
/// sources.
const CONTACT_SOURCES: u32 = 15;

/// How far past the pairs' match the source-0 fallback token is searched for.
const CONTACT_FALLBACK_REACH: usize = 0x40;

/// One contact table record: `u32 source, u32 material bit, wchar_t* name`.
const CONTACT_RECORD_WORDS: u32 = 3;

/// The source a source-0 hit plays as when the attacker's model has no
/// sound (`source + 3`).
pub const CONTACT_SOURCE_FALLBACK: u32 = 3;

/// The contact sound's play flags: type 1 with a handle (its script
/// variables are set on it); `| 0x2000` for a local attacker.
pub const CONTACT_PLAY_FLAGS: u32 = 0x1;
/// The script variable a critical hit sets.
pub const CONTACT_VAR_CRITICAL: u32 = 0xd206_4289;
/// The script variable a hit on a dead victim sets.
pub const CONTACT_VAR_DEAD: u32 = 0xd204_d98e;
/// The contact hit's radius for a local attacker with wield 4, 7 or 8 (bow,
/// wand, staff); else `0.0`.
pub const CONTACT_RANGED_RADIUS: f32 = 2000.0;

/// The contact sound source of a damage type: `3` for any other type.
#[must_use]
pub const fn contact_source_of_damage(damage: u32) -> u32 {
    match damage {
        3 => 9,
        4 => 0xc,
        5 => 0xd,
        6 => 8,
        7 | 0xd => 10,
        8 => 0xe,
        0xb => 0xb,
        _ => 3,
    }
}

/// The character action codes a new effect can be linked to.
pub mod action {
    /// Attack execute (character notify `0x01`).
    pub const ATTACK_EXECUTE: u32 = 0;
    /// Attack execute post (`0x02`).
    pub const ATTACK_EXECUTE_POST: u32 = 1;
    /// Missile execute (`164 NotifyLaunchPoint`).
    pub const MISSILE_EXECUTE: u32 = 0xb;
    /// Missile land (`167 NotifyProjectileLand`):
    /// it carries the damage type.
    pub const MISSILE_LAND: u32 = 0xc;
    /// Skill execute (`0x2E`).
    pub const SKILL_EXECUTE: u32 = 0x11;
    /// Skill execute post (`0x2F`).
    pub const SKILL_EXECUTE_POST: u32 = 0x12;
    /// Spell execute (`0x3A`).
    pub const SPELL_EXECUTE: u32 = 0x16;
}

/// The character notify ids that move the action context and are not
/// [`crate::casting::notify`]'s.
pub mod context_notify {
    /// Refresh composite (clears).
    pub const REFRESH_COMPOSITE: u32 = 0x0D;
    /// Skill execute post (sets [`super::action::SKILL_EXECUTE_POST`]).
    pub const SKILL_EXECUTE_POST: u32 = 0x2F;
}

/// The action a new effect is linked to, so that it is known what caused it:
/// one `(agent, action)` for the whole game.
///
/// - set by attack execute (0), attack execute post (1), missile execute
///   (`0xb`), missile land (`0xc`), skill execute (`0x11`), skill execute post
///   (`0x12`) and spell execute (`0x16`);
/// - cleared by the attack, skill and spell warmups, pickup, the four emotes,
///   refresh composite, equip, unequip, an unbound missile landing and a reset;
///   no other notify touches it;
/// - the link: that agent and the first action of that type still in its
///   queue; otherwise none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActionContext {
    /// `(agent, action)`; `None` for agent `0`.
    current: Option<(u32, u32)>,
}

/// An effect's action link: the action's agent (the attacker), type and, for
/// [`action::MISSILE_LAND`], its damage type (`0` otherwise).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContactLink {
    /// The attacker.
    pub attacker: u32,
    /// The character action.
    pub action: u32,
    /// The damage type of a missile's landing.
    pub damage: u32,
}

impl ActionContext {
    /// A notify that sets the context: `agent`'s `action`.
    pub fn set(&mut self, agent: u32, action: u32) {
        self.current = (agent != 0).then_some((agent, action));
    }

    /// A notify that clears it.
    pub fn clear(&mut self) {
        self.current = None;
    }

    /// The context's move for character notify `id` (an int notify) on `agent`:
    /// set, cleared, or (any other id) left alone.
    pub fn notify(&mut self, id: u32, agent: u32) {
        use crate::casting::notify as n;
        match id {
            n::ATTACK_EXECUTE => self.set(agent, action::ATTACK_EXECUTE),
            n::ATTACK_EXECUTE_POST => self.set(agent, action::ATTACK_EXECUTE_POST),
            n::SKILL_EXECUTE => self.set(agent, action::SKILL_EXECUTE),
            context_notify::SKILL_EXECUTE_POST => self.set(agent, action::SKILL_EXECUTE_POST),
            n::SPELL_EXECUTE => self.set(agent, action::SPELL_EXECUTE),
            n::ATTACK_WARMUP
            | n::SKILL_WARMUP
            | n::SPELL_WARMUP
            | n::PICKUP
            | n::EMOTE
            | n::EMOTE_LOOP
            | context_notify::REFRESH_COMPOSITE => self.clear(),
            _ => {}
        }
    }

    /// The link for a new effect: `queued(agent, action)` answers the first
    /// queued action of that type on that agent — `Some(its damage type)`,
    /// `None` when the agent or the action is gone.
    pub fn link(&self, queued: impl FnOnce(u32, u32) -> Option<u32>) -> Option<ContactLink> {
        let (attacker, action) = self.current?;
        let damage = queued(attacker, action)?;
        Some(ContactLink {
            attacker,
            action,
            damage,
        })
    }
}

/// The contact sound source for a hit linked to `link`
/// by an attacker whose weapon sound is `weapon`
/// ([`crate::agent_model::wield::weapon_sound`]): a missile's landing (`0xc`)
/// plays its damage type's source, a spell's execute (`0x16`) plays none, any
/// other action the weapon's.
#[must_use]
pub fn contact_source(link: &ContactLink, weapon: u8) -> Option<u32> {
    match link.action {
        action::MISSILE_LAND => Some(contact_source_of_damage(link.damage)),
        action::SPELL_EXECUTE => None,
        _ => Some(u32::from(weapon)),
    }
}

/// The contact hit's radius: for a local attacker, `2000` for wield 4, 7, 8
/// (bow, wand, staff), `0` for 5, 6; anything else `0`.
#[must_use]
pub fn contact_radius(local_attacker: bool, wield: u8) -> f32 {
    use crate::agent_model::wield::{WIELD_BOW, WIELD_STAFF, WIELD_WAND};
    if local_attacker && matches!(wield, WIELD_BOW | WIELD_WAND | WIELD_STAFF) {
        CONTACT_RANGED_RADIUS
    } else {
        0.0
    }
}

/// The contact sound's flags: [`CONTACT_PLAY_FLAGS`], `|`
/// [`PLAY_FLAG_LOCAL`] when the attacker is the local player, or else the
/// victim's status carries `0x400000`.
#[must_use]
pub const fn contact_play_flags(local: bool) -> u32 {
    if local {
        CONTACT_PLAY_FLAGS | PLAY_FLAG_LOCAL
    } else {
        CONTACT_PLAY_FLAGS
    }
}

/// Character notify `0x10..=0x12`'s kind (`id − 0x10`) whose bit `1` is the
/// contact hit's critical (`0x11`).
pub const DAMAGE_KIND_CRITICAL: u32 = 1;

/// The damage flag that keeps the contact hit from flinching the
/// victim: set when a stun, or a status update to dead, comes with the same hit
/// (the knockdown or the death plays instead).
pub const DAMAGE_FLAG_NO_FLINCH: u32 = 0x1_0000;

/// The victim's material bits from its class flags (a composite's item at a
/// body slot, else the model's geometry class flags): flags `1 → 1`, `8 →
/// 0x40`, `0x10 → 0x20`, `0x80 → 0x80`, `0x400 → 4`, `0x800 → 2`, `0x100 →
/// 0x100`, `0x2000 → 0x10`, `0x4000 → 0x200`; none of them is `8`.
#[must_use]
pub fn material_mask(class_flags: u32) -> u32 {
    const MAP: [(u32, u32); 8] = [
        (0x8, 0x40),
        (0x10, 0x20),
        (0x80, 0x80),
        (0x400, 0x4),
        (0x800, 0x2),
        (0x100, 0x100),
        (0x2000, 0x10),
        (0x4000, 0x200),
    ];
    let mask = MAP
        .iter()
        .filter(|&&(flag, _)| class_flags & flag != 0)
        .fold(class_flags & 1, |mask, &(_, bit)| mask | bit);
    if mask == 0 { MATERIAL_NONE } else { mask }
}

/// [`material_mask`]'s answer when no flag maps.
pub const MATERIAL_NONE: u32 = 8;

/// `source << 16 | bit`, the contact sound's hash key.
const fn contact_key(source: u32, bit: u32) -> u32 {
    source.wrapping_shl(16) | bit
}

/// The contact sounds: a table of `(source, material bit) → name` and the
/// source-0 model tokens, all read from the user's game executable.
///
/// **Not here:** the busy-crowd extra (a per-source client table,
/// sources 2–5 and 7: played with `0x41` one time in six once more than 15
/// contacts fell in its four-bucket window), whose clock is not known.
#[derive(Debug, Clone)]
pub struct ContactSounds {
    /// `source << 16 | bit` → `.dat` file id.
    by_key: std::collections::HashMap<u32, u32>,
    /// Per source, the file a hit plays when the table has none for its
    /// `(source, bit)`.
    defaults: Vec<Option<u32>>,
    /// Two model-sound tokens per material bit position.
    pairs: Vec<[u32; 2]>,
    /// The token tried after both of a pair.
    fallback: Option<u32>,
    rand: crate::footprints::Rand,
}

impl ContactSounds {
    /// Reads the tables from `game_exe`.
    ///
    /// # Errors
    ///
    /// [`FootstepTableError`]: a scan refuses rather than guesses.
    pub fn read(game_exe: &Path) -> Result<Self, FootstepTableError> {
        let bytes = eden_exedata::file::read_exe(game_exe)
            .map_err(|e| FootstepTableError::Exe(e.to_string()))?;
        Self::from_image(&bytes)
    }

    /// [`Self::read`] over an executable already in memory.
    ///
    /// # Errors
    ///
    /// As [`Self::read`].
    pub fn from_image(bytes: &[u8]) -> Result<Self, FootstepTableError> {
        let image = PeImage::parse(bytes).map_err(|e| FootstepTableError::Exe(e.to_string()))?;
        // `data` at +1 of the match, `count` (one byte) at +6.
        let ((at, code), _) = scan_once(&image, &CONTACT_BUILD_SCAN)?;
        let data = u32_at(code, at.saturating_add(1));
        let count = code
            .get(at.saturating_add(6))
            .map(|&c| u32::from(c))
            .ok_or(FootstepTableError::Table)?;
        let records = read_words(&image, data, count.saturating_mul(CONTACT_RECORD_WORDS))?;
        let mut by_key = std::collections::HashMap::new();
        for record in records.as_chunks::<3>().0 {
            let &[source, bit, name] = record;
            if let Some(file) = name_file(&image, name) {
                by_key.insert(contact_key(source, bit), file);
            }
        }
        let (_, defaults_va) = scan_once(&image, &CONTACT_DEFAULTS_SCAN)?;
        let defaults = read_words(&image, defaults_va, CONTACT_SOURCES)?
            .into_iter()
            .map(|name| (name != 0).then(|| name_file(&image, name)).flatten())
            .collect();
        let ((at, code), pairs_va) = scan_once(&image, &CONTACT_PAIRS_SCAN)?;
        let pairs = read_words(&image, pairs_va, CONTACT_MATERIAL_BITS.saturating_mul(2))?
            .as_chunks::<2>()
            .0
            .to_vec();
        let tail = code.get(at..).unwrap_or_default();
        let fallback = tail
            .windows(9)
            .take(CONTACT_FALLBACK_REACH)
            .find(|w| w.first() == Some(&0x68) && w.get(5..9) == Some(&[0xFF, 0x75, 0x08, 0xE8]))
            .map(|w| u32_at(w, 1));
        Ok(Self {
            by_key,
            defaults,
            pairs,
            fallback,
            rand: crate::footprints::Rand::default(),
        })
    }

    /// The per-source default for `source`, if the exe names one.
    #[must_use]
    pub fn default_file(&self, source: u32) -> Option<u32> {
        self.defaults
            .get(usize::try_from(source).ok()?)
            .copied()
            .flatten()
    }

    /// How many `(source, bit)` records named a file.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    /// Whether none did.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    /// The file for `(source, bit)`, if the table names one.
    #[must_use]
    pub fn file(&self, source: u32, bit: u32) -> Option<u32> {
        self.by_key.get(&contact_key(source, bit)).copied()
    }

    /// The pick for an attacker of sound `source` (its weapon sound, or
    /// [`contact_source_of_damage`]) hitting materials `mask` ([`material_mask`]);
    /// `model` is the attacker's (source 0 only). `None` for a
    /// mask of 0 or no sound.
    ///
    /// One of the mask's bits at `Rand % n` (the lowest kept after
    /// dropping that many), then source 0 tries the model's two tokens for
    /// the bit's position and the fallback token, else plays as source 3;
    /// the table answers `(source, bit)`.
    pub fn sound(
        &mut self,
        model: Option<&crate::agent_model::AgentModel>,
        source: u32,
        mask: u32,
    ) -> Option<u32> {
        let mut mask = mask;
        let n = mask.count_ones();
        if n == 0 {
            return None;
        }
        if n > 1 {
            for _ in 0..self.rand.next().checked_rem(n).unwrap_or(0) {
                mask &= mask.wrapping_sub(1);
            }
        }
        let bit = mask.isolate_lowest_one();
        // The default is the caller's source's, even after source 0 played
        // as 3 (indexed by the argument).
        let asked = source;
        let source = if source == 0 {
            // The high bit position of the one bit.
            let position = bit.trailing_zeros();
            let pair = self
                .pairs
                .get(usize::try_from(position).ok()?)
                .copied()
                .unwrap_or_default();
            for token in pair.into_iter().chain(self.fallback) {
                if let Some(file) = model.and_then(|m| self.model_sound(m, token)) {
                    return Some(file);
                }
            }
            CONTACT_SOURCE_FALLBACK
        } else {
            source
        };
        self.file(source, bit).or_else(|| self.default_file(asked))
    }

    /// One of `model`'s sounds for `token`, at `Rand % n`
    /// when there are several.
    fn model_sound(&mut self, model: &crate::agent_model::AgentModel, token: u32) -> Option<u32> {
        let sounds = model.sounds(token);
        let n = u32::try_from(sounds.len()).ok()?;
        let i = match n {
            0 => return None,
            1 => 0,
            n => self.rand.next().checked_rem(n)?,
        };
        sounds.get(usize::try_from(i).ok()?).copied()
    }
}

/// The footstep class a player's appearance word gives: its primary
/// profession (bits 20..=23). A player skeleton's sound records are keyed on
/// its own profession's class (a warrior skeleton: class 1 only).
#[must_use]
pub const fn class_of_appearance(appearance: u32) -> u32 {
    (appearance >> APPEARANCE_PROFESSION_SHIFT) & APPEARANCE_PROFESSION_MASK
}

/// The appearance word's primary-profession field.
const APPEARANCE_PROFESSION_SHIFT: u32 = 20;
/// See [`APPEARANCE_PROFESSION_SHIFT`].
const APPEARANCE_PROFESSION_MASK: u32 = 0xF;

/// The footstep's tile from the land type at the agent (`& 0x3C`):
/// a 0 becomes [`LAND_ON_PLANE`] or [`LAND_ON_TERRAIN`]; then `>> 2`.
#[must_use]
pub const fn land_tile(land_type: u32, on_plane: bool) -> u32 {
    let land = match (land_type, on_plane) {
        (0, true) => LAND_ON_PLANE,
        (0, false) => LAND_ON_TERRAIN,
        (land, _) => land,
    };
    land >> 2
}

/// A little-endian `u32` at `at`, zero past the end.
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0u8; 4];
    for (i, b) in word.iter_mut().enumerate() {
        *b = bytes.get(at.saturating_add(i)).copied().unwrap_or(0);
    }
    u32::from_le_bytes(word)
}

#[cfg(test)]
mod tests;
