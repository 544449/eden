//! The retail UI's art as owned data: skin textures, glyph faces, and the
//! face-0 heights the chrome factor is computed from.
//!
//! `eden-ui` may not name `eden-assets`, so this module is the
//! seam: it decodes with `eden-assets` and hands out only the owned types
//! below. Every `eden-assets` value is converted by **exhaustive
//! destructuring**, so a field added on that side fails to compile here
//! instead of being dropped silently.
//!
//! # What it reads, and from where
//!
//! - **Skins** ([`UiArt::image`]): an archive file id, decoded at mip level 0
//!   to **straight** (not premultiplied) `R8G8B8A8`. `ATEX`/`ATTX` go through
//!   `eden_assets::texture::AtexImage` and `expand_into` (which already
//!   un-premultiplies `DXT2`/`DXT4` as the client does); `DDS ` goes through
//!   `eden_assets::texture::dds`. The 105 non-cursor UI ids and the six cursors all decode (the
//!   retail test below). The one `DDS ` UI texture that does not, `157020`, is `VU 88`, a signed
//!   bump map with no colour reading.
//! - **Glyph faces** ([`UiArt::face`], [`UiArt::face_covering`]):
//!   `FontTable::select` resolves the request the way the client does, the four
//!   western ranges `[0, 1, 2, 4]` (ASCII, Latin-1, Latin Extended-A,
//!   punctuation) are decoded up front, and every other range the record names is
//!   decoded **on the first code point that needs it** (`face_covering`), as the
//!   client's font find loads the range on a miss: a session that draws no Hangul
//!   reads no Hangul file. A range file that will not read or decode is tried
//!   once and its glyphs stay absent, which draws a blank advance, never the
//!   whole face's failure. `FontAtlas::build` packs the loaded ranges with 1 px
//!   of padding at the record's `extents.y` cell height, again whenever a range
//!   loads. Coverage is R8; styling (shadow, outline, colour) is the drawing
//!   side's.
//! - **The font table** is the client's, committed (`FontTable::client`);
//!   only the glyph files come from the game data.
//!
//! # Files on their way
//!
//! Without `Gw.dat` a file may still have to be downloaded. [`UiArt::image`]
//! and [`UiArt::item_icon`] wait for it; a window's frame asks
//! [`UiArt::poll_image`] and [`UiArt::poll_item_icon`], which answer
//! `Pending` and remember nothing until the file is here (a failed download
//! is tried again: [`crate::sound_files`]).
//!
//! # Caching
//!
//! Images are cached by file id, and a refused id is remembered so it is not
//! re-read. Faces are cached by the **resolved** `(language, step, face)` and
//! the extra scale: a request two steps past the last authored size returns
//! the last size's atlas with `extra_scale` 1.30, sharing the coverage buffer
//! with the step it resolved to. A range loading replaces the resolved key's
//! faces with a repacked one. Nothing is evicted (the client's font memory
//! trimming is not mirrored); the whole chrome set is about 3 MiB of RGBA, and
//! one CJK face adds a few MiB of coverage per size step drawn.
//!
//! # Markup
//!
//! [`rich_text`] is the markup bridge: an **authored**
//! [`Template`] (`'static` units plus numbered parameter slots) is parsed by
//! `eden_text::markup::parse` and converted into [`RichText`], runs that
//! `eden-ui` may name. **No function here takes runtime text**:
//! a runtime value is a [`RunContent::Slot`] that `eden-ui`
//! fills with a literal run. Nothing in the bridge logs,
//! and `Debug` on every text-bearing type prints no text and no length.
//!
//! No game bytes are held beyond run time.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::task::{Poll, ready};

use eden_assets::composite::{
    BlitOp, COMPOSITE_DATA_FILE_ID, ColorShift, CompositeData, ITEM_COLOR_IDENTITY, Sex, apply,
    dye_color_shift, unpack_shift,
};
use eden_assets::font::{
    AtlasError, AtlasOptions, AtlasRect, DecodedRange, FontAtlas, FontRecord, FontSelection,
    FontTable, GLYPH_RANGES, GlyphMetrics, KernProfile, MAX_ATLAS_SIDE, RANGE_COUNT,
    letter_spacing, space_gap,
};
use eden_assets::texture::dds::{DdsError, DdsImage};
use eden_assets::texture::{
    AtexError, AtexImage, DEFAULT_DIMENSION_CAP, RgbaError, expand_into, rgba8_len,
};
use eden_store::LegacyArchiveSource;

use crate::sound_files::SoundFiles;

/// Straight (not premultiplied) R8G8B8A8, row-major, top row first.
#[derive(Clone, Debug)]
pub struct UiImage {
    /// The archive file id it was decoded from.
    pub file_id: u32,
    /// Level-0 width in texels.
    pub width: u32,
    /// Level-0 height in texels.
    pub height: u32,
    /// `4 * width * height` bytes.
    pub rgba: Arc<[u8]>,
}

impl UiImage {
    /// A copy recoloured by colour id `color` (the score icon's): the shift is
    /// [`ColorShift::prop_tint`], ids above 6 → 7; id 0 leaves it as it is.
    /// Alpha is kept.
    #[must_use]
    pub fn colour_shifted(&self, color: u32) -> Self {
        self.adjusted(ColorShift::prop_tint(color))
    }

    /// A hue and saturation adjusted copy (the account pages' background art).
    /// Alpha is kept.
    #[must_use]
    pub fn hue_adjusted(&self, hue: f32, saturation: f32) -> Self {
        self.adjusted(ColorShift {
            hue,
            saturation,
            ..ColorShift::IDENTITY
        })
    }

    /// A copy at saturation 0.3 and lightness 0.8 (a book page item's picture
    /// while the page is not in the book). Alpha is kept.
    #[must_use]
    pub fn greyed(&self) -> Self {
        self.adjusted(ColorShift {
            saturation: 0.3,
            lightness: 0.8,
            ..ColorShift::IDENTITY
        })
    }

    fn adjusted(&self, shift: ColorShift) -> Self {
        if shift.is_identity() {
            return self.clone();
        }
        let matrix = shift.matrix().to_fixed();
        let mut rgba = self.rgba.to_vec();
        for px in rgba.as_chunks_mut::<4>().0 {
            let [red, green, blue, alpha] = *px;
            let [a2, r2, g2, b2] = matrix
                .adjust_argb8888(u32::from_be_bytes([alpha, red, green, blue]))
                .to_be_bytes();
            *px = [r2, g2, b2, a2];
        }
        Self {
            file_id: self.file_id,
            width: self.width,
            height: self.height,
            rgba: rgba.into(),
        }
    }
}

/// One glyph in a face's coverage atlas. Destructured from
/// `eden_assets::font::GlyphMetrics` field by field (a new field fails to
/// compile).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiGlyph {
    /// `x, y, w, h` in atlas texels.
    pub atlas: [u16; 4],
    /// Rows from the cell top to the bitmap (the record's lead).
    pub bearing_y: u16,
    /// The bitmap width.
    pub advance: u16,
    /// `KernProfile.left` per band; `u32::MAX` for no ink.
    pub kern_left: [u32; 4],
    /// `KernProfile.width` per band.
    pub kern_width: [u32; 4],
    /// Whether the glyph kerns (a compiled, not blank, profile).
    pub kerned: bool,
}

/// One (language, size step, face) at its resolved step, unstyled coverage.
#[derive(Clone, Debug)]
pub struct UiGlyphFace {
    /// Resolved language (a language with no rows falls back to 0).
    pub language: u32,
    /// Resolved size step.
    pub size_step: u32,
    /// Resolved face.
    pub face: u32,
    /// `FontSelection::extra_scale`: 1.0 within the authored sizes.
    pub extra_scale: f32,
    /// `extents.y`.
    pub cell_height: u16,
    /// `eden_assets::font::letter_spacing(cell_height)`.
    pub letter_spacing: u16,
    /// `eden_assets::font::space_gap(cell_height)`.
    pub space_gap: u16,
    /// Atlas width and height in texels.
    pub atlas_size: [u32; 2],
    /// R8 coverage, `atlas_size[0] * atlas_size[1]` bytes.
    pub coverage: Arc<[u8]>,
    /// Every packed glyph.
    pub glyphs: BTreeMap<char, UiGlyph>,
}

/// Face 0's cell height per size step for one language, plus language 0 step
/// 0's: the whole input to the chrome factor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceHeights {
    /// `extents.y` of face 0 at steps `0..=last`.
    pub per_step: Vec<u16>,
    /// `extents.y` of language 0, step 0, face 0.
    pub base: u16,
}

/// Why UI art could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum UiArtError {
    /// The archive would not open or a file would not read. The message is
    /// Eden's, never text from game data.
    #[error("Gw.dat: {0}")]
    Archive(String),
    /// The file is not a texture this module decodes.
    #[error("file {file_id} is not a readable texture")]
    Texture {
        /// The file id.
        file_id: u32,
    },
    /// `FontTable::select` resolved to the system font, which is not built.
    #[error("no face for language {language}, step {size_step}, face {face}")]
    NoFace {
        /// Requested language.
        language: u32,
        /// Requested size step.
        size_step: i32,
        /// Requested face.
        face: u32,
    },
    /// A font record's cell height does not fit a `u16` (only a test's table
    /// can hold one).
    #[error("a font cell height past u16")]
    CellHeight,
}

/// The western ranges, decoded with the face: ASCII, Latin-1, Latin
/// Extended-A, punctuation. The rest load on demand.
const WESTERN_RANGES: [usize; 4] = [0, 1, 2, 4];

/// A part of a mixed face ([`UiArt::mixed`]): its ranges ([`range_bit`]s), the
/// record it is from ([`record_key`]), and that record's face as placed.
type MixedPart = (u16, (u32, u32, u32), Arc<UiGlyphFace>);

/// More size steps than any language registers; bounds [`UiArt::face_heights`].
const MAX_STEPS: i32 = 64;

/// Face indices a design is looked for in.
const MAX_FACES: u32 = 16;

/// Glyphs whose bitmaps tell one design from another.
const DESIGN_PROBE: &str = "HWagkQ0";

/// The size factor of the step below 0 (the Small interface size's chrome
/// factor, 0.9): a face asked below step 0 is step 0's drawn at this scale.
pub const SMALL_TEXT_SCALE: f32 = 0.9;

/// The cap glyph's `(top row, height)` in its cell.
fn cap_of(face: &UiGlyphFace) -> Option<(f32, f32)> {
    let g = face.glyphs.get(&'H')?;
    Some((f32::from(g.bearing_y), f32::from(g.atlas[3])))
}

/// A glyph's width and coverage bitmap, row by row.
fn glyph_bitmap(face: &UiGlyphFace, ch: char) -> Option<Vec<u8>> {
    let g = face.glyphs.get(&ch)?;
    let [ax, ay, w, h] = g.atlas.map(usize::from);
    let stride = usize::try_from(face.atlas_size[0]).ok()?;
    let mut out = Vec::with_capacity(w.saturating_mul(h).saturating_add(2));
    out.extend_from_slice(&g.atlas[2].to_le_bytes());
    for y in ay..ay.saturating_add(h) {
        let row = y.checked_mul(stride)?.checked_add(ax)?;
        out.extend_from_slice(face.coverage.get(row..row.checked_add(w)?)?);
    }
    Some(out)
}

/// Whether every [`DESIGN_PROBE`] glyph is in both faces, bitmap-identical.
fn same_design(a: &UiGlyphFace, b: &UiGlyphFace) -> bool {
    DESIGN_PROBE.chars().all(|ch| {
        let x = glyph_bitmap(a, ch);
        x.is_some() && x == glyph_bitmap(b, ch)
    })
}

/// Of `own` and `candidates` (`(key, cap height)`), the key whose cap is
/// nearest `target`; `own` unless another is strictly nearer.
#[cfg(test)]
fn nearest_cap(
    target: f32,
    own: ((u32, u32), f32),
    candidates: &[((u32, u32), f32)],
) -> (u32, u32) {
    ranked_caps(target, own, candidates)
        .first()
        .copied()
        .unwrap_or(own.0)
}

/// `own` and `candidates` (`(key, cap height)`) nearest `target` first;
/// on a tie (within a thousandth of a row) `own`, then the candidates in
/// their order.
fn ranked_caps(
    target: f32,
    own: ((u32, u32), f32),
    candidates: &[((u32, u32), f32)],
) -> Vec<(u32, u32)> {
    let mut left: Vec<((u32, u32), f32)> = std::iter::once(own)
        .chain(candidates.iter().copied().filter(|c| c.0 != own.0))
        .map(|(key, cap)| (key, (cap - target).abs()))
        .collect();
    let mut out = Vec::with_capacity(left.len());
    while let Some(&first) = left.first() {
        // The first left, replaced only by a strictly nearer one.
        let mut best = (0, first.1);
        for (i, &(_, err)) in left.iter().enumerate().skip(1) {
            if err < best.1 - 1e-3 {
                best = (i, err);
            }
        }
        out.push(left.remove(best.0).0);
    }
    out
}

/// Whether `src`, placed as [`placed_like`] places it, keeps the reference
/// glyph `script` ([`script_reference`]) within the step's line: inside the
/// cell, or no further past it than `nominal`'s own glyph reaches (the
/// authored CJK records run a row or three past their cells; the line is the
/// cell, as the client's font select gives it). A larger design whose glyphs
/// run further out is too tall for the line: `zh_cn`'s faces 4 and 5 at step 3
/// (cells 26 and 23) would take step 4's 34-row `中`, ja's face 1 (cell 21) a
/// 23-row one. A glyph that `base` (step 0) or `src` lacks overruns nothing.
fn fits_cell(base: &UiGlyphFace, nominal: &UiGlyphFace, src: &UiGlyphFace, script: char) -> bool {
    let (Some(shift), Some(glyph)) = (
        reference_shift(base, nominal, src, script),
        src.glyphs.get(&script),
    ) else {
        return true;
    };
    let bottom = |g: &UiGlyph, shift: i32| {
        i32::from(g.bearing_y)
            .saturating_add(shift)
            .max(0)
            .saturating_add(i32::from(g.atlas[3]))
    };
    let own = nominal.glyphs.get(&script).map_or(0, |g| bottom(g, 0));
    bottom(glyph, shift) <= i32::from(nominal.cell_height).max(own)
}

/// The glyph a script is placed by: Cyrillic by `Н`, the CJK scripts by
/// `中` (Hangul by `가`), the rest by the Latin cap ([`cap_of`]'s `H`).
fn script_reference(ch: char) -> char {
    match u32::from(ch) {
        0x0400..=0x052f => '\u{41d}',
        0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af => '\u{ac00}',
        0x2e80.. => '\u{4e2d}',
        _ => 'H',
    }
}

/// The scripts that are not placed by the Latin cap, by reference glyph.
const OTHER_SCRIPTS: [char; 3] = ['\u{41d}', '\u{4e2d}', '\u{ac00}'];

/// The ranges of `ranges` whose script's reference glyph is `script`. A range
/// belongs to one script, told by its last letter: the Greek in front of the
/// Cyrillic goes with it.
fn ranges_of_script(ranges: u16, script: char) -> u16 {
    GLYPH_RANGES
        .iter()
        .enumerate()
        .filter(|(_, range)| {
            let last = char::from_u32(range.term.saturating_sub(1));
            last.is_some_and(|c| script_reference(c) == script)
        })
        .fold(0, |bits, (i, _)| bits | range_bit(i))
        & ranges
}

/// `ranges` with the range of each one's reference glyph: a script is sized
/// by that glyph, so kana drawn before the first `中` stay as large after it.
fn with_references(ranges: u16) -> u16 {
    OTHER_SCRIPTS
        .iter()
        .filter(|&&script| ranges_of_script(ranges, script) != 0)
        .fold(ranges, |bits, &script| bits | ranges_of(&[script]))
}

/// Rows to move `src`'s glyphs placed by `reference` so its middle sits at
/// the fraction of the cell where `base` (step 0) has it, in `nominal`'s
/// cell. `None` when either face lacks the glyph.
fn reference_shift(
    base: &UiGlyphFace,
    nominal: &UiGlyphFace,
    src: &UiGlyphFace,
    reference: char,
) -> Option<i32> {
    let middle = |f: &UiGlyphFace| {
        let g = f.glyphs.get(&reference)?;
        Some(f32::from(g.bearing_y) + f32::from(g.atlas[3]) * 0.5)
    };
    let mid0 = middle(base)? / f32::from(base.cell_height.max(1));
    #[allow(clippy::cast_possible_truncation, reason = "a few rows")]
    Some((mid0 * f32::from(nominal.cell_height) - middle(src)?).round() as i32)
}

/// `src`'s glyphs in `nominal`'s cell, moved down (or up) whole rows so
/// each script's reference glyph ([`script_reference`]) has its middle at
/// the fraction of the cell where `base` (step 0) has it (a larger design's
/// Cyrillic sits lower against its Latin than step 0's, and its CJK taller),
/// and `nominal`'s identity and cell height. A script whose reference glyph
/// either face lacks moves with the Latin cap. `None` when that is `nominal`
/// itself unchanged, or a face lacks the cap glyph.
fn placed_like(
    base: &UiGlyphFace,
    nominal: &Arc<UiGlyphFace>,
    src: &Arc<UiGlyphFace>,
) -> Option<UiGlyphFace> {
    let shift = reference_shift(base, nominal, src, 'H')?;
    let mut shifts: BTreeMap<char, i32> = BTreeMap::new();
    for &ch in src.glyphs.keys() {
        let reference = script_reference(ch);
        if reference != 'H' && !shifts.contains_key(&reference) {
            let s = reference_shift(base, nominal, src, reference).unwrap_or(shift);
            shifts.insert(reference, s);
        }
    }
    if Arc::ptr_eq(src, nominal) && shift == 0 && shifts.values().all(|&s| s == 0) {
        return None;
    }
    let glyphs = src
        .glyphs
        .iter()
        .map(|(&ch, g)| {
            let shift = shifts.get(&script_reference(ch)).copied().unwrap_or(shift);
            let y = i32::from(g.bearing_y).saturating_add(shift).max(0);
            let bearing_y = u16::try_from(y).unwrap_or(u16::MAX);
            (ch, UiGlyph { bearing_y, ..*g })
        })
        .collect();
    Some(UiGlyphFace {
        language: nominal.language,
        size_step: nominal.size_step,
        face: nominal.face,
        extra_scale: nominal.extra_scale,
        cell_height: nominal.cell_height,
        letter_spacing: src.letter_spacing,
        space_gap: src.space_gap,
        atlas_size: src.atlas_size,
        coverage: Arc::clone(&src.coverage),
        glyphs,
    })
}

/// Union-find root.
fn root(group: &[usize], mut i: usize) -> usize {
    while let Some(&up) = group.get(i) {
        if up == i {
            break;
        }
        i = up;
    }
    i
}

/// A source of decompressed archive files. A trait so the tests can supply
/// files without an archive.
trait Files: Send {
    fn read(&self, file_id: u32) -> Result<Arc<[u8]>, UiArtError>;

    /// [`Self::read`] that never waits for the network: `Pending` while the
    /// file is on its way.
    fn poll(&self, file_id: u32) -> Poll<Result<Arc<[u8]>, UiArtError>> {
        Poll::Ready(self.read(file_id))
    }

    /// The file in the file service's (download) form, where a model still
    /// carries its UI impostor chunks; [`Self::read`]'s bytes when the source
    /// has no other form.
    fn read_download_form(&self, file_id: u32) -> Result<Arc<[u8]>, UiArtError> {
        self.read(file_id)
    }
}

/// The retail archive in [`UiArt::open`].
struct StoreFiles(LegacyArchiveSource);

/// Any game-data source's files (Eden's container, then
/// the archive), and the server's (download) form from the archive's stream 0 when
/// an archive is there. Without one there is no other form than the source's
/// own: an `-image` container holds the download form itself;
/// an ingested one holds the head form (assumed), whose item models lack the UI
/// impostor chunks, so their icons fall back as an archive without stream 0
/// does.
struct SourceFiles {
    source: Arc<dyn eden_store::AssetSource>,
    /// `source`, read without waiting for the network ([`Files::poll`]).
    fetches: SoundFiles,
    download: Option<LegacyArchiveSource>,
}

impl Files for SourceFiles {
    fn read(&self, file_id: u32) -> Result<Arc<[u8]>, UiArtError> {
        crate::geometry::fetch(&*self.source, file_id)
            .map_err(|e| UiArtError::Archive(e.to_string()))
    }

    fn poll(&self, file_id: u32) -> Poll<Result<Arc<[u8]>, UiArtError>> {
        let missing = || UiArtError::Archive(format!("there is no file {file_id}"));
        let got = self.fetches.poll(file_id);
        got.map(|bytes| bytes.ok_or_else(missing))
    }

    fn read_download_form(&self, file_id: u32) -> Result<Arc<[u8]>, UiArtError> {
        match &self.download {
            Some(archive) => archive
                .read_download_form(eden_core::AssetId::from_raw(u64::from(file_id)))
                .map(|asset| asset.bytes)
                .map_err(|e| UiArtError::Archive(e.to_string())),
            None => Err(UiArtError::Archive("no archive, no other form".to_owned())),
        }
    }
}

impl Files for StoreFiles {
    fn read(&self, file_id: u32) -> Result<Arc<[u8]>, UiArtError> {
        crate::geometry::fetch(&self.0, file_id).map_err(|e| UiArtError::Archive(e.to_string()))
    }

    fn read_download_form(&self, file_id: u32) -> Result<Arc<[u8]>, UiArtError> {
        self.0
            .read_download_form(eden_core::AssetId::from_raw(u64::from(file_id)))
            .map(|asset| asset.bytes)
            .map_err(|e| UiArtError::Archive(e.to_string()))
    }
}

/// Whether a read may wait for the network.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wait {
    Yes,
    No,
}

/// The answer to a [`Wait::Yes`] read, which is never `Pending`.
fn waited<T>(answer: Poll<Result<T, UiArtError>>) -> Result<T, UiArtError> {
    match answer {
        Poll::Ready(answer) => answer,
        Poll::Pending => Err(UiArtError::Archive("the file is on its way".to_owned())),
    }
}

/// The retail UI's art: an archive handle, the font table, and caches.
pub struct UiArt {
    files: Box<dyn Files>,
    fonts: FontTable,
    images: HashMap<u32, Arc<UiImage>>,
    /// [`crate::texmod_hook::generation`] when `images` was last emptied:
    /// a changed texture-pack list decodes them again.
    mods_generation: u64,
    refused: BTreeSet<u32>,
    /// Item icons by model file and dye; `None`: refused.
    icons: HashMap<(u32, ItemDye), Option<Arc<UiImage>>>,
    /// Model files read and found without an icon of their own.
    iconless: BTreeSet<u32>,
    /// By resolved `(language, step, face)`.
    faces: HashMap<(u32, u32, u32), FaceState>,
    /// The faces chosen above step 0, by requested `(language, step, face)`.
    chosen: HashMap<(u32, i32, u32), Chosen>,
    /// Per language, the authored `(face, step)` records grouped by design.
    designs: HashMap<u32, Vec<Vec<(u32, u32)>>>,
    /// The controlled character's sex, the controlled slot's for a composite
    /// item's icon ([`Self::set_icon_sex`]).
    icon_sex: u8,
    /// The composite data ([`COMPOSITE_DATA_FILE_ID`]): not read yet, then
    /// parsed or refused.
    #[allow(clippy::option_option, reason = "not read / refused / parsed")]
    composite: Option<Option<Arc<CompositeData>>>,
}

/// The UI geometry of composite record `id`: its word 11 if set, else its
/// geometry for `sex`; `0` for no record, a flags word at or below
/// `0x37f_ffff`, or no geometry (no other sex is tried).
#[must_use]
pub fn composite_ui_geometry(data: &CompositeData, id: u32, sex: u8) -> u32 {
    let Some(rec) = data.item(id) else {
        return 0;
    };
    if rec.flags < crate::agent_model::ground_item::COMPOSITE_ITEM_MIN_FLAGS {
        return 0;
    }
    if rec.ground_file_id != 0 {
        return rec.ground_file_id;
    }
    Sex::new(sex).map_or(0, |s| rec.files(s).geometry)
}

/// The font select's text height in pixels for `(language, size_step, face)`:
/// the resolved record's `extents.y` times the over-range scale, truncated. The
/// record is the language's own (language 0's for a language with no rows), so
/// `zh_cn`'s face 3 at step 3 is 30 rows where English's is 24. The system
/// font's extents are 14. No archive is read: the table is the client's
/// ([`FontTable::client`]).
#[must_use]
pub fn text_cell(language: u32, size_step: i32, face: u32) -> f32 {
    static TABLE: std::sync::OnceLock<FontTable> = std::sync::OnceLock::new();
    let selection = TABLE
        .get_or_init(FontTable::client)
        .select(language, size_step, face);
    let y = selection.record().map_or(SYSTEM_EXTENT, |r| {
        u16::try_from(r.extents[1]).unwrap_or(u16::MAX)
    });
    (f32::from(y) * selection.extra_scale()).trunc()
}

/// The system font's extents (`0xe`), what `Select` builds with no record.
const SYSTEM_EXTENT: u16 = 0xe;

/// One resolved record's glyphs as loaded so far: the client's font
/// with its glyph range states.
struct FaceState {
    /// Decoded ranges by [`GLYPH_RANGES`] index.
    decoded: BTreeMap<usize, DecodedRange>,
    /// The rows a stand-in range ([`FontTable::stand_in`]) moves down to sit
    /// in the middle of this record's cell, by index.
    moved: BTreeMap<usize, i32>,
    /// Bit `i`: range `i` was tried, loaded or not (the glyph range's state).
    tried: u16,
    /// Packed faces by `extra_scale` bits, all sharing one coverage buffer.
    /// Emptied when a range loads.
    packed: HashMap<u32, Arc<UiGlyphFace>>,
}

/// The face [`UiArt::face_covering`] chose for a step above 0, the step's
/// own unchanged included: choosing again walks every glyph loaded.
struct Chosen {
    face: Arc<UiGlyphFace>,
    /// The ranges asked for so far, with their references
    /// ([`with_references`]): choosing again keeps them.
    ranges: u16,
    /// Each record looked at, with its [`FaceState::tried`]: the choice
    /// stands while none loads another range.
    seen: Vec<((u32, u32, u32), u16)>,
}

impl std::fmt::Debug for UiArt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiArt")
            .field("fonts", &self.fonts)
            .field("images", &self.images.len())
            .field("refused", &self.refused.len())
            .field("faces", &self.faces.len())
            .finish_non_exhaustive()
    }
}

impl UiArt {
    /// Opens `game_dat`, with the client's font table.
    ///
    /// # Errors
    ///
    /// [`UiArtError::Archive`] if `game_dat` will not open.
    pub fn open(game_dat: &Path) -> Result<Self, UiArtError> {
        let source =
            LegacyArchiveSource::open(game_dat).map_err(|e| UiArtError::Archive(e.to_string()))?;
        Ok(Self::with_parts(
            Box::new(StoreFiles(source)),
            FontTable::client(),
        ))
    }

    /// [`Self::open`] over any game-data source (Eden's
    /// container, then the archive: `crate::setup::profile::game_source`).
    ///
    /// # Errors
    ///
    /// None today; kept for the callers' error paths.
    pub fn open_source(source: Arc<dyn eden_store::AssetSource>) -> Result<Self, UiArtError> {
        Ok(Self::open_parts(source, None))
    }

    /// The art over the game data
    /// (`crate::setup::profile::game_source(root, game_dat)`: the container
    /// first, `game_dat` behind it, either alone), the download form from
    /// `game_dat`'s stream 0 when it is named.
    ///
    /// # Errors
    ///
    /// [`UiArtError::Archive`] when neither the container nor `game_dat` opens.
    pub fn open_game(root: Option<&Path>, game_dat: Option<&Path>) -> Result<Self, UiArtError> {
        let source = crate::setup::profile::game_source(root, game_dat)
            .map_err(|e| UiArtError::Archive(e.to_string()))?;
        Self::open_game_source(source, game_dat)
    }

    /// [`Self::open_game`] over a `game_source` the
    /// caller already holds (it shares it with the forms and strings).
    ///
    /// # Errors
    ///
    /// As [`Self::open_source`].
    pub fn open_game_source(
        source: Arc<dyn eden_store::AssetSource>,
        game_dat: Option<&Path>,
    ) -> Result<Self, UiArtError> {
        let download = game_dat.and_then(|dat| LegacyArchiveSource::open(dat).ok());
        Ok(Self::open_parts(source, download))
    }

    fn open_parts(
        source: Arc<dyn eden_store::AssetSource>,
        download: Option<LegacyArchiveSource>,
    ) -> Self {
        let files = SourceFiles {
            fetches: SoundFiles::open_source(Arc::clone(&source)),
            source,
            download,
        };
        Self::with_parts(Box::new(files), FontTable::client())
    }

    fn with_parts(files: Box<dyn Files>, fonts: FontTable) -> Self {
        Self {
            files,
            fonts,
            images: HashMap::new(),
            mods_generation: crate::texmod_hook::generation(),
            refused: BTreeSet::new(),
            icons: HashMap::new(),
            iconless: BTreeSet::new(),
            faces: HashMap::new(),
            chosen: HashMap::new(),
            designs: HashMap::new(),
            icon_sex: 0,
            composite: None,
        }
    }

    /// The controlled character's sex index (0 without one): which geometry a
    /// composite item's icon is drawn from.
    pub const fn set_icon_sex(&mut self, sex: u8) {
        self.icon_sex = sex;
    }

    /// File `file_id`, waited for or not. An id with [`ITEM_ICON_KEY`]'s bit
    /// is one of Eden's own picture keys, never a file: not asked for.
    fn read(&self, file_id: u32, wait: Wait) -> Poll<Result<Arc<[u8]>, UiArtError>> {
        if file_id & ITEM_ICON_KEY != 0 {
            return Poll::Ready(Err(UiArtError::Texture { file_id }));
        }
        match wait {
            Wait::Yes => Poll::Ready(self.files.read(file_id)),
            Wait::No => self.files.poll(file_id),
        }
    }

    /// The composite data, read and parsed on first use.
    fn composite_data(&mut self, wait: Wait) -> Poll<Option<&CompositeData>> {
        if self.composite.is_none() {
            let parsed = ready!(self.read(COMPOSITE_DATA_FILE_ID, wait))
                .ok()
                .and_then(|bytes| CompositeData::parse(&bytes).ok())
                .map(Arc::new);
            if parsed.is_none() {
                tracing::debug!("composite data refused: composite item icons draw white");
            }
            self.composite = Some(parsed);
        }
        Poll::Ready(self.composite.as_ref().and_then(|c| c.as_deref()))
    }

    /// ATEX (existing decoder) or DDS (`eden_assets::texture::dds`), level 0,
    /// straight RGBA8. Cached, refusals included.
    ///
    /// # Errors
    ///
    /// [`UiArtError::Archive`] if the file will not read;
    /// [`UiArtError::Texture`] if it is not a texture or will not decode (the
    /// reason is logged at `debug`).
    pub fn image(&mut self, file_id: u32) -> Result<Arc<UiImage>, UiArtError> {
        waited(self.image_with(file_id, Wait::Yes))
    }

    /// [`Self::image`] for a window's frame: `Pending` while the file is on
    /// its way (module docs).
    ///
    /// # Errors
    ///
    /// As [`Self::image`].
    pub fn poll_image(&mut self, file_id: u32) -> Poll<Result<Arc<UiImage>, UiArtError>> {
        self.image_with(file_id, Wait::No)
    }

    fn image_with(&mut self, file_id: u32, wait: Wait) -> Poll<Result<Arc<UiImage>, UiArtError>> {
        let generation = crate::texmod_hook::generation();
        if self.mods_generation != generation {
            self.mods_generation = generation;
            self.images.clear();
        }
        if let Some(image) = self.images.get(&file_id) {
            return Poll::Ready(Ok(Arc::clone(image)));
        }
        if self.refused.contains(&file_id) {
            return Poll::Ready(Err(UiArtError::Texture { file_id }));
        }
        let bytes = match ready!(self.read(file_id, wait)) {
            Ok(bytes) => bytes,
            Err(error) => return Poll::Ready(Err(error)),
        };
        Poll::Ready(match decode_texture(&bytes) {
            Ok((width, height, rgba)) => {
                let image = Arc::new(UiImage {
                    file_id,
                    width,
                    height,
                    rgba: rgba.into(),
                });
                self.images.insert(file_id, Arc::clone(&image));
                Ok(image)
            }
            Err(reason) => {
                tracing::debug!(file_id, %reason, "UI texture refused");
                self.refused.insert(file_id);
                Err(UiArtError::Texture { file_id })
            }
        })
    }

    /// An item's UI icon: the icon textures on the item's model file — the
    /// `0xFA3` chunk (a local archive's head stream, the runtime form, no
    /// longer carries it, so the download form is read for it), `{1, _, 1,
    /// offset}` then the image from `offset` (ATEX or DDS), and its mask the
    /// `0xFAA` chunk; without them the fallbacks [`ICON_FALLBACK`] /
    /// [`ICON_FALLBACK_MASK`]. Then with the item's dye ([`ItemDye`]): with a
    /// mask and a colour that is not the identity, a copy is colour-shifted,
    /// takes the mask's alpha (blit op 4), and is blended over the image (op 3)
    /// in a 64 × 64 texture. The image's `file_id` is [`ITEM_ICON_KEY`]` |
    /// model_file`. Cached by model and dye, refusals included.
    ///
    /// A composite item (`dye.flags & 0x4`) names a composite record, not a
    /// file: its geometry is looked up first ([`composite_ui_geometry`], the
    /// sex [`Self::set_icon_sex`]'s), and a record with no geometry draws a
    /// white icon.
    ///
    /// # Errors
    ///
    /// [`UiArtError::Archive`] if the file will not read;
    /// [`UiArtError::Texture`] if neither it nor the fallback decodes.
    pub fn item_icon(&mut self, model_file: u32, dye: ItemDye) -> Result<Arc<UiImage>, UiArtError> {
        waited(self.item_icon_with(model_file, dye, Wait::Yes))
    }

    /// [`Self::item_icon`] for a window's frame: `Pending` while a file it
    /// needs is on its way (module docs).
    ///
    /// # Errors
    ///
    /// As [`Self::item_icon`].
    pub fn poll_item_icon(
        &mut self,
        model_file: u32,
        dye: ItemDye,
    ) -> Poll<Result<Arc<UiImage>, UiArtError>> {
        self.item_icon_with(model_file, dye, Wait::No)
    }

    fn item_icon_with(
        &mut self,
        model_file: u32,
        dye: ItemDye,
        wait: Wait,
    ) -> Poll<Result<Arc<UiImage>, UiArtError>> {
        let model_file = if dye.flags & crate::agent_model::dress::ITEM_FLAG_COMPOSITE == 0 {
            model_file
        } else {
            let sex = self.icon_sex;
            let geometry = ready!(self.composite_data(wait))
                .map_or(0, |data| composite_ui_geometry(data, model_file, sex));
            if geometry == 0 {
                return Poll::Ready(Ok(Arc::new(UiImage {
                    file_id: ITEM_ICON_KEY,
                    width: 1,
                    height: 1,
                    rgba: vec![u8::MAX; 4].into(),
                })));
            }
            geometry
        };
        let key = (model_file, dye);
        match self.icons.get(&key) {
            Some(Some(image)) => return Poll::Ready(Ok(Arc::clone(image))),
            Some(None) => {
                return Poll::Ready(Err(UiArtError::Texture {
                    file_id: model_file,
                }));
            }
            None => {}
        }
        let found = if self.iconless.contains(&model_file) {
            None
        } else {
            let bytes = match ready!(self.read(model_file, wait)) {
                Ok(bytes) => bytes,
                Err(error) => return Poll::Ready(Err(error)),
            };
            // A local archive's head stream is the runtime form, which has lost
            // the impostor chunks; the download form keeps them.
            impostor_textures(&bytes).or_else(|| {
                let download = self.files.read_download_form(model_file).ok()?;
                impostor_textures(&download)
            })
        };
        let (image, mask) = if let Some(pair) = found {
            pair
        } else {
            self.iconless.insert(model_file);
            // Both asked for at once: each may be on its way.
            let image = self.image_with(ICON_FALLBACK, wait);
            let mask = self.image_with(ICON_FALLBACK_MASK, wait);
            let load = |i: Result<Arc<UiImage>, _>| i.ok().map(|i| decoded(&i));
            (ready!(image.map(load)), ready!(mask.map(load)))
        };
        let out = image.map(|image| match (mask, dye.shift()) {
            (Some(mask), Some(shift)) => dye_icon(&image, &mask, shift),
            _ => image,
        });
        let out = out.map(|(width, height, rgba)| {
            Arc::new(UiImage {
                file_id: ITEM_ICON_KEY | (model_file & !ITEM_ICON_KEY),
                width,
                height,
                rgba: rgba.into(),
            })
        });
        if out.is_none() {
            tracing::debug!(model_file, "item icon refused");
        }
        self.icons.insert(key, out.clone());
        Poll::Ready(out.ok_or(UiArtError::Texture {
            file_id: model_file,
        }))
    }

    /// `FontTable::select(language, size_step, face)` with the western
    /// ranges `[0, 1, 2, 4]` loaded, packed with `FontAtlas::build`
    /// (padding 1). Cached by the resolved key. Holds every range loaded so
    /// far by [`Self::face_covering`], and nothing else.
    ///
    /// # Errors
    ///
    /// [`UiArtError::NoFace`] when the request resolves to the system font;
    /// [`UiArtError::CellHeight`] for a cell height past `u16`;
    /// [`UiArtError::Texture`] if the atlas will not pack. A range file that
    /// will not read or decode is not an error: its glyphs are absent.
    pub fn face(
        &mut self,
        language: u32,
        size_step: i32,
        face: u32,
    ) -> Result<Arc<UiGlyphFace>, UiArtError> {
        self.face_covering(language, size_step, face, &[])
    }

    /// [`Self::face`], after loading every range the resolved record names
    /// that holds one of `chars` and was not tried yet: as the client loads a
    /// range on a miss. Each range is tried once; a range the record does not
    /// name comes from the record of the nearest cell height that does
    /// ([`FontTable::stand_in`]: the client draws a blank advance), so a script
    /// drops out of no size.
    ///
    /// Above step 0, within the authored steps, the face is **proportional**
    /// (Eden's, not the client's): its glyphs are the bitmap of the same
    /// design whose cap height is nearest step 0's scaled by the step's
    /// size factor, placed so the cap sits where step 0 puts it in the cell.
    /// A script whose letters that bitmap has too tall for the line takes the
    /// next nearest by itself: loading one never changes the size of another.
    /// The cell height stays the step's own. See `Self::proportional`.
    ///
    /// # Errors
    ///
    /// As [`Self::face`].
    pub fn face_covering(
        &mut self,
        language: u32,
        size_step: i32,
        face: u32,
        chars: &[char],
    ) -> Result<Arc<UiGlyphFace>, UiArtError> {
        if size_step < 0 {
            // Below step 0 (Small) no authored bitmap is small enough, so step 0's
            // face draws at the step's factor (text = Normal's x factor).
            let ranges = ranges_of(chars);
            return self.record_face_scaled(language, size_step, face, ranges, SMALL_TEXT_SCALE);
        }
        let key = (language, size_step, face);
        let ranges = ranges_of(chars);
        if let Some(kept) = self.chosen.get(&key)
            && ranges & !kept.ranges == 0
            && kept.seen.iter().all(|&(k, tried)| self.tried(k) == tried)
        {
            return Ok(Arc::clone(&kept.face));
        }
        let nominal = self.record_face(language, size_step, face, ranges)?;
        if size_step <= 0
            || nominal.size_step == 0
            || nominal.extra_scale.to_bits() != 1.0f32.to_bits()
        {
            return Ok(nominal);
        }
        let before = self.chosen.get(&key).map_or(0, |kept| kept.ranges);
        let ranges = with_references(ranges | before);
        let nominal = self.record_face(language, size_step, face, ranges)?;
        let mut seen = vec![record_key(&nominal)];
        let face = self
            .proportional(language, &nominal, ranges, &mut seen)
            .unwrap_or(nominal);
        let chosen = Chosen {
            face: Arc::clone(&face),
            ranges,
            seen: seen.into_iter().map(|k| (k, self.tried(k))).collect(),
        };
        self.chosen.insert(key, chosen);
        Ok(face)
    }

    /// The ranges the record `key` tried so far.
    fn tried(&self, key: (u32, u32, u32)) -> u16 {
        self.faces.get(&key).map_or(0, |state| state.tried)
    }

    /// `nominal` (an authored step above 0) with step 0's look scaled by
    /// the step's size factor (face 0's cell at the step over its cell at
    /// step 0, the chrome factor's ratio): of every bitmap of the same
    /// design ([`Self::design_of`]), the one whose `H` is nearest step 0's
    /// `H` times the factor, drawn 1:1 so it stays sharp, its glyphs moved
    /// so their cap middle sits at step 0's fraction of `nominal`'s cell.
    /// A bitmap whose placed `H` overruns the cell ([`fits_cell`]) gives way
    /// to the next nearest. The letters alone decide: another script of
    /// `ranges` whose reference glyph overruns it there takes the next that
    /// holds it, or `nominal`'s own as authored ([`Self::mixed`]).
    /// `None` when that is `nominal` unchanged, no `H` fits, or a glyph is
    /// missing. The records it depends on are added to `seen`.
    fn proportional(
        &mut self,
        language: u32,
        nominal: &Arc<UiGlyphFace>,
        ranges: u16,
        seen: &mut Vec<(u32, u32, u32)>,
    ) -> Option<Arc<UiGlyphFace>> {
        let heights = self.face_heights(language);
        let step = usize::try_from(nominal.size_step).ok()?;
        let ratio = f32::from(*heights.per_step.get(step)?) / f32::from(heights.base.max(1));
        // With `ranges`: a script is placed by its own glyph at step 0.
        let base = self.record_face(language, 0, nominal.face, ranges).ok()?;
        seen.push(record_key(&base));
        let target = cap_of(&base)?.1 * ratio;
        let mut candidates = Vec::new();
        for (face, step) in self.design_of(language, nominal.face) {
            let Ok(step_i) = i32::try_from(step) else {
                continue;
            };
            if let Some((_, cap)) = self
                .record_face(language, step_i, face, 0)
                .ok()
                .and_then(|f| cap_of(&f))
            {
                candidates.push(((face, step), cap));
            }
        }
        let own = (nominal.face, nominal.size_step);
        let ranked = ranked_caps(target, (own, cap_of(nominal)?.1), &candidates);
        let mut first_fit = |art: &mut Self, from: &[(u32, u32)], script, ranges| {
            from.iter().position(|&(face, step)| {
                let Ok(step) = i32::try_from(step) else {
                    return false;
                };
                let Ok(src) = art.record_face(language, step, face, ranges) else {
                    return false;
                };
                seen.push(record_key(&src));
                fits_cell(&base, nominal, &src, script)
            })
        };
        let letters = first_fit(self, &ranked, 'H', 0)?;
        let ranked = ranked.get(letters..)?;
        let mut apart = Vec::new();
        for script in OTHER_SCRIPTS {
            let ranges = ranges_of_script(ranges, script);
            if ranges == 0 {
                continue;
            }
            match first_fit(self, ranked, script, ranges) {
                Some(0) => {}
                other => apart.push((ranges, other.and_then(|i| ranked.get(i)).copied())),
            }
        }
        let &(face, step) = ranked.first()?;
        let src = self
            .record_face(language, i32::try_from(step).ok()?, face, 0)
            .ok()?;
        let placed = placed_like(&base, nominal, &src);
        if apart.is_empty() {
            return placed.map(Arc::new);
        }
        let taken = apart.iter().fold(0, |bits, &(ranges, _)| bits | ranges);
        let western = WESTERN_RANGES
            .iter()
            .fold(0, |bits, &i| bits | range_bit(i));
        let mut parts = vec![(
            (western | ranges) & !taken,
            record_key(&src),
            placed.map_or(src, Arc::new),
        )];
        for (ranges, from) in apart {
            let part = match from {
                Some((face, step)) => {
                    let step = i32::try_from(step).ok()?;
                    let src = self.record_face(language, step, face, 0).ok()?;
                    let placed = placed_like(&base, nominal, &src).map(Arc::new);
                    (ranges, record_key(&src), placed.unwrap_or(src))
                }
                None => (ranges, record_key(nominal), Arc::clone(nominal)),
            };
            parts.push(part);
        }
        self.mixed(nominal, &parts).map(Arc::new)
    }

    /// One face in `nominal`'s cell from several records: of each part
    /// `(ranges, record, placed face)` the glyphs of its ranges as they stand
    /// in the placed face, packed into an atlas of their own. The first part
    /// gives the spacing. `None` when the atlas will not pack.
    fn mixed(&self, nominal: &UiGlyphFace, parts: &[MixedPart]) -> Option<UiGlyphFace> {
        let mut decoded = Vec::new();
        let mut glyphs = BTreeMap::new();
        for (ranges, record, placed) in parts {
            for (&i, range) in &self.faces.get(record)?.decoded {
                if ranges & range_bit(i) == 0 {
                    continue;
                }
                decoded.push(range);
                for (ch, _) in range.iter() {
                    if let Some(&glyph) = placed.glyphs.get(&ch) {
                        glyphs.insert(ch, glyph);
                    }
                }
            }
        }
        let atlas = packed_atlas(&decoded, nominal.cell_height)
            .inspect_err(|reason| tracing::debug!(%reason, "mixed glyph atlas refused"))
            .ok()?;
        for (&ch, glyph) in &mut glyphs {
            glyph.atlas = ui_glyph(atlas.glyph(ch)?).atlas;
        }
        let (_, _, letters) = parts.first()?;
        Some(UiGlyphFace {
            language: nominal.language,
            size_step: nominal.size_step,
            face: nominal.face,
            extra_scale: nominal.extra_scale,
            cell_height: nominal.cell_height,
            letter_spacing: letters.letter_spacing,
            space_gap: letters.space_gap,
            atlas_size: [u32::from(atlas.width()), u32::from(atlas.height())],
            coverage: atlas.pixels().into(),
            glyphs,
        })
    }

    /// The authored `(face, step)` records of `face`'s design in `language`:
    /// two faces are one design when a record of one has [`DESIGN_PROBE`]
    /// glyphs bitmap-identical to a record of the other, joined transitively
    /// (face 3 is face 0 one step up, face 4 two). Worked out once per
    /// language.
    fn design_of(&mut self, language: u32, face: u32) -> Vec<(u32, u32)> {
        if !self.designs.contains_key(&language) {
            let mut records: Vec<((u32, u32), Arc<UiGlyphFace>)> = Vec::new();
            for f in 0..MAX_FACES {
                for step in 0..MAX_STEPS {
                    let FontSelection::Face { record, .. } = self.fonts.select(language, step, f)
                    else {
                        continue;
                    };
                    if record.face != f || i64::from(record.size_step) != i64::from(step) {
                        continue;
                    }
                    if let Ok(got) = self.record_face(language, step, f, 0) {
                        records.push(((f, record.size_step), got));
                    }
                }
            }
            // Union-find over face indices.
            let mut group: Vec<usize> = (0..MAX_FACES as usize).collect();
            for (i, (a, fa)) in records.iter().enumerate() {
                for (b, fb) in records.iter().skip(i.saturating_add(1)) {
                    if a.0 != b.0 && same_design(fa, fb) {
                        let ra = root(&group, a.0 as usize);
                        let rb = root(&group, b.0 as usize);
                        if let Some(slot) = group.get_mut(rb) {
                            *slot = ra;
                        }
                    }
                }
            }
            let mut by_root: BTreeMap<usize, Vec<(u32, u32)>> = BTreeMap::new();
            for (key, _) in &records {
                by_root
                    .entry(root(&group, key.0 as usize))
                    .or_default()
                    .push(*key);
            }
            self.designs
                .insert(language, by_root.into_values().collect());
        }
        self.designs
            .get(&language)
            .and_then(|groups| groups.iter().find(|g| g.iter().any(|&(f, _)| f == face)))
            .cloned()
            .unwrap_or_default()
    }

    /// The record's own face: [`Self::face_covering`] without the
    /// proportional step, `ranges` ([`ranges_of`]) loaded.
    fn record_face(
        &mut self,
        language: u32,
        size_step: i32,
        face: u32,
        ranges: u16,
    ) -> Result<Arc<UiGlyphFace>, UiArtError> {
        self.record_face_scaled(language, size_step, face, ranges, 1.0)
    }

    /// [`Self::record_face`] with its extra scale times `scale`.
    fn record_face_scaled(
        &mut self,
        language: u32,
        size_step: i32,
        face: u32,
        ranges: u16,
        scale: f32,
    ) -> Result<Arc<UiGlyphFace>, UiArtError> {
        let FontSelection::Face {
            record,
            extra_scale,
        } = self.fonts.select(language, size_step, face)
        else {
            return Err(UiArtError::NoFace {
                language,
                size_step,
                face,
            });
        };
        let key = (record.language, record.size_step, record.face);
        let files = &*self.files;
        let state = self.faces.entry(key).or_insert_with(|| {
            let mut state = FaceState {
                decoded: BTreeMap::new(),
                moved: BTreeMap::new(),
                tried: 0,
                packed: HashMap::new(),
            };
            state.load(files, &self.fonts, &record, &WESTERN_RANGES);
            state
        });
        let wanted = ranges & !state.tried;
        let missing: Vec<usize> = (0..RANGE_COUNT)
            .filter(|&i| wanted & range_bit(i) != 0)
            .collect();
        if !missing.is_empty() {
            state.load(files, &self.fonts, &record, &missing);
            state.packed.clear();
        }
        state.face(&record, extra_scale * scale)
    }

    /// Face 0's `extents.y` at every authored step of `language` (language 0's
    /// if it has none, as `Select` falls back), and language 0 step 0's.
    ///
    /// Empty `per_step` and a zero `base` only for a table with no language-0
    /// face 0, which retail's is not.
    pub fn face_heights(&self, language: u32) -> FaceHeights {
        let height = |record: &FontRecord| u16::try_from(record.extents[1]).unwrap_or(u16::MAX);
        let mut per_step = Vec::new();
        for step in 0..MAX_STEPS {
            let FontSelection::Face { record, .. } = self.fonts.select(language, step, 0) else {
                break;
            };
            // Past the last step `select` clamps; face 0 walks down to nothing.
            if i64::from(record.size_step) != i64::from(step) || record.face != 0 {
                break;
            }
            per_step.push(height(&record));
        }
        let base = match self.fonts.select(0, 0, 0) {
            FontSelection::Face { record, .. } if record.face == 0 && record.size_step == 0 => {
                height(&record)
            }
            _ => 0,
        };
        FaceHeights { per_step, base }
    }
}

/// The [`UiArt::faces`] key of the record `face` was packed from.
fn record_key(face: &UiGlyphFace) -> (u32, u32, u32) {
    (face.language, face.size_step, face.face)
}

/// The ranges that hold one of `chars`, as [`range_bit`]s.
fn ranges_of(chars: &[char]) -> u16 {
    GLYPH_RANGES
        .iter()
        .enumerate()
        .filter(|(_, range)| chars.iter().any(|&c| range.contains(c)))
        .fold(0, |bits, (i, _)| bits | range_bit(i))
}

/// Bit `index` of a [`FaceState::tried`] mask (`RANGE_COUNT` < 16).
fn range_bit(index: usize) -> u16 {
    u32::try_from(index)
        .ok()
        .and_then(|i| 1_u16.checked_shl(i))
        .unwrap_or(0)
}

impl FaceState {
    /// Loads the range of each of `indices`, from the file the record names, else its
    /// stand-in's. A file that will not read or decode is tried and left absent; the
    /// reason goes to `debug`, never glyph bytes.
    fn load(
        &mut self,
        files: &dyn Files,
        fonts: &FontTable,
        record: &FontRecord,
        indices: &[usize],
    ) {
        let cell = record.extents[1];
        for &index in indices {
            self.tried |= range_bit(index);
            let own = record.files.get(index).copied().flatten();
            let found = own
                .map(|file_id| (file_id, cell))
                .or_else(|| fonts.stand_in(record, index));
            let (Some((file_id, height)), Some(&range)) = (found, GLYPH_RANGES.get(index)) else {
                continue;
            };
            let rows = i64::from(cell).saturating_sub(i64::from(height));
            if let Some(rows) = i32::try_from(rows).ok().filter(|&rows| rows != 0) {
                self.moved.insert(index, rows.div_euclid(2));
            }
            let decoded = files.read(file_id).and_then(|bytes| {
                DecodedRange::decode(&bytes, range).map_err(|reason| {
                    tracing::debug!(file_id, %reason, "glyph range refused");
                    UiArtError::Texture { file_id }
                })
            });
            match decoded {
                Ok(range) => {
                    self.decoded.insert(index, range);
                }
                Err(error) => tracing::debug!(file_id, %error, "glyph range absent"),
            }
        }
    }

    /// The loaded ranges packed at `extra_scale`, sharing one coverage buffer
    /// across scales.
    fn face(
        &mut self,
        record: &FontRecord,
        extra_scale: f32,
    ) -> Result<Arc<UiGlyphFace>, UiArtError> {
        let bits = extra_scale.to_bits();
        if let Some(found) = self.packed.get(&bits) {
            return Ok(Arc::clone(found));
        }
        let built = match self.packed.values().next() {
            Some(sibling) => UiGlyphFace {
                extra_scale,
                ..(**sibling).clone()
            },
            None => self.pack(record, extra_scale)?,
        };
        let built = Arc::new(built);
        self.packed.insert(bits, Arc::clone(&built));
        Ok(built)
    }

    fn pack(&self, record: &FontRecord, extra_scale: f32) -> Result<UiGlyphFace, UiArtError> {
        let FontRecord {
            language,
            size_step,
            face,
            extents,
            files,
        } = *record;
        // Every client height fits (the font table test).
        let cell_height = u16::try_from(extents[1]).map_err(|_| UiArtError::CellHeight)?;
        let refs: Vec<&DecodedRange> = self.decoded.values().collect();
        let refused = |reason: &dyn std::fmt::Display| {
            tracing::debug!(%reason, "glyph atlas refused");
            UiArtError::Texture {
                file_id: self
                    .decoded
                    .keys()
                    .next()
                    .and_then(|&i| files.get(i).copied().flatten())
                    .unwrap_or(0),
            }
        };
        let atlas = packed_atlas(&refs, cell_height).map_err(|reason| refused(&reason))?;

        let glyphs = atlas
            .chars()
            .filter_map(|ch| {
                let mut glyph = ui_glyph(atlas.glyph(ch)?);
                let mut moved = self.moved.iter();
                if let Some((_, &rows)) =
                    moved.find(|&(&i, _)| GLYPH_RANGES.get(i).is_some_and(|r| r.contains(ch)))
                {
                    let y = i32::from(glyph.bearing_y).saturating_add(rows).max(0);
                    glyph.bearing_y = u16::try_from(y).unwrap_or(u16::MAX);
                }
                Some((ch, glyph))
            })
            .collect();
        Ok(UiGlyphFace {
            language,
            size_step,
            face,
            extra_scale,
            cell_height,
            letter_spacing: letter_spacing(cell_height),
            space_gap: space_gap(cell_height),
            atlas_size: [u32::from(atlas.width()), u32::from(atlas.height())],
            coverage: atlas.pixels().into(),
            glyphs,
        })
    }
}

/// `ranges` in one atlas for a cell of `cell_height` rows. A CJK face
/// outgrows the default width's height ceiling: start square by area, and
/// widen on `TooTall`.
fn packed_atlas(ranges: &[&DecodedRange], cell_height: u16) -> Result<FontAtlas, AtlasError> {
    let mut width = atlas_width(ranges);
    loop {
        let options = AtlasOptions {
            width,
            cell_height: Some(cell_height),
            ..AtlasOptions::default()
        };
        match FontAtlas::build(ranges, options) {
            Err(AtlasError::TooTall { .. }) if width < MAX_ATLAS_SIDE => {
                width = width.saturating_mul(2).min(MAX_ATLAS_SIDE);
            }
            built => return built,
        }
    }
}

/// The smallest power-of-two width, at least the default, whose square holds
/// every glyph with its padding.
fn atlas_width(ranges: &[&DecodedRange]) -> u16 {
    let area: u64 = ranges
        .iter()
        .flat_map(|r| r.iter())
        .map(|(_, g)| {
            u64::from(g.width.saturating_add(1))
                .saturating_mul(u64::from(g.height.saturating_add(1)))
        })
        .fold(0, u64::saturating_add);
    let mut width = AtlasOptions::default().width;
    while width < MAX_ATLAS_SIDE && u64::from(width).saturating_mul(u64::from(width)) < area {
        width = width.saturating_mul(2).min(MAX_ATLAS_SIDE);
    }
    width
}

/// `GlyphMetrics` to `UiGlyph`, every field named: the UV rectangle is
/// dropped on purpose (the drawing side computes its own from `atlas`).
fn ui_glyph(metrics: &GlyphMetrics) -> UiGlyph {
    let GlyphMetrics {
        rect,
        uv: _,
        bearing_y,
        advance,
        kern,
    } = *metrics;
    let AtlasRect {
        x,
        y,
        width,
        height,
    } = rect;
    let KernProfile {
        left,
        width: kern_width,
        kerned,
    } = kern;
    UiGlyph {
        atlas: [x, y, width, height],
        bearing_y,
        advance,
        kern_left: left,
        kern_width,
        kerned,
    }
}

/// Why a file did not decode as a texture. Logged, never shown.
#[derive(Debug, thiserror::Error)]
enum DecodeError {
    #[error("not a texture container (leading bytes {0:02x?})")]
    NotTexture([u8; 4]),
    #[error(transparent)]
    Atex(#[from] AtexError),
    #[error(transparent)]
    Dds(#[from] DdsError),
    #[error(transparent)]
    Rgba(#[from] RgbaError),
    #[error("level 0 of {0}x{1} does not fit in memory")]
    Size(u32, u32),
}

/// Level 0 of an `ATEX`/`ATTX` or `DDS ` file as straight `R8G8B8A8`.
/// The bit that keys an item icon apart from a plain texture's file id
/// (file ids are `& 0x7fff_ffff`).
pub const ITEM_ICON_KEY: u32 = 0x8000_0000;

/// A model file's UI impostor image chunk.
const IMPOSTOR_CHUNK: u32 = 0xfa3;
/// Its mask chunk.
const IMPOSTOR_MASK_CHUNK: u32 = 0xfaa;
/// The chunk's header: `{1, _, 1, offset}` (words 0 and 2 are checked, and `16
/// <= offset <= size`).
const IMPOSTOR_HEADER: usize = 16;
/// Words 0 and 2's value.
const IMPOSTOR_VERSION: u32 = 1;
/// The image when the model has none.
pub const ICON_FALLBACK: u32 = 54_560;
/// Its mask.
pub const ICON_FALLBACK_MASK: u32 = 54_561;
/// The dyed icon's side.
const DYED_ICON_SIDE: u32 = 64;
/// The mode flag: the colour word is dye indices (else a packed shift).
pub(crate) const ITEM_DYE_MODE: u32 = 0x2000_0000;

/// An item's inputs to its UI texture: `ItemData`'s flags, its colour word and
/// material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemDye {
    /// `ItemData.flags`.
    pub flags: u32,
    /// The colour word.
    pub color: u16,
    /// The material id.
    pub material: u8,
}

impl ItemDye {
    /// The shift, or `None` for the identity colour
    /// (`0` in dye mode, `0xE038` packed).
    #[must_use]
    pub fn shift(self) -> Option<ColorShift> {
        if self.flags & ITEM_DYE_MODE != 0 {
            if self.color == 0 {
                return None;
            }
            dye_color_shift(self.color, self.material)
        } else if self.color == ITEM_COLOR_IDENTITY {
            None
        } else {
            Some(unpack_shift(self.color))
        }
    }
}

/// A decoded image: width, height, straight RGBA8.
type Decoded = (u32, u32, Vec<u8>);

/// `img`'s pixels as a [`Decoded`].
fn decoded(img: &UiImage) -> Decoded {
    (img.width, img.height, img.rgba.to_vec())
}

/// `model`'s impostor image and mask, or `None` without an image chunk (the
/// fallbacks apply).
fn impostor_textures(model: &[u8]) -> Option<(Option<Decoded>, Option<Decoded>)> {
    let chunks = eden_assets::map::MapChunks::parse(model).ok()?;
    let chunk = |id: u32| chunks.iter().find(|c| c.id.raw() == id).map(|c| c.bytes);
    let image = chunk(IMPOSTOR_CHUNK)?;
    let load = |payload: &[u8]| {
        let bytes = impostor_payload(payload).unwrap_or(payload);
        decode_texture(bytes).ok()
    };
    Some((load(image), chunk(IMPOSTOR_MASK_CHUNK).and_then(load)))
}

/// One texel of a `bw`-wide RGBA8 buffer.
fn texel(buf: &[u8], bw: u32, x: u32, y: u32) -> Option<[u8; 4]> {
    let i = usize::try_from(y.checked_mul(bw)?.checked_add(x)?.checked_mul(4)?).ok()?;
    buf.get(i..i.checked_add(4)?)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
}

/// The icon's dye: a shifted copy takes the mask's alpha (op 4) and is blended
/// over the image (op 3) in a 64 × 64 texture the image was copied into (op 0).
fn dye_icon(image: &Decoded, mask: &Decoded, shift: ColorShift) -> Decoded {
    let matrix = shift.matrix().to_fixed();
    let (w, h, rgba) = image;
    let mut work = rgba.clone();
    for px in work.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = *px;
        let [a2, r2, g2, b2] = matrix
            .adjust_argb8888(u32::from_be_bytes([alpha, red, green, blue]))
            .to_be_bytes();
        *px = [r2, g2, b2, a2];
    }
    let (mw, mh, mrgba) = mask;
    let side = DYED_ICON_SIDE;
    let mut out = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let mut dst = [0u8; 4];
            if x < *w && y < *h {
                if let Some(src) = texel(rgba, *w, x, y) {
                    dst = apply(BlitOp::COPY, src, dst);
                }
                if let Some(mut dyed) = texel(&work, *w, x, y) {
                    if x < *mw
                        && y < *mh
                        && let Some(m) = texel(mrgba, *mw, x, y)
                    {
                        dyed = apply(BlitOp::COPY_ALPHA, m, dyed);
                    }
                    dst = apply(BlitOp::BLEND_RGB_KEEP_DEST_ALPHA, dyed, dst);
                }
            }
            out.extend_from_slice(&dst);
        }
    }
    (side, side, out)
}

/// The image bytes of an impostor chunk's payload, if it is well-formed.
fn impostor_payload(payload: &[u8]) -> Option<&[u8]> {
    let word = |i: usize| {
        let at = i.checked_mul(4)?;
        payload
            .get(at..at.checked_add(4)?)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map(u32::from_le_bytes)
    };
    if payload.len() < IMPOSTOR_HEADER
        || word(0)? != IMPOSTOR_VERSION
        || word(2)? != IMPOSTOR_VERSION
    {
        return None;
    }
    let offset = usize::try_from(word(3)?).ok()?;
    if offset < IMPOSTOR_HEADER {
        return None;
    }
    payload.get(offset..)
}

/// [`decode_stored`], or the enabled texture packs' replacement for the
/// record at the record's own size (the UI measures art in its texels).
///
/// **A `DXTL` original's replacement is folded like the original**
/// (`rgb·a`, opaque: [`crate::texmod_hook::as_expanded`]), because the
/// client's UI multiplies the device texel's colour by its alpha and takes
/// no alpha from it, at both of its `DXTL` draw paths:
///
/// - art flagged `DXTL` (`0x100000`): the stage is `rgb·a`, alpha the model
///   colour's (the hover overlays, the compass sphere 143017 at op 14);
/// - the skill image's material: `rgb·a`, then the frame over it, alpha the
///   model colour's (the empty-skill icon 265559).
///
/// So the Minimalus pack reads as its author drew it: 143017 is
/// white at alpha 128, which folds to mid grey, neutral under op 14 (the
/// sphere's gloss is gone); 265559 is fully transparent, which folds to
/// black (an empty slot is a black square).
fn decode_texture(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), DecodeError> {
    let (width, height, rgba) = decode_stored(bytes)?;
    let swapped = crate::texmod_hook::swap_device(bytes).and_then(|(mut image, format)| {
        if let Some(format) = format {
            crate::texmod_hook::as_expanded(format, &mut image);
        }
        crate::texmod_hook::level0_at(image, width, height)
    });
    Ok((width, height, swapped.unwrap_or(rgba)))
}

fn decode_stored(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), DecodeError> {
    let mut magic = [0u8; 4];
    if let Some(head) = bytes.get(..4) {
        magic.copy_from_slice(head);
    }
    match &magic {
        b"ATEX" | b"ATTX" => {
            let image = AtexImage::parse(bytes, DEFAULT_DIMENSION_CAP)?;
            let desc = image.desc();
            let (width, height) = desc.level_dimensions(0);
            let len = usize::try_from(desc.level_bytes(0))
                .map_err(|_| DecodeError::Size(width, height))?;
            let mut blocks = vec![0u8; len];
            image.decode_level_into(0, &mut blocks)?;
            let mut rgba =
                vec![0u8; rgba8_len(width, height).ok_or(DecodeError::Size(width, height))?];
            expand_into(image.format(), width, height, &blocks, &mut rgba)?;
            Ok((width, height, rgba))
        }
        b"DDS " => {
            let image = DdsImage::parse(bytes)?;
            let (width, height) = (image.width, image.height);
            let mut rgba =
                vec![0u8; rgba8_len(width, height).ok_or(DecodeError::Size(width, height))?];
            image.decode_level0_into(&mut rgba)?;
            Ok((width, height, rgba))
        }
        _ => Err(DecodeError::NotTexture(magic)),
    }
}

// ---- the markup bridge ------------------------------------------------------

pub use eden_text::markup::Break;

/// Stands in for a slot while the whole template is parsed, so a slot takes
/// the style open at its position: `eden_text::markup::SLOT_MARKER` (U+FFFF,
/// a noncharacter), which `parse_template` turns into one span per slot.
const SLOT_PLACEHOLDER: u16 = eden_text::markup::SLOT_MARKER;

/// An **authored** template: constructible only from `'static` units or from
/// a localised text-table template ([`Template::from_table`], whose input only
/// the string service can mint). Never from wire or player data:
/// runtime values are slots, filled by `eden-ui` as literal runs.
#[derive(Clone, PartialEq, Eq)]
pub struct Template {
    pieces: Vec<TemplatePiece>,
}

#[derive(Clone, PartialEq, Eq)]
enum TemplatePiece {
    Authored(&'static [u16]),
    Table(crate::ui_strings::TableText),
    Slot(u8),
}

impl Template {
    /// A template of one authored piece.
    pub fn from_static(units: &'static [u16]) -> Self {
        Self {
            pieces: vec![TemplatePiece::Authored(units)],
        }
    }

    /// A localised text-table template, markup honoured.
    /// [`crate::ui_strings::TableText`] is sealed: only the string
    /// service mints one, from an `eden-locale` table lookup, so no runtime
    /// text reaches the markup parser this way.
    pub fn from_table(text: crate::ui_strings::TableText) -> Self {
        Self {
            pieces: vec![TemplatePiece::Table(text)],
        }
    }

    /// Appends parameter slot `slot`.
    #[must_use]
    pub fn with_slot(mut self, slot: u8) -> Self {
        self.pieces.push(TemplatePiece::Slot(slot));
        self
    }

    /// Appends another localised text-table piece: the string service splits a
    /// table string at its `%strN%` slots. Sealed as
    /// [`Template::from_table`] is: only `ui_strings` mints a `TableText`.
    #[must_use]
    pub(crate) fn then_table(mut self, text: crate::ui_strings::TableText) -> Self {
        self.pieces.push(TemplatePiece::Table(text));
        self
    }

    /// Appends more authored units. Tags may span pieces: the template is
    /// parsed whole.
    #[must_use]
    pub fn then(mut self, units: &'static [u16]) -> Self {
        self.pieces.push(TemplatePiece::Authored(units));
        self
    }
}

impl std::fmt::Debug for Template {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Template { .. }")
    }
}

/// A template as styled runs and parameter slots.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct RichText {
    /// The runs, in order.
    pub runs: Vec<TextRun>,
    /// `<a>` colours, indexed by [`RunStyle::anchor`].
    pub anchors: Vec<AnchorStyle>,
}

impl std::fmt::Debug for RichText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RichText { .. }")
    }
}

/// One run: authored code points or a parameter slot, with its style.
#[derive(Clone, PartialEq, Eq)]
pub struct TextRun {
    /// What the run draws.
    pub content: RunContent,
    /// The markup style active over it.
    pub style: RunStyle,
    /// A `<br>`, `<brx>` or `<p>` before it.
    pub break_before: Break,
    /// `<indent>`/`<li>` depth.
    pub indent: u8,
    /// The first run of an `<li>`.
    pub bullet: bool,
}

impl std::fmt::Debug for TextRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TextRun { .. }")
    }
}

/// What a run draws.
#[derive(Clone, PartialEq, Eq)]
pub enum RunContent {
    /// Authored code points. Empty for a run that only carries a break or a
    /// bullet.
    Text(Vec<char>),
    /// Parameter slot `n`, filled by `eden-ui` and drawn literally.
    Slot(u8),
}

impl std::fmt::Debug for RunContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(_) => f.write_str("Text(..)"),
            Self::Slot(n) => f.debug_tuple("Slot").field(n).finish(),
        }
    }
}

/// A run's markup style (`eden_text::markup::SpanStyle`, colours converted).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct RunStyle {
    /// Innermost `<c=>` as straight RGBA; alpha 0 means fall back to the
    /// style's colour (an alpha-less `0xRRGGBB`); a bare `<c>` is opaque white.
    pub colour: Option<[u8; 4]>,
    /// `BOLD` `0x001` | `STRIKE` `0x080` | `UNDERLINE` `0x100`.
    pub flags: u32,
    /// Innermost `<font=N>`: a text-style row, never a size.
    pub font_slot: Option<u32>,
    /// Index into [`RichText::anchors`].
    pub anchor: Option<u16>,
}

/// An `<a>`'s colours, resolved by the parser (defaults and derived hover
/// included), and its numeric id. Its `text=` stays here and is not exposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorStyle {
    /// Idle colour, straight RGBA.
    pub colour: [u8; 4],
    /// Hovered colour, straight RGBA.
    pub hover: [u8; 4],
    /// The anonymous `=` value as an unsigned number (`<a=1>` → 1), the id
    /// an anchor is looked up by (decimal, or hex after `0x`); `None` when
    /// absent or not a number.
    pub id: Option<u32>,
    /// The anchor child's text effects, which replace the run's:
    /// [`ANCHOR_EFFECTS`] until the host sets its own.
    pub effects: u32,
}

/// A markup text's anchor effects at create: `0x100`, underline.
pub const ANCHOR_EFFECTS: u32 = eden_text::markup::UNDERLINE;

impl RichText {
    /// One authored run built at runtime ("Salvage 12 items"), default
    /// style, **not** parsed.
    pub fn from_text(s: &str) -> Self {
        Self {
            runs: vec![TextRun {
                content: RunContent::Text(s.chars().collect()),
                style: RunStyle::default(),
                break_before: Break::None,
                indent: 0,
                bullet: false,
            }],
            anchors: Vec::new(),
        }
    }

    /// One authored run, default style, **not** parsed.
    pub fn plain(s: &'static str) -> Self {
        Self::from_text(s)
    }
}

/// Parses `template` with `eden_text::markup::parse_template` and converts it.
/// The whole template is parsed as one string, with a marker unit where each
/// slot sits, so a slot carries the style open at its position and a tag may
/// open in one piece and close in another. A slot inside a tag gives the tag
/// no value and is not drawn. `<img>` is dropped: the client draws none. Never
/// logs, never errors.
pub fn rich_text(template: &Template) -> RichText {
    rich_text_with(template, &eden_text::markup::Palette::CLIENT)
}

/// [`rich_text`] with `palette`'s `@Name` colours (the
/// string service's, GWToolbox's `chat_token_colors`).
pub fn rich_text_with(template: &Template, palette: &eden_text::markup::Palette) -> RichText {
    let mut units = Vec::new();
    let mut slots = BTreeMap::new(); // by position in `units`
    for piece in &template.pieces {
        match piece {
            TemplatePiece::Authored(authored) => units.extend_from_slice(authored),
            TemplatePiece::Table(table) => units.extend_from_slice(table.units()),
            TemplatePiece::Slot(slot) => {
                slots.insert(units.len(), *slot);
                units.push(SLOT_PLACEHOLDER);
            }
        }
    }
    let parsed = eden_text::markup::parse_template_with(&units, palette);
    let runs = parsed.markup.spans.iter().enumerate().map(|(i, span)| {
        // A marker unit in authored text is a character.
        let slot = slots
            .get(&span.units.start)
            .filter(|_| parsed.slots.binary_search(&i).is_ok());
        TextRun {
            content: slot.map_or_else(
                || RunContent::Text(decode(units.get(span.units.clone()).unwrap_or_default())),
                |&slot| RunContent::Slot(slot),
            ),
            style: run_style(span.style),
            break_before: span.break_before,
            indent: span.indent,
            bullet: span.bullet,
        }
    });
    RichText {
        runs: runs.collect(),
        anchors: anchor_styles(&parsed.markup.anchors, &units),
    }
}

fn anchor_styles(anchors: &[eden_text::markup::AnchorSpec], units: &[u16]) -> Vec<AnchorStyle> {
    anchors
        .iter()
        .map(|a| AnchorStyle {
            colour: straight(a.colour),
            hover: straight(a.hover),
            id: a
                .target
                .clone()
                .and_then(|r| units.get(r))
                .and_then(anchor_id),
            effects: ANCHOR_EFFECTS,
        })
        .collect()
}

/// An `<a=…>` value read as a number: `0x` + hex digits, or decimal digits. The
/// whole value must be the number here; the client's colour (`#`) and
/// style-name forms are not ids.
fn anchor_id(units: &[u16]) -> Option<u32> {
    let s = String::from_utf16(units).ok()?;
    match s.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

fn run_style(style: eden_text::markup::SpanStyle) -> RunStyle {
    let eden_text::markup::SpanStyle {
        colour,
        flags,
        font_slot,
        anchor,
    } = style;
    RunStyle {
        colour: colour.map(straight),
        flags,
        font_slot,
        anchor,
    }
}

/// `0xAARRGGBB` to straight `[r, g, b, a]`.
fn straight(argb: u32) -> [u8; 4] {
    let [b, g, r, a] = argb.to_le_bytes();
    [r, g, b, a]
}

fn decode(units: &[u16]) -> Vec<char> {
    char::decode_utf16(units.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

#[cfg(test)]
mod tests;
