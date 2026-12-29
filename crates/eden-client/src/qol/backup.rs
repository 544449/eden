//! GWToolbox's Backup module (`Modules/BackupModule.cpp`): ZIP archives of
//! the settings folder, written and read here with no compression (STORE)
//! and no other dependency, as GWToolbox's own writer.
//!
//! - `zip_write` (50-119): [`zip`].
//! - `zip_extract` (123-227): [`unzip`] (the host writes the files).
//! - `is_valid_zip` (231-241): [`is_zip`].
//! - The extension lists (248-253): [`TEXT_EXTS`], [`IMAGE_EXTS`],
//!   [`AUDIO_EXTS`], [`ALWAYS_EXCLUDED`].
//! - `is_extension_allowed`, `collect_files`' filter (255-332): [`included`].
//! - `get_dos_dt` (21-26): [`dos_date_time`].
//! - `FilenameTimestamp` (`TextUtils_Time.cpp` 44-50): [`filename_timestamp`].
//! - `backup_{ts}.zip` (482), `backups/auto_{ts}.zip` (464): [`backup_name`],
//!   [`auto_backup_name`], [`BACKUPS_DIR`].
//!
//! **OURS**: the info entry names Eden (`_eden_backup.txt`, "Eden Settings
//! Backup"), not GWToolbox. [`unzip`] bounds every read: a short or
//! malformed archive yields the entries read so far.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) `BackupModule.cpp`.

use crate::session::motd::crc32;

/// `TEXT_EXTS`, and Eden's settings file's (**OURS**: GWToolbox's settings
/// are `.ini` and `.json`).
pub const TEXT_EXTS: [&str; 7] = [".ini", ".json", ".txt", ".tsv", ".csv", ".xml", ".toml"];
/// `IMAGE_EXTS`.
pub const IMAGE_EXTS: [&str; 5] = [".png", ".jpg", ".jpeg", ".bmp", ".dds"];
/// `AUDIO_EXTS`.
pub const AUDIO_EXTS: [&str; 3] = [".mp3", ".wav", ".ogg"];
/// `ALWAYS_EXCLUDED`: never archived.
pub const ALWAYS_EXCLUDED: [&str; 7] = [".dmp", ".zip", ".dll", ".exe", ".old", ".pdb", ".lib"];
/// The auto-backups' folder under the settings folder (never archived).
pub const BACKUPS_DIR: &str = "backups";
/// The info entry's name (**OURS**: GWToolbox's `_gwtoolbox_backup.txt`).
pub const INFO_NAME: &str = "_eden_backup.txt";

const LOCAL_SIG: u32 = 0x0403_4B50;
const CENTRAL_SIG: u32 = 0x0201_4B50;
const END_SIG: u32 = 0x0605_4B50;
/// The end record's size without its comment.
const END_LEN: usize = 22;
/// The local header's fixed part.
const LOCAL_LEN: usize = 30;
/// The central record's fixed part.
const CENTRAL_LEN: usize = 46;
/// Version 2.0 (made by, needed).
const VERSION: u16 = 20;
/// General purpose flag bit 11: UTF-8 names.
const UTF8: u16 = 0x0800;

/// `BackupModule::Settings`: the kinds of file a backup takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kinds {
    /// `backup_text_files` (on).
    pub text: bool,
    /// `backup_image_files` (off).
    pub image: bool,
    /// `backup_audio_files` (off).
    pub audio: bool,
}

impl Default for Kinds {
    fn default() -> Self {
        Self {
            text: true,
            image: false,
            audio: false,
        }
    }
}

impl Kinds {
    /// `CreateAutoBackup`'s `text_only`: text files whatever the settings.
    pub const TEXT_ONLY: Self = Self {
        text: true,
        image: false,
        audio: false,
    };
}

/// A file of an archive: its name (forward slashes) and bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The path under the settings folder, `/`-separated.
    pub name: String,
    /// The bytes.
    pub data: Vec<u8>,
}

/// Whether a file with `extension` (with its dot, any case) is archived
/// for `kinds`: never an [`ALWAYS_EXCLUDED`] one; else a text, image or
/// audio one whose kind is on.
#[must_use]
pub fn included(extension: &str, kinds: Kinds) -> bool {
    let ext = extension.to_ascii_lowercase();
    let is = |list: &[&str]| list.contains(&ext.as_str());
    !is(&ALWAYS_EXCLUDED)
        && ((kinds.text && is(&TEXT_EXTS))
            || (kinds.image && is(&IMAGE_EXTS))
            || (kinds.audio && is(&AUDIO_EXTS)))
}

/// `get_dos_dt`: the DOS time and date words of a local time.
#[must_use]
pub fn dos_date_time(
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
) -> (u16, u16) {
    // The seconds in two-second units.
    let time = (u16::from(hour) << 11) | (u16::from(minute) << 5) | u16::from(second >> 1);
    let date = (year.saturating_sub(1980) << 9) | (u16::from(month) << 5) | u16::from(day);
    (time, date)
}

/// `FilenameTimestamp`: `YYYY-MM-DD_hh-mm-ss`.
#[must_use]
pub fn filename_timestamp(
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
) -> String {
    format!("{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}")
}

/// "Create backup now..."'s default file name.
#[must_use]
pub fn backup_name(timestamp: &str) -> String {
    format!("backup_{timestamp}.zip")
}

/// `CreateAutoBackup`'s file name (in [`BACKUPS_DIR`]).
#[must_use]
pub fn auto_backup_name(timestamp: &str) -> String {
    format!("auto_{timestamp}.zip")
}

/// `add_info_entry`: the archive's first entry, naming it.
#[must_use]
pub fn info_entry(timestamp: &str, version: &str) -> Entry {
    Entry {
        name: INFO_NAME.to_owned(),
        data: format!("Eden Settings Backup\nTimestamp: {timestamp}\nVersion: {version}\n")
            .into_bytes(),
    }
}

fn w16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn w32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// A length as a ZIP field (saturated: a settings file is far below 4 GiB).
fn len32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn len16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// `zip_write`: the archive of `entries`, stored, every entry stamped
/// `(time, date)` ([`dos_date_time`]), UTF-8 names, no comment.
#[must_use]
pub fn zip(entries: &[Entry], (time, date): (u16, u16)) -> Vec<u8> {
    let mut out = Vec::new();
    let mut offsets = Vec::with_capacity(entries.len());
    let crcs: Vec<u32> = entries.iter().map(|e| crc32(&e.data)).collect();
    for (e, &crc) in entries.iter().zip(&crcs) {
        offsets.push(len32(out.len()));
        w32(&mut out, LOCAL_SIG);
        w16(&mut out, VERSION);
        w16(&mut out, UTF8);
        w16(&mut out, 0);
        w16(&mut out, time);
        w16(&mut out, date);
        w32(&mut out, crc);
        w32(&mut out, len32(e.data.len()));
        w32(&mut out, len32(e.data.len()));
        w16(&mut out, len16(e.name.len()));
        w16(&mut out, 0);
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&e.data);
    }
    let cd_offset = len32(out.len());
    for ((e, &crc), &offset) in entries.iter().zip(&crcs).zip(&offsets) {
        w32(&mut out, CENTRAL_SIG);
        w16(&mut out, VERSION);
        w16(&mut out, VERSION);
        w16(&mut out, UTF8);
        w16(&mut out, 0);
        w16(&mut out, time);
        w16(&mut out, date);
        w32(&mut out, crc);
        w32(&mut out, len32(e.data.len()));
        w32(&mut out, len32(e.data.len()));
        w16(&mut out, len16(e.name.len()));
        w16(&mut out, 0);
        w16(&mut out, 0);
        w16(&mut out, 0);
        w16(&mut out, 0);
        w32(&mut out, 0);
        w32(&mut out, offset);
        out.extend_from_slice(e.name.as_bytes());
    }
    let cd_size = len32(out.len()).saturating_sub(cd_offset);
    w32(&mut out, END_SIG);
    w16(&mut out, 0);
    w16(&mut out, 0);
    w16(&mut out, len16(entries.len()));
    w16(&mut out, len16(entries.len()));
    w32(&mut out, cd_size);
    w32(&mut out, cd_offset);
    w16(&mut out, 0);
    out
}

/// `is_valid_zip`: the file starts with a local header or (an empty
/// archive) the end record.
#[must_use]
pub fn is_zip(head: &[u8]) -> bool {
    r32(head, 0).is_some_and(|sig| sig == LOCAL_SIG || sig == END_SIG)
}

fn r16(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([*s.first()?, *s.get(1)?]))
}

fn r32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([
        *s.first()?,
        *s.get(1)?,
        *s.get(2)?,
        *s.get(3)?,
    ]))
}

/// A name `zip_extract` writes: no `..` anywhere, not starting with `/`
/// ("basic path-traversal guard"), not empty. **OURS** too: no `\`-rooted
/// or drive (`C:`) name, which the host's join would take as absolute.
#[must_use]
pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains("..")
        && !name.starts_with('/')
        && !name.starts_with('\\')
        && !name.contains(':')
}

/// `zip_extract`: the stored entries of `bytes` with a [`safe_name`], in
/// the central directory's order. The end record is found scanning back
/// from the end (at most a 65535-byte comment); a compressed entry or one
/// whose local header is missing is skipped.
#[must_use]
pub fn unzip(bytes: &[u8]) -> Vec<Entry> {
    let mut out = Vec::new();
    let max_scan = bytes.len().min(END_LEN.saturating_add(0xFFFF));
    let Some(end) = (END_LEN..=max_scan)
        .map(|off| bytes.len().saturating_sub(off))
        .find(|&at| r32(bytes, at) == Some(END_SIG))
    else {
        return out;
    };
    let (Some(count), Some(cd_offset)) = (
        r16(bytes, end.saturating_add(10)),
        r32(bytes, end.saturating_add(16)),
    ) else {
        return out;
    };
    let mut at = usize::try_from(cd_offset).unwrap_or(usize::MAX);
    let mut locals = std::collections::BTreeSet::new();
    let mut taken = 0_usize;
    for _ in 0..count {
        if r32(bytes, at) != Some(CENTRAL_SIG) {
            break;
        }
        let field = |off: usize| r16(bytes, at.saturating_add(off));
        let (Some(method), Some(size), Some(name_len), Some(extra), Some(comment), Some(local)) = (
            field(10),
            r32(bytes, at.saturating_add(24)),
            field(28),
            field(30),
            field(32),
            r32(bytes, at.saturating_add(42)),
        ) else {
            break;
        };
        let name_at = at.saturating_add(CENTRAL_LEN);
        let Some(name) = bytes.get(name_at..name_at.saturating_add(usize::from(name_len))) else {
            break;
        };
        let name = String::from_utf8_lossy(name).into_owned();
        at = name_at
            .saturating_add(usize::from(name_len))
            .saturating_add(usize::from(extra))
            .saturating_add(usize::from(comment));
        if method != 0 || !safe_name(&name) {
            continue;
        }
        let local = usize::try_from(local).unwrap_or(usize::MAX);
        if r32(bytes, local) != Some(LOCAL_SIG) {
            continue;
        }
        let (Some(l_name), Some(l_extra)) = (
            r16(bytes, local.saturating_add(26)),
            r16(bytes, local.saturating_add(28)),
        ) else {
            continue;
        };
        let data_at = local
            .saturating_add(LOCAL_LEN)
            .saturating_add(usize::from(l_name))
            .saturating_add(usize::from(l_extra));
        let size = usize::try_from(size).unwrap_or(usize::MAX);
        let Some(data) = data_at
            .checked_add(size)
            .and_then(|end| bytes.get(data_at..end))
        else {
            continue;
        };
        // A stored archive holds each entry's bytes once: a record naming a
        // local header already taken, or one that would take more bytes than
        // the archive holds, is a crafted copy (OURS: 65535 records on one
        // large entry would ask for terabytes).
        let total = taken.saturating_add(data.len());
        if !locals.insert(local) || total > bytes.len() {
            continue;
        }
        taken = total;
        out.push(Entry {
            name,
            data: data.to_vec(),
        });
    }
    out
}

#[cfg(test)]
mod tests;
