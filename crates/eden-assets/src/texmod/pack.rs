//! A texture pack: `.tpf` (`TexMod`'s, obfuscated and encrypted), `.zip`
//! (a plain ZIP, with or without `texmod.def`) or a bare `.dds`, indexed by
//! the hash each entry replaces.
//! Images are **not** decoded here ([`super::image`] decodes one entry on
//! its first match).
//!
//! # The rules
//!
//! - **`.tpf`** ([`PackKind::Tpf`]): every byte is XOR-ed with `0xA4` at an
//!   even index and `0x3F` at an odd one, except the tail past
//!   `floor(len / 4) · 4`, which is all `0xA4`; then the trailing non-zero
//!   bytes are zeroed back to the last zero ([`deobfuscate_tpf`]). The result
//!   is a ZIP whose entries are `ZipCrypto`-encrypted with [`TPF_PASSWORD`].
//! - **`texmod.def`** present: each line `^[\/.]*([^|]+)\|([^\r\n]+)` names
//!   a hash (group 1) and an entry (group 2, matched exactly); a line that
//!   does not match, a hash of 0, or an entry the archive lacks is skipped.
//!   Absent: every non-directory entry is a texture, its hash read from its
//!   whole name.
//! - **The hash** is the leftmost `0[xX][0-9a-fA-F]{4,16}` ([`parse_hash`],
//!   greedy: 17 digits read the first 16).
//! - **Order**: entries keep file order (def order with a def, directory
//!   order without); the first entry for a hash wins ([`PackIndex::first`]).
//!
//! # Deviations from gMod (all three fixed)
//!
//! - (b) **The `.tpf` test is case-insensitive** ([`PackKind::from_path`]):
//!   gMod reads `.TPF` as a plain ZIP and the encrypted entries fail.
//! - (c) **A bare `.dds` is a one-entry pack** whose hash is read from its
//!   file name ([`Pack::open`]): GWToolbox's UI offers `.dds`, gMod fails it.
//! - (a), the removed pack that drops the textures below it, is the table's
//!   ([`super::table`]).
//!
//! # The parser questions
//!
//! 1. **Minimum valid input.** A `.zip`/`.tpf`: the 22-byte end record
//!    after de-obfuscation (no entries). `texmod.def`: a zero-length file
//!    (no entries). A `.dds`: any bytes; the image is checked when decoded.
//! 2. **Maximum allocation.** The input itself (the caller reads the file;
//!    [`MAX_PACK_BYTES`] is the cap [`read_pack_file`] applies, because the
//!    `.tpf` XOR covers the whole file); the ZIP index, bounded by the
//!    central directory ([`super::zip`]); `texmod.def` inflated to at most
//!    [`MAX_DEF_BYTES`] and indexed one entry per line. Entry data is read
//!    only by [`Pack::entry_data`], capped at [`super::zip::MAX_ENTRY_BYTES`].
//! 3. **Truncation, unknown version, invalid offset.** A pack that will not
//!    index is a [`PackError`] for that pack (skipped with a reason; a
//!    failed pack never fails the client). An entry that will not read is an
//!    error for that entry. There is no version field.
//!
//! Source: behaviour and interop constants read from gMod (GPL-3.0) and
//! GWToolbox++ (MIT) — no gMod code transcribed. The XOR keys and the password
//! are interop constants; the def grammar and the hash pattern are implemented
//! here by hand.

use std::collections::HashMap;
use std::path::Path;

use super::zip::{MAX_ENTRY_BYTES, ZipArchive, ZipEntry, ZipError, read_entry};

/// The `ZipCrypto` password of every `.tpf` (42 bytes; see the module
/// docs).
pub const TPF_PASSWORD: [u8; 42] = [
    0x73, 0x2A, 0x63, 0x7D, 0x5F, 0x0A, 0xA6, 0xBD, 0x7D, 0x65, 0x7E, 0x67, 0x61, 0x2A, 0x7F, 0x7F,
    0x74, 0x61, 0x67, 0x5B, 0x60, 0x70, 0x45, 0x74, 0x5C, 0x22, 0x74, 0x5D, 0x6E, 0x6A, 0x73, 0x41,
    0x77, 0x6E, 0x46, 0x47, 0x77, 0x49, 0x0C, 0x4B, 0x46, 0x6F,
];

/// The XOR keys of a `.tpf`: even index, odd index (and the tail).
const TPF_EVEN: u8 = 0xA4;
const TPF_ODD: u8 = 0x3F;

/// The entry that, when present, lists a ZIP's textures.
pub const DEF_NAME: &[u8] = b"texmod.def";

/// The largest `texmod.def` read (a line per texture; 16 MiB is far past
/// any pack).
pub const MAX_DEF_BYTES: usize = 16 << 20;

/// The largest pack file read whole (assumed: 2 GiB).
pub const MAX_PACK_BYTES: u64 = 2 << 30;

/// The hash pattern's digit bounds.
const MIN_DIGITS: usize = 4;
const MAX_DIGITS: usize = 16;

/// Undoes a `.tpf`'s byte obfuscation in place (see the module docs).
pub fn deobfuscate_tpf(bytes: &mut [u8]) {
    let whole = bytes.len() & !3;
    for (i, b) in bytes.iter_mut().enumerate() {
        *b ^= if i >= whole || i % 2 == 0 {
            TPF_EVEN
        } else {
            TPF_ODD
        };
    }
    for b in bytes.iter_mut().rev() {
        if *b == 0 {
            break;
        }
        *b = 0;
    }
}

/// The leftmost `0[xX][0-9a-fA-F]{4,16}` in `text`, greedy, as a number.
#[must_use]
pub fn parse_hash(text: &[u8]) -> Option<u64> {
    (0..text.len()).find_map(|at| {
        let rest = text.get(at..)?;
        if !matches!(rest, [b'0', b'x' | b'X', ..]) {
            return None;
        }
        let digits = rest
            .get(2..)?
            .iter()
            .take(MAX_DIGITS)
            .take_while(|b| b.is_ascii_hexdigit())
            .count();
        if digits < MIN_DIGITS {
            return None;
        }
        let hex = std::str::from_utf8(rest.get(2..)?.get(..digits)?).ok()?;
        u64::from_str_radix(hex, 16).ok()
    })
}

/// One `texmod.def` line that matched: its hash and entry name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefLine {
    /// The hash (group 1), non-zero.
    pub hash: u64,
    /// The entry name (group 2), as written.
    pub name: Vec<u8>,
}

/// The lines of `def` that match the grammar and carry a non-zero hash, in
/// file order (see the module docs).
#[must_use]
pub fn parse_def(def: &[u8]) -> Vec<DefLine> {
    def.split(|&b| b == b'\n')
        .filter_map(|line| {
            let start = line
                .iter()
                .position(|b| !matches!(b, b'\\' | b'/' | b'.'))?;
            let line = line.get(start..)?;
            let bar = line.iter().position(|&b| b == b'|')?;
            let (key, rest) = line.split_at(bar);
            let rest = rest.get(1..)?;
            let end = rest
                .iter()
                .position(|&b| b == b'\r' || b == b'\n')
                .unwrap_or(rest.len());
            let name = rest.get(..end)?;
            if key.is_empty() || name.is_empty() {
                return None;
            }
            let hash = parse_hash(key).filter(|&h| h != 0)?;
            Some(DefLine {
                hash,
                name: name.to_vec(),
            })
        })
        .collect()
}

/// What a pack file is, by its extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackKind {
    /// `.tpf`, any case (deviation (b)).
    Tpf,
    /// `.dds`, any case: a one-entry pack (deviation (c)).
    Dds,
    /// Anything else: a plain ZIP.
    Zip,
}

impl PackKind {
    /// `path`'s kind by its extension, compared case-insensitively.
    #[must_use]
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        if ext.eq_ignore_ascii_case("tpf") {
            Self::Tpf
        } else if ext.eq_ignore_ascii_case("dds") {
            Self::Dds
        } else {
            Self::Zip
        }
    }
}

/// One texture a pack offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackEntry {
    /// The hash it replaces (non-zero).
    pub hash: u64,
    /// Its name in the pack (the file name of a bare `.dds`).
    pub name: String,
    /// The ZIP entry holding it; `None` for a bare `.dds`.
    pub zip_entry: Option<usize>,
}

impl PackEntry {
    /// Its name's extension, lower case (`dds`, `tga`, ...).
    #[must_use]
    pub fn extension(&self) -> String {
        Path::new(&self.name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
    }
}

/// A pack's textures, in its order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackIndex {
    /// In the pack's order (see the module docs).
    pub entries: Vec<PackEntry>,
}

impl PackIndex {
    /// The first entry for `hash`, the one that wins within the pack.
    #[must_use]
    pub fn first(&self, hash: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.hash == hash)
    }
}

/// Why a pack would not open.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    /// The file would not read.
    #[error("pack file: {0}")]
    Io(#[from] std::io::Error),
    /// The file is over [`MAX_PACK_BYTES`].
    #[error("pack file is {len} bytes (over {MAX_PACK_BYTES})")]
    TooLarge {
        /// Its length.
        len: u64,
    },
    /// A bare `.dds` whose file name carries no hash.
    #[error("bare .dds with no hash in its name {name:?}")]
    NoHashInName {
        /// The file name.
        name: String,
    },
    /// The archive (or its `texmod.def`) would not read.
    #[error(transparent)]
    Zip(#[from] ZipError),
}

/// An opened pack: its bytes (de-obfuscated for a `.tpf`), its ZIP entries
/// and its index.
#[derive(Clone, Debug)]
pub struct Pack {
    kind: PackKind,
    bytes: Vec<u8>,
    zip: Vec<ZipEntry>,
    index: PackIndex,
}

/// Reads `path` whole, refusing a file over [`MAX_PACK_BYTES`]. Reads
/// nothing else.
///
/// # Errors
///
/// [`PackError::Io`], [`PackError::TooLarge`].
pub fn read_pack_file(path: &Path) -> Result<Vec<u8>, PackError> {
    let len = std::fs::metadata(path)?.len();
    if len > MAX_PACK_BYTES {
        return Err(PackError::TooLarge { len });
    }
    Ok(std::fs::read(path)?)
}

impl Pack {
    /// Indexes a pack of `kind` from its file `bytes`; `file_name` names a
    /// bare `.dds`'s single entry (and carries its hash).
    ///
    /// # Errors
    ///
    /// [`PackError`] for a pack that will not index.
    pub fn open(kind: PackKind, file_name: &str, mut bytes: Vec<u8>) -> Result<Self, PackError> {
        if kind == PackKind::Dds {
            let hash = parse_hash(file_name.as_bytes())
                .filter(|&h| h != 0)
                .ok_or_else(|| PackError::NoHashInName {
                    name: file_name.to_owned(),
                })?;
            let index = PackIndex {
                entries: vec![PackEntry {
                    hash,
                    name: file_name.to_owned(),
                    zip_entry: None,
                }],
            };
            return Ok(Self {
                kind,
                bytes,
                zip: Vec::new(),
                index,
            });
        }
        if kind == PackKind::Tpf {
            deobfuscate_tpf(&mut bytes);
        }
        let password = (kind == PackKind::Tpf).then_some(&TPF_PASSWORD[..]);
        let archive = ZipArchive::parse(&bytes)?;
        let def = archive
            .entries()
            .iter()
            .find(|e| e.name == DEF_NAME)
            .map(|e| archive.read(e, password, MAX_DEF_BYTES))
            .transpose()?;
        let entries = match def {
            Some(def) => {
                // The first entry of each name.
                let mut by_name: HashMap<&[u8], usize> = HashMap::new();
                for (at, e) in archive.entries().iter().enumerate() {
                    by_name.entry(&e.name).or_insert(at);
                }
                parse_def(&def)
                    .into_iter()
                    .filter_map(|line| {
                        let at = *by_name.get(line.name.as_slice())?;
                        Some(PackEntry {
                            hash: line.hash,
                            name: String::from_utf8_lossy(&line.name).into_owned(),
                            zip_entry: Some(at),
                        })
                    })
                    .collect()
            }
            None => archive
                .entries()
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.is_dir())
                .filter_map(|(at, e)| {
                    let hash = parse_hash(&e.name).filter(|&h| h != 0)?;
                    Some(PackEntry {
                        hash,
                        name: e.name_lossy(),
                        zip_entry: Some(at),
                    })
                })
                .collect(),
        };
        let zip = archive.into_entries();
        Ok(Self {
            kind,
            bytes,
            zip,
            index: PackIndex { entries },
        })
    }

    /// What it was opened as.
    #[must_use]
    pub const fn kind(&self) -> PackKind {
        self.kind
    }

    /// Its textures.
    #[must_use]
    pub const fn index(&self) -> &PackIndex {
        &self.index
    }

    /// Entry `entry`'s file bytes (a bare `.dds`'s whole file), read and
    /// inflated now, at most [`MAX_ENTRY_BYTES`].
    ///
    /// # Errors
    ///
    /// [`ZipError`] for an entry that will not read, or an index past the
    /// pack (as a missing local header).
    pub fn entry_data(&self, entry: usize) -> Result<Vec<u8>, ZipError> {
        let pack_entry = self.index.entries.get(entry);
        let missing = || ZipError::LocalHeader {
            name: pack_entry.map_or_default(|e| e.name.clone()),
        };
        let pack_entry = pack_entry.ok_or_else(missing)?;
        let Some(at) = pack_entry.zip_entry else {
            return Ok(self.bytes.clone());
        };
        let zip_entry = self.zip.get(at).ok_or_else(missing)?;
        let password = (self.kind == PackKind::Tpf).then_some(&TPF_PASSWORD[..]);
        read_entry(&self.bytes, zip_entry, password, MAX_ENTRY_BYTES)
    }
}

/// XORs `bytes` the way a `.tpf` is obfuscated: the inverse of
/// [`deobfuscate_tpf`] for a file whose last byte is zero. For tests and
/// fuzz seeds; Eden never writes packs.
#[must_use]
pub fn obfuscate_tpf(plain: &[u8]) -> Vec<u8> {
    let whole = plain.len() & !3;
    plain
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            b ^ if i >= whole || i % 2 == 0 {
                TPF_EVEN
            } else {
                TPF_ODD
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::arithmetic_side_effects)]
    use super::super::zip::build;
    use super::*;

    /// A `.tpf` built by the test: the ZIP of `entries`, encrypted with the
    /// `TexMod` password, `junk` zero bytes then a non-zero tail appended (the
    /// scrub's work), XOR-ed.
    fn tpf(entries: &[(&[u8], &[u8])], pad: usize) -> Vec<u8> {
        let mut zip = build(entries, true, Some(&TPF_PASSWORD));
        // Trailing junk the scrub must clear: non-zero bytes after a zero.
        zip.extend(std::iter::repeat_n(0, pad));
        zip.extend_from_slice(&[0x11, 0x22, 0x33]);
        obfuscate_tpf(&zip)
    }

    /// A test-built `.tpf` reads at every length mod 4. Fails when the odd and
    /// even keys are swapped, or the tail is truncated instead of scrubbed.
    #[test]
    fn a_tpf_deobfuscates_and_decrypts_at_every_length() {
        let entries: [(&[u8], &[u8]); 2] = [
            (
                b"texmod.def",
                b"0x1234ABCD|tex/a.dds\r\n0xBEEF0001|tex/b.tga\n",
            ),
            (b"tex/a.dds", b"AAAA"),
        ];
        let mut lengths = std::collections::BTreeSet::new();
        for pad in 1..=4 {
            let bytes = tpf(&entries, pad);
            lengths.insert(bytes.len() % 4);
            let pack = Pack::open(PackKind::Tpf, "x.tpf", bytes).expect("opens");
            // `tex/b.tga` is named by the def but absent: skipped.
            assert_eq!(pack.index().entries.len(), 1);
            assert_eq!(pack.index().entries[0].hash, 0x1234_ABCD);
            assert_eq!(pack.entry_data(0).expect("reads"), b"AAAA");
        }
        assert_eq!(lengths.len(), 4, "every length mod 4");
        // The scrub zeroes the non-zero tail back to the last zero, and
        // leaves the rest.
        let mut b = obfuscate_tpf(&[5, 0, 7, 8, 9]);
        deobfuscate_tpf(&mut b);
        assert_eq!(b, [5, 0, 0, 0, 0]);
    }

    /// The `texmod.def` grammar. Fails on last-wins or a case-insensitive
    /// lookup.
    #[test]
    fn the_def_grammar_is_texmods() {
        let def = b".\\0x0000AAAA|a.dds\r\n\
                    /0X0000BBBB|b.dds\n\
                    0x0000CCCC|missing.dds\n\
                    no bar here\n\
                    0x0000AAAA|A.DDS\n\
                    0x0|zero.dds\n\
                    0x00000000|zero.dds\n\
                    0xABC|three.dds\n\
                    0x123456789ABCDEF01|long.dds\n\
                    |empty.dds\n";
        let lines = parse_def(def);
        let got: Vec<(u64, &[u8])> = lines.iter().map(|l| (l.hash, l.name.as_slice())).collect();
        assert_eq!(
            got,
            [
                (0xAAAA, &b"a.dds"[..]),
                (0xBBBB, b"b.dds"),
                (0xCCCC, b"missing.dds"),
                (0xAAAA, b"A.DDS"),
                (0x1234_5678_9ABC_DEF0, b"long.dds"),
            ]
        );
        assert_eq!(parse_def(b""), []);
        let entries: [(&[u8], &[u8]); 4] = [
            (DEF_NAME, def),
            (b"a.dds", b"first"),
            (b"A.DDS", b"second"),
            (b"a.dds", b"the name again"),
        ];
        let pack = Pack::open(PackKind::Zip, "x.zip", build(&entries, false, None)).expect("opens");
        let names: Vec<&str> = pack
            .index()
            .entries
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names, ["a.dds", "A.DDS"], "exact names; missing skipped");
        let first = pack.index().first(0xAAAA).expect("a winner");
        assert_eq!(
            pack.entry_data(first).expect("reads"),
            b"first",
            "first wins"
        );
    }

    #[test]
    fn the_hash_is_the_leftmost_match() {
        assert_eq!(parse_hash(b"GW.EXE_0x1A2B3C4D.dds"), Some(0x1A2B_3C4D));
        assert_eq!(parse_hash(b"0xABC_0x12345"), Some(0x12345));
        assert_eq!(parse_hash(b"x0xffffffffffffffff9"), Some(u64::MAX));
        assert_eq!(parse_hash(b"0x"), None);
        assert_eq!(parse_hash(b"0xg1234"), None);
    }

    /// A simple archive (no def): a hash in a directory component, a
    /// directory entry skipped, ZIP order picks the winner. Fails when the
    /// entries are sorted.
    #[test]
    fn a_simple_archive_hashes_every_name_in_order() {
        let entries: [(&[u8], &[u8]); 4] = [
            (b"z/0x0000FFFF/tex.dds", b"z"),
            (b"dir/", b""),
            (b"a_0x0000FFFF.dds", b"a"),
            (b"nohash.dds", b"n"),
        ];
        let pack = Pack::open(PackKind::Zip, "x.zip", build(&entries, true, None)).expect("opens");
        assert_eq!(pack.index().entries.len(), 2);
        let first = pack.index().first(0xFFFF).expect("a winner");
        assert_eq!(pack.entry_data(first).expect("reads"), b"z", "ZIP order");
    }

    /// Deviation (c): `.TPF` is a `.tpf`; a bare `.dds` is a
    /// one-entry pack. Fails on a case-sensitive check.
    #[test]
    fn the_kind_is_case_insensitive_and_a_bare_dds_is_a_pack() {
        assert_eq!(PackKind::from_path(Path::new("P.TPF")), PackKind::Tpf);
        assert_eq!(PackKind::from_path(Path::new("p.tpf")), PackKind::Tpf);
        assert_eq!(PackKind::from_path(Path::new("p.Dds")), PackKind::Dds);
        assert_eq!(PackKind::from_path(Path::new("p.zip")), PackKind::Zip);
        assert_eq!(PackKind::from_path(Path::new("p")), PackKind::Zip);
        let dds = Pack::open(PackKind::Dds, "GW.EXE_0xDEADBEEF.dds", vec![1, 2, 3]).expect("opens");
        assert_eq!(dds.index().entries[0].hash, 0xDEAD_BEEF);
        assert_eq!(dds.entry_data(0).expect("reads"), [1, 2, 3]);
        assert!(Pack::open(PackKind::Dds, "plain.dds", vec![]).is_err());
        let upper = tpf(&[(b"0x0000ABCD.dds", b"x")], 1);
        let pack = Pack::open(PackKind::from_path(Path::new("UP.TPF")), "UP.TPF", upper)
            .expect("an upper-case .tpf opens");
        assert_eq!(pack.entry_data(0).expect("reads"), b"x");
    }
}
