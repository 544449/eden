//! **Explore only.** Old map revisions the file service still holds carry props
//! versions 13–15, which the ordinary bloat does not read (it accepts
//! `0x11`/`0x12` and nothing else). This module rewrites such a stage-1 props
//! chunk into the `0x11` layout so the ordinary bloat can run over an old map
//! for a user who asks to explore it. The ordinary path ([`super::bloat`],
//! `crate::service_form`) never calls it.
//!
//! Assumed: the layouts, from old revisions' data.
//!
//! | version | record | position |
//! |---|---|---|
//! | `0x11` | 20 B: `u16 name, f32 x, y, z, u8 euler[3], u8 scale, u8 flags, u8 vertices` + footprint | `f32` |
//! | `0x0E`, `0x0F` | 18 B: the `0x11` record up to `scale`; no flags, no footprint | `f32` |
//! | `0x0D` | 12 B: `u16 name, u16 qx, qy, qz, u8 euler[3], u8 scale` | `(q − 32768) · 1.5` |
//!
//! Every version is followed by the same tag-`04` section and `FF`.
//!
//! The `0x0D` scale: a coordinate is `1.5 · (q − 32768)` on every axis; `1.5 ·
//! 32768 = 49152`, the widest map rect. Euler and scale bytes are copied.
//!
//! # The old path (version 10)
//!
//! [`upgrade_old_map`] rewrites a version-10 path chunk as version 12:
//! version 10 is the 9-byte header, tag 7 with a **`u8`** count and `i16 x,
//! y` start points in units of **4** (the grid version 12 rounds to), then
//! `FF` with **no tag 14**. Version 12 takes `u16` count, `f32` points, and tag
//! 14 with the server's checksum (written `0`: the bloat then flags a mismatch,
//! which nothing reads to refuse). Assumed from the data.
//!
//! The path planes and the models: an old map's props need their collision from
//! their old revisions (the served container first, [`crate::model::explore`]
//! converted, else the archive), or plane 0 can fail to connect (a portal to
//! plane 1 walkable on both sides after the flood). `0x402c` still fails: 12 of
//! its 13 models are in neither store (deleted from the service), so the walls
//! that would bound one start point's flood are missing.
//!
//! # The old environment and mission
//!
//! Environment `0x0D` (43 maps) and `0x0C` (12) walk tags 0-7 with the
//! current strides except: water (tag 6) is 49 B at `0x0D` — the current
//! 57 B record without the plane height (`+5`) and the two texture indices;
//! `0x0C`'s water is 48 B with four bytes of unknown meaning in place of mode
//! and flags, and its haze (tag 2) one byte longer (the extra trailing byte
//! dropped). Tags 8, 9 and `FF` are the current ones. Written as version `0x10`
//! with plane height `0` and no water textures. Mission 9 (26 maps) reads to
//! its end as mission 10: only the version byte changes. Assumed from the data.
//!
//! Environment `0x0A` (22 maps) and `0x0B` (17) carry a **one-byte**
//! version, then a default record, its sun-angle byte, a `u8` zone count and
//! the zones, every record inline: cloud, effect, haze (20 B), light, sound,
//! sky, at `0x0B` a water (`0x0C`'s 48 B), wind; a zone adds its `i32`
//! centre, `u32` inner and outer radius (the current zone record's volume)
//! and two bytes of unknown meaning. Each record becomes one entry of each
//! current array (the default entry 0, zone `i` entry `i`, selected so; `0x0A`
//! gets one neutral water entry). Mission 8 (39) is mission 10 with `u8` list
//! counts; lights 0/1 (39) are lights 2 with a `u8` count. Assumed from the
//! data.
//!
//! # The old terrain heightfield
//!
//! [`upgrade_old_terrain`] rewrites an old stage-1 terrain chunk into the
//! current one. Assumed from the data. Same sub-block coding as the current
//! codec (`super::bloat::heightfield`: a DC of `dc_bits` raw bits, then fifteen
//! canonical-Huffman symbols, `0x3FF` an escape of `ac_bits` raw bits); only
//! the framing differs:
//!
//! | | current | old |
//! |---|---|---|
//! | DC predictor (`i16 base`, `u4 bits - 1`) | per block | **one**, first |
//! | AC predictor | per block, after the DC | **one per block**, all after the DC |
//! | Huffman table | per block | **one**, after the predictors and an align |
//! | sub-blocks | 64 per block, then an align | every block's, back to back, one align at the end |
//!
//! Terrain versions `0x0F` and `0x10` (props `v13`/`v14` maps) also carry four bytes
//! after the 9-byte header (`i16`, then `u16` = `dim_y / 32`: meaning
//! unknown), dropped. The conversion copies bits; nothing is re-quantised.
//!
//! The old shadow section (tag 7) is not the current per-block
//! `{u32 len, data, shadow[128]}` but **one map-wide plate in the same run
//! codec**: a 4-byte head (`u8 0x20`, `u16`, `u8 0`; roles unknown), then ONE run sequence,
//! row-major, over `(32·blocks + 2)·8` texels a side (8 a cell and the 8-texel border the current
//! blocks carry; first run clear, `FF` = 254 and the run continues; a run crosses row ends). The
//! runs sum to exactly the plate. It is cut into the current blocks: each block's `data` the
//! 272-texel square around it, re-encoded, and its cell bits set where a cell's 8x8 texels and the
//! one-texel ring around them all are (the rule the current maps follow). A section that reads as
//! neither is replaced by unshadowed blocks (`len 0`, a zero mask). An old map without a variation
//! map (tag 3, which the bloat requires) gets an all-zero one.
//!
//! # Untrusted input
//!
//! - **Minimum valid input:** a map container whose props chunk holds the
//!   12-byte empty form (header, `00 0000`, `04 0000`, `FF`).
//! - **Maximum allocation:** the output container. The props and path
//!   upgrades add at most twenty bytes per prop record, four per path start
//!   point and seven for the path's count and tag 14. The terrain upgrade is
//!   bounded by the grid its header declares (at most 256 x 256 blocks), not
//!   by the input: a missing variation map adds `cells / 4` zero bytes, the
//!   old heightfield copies its Huffman table into every block, and the old
//!   shadow plate is a one-bit mask `256·blocks + 16` texels a side, refused
//!   only when the section's bytes, at 254 texels each, cannot fill it, so a
//!   section of about 17 MB can allocate a mask of about 537 MB.
//! - **Truncation, unknown version, invalid offset:** a props chunk cut short
//!   or of any other version is refused; there are no offsets.

use thiserror::Error;

use super::container::{MapChunkError, MapChunks, write_container};
use super::metadata::{
    MISSION_HEADER_LEN, MISSION_MAGIC, MISSION_ORIENTED_RECORD_LEN, MISSION_PLAIN_RECORD_LEN,
    MISSION_VERSION,
};
use super::placement::{LIGHT_MAGIC, LIGHT_RECORD_LEN as LIGHT_PLACEMENT_LEN, LIGHT_VERSION};
use super::sky::{
    CLOUD_RECORD_LEN, EFFECT_RECORD_LEN, ENV_MAGIC, ENV_VERSION_LOW, HAZE_RECORD_LEN,
    LIGHT_RECORD_LEN, SKY_RECORD_LEN_V0, SOUND_RECORD_LEN, WIND_RECORD_LEN,
};

/// The props chunk's signature.
const PROPS_SIGNATURE: [u8; 4] = 0x3958_3392_u32.to_le_bytes();
/// The props chunk's raw id in a stage-1 map: stage 1, variant 0, base 4.
const PROPS_STAGE1: u32 = 0x1000_0004;
/// The terrain chunk's raw id in a stage-1 map: stage 1, variant 0, base 2.
const TERRAIN_STAGE1: u32 = 0x1000_0002;
/// The zones chunk's raw id in a stage-1 map, its signature and the two
/// versions read.
const ZONES_STAGE1: u32 = 0x1000_0003;
const ZONES_SIGNATURE: [u8; 4] = 0x5922_0320_u32.to_le_bytes();
const ZONES_V9: u8 = 9;
const ZONES_V10: u8 = 10;
/// The zones header (signature, version) and its tags: definitions, the
/// verbatim tag 2, the zones.
const ZONES_HEADER_LEN: usize = 5;
const ZONES_TAG_DEFS: u8 = 1;
const ZONES_TAG_2: u8 = 2;
const ZONES_TAG_ZONES: u8 = 3;
/// A record's tag and `u32` size.
const RECORD_HEAD_LEN: usize = 5;
/// A version-9 zone's `u32 def, u8 seed, u32 n`; a vertex `f32 x, y`.
const ZONE_V9_HEAD_LEN: usize = 9;
const ZONE_VERTEX_LEN: usize = 8;
/// `q` for `place` 0 (`q · 25000 / 32768 − 25000`).
const ZONE_PLACE_ZERO: u16 = 0x8000;
/// The sight chunk's raw id in a stage-1 map, and its stub at versions 1
/// and 2.
const SIGHT_STAGE1: u32 = 0x1000_0011;
const SIGHT_STUB_V1: [u8; 9] = [b'T', b'H', b'G', b'S', 1, 0, 0, 0, 0xFF];
const SIGHT_STUB_V2: [u8; 9] = [b'T', b'H', b'G', b'S', 2, 0, 0, 0, 0xFF];
/// The terrain chunk's signature.
const TERRAIN_SIGNATURE: [u8; 4] = 0x8782_1134_u32.to_le_bytes();
/// The terrain version the bloat reads (and old maps also carry).
const TERRAIN_CURRENT: u8 = 0x11;
/// The old terrain versions with four extra header bytes.
const TERRAIN_OLD: [u8; 2] = [0x0F, 0x10];
/// Bytes from the signature to the heightfield tag: signature, version, tag
/// `0`, the 9-byte header.
const TERRAIN_HEAD_LEN: usize = 15;
/// What terrain `0x0F`/`0x10` adds after the header.
const TERRAIN_OLD_EXTRA: usize = 4;
/// The heightfield's tag, and the tile map's that follows it.
const TAG_HEIGHTS: u8 = 1;
const TAG_TILES: u8 = 2;
/// The variation map's tag (and the optional shiny parameters').
const TAG_VARIATION: u8 = 3;
/// The tile types' and tile flags' tags (packed tables).
const TAG_TILE_TABLES: [u8; 2] = [4, TAG_TILE_FLAGS];
/// The tile flags' tag: the table a tile byte indexes for its flags.
const TAG_TILE_FLAGS: u8 = 5;
/// The shadow section's tag, and the end tag.
const TAG_SHADOW: u8 = 7;
const TAG_END: u8 = 0xFF;
/// A current shadow block: its `u32` data length, then the 32x32-bit mask.
const SHADOW_MASK_LEN: usize = 128;
/// The fine shadow plate: 8 texels a cell, 256 a block, an 8-texel border;
/// a block's `data` is the 272-texel square around it.
const SHADOW_CELL_TEXELS: usize = 8;
const SHADOW_BLOCK_TEXELS: usize = 256;
const SHADOW_BORDER: usize = 8;
const SHADOW_BLOCK_SIDE: usize = 272;
/// The run codec: a byte is a run of up to 254; `FF` (254) continues it.
const SHADOW_RUN_MAX: usize = 254;
const SHADOW_RUN_CONTINUE: u8 = 0xFF;
/// The old section's head: `u8 0x20`, `u16 n`, `u8 0` (roles unknown).
const OLD_SHADOW_HEAD_LEN: usize = 4;
/// The optional shiny parameters after the shadows (tag 3).
const SHINY_LEN: usize = 17;
/// The header's packed word, its offset from the signature.
const TERRAIN_P_AT: usize = 6;
/// Sub-blocks per storage block, and its cells.
const SUBS_PER_BLOCK: usize = 64;
const BLOCK_CELLS: usize = 1024;
/// AC coefficients per sub-block.
const AC_PER_SUB: usize = 15;
/// A predictor: 16 bits of base, 4 of `bits - 1`.
const PREDICTOR_BITS: u32 = 20;
/// The Huffman table: its count-width field, lengths, symbol width, escape.
const COUNT_WIDTH_BITS: u32 = 8;
const MAX_CODE_LEN: usize = 18;
const SYMBOL_BITS: u32 = 10;
const ESCAPE: u32 = 0x3FF;
/// The widest read.
const MAX_READ_BITS: u32 = 31;
/// The version the ordinary bloat reads.
const VERSION_CURRENT: u8 = 0x11;
/// The two old versions with `f32` positions.
const VERSIONS_FLOAT: [u8; 2] = [0x0E, 0x0F];
/// The old version with quantised positions, its record, and a coordinate's
/// zero and step (`(q − 32768) · 1.5`).
const VERSION_QUANTISED: u8 = 0x0D;
const QUANTISED_RECORD_LEN: usize = 12;
const QUANTISED_ZERO: i32 = 32768;
const QUANTISED_STEP: f32 = 1.5;
/// The path chunk's raw id in a stage-1 map, its magic, the old and the
/// current version, and the header length (magic, version, sequence).
const PATH_STAGE1: u32 = 0x1000_0008;
const PATH_MAGIC: [u8; 4] = 0xEEFE_704C_u32.to_le_bytes();
const PATH_V10: u8 = 10;
const PATH_V12: u8 = 12;
const PATH_HEADER_LEN: usize = 9;
/// The path's start-point tag, a version-10 point (`i16 x, y`) and its unit.
const PATH_TAG_STARTS: u8 = 7;
const PATH_V10_POINT_LEN: usize = 4;
const PATH_V10_UNIT: f32 = 4.0;
/// Version 12's tag 14: the server's checksum (`0`) and its pad byte.
const PATH_CHECKSUM: [u8; 6] = [14, 0, 0, 0, 0, 0];
/// One chunk's upgrade: `None` when the chunk is not an old version.
type ChunkUpgrade = fn(&[u8]) -> Result<Option<Vec<u8>>, ExploreError>;
/// The environment chunk's raw id in a stage-1 map, and its two old
/// versions (the whole `u32` word).
const ENV_STAGE1: u32 = 0x1000_0009;
const ENV_V12: u32 = 0x0C;
const ENV_V13: u32 = 0x0D;
/// The environment header: magic, version word.
const ENV_HEADER_LEN: usize = 8;
/// Environment tags 0-7: each `u8 tag, u16 count`, records.
const ENV_ARRAYS: u8 = 8;
const ENV_TAG_HAZE: u8 = 2;
const ENV_TAG_WATER: u8 = 6;
/// A version-12 haze record carries one byte past the current one.
const ENV_V12_HAZE_LEN: usize = HAZE_RECORD_LEN + 1;
/// The old water records: version 13 has no plane height and no texture
/// indices; version 12 has, in place of mode and flags, four bytes of
/// unknown meaning. The 44 bytes from the bob amplitude to the pattern colour
/// are the current record's.
const ENV_V13_WATER_LEN: usize = 49;
const ENV_V12_WATER_LEN: usize = 48;
const WATER_SHARED_LEN: usize = 44;
/// What a converted water record gets: mode 1 (every version-13 default
/// record's), flags 0, plane height 0, and no textures (`0xFFFF` twice).
const WATER_MODE_FLAGS: [u8; 5] = [1, 0, 0, 0, 0];
const WATER_NO_TEXTURES: [u8; 4] = [0xFF; 4];
/// The one-byte environment versions with inline per-zone records, and the
/// one of them that carries a water record.
const ENV_ZONED: [u8; 2] = [0x0A, 0x0B];
const ENV_ZONED_WATER: u8 = 0x0B;
/// Their header: magic, the version byte.
const ENV_ZONED_HEADER_LEN: usize = 5;
/// One record's fields, in the current arrays' order (tags 0-7): cloud,
/// effect, haze (one byte longer), light, sound, sky, water (none at `0x0A`,
/// `0x0C`'s 48 bytes at `0x0B`), wind.
const ZONED_FIELDS: [usize; 8] = [
    CLOUD_RECORD_LEN,
    EFFECT_RECORD_LEN,
    ENV_V12_HAZE_LEN,
    LIGHT_RECORD_LEN,
    SOUND_RECORD_LEN,
    SKY_RECORD_LEN_V0,
    0,
    WIND_RECORD_LEN,
];
const ZONED_FIELDS_WATER: [usize; 8] = [
    CLOUD_RECORD_LEN,
    EFFECT_RECORD_LEN,
    ENV_V12_HAZE_LEN,
    LIGHT_RECORD_LEN,
    SOUND_RECORD_LEN,
    SKY_RECORD_LEN_V0,
    ENV_V12_WATER_LEN,
    WIND_RECORD_LEN,
];
/// A zone's volume after its fields (`i32` centre x, y, `u32` inner and
/// outer radius: the current zone record's bytes 16..32), then two bytes of
/// unknown meaning (dropped).
const ZONED_VOLUME_LEN: usize = 16;
const ZONED_ZONE_TAIL_LEN: usize = 2;
/// The current selectors (eight `u16`), and the zones' tag.
const ENV_SELECTORS_LEN: usize = 16;
const ENV_TAG_ZONES: u8 = 9;
/// The mission chunk's raw id in a stage-1 map and its old versions: 9 laid
/// out as the current one, 8 with `u8` list counts.
const MISSION_STAGE1: u32 = 0x1000_0007;
const MISSION_V9: u8 = 9;
const MISSION_V8: u8 = 8;
/// Mission: the two view vectors before the lists, and the three lists'
/// record lengths.
const MISSION_VIEW_LEN: usize = 24;
const MISSION_LIST_RECORDS: [usize; 3] = [
    MISSION_ORIENTED_RECORD_LEN,
    MISSION_ORIENTED_RECORD_LEN,
    MISSION_PLAIN_RECORD_LEN,
];
/// The light chunk's raw id in a stage-1 map, its old versions (a `u8`
/// count; 0 and 1 alike), and the head before the count.
const LIGHT_STAGE1: u32 = 0x1000_000F;
const LIGHT_OLD: [u8; 2] = [0, 1];
const LIGHT_HEAD_LEN: usize = 5;
/// Bytes of the header, the signature and the version.
const HEADER_LEN: usize = 5;
/// Bytes of the instance section's tag and `u16` count.
const SECTION_HEAD_LEN: usize = 3;
/// Bytes of an old record (`0x0E`, `0x0F`).
const OLD_RECORD_LEN: usize = 18;
/// What the `0x11` record adds: flags `0`, footprint vertices `0`.
const ADDED: [u8; 2] = [0, 0];

/// Why an old map would not convert.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ExploreError {
    /// The map container would not parse.
    #[error("the map container: {0}")]
    Container(#[from] MapChunkError),
    /// No stage-1 props chunk.
    #[error("no stage-1 props chunk")]
    NoProps,
    /// The props chunk is short, or not the props signature.
    #[error("the props chunk is malformed")]
    Malformed,
    /// A path chunk of version 10 that does not read to its `FF`.
    #[error("the version-10 path chunk does not read")]
    Path,
    /// Any other version this module does not convert.
    #[error("props version {0:#04x} is not an old version this reads")]
    Version(u8),
    /// The terrain chunk is short, of another signature, or its old
    /// heightfield does not parse to the tile map.
    #[error("the terrain chunk is not an old heightfield this reads")]
    Terrain,
    /// A zones chunk of version 9 that does not walk to its records' end.
    #[error("the version-9 zones chunk does not read")]
    Zones,
    /// An environment chunk of version `0x0C`/`0x0D` whose arrays do not walk.
    #[error("the old environment chunk does not read")]
    Environment,
    /// A mission chunk of version 8 that does not read to its end.
    #[error("the version-8 mission chunk does not read")]
    Mission,
    /// A light chunk of version 0/1 shorter than its records.
    #[error("the old light chunk does not read")]
    Light,
}

/// The stage-1 map with every old chunk this module reads upgraded: its
/// props ([`upgrade_old_props`]), its terrain ([`upgrade_old_terrain`]), its
/// zones and path (version 9, version 10), environment (`0x0A`-`0x0D`),
/// mission (8, 9), lights (0, 1) and its sight stub (version 1 made 2: the stub is nine bytes, `"THGS"`, the
/// version, `FF`, and the bloat rebuilds sight from the props, so it carries
/// nothing else; assumed).
///
/// # Errors
///
/// As either.
pub fn upgrade_old_map(stage1: &[u8]) -> Result<Vec<u8>, ExploreError> {
    let mut map = upgrade_old_terrain(&upgrade_old_props(stage1)?)?;
    let upgrades: [(u32, ChunkUpgrade); 5] = [
        (ZONES_STAGE1, upgrade_zones_chunk),
        (PATH_STAGE1, upgrade_path_chunk),
        (ENV_STAGE1, upgrade_env_chunk),
        (MISSION_STAGE1, upgrade_mission_chunk),
        (LIGHT_STAGE1, upgrade_light_chunk),
    ];
    for (raw, upgrade) in upgrades {
        let chunks = MapChunks::parse(&map)?;
        let replacement = chunks
            .iter()
            .find(|c| c.id.raw() == raw)
            .map(|c| upgrade(c.bytes))
            .transpose()?
            .flatten();
        if let Some(replacement) = replacement {
            map = with_chunk(&chunks, raw, &replacement)?;
        }
    }
    let chunks = MapChunks::parse(&map)?;
    let old_stub = chunks
        .iter()
        .any(|c| c.id.raw() == SIGHT_STAGE1 && c.bytes == SIGHT_STUB_V1);
    if !old_stub {
        return Ok(map);
    }
    Ok(with_chunk(&chunks, SIGHT_STAGE1, &SIGHT_STUB_V2)?)
}

/// A zones chunk of version 9 as version 10, `None` for any other version.
///
/// Assumed from the data: the definitions (tag 1) and tag 2 are the same; a
/// version-9 zone (tag 3) is `u32 def, u8 seed, u32 n, n × f32 x, y` - version
/// 10's without its `u16 q` after the seed. `q` is written `0x8000` (`place`
/// 0); the tag-3 size grows by 2 per zone.
fn upgrade_zones_chunk(chunk: &[u8]) -> Result<Option<Vec<u8>>, ExploreError> {
    if chunk.get(..4) != Some(&ZONES_SIGNATURE[..]) || chunk.get(4) != Some(&ZONES_V9) {
        return Ok(None);
    }
    let word = |at: usize| -> Result<u32, ExploreError> {
        chunk
            .get(at..at.saturating_add(4))
            .and_then(|w| <[u8; 4]>::try_from(w).ok())
            .map(u32::from_le_bytes)
            .ok_or(ExploreError::Zones)
    };
    let len_at = |at: usize| -> Result<usize, ExploreError> {
        usize::try_from(word(at.saturating_add(1))?).map_err(|_| ExploreError::Zones)
    };
    // Tags 1 and 2, verbatim.
    let mut at = ZONES_HEADER_LEN;
    for tag in [ZONES_TAG_DEFS, ZONES_TAG_2] {
        if chunk.get(at) != Some(&tag) {
            return Err(ExploreError::Zones);
        }
        at = at
            .saturating_add(RECORD_HEAD_LEN)
            .saturating_add(len_at(at)?);
    }
    if chunk.get(at) != Some(&ZONES_TAG_ZONES) {
        return Err(ExploreError::Zones);
    }
    let end = at
        .saturating_add(RECORD_HEAD_LEN)
        .saturating_add(len_at(at)?);
    let count = word(at.saturating_add(RECORD_HEAD_LEN))?;
    let mut out = chunk.get(..at).ok_or(ExploreError::Zones)?.to_vec();
    if let Some(v) = out.get_mut(4) {
        *v = ZONES_V10;
    }
    let mut zones = count.to_le_bytes().to_vec();
    let mut from = at.saturating_add(RECORD_HEAD_LEN).saturating_add(4);
    for _ in 0..count {
        let head = chunk
            .get(from..from.saturating_add(ZONE_V9_HEAD_LEN))
            .ok_or(ExploreError::Zones)?;
        let (def_seed, n) = head.split_at(ZONE_V9_HEAD_LEN.saturating_sub(4));
        let vertices = usize::try_from(word(from.saturating_add(def_seed.len()))?)
            .map_err(|_| ExploreError::Zones)?;
        let xy_len = vertices
            .checked_mul(ZONE_VERTEX_LEN)
            .ok_or(ExploreError::Zones)?;
        let xy_from = from.saturating_add(ZONE_V9_HEAD_LEN);
        let xy = chunk
            .get(xy_from..xy_from.saturating_add(xy_len))
            .ok_or(ExploreError::Zones)?;
        zones.extend_from_slice(def_seed);
        zones.extend_from_slice(&ZONE_PLACE_ZERO.to_le_bytes());
        zones.extend_from_slice(n);
        zones.extend_from_slice(xy);
        from = xy_from.saturating_add(xy_len);
    }
    if from != end {
        return Err(ExploreError::Zones);
    }
    out.push(ZONES_TAG_ZONES);
    out.extend_from_slice(
        &u32::try_from(zones.len())
            .map_err(|_| ExploreError::Zones)?
            .to_le_bytes(),
    );
    out.extend_from_slice(&zones);
    out.extend_from_slice(chunk.get(end..).ok_or(ExploreError::Zones)?);
    Ok(Some(out))
}

/// A path chunk of version 10 as version 12 (module docs), `None` for any
/// other version.
fn upgrade_path_chunk(chunk: &[u8]) -> Result<Option<Vec<u8>>, ExploreError> {
    if chunk.get(..4) != Some(&PATH_MAGIC[..]) || chunk.get(4) != Some(&PATH_V10) {
        return Ok(None);
    }
    let sequence = chunk.get(5..PATH_HEADER_LEN).ok_or(ExploreError::Path)?;
    if chunk.get(PATH_HEADER_LEN) != Some(&PATH_TAG_STARTS) {
        return Err(ExploreError::Path);
    }
    let count = chunk
        .get(PATH_HEADER_LEN.saturating_add(1))
        .copied()
        .ok_or(ExploreError::Path)?;
    let from = PATH_HEADER_LEN.saturating_add(2);
    let to = from.saturating_add(usize::from(count).saturating_mul(PATH_V10_POINT_LEN));
    let points = chunk.get(from..to).ok_or(ExploreError::Path)?;
    if chunk.get(to..) != Some(&[TAG_END][..]) {
        return Err(ExploreError::Path);
    }
    let mut out = PATH_MAGIC.to_vec();
    out.push(PATH_V12);
    out.extend_from_slice(sequence);
    out.push(PATH_TAG_STARTS);
    out.extend_from_slice(&u16::from(count).to_le_bytes());
    for half in points.as_chunks::<2>().0 {
        let world = f32::from(i16::from_le_bytes(*half)) * PATH_V10_UNIT;
        out.extend_from_slice(&world.to_le_bytes());
    }
    out.extend_from_slice(&PATH_CHECKSUM);
    out.push(TAG_END);
    Ok(Some(out))
}

/// An environment chunk of version `0x0C`/`0x0D` as version `0x10` (module
/// docs), `None` for any other version.
fn upgrade_env_chunk(chunk: &[u8]) -> Result<Option<Vec<u8>>, ExploreError> {
    let word = |at: usize| {
        chunk
            .get(at..at.saturating_add(4))
            .and_then(|w| <[u8; 4]>::try_from(w).ok())
            .map(u32::from_le_bytes)
    };
    let version = word(4);
    if word(0) != Some(ENV_MAGIC) {
        return Ok(None);
    }
    if let Some(&byte) = chunk.get(4)
        && ENV_ZONED.contains(&byte)
    {
        return upgrade_zoned_env(chunk, byte == ENV_ZONED_WATER).map(Some);
    }
    if !matches!(version, Some(ENV_V12 | ENV_V13)) {
        return Ok(None);
    }
    let v12 = version == Some(ENV_V12);
    let mut out = ENV_MAGIC.to_le_bytes().to_vec();
    out.extend_from_slice(&u32::from(ENV_VERSION_LOW).to_le_bytes());
    let mut at = ENV_HEADER_LEN;
    for tag in 0..ENV_ARRAYS {
        let head = chunk
            .get(at..at.saturating_add(3))
            .ok_or(ExploreError::Environment)?;
        if head.first() != Some(&tag) {
            return Err(ExploreError::Environment);
        }
        let count = usize::from(u16::from_le_bytes([
            head.get(1).copied().unwrap_or(0),
            head.get(2).copied().unwrap_or(0),
        ]));
        let stride = match tag {
            0 => CLOUD_RECORD_LEN,
            1 => EFFECT_RECORD_LEN,
            ENV_TAG_HAZE if v12 => ENV_V12_HAZE_LEN,
            ENV_TAG_HAZE => HAZE_RECORD_LEN,
            3 => LIGHT_RECORD_LEN,
            4 => SOUND_RECORD_LEN,
            5 => SKY_RECORD_LEN_V0,
            ENV_TAG_WATER if v12 => ENV_V12_WATER_LEN,
            ENV_TAG_WATER => ENV_V13_WATER_LEN,
            _ => WIND_RECORD_LEN,
        };
        let from = at.saturating_add(3);
        at = from.saturating_add(count.saturating_mul(stride));
        let records = chunk.get(from..at).ok_or(ExploreError::Environment)?;
        out.extend_from_slice(head);
        for record in records.chunks_exact(stride) {
            match tag {
                ENV_TAG_HAZE => {
                    out.extend_from_slice(record.get(..HAZE_RECORD_LEN).unwrap_or_default());
                }
                ENV_TAG_WATER => {
                    let (head, shared) = record.split_at(stride.saturating_sub(WATER_SHARED_LEN));
                    out.extend_from_slice(if v12 { &WATER_MODE_FLAGS[..] } else { head });
                    out.extend_from_slice(&0.0_f32.to_le_bytes());
                    out.extend_from_slice(shared);
                    out.extend_from_slice(&WATER_NO_TEXTURES);
                }
                _ => out.extend_from_slice(record),
            }
        }
    }
    // Tag 8 (defaults), tag 9 (zones) and `FF` are the current ones.
    out.extend_from_slice(chunk.get(at..).ok_or(ExploreError::Environment)?);
    Ok(Some(out))
}

/// An environment chunk of the one-byte versions `0x0A`/`0x0B` (module docs)
/// as version `0x10`: every record's fields become one entry of each array
/// (the default record entry 0, zone `i` entry `i`), the default selects
/// entry 0 of each, zone `i` selects entry `i` (water entry 0 at `0x0A`,
/// which carries none), and its centre and radii are copied.
fn upgrade_zoned_env(chunk: &[u8], water: bool) -> Result<Vec<u8>, ExploreError> {
    let fields = if water {
        &ZONED_FIELDS_WATER[..]
    } else {
        &ZONED_FIELDS[..]
    };
    let env_len: usize = fields.iter().sum();
    let zone_len = env_len
        .saturating_add(ZONED_VOLUME_LEN)
        .saturating_add(ZONED_ZONE_TAIL_LEN);
    let default_at = ENV_ZONED_HEADER_LEN;
    let sun_at = default_at.saturating_add(env_len);
    let sun = *chunk.get(sun_at).ok_or(ExploreError::Environment)?;
    let count_at = sun_at.saturating_add(1);
    let count = usize::from(*chunk.get(count_at).ok_or(ExploreError::Environment)?);
    let zones_at = count_at.saturating_add(1);
    if chunk.len() != zones_at.saturating_add(count.saturating_mul(zone_len)) {
        return Err(ExploreError::Environment);
    }
    // Record 0 is the default's; record `i` zone `i`'s.
    let records: Vec<&[u8]> = std::iter::once(chunk.get(default_at..sun_at))
        .chain((0..count).map(|z| {
            let from = zones_at.saturating_add(z.saturating_mul(zone_len));
            chunk.get(from..from.saturating_add(env_len))
        }))
        .collect::<Option<_>>()
        .ok_or(ExploreError::Environment)?;
    let entries = u16::try_from(records.len()).map_err(|_| ExploreError::Environment)?;
    let mut out = ENV_MAGIC.to_le_bytes().to_vec();
    out.extend_from_slice(&u32::from(ENV_VERSION_LOW).to_le_bytes());
    for tag in 0..ENV_ARRAYS {
        out.push(tag);
        if tag == ENV_TAG_WATER && !water {
            // `0x0A` has no water record: one neutral entry.
            out.extend_from_slice(&1_u16.to_le_bytes());
            out.extend_from_slice(&WATER_MODE_FLAGS);
            out.extend_from_slice(&0.0_f32.to_le_bytes());
            out.extend_from_slice(&[0; WATER_SHARED_LEN]);
            out.extend_from_slice(&WATER_NO_TEXTURES);
            continue;
        }
        out.extend_from_slice(&entries.to_le_bytes());
        // The field's offset in an old record.
        let field = usize::from(tag);
        let from: usize = fields.iter().take(field).sum();
        let len = fields.get(field).copied().unwrap_or(0);
        for record in &records {
            let value = record
                .get(from..from.saturating_add(len))
                .ok_or(ExploreError::Environment)?;
            match tag {
                ENV_TAG_HAZE => {
                    out.extend_from_slice(value.get(..HAZE_RECORD_LEN).unwrap_or_default());
                }
                ENV_TAG_WATER => {
                    let shared = value.get(len.saturating_sub(WATER_SHARED_LEN)..);
                    out.extend_from_slice(&WATER_MODE_FLAGS);
                    out.extend_from_slice(&0.0_f32.to_le_bytes());
                    out.extend_from_slice(shared.unwrap_or_default());
                    out.extend_from_slice(&WATER_NO_TEXTURES);
                }
                _ => out.extend_from_slice(value),
            }
        }
    }
    // Tag 8: the default selects entry 0 of each array, and its sun.
    out.push(ENV_ARRAYS);
    out.extend_from_slice(&[0; ENV_SELECTORS_LEN]);
    out.push(sun);
    // Tag 9: zone `i` selects entry `i`.
    out.push(ENV_TAG_ZONES);
    let zones = u16::try_from(count).map_err(|_| ExploreError::Environment)?;
    out.extend_from_slice(&zones.to_le_bytes());
    for z in 0..count {
        let index = u16::try_from(z.saturating_add(1)).map_err(|_| ExploreError::Environment)?;
        for tag in 0..ENV_ARRAYS {
            let selected = if tag == ENV_TAG_WATER && !water {
                0
            } else {
                index
            };
            out.extend_from_slice(&selected.to_le_bytes());
        }
        let from = zones_at
            .saturating_add(z.saturating_mul(zone_len))
            .saturating_add(env_len);
        out.extend_from_slice(
            chunk
                .get(from..from.saturating_add(ZONED_VOLUME_LEN))
                .ok_or(ExploreError::Environment)?,
        );
    }
    out.push(TAG_END);
    Ok(out)
}

/// A mission chunk of version 9 or 8 as version 10, `None` for any other:
/// version 9 differs from 10 in the version byte only, version 8 also has `u8`
/// list counts (assumed from the data).
fn upgrade_mission_chunk(chunk: &[u8]) -> Result<Option<Vec<u8>>, ExploreError> {
    if chunk.get(..4) != Some(&MISSION_MAGIC.to_le_bytes()[..]) {
        return Ok(None);
    }
    let version = chunk.get(4).copied();
    if version == Some(MISSION_V9) {
        let mut out = chunk.to_vec();
        if let Some(v) = out.get_mut(4) {
            *v = MISSION_VERSION;
        }
        return Ok(Some(out));
    }
    if version != Some(MISSION_V8) {
        return Ok(None);
    }
    let lists_at = MISSION_HEADER_LEN.saturating_add(MISSION_VIEW_LEN);
    let mut out = chunk.get(..lists_at).ok_or(ExploreError::Mission)?.to_vec();
    if let Some(v) = out.get_mut(4) {
        *v = MISSION_VERSION;
    }
    let mut at = lists_at;
    for stride in MISSION_LIST_RECORDS {
        let count = *chunk.get(at).ok_or(ExploreError::Mission)?;
        let from = at.saturating_add(1);
        at = from.saturating_add(usize::from(count).saturating_mul(stride));
        out.extend_from_slice(&u16::from(count).to_le_bytes());
        out.extend_from_slice(chunk.get(from..at).ok_or(ExploreError::Mission)?);
    }
    if at != chunk.len() {
        return Err(ExploreError::Mission);
    }
    Ok(Some(out))
}

/// A light chunk of version 0 or 1 as version 2, `None` for any other: the
/// same 24-byte records after a `u8` count in place of the `u16` (assumed from
/// the data).
fn upgrade_light_chunk(chunk: &[u8]) -> Result<Option<Vec<u8>>, ExploreError> {
    if chunk.get(..4) != Some(&LIGHT_MAGIC.to_le_bytes()[..])
        || !chunk.get(4).is_some_and(|v| LIGHT_OLD.contains(v))
    {
        return Ok(None);
    }
    let count = *chunk.get(LIGHT_HEAD_LEN).ok_or(ExploreError::Light)?;
    let from = LIGHT_HEAD_LEN.saturating_add(1);
    let records = chunk
        .get(from..from.saturating_add(usize::from(count).saturating_mul(LIGHT_PLACEMENT_LEN)))
        .ok_or(ExploreError::Light)?;
    let mut out = LIGHT_MAGIC.to_le_bytes().to_vec();
    out.push(LIGHT_VERSION);
    out.extend_from_slice(&u16::from(count).to_le_bytes());
    out.extend_from_slice(records);
    Ok(Some(out))
}

/// The container `chunks` with chunk `raw`'s payload replaced by `bytes`.
fn with_chunk(chunks: &MapChunks<'_>, raw: u32, bytes: &[u8]) -> Result<Vec<u8>, MapChunkError> {
    let records: Vec<_> = chunks
        .iter()
        .map(|c| (c.id, if c.id.raw() == raw { bytes } else { c.bytes }))
        .collect();
    write_container(chunks.container_type, &records)
}

/// The stage-1 map with its terrain chunk in the current heightfield framing
/// (module docs); a map whose terrain does not read as the old framing comes
/// back unchanged (a current map, or one already converted).
///
/// # Errors
///
/// [`ExploreError::Container`] for a container that will not parse;
/// [`ExploreError::Terrain`] for terrain version `0x0F`/`0x10` whose heightfield
/// does not read.
pub fn upgrade_old_terrain(stage1: &[u8]) -> Result<Vec<u8>, ExploreError> {
    let chunks = MapChunks::parse(stage1)?;
    let Some(terrain) = chunks.iter().find(|c| c.id.raw() == TERRAIN_STAGE1) else {
        return Ok(stage1.to_vec());
    };
    let upgraded = match upgrade_terrain_chunk(terrain.bytes) {
        Ok(Some(t)) => t,
        Ok(None) => return Ok(stage1.to_vec()),
        Err(e) => return Err(e),
    };
    Ok(with_chunk(&chunks, TERRAIN_STAGE1, &upgraded)?)
}

/// One terrain chunk in the current framing; `None` when it is not the old
/// framing (and is terrain `0x11`).
fn upgrade_terrain_chunk(chunk: &[u8]) -> Result<Option<Vec<u8>>, ExploreError> {
    if chunk.get(..4) != Some(&TERRAIN_SIGNATURE[..]) {
        return Err(ExploreError::Terrain);
    }
    let version = chunk.get(4).copied().ok_or(ExploreError::Terrain)?;
    let extra = match version {
        TERRAIN_CURRENT => 0,
        v if TERRAIN_OLD.contains(&v) => TERRAIN_OLD_EXTRA,
        _ => return Err(ExploreError::Terrain),
    };
    let p = chunk
        .get(TERRAIN_P_AT..TERRAIN_P_AT.saturating_add(4))
        .and_then(|w| <[u8; 4]>::try_from(w).ok())
        .map(u32::from_le_bytes)
        .ok_or(ExploreError::Terrain)?;
    // The header's block counts (the terrain header).
    let blocks_x = (p >> 24).saturating_add(1);
    let blocks_y = ((p >> 16) & 0xFF).saturating_add(1);
    let blocks =
        usize::try_from(blocks_x.saturating_mul(blocks_y)).map_err(|_| ExploreError::Terrain)?;
    let tag_at = TERRAIN_HEAD_LEN.saturating_add(extra);
    if chunk.get(tag_at) != Some(&TAG_HEIGHTS) {
        return Err(ExploreError::Terrain);
    }
    let stream = chunk
        .get(tag_at.saturating_add(1)..)
        .ok_or(ExploreError::Terrain)?;
    let Some((heights, used)) = transcode_old_heights(stream, blocks) else {
        return if TERRAIN_OLD.contains(&version) {
            Err(ExploreError::Terrain)
        } else {
            Ok(None)
        };
    };
    // The old framing must end exactly where the tile map begins.
    if stream.get(used) != Some(&TAG_TILES) {
        return if TERRAIN_OLD.contains(&version) {
            Err(ExploreError::Terrain)
        } else {
            Ok(None)
        };
    }
    let rest = stream.get(used..).ok_or(ExploreError::Terrain)?;
    let cells = usize::try_from(blocks_x.saturating_mul(blocks_y))
        .map_err(|_| ExploreError::Terrain)?
        .saturating_mul(BLOCK_CELLS);
    let (shadow_at, variation) = shadow_offset(rest, cells).ok_or(ExploreError::Terrain)?;
    let mut out = Vec::with_capacity(chunk.len().saturating_add(heights.len()));
    out.extend_from_slice(chunk.get(..TERRAIN_HEAD_LEN).ok_or(ExploreError::Terrain)?);
    if let Some(v) = out.get_mut(4) {
        *v = TERRAIN_CURRENT;
    }
    out.push(TAG_HEIGHTS);
    out.extend_from_slice(&heights);
    let shadows = rest
        .get(shadow_at.saturating_add(1)..)
        .ok_or(ExploreError::Terrain)?;
    let tiles_at = out.len().saturating_add(1);
    out.extend_from_slice(rest.get(..shadow_at).ok_or(ExploreError::Terrain)?);
    if let (Some(n), Some(tiles)) = (
        tile_flags_len(rest, cells),
        out.get_mut(tiles_at..tiles_at.saturating_add(cells)),
    ) {
        clamp_tile_types(tiles, n);
    }
    if !variation {
        out.push(TAG_VARIATION);
        out.resize(out.len().saturating_add(cells >> 2), 0);
    }
    if current_shadows_fit(shadows, blocks) {
        out.extend_from_slice(rest.get(shadow_at..).ok_or(ExploreError::Terrain)?);
        return Ok(Some(out));
    }
    out.push(TAG_SHADOW);
    let wide = (
        usize::try_from(blocks_x).map_err(|_| ExploreError::Terrain)?,
        usize::try_from(blocks_y).map_err(|_| ExploreError::Terrain)?,
    );
    if let Some((section, tail)) = old_shadows(shadows, wide.0, wide.1) {
        out.extend_from_slice(&section);
        out.extend_from_slice(tail);
        return Ok(Some(out));
    }
    for _ in 0..blocks {
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&[0; SHADOW_MASK_LEN]);
    }
    out.push(TAG_END);
    Ok(Some(out))
}

/// A one-bit texel mask, rows of `stride` bytes, most significant bit first.
struct Mask {
    bits: Vec<u8>,
    stride: usize,
}

impl Mask {
    fn get(&self, x: usize, y: usize) -> bool {
        y.checked_mul(self.stride)
            .and_then(|row| row.checked_add(x >> 3))
            .and_then(|at| self.bits.get(at))
            .is_some_and(|byte| byte & (0x80_u8 >> (x & 7)) != 0)
    }
}

/// The old map-wide shadow section (after its tag, module docs) as the
/// current per-block one, and the bytes after it (the optional shiny
/// parameters and the end tag); `None` when it does not decode to exactly
/// its plate.
fn old_shadows(section: &[u8], blocks_x: usize, blocks_y: usize) -> Option<(Vec<u8>, &[u8])> {
    let side = |blocks: usize| {
        blocks
            .checked_mul(SHADOW_BLOCK_TEXELS)?
            .checked_add(SHADOW_BORDER.checked_mul(2)?)
    };
    let (width, height) = (side(blocks_x)?, side(blocks_y)?);
    // Each byte yields at most `SHADOW_RUN_MAX` texels: refuse a plate the
    // input cannot fill before allocating it.
    let body = section.get(OLD_SHADOW_HEAD_LEN..)?;
    if body.len().checked_mul(SHADOW_RUN_MAX)? < width.checked_mul(height)? {
        return None;
    }
    let stride = width.div_ceil(8);
    let mut mask = Mask {
        bits: vec![0; stride.checked_mul(height)?],
        stride,
    };
    // One run sequence over the whole plate, row after row: a run crosses
    // the end of a row (unlike a current block's rows).
    let texels = width.checked_mul(height)?;
    let (mut at, mut written, mut set) = (0_usize, 0_usize, false);
    while written < texels {
        let n = *body.get(at)?;
        at = at.checked_add(1)?;
        let end = written.checked_add(usize::from(n).min(SHADOW_RUN_MAX))?;
        if end > texels {
            return None;
        }
        if set {
            for t in written..end {
                let (x, y) = (t.checked_rem(width)?, t.checked_div(width)?);
                *mask
                    .bits
                    .get_mut(y.checked_mul(stride)?.checked_add(x >> 3)?)? |= 0x80_u8 >> (x & 7);
            }
        }
        written = end;
        if n != SHADOW_RUN_CONTINUE {
            set = !set;
        }
    }
    let mut out = Vec::new();
    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            let x0 = bx.checked_mul(SHADOW_BLOCK_TEXELS)?;
            let y0 = by.checked_mul(SHADOW_BLOCK_TEXELS)?;
            let data = encode_shadow_block(&mask, x0, y0);
            out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_le_bytes());
            out.extend_from_slice(&data);
            out.extend_from_slice(&coarse_shadow(&mask, x0, y0));
        }
    }
    Some((out, body.get(at..)?))
}

/// One block's `data`: the 272-texel square at `(x0, y0)` of `mask` as rows
/// of runs (the shadow codec's run-length decode's inverse: the first run clear,
/// `FF` = 254 and the run continues).
fn encode_shadow_block(mask: &Mask, x0: usize, y0: usize) -> Vec<u8> {
    let mut data = Vec::new();
    for y in y0..y0.saturating_add(SHADOW_BLOCK_SIDE) {
        let (mut set, mut run) = (false, 0_usize);
        for x in x0..x0.saturating_add(SHADOW_BLOCK_SIDE) {
            if mask.get(x, y) != set {
                push_run(&mut data, run);
                (set, run) = (!set, 0);
            }
            run = run.saturating_add(1);
        }
        push_run(&mut data, run);
    }
    data
}

/// One run: `FF` per 254 while more than 254 remain, then the rest (which
/// flips the value; `0` flips it at once).
fn push_run(data: &mut Vec<u8>, mut run: usize) {
    while run > SHADOW_RUN_MAX {
        data.push(SHADOW_RUN_CONTINUE);
        run = run.saturating_sub(SHADOW_RUN_MAX);
    }
    data.push(u8::try_from(run).unwrap_or(0));
}

/// The block's 32x32 cell bits, most significant bit first: a cell is set
/// when every texel of its 8x8 and the one-texel ring around it is
/// shadowed.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "cell and texel indices inside one block's window of a plate that decoded"
)]
fn coarse_shadow(mask: &Mask, x0: usize, y0: usize) -> [u8; SHADOW_MASK_LEN] {
    let mut bits = [0_u8; SHADOW_MASK_LEN];
    let cell_side = SHADOW_BLOCK_TEXELS / SHADOW_CELL_TEXELS;
    let ring = SHADOW_CELL_TEXELS + 2;
    for cell in 0..cell_side * cell_side {
        // The ring starts one texel before the cell, inside the border.
        let left = x0 + SHADOW_BORDER - 1 + (cell % cell_side) * SHADOW_CELL_TEXELS;
        let top = y0 + SHADOW_BORDER - 1 + (cell / cell_side) * SHADOW_CELL_TEXELS;
        let all = (top..top + ring).all(|y| (left..left + ring).all(|x| mask.get(x, y)));
        if all && let Some(b) = bits.get_mut(cell / 8) {
            *b |= 0x80_u8 >> (cell % 8);
        }
    }
    bits
}

/// Whether `shadows` (after the tag) reads as the current section: per block
/// `{u32 len, data, mask}`, the optional shiny parameters, then the end tag.
fn current_shadows_fit(shadows: &[u8], blocks: usize) -> bool {
    let mut at = 0_usize;
    for _ in 0..blocks {
        let Some(len) = shadows
            .get(at..at.saturating_add(4))
            .and_then(|w| <[u8; 4]>::try_from(w).ok())
            .map(u32::from_le_bytes)
            .and_then(|l| usize::try_from(l).ok())
        else {
            return false;
        };
        at = at
            .saturating_add(4)
            .saturating_add(len)
            .saturating_add(SHADOW_MASK_LEN);
    }
    if shadows.get(at) == Some(&TAG_VARIATION) {
        at = at.saturating_add(1).saturating_add(SHINY_LEN);
    }
    shadows.get(at) == Some(&TAG_END)
}

/// Where the shadow tag sits in `rest` (from the tile map's tag), past the
/// tile map of `cells` bytes, the packed tile types and flags
/// (the tile types: `n`, then `bits` in 3 bits, then `n` values, aligned)
/// and the optional variation map (`cells / 4` bytes), and whether that map
/// is there; `None` when that walk does not end on the shadow tag.
fn shadow_offset(rest: &[u8], cells: usize) -> Option<(usize, bool)> {
    let mut at = cells.checked_add(1)?;
    for tag in TAG_TILE_TABLES {
        if rest.get(at) != Some(&tag) {
            continue;
        }
        let n = usize::from(*rest.get(at.checked_add(1)?)?);
        let len = if n == 0 {
            1
        } else {
            let bits = usize::from(rest.get(at.checked_add(2)?)? >> 5);
            n.checked_mul(bits)?.checked_add(11)?.div_ceil(8)
        };
        at = at.checked_add(1)?.checked_add(len)?;
    }
    let variation = rest.get(at) == Some(&TAG_VARIATION);
    if variation {
        at = at.checked_add(1)?.checked_add(cells >> 2)?;
    }
    (rest.get(at) == Some(&TAG_SHADOW)).then_some((at, variation))
}

/// The tile flags table's entry count (tag 5's `n`), walking `rest` as
/// [`shadow_offset`] does; `None` without that table.
fn tile_flags_len(rest: &[u8], cells: usize) -> Option<usize> {
    let mut at = cells.checked_add(1)?;
    let mut flags = None;
    for tag in TAG_TILE_TABLES {
        if rest.get(at) != Some(&tag) {
            continue;
        }
        let n = usize::from(*rest.get(at.checked_add(1)?)?);
        if tag == TAG_TILE_FLAGS {
            flags = Some(n);
        }
        let len = if n == 0 {
            1
        } else {
            let bits = usize::from(rest.get(at.checked_add(2)?)? >> 5);
            n.checked_mul(bits)?.checked_add(11)?.div_ceil(8)
        };
        at = at.checked_add(1)?.checked_add(len)?;
    }
    flags
}

/// A tile byte naming no entry of an `n`-entry flags
/// table becomes tile type 0. Old map `0x9f5c` (terrain `0x0F`) fills one
/// whole block (1,023 of its 1,024 cells) with `0xB5` against a 60-entry
/// table, which the scatter refuses; every other old map
/// stays in its table. The byte's meaning (a filler for an unused block?) is
/// unknown; type 0 is Eden's choice so the map can be explored. Explore only.
fn clamp_tile_types(tiles: &mut [u8], n: usize) {
    for t in tiles.iter_mut().filter(|t| usize::from(**t) >= n) {
        *t = 0;
    }
}

/// An MSB-first reader over the old stream (plain: the conversion reads
/// only well inside it).
struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

/// Bit `at` of `bytes`, MSB first; `None` past the end.
fn bit(bytes: &[u8], at: usize) -> Option<bool> {
    let byte = *bytes.get(at >> 3)?;
    Some(byte & (0x80_u8 >> (at & 7)) != 0)
}

impl Reader<'_> {
    fn read(&mut self, n: u32) -> Option<u32> {
        if n > MAX_READ_BITS {
            return None;
        }
        let mut v = 0_u32;
        for _ in 0..n {
            v = v.wrapping_shl(1) | u32::from(bit(self.bytes, self.pos)?);
            self.pos = self.pos.checked_add(1)?;
        }
        Some(v)
    }

    fn align(&mut self) {
        self.pos = self.pos.next_multiple_of(8);
    }
}

/// An MSB-first writer.
#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    bits: usize,
}

impl Writer {
    fn push(&mut self, set: bool) {
        if self.bits.trailing_zeros() >= 3 {
            self.bytes.push(0);
        }
        if set && let Some(last) = self.bytes.last_mut() {
            *last |= 0x80_u8 >> (self.bits & 7);
        }
        self.bits = self.bits.saturating_add(1);
    }

    fn write(&mut self, value: u32, n: u32) {
        for k in (0..n).rev() {
            self.push(value.wrapping_shr(k) & 1 == 1);
        }
    }

    /// Bits `[from, to)` of `bytes`.
    fn copy(&mut self, bytes: &[u8], from: usize, to: usize) {
        for at in from..to {
            self.push(bit(bytes, at).unwrap_or(false));
        }
    }

    fn align(&mut self) {
        while self.bits & 7 != 0 {
            self.push(false);
        }
    }
}

/// The canonical Huffman table's per-length counts and symbols
/// (the current layout).
fn read_table(r: &mut Reader<'_>) -> Option<([u32; MAX_CODE_LEN + 1], Vec<u32>)> {
    let width = r.read(COUNT_WIDTH_BITS)?.checked_add(1)?;
    let mut counts = [0_u32; MAX_CODE_LEN + 1];
    let mut total = 0_u32;
    for count in counts.iter_mut().skip(1) {
        *count = r.read(width)?;
        total = total.checked_add(*count)?;
    }
    if total > 1_u32.wrapping_shl(SYMBOL_BITS) {
        return None;
    }
    let symbols = (0..total)
        .map(|_| r.read(SYMBOL_BITS))
        .collect::<Option<Vec<_>>>()?;
    Some((counts, symbols))
}

/// One symbol, canonical (`code` from 0, `+1` per symbol, `<< 1` per length);
/// a code no length resolves is 0.
fn read_symbol(
    r: &mut Reader<'_>,
    counts: &[u32; MAX_CODE_LEN + 1],
    symbols: &[u32],
) -> Option<u32> {
    let (mut code, mut first, mut index) = (0_u32, 0_u32, 0_u32);
    for &count in counts.iter().skip(1) {
        code = code.wrapping_shl(1) | r.read(1)?;
        if code.wrapping_sub(first) < count {
            let at = index.checked_add(code.wrapping_sub(first))?;
            return symbols.get(usize::try_from(at).ok()?).copied();
        }
        index = index.checked_add(count)?;
        first = first.checked_add(count)?.wrapping_shl(1);
    }
    Some(0)
}

/// The old heightfield `stream` of `blocks` storage blocks in the current
/// framing, and the old stream's length in bytes; `None` when it does not
/// read.
fn transcode_old_heights(stream: &[u8], blocks: usize) -> Option<(Vec<u8>, usize)> {
    let mut r = Reader {
        bytes: stream,
        pos: 0,
    };
    let dc = r.read(PREDICTOR_BITS)?;
    let dc_bits = (dc & 0xF).checked_add(1)?;
    let ac: Vec<u32> = (0..blocks)
        .map(|_| r.read(PREDICTOR_BITS))
        .collect::<Option<_>>()?;
    r.align();
    let table_from = r.pos;
    let (counts, symbols) = read_table(&mut r)?;
    let table_to = r.pos;
    let mut w = Writer::default();
    for &ac in &ac {
        let ac_bits = (ac & 0xF).checked_add(1)?;
        w.write(dc, PREDICTOR_BITS);
        w.write(ac, PREDICTOR_BITS);
        w.align();
        w.copy(stream, table_from, table_to);
        let from = r.pos;
        for _ in 0..SUBS_PER_BLOCK {
            r.read(dc_bits)?;
            for _ in 0..AC_PER_SUB {
                if read_symbol(&mut r, &counts, &symbols)? == ESCAPE {
                    r.read(ac_bits)?;
                }
            }
        }
        w.copy(stream, from, r.pos);
        w.align();
    }
    r.align();
    Some((w.bytes, r.pos >> 3))
}

/// The stage-1 map with its props chunk in the `0x11` layout; a map already
/// at `0x11`/`0x12` comes back unchanged.
///
/// # Errors
///
/// [`ExploreError`] for a container or props chunk that will not convert.
pub fn upgrade_old_props(stage1: &[u8]) -> Result<Vec<u8>, ExploreError> {
    let chunks = MapChunks::parse(stage1)?;
    let props = chunks
        .iter()
        .find(|c| c.id.raw() == PROPS_STAGE1)
        .ok_or(ExploreError::NoProps)?;
    let upgraded = upgrade_props_chunk(props.bytes)?;
    let Some(upgraded) = upgraded else {
        return Ok(stage1.to_vec());
    };
    let records: Vec<_> = chunks
        .iter()
        .map(|c| {
            let bytes = if c.id.raw() == PROPS_STAGE1 {
                upgraded.as_slice()
            } else {
                c.bytes
            };
            (c.id, bytes)
        })
        .collect();
    Ok(write_container(chunks.container_type, &records)?)
}

/// One props chunk to `0x11`, or `None` when it already is one.
fn upgrade_props_chunk(chunk: &[u8]) -> Result<Option<Vec<u8>>, ExploreError> {
    let header = chunk.get(..HEADER_LEN).ok_or(ExploreError::Malformed)?;
    if header.get(..4) != Some(&PROPS_SIGNATURE[..]) {
        return Err(ExploreError::Malformed);
    }
    let version = header.get(4).copied().unwrap_or(0);
    if version == VERSION_CURRENT || version == VERSION_CURRENT.saturating_add(1) {
        return Ok(None);
    }
    let quantised = version == VERSION_QUANTISED;
    if !quantised && !VERSIONS_FLOAT.contains(&version) {
        return Err(ExploreError::Version(version));
    }
    let record_len = if quantised {
        QUANTISED_RECORD_LEN
    } else {
        OLD_RECORD_LEN
    };
    let section = chunk
        .get(HEADER_LEN..HEADER_LEN.saturating_add(SECTION_HEAD_LEN))
        .ok_or(ExploreError::Malformed)?;
    let count = usize::from(u16::from_le_bytes([
        section.get(1).copied().unwrap_or(0),
        section.get(2).copied().unwrap_or(0),
    ]));
    let start = HEADER_LEN.saturating_add(SECTION_HEAD_LEN);
    let end = count
        .checked_mul(record_len)
        .and_then(|n| n.checked_add(start))
        .ok_or(ExploreError::Malformed)?;
    let records = chunk.get(start..end).ok_or(ExploreError::Malformed)?;
    let rest = chunk.get(end..).ok_or(ExploreError::Malformed)?;
    let mut out = Vec::with_capacity(
        chunk
            .len()
            .saturating_add(count.saturating_mul(OLD_RECORD_LEN.saturating_add(ADDED.len()))),
    );
    out.extend_from_slice(&PROPS_SIGNATURE);
    out.push(VERSION_CURRENT);
    out.extend_from_slice(section);
    if quantised {
        for record in records.as_chunks::<QUANTISED_RECORD_LEN>().0 {
            let (name, rest) = record.split_at(2);
            let (q, euler_scale) = rest.split_at(6);
            out.extend_from_slice(name);
            for q in q.as_chunks::<2>().0 {
                let centred = i32::from(u16::from_le_bytes(*q)).wrapping_sub(QUANTISED_ZERO);
                let world = f32::from(i16::try_from(centred).unwrap_or_default()) * QUANTISED_STEP;
                out.extend_from_slice(&world.to_le_bytes());
            }
            out.extend_from_slice(euler_scale);
            out.extend_from_slice(&ADDED);
        }
    } else {
        for record in records.as_chunks::<OLD_RECORD_LEN>().0 {
            out.extend_from_slice(record);
            out.extend_from_slice(&ADDED);
        }
    }
    out.extend_from_slice(rest);
    Ok(Some(out))
}

#[cfg(test)]
mod tests;
