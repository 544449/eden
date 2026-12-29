//! The offline texture-pack tools behind `eden-cli texmod`:
//! the gMod hash of every texture
//! record in an archive, of one record, and a pack's index. A pack author
//! looks a hash up without running the game; the scan is also the fixture
//! search for the hash tests.
//!
//! **Reads only what it is given**: the archive path (read through
//! [`eden_store::LegacyArchiveSource`], head streams, nothing written) or the
//! pack path. No container, no environment variable, no network.
//!
//! What is hashed is `eden_assets::texmod::hash`'s upload view: ATEX/ATTX
//! level 0 decoded, a flat DDS's level 0 as stored. Records that are neither,
//! or that the readers refuse (a cube DDS, a corrupt ATEX), are counted and
//! skipped. A runtime composite is never a record, so its hash is not here.
//!
//! Source: gMod (GPL-3.0; behaviour only, no code transcribed) for the hash rules, which are
//! `eden_assets::texmod`'s.

use std::path::Path;

use eden_assets::texmod::hash::{UploadLevel0, atex_upload, dds_upload};
use eden_assets::texmod::pack::{Pack, PackError, PackKind, read_pack_file};
use eden_assets::texture::dds::DdsImage;
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};
use eden_core::AssetId;
use eden_store::{AssetSource, FetchRequest, LegacyArchiveSource, StoreError, block_on};

/// One texture record's hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanRow {
    /// The archive file id.
    pub file_id: u32,
    /// gMod's CRC-32 of its upload level 0.
    pub crc32: u32,
    /// `ATEX`, `ATTX` or `DDS`.
    pub container: &'static str,
    /// The format name (`DXT1`, `A8R8G8B8`, ...).
    pub format: String,
    /// Level-0 width in texels.
    pub width: u32,
    /// Level-0 height in texels.
    pub height: u32,
}

/// What a scan saw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanStats {
    /// File ids in the directory.
    pub ids: usize,
    /// Records hashed.
    pub textures: usize,
    /// Records that would not read.
    pub unreadable: usize,
    /// Texture records the readers refused, or whose upload is not read.
    pub refused: usize,
}

/// The upload view of a record's `bytes`, its container and format; `None`
/// for a record that is no texture.
///
/// # Errors
///
/// `Err` for a texture record the readers refuse.
#[allow(
    clippy::result_unit_err,
    reason = "the one refusal is counted, never inspected"
)]
pub fn upload_of(bytes: &[u8]) -> Option<Result<(UploadLevel0<'_>, &'static str, String), ()>> {
    let magic = bytes.get(..4)?;
    if magic == b"ATEX" || magic == b"ATTX" {
        let container = if magic == b"ATEX" { "ATEX" } else { "ATTX" };
        let Ok(image) = AtexImage::parse(bytes, DEFAULT_DIMENSION_CAP) else {
            return Some(Err(()));
        };
        let format = String::from_utf8_lossy(&image.format().fourcc()).into_owned();
        return Some(
            atex_upload(&image)
                .map(|up| (up, container, format))
                .map_err(|_| ()),
        );
    }
    if magic == b"DDS " {
        let Ok(image) = DdsImage::parse(bytes) else {
            return Some(Err(()));
        };
        let format = format!("{:?}", image.format);
        return Some(dds_upload(&image).map(|up| (up, "DDS", format)).ok_or(()));
    }
    None
}

/// [`ScanRow`] of record `file_id`'s `bytes`, as [`upload_of`].
#[allow(clippy::result_unit_err, reason = "as `upload_of`")]
pub fn hash_record(file_id: u32, bytes: &[u8]) -> Option<Result<ScanRow, ()>> {
    Some(upload_of(bytes)?.map(|(up, container, format)| ScanRow {
        file_id,
        crc32: up.hash(false).crc32,
        container,
        format,
        width: up.width,
        height: up.height,
    }))
}

/// Reads record `file_id`'s head stream.
fn read(source: &LegacyArchiveSource, file_id: u32) -> Result<Vec<u8>, StoreError> {
    let request = FetchRequest::one_off(AssetId::from_raw(u64::from(file_id)));
    block_on(source.fetch(request)).map(|asset| asset.bytes.to_vec())
}

/// Hashes every texture record of the archive at `archive`, in file-id
/// order, handing each row to `each`.
///
/// # Errors
///
/// [`StoreError`] when the archive will not open (a running game holds it
/// locked); a record that will not read is counted, not an error.
pub fn scan(archive: &Path, each: &mut dyn FnMut(&ScanRow)) -> Result<ScanStats, StoreError> {
    let source = LegacyArchiveSource::open(archive)?;
    let mut stats = ScanStats {
        ids: source.len(),
        ..ScanStats::default()
    };
    for &file_id in source.file_ids() {
        let Ok(bytes) = read(&source, file_id) else {
            stats.unreadable = stats.unreadable.saturating_add(1);
            continue;
        };
        match hash_record(file_id, &bytes) {
            Some(Ok(row)) => {
                stats.textures = stats.textures.saturating_add(1);
                each(&row);
            }
            Some(Err(())) => stats.refused = stats.refused.saturating_add(1),
            None => {}
        }
    }
    Ok(stats)
}

/// The hash of record `file_id` of the archive at `archive`; `None` when it
/// is no texture or its upload is not read.
///
/// # Errors
///
/// [`StoreError`] when the archive will not open or the record will not
/// read.
pub fn hash_file(archive: &Path, file_id: u32) -> Result<Option<ScanRow>, StoreError> {
    let source = LegacyArchiveSource::open(archive)?;
    let bytes = read(&source, file_id)?;
    Ok(hash_record(file_id, &bytes).and_then(Result::ok))
}

/// The pack at `path` indexed: each entry's hash and name, in its order.
///
/// # Errors
///
/// [`PackError`] when the file will not read or index.
pub fn list_pack(path: &Path) -> Result<Vec<(u64, String)>, PackError> {
    let kind = PackKind::from_path(path);
    let name = path
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned());
    let pack = Pack::open(kind, &name, read_pack_file(path)?)?;
    Ok(pack
        .index()
        .entries
        .iter()
        .map(|e| (e.hash, e.name.clone()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4×4 `DXT1` ATEX with one literal block of `fill`.
    fn atex(fill: u8) -> Vec<u8> {
        let mut out = b"ATEXDXT1".to_vec();
        out.extend_from_slice(&4_u16.to_le_bytes());
        out.extend_from_slice(&4_u16.to_le_bytes());
        out.extend_from_slice(&16_u32.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&[fill; 8]);
        out
    }

    /// A record hashes its upload level 0: a 4×4 `DXT1` hashes its whole
    /// 8-byte block; a non-texture is skipped, a corrupt one refused.
    #[test]
    fn a_record_hashes_its_upload() {
        let row = hash_record(7, &atex(0x5A))
            .expect("a texture")
            .expect("reads");
        assert_eq!(row.file_id, 7);
        assert_eq!(row.container, "ATEX");
        assert_eq!(row.format, "DXT1");
        assert_eq!((row.width, row.height), (4, 4));
        let mut level = vec![0; 8];
        AtexImage::parse(&atex(0x5A), DEFAULT_DIMENSION_CAP)
            .expect("parses")
            .decode_level_into(0, &mut level)
            .expect("decodes");
        assert_eq!(row.crc32, eden_assets::texmod::gmod_crc32(&level));
        assert!(hash_record(1, b"ffna....").is_none());
        assert_eq!(hash_record(1, b"ATEXDXT9\x04\x00\x04\x00"), Some(Err(())));
    }

    /// The published pack hashes the scan looks for.
    const PUBLISHED: [u32; 3] = [0xE730_F7C3, 0x11C1_E5BA, 0xC57D_73F7];

    /// Where they are in the retail archive: two DDS `A8R8G8B8` 32×32 records
    /// share `0xE730F7C3`; `0x11C1E5BA` is an ATEX `DXT3` 64×32, `0xC57D73F7`
    /// an ATEX `DXT1` 512×512.
    const PINNED: [(u32, u32); 4] = [
        (0x11C1_E5BA, 111_829),
        (0xE730_F7C3, 134_705),
        (0xE730_F7C3, 205_445),
        (0xC57D_73F7, 315_414),
    ];

    /// Real archive: the scan hashes the archive's texture records,
    /// and reports where the published pack hashes are. `EDEN_GAME_DAT`.
    ///
    /// ```text
    /// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored --nocapture texmod_scan
    /// ```
    #[test]
    #[ignore = "reads the whole retail Gw.dat (EDEN_GAME_DAT)"]
    fn texmod_scan_over_the_retail_archive() {
        let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
            assert!(
                std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
                "EDEN_REQUIRE_GAME_DAT is set but EDEN_GAME_DAT is not"
            );
            println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is not set");
            return;
        };
        let mut found = Vec::new();
        let mut formats = std::collections::BTreeMap::<String, usize>::new();
        let stats = scan(Path::new(&dat), &mut |row| {
            *formats
                .entry(format!("{} {}", row.container, row.format))
                .or_default() += 1;
            if PUBLISHED.contains(&row.crc32) {
                found.push(row.clone());
            }
        })
        .expect("the archive opens");
        println!("texmod scan: {stats:?}");
        println!("formats: {formats:?}");
        for row in &found {
            println!(
                "published hash {:#010x}: file {} {} {} {}x{}",
                row.crc32, row.file_id, row.container, row.format, row.width, row.height
            );
        }
        assert!(
            stats.textures > 10_000,
            "a retail archive is mostly textures"
        );
        let got: Vec<(u32, u32)> = found.iter().map(|r| (r.crc32, r.file_id)).collect();
        assert_eq!(got, PINNED, "every published hash, at its record");
    }
}
