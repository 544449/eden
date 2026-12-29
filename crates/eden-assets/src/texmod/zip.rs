//! A minimal ZIP reader: the central directory, stored and deflated entries,
//! and traditional PKWARE encryption ("`ZipCrypto`"), which is what a `.tpf`
//! pack is.
//!
//! Hand-written: `miniz_oxide` inflates, nothing else is
//! a dependency. ZIP64, multi-disk archives, AES and every method but 0
//! (stored) and 8 (deflate) are refused per entry or per archive.
//!
//! # The parser questions
//!
//! 1. **Minimum valid input.** The 22-byte end-of-central-directory record
//!    ([`EOCD_LEN`]) alone: an archive of zero entries.
//! 2. **Maximum allocation.** The entry list is bounded by the central
//!    directory's own size (each record is at least [`CENTRAL_LEN`] bytes, so
//!    a forged count cannot allocate past the input), and a name longer than
//!    [`MAX_NAME_LEN`] is refused. An entry is decompressed only on request,
//!    into at most the caller's `cap` bytes ([`MAX_ENTRY_BYTES`] for a
//!    replacement image); the size the archive *claims* is never used to
//!    allocate. A stored entry is copied, so at most its own length; an
//!    encrypted one is copied once to decrypt.
//! 3. **Truncation, unknown version, invalid offset.** No EOCD, a central
//!    directory outside the input, a record or name that runs off the end:
//!    [`ZipError`] for the whole archive. A local header or data range out of
//!    bounds, an unknown method, a wrong password, a size or CRC mismatch, or
//!    an inflate past `cap`: [`ZipError`] for that entry only. There is no
//!    version to refuse; ZIP64's `0xFFFF`/`0xFFFFFFFF` markers are refused.
//!
//! Source: the ZIP and `ZipCrypto` layouts are PKWARE's APPNOTE (public
//! specification). Eden-original code; no gMod code transcribed.

use eden_core::{Cursor, CursorError};

/// The end-of-central-directory record's signature and length.
const EOCD_SIG: u32 = 0x0605_4b50;
/// Bytes of the end-of-central-directory record, comment excluded.
pub const EOCD_LEN: usize = 22;
/// The largest comment an EOCD can carry, so how far back it is searched.
const MAX_COMMENT: usize = 0xFFFF;
/// A central-directory record's signature and fixed length.
const CENTRAL_SIG: u32 = 0x0201_4b50;
/// Bytes of a central-directory record before its name.
pub const CENTRAL_LEN: usize = 46;
/// A local file header's signature and fixed length.
const LOCAL_SIG: u32 = 0x0403_4b50;
const LOCAL_LEN: usize = 30;
/// General-purpose flag bits: encrypted, and sizes in a trailing descriptor.
const FLAG_ENCRYPTED: u16 = 0x1;
const FLAG_DESCRIPTOR: u16 = 0x8;
/// Compression methods read.
const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;
/// ZIP64's markers in the 16- and 32-bit fields.
const ZIP64_U16: u16 = 0xFFFF;
const ZIP64_U32: u32 = 0xFFFF_FFFF;
/// The `ZipCrypto` header before every encrypted entry's data.
const CRYPT_HEADER: usize = 12;

/// The longest entry name kept. Pack names are short paths; a longer one is
/// refused rather than indexed.
pub const MAX_NAME_LEN: usize = 1024;

/// The most bytes an entry may decompress to: one 8192² RGBA8 image (the
/// texture cap, `texture::DEFAULT_DIMENSION_CAP`), 256 MiB.
pub const MAX_ENTRY_BYTES: usize = 8192 * 8192 * 4;

/// Why an archive or an entry would not read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[allow(missing_docs, reason = "each variant's message says what it is")]
pub enum ZipError {
    #[error("no end-of-central-directory record")]
    NoEocd,
    #[error("ZIP64 or multi-disk archive (not read)")]
    Zip64,
    #[error("central directory at {offset}+{size} is outside the {len}-byte input")]
    CentralDirectory { offset: u64, size: u64, len: usize },
    #[error("central record {index}: {kind}")]
    Record { index: usize, kind: &'static str },
    #[error("entry name of {len} bytes (over {MAX_NAME_LEN})")]
    NameTooLong { len: usize },
    #[error(transparent)]
    Cursor(#[from] CursorError),
    #[error("entry {name:?}: local header or data out of bounds")]
    LocalHeader { name: String },
    #[error("entry {name:?}: compression method {method} (not read)")]
    Method { name: String, method: u16 },
    #[error("entry {name:?}: encrypted and no password was given")]
    NoPassword { name: String },
    #[error("entry {name:?}: wrong password")]
    WrongPassword { name: String },
    #[error("entry {name:?}: inflate failed or passed the {cap}-byte cap")]
    Inflate { name: String, cap: usize },
    #[error("entry {name:?}: {got} bytes where the directory says {want}")]
    Size { name: String, got: usize, want: u32 },
    #[error("entry {name:?}: CRC {got:#010x} where the directory says {want:#010x}")]
    Crc { name: String, got: u32, want: u32 },
}

/// One central-directory entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    /// The name's bytes as stored (CP437 or UTF-8; compared exactly).
    pub name: Vec<u8>,
    /// General-purpose flags (bit 0 encrypted, bit 3 data descriptor).
    pub flags: u16,
    /// Compression method (0 stored, 8 deflate).
    pub method: u16,
    /// The low half of the DOS time (the `ZipCrypto` check byte's source
    /// under a data descriptor).
    pub time: u16,
    /// CRC-32 of the uncompressed data.
    pub crc: u32,
    /// Stored size (with a `ZipCrypto` header, when encrypted).
    pub compressed: u32,
    /// Size once inflated.
    pub uncompressed: u32,
    /// Where its local header starts.
    pub local_offset: u32,
}

impl ZipEntry {
    /// Whether this names a directory (a trailing `/` or `\`).
    #[must_use]
    pub fn is_dir(&self) -> bool {
        matches!(self.name.last(), Some(b'/' | b'\\'))
    }

    /// The name as text (lossy for a non-UTF-8 name).
    #[must_use]
    pub fn name_lossy(&self) -> String {
        String::from_utf8_lossy(&self.name).into_owned()
    }
}

/// An archive's entries in central-directory order, over its bytes.
#[derive(Clone, Debug)]
pub struct ZipArchive<'a> {
    bytes: &'a [u8],
    entries: Vec<ZipEntry>,
}

/// Finds the last EOCD record: the highest offset whose signature matches
/// within the comment window.
fn find_eocd(bytes: &[u8]) -> Option<usize> {
    let last = bytes.len().checked_sub(EOCD_LEN)?;
    let first = last.saturating_sub(MAX_COMMENT);
    (first..=last).rev().find(|&at| {
        bytes
            .get(at..)
            .is_some_and(|rest| rest.starts_with(&EOCD_SIG.to_le_bytes()))
    })
}

impl<'a> ZipArchive<'a> {
    /// Reads the central directory of `bytes`.
    ///
    /// # Errors
    ///
    /// [`ZipError`] for an archive that cannot be indexed (see the module
    /// docs); nothing is allocated past the input's own size.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ZipError> {
        let at = find_eocd(bytes).ok_or(ZipError::NoEocd)?;
        let mut cur = Cursor::new(bytes).at(at)?;
        cur.skip(4)?; // signature
        let disk = cur.u16_le()?;
        let cd_disk = cur.u16_le()?;
        let _on_disk = cur.u16_le()?;
        let count = cur.u16_le()?;
        let size = cur.u32_le()?;
        let offset = cur.u32_le()?;
        if disk != 0
            || cd_disk != 0
            || count == ZIP64_U16
            || size == ZIP64_U32
            || offset == ZIP64_U32
        {
            return Err(ZipError::Zip64);
        }
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let len = usize::try_from(size).unwrap_or(usize::MAX);
        let cd = Cursor::new(bytes)
            .window(start, len)
            .map_err(|_| ZipError::CentralDirectory {
                offset: u64::from(offset),
                size: u64::from(size),
                len: bytes.len(),
            })?;
        // Each record is at least `CENTRAL_LEN` bytes: a count the directory
        // cannot hold is refused before anything is reserved.
        let count = cd
            .bounded_count(usize::from(count), CENTRAL_LEN)
            .map_err(|_| ZipError::Record {
                index: 0,
                kind: "more records than the directory can hold",
            })?;
        let mut entries = Vec::with_capacity(count);
        let mut cur = cd;
        for index in 0..count {
            entries.push(read_central(&mut cur, index)?);
        }
        Ok(Self { bytes, entries })
    }

    /// The entries, in directory order.
    #[must_use]
    pub fn entries(&self) -> &[ZipEntry] {
        &self.entries
    }

    /// Entry `entry`'s data, decrypted with `password` when it is encrypted
    /// and inflated into at most `cap` bytes, its size and CRC checked.
    ///
    /// # Errors
    ///
    /// [`ZipError`] for this entry (see the module docs).
    pub fn read(
        &self,
        entry: &ZipEntry,
        password: Option<&[u8]>,
        cap: usize,
    ) -> Result<Vec<u8>, ZipError> {
        read_entry(self.bytes, entry, password, cap)
    }

    /// The entries, owned, for a holder that keeps the bytes itself and
    /// reads with [`read_entry`].
    #[must_use]
    pub fn into_entries(self) -> Vec<ZipEntry> {
        self.entries
    }
}

/// [`ZipArchive::read`] over the archive's `bytes` and one of its entries.
///
/// # Errors
///
/// As [`ZipArchive::read`].
pub fn read_entry(
    bytes: &[u8],
    entry: &ZipEntry,
    password: Option<&[u8]>,
    cap: usize,
) -> Result<Vec<u8>, ZipError> {
    {
        let name = || entry.name_lossy();
        let bad_local = || ZipError::LocalHeader { name: name() };
        let local_at = usize::try_from(entry.local_offset).map_err(|_| bad_local())?;
        let mut cur = Cursor::new(bytes).at(local_at).map_err(|_| bad_local())?;
        if cur.u32_le().map_err(|_| bad_local())? != LOCAL_SIG {
            return Err(bad_local());
        }
        cur.skip(LOCAL_LEN - 4 - 4).map_err(|_| bad_local())?;
        let name_len = cur.u16_le().map_err(|_| bad_local())?;
        let extra_len = cur.u16_le().map_err(|_| bad_local())?;
        cur.skip(usize::from(name_len)).map_err(|_| bad_local())?;
        cur.skip(usize::from(extra_len)).map_err(|_| bad_local())?;
        let data_len = usize::try_from(entry.compressed).map_err(|_| bad_local())?;
        let data = cur.take(data_len).map_err(|_| bad_local())?;
        if entry.method != METHOD_STORED && entry.method != METHOD_DEFLATE {
            return Err(ZipError::Method {
                name: name(),
                method: entry.method,
            });
        }
        let plain: std::borrow::Cow<'_, [u8]> = if entry.flags & FLAG_ENCRYPTED != 0 {
            let password = password.ok_or_else(|| ZipError::NoPassword { name: name() })?;
            let check = if entry.flags & FLAG_DESCRIPTOR != 0 {
                entry.time.to_le_bytes()[1]
            } else {
                entry.crc.to_le_bytes()[3]
            };
            std::borrow::Cow::Owned(
                decrypt(data, password, check)
                    .ok_or_else(|| ZipError::WrongPassword { name: name() })?,
            )
        } else {
            std::borrow::Cow::Borrowed(data)
        };
        let out = if entry.method == METHOD_STORED {
            if plain.len() > cap {
                return Err(ZipError::Inflate { name: name(), cap });
            }
            plain.into_owned()
        } else {
            miniz_oxide::inflate::decompress_to_vec_with_limit(&plain, cap)
                .map_err(|_| ZipError::Inflate { name: name(), cap })?
        };
        if u32::try_from(out.len()).ok() != Some(entry.uncompressed) {
            return Err(ZipError::Size {
                name: name(),
                got: out.len(),
                want: entry.uncompressed,
            });
        }
        let got = crc32fast::hash(&out);
        if got != entry.crc {
            return Err(ZipError::Crc {
                name: name(),
                got,
                want: entry.crc,
            });
        }
        Ok(out)
    }
}

/// One central-directory record at `cur`.
fn read_central(cur: &mut Cursor<'_>, index: usize) -> Result<ZipEntry, ZipError> {
    let record = |kind| ZipError::Record { index, kind };
    if cur.u32_le()? != CENTRAL_SIG {
        return Err(record("bad signature"));
    }
    cur.skip(4)?; // version made by, version needed
    let flags = cur.u16_le()?;
    let method = cur.u16_le()?;
    let time = cur.u16_le()?;
    cur.skip(2)?; // date
    let crc = cur.u32_le()?;
    let compressed = cur.u32_le()?;
    let uncompressed = cur.u32_le()?;
    let name_len = usize::from(cur.u16_le()?);
    let extra_len = usize::from(cur.u16_le()?);
    let comment_len = usize::from(cur.u16_le()?);
    cur.skip(8)?; // disk, internal and external attributes
    let local_offset = cur.u32_le()?;
    if name_len > MAX_NAME_LEN {
        return Err(ZipError::NameTooLong { len: name_len });
    }
    let name = cur.take(name_len)?.to_vec();
    cur.skip(extra_len)?;
    cur.skip(comment_len)?;
    if compressed == ZIP64_U32 || uncompressed == ZIP64_U32 || local_offset == ZIP64_U32 {
        return Err(ZipError::Zip64);
    }
    Ok(ZipEntry {
        name,
        flags,
        method,
        time,
        crc,
        compressed,
        uncompressed,
        local_offset,
    })
}

/// CRC-32/IEEE one byte at a time, for the `ZipCrypto` key schedule.
const CRC_TABLE: [u32; 256] = crc_table();

#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing,
    reason = "a const table build: `i < 256` and `bit < 8` bound every step"
)]
const fn crc_table() -> [u32; 256] {
    let mut table = [0_u32; 256];
    let mut i = 0;
    while i < 256 {
        // `i < 256`: widening a loop counter that fits a byte.
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

fn crc_byte(crc: u32, b: u8) -> u32 {
    let index = usize::from(crc.to_le_bytes()[0] ^ b);
    CRC_TABLE.get(index).copied().unwrap_or(0) ^ (crc >> 8)
}

/// The three `ZipCrypto` keys.
#[derive(Clone, Copy)]
struct Keys([u32; 3]);

impl Keys {
    fn new(password: &[u8]) -> Self {
        let mut keys = Self([0x1234_5678, 0x2345_6789, 0x3456_7890]);
        for &b in password {
            keys.update(b);
        }
        keys
    }

    fn update(&mut self, plain: u8) {
        let [k0, k1, k2] = &mut self.0;
        *k0 = crc_byte(*k0, plain);
        *k1 = k1
            .wrapping_add(*k0 & 0xFF)
            .wrapping_mul(134_775_813)
            .wrapping_add(1);
        *k2 = crc_byte(*k2, k1.to_le_bytes()[3]);
    }

    fn stream_byte(self) -> u8 {
        let temp = (self.0[2] | 2) & 0xFFFF;
        (temp.wrapping_mul(temp ^ 1) >> 8).to_le_bytes()[0]
    }

    fn decrypt_byte(&mut self, c: u8) -> u8 {
        let p = c ^ self.stream_byte();
        self.update(p);
        p
    }

    fn encrypt_byte(&mut self, p: u8) -> u8 {
        let c = p ^ self.stream_byte();
        self.update(p);
        c
    }
}

/// Decrypts `ZipCrypto` `data` (its 12-byte header first); `None` when the
/// header's last byte is not `check` (a wrong password, 255 times in 256)
/// or the data is shorter than the header.
fn decrypt(data: &[u8], password: &[u8], check: u8) -> Option<Vec<u8>> {
    let header = data.get(..CRYPT_HEADER)?;
    let body = data.get(CRYPT_HEADER..)?;
    let mut keys = Keys::new(password);
    let mut last = 0;
    for &c in header {
        last = keys.decrypt_byte(c);
    }
    if last != check {
        return None;
    }
    Some(body.iter().map(|&c| keys.decrypt_byte(c)).collect())
}

/// Encrypts `plain` with `ZipCrypto` behind a header of `seed` bytes whose
/// last is `check`: the inverse of `decrypt`. For tests and fixtures that
/// build an encrypted pack; Eden never writes packs.
#[must_use]
pub fn encrypt(plain: &[u8], password: &[u8], seed: [u8; 11], check: u8) -> Vec<u8> {
    let mut keys = Keys::new(password);
    seed.iter()
        .chain(std::iter::once(&check))
        .chain(plain)
        .map(|&p| keys.encrypt_byte(p))
        .collect()
}

/// Builds a ZIP of `(name, data)` entries, stored or deflated, each
/// encrypted with `password` when one is given. For tests, fuzz seeds and
/// fixtures: Eden never ships a pack.
#[must_use]
pub fn build(entries: &[(&[u8], &[u8])], deflate: bool, password: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let crc = crc32fast::hash(data);
        let (method, mut body) = if deflate {
            (
                METHOD_DEFLATE,
                miniz_oxide::deflate::compress_to_vec(data, 6),
            )
        } else {
            (METHOD_STORED, data.to_vec())
        };
        let flags = if let Some(password) = password {
            body = encrypt(&body, password, [0x5A; 11], crc.to_le_bytes()[3]);
            FLAG_ENCRYPTED
        } else {
            0
        };
        let offset = u32::try_from(out.len()).unwrap_or(ZIP64_U32);
        let name_len = u16::try_from(name.len()).unwrap_or(ZIP64_U16);
        let size = |n: usize| u32::try_from(n).unwrap_or(ZIP64_U32);
        let fixed = |sig: u32, out: &mut Vec<u8>| {
            out.extend_from_slice(&sig.to_le_bytes());
            out.extend_from_slice(&20_u16.to_le_bytes()); // version
            if sig == CENTRAL_SIG {
                out.extend_from_slice(&20_u16.to_le_bytes()); // version needed
            }
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0_u32.to_le_bytes()); // time, date
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&size(body.len()).to_le_bytes());
            out.extend_from_slice(&size(data.len()).to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes()); // extra
        };
        fixed(LOCAL_SIG, &mut out);
        out.extend_from_slice(name);
        out.extend_from_slice(&body);
        fixed(CENTRAL_SIG, &mut central);
        central.extend_from_slice(&[0; 6]); // comment len, disk, internal attributes
        central.extend_from_slice(&[0; 4]); // external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let cd_offset = u32::try_from(out.len()).unwrap_or(ZIP64_U32);
    let cd_size = u32::try_from(central.len()).unwrap_or(ZIP64_U32);
    let count = u16::try_from(entries.len()).unwrap_or(ZIP64_U16);
    out.extend_from_slice(&central);
    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // disks
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes()); // comment
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::arithmetic_side_effects)]
    use super::*;

    const PASSWORD: &[u8] = b"secret";

    #[test]
    fn a_built_archive_reads_back_stored_deflated_and_encrypted() {
        let entries: [(&[u8], &[u8]); 2] = [(b"a/0x1234ABCD.dds", b"hello"), (b"b.tga", &[7; 300])];
        for (deflate, password) in [
            (false, None),
            (true, None),
            (true, Some(PASSWORD)),
            (false, Some(PASSWORD)),
        ] {
            let zip = build(&entries, deflate, password);
            let archive = ZipArchive::parse(&zip).expect("parses");
            assert_eq!(archive.entries().len(), 2);
            for (entry, (name, data)) in archive.entries().iter().zip(entries) {
                assert_eq!(entry.name, name);
                let got = archive
                    .read(entry, password, MAX_ENTRY_BYTES)
                    .expect("reads");
                assert_eq!(
                    got,
                    data,
                    "deflate {deflate} password {}",
                    password.is_some()
                );
            }
        }
    }

    /// The adversarial archives. Fails when the inflate cap is removed.
    #[test]
    fn hostile_archives_are_refused_not_trusted() {
        let zip = build(&[(b"x", &[0; 4096])], true, None);
        // Truncated EOCD.
        assert_eq!(
            ZipArchive::parse(&zip[..zip.len() - 1]).err(),
            Some(ZipError::NoEocd)
        );
        assert_eq!(ZipArchive::parse(&[]).err(), Some(ZipError::NoEocd));
        // A claimed size of 4 GiB - 2 and a cap: the inflate stops at the cap.
        let mut bomb = zip.clone();
        let archive = ZipArchive::parse(&bomb).expect("parses");
        let mut entry = archive.entries()[0].clone();
        entry.uncompressed = u32::MAX - 1;
        assert!(matches!(
            archive.read(&entry, None, 1024),
            Err(ZipError::Inflate { cap: 1024, .. })
        ));
        // An entry count no directory can hold (`0xFFFF` is ZIP64's marker;
        // 0xFFFE records in a 47-byte directory is a lie).
        let eocd = bomb.len() - EOCD_LEN;
        bomb[eocd + 10..eocd + 12].copy_from_slice(&0xFFFE_u16.to_le_bytes());
        assert!(matches!(
            ZipArchive::parse(&bomb),
            Err(ZipError::Record { .. })
        ));
        bomb[eocd + 10..eocd + 12].copy_from_slice(&0xFFFF_u16.to_le_bytes());
        assert_eq!(ZipArchive::parse(&bomb).err(), Some(ZipError::Zip64));
        // `ZipCrypto` with the wrong password.
        let locked = build(&[(b"x", b"payload")], false, Some(PASSWORD));
        let archive = ZipArchive::parse(&locked).expect("parses");
        let entry = &archive.entries()[0];
        assert!(matches!(
            archive.read(entry, Some(b"wrong"), MAX_ENTRY_BYTES),
            Err(ZipError::WrongPassword { .. })
        ));
        assert!(matches!(
            archive.read(entry, None, MAX_ENTRY_BYTES),
            Err(ZipError::NoPassword { .. })
        ));
        // A name over the cap.
        let long = vec![b'n'; MAX_NAME_LEN + 1];
        let named = build(&[(&long, b"x")], false, None);
        assert_eq!(
            ZipArchive::parse(&named).err(),
            Some(ZipError::NameTooLong {
                len: MAX_NAME_LEN + 1
            })
        );
        // A central directory pointing past the input.
        let mut wild = zip.clone();
        let eocd = wild.len() - EOCD_LEN;
        wild[eocd + 16..eocd + 20].copy_from_slice(&0x7FFF_0000_u32.to_le_bytes());
        assert!(matches!(
            ZipArchive::parse(&wild),
            Err(ZipError::CentralDirectory { .. })
        ));
        // A corrupted body fails its CRC.
        let mut flipped = build(&[(b"x", b"abcdef")], false, None);
        flipped[LOCAL_LEN + 1] ^= 0xFF;
        let archive = ZipArchive::parse(&flipped).expect("parses");
        assert!(matches!(
            archive.read(&archive.entries()[0], None, MAX_ENTRY_BYTES),
            Err(ZipError::Crc { .. })
        ));
    }

    #[test]
    fn a_trailing_comment_is_skipped_to_the_last_eocd() {
        let mut zip = build(&[(b"x", b"1")], false, None);
        let eocd = zip.len() - EOCD_LEN;
        zip[eocd + 20..eocd + 22].copy_from_slice(&3_u16.to_le_bytes());
        zip.extend_from_slice(b"abc");
        assert_eq!(ZipArchive::parse(&zip).expect("parses").entries().len(), 1);
    }
}
