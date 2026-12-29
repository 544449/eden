//! What the tests over the retail archive share.

use std::path::Path;

use eden_assets::map::water_shore::{
    FileId, PATH_TABLE_HEADER_LEN, PATH_TABLE_SIGNATURE_A, PATH_TABLE_SIGNATURE_B,
    PATH_TABLE_VERSION,
};
use eden_container::legacy::{Compression, RawStream};

/// Set to `1` to turn a skipped retail run into a failure: without it, a machine
/// without the archive prints and returns, and the run reads as a pass.
pub(crate) const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// Largest payload a test decompresses, matching the container's ceiling.
pub(crate) const MAX_PLAIN: u64 = 0x3f0_0000;

/// Announces a skip, or turns it into a failure under [`REQUIRE_ENV`].
pub(crate) fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(
        !required,
        "{REQUIRE_ENV}=1 but the archive is unusable: {reason}"
    );
    println!("SKIPPED -- NOT A PASS: {reason}");
}

/// Why the archive could not be opened, if the reason is this machine's.
pub(crate) fn skip_reason(path: &Path, err: &std::io::Error) -> Option<String> {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let path = path.display();
    if err.kind() == std::io::ErrorKind::NotFound {
        return Some(format!(
            "{path} not present -- set EDEN_GAME_DAT to an archive on this machine"
        ));
    }
    if err.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
        return Some(format!(
            "{path} is locked by another process -- the retail client opens it \
             with a share mode that excludes readers, so point EDEN_GAME_DAT at a copy"
        ));
    }
    None
}

/// A stream's bytes, decompressed if the archive stored them compressed.
pub(crate) fn plaintext(raw: RawStream) -> Option<Vec<u8>> {
    match raw.compression {
        Compression::Stored => Some(raw.bytes),
        Compression::Compressed => {
            // The trailer record is not compressed data, and the length it
            // declares is bounded before it sizes an allocation.
            let (body, len) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)?;
            if u64::from(len) >= MAX_PLAIN {
                return None;
            }
            let mut out = vec![0u8; usize::try_from(len).ok()?];
            eden_compress::decompress_into(body, &mut out, None).ok()?;
            Some(out)
        }
    }
}

/// The container type byte of an FFNA file.
pub(crate) fn ffna_type(bytes: &[u8]) -> Option<u8> {
    let (magic, rest) = bytes.split_at_checked(4)?;
    if magic != eden_assets::map::MAGIC {
        return None;
    }
    rest.first().copied()
}

pub(crate) fn leading_u32(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}

/// The `Props` path table: one file id per name, `None` for a name that is not one.
pub(crate) fn path_table(payload: &[u8]) -> Option<Vec<Option<u32>>> {
    let signature = leading_u32(payload)?;
    if signature != PATH_TABLE_SIGNATURE_A && signature != PATH_TABLE_SIGNATURE_B {
        return None;
    }
    if *payload.get(4)? != PATH_TABLE_VERSION {
        return None;
    }
    let units: Vec<u16> = payload
        .get(PATH_TABLE_HEADER_LEN..)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    Some(
        units
            .split(|&u| u == 0)
            .filter(|name| !name.is_empty())
            .map(|name| match name {
                [n0, n1] => FileId::from_encoded_pair(*n0, *n1).map(FileId::get),
                _ => None,
            })
            .collect(),
    )
}
