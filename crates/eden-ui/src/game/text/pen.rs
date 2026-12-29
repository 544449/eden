//! The pen: the client's kerned advance, one line's items placed.

use super::{ResolvedRun, UiGlyphFace, effect};
use std::sync::Arc;

/// A glyph's kern profile as the pen reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Kern {
    pub(super) left: [u32; 4],
    pub(super) width: [u32; 4],
    pub(super) kerned: bool,
}

/// The client's pen: `x`, and the rightmost occupied column in each of the 4
/// bands, in unscaled glyph pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Pen {
    pub(super) x: u32,
    pub(super) edge: [u32; 4],
}

impl Pen {
    pub(super) fn rightmost(&self) -> u32 {
        self.edge.iter().fold(self.x, |a, &e| a.max(e))
    }

    /// The absolute-pixel advance: a gap after the rightmost ink. Returns where
    /// the gap starts.
    pub(super) fn absolute(&mut self, n: u32) -> u32 {
        let m = self.rightmost();
        let next = m.saturating_add(n);
        self.x = next;
        self.edge = [next; 4];
        m
    }

    /// The glyph start advance: the column the glyph is drawn at.
    pub(super) fn start(&mut self, k: &Kern, s: u32, force: bool) -> u32 {
        let mut x = self.x;
        if !k.kerned && !force {
            x = x.max(self.edge[0]).saturating_add(s);
        } else {
            let mut ext = 0u32;
            for ((&e, &left), &width) in self.edge.iter().zip(&k.left).zip(&k.width) {
                if width != 0 {
                    // `left > edge` takes `edge` rather than underflowing.
                    x = x.max(e.checked_sub(left).unwrap_or(e));
                    ext = ext.max(left.saturating_add(width));
                }
            }
            x = x.saturating_add(s);
            // The overlap guard: tuck under a neighbour by at most a third.
            let guard = ext.checked_div(3).unwrap_or(0);
            for &e in &self.edge {
                if let Some(v) = e.checked_sub(guard) {
                    x = x.max(v);
                }
            }
        }
        self.x = x;
        x
    }

    /// The glyph stop advance: record the glyph's right edges. Returns the pen's
    /// rightmost column.
    pub(super) fn stop(&mut self, k: &Kern, s: u32) -> u32 {
        let x = self.x.saturating_add(s);
        self.x = x;
        if !k.kerned {
            let e = self.edge[0]
                .saturating_add(s)
                .max(x.saturating_add(k.width[0]));
            self.edge = [e; 4];
            return e;
        }
        for ((edge, &left), &width) in self.edge.iter_mut().zip(&k.left).zip(&k.width) {
            let ink = if width == 0 {
                0
            } else {
                left.saturating_add(width)
            };
            *edge = edge.saturating_add(s).max(x.saturating_add(ink));
        }
        self.rightmost()
    }
}

/// One character of the flattened runs (slots already expanded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub(super) run: usize,
    /// Position in the run's character sequence.
    pub(super) at: usize,
    pub(super) ch: char,
    /// Underlined alone: the glyph after a mnemonic `'_'`.
    pub(super) underline: bool,
}

impl Item {
    pub(super) const fn is_space(self) -> bool {
        self.ch == ' '
    }
}

/// Where the pen put one item, in glyph pixels from the line start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placed {
    /// The glyph's draw column; `None` for a space or a code point the face lacks.
    pub(super) x: Option<u32>,
    /// The item's extent: `[start, end)`.
    pub(super) span: [u32; 2],
    /// The line's width through this item: what the line measures if it
    /// ends here.
    pub(super) end: u32,
}

/// A run's resolved look and face.
#[derive(Clone)]
pub(super) struct RunInfo {
    pub(super) resolved: ResolvedRun,
    pub(super) face: Option<Arc<UiGlyphFace>>,
}

impl RunInfo {
    pub(super) fn bold(&self) -> bool {
        self.resolved.effects & effect::BOLD != 0
    }
}

/// The per-character loop over one line.
///
/// Bold adds one to the letter spacing and one to a non-letter's stop
/// (effect bit 0).
pub(super) fn place(items: &[Item], runs: &[RunInfo]) -> (Vec<Placed>, u32) {
    let mut pen = Pen::default();
    let mut out = Vec::with_capacity(items.len());
    let mut end = 0;
    let mut prev_kerned = true;
    for item in items {
        let Some((info, face)) = runs
            .get(item.run)
            .and_then(|info| Some((info, info.face.as_deref()?)))
        else {
            out.push(Placed {
                x: None,
                span: [end, end],
                end,
            });
            continue;
        };
        let bold = u32::from(info.bold());
        let spacing = u32::from(face.letter_spacing).saturating_add(bold);
        let Some(glyph) = face.glyphs.get(&item.ch) else {
            // U+0020, and any code point the face lacks: the space gap after
            // the rightmost ink.
            let gap = u32::from(face.space_gap);
            let from = pen.absolute(gap);
            end = from.saturating_add(gap);
            prev_kerned = true;
            out.push(Placed {
                x: None,
                span: [from, end],
                end,
            });
            continue;
        };
        let k = Kern {
            left: glyph.kern_left,
            width: glyph.kern_width,
            kerned: glyph.kerned,
        };
        let x = if k.kerned && !prev_kerned {
            let x = pen.start(&k, spacing, false);
            end = pen.stop(&k, spacing);
            x
        } else {
            let x = pen.start(&k, 0, prev_kerned);
            end = pen.stop(&k, if k.kerned { spacing } else { bold });
            x
        };
        out.push(Placed {
            x: Some(x),
            span: [x, end.max(x)],
            end,
        });
        prev_kerned = k.kerned;
    }
    (out, end)
}

pub(super) fn width(items: &[Item], runs: &[RunInfo]) -> u32 {
    place(items, runs).1
}
