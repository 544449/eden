//! **Explore only — not the game.** Old model revisions the file service
//! still holds carry `0x0BB8` geometry
//! versions `0x1C`..=`0x25` (no `0x23` served); the
//! current bloat ([`super::bloat`]) reads `0x26` and refuses them.
//! [`upgrade_old_model`] rewrites such a served model's `0x0BB8` chunk into
//! the `0x26` layout so the ordinary bloat can expand it, for a user
//! exploring an old map. The old layout is assumed:
//!
//! | | `0x1C`..=`0x24` | `0x26` |
//! |---|---|---|
//! | header | `0x48` bytes (`+0x2C..+0x48` zero, or seven floats of unknown meaning: dropped); `0x24` then the two LOD scales | `0x30`: the old `+0x00..+0x10`, a `u32` (written `0`), the old `+0x10..+0x2C` (`0x24`: its LOD scales at `+0x28`) |
//! | `class_flags` | the current ones `<< 2`; bit `0x01` is the current `0x01`; `0x02`, `0x04` are old-only | `(old >> 2) & !1 \| old & 1` |
//! | old bit `0x02` (texture animations) | first: `u32 n`, `u32` (`0`), `n ×` {16 bytes, `u16` × 3 stream lengths, each stream `k` key times then `k` `[f32; 3]`}; times `f32` up to `0x1D`, delta-delta VLE (as `0x0FA1`'s) from `0x1E` | **dropped**: the model's UVs do not scroll |
//! | old bit `0x04` (colour keys) | next: `u32 n`, `n ×` {`u32 k`, `k` `f32` times, `k` `u32` colours} | **dropped** |
//! | shader record | 5 bytes | 8: the old 4, three zero bytes, the old fifth |
//! | material base | `6` columns (`7` with weight sets), `count` bytes each | `9` (`10`): three zero columns after the fourth byte column |
//! | particle clouds (`0x04`) | right after the shaders: `u32 size, a, b, c`, `size` bytes of its own older layout | **dropped**, the flag cleared |
//! | cloth (`0x20`) | the prologue as now; records below | records rewritten; one that does not walk is **dropped** (flag cleared, `8 + byte_size` skipped) |
//! | lightning (`0x80`) | as current | copied |
//! | geoset, `0x1C`-`0x1D` | 7-word header (no `flags`); `f32` normals; `f32` UV pairs; `u32` group tables | `flags` `0` prepended; normals packed to the current 4 bytes; UVs to `u16` fractions over run-length `i16` bases; tables narrowed to `u16`/`u8` |
//! | geoset, `0x1E`-`0x22` | 7-word header, then the current body | `flags` `0` prepended, body copied |
//! | geoset, `0x24` | the current form (8-word header) | copied |
//!
//! Version `0x25` is the current layout; only its version word, which the
//! geometry load gates on, is rewritten.
//!
//! A cloth record holds the current fields and arrays with
//! two differences: its tail is `u16 lock, u16 soft_locks, u32 obstacles`
//! (current `u16 lock, u8 obstacles, u16 soft_locks`), and a `0x1C` record
//! starts with ONE `u32` where the current one has `u32 count_a, count_b` and
//! carries none of the three `u32` tables. Assumed: that word is the current
//! `b[0]`, with `count_a = count_b = 1` and `a = [1]`; the group table (one
//! entry per locked vertex) is written zero.
//!
//! Everything after the geosets (collision, vis objects) is copied as is. A
//! `0x1F` revision converts to its current revision's bytes except the
//! header's `+0x10` word and the two LOD scales (`0x26` `+0x28`/`+0x2C`),
//! which the old header does not hold.
//!
//! Not converted: the `0x40` section and binary materials.
//!
//! # Untrusted input
//!
//! - **Minimum valid input:** a model container with a `0x0BB8` chunk of at
//!   least the `0x48`-byte old header.
//! - **Maximum allocation:** the input plus 3 bytes per shader record and per
//!   material-base column entry and 4 per geoset (the `f32` geoset forms
//!   shrink), and per `0x1C` cloth record 8 bytes plus 4 per vertex (each
//!   old vertex is at least 12 input bytes).
//! - **Truncation, unknown version, invalid offset:** any other version,
//!   an unknown section, or a short section is an `Err` naming it.

use eden_core::Cursor;

use super::cloth::CLOTH_PROLOGUE_LEN;
use crate::animation::vle::expand_times;
use crate::map::container::{MapChunks, write_container};

/// The geometry chunk's id.
const GEOMETRY: u32 = 0x0BB8;
/// The old geometry versions read, the last with `f32` geosets, and the
/// current version.
const OLD_VERSIONS: std::ops::RangeInclusive<u8> = 0x1C..=0x24;
const LAST_FLOAT_VERSION: u8 = 0x1D;
/// Unseen: refused.
const UNSEEN_VERSION: u8 = 0x23;
/// From this version the header carries the LOD scales after its `0x48`
/// bytes and a geoset header its `flags` word.
const LOD_HEADER_VERSION: u8 = 0x24;
/// The current layout under the previous version word.
const CURRENT_LAYOUT_VERSION: u8 = 0x25;
const CURRENT_VERSION: u8 = 0x26;
/// Header lengths, and where the current header's extra `u32` goes.
const OLD_HEADER_LEN: usize = 0x48;
const OLD_HEADER_USED: usize = 0x2C;
/// `0x24`: the two LOD scales after the old header, and where the current
/// header keeps them.
const LOD_SCALES_LEN: usize = 8;
const CURRENT_LOD_AT: usize = 0x28;
const SPLIT_AT: usize = 0x10;
const EXTRA_WORD: [u8; 4] = [0; 4];
/// Header fields (old offsets): class flags, the counts.
const FLAGS_AT: usize = 0x08;
const FLAGS_END: usize = 0x0C;
const SHADER_COUNT_AT: usize = 0x14;
const TEXTURE_GROUP_COUNT_AT: usize = 0x15;
const MATERIAL_BASE_COUNT_AT: usize = 0x18;
const WEIGHT_SET_COUNT_AT: usize = 0x1C;
/// Old `class_flags`: the current bits sit this far up; below them three
/// old-only bits (old numbering).
const OLD_FLAG_SHIFT: u32 = 2;
const OLD_FLAG_CLASS_1: u32 = 0x01;
const OLD_FLAG_TEX_ANIMS: u32 = 0x02;
const OLD_FLAG_COLOUR_KEYS: u32 = 0x04;
/// Flag bits (current numbering): the leaves before the shaders, particle
/// clouds, cloth, lightning, geosets.
const FLAG_02: u32 = 0x02;
const FLAG_40: u32 = 0x40;
const FLAG_PARTICLE_CLOUDS: u32 = 0x04;
const FLAG_CLOTH: u32 = 0x20;
const FLAG_LIGHTNING: u32 = 0x80;
const FLAG_GEOSETS: u32 = 0x08;
/// The current bit `0x01` position holds the old colour-keys bit.
const CURRENT_FLAG_01: u32 = 0x01;
/// Texture-animation record: header bytes, key streams, key value bytes,
/// and an `f32` key time.
const TEX_ANIM_HEADER_LEN: usize = 16;
/// The texture-animation section's second word, after the record count
/// (`0`, as the current source section's).
const TEX_ANIM_SECTION_WORD_LEN: usize = 4;
const TEX_ANIM_STREAMS: usize = 3;
const KEY_VALUE_LEN: usize = 12;
const F32_TIME_LEN: usize = 4;
/// Colour key: an `f32` time and a `u32` colour.
const COLOUR_KEY_LEN: usize = 8;
/// Section `0x02`: `u32 k`, `k × 0x1C`.
const SECTION_02_LEN: usize = 0x1C;
/// Particle clouds: `u32 size`, then three words before the `size` bytes.
const PARTICLE_WORDS_AFTER_SIZE: usize = 3;
/// Shader records: old and current length, and where the zeros go.
const OLD_SHADER_LEN: usize = 5;
const SHADER_ZEROS_AT: usize = 4;
const SHADER_ZEROS: [u8; 3] = [0; 3];
/// Material base: the old bytes per entry (one more with weight sets), the
/// zero columns the current form adds, and the old columns before them (one
/// `u16`, two `u8`).
const OLD_BASE_LEN: usize = 6;
const OLD_WEIGHTED_BASE_LEN: usize = 7;
const BASE_ZERO_COLUMNS: usize = 3;
const BASE_COLUMNS_BEFORE: usize = 4;
/// The cloth prologue: `u32 byte_size`, then `u32 count`.
const CLOTH_WORDS_AFTER_SIZE: usize = 1;
/// Cloth record fields from `+0x08` (current numbering) to the vertex count:
/// `u32`, `u8 flags`, `f32`, three `u8` (the last the UV-set count).
const CLOTH_FIELDS_LEN: usize = 12;
/// Cloth record flag: the group table has one entry per vertex, not per
/// locked vertex.
const CLOTH_GROUPS_PER_VERTEX: u8 = 0x40;
/// What a `0x1C` cloth record implies for the current `count_a, count_b` and
/// `a[0]`.
const CLOTH_IMPLIED_COUNT: u32 = 1;
/// The last version whose cloth records carry no `u32` tables.
const LAST_UNTABLED_CLOTH_VERSION: u8 = 0x1C;
const CLOTH_IMPLIED_A: u32 = 1;
/// Cloth arrays: a vertex's position, one UV set, an obstacle, a soft lock.
const CLOTH_POSITION_LEN: usize = 12;
const CLOTH_UV_LEN: usize = 8;
const CLOTH_OBSTACLE_LEN: usize = 0x24;
const CLOTH_SOFT_LOCK_LEN: usize = 3;
/// Lightning (`0x80`): `u32 a, b, c`, then `(2a + b) × 0x18 + c × 0x10`.
const LIGHTNING_AB_LEN: usize = 0x18;
const LIGHTNING_C_LEN: usize = 0x10;
/// Geosets: each with a 7-word old header (material, index, vertex, UV-set,
/// group, transform, seam counts).
const OLD_GEOSET_HEADER_WORDS: usize = 7;
const SEAM_LEN: usize = 12;
/// A current geoset vertex before its UVs: position (three floats), packed normal.
const PACKED_VERTEX_LEN: usize = 16;
/// Geoset `flags` bits that add a packed tangent / binormal per vertex.
const GEOSET_TANGENTS: u32 = 0x08;
const GEOSET_BINORMALS: u32 = 0x10;
/// The packed normal's and the UV fraction's steps (`super::bloat`'s
/// `2/65535`, `2/32767`, `1/65535`, inverted).
const NORMAL_X_STEPS: f32 = 65535.0 / 2.0;
const NORMAL_Y_STEPS: f32 = 32767.0 / 2.0;
const UV_STEPS: f32 = 65535.0;

/// A served model with its `0x0BB8` geometry rewritten from an old version
/// to `0x26` (module docs); `None` for any model this does not convert (no
/// geometry, another version, or a layout that does not walk).
#[must_use]
pub fn upgrade_old_model(served: &[u8]) -> Option<Vec<u8>> {
    try_upgrade_old_model(served).ok()
}

/// [`upgrade_old_model`], naming the section it stopped at when it does not
/// convert (for the explore census).
///
/// # Errors
///
/// What did not convert, as a short phrase.
pub fn try_upgrade_old_model(served: &[u8]) -> Result<Vec<u8>, &'static str> {
    let chunks = MapChunks::parse(served).map_err(|_| "not a model container")?;
    let geometry = chunks
        .iter()
        .find(|c| c.id.raw() == GEOMETRY)
        .ok_or("no geometry")?;
    let upgraded = upgrade_old_geometry(geometry.bytes)?;
    let records: Vec<_> = chunks
        .iter()
        .map(|c| {
            let bytes = if c.id.raw() == GEOMETRY {
                upgraded.as_slice()
            } else {
                c.bytes
            };
            (c.id, bytes)
        })
        .collect();
    write_container(chunks.container_type, &records).map_err(|_| "container write")
}

/// `n` little-endian words.
fn words(cur: &mut Cursor<'_>, n: usize) -> Option<Vec<u32>> {
    let bytes = cur.take(n.checked_mul(4)?).ok()?;
    Some(
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect(),
    )
}

/// A count word as `usize`.
fn count(cur: &mut Cursor<'_>) -> Option<usize> {
    usize::try_from(cur.u32_le().ok()?).ok()
}

/// Skips `n × len` bytes.
fn skip(cur: &mut Cursor<'_>, n: usize, len: usize) -> Option<()> {
    cur.skip(n.checked_mul(len)?).ok()
}

/// Takes `n × len` bytes.
fn take<'a>(cur: &mut Cursor<'a>, n: usize, len: usize) -> Option<&'a [u8]> {
    cur.take(n.checked_mul(len)?).ok()
}

/// One old `0x0BB8` chunk in the `0x26` layout.
fn upgrade_old_geometry(old: &[u8]) -> Result<Vec<u8>, &'static str> {
    let version = *old.first().ok_or("empty")?;
    if version == CURRENT_LAYOUT_VERSION {
        let mut out = old.to_vec();
        *out.first_mut().ok_or("empty")? = CURRENT_VERSION;
        return Ok(out);
    }
    if !OLD_VERSIONS.contains(&version) || version == UNSEEN_VERSION {
        return Err("not an old version");
    }
    let header = old.get(..OLD_HEADER_LEN).ok_or("header")?;
    let byte = |at: usize| header.get(at).copied().ok_or("header");
    let word = |at: usize| {
        header
            .get(at..at.saturating_add(4))
            .and_then(|w| <[u8; 4]>::try_from(w).ok())
            .map(u32::from_le_bytes)
            .ok_or("header")
    };
    let old_flags = word(FLAGS_AT)?;
    if byte(TEXTURE_GROUP_COUNT_AT)? != 0 {
        return Err("binary materials");
    }
    // `+0x2C..+0x48` is dropped: zero, or seven floats of unknown meaning.
    let flags = (old_flags >> OLD_FLAG_SHIFT) & !CURRENT_FLAG_01 | old_flags & OLD_FLAG_CLASS_1;
    let shaders = usize::from(byte(SHADER_COUNT_AT)?);
    let base = usize::from(byte(MATERIAL_BASE_COUNT_AT)?);
    let base_len = if word(WEIGHT_SET_COUNT_AT)? == 0 {
        OLD_BASE_LEN
    } else {
        OLD_WEIGHTED_BASE_LEN
    };

    let mut out = Vec::with_capacity(old.len());
    out.push(CURRENT_VERSION);
    out.extend_from_slice(header.get(1..FLAGS_AT).ok_or("header")?);
    // `class_flags`, written once the cloth is known to convert.
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(header.get(FLAGS_END..SPLIT_AT).ok_or("header")?);
    out.extend_from_slice(&EXTRA_WORD);
    out.extend_from_slice(header.get(SPLIT_AT..OLD_HEADER_USED).ok_or("header")?);
    let mut body_at = OLD_HEADER_LEN;
    if version >= LOD_HEADER_VERSION {
        let lod_end = OLD_HEADER_LEN + LOD_SCALES_LEN;
        let lod = old.get(OLD_HEADER_LEN..lod_end).ok_or("header")?;
        out.get_mut(CURRENT_LOD_AT..CURRENT_LOD_AT + LOD_SCALES_LEN)
            .ok_or("header")?
            .copy_from_slice(lod);
        body_at = lod_end;
    }

    let mut cur = Cursor::new(old).at(body_at).map_err(|_| "header")?;
    if old_flags & OLD_FLAG_TEX_ANIMS != 0 {
        skip_tex_anims(&mut cur, version).ok_or("texture animations")?;
    }
    if old_flags & OLD_FLAG_COLOUR_KEYS != 0 {
        skip_colour_keys(&mut cur).ok_or("colour keys")?;
    }
    if flags & FLAG_02 != 0 {
        copy_section_02(&mut cur, &mut out).ok_or("section 0x02")?;
    }
    if flags & FLAG_40 != 0 {
        // The rarest section; its old form is not known.
        return Err("section 0x40");
    }
    if shaders != 0 {
        copy_shaders(&mut cur, &mut out, shaders, base, base_len).ok_or("shaders")?;
    }
    if flags & FLAG_PARTICLE_CLOUDS != 0 {
        skip_sized(&mut cur, PARTICLE_WORDS_AFTER_SIZE).ok_or("particle clouds")?;
    }
    let mut kept = flags & !FLAG_PARTICLE_CLOUDS;
    if flags & FLAG_CLOTH != 0 {
        let mut cloth = Vec::new();
        let mut probe = cur.at(cur.position()).map_err(|_| "cloth")?;
        if upgrade_cloth(&mut probe, &mut cloth, version).is_some() {
            out.extend_from_slice(&cloth);
            cur = probe;
        } else {
            skip_sized(&mut cur, CLOTH_WORDS_AFTER_SIZE).ok_or("cloth")?;
            kept &= !FLAG_CLOTH;
        }
    }
    if flags & FLAG_LIGHTNING != 0 {
        copy_lightning(&mut cur, &mut out).ok_or("lightning")?;
    }
    if flags & FLAG_GEOSETS != 0 {
        let n = cur.u32_le().map_err(|_| "geosets")?;
        out.extend_from_slice(&n.to_le_bytes());
        for _ in 0..n {
            let geoset = if version <= LAST_FLOAT_VERSION {
                upgrade_float_geoset(&mut cur, &mut out)
            } else {
                copy_packed_geoset(&mut cur, &mut out, version >= LOD_HEADER_VERSION)
            };
            geoset.ok_or("geoset")?;
        }
    }
    out.extend_from_slice(cur.take(cur.remaining()).map_err(|_| "tail")?);
    out.get_mut(FLAGS_AT..FLAGS_END)
        .ok_or("header")?
        .copy_from_slice(&kept.to_le_bytes());
    Ok(out)
}

/// The cloth block (module docs): the prologue, each record rewritten, the
/// prologue's `byte_size` set to the output's; `None` when the records do
/// not walk exactly to the old `byte_size`.
fn upgrade_cloth(cur: &mut Cursor<'_>, out: &mut Vec<u8>, version: u8) -> Option<()> {
    let size = count(cur)?;
    let records = cur.u32_le().ok()?;
    let mut old = Cursor::new(cur.take(size).ok()?);
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&records.to_le_bytes());
    for _ in 0..records {
        upgrade_cloth_record(&mut old, out, version)?;
    }
    if !old.is_empty() {
        return None;
    }
    let written = u32::try_from(out.len().checked_sub(CLOTH_PROLOGUE_LEN)?).ok()?;
    out.get_mut(..4)?.copy_from_slice(&written.to_le_bytes());
    Some(())
}

/// One old cloth record in the current form.
fn upgrade_cloth_record(cur: &mut Cursor<'_>, out: &mut Vec<u8>, version: u8) -> Option<()> {
    let implied_b = if version <= LAST_UNTABLED_CLOTH_VERSION {
        Some(cur.u32_le().ok()?)
    } else {
        None
    };
    let counts = if implied_b.is_some() {
        [CLOTH_IMPLIED_COUNT; 2]
    } else {
        [cur.u32_le().ok()?, cur.u32_le().ok()?]
    };
    let fields = cur.take(CLOTH_FIELDS_LEN).ok()?;
    let flags = *fields.get(4)?;
    let uv_sets = usize::from(*fields.last()?);
    let vertices = cur.u16_le().ok()?;
    let indices = cur.u32_le().ok()?;
    let locked = cur.u16_le().ok()?;
    let soft_locks = cur.u16_le().ok()?;
    let obstacles = u8::try_from(cur.u32_le().ok()?).ok()?;
    for word in counts {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(fields);
    out.extend_from_slice(&vertices.to_le_bytes());
    out.extend_from_slice(&indices.to_le_bytes());
    out.extend_from_slice(&locked.to_le_bytes());
    out.push(obstacles);
    out.extend_from_slice(&soft_locks.to_le_bytes());
    let vertices = usize::from(vertices);
    let groups = if flags & CLOTH_GROUPS_PER_VERTEX == 0 {
        usize::from(locked)
    } else {
        vertices
    };
    if let Some(b) = implied_b {
        out.extend_from_slice(&CLOTH_IMPLIED_A.to_le_bytes());
        out.extend_from_slice(&b.to_le_bytes());
        // Bound the zero group table by the vertices that must follow.
        cur.bounded_count(vertices, CLOTH_POSITION_LEN).ok()?;
        out.resize(out.len().checked_add(groups.checked_mul(4)?)?, 0);
    } else {
        let [a, b] = counts;
        let words = usize::try_from(a)
            .ok()?
            .checked_add(usize::try_from(b).ok()?)?
            .checked_add(groups)?;
        out.extend_from_slice(take(cur, words, 4)?);
    }
    let stride = uv_sets
        .checked_mul(CLOTH_UV_LEN)?
        .checked_add(CLOTH_POSITION_LEN)?;
    out.extend_from_slice(take(cur, vertices, stride)?);
    out.extend_from_slice(take(cur, usize::try_from(indices).ok()?, 2)?);
    out.extend_from_slice(take(cur, usize::from(obstacles), CLOTH_OBSTACLE_LEN)?);
    out.extend_from_slice(take(cur, usize::from(soft_locks), CLOTH_SOFT_LOCK_LEN)?);
    Some(())
}

/// Old bit `0x02`: the texture-animation records (module docs), skipped.
fn skip_tex_anims(cur: &mut Cursor<'_>, version: u8) -> Option<()> {
    let records = cur.u32_le().ok()?;
    cur.skip(TEX_ANIM_SECTION_WORD_LEN).ok()?;
    for _ in 0..records {
        cur.skip(TEX_ANIM_HEADER_LEN).ok()?;
        let mut keys = [0_usize; TEX_ANIM_STREAMS];
        for k in &mut keys {
            *k = usize::from(cur.u16_le().ok()?);
        }
        for k in keys {
            if version <= LAST_FLOAT_VERSION {
                skip(cur, k, F32_TIME_LEN)?;
            } else {
                expand_times(cur, k).ok()?;
            }
            skip(cur, k, KEY_VALUE_LEN)?;
        }
    }
    Some(())
}

/// Old bit `0x04`: the colour key tracks (module docs), skipped.
fn skip_colour_keys(cur: &mut Cursor<'_>) -> Option<()> {
    for _ in 0..cur.u32_le().ok()? {
        let k = count(cur)?;
        skip(cur, k, COLOUR_KEY_LEN)?;
    }
    Some(())
}

/// A `u32 size` block (particle clouds, cloth): `words` more words, then
/// `size` bytes, skipped.
fn skip_sized(cur: &mut Cursor<'_>, words_after: usize) -> Option<()> {
    let size = count(cur)?;
    skip(cur, words_after, 4)?;
    cur.skip(size).ok()
}

/// Section `0x02`, copied.
fn copy_section_02(cur: &mut Cursor<'_>, out: &mut Vec<u8>) -> Option<()> {
    let k = cur.u32_le().ok()?;
    out.extend_from_slice(&k.to_le_bytes());
    out.extend_from_slice(take(cur, usize::try_from(k).ok()?, SECTION_02_LEN)?);
    Some(())
}

/// The shader records and the material base, widened (module docs).
fn copy_shaders(
    cur: &mut Cursor<'_>,
    out: &mut Vec<u8>,
    shaders: usize,
    base: usize,
    base_len: usize,
) -> Option<()> {
    for record in take(cur, shaders, OLD_SHADER_LEN)?
        .as_chunks::<OLD_SHADER_LEN>()
        .0
    {
        let (head, tail) = record.split_at(SHADER_ZEROS_AT);
        out.extend_from_slice(head);
        out.extend_from_slice(&SHADER_ZEROS);
        out.extend_from_slice(tail);
    }
    let columns = take(cur, base, base_len)?;
    let (before, after) = columns.split_at_checked(base.checked_mul(BASE_COLUMNS_BEFORE)?)?;
    out.extend_from_slice(before);
    out.resize(
        out.len()
            .checked_add(base.checked_mul(BASE_ZERO_COLUMNS)?)?,
        0,
    );
    out.extend_from_slice(after);
    Some(())
}

/// Lightning (`0x80`), copied.
fn copy_lightning(cur: &mut Cursor<'_>, out: &mut Vec<u8>) -> Option<()> {
    let head = words(cur, 3)?;
    let [a, b, c] = head[..] else {
        return None;
    };
    let n = |v: u32| usize::try_from(v).ok();
    let body = n(a)?
        .checked_mul(2)?
        .checked_add(n(b)?)?
        .checked_mul(LIGHTNING_AB_LEN)?
        .checked_add(n(c)?.checked_mul(LIGHTNING_C_LEN)?)?;
    for w in head {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out.extend_from_slice(cur.take(body).ok()?);
    Some(())
}

/// An old geoset header: its `flags` word (`0x24`) or a zero one, then the
/// 7 words, returned as counts.
fn geoset_header(cur: &mut Cursor<'_>, out: &mut Vec<u8>, has_flags: bool) -> Option<[usize; 7]> {
    let flags = if has_flags { cur.u32_le().ok()? } else { 0 };
    out.extend_from_slice(&flags.to_le_bytes());
    let mut counts = [0_usize; OLD_GEOSET_HEADER_WORDS];
    for (word, n) in words(cur, OLD_GEOSET_HEADER_WORDS)?.iter().zip(&mut counts) {
        out.extend_from_slice(&word.to_le_bytes());
        *n = usize::try_from(*word).ok()?;
    }
    Some(counts)
}

/// A `0x1E`-`0x20` geoset: the header gains its `flags` word (`0`), the
/// body is the current one, copied.
fn copy_packed_geoset(cur: &mut Cursor<'_>, out: &mut Vec<u8>, has_flags: bool) -> Option<()> {
    let flags = if has_flags {
        cur.at(cur.position()).ok()?.u32_le().ok()?
    } else {
        0
    };
    let [_, indices, vertices, uv_sets, groups, transforms, seams] =
        geoset_header(cur, out, has_flags)?;
    // Tangents and binormals, packed like the normals, when flagged.
    let frames = usize::from(flags & GEOSET_TANGENTS != 0)
        .checked_add(usize::from(flags & GEOSET_BINORMALS != 0))?;
    let vertex_len = PACKED_VERTEX_LEN.checked_add(frames.checked_mul(4)?)?;
    out.extend_from_slice(take(cur, indices, 2)?);
    out.extend_from_slice(take(cur, vertices, vertex_len)?);
    let run_u = cur.u16_le().ok()?;
    let run_v = cur.u16_le().ok()?;
    out.extend_from_slice(&run_u.to_le_bytes());
    out.extend_from_slice(&run_v.to_le_bytes());
    let runs = usize::from(run_u).checked_add(usize::from(run_v))?;
    // Run lengths and bases, UV fractions, the group tables, seams.
    out.extend_from_slice(take(cur, runs, 4)?);
    out.extend_from_slice(take(cur, uv_sets.checked_mul(vertices)?, 4)?);
    out.extend_from_slice(take(cur, groups, 3)?);
    out.extend_from_slice(take(cur, transforms, 1)?);
    out.extend_from_slice(take(cur, seams, SEAM_LEN)?);
    Some(())
}

/// A `0x1C`-`0x1D` geoset in the current form (module docs): the header
/// gains its `flags` word (`0`, so no tangent frames), normals are packed,
/// UVs quantised to fraction + run-length integer bases, and the group
/// tables narrowed.
fn upgrade_float_geoset(cur: &mut Cursor<'_>, out: &mut Vec<u8>) -> Option<()> {
    let [_, indices, vertices, uv_sets, groups, transforms, seams] =
        geoset_header(cur, out, false)?;
    out.extend_from_slice(take(cur, indices, 2)?);
    out.extend_from_slice(take(cur, vertices, 12)?);
    let floats = |cur: &mut Cursor<'_>, n: usize| -> Option<Vec<f32>> {
        Some(words(cur, n)?.into_iter().map(f32::from_bits).collect())
    };
    for normal in floats(cur, vertices.checked_mul(3)?)?.as_chunks::<3>().0 {
        out.extend_from_slice(&pack_normal(*normal));
    }
    let uvs = floats(cur, uv_sets.checked_mul(vertices)?.checked_mul(2)?)?;
    let us: Vec<f32> = uvs.iter().step_by(2).copied().collect();
    let vs: Vec<f32> = uvs.iter().skip(1).step_by(2).copied().collect();
    let (u_runs, u_bases, u_fractions) = quantise_uvs(&us);
    let (v_runs, v_bases, v_fractions) = quantise_uvs(&vs);
    out.extend_from_slice(&u16::try_from(u_runs.len()).ok()?.to_le_bytes());
    out.extend_from_slice(&u16::try_from(v_runs.len()).ok()?.to_le_bytes());
    for list in [&u_runs, &v_runs] {
        for run in list {
            out.extend_from_slice(&run.to_le_bytes());
        }
    }
    for list in [&u_bases, &v_bases] {
        for base in list {
            out.extend_from_slice(&base.to_le_bytes());
        }
    }
    for (u, v) in u_fractions.iter().zip(&v_fractions) {
        out.extend_from_slice(&u.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    }
    for n in words(cur, groups)? {
        out.extend_from_slice(&u16::try_from(n).ok()?.to_le_bytes());
    }
    for value in words(cur, groups.checked_add(transforms)?)? {
        out.push(u8::try_from(value).ok()?);
    }
    out.extend_from_slice(take(cur, seams, SEAM_LEN)?);
    Some(())
}

/// A unit normal packed as the current form decodes it
/// (`super::bloat`'s `decode_normal`): `x` over `0..=65535`, `y` over
/// `0..=32767`, the sign of `z` in bit 15.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the target range first"
)]
fn pack_normal([x, y, z]: [f32; 3]) -> [u8; 4] {
    let s0 = ((x + 1.0) * NORMAL_X_STEPS).round().clamp(0.0, 65535.0) as u16;
    let s1 = ((y + 1.0) * NORMAL_Y_STEPS).round().clamp(0.0, 32767.0) as u16;
    let s1 = if z.is_sign_negative() {
        s1 | 0x8000
    } else {
        s1
    };
    let [lo0, hi0] = s0.to_le_bytes();
    let [lo1, hi1] = s1.to_le_bytes();
    [lo0, hi0, lo1, hi1]
}

/// One UV axis as the current form stores it: run lengths, the `i16`
/// integer base of each run, and each value's `u16` fraction
/// (`value = fraction / 65535 + base`).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "floor and fraction are clamped to their target ranges first"
)]
fn quantise_uvs(values: &[f32]) -> (Vec<u16>, Vec<i16>, Vec<u16>) {
    let mut runs: Vec<u16> = Vec::new();
    let mut bases: Vec<i16> = Vec::new();
    let mut fractions: Vec<u16> = Vec::with_capacity(values.len());
    for &value in values {
        let floor = value
            .floor()
            .clamp(f32::from(i16::MIN), f32::from(i16::MAX));
        let mut base = floor as i16;
        let mut fraction = ((value - floor) * UV_STEPS).round();
        if fraction > UV_STEPS {
            fraction = 0.0;
            base = base.saturating_add(1);
        }
        fractions.push(fraction.clamp(0.0, UV_STEPS) as u16);
        match (bases.last(), runs.last_mut()) {
            (Some(&last), Some(run)) if last == base && *run < u16::MAX => {
                *run = run.saturating_add(1);
            }
            _ => {
                bases.push(base);
                runs.push(1_u16);
            }
        }
    }
    (runs, bases, fractions)
}

#[cfg(test)]
mod tests;
