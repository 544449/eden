//! The glyph codec: the nibble stream, the two variable-length readers, one
//! glyph record, and a whole range file.
//!
//! Eden decodes each record once, at load, into a row-major coverage bitmap,
//! because the atlas wants pixels.

use eden_core::Cursor;

/// The 16-entry coverage ramp a 4-bit level indexes.
///
/// Gamma-shaped, so glyphs are antialiased at 4 bits.
pub const COVERAGE_RAMP: [u8; 16] = [
    0, 102, 121, 141, 151, 165, 175, 189, 198, 206, 214, 222, 231, 239, 247, 255,
];

/// The most pixels one nibble of span data can produce.
///
/// A run's first nibble `n` yields `n + 1 <= 16`; each `0xf` continuation adds
/// at most 15 more; a mode-1 level nibble yields one pixel or opens a run. So
/// `remaining_nibbles * 16` bounds any record's remaining pixel budget, and a
/// header claiming more is refused before its bitmap is allocated.
const MAX_PIXELS_PER_NIBBLE: usize = 16;

/// How one glyph record encodes its spans — the `mode` nibble.
///
/// It must be one of these three.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum GlyphMode {
    /// `0`: two-level runs, alternating, starting transparent.
    RunsFromClear,
    /// `1`: each span carries a 4-bit level; only levels 0 and 15 are runs.
    PerSpanLevel,
    /// `0xf`: two-level runs, alternating, starting opaque.
    RunsFromOpaque,
}

impl GlyphMode {
    /// The mode for a raw nibble, or `None` for any other.
    pub const fn from_nibble(nibble: u8) -> Option<Self> {
        match nibble {
            0 => Some(Self::RunsFromClear),
            1 => Some(Self::PerSpanLevel),
            0xf => Some(Self::RunsFromOpaque),
            _ => None,
        }
    }

    /// The raw nibble this mode is stored as.
    pub const fn nibble(self) -> u8 {
        match self {
            Self::RunsFromClear => 0,
            Self::PerSpanLevel => 1,
            Self::RunsFromOpaque => 0xf,
        }
    }
}

/// One decoded glyph: its placement in the cell and its coverage bitmap.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Glyph {
    /// The glyph's top row within the cell — the **vertical bearing**. Rows run
    /// `lead .. lead + height`.
    pub lead: u16,
    /// Columns in the bitmap, `1..=2048`. There is no horizontal bearing:
    /// columns run `0 .. width` from the pen.
    pub width: u16,
    /// Rows in the bitmap, `1..=2048`.
    pub height: u16,
    /// How the record encoded its spans. Kept for counting, not needed to draw.
    pub mode: GlyphMode,
    /// `width * height` coverage bytes, row-major, top row first, already
    /// mapped through [`COVERAGE_RAMP`].
    pub coverage: Vec<u8>,
}

impl Glyph {
    /// The coverage at `(x, y)` in the glyph's own bitmap, if in bounds.
    pub fn coverage_at(&self, x: u16, y: u16) -> Option<u8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = usize::from(y)
            .checked_mul(usize::from(self.width))?
            .checked_add(usize::from(x))?;
        self.coverage.get(at).copied()
    }
}

/// Why a glyph record or a range file was refused.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, thiserror::Error)]
pub enum FontError {
    /// The record ran out of bytes before it was complete.
    #[error("glyph record at byte {offset} is truncated in its {part}")]
    Truncated {
        /// Byte offset of the record's start.
        offset: usize,
        /// Which part was being read: `"header"` or `"spans"`.
        part: &'static str,
    },
    /// The `mode` nibble is not `0`, `1` or `0xf`.
    #[error("glyph record at byte {offset} has mode {mode:#x}; only 0, 1 and 0xf are valid")]
    InvalidMode {
        /// Byte offset of the record's start.
        offset: usize,
        /// The nibble read.
        mode: u8,
    },
    /// The header claims more pixels than the rest of the input could encode.
    #[error(
        "glyph record at byte {offset} claims {width}x{height} pixels, more than the \
         {nibbles} nibbles after its header can encode"
    )]
    PixelsExceedInput {
        /// Byte offset of the record's start.
        offset: usize,
        /// Claimed width.
        width: u16,
        /// Claimed height.
        height: u16,
        /// Nibbles left in the input after the header.
        nibbles: usize,
    },
    /// A span ran past the glyph's own `width * height`.
    #[error(
        "glyph record at byte {offset}: a {run}-pixel span overruns the {remaining} pixels left"
    )]
    SpanOverrun {
        /// Byte offset of the record's start.
        offset: usize,
        /// The span's length.
        run: usize,
        /// Pixels the glyph still had room for.
        remaining: usize,
    },
    /// The range file holds a record past the range's exclusive end.
    #[error(
        "range file for U+{first:04X}..U+{term:04X} has a record past the range at byte {offset}"
    )]
    TooManyGlyphs {
        /// The range's first code point.
        first: u32,
        /// The range's exclusive end.
        term: u32,
        /// Byte offset of the surplus record.
        offset: usize,
    },
    /// The code range is empty, above U+10FFFF, or straddles the surrogates.
    #[error("code range U+{first:04X}..U+{term:04X} is not a run of scalar values")]
    InvalidRange {
        /// The range's first code point.
        first: u32,
        /// The range's exclusive end.
        term: u32,
    },
}

/// A low-nibble-first read head over one glyph record.
///
/// Built on the byte [`Cursor`]: the byte is taken when its low nibble is read
/// and its high nibble held, so a record ending mid-byte counts that byte in
/// [`Self::consumed`].
struct Nibbles<'a> {
    bytes: Cursor<'a>,
    held: Option<u8>,
}

impl<'a> Nibbles<'a> {
    const fn new(record: &'a [u8]) -> Self {
        Self {
            bytes: Cursor::new(record),
            held: None,
        }
    }

    /// The nibble read: low nibble first, then high.
    fn next(&mut self) -> Option<u8> {
        if let Some(high) = self.held.take() {
            return Some(high);
        }
        let byte = self.bytes.u8().ok()?;
        self.held = Some(byte >> 4);
        Some(byte & 0xf)
    }

    /// Nibbles not yet read.
    fn remaining(&self) -> usize {
        self.bytes
            .remaining()
            .saturating_mul(2)
            .saturating_add(usize::from(self.held.is_some()))
    }

    /// Bytes consumed, a half-read byte counting as whole.
    const fn consumed(&self) -> usize {
        self.bytes.position()
    }

    /// The variable nibble read: 3/7/15-bit escalation, max 2047.
    fn var(&mut self) -> Option<u16> {
        let n = u16::from(self.next()?);
        if n < 8 {
            return Some(n);
        }
        let n = n & 7;
        let m = u16::from(self.next()?);
        if m < 0xf {
            // 7 + 14 * 8 = 119: no overflow.
            return Some(n | (m << 3));
        }
        let a = u16::from(self.next()?);
        let b = u16::from(self.next()?);
        // 7 + 15 * 8 + 15 * 128 = 2047: no overflow.
        Some(n | (a << 3) | (b << 7))
    }

    /// The run-length read: `n + 1`, plus every nibble after a
    /// `0xf`. Saturates rather than wraps; any saturated run overruns.
    fn run(&mut self) -> Option<usize> {
        let mut n = self.next()?;
        let mut len = usize::from(n).saturating_add(1);
        while n == 0xf {
            n = self.next()?;
            len = len.saturating_add(usize::from(n));
        }
        Some(len)
    }
}

/// Decodes the glyph record starting at `bytes[offset..]`.
///
/// Returns the glyph and the byte offset just past it — where the next record
/// starts, byte-aligned.
///
/// # Errors
///
/// Every [`FontError`] variant except the two range-level ones.
pub fn decode_glyph(bytes: &[u8], offset: usize) -> Result<(Glyph, usize), FontError> {
    let truncated = |part| FontError::Truncated { offset, part };
    let record = bytes.get(offset..).ok_or(truncated("header"))?;
    let mut nib = Nibbles::new(record);

    let lead = nib.var().ok_or(truncated("header"))?;
    let width = nib.var().ok_or(truncated("header"))?.saturating_add(1);
    let height = nib.var().ok_or(truncated("header"))?.saturating_add(1);
    let raw_mode = nib.next().ok_or(truncated("header"))?;
    let mode = GlyphMode::from_nibble(raw_mode).ok_or(FontError::InvalidMode {
        offset,
        mode: raw_mode,
    })?;

    let pixels = usize::from(width).saturating_mul(usize::from(height));
    let nibbles = nib.remaining();
    if pixels > nibbles.saturating_mul(MAX_PIXELS_PER_NIBBLE) {
        return Err(FontError::PixelsExceedInput {
            offset,
            width,
            height,
            nibbles,
        });
    }
    let mut coverage = Vec::with_capacity(pixels);

    // Flipped before the first span: mode 0 starts clear, mode 0xf starts
    // opaque.
    let mut level = match mode {
        GlyphMode::RunsFromClear => 0xff,
        GlyphMode::RunsFromOpaque | GlyphMode::PerSpanLevel => 0x00,
    };
    while coverage.len() < pixels {
        let (value, run) = match mode {
            GlyphMode::RunsFromClear | GlyphMode::RunsFromOpaque => {
                level = !level;
                (level, nib.run().ok_or(truncated("spans"))?)
            }
            GlyphMode::PerSpanLevel => {
                let index = nib.next().ok_or(truncated("spans"))?;
                let value = COVERAGE_RAMP
                    .get(usize::from(index))
                    .copied()
                    .unwrap_or(0xff);
                if index == 0 || index == 0xf {
                    (value, nib.run().ok_or(truncated("spans"))?)
                } else {
                    (value, 1)
                }
            }
        };
        let remaining = pixels.saturating_sub(coverage.len());
        if run > remaining {
            return Err(FontError::SpanOverrun {
                offset,
                run,
                remaining,
            });
        }
        coverage.resize(coverage.len().saturating_add(run), value);
    }

    let end = offset.saturating_add(nib.consumed());
    let glyph = Glyph {
        lead,
        width,
        height,
        mode,
        coverage,
    };
    Ok((glyph, end))
}

/// A run of code points `first .. term` (`term` exclusive), one glyph record
/// each.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct CodeRange {
    /// First code point.
    pub first: u32,
    /// One past the last code point.
    pub term: u32,
}

impl CodeRange {
    /// The range `first .. term`.
    #[must_use]
    pub const fn new(first: u32, term: u32) -> Self {
        Self { first, term }
    }

    /// Code points in the range, or `None` if it is not a run of Unicode
    /// scalar values (empty, reversed, above U+10FFFF, or crossing
    /// U+D800..U+DFFF).
    pub fn glyph_count(self) -> Option<u32> {
        let len = self.term.checked_sub(self.first).filter(|&n| n > 0)?;
        let last = self.term.checked_sub(1)?;
        char::from_u32(self.first)?;
        char::from_u32(last)?;
        let crosses = self.first < 0xd800 && last > 0xdfff;
        (!crosses).then_some(len)
    }

    /// Whether `ch` falls in the range.
    pub fn contains(self, ch: char) -> bool {
        (self.first..self.term).contains(&u32::from(ch))
    }
}

/// The 13 glyph ranges.
///
/// A face's range file `i` holds exactly `GLYPH_RANGES[i].term -
/// GLYPH_RANGES[i].first` records.
pub const GLYPH_RANGES: [CodeRange; 13] = [
    CodeRange::new(0x0021, 0x007f),
    CodeRange::new(0x00a1, 0x00ff),
    CodeRange::new(0x0100, 0x0180),
    CodeRange::new(0x0391, 0x0460),
    CodeRange::new(0x2010, 0x266b),
    CodeRange::new(0x3000, 0x3020),
    CodeRange::new(0x3041, 0x3100),
    CodeRange::new(0x3105, 0x312a),
    CodeRange::new(0x3131, 0x318f),
    CodeRange::new(0xac00, 0xd7a4),
    CodeRange::new(0x4e00, 0x9fa6),
    CodeRange::new(0xf900, 0xfa6b),
    CodeRange::new(0xff01, 0xffe7),
];

/// Every glyph of one range file, in code-point order from `range.first`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DecodedRange {
    range: CodeRange,
    glyphs: Vec<Glyph>,
    consumed: usize,
}

impl DecodedRange {
    /// Decodes a whole range file: records back to back until the bytes run
    /// out.
    ///
    /// A file with fewer records than the range is accepted: those code points
    /// simply have no glyph.
    ///
    /// # Errors
    ///
    /// [`FontError::InvalidRange`] for a bad `range`; any [`decode_glyph`]
    /// error for a malformed record; [`FontError::TooManyGlyphs`] for a record
    /// past `range.term`.
    pub fn decode(bytes: &[u8], range: CodeRange) -> Result<Self, FontError> {
        let capacity = range.glyph_count().ok_or(FontError::InvalidRange {
            first: range.first,
            term: range.term,
        })?;
        let capacity = usize::try_from(capacity).unwrap_or(usize::MAX);
        let mut glyphs = Vec::new();
        let mut offset = 0;
        while offset < bytes.len() {
            if glyphs.len() >= capacity {
                return Err(FontError::TooManyGlyphs {
                    first: range.first,
                    term: range.term,
                    offset,
                });
            }
            let (glyph, next) = decode_glyph(bytes, offset)?;
            glyphs.push(glyph);
            offset = next;
        }
        Ok(Self {
            range,
            glyphs,
            consumed: offset,
        })
    }

    /// The code range this file was decoded against.
    pub const fn range(&self) -> CodeRange {
        self.range
    }

    /// Glyphs in code-point order; index `i` is `range.first + i`.
    pub fn glyphs(&self) -> &[Glyph] {
        &self.glyphs
    }

    /// Bytes the records spanned — the file length for any file that decoded.
    pub const fn consumed(&self) -> usize {
        self.consumed
    }

    /// The glyph for `ch`, if this file holds it.
    pub fn get(&self, ch: char) -> Option<&Glyph> {
        let index = u32::from(ch).checked_sub(self.range.first)?;
        self.glyphs.get(usize::try_from(index).ok()?)
    }

    /// `(code point, glyph)` pairs in order.
    pub fn iter(&self) -> impl Iterator<Item = (char, &Glyph)> {
        (self.range.first..)
            .zip(&self.glyphs)
            .filter_map(|(cp, glyph)| char::from_u32(cp).map(|ch| (ch, glyph)))
    }
}
