//! The toolbox windows' shared form metrics, from the client's native sizes at
//! the scale, so every window's rows agree.
//!
//! | Rule | Source |
//! |---|---|
//! | A form row is a button's native height: one line plus the button's border (32 at the default scale) | `button::native_height`; a drop list's native height is the same (`drop_list::drop_list_native`, the bar's border 9 + 11) |
//! | An edit in a row is the client's edit height (one line plus its border, 18 at the default scale), its drawn frame centred on the button's drawn body beside it (the button art's clear rows 4 / 7, the edit art's read-clear rows 2 / 0.5) | `toolbox::edit_beside_button` |
//! | A label sits in the whole row, centred on it | `LayoutFlags::V_CENTRE` |
//! | A check box row is the box or one line, whichever is taller, plus a small gap; a two-line label adds a line | `check_box::CHECK_SIZE`, `screens::char_select::text_height` |
//! | A button is never narrower than its label plus the button's border (it grows, never wraps) | `button::native_size` |
//!
//! **OURS**: the gap between rows (4) and the label column's default width.
//! A window stacking buttons may step them by their drawn bodies instead
//! ([`BUTTON_STACK_GAP`]).
//!
//! The native sizes are the client's (see each function).

use super::scale::{Rect, Unit};
use super::{
    FrameId, Tree, UiScale, screens, toolbox,
    widgets::{button, check_box},
};

/// The gap under a form row (**OURS**).
pub const ROW_GAP: Unit = 4.0;
///The gap between stacked
/// button rows' RECTS so their drawn bodies are [`ROW_GAP`] apart: the
/// button art's clear rows ([`toolbox::BUTTON_CLEAR`], 4 above and 7 below)
/// overlap. Negative: a later row's rect covers the clear rows above it.
pub const BUTTON_STACK_GAP: Unit = ROW_GAP - toolbox::BUTTON_CLEAR[0] - toolbox::BUTTON_CLEAR[1];
/// The gap under a check box row (**OURS**).
pub const CHECK_GAP: Unit = 2.0;
/// What a check box row adds to its label's lines (**OURS**: a one-line
/// label in a row exactly one line tall wrapped at Small).
pub const CHECK_TEXT_SLACK: Unit = 2.0;
/// A label column's default width (**OURS**).
pub const LABEL_W: Unit = 160.0;

/// The widest a number or colour edit grows ([`Grow::Capped`]; **OURS**: a
/// few digits need no more, an `ImGui` item keeps its share of the window).
pub const NUMBER_MAX_W: Unit = 320.0;

/// How a control laid out in a column of a design width takes the width a
/// wider column adds (GWToolbox's `ImGui` items follow their window).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grow {
    /// Its width stays (a label).
    Keep,
    /// It keeps its distance to the column's right edge (a text edit, a drop
    /// list, a check box).
    Fill,
    /// As [`Self::Fill`], up to this width (a number or colour edit).
    Capped(Unit),
    /// Its width and its distance to the column's right edge stay (a button
    /// at the row's end).
    Right,
    /// Cell `at` of a row of `of` equal cells that share the column.
    Share {
        /// The cell, from the left.
        at: u8,
        /// The row's cells.
        of: u8,
    },
}

impl Grow {
    /// `rect`, laid out at the design width, in a column `extra` wider.
    #[must_use]
    pub fn widen(self, rect: Rect, extra: Unit) -> Rect {
        match self {
            Self::Keep => rect,
            Self::Fill => Rect {
                w: rect.w + extra,
                ..rect
            },
            Self::Capped(most) => Rect {
                w: (rect.w + extra).min(most.max(rect.w)),
                ..rect
            },
            Self::Right => Rect {
                x: rect.x + extra,
                ..rect
            },
            Self::Share { at, of } => {
                let each = extra / Unit::from(of.max(1));
                Rect {
                    x: rect.x + Unit::from(at) * each,
                    w: rect.w + each,
                    ..rect
                }
            }
        }
    }
}

/// `window`, at the size its content gave it, opens centred on the screen
/// (where it has no saved place).
pub fn centre(tree: &mut Tree, window: FrameId) {
    let [w, h] = tree.scale().screen;
    if let Some(r) = tree.rect(window) {
        let x = ((w - r.w) * 0.5).floor().max(0.0);
        let y = ((h - r.h) * 0.5).floor().max(0.0);
        tree.set_default_rect(window, Rect::new(x, y, r.w, r.h));
    }
}

/// The window keyed `key` has no saved place: it stands at its default.
#[must_use]
pub fn at_default(tree: &Tree, key: super::layout::WindowKey) -> bool {
    let row = tree.placements().rows.get(&key);
    row.is_none_or(|r| r.at_default)
}

/// A frame's design rect in its parent and how it takes a wider column.
pub type Placed = (FrameId, Rect, Grow);

/// Moves the `placed` frames to a column `extra` wider than their design
/// (0: back to it).
pub fn lay(tree: &mut Tree, placed: &[Placed], extra: Unit) {
    for &(id, rect, grow) in placed {
        toolbox::put(tree, id, grow.widen(rect, extra));
    }
}

/// The columns of a body `width` wide whose column was laid out `design`
/// wide: whether two fit side by side, and what each is wider than `design`
/// (they share the width equally; one column is never narrower than
/// `design`, its body scrolls sideways).
#[must_use]
pub fn columns(width: Unit, design: Unit) -> (bool, Unit) {
    // A sum of the window's borders may miss the design width by a rounding.
    const SLACK: Unit = 0.01;
    let two = width >= 2.0 * design - SLACK;
    let extra = if two { width * 0.5 } else { width } - design;
    (two, if extra > SLACK { extra } else { 0.0 })
}

/// The form metrics at one scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    /// A form row's height: a button's native height.
    pub row_h: Unit,
    /// One line of the default text style.
    pub line_h: Unit,
}

impl Form {
    /// The metrics at `scale`.
    #[must_use]
    pub fn at(scale: &UiScale) -> Self {
        Self {
            row_h: button::native_height(scale),
            line_h: screens::char_select::text_height(u32::MAX, scale),
        }
    }

    /// From one form row's top to the next's.
    #[must_use]
    pub fn pitch(&self) -> Unit {
        self.row_h + ROW_GAP
    }

    /// A check box row's height for a label of `lines` lines (at least one).
    #[must_use]
    pub fn check_h(&self, lines: usize) -> Unit {
        #[allow(clippy::cast_precision_loss, reason = "a few lines")]
        let text = self.line_h * lines.max(1) as Unit;
        // The label's line and its soft shadow's pixel, at least the box.
        (text + CHECK_TEXT_SLACK).max(check_box::CHECK_SIZE)
    }

    /// From one check box row's top to the next's.
    #[must_use]
    pub fn check_pitch(&self, lines: usize) -> Unit {
        self.check_h(lines) + CHECK_GAP
    }

    /// A row at `(x, y)`, `w` wide.
    #[must_use]
    pub fn row(&self, x: Unit, y: Unit, w: Unit) -> Rect {
        Rect::new(x, y, w, self.row_h)
    }

    /// An edit box in `row`: the drawn frame on the button's rows.
    #[must_use]
    pub fn edit(&self, row: Rect) -> Rect {
        toolbox::edit_beside_button(row, Rect::new(row.x, row.y, row.w, self.row_h))
    }

    /// A button's width for a label `label_w` wide, at least `w`: it grows,
    /// never wraps (`button::native_size`'s border).
    #[must_use]
    pub fn button_w(label_w: Unit, w: Unit) -> Unit {
        w.max(label_w + button::BORDER_SUM[0])
    }
}

/// A window's form rows that disagree, for a test:
/// every edit beside a button (their vertical centres within 8 units) has
/// its drawn frame centred on the button's drawn body (the button art's
/// clear rows [`toolbox::BUTTON_CLEAR`], the edit art's
/// [`toolbox::EDIT_CLEAR`]) and the client's height beside it
/// ([`toolbox::edit_height_beside`]), and the buttons and drop lists in one
/// row are one height. Empty when all agree.
#[must_use]
pub fn row_mismatches(tree: &super::Tree, window: super::FrameId) -> Vec<String> {
    let mut stack = vec![window];
    let mut rows: Vec<(&'static str, Rect)> = Vec::new();
    while let Some(id) = stack.pop() {
        stack.extend(tree.children(id).iter().copied());
        if !tree.shown(id) {
            continue;
        }
        if let Some((kind, r, ..)) = tree.facts(id)
            && matches!(kind, "button" | "drop_list" | "edit")
            && r.h > 0.0
        {
            rows.push((kind, r));
        }
    }
    let centre = |r: Rect| r.y + r.h * 0.5;
    let mut out = Vec::new();
    for &(kind, r) in &rows {
        for &(other, o) in &rows {
            // An edit is checked against buttons (their art's clear rows are
            // known; a drop list's bar art's are not known).
            if other == "edit"
                || (kind == "edit" && other == "drop_list")
                || (centre(r) - centre(o)).abs() > 8.0
            {
                continue;
            }
            if kind == "edit" {
                let [above, below] = toolbox::EDIT_CLEAR;
                let frame = (r.y + above + r.bottom() - below) * 0.5;
                let body = toolbox::button_body(o);
                let off = frame - (body.y + body.h * 0.5);
                let tall = r.h - toolbox::edit_height_beside(o.h);
                if off.abs() > 1.0 || tall.abs() > 1.0 {
                    out.push(format!("edit at {r:?} vs {other} at {o:?}"));
                }
            } else if (r.h - o.h).abs() > 0.5 {
                out.push(format!("{kind} at {r:?} vs {other} at {o:?}"));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::{Form, Grow, ROW_GAP, columns};
    use crate::game::{Rect, ScaleInputs, UiScale, UiScaleLevel};

    /// A column `extra` wider: a label stays, a filling control keeps its
    /// right margin, a capped one stops at its cap (never under its design
    /// width), a row's cells stay equal with their gaps. At no extra width
    /// nothing moves.
    #[test]
    fn a_wider_column_widens_its_controls_by_their_rule() {
        let r = Rect::new(10.0, 5.0, 90.0, 20.0);
        let all = [
            Grow::Keep,
            Grow::Fill,
            Grow::Capped(120.0),
            Grow::Share { at: 1, of: 3 },
        ];
        for grow in all {
            assert_eq!(grow.widen(r, 0.0), r, "{grow:?}");
        }
        let span = |grow: Grow, extra| {
            let w = grow.widen(r, extra);
            (w.x, w.w)
        };
        assert_eq!(span(Grow::Keep, 60.0), (10.0, 90.0));
        assert_eq!(span(Grow::Fill, 60.0), (10.0, 150.0));
        assert_eq!(span(Grow::Capped(120.0), 60.0), (10.0, 120.0));
        assert_eq!(span(Grow::Capped(50.0), 60.0), (10.0, 90.0));
        assert_eq!(span(Grow::Share { at: 1, of: 3 }, 60.0), (30.0, 110.0));
        assert_eq!(columns(840.0, 420.0), (true, 0.0));
        assert_eq!(columns(1000.0, 420.0), (true, 80.0));
        assert_eq!(columns(800.0, 420.0), (false, 380.0));
        assert_eq!(columns(300.0, 420.0), (false, 0.0));
    }

    /// The shared metrics follow the client's sizes at every scale: a row is
    /// a button's (and a drop list's) native height, an edit in it is the
    /// client's edit native height (18 at Normal) with its
    /// drawn frame centred on the button's body, a check box row fits its
    /// box and its lines, and a button grows for its label. Fails if the edit
    /// takes the button's drawn rows (22).
    #[test]
    fn form_metrics_follow_the_native_sizes() {
        for level in UiScaleLevel::ALL {
            let heights = crate::game::test_support::stepped_heights();
            let scale = UiScale::new(ScaleInputs::desktop(level), &heights, [1280, 800]);
            let f = Form::at(&scale);
            assert_eq!(f.row_h, crate::game::widgets::button::native_height(&scale));
            let [_, drop_h] = crate::game::widgets::drop_list::drop_list_native(10.0, f.line_h);
            assert_eq!(drop_h, f.row_h, "{level:?}: a drop list is a row");
            let row = f.row(0.0, 100.0, 200.0);
            let e = f.edit(row);
            assert!(
                e.h < row.h && e.y > row.y && e.bottom() < row.bottom(),
                "{level:?}"
            );
            let native = crate::game::widgets::edit_box::native_height(&scale);
            assert!(
                (e.h - native).abs() < 0.01,
                "{level:?}: {} vs {native}",
                e.h
            );
            if level == UiScaleLevel::Normal {
                assert_eq!(e.h, 18.0);
            }
            let body = crate::game::toolbox::button_body(row);
            let frame = (e.y + crate::game::toolbox::EDIT_CLEAR[0] + e.bottom()
                - crate::game::toolbox::EDIT_CLEAR[1])
                * 0.5;
            assert!((frame - (body.y + body.h * 0.5)).abs() < 0.01, "{level:?}");
            assert_eq!(f.pitch(), f.row_h + ROW_GAP);
            assert!(f.check_h(1) >= crate::game::widgets::check_box::CHECK_SIZE);
            assert!(
                f.check_h(2) > f.check_h(1)
                    || f.line_h * 2.0 <= crate::game::widgets::check_box::CHECK_SIZE
            );
        }
        assert_eq!(Form::button_w(100.0, 50.0), 120.0, "grows for its label");
        assert_eq!(Form::button_w(10.0, 50.0), 50.0);
    }
}
