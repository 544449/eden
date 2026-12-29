//! The client's terrain horizon cull: each culled part is binned into a rect
//! of cells at one vis level ([`VisCells`]) and draws only while one of them
//! has its bit in the plane its list reads ([`VisPlanes`]): the normal plane
//! for the main record, the reflected plane for the water reflection. Props
//! use level 3; a mip-`m` foliage prop level `m - 1`. The caller computes the
//! planes (`eden_client::map_content::vis`); this module only tests them.

/// A part's cells at `level`, `[min, max)` per axis, in the grid that
/// level's [`VisPlanes`] entry indexes. An empty rect never draws (the
/// client keeps such a prop in no cell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisCells {
    /// The vis level (`0` = 192-unit cells, each level doubles).
    pub level: u8,
    /// First cell, `[column, row]`.
    pub min: [i32; 2],
    /// One past the last cell.
    pub max: [i32; 2],
}

/// The water reflection pass this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReflectionPass {
    /// Draw it.
    Record,
    /// Draw none; the water samples the last one.
    KeepLast,
}

/// Which plane a list reads (visibility list type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisPlane {
    /// The main draw list.
    Normal,
    /// The water reflection's list.
    Reflected,
}

/// One level's two bit planes: `side` rows of `words` words, the first cell
/// at `origin`; cell `column` is bit `column & 31` of word `column >> 5`
/// (the client's visibility layout). A cell outside them has no bit.
#[derive(Clone, Debug, PartialEq, Eq)]
struct VisLevel {
    origin: [i32; 2],
    side: usize,
    words: usize,
    normal: Vec<u32>,
    reflected: Vec<u32>,
}

/// The planes of one sweep, by level. A level never set draws everything
/// binned at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VisPlanes {
    levels: Vec<Option<VisLevel>>,
}

impl VisPlanes {
    /// Sets `level`'s planes: `side × words` words each, the first cell at
    /// `origin`. `false` (nothing set) unless both hold that many words and a
    /// row's words cover `side` cells.
    pub fn set_level(
        &mut self,
        level: u8,
        (origin, side, words): ([i32; 2], usize, usize),
        normal: Vec<u32>,
        reflected: Vec<u32>,
    ) -> bool {
        let fits = side
            .checked_mul(words)
            .is_some_and(|len| normal.len() == len && reflected.len() == len)
            && words.checked_mul(32).is_some_and(|bits| bits >= side);
        if !fits {
            return false;
        }
        let at = usize::from(level);
        if self.levels.len() <= at {
            self.levels.resize(at.saturating_add(1), None);
        }
        if let Some(slot) = self.levels.get_mut(at) {
            *slot = Some(VisLevel {
                origin,
                side,
                words,
                normal,
                reflected,
            });
        }
        true
    }

    /// Whether any cell of `cells` has its bit in `plane`; `true` when its
    /// level was never set.
    #[must_use]
    pub fn any(&self, plane: VisPlane, cells: VisCells) -> bool {
        let Some(level) = self
            .levels
            .get(usize::from(cells.level))
            .and_then(Option::as_ref)
        else {
            return true;
        };
        let bits = match plane {
            VisPlane::Normal => &level.normal,
            VisPlane::Reflected => &level.reflected,
        };
        let side = i32::try_from(level.side).unwrap_or(i32::MAX);
        let span = |min: i32, max: i32, origin: i32| {
            min.saturating_sub(origin).max(0)..max.saturating_sub(origin).min(side)
        };
        let [x0, y0] = cells.min;
        let [x1, y1] = cells.max;
        let [ox, oy] = level.origin;
        span(y0, y1, oy).any(|row| {
            span(x0, x1, ox).any(|column| {
                let (Ok(row), Ok(column)) = (usize::try_from(row), usize::try_from(column)) else {
                    return false;
                };
                row.checked_mul(level.words)
                    .and_then(|start| start.checked_add(column >> 5))
                    .and_then(|at| bits.get(at))
                    .is_some_and(|word| word & (1 << (column & 31)) != 0)
            })
        })
    }
}

/// Whether a part binned in `cells` draws in `plane`'s list: always without
/// planes (before the first sweep, or the cull off) or without cells (not a
/// culled part).
pub(super) fn shows(planes: Option<&VisPlanes>, cells: Option<VisCells>, plane: VisPlane) -> bool {
    match (planes, cells) {
        (Some(planes), Some(cells)) => planes.any(plane, cells),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::{VisCells, VisPlane, VisPlanes, shows};

    /// Level 3, 2 x 2 cells (one word per row) at origin (10, 20): normal
    /// has only (11, 20), reflected only (10, 21).
    fn planes() -> VisPlanes {
        let mut planes = VisPlanes::default();
        assert!(planes.set_level(3, ([10, 20], 2, 1), vec![0b10, 0], vec![0, 0b01]));
        planes
    }

    const fn rect(min: [i32; 2], max: [i32; 2]) -> VisCells {
        VisCells { level: 3, min, max }
    }

    /// Fails when the origin is not subtracted, the axes are swapped, the
    /// planes are mixed up, the rect's end is inclusive or the level is
    /// ignored.
    #[test]
    fn a_rect_draws_when_one_of_its_cells_is_set_in_its_plane() {
        let p = planes();
        assert!(p.any(VisPlane::Normal, rect([11, 20], [12, 21])));
        assert!(
            !p.any(VisPlane::Normal, rect([10, 20], [11, 21])),
            "end is exclusive"
        );
        assert!(
            !p.any(VisPlane::Normal, rect([10, 21], [11, 22])),
            "that bit is reflected"
        );
        assert!(p.any(VisPlane::Reflected, rect([10, 21], [11, 22])));
        assert!(
            p.any(VisPlane::Normal, rect([0, 0], [100, 100])),
            "a wide rect"
        );
        assert!(
            !p.any(VisPlane::Normal, rect([12, 20], [40, 22])),
            "outside the window"
        );
        assert!(
            !p.any(VisPlane::Normal, rect([11, 20], [11, 21])),
            "empty rect"
        );
        let other_level = VisCells {
            level: 0,
            ..rect([10, 20], [11, 21])
        };
        assert!(
            p.any(VisPlane::Normal, other_level),
            "level 0 was never set"
        );
    }

    /// A row longer than 32 cells: bit 33 is word 1's bit 1. Fails when the
    /// word index ignores the row's word count or the bit is taken from the
    /// column instead of `column & 31`.
    #[test]
    fn a_cell_past_the_first_word_reads_the_next_word() {
        // Row 1, column 33: word 1 * 2 + 1, bit 1.
        let mut normal = vec![0; 80];
        if let Some(word) = normal.get_mut(3) {
            *word = 0b10;
        }
        let mut p = VisPlanes::default();
        assert!(p.set_level(0, ([0, 0], 40, 2), normal, vec![0; 80]));
        let cell = |column: i32, row: i32| VisCells {
            level: 0,
            min: [column, row],
            max: [column + 1, row + 1],
        };
        assert!(p.any(VisPlane::Normal, cell(33, 1)));
        assert!(!p.any(VisPlane::Normal, cell(1, 1)));
        assert!(!p.any(VisPlane::Normal, cell(33, 0)));
    }

    /// Fails when no planes or no cells culls, or mismatched lengths are taken.
    #[test]
    fn without_planes_or_cells_everything_draws() {
        let none = rect([0, 0], [0, 0]);
        assert!(shows(None, Some(none), VisPlane::Normal));
        assert!(shows(Some(&planes()), None, VisPlane::Reflected));
        assert!(!shows(Some(&planes()), Some(none), VisPlane::Normal));
        let mut p = VisPlanes::default();
        assert!(!p.set_level(3, ([0, 0], 2, 1), vec![0; 1], vec![0; 2]));
        assert!(!p.set_level(3, ([0, 0], 40, 1), vec![0; 40], vec![0; 40]));
    }
}
