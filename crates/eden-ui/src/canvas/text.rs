//! The draw context's draw text on the CPU canvas, through `epaint`'s glyph
//! atlas.
//!
//! A glyph is an alpha blit from the atlas texels `uv_rect.min..max` to
//! `row.pos + glyph.pos + uv_rect.offset`, scaled by the canvas's device
//! factor, in the text colour; no mesh and no GPU (vendored `epaint-0.37.0`).
//!
//! **Glyph placement is the client's, not `epaint`'s**. The client draws with GDI
//! `ExtTextOutA`, which puts each glyph at an integer pen position and
//! moves the pen by an integer advance. `epaint` instead renders each glyph
//! at one of four sub-pixel bins (`TextOptions::subpixel_binning`, default on,
//! `glyph_atlas.rs` `SubpixelBin`): identical letters then get different
//! bitmaps (`i` at 15 px is 2 or 3 px wide by bin), which reads as uneven
//! widths on a CPU blit. So binning is off (one bitmap per glyph), the row
//! starts on a whole device pixel (`epaint`'s own tessellator rounds a galley's
//! position to pixels the same way), and the pen advances by each glyph's
//! shaped advance rounded to a whole pixel, as GDI's are.
//!
//! **The face**: the client asks GDI for
//! `"MS Shell Dlg"`, which Windows maps through
//! `FontSubstitutes` (Microsoft Sans Serif on a normal install). `eden-ui`
//! has no OS access, so the caller resolves that face's file and hands its
//! bytes to [`TextPainter::with_faces`]; it draws first and `epaint`'s
//! embedded defaults (Ubuntu-Light, then Hack) stay after it for missing
//! glyphs. Without a face (other platforms, no file)
//! the defaults alone draw.
//!
//! Sizes above 20 px take a second face, the one GDI picks for the client's
//! NULL face name (the caller passes Arial, assumed), else the dialog face.
//!
//! **Coverage is the rasteriser's own**: `epaint`'s default atlas transfer is its
//! dark-mode one, `alpha = 2c - c²` (about `c^0.5`), which thickens every
//! stem's edge pixels; the launcher draws dark text on a light pattern, so
//! the atlas takes the raw coverage (`FontColorTransferFunction::Off`, its
//! light-mode default).
//!
//! **Divergences from the client, all OURS:** bold
//! without a bold file is the regular face drawn twice, 1 device pixel
//! apart (GDI's own synthetic bold looks alike); a line wider than its rect
//! is clipped to it.

use std::sync::Arc;

use egui::epaint::text::{
    FontData, FontDefinitions, FontFamily, FontId, Fonts, Galley, LayoutJob, TextOptions,
};
use egui::epaint::{Color32, ColorImage, FontColorTransferFunction};

use super::{Argb, Canvas, Rect, text_flags};

/// The text's four sizes in logical pixels
/// (`{-15, -18, -22, -36}`).
pub const SIZES: [f32; 4] = [15.0, 18.0, 22.0, 36.0];

/// The size the text flag set selects.
pub fn size_of(flags: u32) -> f32 {
    let i = if flags & text_flags::SIZE3 != 0 {
        3
    } else if flags & text_flags::SIZE2 != 0 {
        2
    } else {
        usize::from(flags & text_flags::SIZE1 != 0)
    };
    SIZES.get(i).copied().unwrap_or(15.0)
}

/// A system face's font files, read by the caller (module docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemFace {
    /// The regular weight.
    pub regular: Vec<u8>,
    /// The bold weight, when the face has its own file.
    pub bold: Option<Vec<u8>>,
}

/// The font names `TextPainter` installs the faces under, each its own
/// family with `epaint`'s defaults after it.
const DIALOG: &str = "eden-dialog";
const DIALOG_BOLD: &str = "eden-dialog-bold";
const LARGE: &str = "eden-large";
const LARGE_BOLD: &str = "eden-large-bold";

/// The largest `|h|` the client's fonts name `"MS Shell Dlg"` for; above
/// it the face is NULL.
const DIALOG_MAX_PX: f32 = 20.0;

/// Whether `bytes` starts like a TrueType / OpenType file whose table
/// directory fits (`epaint` panics on a font it cannot parse, so nothing
/// else reaches it). Minimum: the 12-byte header; no allocation.
pub fn looks_like_font(bytes: &[u8]) -> bool {
    let Some(&[a, b, c, d, hi, lo]) = bytes.get(..6) else {
        return false;
    };
    let tables = usize::from(u16::from_be_bytes([hi, lo]));
    matches!(&[a, b, c, d], [0, 1, 0, 0] | b"OTTO" | b"true")
        && tables > 0
        && bytes.len() >= tables.saturating_mul(16).saturating_add(12)
}

/// Lays text out with `epaint` and blits its glyphs into a [`Canvas`].
pub struct TextPainter {
    fonts: Fonts,
    /// The face families installed (the names above).
    installed: Vec<&'static str>,
}

impl std::fmt::Debug for TextPainter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextPainter").finish_non_exhaustive()
    }
}

impl Default for TextPainter {
    fn default() -> Self {
        Self::new()
    }
}

impl TextPainter {
    /// `epaint`'s default fonts (expensive: make one and reuse it).
    pub fn new() -> Self {
        Self::with_definitions(FontDefinitions::default(), Vec::new())
    }

    /// The dialog face (sizes up to 20 px) first, `epaint`'s default fonts
    /// after it (module docs).
    pub fn with_face(face: SystemFace) -> Self {
        Self::with_faces(face, None)
    }

    /// The dialog face for sizes up to 20 px and `large` above them (the
    /// client's NULL face), each with `epaint`'s default fonts after it. A
    /// file that does not look like a font is left out; a size whose face
    /// is missing takes the dialog face, then the defaults.
    pub fn with_faces(dialog: SystemFace, large: Option<SystemFace>) -> Self {
        let mut defs = FontDefinitions::default();
        let fallback = defs
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        let mut installed = Vec::new();
        let files = [
            (DIALOG, Some(dialog.regular)),
            (DIALOG_BOLD, dialog.bold),
            (LARGE, large.as_ref().map(|f| f.regular.clone())),
            (LARGE_BOLD, large.and_then(|f| f.bold)),
        ];
        for (name, bytes) in files {
            let Some(bytes) = bytes.filter(|b| looks_like_font(b)) else {
                continue;
            };
            defs.font_data
                .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
            let mut chain = vec![name.to_owned()];
            chain.extend(fallback.iter().cloned());
            defs.families.insert(FontFamily::Name(name.into()), chain);
            installed.push(name);
        }
        Self::with_definitions(defs, installed)
    }

    fn with_definitions(definitions: FontDefinitions, installed: Vec<&'static str>) -> Self {
        Self {
            fonts: Fonts::new(
                TextOptions {
                    subpixel_binning: false,
                    color_transfer_function: FontColorTransferFunction::Off,
                    ..TextOptions::default()
                },
                definitions,
            ),
            installed,
        }
    }

    /// The family `flags` draw in, and whether it is a real bold face
    /// (else bold is the double draw).
    fn family(&self, flags: u32) -> (FontFamily, bool) {
        let bold = flags & text_flags::BOLD != 0;
        let order: &[(&str, bool)] = if size_of(flags) > DIALOG_MAX_PX {
            &[
                (LARGE_BOLD, true),
                (LARGE, false),
                (DIALOG_BOLD, true),
                (DIALOG, false),
            ]
        } else {
            &[(DIALOG_BOLD, true), (DIALOG, false)]
        };
        order
            .iter()
            .find(|(name, is_bold)| (bold || !is_bold) && self.installed.contains(name))
            .map_or((FontFamily::Proportional, false), |&(name, is_bold)| {
                (FontFamily::Name(name.into()), is_bold)
            })
    }

    fn layout(&mut self, scale: f32, flags: u32, text: &str, wrap: Option<f32>) -> Galley {
        let font = FontId::new(size_of(flags), self.family(flags).0);
        let job = LayoutJob::simple(
            text.to_owned(),
            font,
            Color32::WHITE,
            wrap.unwrap_or(f32::INFINITY),
        );
        self.fonts.layout_uncached(scale, Arc::new(job))
    }

    /// The logical `(width, height)` `text` takes with `flags`, wrapped to
    /// `wrap` logical pixels when given.
    pub fn measure(&mut self, flags: u32, text: &str, wrap: Option<u32>) -> (u32, u32) {
        let galley = self.layout(1.0, flags, text, wrap.map(to_f32));
        let width = galley
            .rows
            .iter()
            .map(|row| advances(row, 1.0).iter().sum::<u32>())
            .max()
            .unwrap_or(0);
        (width, to_u32(galley.rect.height().ceil()))
    }

    /// Draws `text` into `rect` with the text `flags` (centre, right,
    /// v-centre, bottom, wrap, bold, underline, size).
    #[allow(
        clippy::many_single_char_names,
        reason = "the rect's and glyph's coordinates"
    )]
    pub fn draw(&mut self, canvas: &mut Canvas, colour: Argb, rect: Rect, flags: u32, text: &str) {
        if text.is_empty() {
            return;
        }
        let scale = canvas.scale();
        let wrap = (flags & text_flags::WRAP != 0).then(|| to_f32(rect.width()));
        let galley = self.layout(scale, flags, text, wrap);
        let atlas = self.fonts.texture_atlas().image();
        let (x0, y0, w, h) = canvas.device_rect(rect);
        let total_h = galley.rect.height() * scale;
        let top = if flags & text_flags::VCENTRE != 0 {
            to_f32(y0) + (to_f32(h) - total_h) / 2.0
        } else if flags & text_flags::BOTTOM != 0 {
            to_f32(y0) + to_f32(h) - total_h
        } else {
            to_f32(y0)
        }
        .round();
        let clip = (x0, y0, x0.saturating_add(w), y0.saturating_add(h));
        let passes: &[u32] = if flags & text_flags::BOLD != 0 && !self.family(flags).1 {
            &[0, 1]
        } else {
            &[0]
        };
        for row in &galley.rows {
            let steps = advances(row, scale);
            let row_w = to_f32(steps.iter().sum::<u32>());
            let left = if flags & text_flags::CENTRE != 0 {
                to_f32(x0) + (to_f32(w) - row_w) / 2.0
            } else if flags & text_flags::RIGHT != 0 {
                to_f32(x0) + to_f32(w) - row_w
            } else {
                to_f32(x0)
            }
            .round();
            let mut baseline = top;
            let mut pen = left + (row.pos.x + row.glyphs.first().map_or(0.0, |g| g.pos.x)) * scale;
            for (glyph, step) in row.glyphs.iter().zip(&steps) {
                baseline = top + (row.pos.y + glyph.pos.y) * scale;
                let uv = glyph.uv_rect;
                let gx = pen.round() + (uv.offset.x * scale).round();
                pen += to_f32(*step);
                if uv.is_nothing() {
                    continue;
                }
                let gy = top + ((row.pos.y + glyph.pos.y + uv.offset.y) * scale).round();
                for &dx in passes {
                    blit(
                        canvas,
                        atlas,
                        uv.min,
                        uv.max,
                        gx + to_f32(dx),
                        gy,
                        colour,
                        clip,
                    );
                }
            }
            if flags & text_flags::UNDERLINE != 0 && !row.glyphs.is_empty() {
                let y = to_u32((baseline + scale).round());
                let l = to_u32(left.round().max(to_f32(x0)));
                let r = to_u32((left + row_w).round().min(to_f32(x0.saturating_add(w))));
                if y >= clip.1 && y < clip.3 {
                    for x in l..r {
                        canvas.blend_px(x, y, colour);
                    }
                }
            }
        }
    }
}

/// Each glyph's advance in `row` at `scale`, rounded to a whole device
/// pixel (GDI's integer advances; module docs).
fn advances(row: &egui::epaint::text::PlacedRow, scale: f32) -> Vec<u32> {
    row.glyphs
        .iter()
        .map(|g| to_u32((g.advance_width * scale).round()))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn blit(
    canvas: &mut Canvas,
    atlas: &ColorImage,
    min: [u16; 2],
    max: [u16; 2],
    gx: f32,
    gy: f32,
    colour: Argb,
    clip: (u32, u32, u32, u32),
) {
    let [aw, _] = atlas.resolution();
    for v in min[1]..max[1] {
        for u in min[0]..max[0] {
            let i = usize::from(v)
                .saturating_mul(aw)
                .saturating_add(usize::from(u));
            let Some(texel) = atlas.pixels().get(i) else {
                continue;
            };
            let coverage = texel.a();
            if coverage == 0 {
                continue;
            }
            let x = gx + f32::from(u.saturating_sub(min[0]));
            let y = gy + f32::from(v.saturating_sub(min[1]));
            if x < 0.0 || y < 0.0 {
                continue;
            }
            let (x, y) = (to_u32(x), to_u32(y));
            if x < clip.0 || x >= clip.2 || y < clip.1 || y >= clip.3 {
                continue;
            }
            canvas.blend_px(x, y, colour.with_coverage(coverage));
        }
    }
}

fn to_f32(v: u32) -> f32 {
    f32::from(u16::try_from(v).unwrap_or(u16::MAX))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn to_u32(v: f32) -> u32 {
    if v.is_finite() && v > 0.0 {
        v as u32
    } else {
        0
    }
}
