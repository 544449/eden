//! The client's stored prefs into the Options model, **read only**: the
//! account blob's flag and value records (`AtoC 22`; `crate::prefs::read_records`),
//! a character blob's (`StoC 181`, same walk), and the LOCAL INI the client
//! keeps in the archive file id 3. Nothing here writes a
//! blob, an INI or the archive, and nothing is sent.
//!
//! # The serial ids
//!
//! A record carries a pref's **serial id**, not its table index, and the
//! client applies it only when the table's location is the blob's.
//! [`FLAG_WIRE`], [`VALUE_WIRE`] and [`WINDOW_WIRE`] are those two columns of
//! the client's flag, value and window tables, by table index — the wire's
//! identity. **Location**, from the tables: `ClockMode` (value `0x27`) is ACCT
//! and `SealedSeed`, `SealedCount`, `LastLoginMethod` are LOCAL; `SkillList*`
//! (`0x10`–`0x12`) and `Vote` are ACCT (10 ACCT values).
//!
//! # The LOCAL INI (the client's profile parse)
//!
//! UTF-16LE with a leading `U+FEFF` (else nothing is read). The client's parse: `[` opens a
//! section name up to `]`; a `;` at a line's start (after the BOM or whitespace) comments to the
//! line's end; a key runs to `=` (trailing whitespace dropped); a value runs to the line's end,
//! `"` toggling a quoted span and `,` separating several values. Every LOCAL pref is in section
//! `Prefs`, keyed by its table name. Assumed: keys compare case-insensitively; a value is a
//! decimal `u32` (as the client's profile write puts it); the first of several values is the one
//! read.
//!
//! **Only the keys in [`LOCAL_INI`] are kept** while parsing: the store also
//! holds `Email` and `Security` (personal data), which this module never
//! copies out of the bytes it was handed.
//!
//! # Binary parsing
//!
//! - **Minimum valid input:** the BOM; a blob as `crate::prefs` says.
//! - **Maximum allocation:** the kept INI pairs, at most one per
//!   [`LOCAL_INI`] row; the records, `crate::prefs`' bound. An INI longer than
//!   [`MAX_INI_BYTES`] is refused whole.
//! - **Truncation, unknown version, invalid offset:** an odd trailing byte is
//!   ignored; a line with no `=` is skipped; a value that will not parse is
//!   skipped and counted ([`IniImport::skipped`]).

use super::{OptionsPrefs, PrefId, enum_pref, flag, value};
use crate::prefs::{PrefLocation, PrefRecords};

/// A table entry's preference location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// 0: the auth server's blob.
    Acct,
    /// 1: the game server's blob.
    Char,
    /// 2: the INI in the archive.
    Local,
}

use Location::{Acct as A, Char as C, Local as L};

/// A table entry: the serial id a record carries, and where the client
/// stores it.
pub type Wire = (u8, Location);

/// The client's flag table, by preference flag index.
#[rustfmt::skip]
pub const FLAG_WIRE: [Wire; 114] = [
    (72, A), (73, A), (17, A), (16, A), (31, A), (35, A), (18, A), (19, A),
    (20, A), (21, A), (22, A), (36, C), (58, C), (10, C), (11, C), (12, C),
    (13, C), (48, A), (76, A), (49, L), (40, L), (9, A), (5, A), (3, A),
    (47, A), (38, A), (37, A), (63, A), (64, A), (65, A), (66, A), (67, A),
    (68, A), (69, A), (70, A), (71, A), (30, A), (79, A), (53, A), (54, A),
    (55, A), (56, A), (57, A), (52, A), (1, L), (15, L), (2, L), (4, A),
    (6, C), (7, C), (77, A), (43, A), (42, A), (50, A), (34, L), (39, L),
    (33, L), (60, A), (75, A), (14, A), (78, A), (25, A), (26, A), (27, A),
    (28, A), (29, L), (8, A), (61, L), (62, L), (41, A), (74, A), (80, L),
    (81, L), (82, L), (83, L), (84, L), (85, L), (86, L), (87, L), (88, A),
    (89, L), (90, L), (91, L), (92, L), (93, L), (94, A), (95, A), (96, A),
    (97, A), (98, A), (99, A), (100, A), (101, A), (102, L), (103, L), (104, L),
    (105, L), (106, L), (109, L), (107, L), (108, L), (110, L), (111, L), (112, L),
    (113, L), (114, L), (115, L), (116, L), (117, A), (118, A), (119, L), (120, L),
    (121, A), (122, L),
];

/// The client's value table, by preference-value id.
#[rustfmt::skip]
pub const VALUE_WIRE: [Wire; 45] = [
    (27, A), (16, L), (14, L), (29, A), (30, A), (31, A), (32, A), (21, L),
    (15, L), (12, L), (0, L), (20, L), (13, L), (1, L), (2, L), (3, L),
    (24, A), (25, A), (26, A), (17, L), (23, L), (4, L), (28, L), (9, L),
    (18, L), (10, L), (11, L), (19, L), (33, A), (5, L), (6, L), (7, L),
    (8, L), (34, L), (35, L), (36, L), (37, L), (38, L), (39, L), (40, A),
    (41, L), (42, L), (43, L), (44, L), (45, L),
];

/// The client's window-info table, by preference-window id.
#[rustfmt::skip]
pub const WINDOW_WIRE: [Wire; 106] = [
    (49, A), (50, A), (55, A), (44, A), (3, A), (58, A), (103, A), (0, A),
    (77, A), (78, A), (7, A), (82, A), (5, A), (48, A), (104, A), (56, A),
    (76, A), (54, A), (53, A), (105, A), (57, A), (59, A), (107, A), (10, A),
    (6, A), (60, A), (4, A), (45, A), (61, A), (29, A), (62, A), (11, A),
    (13, A), (12, A), (8, A), (63, A), (106, A), (9, A), (1, A), (14, A),
    (15, A), (28, A), (18, A), (19, A), (20, A), (90, A), (21, A), (22, A),
    (23, A), (47, A), (24, A), (25, A), (80, A), (26, A), (27, A), (68, A),
    (69, A), (70, A), (31, A), (17, A), (39, A), (81, A), (32, A), (33, A),
    (93, A), (89, A), (34, A), (42, A), (35, A), (46, A), (36, A), (91, A),
    (51, A), (65, A), (66, L), (85, A), (30, A), (16, A), (84, A), (86, A),
    (87, A), (88, A), (79, A), (37, A), (64, A), (38, A), (92, A), (52, A),
    (83, A), (71, A), (72, A), (73, A), (74, A), (75, A), (40, A), (67, A),
    (43, A), (94, C), (95, A), (96, A), (97, A), (98, A), (99, A), (100, A),
    (101, A), (102, A),
];

/// The flag table ([`FLAG_WIRE`]), by preference flag index.
#[must_use]
pub const fn flags() -> &'static [Wire] {
    &FLAG_WIRE
}

/// The value table ([`VALUE_WIRE`]), by preference-value id.
#[must_use]
pub const fn values() -> &'static [Wire] {
    &VALUE_WIRE
}

/// The window-info table ([`WINDOW_WIRE`]), by preference-window id.
#[must_use]
pub const fn windows() -> &'static [Wire] {
    &WINDOW_WIRE
}

/// The preference flag index with `serial` at `location`.
#[must_use]
pub fn flag_for(serial: u32, location: Location) -> Option<u8> {
    flags()
        .iter()
        .position(|&(s, at)| u32::from(s) == serial && at == location)
        .and_then(|i| u8::try_from(i).ok())
}

/// The ACCT value `index`'s word in the account blob (`AtoC 22`), the
/// last record's; `None` when the blob has none (or `index` is not ACCT).
#[must_use]
pub fn account_value(blob: &[u8], index: u8) -> Option<u32> {
    let &(wire, location) = values().get(usize::from(index))?;
    if location != Location::Acct {
        return None;
    }
    let (_, records) = crate::prefs::read_records(PrefLocation::Account, blob);
    records
        .values
        .iter()
        .rev()
        .find(|&&(serial, _)| serial == u32::from(wire))
        .map(|&(_, value)| value)
}

/// The preference-value id with `serial` at `location`.
#[must_use]
pub fn value_for(serial: u32, location: Location) -> Option<u8> {
    values()
        .iter()
        .position(|&(s, at)| u32::from(s) == serial && at == location)
        .and_then(|i| u8::try_from(i).ok())
}

const fn location_of(location: PrefLocation) -> Location {
    match location {
        PrefLocation::Account => Location::Acct,
        PrefLocation::Character => Location::Char,
    }
}

/// The chat filter level from flags 2 and 3 — `2` if flag 2,
/// else `1` if not flag 3, else `0`.
const fn chat_filter_level(max: bool, none: bool) -> u32 {
    if max {
        2
    } else if !none {
        1
    } else {
        0
    }
}

/// The anti-aliasing row (`PrefId::AntiAlias`) from enum 1 and flag `0x63`
/// (the graphics dialog's apply, inverted): MSAA `1..=4` → rows 2..=5, else
/// FXAA → row 1, else 0. Assumed: the dialog reads the pair this way.
const fn anti_alias_row(multisample: u32, fxaa: bool) -> u32 {
    match multisample {
        1..=4 => multisample.saturating_add(1),
        _ if fxaa => 1,
        _ => 0,
    }
}

/// What an import changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// Prefs the model took.
    pub applied: usize,
    /// Records for a pref the model does not own, or another location's.
    pub ignored: usize,
}

/// A blob's records ([`crate::prefs::read_records`]) into `prefs`' imported
/// layer, each only where the table says it lives at `location`.
pub fn import_records(
    prefs: &mut OptionsPrefs,
    location: PrefLocation,
    records: &PrefRecords,
) -> Imported {
    let at = location_of(location);
    let mut out = Imported::default();
    let (mut filter_max, mut filter_none) = (None, None);
    for &(serial, on) in &records.flags {
        let Some(index) = flag_for(serial, at) else {
            out.ignored = out.ignored.saturating_add(1);
            continue;
        };
        match index {
            flag::CHAT_FILTER_MAX => filter_max = Some(on),
            flag::CHAT_FILTER_NONE => filter_none = Some(on),
            _ => {
                if prefs.import(PrefId::Flag(index), u32::from(on)) {
                    out.applied = out.applied.saturating_add(1);
                } else {
                    out.ignored = out.ignored.saturating_add(1);
                }
            }
        }
    }
    if filter_max.is_some() || filter_none.is_some() {
        // A half the blob did not carry stays at its default (both 1).
        let level = chat_filter_level(filter_max.unwrap_or(true), filter_none.unwrap_or(true));
        if prefs.import(PrefId::ChatFilter, level) {
            out.applied = out.applied.saturating_add(1);
        }
    }
    for &(serial, v) in &records.values {
        let Some(index) = value_for(serial, at) else {
            out.ignored = out.ignored.saturating_add(1);
            continue;
        };
        if prefs.import(PrefId::Value(index), v) {
            out.applied = out.applied.saturating_add(1);
        } else {
            out.ignored = out.ignored.saturating_add(1);
        }
    }
    out
}

/// What an INI key feeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IniTarget {
    /// One pref.
    Pref(PrefId),
    /// `MultiSample` (enum 1): half of [`PrefId::AntiAlias`].
    MultiSample,
    /// The post-process FXAA (flag `0x63`): the other half.
    Fxaa,
}

const fn p(id: PrefId) -> IniTarget {
    IniTarget::Pref(id)
}

/// The LOCAL prefs the model owns, by the INI key the client writes (the
/// tables' name strings). Flag `0x5d`'s key `EnableGamepad` names the gamepad
/// modifier mode (hold or toggle), not a gamepad on/off switch.
pub const LOCAL_INI: &[(&str, IniTarget)] = &[
    (
        "EnableGamepad",
        p(PrefId::Flag(flag::GAMEPAD_MODIFIER_TOGGLE)),
    ),
    ("PostProcess", p(PrefId::Flag(flag::POST_PROCESS))),
    (
        "SoundGlobalFocus",
        p(PrefId::Flag(flag::SOUND_GLOBAL_FOCUS)),
    ),
    ("VerticalSync", p(PrefId::Flag(flag::VERTICAL_SYNC))),
    (
        "SoundOptimizeStereo",
        p(PrefId::Flag(flag::SOUND_OPTIMIZE_STEREO)),
    ),
    ("PlayerResolution", p(PrefId::Flag(flag::PLAYER_RESOLUTION))),
    ("NoLod", p(PrefId::Flag(flag::NO_LOD))),
    ("DpiScaling", p(PrefId::Flag(flag::DPI_SCALING))),
    ("HdUi", p(PrefId::Flag(flag::HD_UI))),
    ("PostProcBloomHD", p(PrefId::Flag(flag::BLOOM_HD))),
    ("PostProcFXAA", IniTarget::Fxaa),
    ("PostProcSSAO", p(PrefId::Flag(flag::SSAO))),
    (
        "GamepadAdvancedTargetingDynamicMode",
        p(PrefId::Flag(flag::GAMEPAD_DYNAMIC_TARGETING)),
    ),
    ("DialogPinning", p(PrefId::Flag(flag::DIALOG_PINNING))),
    (
        "StartMenuDragging",
        p(PrefId::Flag(flag::START_MENU_DRAGGING)),
    ),
    ("SoundSoftware3d", p(PrefId::Flag(flag::SOUND_SOFTWARE_3D))),
    ("HideAccountName", p(PrefId::Flag(flag::HIDE_ACCOUNT_NAME))),
    ("CrtEffect", p(PrefId::Flag(flag::CRT_EFFECT))),
    ("DisableImpostors", p(PrefId::Flag(flag::DISABLE_IMPOSTORS))),
    ("MobileHud", p(PrefId::Flag(flag::MOBILE_HUD))),
    ("MultiSample", IniTarget::MultiSample),
    ("Reflections", p(PrefId::Enum(enum_pref::REFLECTIONS))),
    ("ShaderQuality", p(PrefId::Enum(enum_pref::SHADER_QUALITY))),
    ("ShadowQuality", p(PrefId::Enum(enum_pref::SHADOW_QUALITY))),
    (
        "TerrainQuality",
        p(PrefId::Enum(enum_pref::TERRAIN_QUALITY)),
    ),
    ("UiScale", p(PrefId::Enum(enum_pref::INTERFACE_SIZE))),
    ("MobileUiScale", p(PrefId::Value(value::MOBILE_UI_SCALE))),
    ("FpsLimit", p(PrefId::Enum(enum_pref::FRAME_LIMITER))),
    ("FloaterScale", p(PrefId::Value(value::FLOATER_SCALE))),
    ("FullscreenGamma", p(PrefId::Value(value::FULLSCREEN_GAMMA))),
    ("SoundQuality", p(PrefId::Value(value::SOUND_QUALITY))),
    ("TextureLod", p(PrefId::Value(value::TEXTURE_LOD))),
    ("TexFilterMode", p(PrefId::Value(value::TEX_FILTER_MODE))),
    ("VolBackground", p(PrefId::Value(value::VOL_BACKGROUND))),
    ("VolDialog", p(PrefId::Value(value::VOL_DIALOG))),
    ("VolEffect", p(PrefId::Value(value::VOL_EFFECT))),
    ("VolMusic", p(PrefId::Value(value::VOL_MUSIC))),
    ("VolUi", p(PrefId::Value(value::VOL_UI))),
    ("CameraFov", p(PrefId::Value(value::CAMERA_FOV))),
    (
        "CameraRotationSpeed",
        p(PrefId::Value(value::CAMERA_ROTATION_SPEED)),
    ),
    (
        "ScreenBorderless",
        p(PrefId::Value(value::SCREEN_BORDERLESS)),
    ),
    ("VolMaster", p(PrefId::Value(value::VOL_MASTER))),
    ("PregameScene", p(PrefId::Value(value::PREGAME_SCENE))),
    ("Language", p(PrefId::Value(value::LANGUAGE))),
];

/// The largest INI Eden reads: **Eden's bound**, far above the client's
/// ~100 short lines.
pub const MAX_INI_BYTES: usize = 0x10000;

/// `U+FEFF`, the BOM the client's profile write puts first.
const BOM: u16 = 0xfeff;

/// The section every LOCAL pref is in.
pub const SECTION: &str = "Prefs";

/// Why an INI was not read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum IniError {
    /// Past [`MAX_INI_BYTES`].
    #[error("the local prefs file is {0} bytes, past Eden's bound")]
    TooLong(usize),
    /// No leading BOM: not read, as by the client.
    #[error("the local prefs file is not UTF-16 with a BOM")]
    NoBom,
}

/// What an INI import did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IniImport {
    /// Prefs the model took.
    pub applied: usize,
    /// Wanted keys whose value did not parse.
    pub skipped: usize,
}

/// The [`LOCAL_INI`] keys' values in section [`SECTION`] of `bytes`, as
/// text (module docs for the grammar). Nothing else is kept.
///
/// # Errors
///
/// [`IniError`]: too long, or no BOM.
pub fn read_ini(bytes: &[u8]) -> Result<Vec<(&'static str, String)>, IniError> {
    if bytes.len() > MAX_INI_BYTES {
        return Err(IniError::TooLong(bytes.len()));
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| {
            u16::from_le_bytes([
                c.first().copied().unwrap_or(0),
                c.get(1).copied().unwrap_or(0),
            ])
        })
        .collect();
    let Some((&BOM, rest)) = units.split_first() else {
        return Err(IniError::NoBom);
    };
    let text = String::from_utf16_lossy(rest);
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mut in_prefs = false;
    for line in text.split(['\r', '\n']) {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let name = rest.split(']').next().unwrap_or_default();
            in_prefs = name.trim().eq_ignore_ascii_case(SECTION);
            continue;
        }
        if !in_prefs {
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim_end();
        let Some(&(wanted, _)) = LOCAL_INI.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) else {
            continue;
        };
        if out.iter().any(|(k, _)| *k == wanted) {
            continue;
        }
        out.push((wanted, first_value(raw)));
    }
    Ok(out)
}

/// A value's first item: `"` toggles a quoted span, `,` outside one ends it.
fn first_value(raw: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    for c in raw.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => break,
            _ => out.push(c),
        }
    }
    out.trim().to_owned()
}

/// A value as the client reads it: a decimal `u32`; a negative decimal wraps
/// (assumed: `UiScale` −1 is stored as `u32::MAX`).
fn parse_unsigned(text: &str) -> Option<u32> {
    text.parse::<u32>().ok().or_else(|| {
        text.parse::<i32>()
            .ok()
            .map(|v| u32::from_le_bytes(v.to_le_bytes()))
    })
}

/// The LOCAL store's file id.
pub const LOCAL_PREFS_FILE_ID: u32 = 3;

/// Why the LOCAL store was not read from an archive.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LocalPrefsError {
    /// The archive would not open, or has no file id 3 (a client that never
    /// ran writes none).
    #[error("Gw.dat file id 3: {0}")]
    Archive(String),
    /// The file is not an INI Eden reads.
    #[error(transparent)]
    Ini(#[from] IniError),
}

/// The LOCAL INI's wanted pairs ([`read_ini`]) from the archive at `game_dat`.
/// Opens the file read only; never writes it.
///
/// # Errors
///
/// [`LocalPrefsError`].
pub fn read_local(
    game_dat: &std::path::Path,
) -> Result<Vec<(&'static str, String)>, LocalPrefsError> {
    let source = eden_store::LegacyArchiveSource::open(game_dat)
        .map_err(|e| LocalPrefsError::Archive(e.to_string()))?;
    let bytes = crate::geometry::fetch(&source, LOCAL_PREFS_FILE_ID)
        .map_err(|e| LocalPrefsError::Archive(e.to_string()))?;
    Ok(read_ini(&bytes)?)
}

/// An account blob (`AtoC 22`) into `prefs`' imported layer: its `'f'` and
/// `'v'` records ([`crate::prefs::read_records`]) through
/// [`import_records`].
pub fn import_account(prefs: &mut OptionsPrefs, blob: &[u8]) -> (crate::prefs::BlobLoad, Imported) {
    let (load, records) = crate::prefs::read_records(PrefLocation::Account, blob);
    (load, import_records(prefs, PrefLocation::Account, &records))
}

/// The playing character's blob (`StoC 181`) into `prefs`' imported layer:
/// `character` becomes the current one ([`OptionsPrefs::set_character`]),
/// then its `'f'`/`'v'` records apply at the CHAR location.
pub fn import_character(
    prefs: &mut OptionsPrefs,
    character: String,
    blob: &[u8],
) -> (crate::prefs::BlobLoad, Imported) {
    prefs.set_character(Some(character));
    let (load, records) = crate::prefs::read_records(PrefLocation::Character, blob);
    (
        load,
        import_records(prefs, PrefLocation::Character, &records),
    )
}

/// The INI's values into `prefs`' imported layer.
pub fn import_ini(prefs: &mut OptionsPrefs, pairs: &[(&'static str, String)]) -> IniImport {
    let mut out = IniImport::default();
    let (mut multisample, mut fxaa) = (None, None);
    for (key, text) in pairs {
        let Some(&(_, target)) = LOCAL_INI.iter().find(|(k, _)| k == key) else {
            continue;
        };
        let Some(v) = parse_unsigned(text) else {
            out.skipped = out.skipped.saturating_add(1);
            continue;
        };
        match target {
            IniTarget::Pref(id) => {
                if prefs.import(id, v) {
                    out.applied = out.applied.saturating_add(1);
                }
            }
            IniTarget::MultiSample => multisample = Some(v),
            IniTarget::Fxaa => fxaa = Some(v != 0),
        }
    }
    if multisample.is_some() || fxaa.is_some() {
        let row = anti_alias_row(multisample.unwrap_or(0), fxaa.unwrap_or(false));
        if prefs.import(PrefId::AntiAlias, row) {
            out.applied = out.applied.saturating_add(1);
        }
    }
    out
}
