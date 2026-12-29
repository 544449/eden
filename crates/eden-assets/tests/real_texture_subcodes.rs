//! The ATEX **sub-code** decode path against **real retail bytes**.
//!
//! This test checks `eden_assets::texture::subcode` on what the character
//! compositor needs: every source image the retail item table names, at both
//! resolutions, decoded level by level.
//!
//! # What this proves that a synthetic test cannot
//!
//! The sub-code stages share **one bit stream**. A wrong code length, a wrong
//! format gate, a dropped payload bit or a mis-sited literal start does not
//! fail where the error is — it desynchronises the stream and every later
//! symbol decodes to something plausible. Nothing in the format detects that:
//! there is no checksum, no per-block length, and no terminator.
//!
//! What *does* detect it is the **literal budget**. Each level's payload is
//! exactly long enough for the blocks the stages leave unclaimed, so a decode
//! that claims too few blocks runs off the end of the literal stream (and
//! zero-fills), and one that claims too many leaves literal words unread. This
//! test therefore asserts on **residue**: after decoding a level, how many
//! whole words of its payload were neither consumed by the bit stream nor by
//! the literal fill. A correct decode leaves none, apart from fully predicted
//! levels.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! They are **`[dev-dependencies]`** of `eden-assets`, which
//! the crate-boundary check exempts from the edge table by design. **A test
//! may reach the archive; the parser may not.** Same reasoning, and the same
//! wording, as `tests/real_environment_chunk.rs`.
//!
//! # No payload is committed
//!
//! Everything asserted below is a **count or a structural property** of a
//! fixed retail archive, never a hash of the publisher content.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_texture_subcodes:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive. **The skip path
//! is not ignored** and runs everywhere.

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::texture::{
    AtexError, AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat, terrain_gate_is_live,
};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use self::texels::{
    TERRAIN_TEXELS, alpha_texel, block_of, block_words, colour_texel, mirror_texel,
};

use crate::common::{announce_skip, plaintext, skip_reason};

/// What the sweep found. Every field is a count.
#[derive(Default, Debug)]
struct Census {
    /// Distinct source file ids asked for, across both resolutions.
    ids: usize,
    /// Ids with no directory record, or whose head stream would not read.
    absent: usize,
    /// Ids whose record would not decompress, or exceeded the ceiling.
    unreadable: usize,
    /// Records that did not begin with `ATEX`/`ATTX`.
    not_atex: usize,
    /// Records `AtexImage::parse` refused.
    parse_failed: usize,
    /// Images every level of which decoded.
    decoded: usize,
    /// Images at least one level of which was refused.
    decode_failed: usize,
    /// Level records seen, and how many decoded.
    levels: usize,
    levels_decoded: usize,
    /// Levels whose payload had whole words left over after both the bit
    /// stream and the literal fill — the desynchronisation detector.
    levels_with_residue: usize,
    /// Every distinct `flags` word seen, and how many levels carried it.
    flags: BTreeMap<u32, usize>,
    /// Every distinct format seen, and how many images carried it.
    formats: BTreeMap<&'static str, usize>,
    /// Every residue seen, and how many levels had it.
    residues: BTreeMap<usize, usize>,
    /// Levels with a residue whose literal fill read nothing — the one case a
    /// well-formed record can leave a word over.
    fully_predicted: usize,
    /// Levels whose payload was **not** consumed exactly. Must be zero.
    inexact: usize,
    /// Refusals by name, so a failure says which stage is missing.
    refusals: BTreeMap<String, usize>,
}

/// The **whole archive**, not just the item table's population.
///
/// The composite sweep above covers only the ids one table names: it contains
/// no `ATTX`, no `DXT2`, no `DXTL` and no `DXTN`, and therefore says nothing
/// about sub-code bit `0x10`, which is gated on `DXT2`/`DXT3` at 256x256. This
/// sweep covers that.
///
/// **It checks the decode, not the pixels.** A zero residue says the level
/// consumed its payload exactly; it says nothing about what the `0x10` stage
/// wrote, because that stage writes no payload word. See
/// `every_terrain_border_in_the_archive_is_an_exact_mirror` below.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
#[allow(clippy::too_many_lines)]
fn every_atex_record_in_the_archive_decodes() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");
    let streams = head_streams(&archive);
    let ids: Vec<u32> = streams.keys().copied().collect();

    let mut census = Census {
        ids: ids.len(),
        ..Census::default()
    };
    let mut magics: BTreeMap<&'static str, usize> = BTreeMap::new();

    for file_id in ids {
        let Some(plain) = read_file(&mut archive, &streams, file_id) else {
            census.unreadable = census.unreadable.saturating_add(1);
            continue;
        };
        let magic = if plain.starts_with(b"ATEX") {
            "ATEX"
        } else if plain.starts_with(b"ATTX") {
            "ATTX"
        } else {
            census.not_atex = census.not_atex.saturating_add(1);
            continue;
        };
        *magics.entry(magic).or_default() += 1;

        let image = match AtexImage::parse(&plain, DEFAULT_DIMENSION_CAP) {
            Ok(image) => image,
            Err(e) => {
                census.parse_failed = census.parse_failed.saturating_add(1);
                *census.refusals.entry(format!("parse: {e}")).or_default() += 1;
                continue;
            }
        };
        *census
            .formats
            .entry(format_name(image.format()))
            .or_default() += 1;

        let desc = image.desc();
        let mut all_levels_ok = true;
        for level in 0..desc.levels {
            census.levels = census.levels.saturating_add(1);
            let record = image.level(level).expect("a level the descriptor counts");
            *census.flags.entry(record.flags).or_default() += 1;

            let want = usize::try_from(desc.level_bytes(level)).expect("64-bit");
            let mut dst = vec![0u8; want];
            match image.decode_level_into(level, &mut dst) {
                Ok(use_) => {
                    census.levels_decoded = census.levels_decoded.saturating_add(1);
                    *census.residues.entry(use_.residue()).or_default() += 1;
                    if use_.residue() != 0 {
                        census.levels_with_residue = census.levels_with_residue.saturating_add(1);
                        if use_.literal_words == 0 {
                            census.fully_predicted = census.fully_predicted.saturating_add(1);
                        }
                    }
                    if !use_.is_exact() {
                        census.inexact = census.inexact.saturating_add(1);
                    }
                }
                Err(e) => {
                    all_levels_ok = false;
                    *census.refusals.entry(refusal_name(&e)).or_default() += 1;
                }
            }
        }
        if all_levels_ok {
            census.decoded = census.decoded.saturating_add(1);
        } else {
            census.decode_failed = census.decode_failed.saturating_add(1);
        }
    }

    println!("magics: {magics:?}");
    print_census("every ATEX/ATTX record", &census);

    assert_eq!(
        census.parse_failed, 0,
        "{} records began with an ATEX magic and did not parse",
        census.parse_failed
    );

    // A *wrong* decode would look right only through an unaccounted residue, so
    // exactness is asserted over the whole archive.
    assert_eq!(
        census.inexact, 0,
        "{} level payloads were not consumed exactly; residue histogram {:?}",
        census.inexact, census.residues
    );
    assert_eq!(
        census.levels_with_residue,
        census.fully_predicted,
        "{} levels left a payload word over without being fully predicted",
        census
            .levels_with_residue
            .saturating_sub(census.fully_predicted)
    );

    // Nothing in the archive may be refused (the terrain stage `0x10`, 1,922
    // `ATTX` records, included): the refusal set is empty.
    assert!(
        census.refusals.is_empty(),
        "ATEX records were refused: {:?}",
        census.refusals
    );
}

/// Every level the terrain border stage runs on, checked for the one property
/// a wrong mirror cannot have.
///
/// **"It decoded" says nothing here.** The border blocks carry no payload word,
/// so the residue check above passes under a wrong reflection, a wrong
/// within-block reversal or a wrong source block alike. The property that tells
/// them apart is geometric: a mirrored gutter is **symmetric about its own
/// boundary**, so texel `x` decodes to the same colour as texel `15 - x` in the
/// left band, and correspondingly in the other three bands and on both axes.
///
/// This test states that in texel space and shares no arithmetic with the
/// decoder.
///
/// **Alpha is reported, not asserted.** In a horizontally mirrored block the
/// second alpha word is an *unmirrored copy of the first*, as in the game
/// (`subcode::fill_terrain_borders`), so this reports the ratio.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function for the same reason as the two sweeps above: it is a
// linear script, and the order of its steps is what a reader wants to see.
#[allow(clippy::too_many_lines)]
fn every_terrain_border_in_the_archive_is_an_exact_mirror() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");
    let streams = head_streams(&archive);
    let ids: Vec<u32> = streams.keys().copied().collect();

    let mut levels = 0usize;
    let mut levels_exact = 0usize;
    let mut flags_seen: BTreeMap<u32, usize> = BTreeMap::new();
    let mut formats_seen: BTreeMap<&'static str, usize> = BTreeMap::new();
    // The three ways a wrong mirror shows up, kept apart so a failure names
    // the defect rather than the count.
    let mut verbatim_copy = 0usize;
    let mut wrong_content = 0usize;
    let mut first_failure: Option<String> = None;
    // Alpha, reported rather than asserted.
    let mut alpha_texels = 0usize;
    let mut alpha_symmetric = 0usize;
    let mut levels_alpha_exact = 0usize;

    for file_id in ids {
        let Some(plain) = read_file(&mut archive, &streams, file_id) else {
            continue;
        };
        if !plain.starts_with(b"ATEX") && !plain.starts_with(b"ATTX") {
            continue;
        }
        let Ok(image) = AtexImage::parse(&plain, DEFAULT_DIMENSION_CAP) else {
            continue;
        };
        let desc = image.desc();
        for level in 0..desc.levels {
            let record = image.level(level).expect("a level the descriptor counts");
            let (width, height) = desc.level_dimensions(level);
            if !terrain_gate_is_live(image.format(), record.flags, width, height) {
                continue;
            }
            levels = levels.saturating_add(1);
            *flags_seen.entry(record.flags).or_default() += 1;
            *formats_seen.entry(format_name(image.format())).or_default() += 1;

            let want = usize::try_from(desc.level_bytes(level)).expect("64-bit");
            let mut dst = vec![0u8; want];
            image
                .decode_level_into(level, &mut dst)
                .expect("a gated terrain level decodes");

            let mut colour_ok = true;
            let mut alpha_ok = true;
            for y in 0..TERRAIN_TEXELS {
                for x in 0..TERRAIN_TEXELS {
                    let (mx, my) = (mirror_texel(x), mirror_texel(y));
                    if mx.is_none() && my.is_none() {
                        continue;
                    }
                    let (sx, sy) = (mx.unwrap_or(x), my.unwrap_or(y));
                    // `colour_ok` gates the body so one wrong block is counted
                    // once rather than sixteen times.
                    if colour_ok && colour_texel(&dst, x, y) != colour_texel(&dst, sx, sy) {
                        colour_ok = false;
                        // A block copied without its within-block reversal
                        // is the one wrong answer worth naming: it is what
                        // a decoder that treats the gutter as a plain copy
                        // produces.
                        let (b, sb) = (block_of(x, y), block_of(sx, sy));
                        if block_words(&dst, b)[2..] == block_words(&dst, sb)[2..] {
                            verbatim_copy = verbatim_copy.saturating_add(1);
                        } else {
                            wrong_content = wrong_content.saturating_add(1);
                        }
                        if first_failure.is_none() {
                            first_failure = Some(format!(
                                "file {file_id} level {level} texel ({x}, {y}) \
                                 should mirror ({sx}, {sy}): {:?} vs {:?}",
                                colour_texel(&dst, x, y),
                                colour_texel(&dst, sx, sy)
                            ));
                        }
                    }
                    alpha_texels = alpha_texels.saturating_add(1);
                    if alpha_texel(&dst, x, y) == alpha_texel(&dst, sx, sy) {
                        alpha_symmetric = alpha_symmetric.saturating_add(1);
                    } else {
                        alpha_ok = false;
                    }
                }
            }
            if colour_ok {
                levels_exact = levels_exact.saturating_add(1);
            }
            if alpha_ok {
                levels_alpha_exact = levels_alpha_exact.saturating_add(1);
            }
        }
    }

    println!("--- retail Gw.dat -> every level the terrain stage runs on ---");
    println!("terrain levels:            {levels}");
    println!("  colour mirror exact:     {levels_exact}");
    println!("  a block copied verbatim: {verbatim_copy}");
    println!("  otherwise wrong:         {wrong_content}");
    println!("flags:   {flags_seen:?}");
    println!("formats: {formats_seen:?}");
    println!("border texels compared:    {alpha_texels}");
    println!("  alpha also symmetric:    {alpha_symmetric}");
    println!("  levels with exact alpha: {levels_alpha_exact}");
    if let Some(first) = &first_failure {
        println!("first failure: {first}");
    }

    assert!(
        levels > 0,
        "no level ran the terrain stage; the sweep checked nothing"
    );
    assert_eq!(
        levels_exact,
        levels,
        "{} of {levels} terrain levels are not exact mirrors \
         ({verbatim_copy} a verbatim block copy, {wrong_content} otherwise wrong); \
         first: {first_failure:?}",
        levels.saturating_sub(levels_exact)
    );
}

/// The texel-space view of a decoded terrain atlas.
///
/// Every index here is bounded by a `0..256` loop and by the 65,536-byte
/// destination `decode_level_into` insisted on, so the arithmetic cannot wrap
/// and the indexing cannot panic. The divisions are texel-to-block and
/// integer by definition. Silenced once, over the five functions that share
/// the reason, rather than five times.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "texel-to-block arithmetic over a fixed 256x256 level; see the module comment"
)]
mod texels {
    /// Texels along one axis of the atlas the terrain stage runs on.
    pub(crate) const TERRAIN_TEXELS: usize = 256;

    /// The texel column (or row) a border texel mirrors from, or `None` if the
    /// texel is interior.
    ///
    /// Geometry, not decoding: four 128x128 quadrants, each with an 8-texel
    /// gutter, so each band reflects about its own boundary. Deliberately shares
    /// nothing with `subcode` — a reflection stated twice from one source is one
    /// statement, and this is meant to be a second.
    pub(crate) fn mirror_texel(pos: usize) -> Option<usize> {
        match pos {
            0..=7 => Some(15 - pos),
            120..=127 => Some(239 - pos),
            128..=135 => Some(271 - pos),
            248..=255 => Some(495 - pos),
            _ => None,
        }
    }

    /// The block index a texel falls in.
    pub(crate) fn block_of(x: usize, y: usize) -> usize {
        (y / 4) * (TERRAIN_TEXELS / 4) + (x / 4)
    }

    /// One 16-byte block as four little-endian words.
    pub(crate) fn block_words(dst: &[u8], block: usize) -> [u32; 4] {
        let mut out = [0u32; 4];
        for (i, word) in out.iter_mut().enumerate() {
            let at = block * 16 + i * 4;
            *word = u32::from_le_bytes([dst[at], dst[at + 1], dst[at + 2], dst[at + 3]]);
        }
        out
    }

    /// The colour a texel resolves to, as `(endpoints, index)`. Equal pairs decode
    /// to the identical colour by definition, so this is the whole colour half
    /// without an RGB decoder in the way.
    pub(crate) fn colour_texel(dst: &[u8], x: usize, y: usize) -> (u32, u32) {
        let block = block_words(dst, block_of(x, y));
        (block[2], (block[3] >> ((y % 4) * 8 + (x % 4) * 2)) & 3)
    }

    /// A texel's explicit 4-bit alpha.
    pub(crate) fn alpha_texel(dst: &[u8], x: usize, y: usize) -> u32 {
        let block = block_words(dst, block_of(x, y));
        (block[(y % 4) / 2] >> ((y % 2) * 16 + (x % 4) * 4)) & 0xF
    }
}

/// Every file id in the archive and the stream index its head record uses.
///
/// Built once. A linear scan per lookup would be 21,000 sweeps of a 180,000
/// record directory, which is the difference between a minute and an hour.
///
/// **not** `SourceKey::archive_stream1`. The stream
/// index at a directory record's own head entry is 0 for most records.
fn head_streams(archive: &LegacyArchive<File>) -> BTreeMap<u32, u16> {
    archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect()
}

/// Reads and decompresses one `.dat` file id's head stream.
fn read_file(
    archive: &mut LegacyArchive<File>,
    streams: &BTreeMap<u32, u16>,
    file_id: u32,
) -> Option<Vec<u8>> {
    let stream = *streams.get(&file_id)?;
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    plaintext(raw)
}

fn format_name(format: TextureFormat) -> &'static str {
    match format {
        TextureFormat::Dxt1 => "DXT1",
        TextureFormat::Dxt2 => "DXT2",
        TextureFormat::Dxt3 => "DXT3",
        TextureFormat::Dxt4 => "DXT4",
        TextureFormat::Dxt5 => "DXT5",
        TextureFormat::Dxta => "DXTA",
        TextureFormat::Dxtl => "DXTL",
        TextureFormat::Dxtn => "DXTN",
    }
}

/// A refusal's rendered name, for the census.
///
/// Every surviving `AtexError` interpolates a level or a length, so this no
/// longer collapses to a variant name — but the census must stay non-empty in
/// shape even though the assertion below requires it to be empty in fact, so
/// that a refusal that ever does appear is *reported* rather than merely
/// counted.
fn refusal_name(err: &AtexError) -> String {
    format!("{err}")
}

fn print_census(title: &str, c: &Census) {
    println!("--- retail Gw.dat -> {title} ---");
    println!("distinct source ids:       {}", c.ids);
    println!("  absent from the archive: {}", c.absent);
    println!("  unreadable:              {}", c.unreadable);
    println!("  not an ATEX container:   {}", c.not_atex);
    println!("  parse refused:           {}", c.parse_failed);
    println!("  fully decoded:           {}", c.decoded);
    println!("  a level refused:         {}", c.decode_failed);
    println!("level records:             {}", c.levels);
    println!("  decoded:                 {}", c.levels_decoded);
    println!("  with payload residue:    {}", c.levels_with_residue);
    println!("residue histogram: {:?}", c.residues);
    println!("  of which fully predicted: {}", c.fully_predicted);
    println!("  not consumed exactly:     {}", c.inexact);
    println!("formats: {:?}", c.formats);
    println!("flags:   {:?}", c.flags);
    if !c.refusals.is_empty() {
        println!("refusals: {:?}", c.refusals);
    }
}
