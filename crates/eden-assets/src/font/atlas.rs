//! Decoded glyphs packed into one coverage image, with per-code-point metrics.
//!
//! Renderer-neutral by construction: the output is a byte buffer, integer
//! pixel rectangles and normalized UV rectangles. The consumer uploads the
//! image as an R8 (or `FontAtlas::to_rgba8_premultiplied`) texture and
//! draws one textured quad per [`GlyphQuad`].
//!
//! **No text layout here, and nothing takes a string.** This crate names
//! `tracing`; text (a character name among it) must reach only a
//! glyph-drawing crate. Lookup is one `char` at a time; the placement loop
//! lives in `eden-ui`.
//!
//! Metrics follow the client: a glyph's bitmap sits
//! at row `lead` from the cell top, and at the column the client's pen
//! (the kern pen) chooses. **That column is not "previous x + previous
//! width".** Latin letters kern by a 4-band [`KernProfile`], carried here per
//! code point. The pen that consumes it is line layout and lives in `eden-ui`.

use std::collections::BTreeMap;

use super::codec::{DecodedRange, Glyph};
use super::kern::{KernProfile, space_gap};

/// The largest atlas side [`FontAtlas::build`] accepts, in pixels.
///
/// Bounds the one allocation the atlas makes at `8192² = 64 MiB`. A whole CJK
/// face at the smallest size (~21k glyphs of ~13×12) fits in 2048×2048.
pub const MAX_ATLAS_SIDE: u16 = 8192;

/// How [`FontAtlas::build`] packs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct AtlasOptions {
    /// Atlas width in pixels, `1..=MAX_ATLAS_SIDE`. Height grows to fit.
    pub width: u16,
    /// Clear pixels around every glyph, so bilinear sampling never bleeds a
    /// neighbour in.
    pub padding: u16,
    /// Refuse to grow taller than this, `1..=MAX_ATLAS_SIDE`.
    pub max_height: u16,
    /// The font's cell height — the font table's `extents.y`, which
    /// the kern bands, the line height and the space gap derive from. `None`
    /// takes the tallest `lead + height` packed, which matches `extents.y` for
    /// some steps and not others (face 0 step 3: 19 vs 22).
    pub cell_height: Option<u16>,
}

impl Default for AtlasOptions {
    fn default() -> Self {
        Self {
            width: 1024,
            padding: 1,
            max_height: MAX_ATLAS_SIDE,
            cell_height: None,
        }
    }
}

/// A rectangle in atlas pixels.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct AtlasRect {
    /// Left column.
    pub x: u16,
    /// Top row.
    pub y: u16,
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
}

/// A rectangle in normalized texture coordinates, top-left origin.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct UvRect {
    /// Left.
    pub u0: f32,
    /// Top.
    pub v0: f32,
    /// Right.
    pub u1: f32,
    /// Bottom.
    pub v1: f32,
}

/// Everything needed to place one code point.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GlyphMetrics {
    /// Where the bitmap is in the atlas; its size is the glyph's size.
    pub rect: AtlasRect,
    /// `rect` in normalized coordinates.
    pub uv: UvRect,
    /// Rows from the cell top to the bitmap's top — the record's `lead`.
    pub bearing_y: u16,
    /// The bitmap width. It is the pen's advance only for a glyph with a blank
    /// [`KernProfile`] (every non-letter); letters are placed by `kern`.
    pub advance: u16,
    /// The client's kern profile for this code point at the atlas's cell
    /// height.
    pub kern: KernProfile,
}

/// One glyph as a quad relative to the pen at the cell top, in screen pixels
/// after [`Self::extra_scale`], plus the atlas region to sample.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GlyphQuad {
    /// Atlas region (unscaled; the texture is not resampled).
    pub uv: UvRect,
    /// Left edge from the pen. Always `0.0`: the format has no horizontal
    /// bearing.
    pub x: f32,
    /// Top edge from the cell top: `lead * extra_scale`.
    pub y: f32,
    /// Drawn width: `width * extra_scale`.
    pub width: f32,
    /// Drawn height: `height * extra_scale`.
    pub height: f32,
    /// `width * extra_scale`, which is the pen's advance only for a glyph with
    /// a blank kern profile; see [`GlyphMetrics::advance`].
    pub advance: f32,
    /// The magnification already folded into the fields above — `1.0` within
    /// the authored sizes, `1 + 0.15 × overflow` past them.
    pub extra_scale: f32,
}

/// Why an atlas could not be built.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, thiserror::Error)]
pub enum AtlasError {
    /// A side is zero or above [`MAX_ATLAS_SIDE`].
    #[error("atlas options width={width} max_height={max_height} are outside 1..={MAX_ATLAS_SIDE}")]
    InvalidOptions {
        /// Requested width.
        width: u16,
        /// Requested height ceiling.
        max_height: u16,
    },
    /// One glyph plus its padding is wider than the atlas.
    #[error("glyph U+{:04X} is {width} px wide, too wide for a {atlas_width}-px atlas", u32::from(*ch))]
    GlyphTooWide {
        /// The code point.
        ch: char,
        /// Its width.
        width: u16,
        /// The atlas width.
        atlas_width: u16,
    },
    /// The packed glyphs need more rows than `max_height`.
    #[error("packed glyphs need {needed} rows, above the {max_height}-row ceiling")]
    TooTall {
        /// Rows needed.
        needed: u32,
        /// The ceiling.
        max_height: u16,
    },
}

/// Glyphs of one face and size in one R8 coverage image, keyed by code point.
#[derive(Clone, PartialEq, Debug)]
pub struct FontAtlas {
    width: u16,
    height: u16,
    pixels: Vec<u8>,
    metrics: BTreeMap<char, GlyphMetrics>,
    cell_height: u16,
    space_advance: u16,
}

impl FontAtlas {
    /// Packs every glyph of `ranges` (one face, one size) into a new atlas.
    ///
    /// A code point present in two ranges takes the first. Packing is a
    /// deterministic shelf pack, tallest glyphs first.
    ///
    /// # Errors
    ///
    /// [`AtlasError`] for bad options, a glyph wider than the atlas, or a
    /// result taller than `options.max_height`.
    pub fn build(ranges: &[&DecodedRange], options: AtlasOptions) -> Result<Self, AtlasError> {
        let AtlasOptions {
            width,
            padding,
            max_height,
            cell_height,
        } = options;
        let valid = 1..=MAX_ATLAS_SIDE;
        if !valid.contains(&width) || !valid.contains(&max_height) {
            return Err(AtlasError::InvalidOptions { width, max_height });
        }

        let mut unique: BTreeMap<char, &Glyph> = BTreeMap::new();
        for range in ranges {
            for (ch, glyph) in range.iter() {
                unique.entry(ch).or_insert(glyph);
            }
        }
        let mut order: Vec<(char, &Glyph)> = unique.into_iter().collect();
        order.sort_by(|(a_ch, a), (b_ch, b)| {
            (b.height, b.width, *a_ch).cmp(&(a.height, a.width, *b_ch))
        });

        let placed = shelf_pack(&order, width, padding)?;
        let needed = placed.height;
        if needed > u32::from(max_height) {
            return Err(AtlasError::TooTall { needed, max_height });
        }
        // `needed <= max_height <= MAX_ATLAS_SIDE`, so every coordinate fits.
        let height =
            u16::try_from(needed).map_err(|_| AtlasError::TooTall { needed, max_height })?;

        let cell_height = cell_height.unwrap_or_else(|| {
            order
                .iter()
                .map(|(_, g)| g.lead.saturating_add(g.height))
                .max()
                .unwrap_or(0)
        });
        let mut pixels = vec![0u8; usize::from(width).saturating_mul(usize::from(height))];
        let mut metrics = BTreeMap::new();
        for (&(ch, glyph), &(x, y)) in order.iter().zip(&placed.positions) {
            let rect = AtlasRect {
                x,
                y,
                width: glyph.width,
                height: glyph.height,
            };
            blit(&mut pixels, width, rect, glyph);
            metrics.insert(
                ch,
                GlyphMetrics {
                    rect,
                    uv: uv_rect(rect, width, height),
                    bearing_y: glyph.lead,
                    advance: glyph.width,
                    kern: KernProfile::for_glyph(ch, glyph, cell_height),
                },
            );
        }

        Ok(Self {
            width,
            height,
            pixels,
            metrics,
            cell_height,
            space_advance: space_gap(cell_height),
        })
    }

    /// Atlas width in pixels.
    pub const fn width(&self) -> u16 {
        self.width
    }

    /// Atlas height in pixels.
    pub const fn height(&self) -> u16 {
        self.height
    }

    /// `width * height` coverage bytes, row-major, top row first.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Unscaled metrics for `ch`, if the atlas holds it. See [`Self::scaled`]
    /// for the magnified quad.
    pub fn glyph(&self, ch: char) -> Option<&GlyphMetrics> {
        self.metrics.get(&ch)
    }

    /// Every code point the atlas holds, in order.
    pub fn chars(&self) -> impl Iterator<Item = char> + '_ {
        self.metrics.keys().copied()
    }

    /// The cell height — [`AtlasOptions::cell_height`], else the tallest
    /// `lead + height` packed. It is also the client's line height
    /// (the text measure returns `extents.y`).
    pub const fn cell_height(&self) -> u16 {
        self.cell_height
    }

    /// The gap U+0020 — and any code point the font lacks — puts after the
    /// rightmost ink so far: [`space_gap`] of the cell height,
    /// `⌈cell_height / 4⌉`.
    pub const fn space_advance(&self) -> u16 {
        self.space_advance
    }

    /// Overrides [`Self::space_advance`].
    pub const fn set_space_advance(&mut self, pixels: u16) {
        self.space_advance = pixels;
    }

    /// This atlas drawn at `extra_scale` — the factor
    /// [`FontSelection::extra_scale`](super::FontSelection::extra_scale)
    /// returns (`1.0` within the authored sizes).
    pub const fn scaled(&self, extra_scale: f32) -> ScaledFont<'_> {
        ScaledFont {
            atlas: self,
            extra_scale,
        }
    }
}

/// A [`FontAtlas`] with the client's geometric magnification applied to every
/// metric. The atlas pixels are not resampled: the renderer
/// draws each [`GlyphQuad`] at its scaled size and samples the unscaled UVs.
#[derive(Clone, Copy, Debug)]
pub struct ScaledFont<'a> {
    atlas: &'a FontAtlas,
    extra_scale: f32,
}

impl ScaledFont<'_> {
    /// The unscaled atlas.
    pub const fn atlas(&self) -> &FontAtlas {
        self.atlas
    }

    /// The magnification applied.
    pub const fn extra_scale(&self) -> f32 {
        self.extra_scale
    }

    /// The quad for `ch`, pen-relative and scaled, if the atlas holds it.
    pub fn glyph(&self, ch: char) -> Option<GlyphQuad> {
        let m = self.atlas.glyph(ch)?;
        let s = self.extra_scale;
        Some(GlyphQuad {
            uv: m.uv,
            x: 0.0,
            y: f32::from(m.bearing_y) * s,
            width: f32::from(m.rect.width) * s,
            height: f32::from(m.rect.height) * s,
            advance: f32::from(m.advance) * s,
            extra_scale: s,
        })
    }

    /// [`FontAtlas::cell_height`], scaled.
    pub fn cell_height(&self) -> f32 {
        f32::from(self.atlas.cell_height) * self.extra_scale
    }

    /// [`FontAtlas::space_advance`], scaled.
    pub fn space_advance(&self) -> f32 {
        f32::from(self.atlas.space_advance) * self.extra_scale
    }
}

/// Positions from [`shelf_pack`], in input order, and the rows they use.
struct Packed {
    positions: Vec<(u16, u16)>,
    height: u32,
}

/// Left-to-right shelves, a new shelf when the next glyph would not fit.
fn shelf_pack(order: &[(char, &Glyph)], width: u16, padding: u16) -> Result<Packed, AtlasError> {
    let (width32, pad) = (u32::from(width), u32::from(padding));
    let mut positions = Vec::with_capacity(order.len());
    let (mut x, mut y, mut shelf) = (pad, pad, 0u32);
    for &(ch, glyph) in order {
        let (w, h) = (u32::from(glyph.width), u32::from(glyph.height));
        if w.saturating_add(pad.saturating_mul(2)) > width32 {
            return Err(AtlasError::GlyphTooWide {
                ch,
                width: glyph.width,
                atlas_width: width,
            });
        }
        if x.saturating_add(w).saturating_add(pad) > width32 {
            y = y.saturating_add(shelf).saturating_add(pad);
            x = pad;
            shelf = 0;
        }
        // Positions above `u16::MAX` are refused below as `TooTall`, since
        // `max_height <= MAX_ATLAS_SIDE`; saturate here rather than wrap.
        let px = u16::try_from(x).unwrap_or(u16::MAX);
        let py = u16::try_from(y).unwrap_or(u16::MAX);
        positions.push((px, py));
        x = x.saturating_add(w).saturating_add(pad);
        shelf = shelf.max(h);
    }
    let height = if order.is_empty() {
        1
    } else {
        y.saturating_add(shelf).saturating_add(pad)
    };
    Ok(Packed { positions, height })
}

/// Copies `glyph`'s coverage into the atlas at `rect`.
fn blit(pixels: &mut [u8], atlas_width: u16, rect: AtlasRect, glyph: &Glyph) {
    let row_len = usize::from(glyph.width);
    for (row, src) in glyph.coverage.chunks_exact(row_len.max(1)).enumerate() {
        let start = usize::from(rect.y)
            .saturating_add(row)
            .saturating_mul(usize::from(atlas_width))
            .saturating_add(usize::from(rect.x));
        let end = start.saturating_add(src.len());
        if let Some(dst) = pixels.get_mut(start..end) {
            dst.copy_from_slice(src);
        }
    }
}

/// `rect` normalized by the atlas size.
fn uv_rect(rect: AtlasRect, width: u16, height: u16) -> UvRect {
    let (w, h) = (f32::from(width), f32::from(height));
    UvRect {
        u0: f32::from(rect.x) / w,
        v0: f32::from(rect.y) / h,
        u1: f32::from(rect.x.saturating_add(rect.width)) / w,
        v1: f32::from(rect.y.saturating_add(rect.height)) / h,
    }
}
