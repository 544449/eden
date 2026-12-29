//! `CategorySettings.ini` — the sound categories every script voice is filed
//! under — and the token hash that names them.
//!
//! The file, its keys and the id packing are the client's; the same packing
//! names every script key.
//!
//! - **The file** is `.dat` file id [`CATEGORY_FILE_ID`] (175192), a plain
//!   ASCII INI that sound setup reads as the categories, with the keys
//!   `Volume`, `Effects`, `MinSounds`, `MaxSounds`, `SoundType`, `3DMode`,
//!   `Solo` and `Mute`. The retail file holds 47 sections.
//! - **The id** of a section is [`token_hash`] of its name. Packing the retail
//!   names reproduces every id a script uses (`ui` = `0x300000cb`, `ambloop`,
//!   `ambone`). Assumed: the other keys pack the same way (57 of 57 hashes
//!   decode to English tokens).
//!
//! # The three parser questions
//!
//! - **Minimum valid input**: zero bytes, which is a table with no sections.
//!   The profile read is a lenient reader; a line that is not a section, a comment or
//!   `key=value` is skipped, as is a value that is not a decimal integer.
//! - **Maximum allocation**: one [`Category`] per `[section]` line, so at most
//!   `len / 3` entries (`[a]` plus a line break); no other allocation is sized
//!   by the input.
//! - **Truncation / unknown version / invalid offset**: there is no version or
//!   offset. A truncated file is read up to its last complete line. A key
//!   before the first section is ignored. An absent key keeps the
//!   [`Category::default`] value, which is **Eden's choice** (the client's defaults
//!   are not known; every retail section sets all six keys it uses).

use std::collections::BTreeMap;

/// The `.dat` file id of `CategorySettings.ini` (
/// The categories are set up from it once it is downloaded).
pub const CATEGORY_FILE_ID: u32 = 175_192;

/// The base every packed token starts from.
const TOKEN_BASE: u32 = 0x3000_0000;

/// Characters a token packs; the client's section names are at most seven
/// lowercase letters (the file's own header comment says so).
const TOKEN_LEN: usize = 7;

/// Radix of a letter position in the packing.
const LETTER_RADIX: u32 = 23;

/// The client's offline token hash: `0x30000000 + v0 + r0·(v1 + r1·(v2 + …))`
/// over the first seven bytes, wrapping, where a letter has radix 23 and the
/// value below and anything else (the NUL padding) has radix 1 and value 0.
///
/// The client never runs this: the sound token hash is the identity and the keys
/// arrive pre-hashed. Eden needs it to name categories from the INI.
#[must_use]
pub fn token_hash(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut acc: u32 = 0;
    for i in (0..TOKEN_LEN).rev() {
        let (value, radix) = bytes.get(i).map_or((0, 1), |&c| letter(c));
        acc = value.wrapping_add(radix.wrapping_mul(acc));
    }
    acc.wrapping_add(TOKEN_BASE)
}

/// One position's `(value, radix)`. The value skips `j`, `u`, `y`, and folds
/// `v` and `z`, as the packing does: `c − 'a' − [c>'j'] − [c>'u'] − [c>'y']
/// − [c=='z'] − 4·[c=='v']`.
fn letter(c: u8) -> (u32, u32) {
    if !c.is_ascii_lowercase() {
        return (0, 1);
    }
    let mut v = u32::from(c.saturating_sub(b'a'));
    for (cond, sub) in [
        (c > b'j', 1),
        (c > b'u', 1),
        (c > b'y', 1),
        (c == b'z', 1),
        (c == b'v', 4),
    ] {
        if cond {
            v = v.saturating_sub(sub);
        }
    }
    (v, LETTER_RADIX)
}

/// One `[section]` of the file.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Category {
    /// The section name, as written.
    pub name: String,
    /// [`token_hash`] of the name: the id scripts pass to `SET_CATEGORY`.
    pub id: u32,
    /// `Volume`: millibels added to every voice in the category
    /// (the volume computation).
    pub volume_millibels: i32,
    /// `Effects`: the EAX wet-mix attenuation, millibels.
    pub effects_millibels: i32,
    /// `MinSounds`: the voice cap at performance scale 0.
    pub min_sounds: u32,
    /// `MaxSounds`: the voice cap at performance scale 1.
    pub max_sounds: u32,
    /// `SoundType`: the sound type bus (0 Background … 4 Dialog) that
    /// `SET_CATEGORY` writes into a voice's type nibble.
    pub sound_type: u32,
    /// `3DMode`: the index into the VM's mode table that a context's first
    /// `PLAY` ORs in (0 = 2-D, 1 = 3-D fixed,
    /// 2 = 3-D movable, by the table's values).
    pub mode_3d: u32,
    /// `Solo`.
    pub solo: bool,
    /// `Mute`.
    pub mute: bool,
}

/// The parsed file: categories by id, iterated in id order. A section whose
/// id repeats an earlier one replaces it (the last section wins).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CategoryTable {
    by_id: BTreeMap<u32, Category>,
}

/// The `default` section's id.
pub const DEFAULT_CATEGORY_ID: u32 = 0xD2FA_8D3F;

impl CategoryTable {
    /// Reads `CategorySettings.ini`. Infallible: see the module docs.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        let mut by_id = BTreeMap::new();
        let mut current: Option<Category> = None;
        for raw in bytes.split(|&b| b == b'\n') {
            let line = trim(raw);
            if line.is_empty() || line.first() == Some(&b';') {
                continue;
            }
            if let Some(name) = line.strip_prefix(b"[").and_then(|l| l.strip_suffix(b"]")) {
                if let Some(done) = current.take() {
                    by_id.insert(done.id, done);
                }
                let name = String::from_utf8_lossy(trim(name)).into_owned();
                current = Some(Category {
                    id: token_hash(&name),
                    name,
                    ..Category::default()
                });
                continue;
            }
            let (Some(category), Some(eq)) =
                (current.as_mut(), line.iter().position(|&b| b == b'='))
            else {
                continue;
            };
            let key = trim(line.get(..eq).unwrap_or_default());
            let value = trim(line.get(eq.saturating_add(1)..).unwrap_or_default());
            let Some(value) = std::str::from_utf8(value)
                .ok()
                .and_then(|v| v.parse::<i32>().ok())
            else {
                continue;
            };
            let unsigned = u32::try_from(value).unwrap_or(0);
            match key {
                b"Volume" => category.volume_millibels = value,
                b"Effects" => category.effects_millibels = value,
                b"MinSounds" => category.min_sounds = unsigned,
                b"MaxSounds" => category.max_sounds = unsigned,
                b"SoundType" => category.sound_type = unsigned,
                b"3DMode" => category.mode_3d = unsigned,
                b"Solo" => category.solo = value != 0,
                b"Mute" => category.mute = value != 0,
                _ => {}
            }
        }
        if let Some(done) = current {
            by_id.insert(done.id, done);
        }
        Self { by_id }
    }

    /// The category with this id.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Category> {
        self.by_id.get(&id)
    }

    /// The category getter `(id)`: the category, or `default` when the id
    /// is unknown. Assumed: an unknown id falls back as a voice without a
    /// category does, which the client gives the default category.
    #[must_use]
    pub fn resolve(&self, id: u32) -> Option<&Category> {
        self.by_id
            .get(&id)
            .or_else(|| self.by_id.get(&DEFAULT_CATEGORY_ID))
    }

    /// Every category, by id.
    pub fn iter(&self) -> impl Iterator<Item = &Category> {
        self.by_id.values()
    }

    /// How many sections were read.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Whether no section was read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// ASCII whitespace (including the CR of a CRLF file) off both ends.
fn trim(bytes: &[u8]) -> &[u8] {
    bytes.trim_ascii()
}
