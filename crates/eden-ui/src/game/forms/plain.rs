//! Eden's own plain layouts, for a run without the game's archive: the
//! windows' parts in rows and columns, with Eden's own sizes. With an archive
//! the windows are placed by its forms file and nothing here is used.
//!
//! # The text
//!
//! ```text
//! [Name] 300 200
//! 24 Title
//! 40 Icon:40 Text~
//! 40 Icon:40 .
//! *  List+Empty
//! 30 . Ok~:90 Cancel~:90
//! =  Frame
//! ```
//!
//! A form is its design size (and `contain` for one that scales with its
//! parent), then its lines from top to bottom, [`GAP`] apart. A line is its
//! height, `*` for the rest of the form, and its cells from left to right,
//! [`GAP`] apart: a name with its width after a colon, or none for the rest
//! of the line. `.` is an empty cell, `a+b` two parts in one place. A name on
//! several lines spans them. `~` before the width, or after the name for the
//! height, leaves that size to the part itself. The parts of an `=` line
//! cover the whole form.
//!
//! The parts before the rest keep their distance to the left or top edge,
//! those after it to the right or bottom one; the rest grows. Between two
//! rests a part stays in the middle.

use std::sync::OnceLock;

use eden_client::ui_forms::{UiForm, UiFormControl, UiForms, locks};

/// The space between two lines and between two cells.
const GAP: u16 = 6;

/// One module's plain layouts, read when first used.
#[derive(Debug)]
pub struct PlainForms {
    text: &'static str,
    read: OnceLock<UiForms>,
}

impl PlainForms {
    /// The layouts of `text` (module docs).
    #[must_use]
    pub const fn new(text: &'static str) -> Self {
        Self {
            text,
            read: OnceLock::new(),
        }
    }

    /// The layouts as forms.
    pub fn forms(&self) -> &UiForms {
        self.read.get_or_init(|| UiForms::new(read(self.text)))
    }

    /// The forms to place `form` from: `given` when it has it, else these.
    pub fn or<'a>(&'a self, given: Option<&'a UiForms>, form: &'static str) -> &'a UiForms {
        given
            .filter(|f| f.form(form).is_some())
            .unwrap_or_else(|| self.forms())
    }
}

/// A stretch of one axis: where it starts and ends, whether it keeps its
/// distance to the near and the far edge, and whether its size is the part's
/// own.
#[derive(Clone, Copy, Debug)]
struct Span {
    from: u16,
    to: u16,
    near: bool,
    far: bool,
    own: bool,
}

impl Span {
    /// Both stretches as one.
    fn join(self, o: Self) -> Self {
        Self {
            from: self.from.min(o.from),
            to: self.to.max(o.to),
            near: self.near || o.near,
            far: self.far || o.far,
            own: self.own && o.own,
        }
    }

    /// The form's position and size: an own size is 0, written at the edge
    /// (or the middle) the part keeps to.
    fn place(self) -> (i16, u16) {
        let (at, size) = match (self.own, self.near, self.far) {
            (false, ..) => (self.from, self.to.saturating_sub(self.from)),
            (true, true, _) => (self.from, 0),
            (true, false, true) => (self.to, 0),
            (true, false, false) => (self.from.midpoint(self.to), 0),
        };
        (i16::try_from(at).unwrap_or(i16::MAX), size)
    }
}

/// `sizes` laid one after the other over `total`; `None` takes the rest,
/// several share it.
fn share(sizes: &[Option<u16>], total: u16) -> Vec<Span> {
    let count = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    let gaps = count(sizes.len().saturating_sub(1)).saturating_mul(GAP);
    let fixed = sizes
        .iter()
        .flatten()
        .fold(gaps, |a, &s| a.saturating_add(s));
    let rests = count(sizes.iter().filter(|s| s.is_none()).count());
    let rest = total
        .saturating_sub(fixed)
        .checked_div(rests)
        .unwrap_or_default();
    let first = sizes.iter().position(Option::is_none);
    let last = sizes.iter().rposition(Option::is_none);
    let mut at = 0_u16;
    sizes
        .iter()
        .enumerate()
        .map(|(i, size)| {
            let from = at;
            let to = from.saturating_add(size.unwrap_or(rest));
            at = to.saturating_add(GAP);
            Span {
                from,
                to,
                near: first.is_none_or(|f| i <= f),
                far: last.is_some_and(|l| i >= l),
                own: false,
            }
        })
        .collect()
}

/// One cell: its names, whether its height is its own, its width (`None`:
/// the rest) and whether that is its own.
struct Cell<'t> {
    names: &'t str,
    own_height: bool,
    width: Option<u16>,
    own_width: bool,
}

fn cell(text: &str) -> Cell<'_> {
    let (names, width) = text.split_once(':').unwrap_or((text, ""));
    Cell {
        names: names.trim_end_matches('~'),
        own_height: names.ends_with('~'),
        width: width.trim_start_matches('~').parse().ok(),
        own_width: width.starts_with('~'),
    }
}

/// Every form of `text`.
fn read(text: &str) -> Vec<UiForm> {
    text.split('[')
        .skip(1)
        .filter_map(|form| {
            let mut lines = form.lines();
            let (name, size) = lines.next()?.split_once(']')?;
            let mut size = size.split_whitespace();
            let def_size = [size.next()?.parse().ok()?, size.next()?.parse().ok()?];
            Some(UiForm {
                name: name.to_owned(),
                def_size,
                contain: size.next() == Some("contain"),
                controls: controls(lines, def_size),
            })
        })
        .collect()
}

/// The controls of a form's `lines`.
fn controls<'t>(
    lines: impl Iterator<Item = &'t str>,
    [width, height]: [u16; 2],
) -> Vec<UiFormControl> {
    let lines: Vec<(&str, Vec<Cell<'_>>)> = lines
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?, words.map(cell).collect()))
        })
        .collect();
    let heights: Vec<Option<u16>> = lines
        .iter()
        .filter(|(rows, _)| *rows != "=")
        .map(|(rows, _)| rows.parse().ok())
        .collect();
    let mut rows = share(&heights, height).into_iter();
    let mut parts: Vec<(&str, Span, Span)> = Vec::new();
    for (rule, cells) in &lines {
        let whole = |to| Span {
            from: 0,
            to,
            near: true,
            far: true,
            own: false,
        };
        let (row, columns) = if *rule == "=" {
            (whole(height), vec![whole(width); cells.len()])
        } else {
            let Some(row) = rows.next() else { continue };
            let widths: Vec<_> = cells.iter().map(|c| c.width).collect();
            (row, share(&widths, width))
        };
        for (cell, column) in cells.iter().zip(columns) {
            let x = Span {
                own: cell.own_width,
                ..column
            };
            let y = Span {
                own: cell.own_height,
                ..row
            };
            for name in cell.names.split('+').filter(|n| *n != ".") {
                match parts.iter_mut().find(|p| p.0 == name) {
                    Some(p) => (p.1, p.2) = (p.1.join(x), p.2.join(y)),
                    None => parts.push((name, x, y)),
                }
            }
        }
    }
    parts
        .into_iter()
        .map(|(name, x, y)| {
            let ((left, width), (top, height)) = (x.place(), y.place());
            let locks = [
                (x.near, locks::LEFT),
                (x.far, locks::RIGHT),
                (y.near, locks::TOP),
                (y.far, locks::BOTTOM),
            ];
            UiFormControl {
                name: name.to_owned(),
                pos: [left, top],
                size: [width, height],
                locks: locks
                    .into_iter()
                    .filter(|(on, _)| *on)
                    .fold(0, |all, (_, bit)| all | bit),
                min: [0, 0],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
