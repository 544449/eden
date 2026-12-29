//! The timers' widgets kept on the screen
//! at every interface size.
//!
//! **OURS**: GWToolbox's widgets are `ImGui` windows placed in device px
//! that do not follow the client's interface size; Eden's follow it, so at
//! the larger sizes the column (Timer and Latency, Vanquish, the Objective
//! Timer and its current run) ran past the screen's bottom. A widget keeps
//! its default place while the band holds it: the screen above the client's
//! Menu button and under the other widgets above the column (Gold, FPS,
//! ...); the ones that do not fit
//! move up (the lowest first, the ones above only as far as they must), a
//! widget beside another that does not fit beside it goes under it, and the
//! Objective Timer shows its first lines that fit (GWToolbox's window shows
//! the top of its list and scrolls the rest; a widget takes no mouse).
//! Where the band does not hold the whole column (the larger sizes on a
//! small screen), the column wraps: its widgets fill columns left to right
//! ([`wrap`]; GWToolbox has no column, each widget stands where the user
//! put it). The column moves right of the chat window's state button where it would lie
//! over it. A
//! widget the user moved, or one opened at a saved place, is left where it
//! is.

use std::collections::{BTreeMap, BTreeSet};

use eden_ui::game::timer_widget::{LINE_H, TimerWidget};
use eden_ui::game::{FrameId, Rect, Tree, Unit, widget_place};

/// The room kept at the screen's edges, frame units.
const MARGIN: Unit = 8.0;
/// The least room between two widgets of the column, frame units.
const GAP: Unit = 8.0;

/// One open widget of the column.
#[derive(Clone, Copy, Debug)]
pub(super) struct Item {
    name: &'static str,
    body: FrameId,
    /// Its default place (the first line's rect).
    origin: Rect,
    /// The height its lines take.
    h: Unit,
}

impl Item {
    /// Its frame's name.
    pub(super) const fn name(&self) -> &'static str {
        self.name
    }

    /// Its body frame.
    pub(super) const fn body(&self) -> FrameId {
        self.body
    }

    /// `widget`'s item, once it shows a line.
    pub(super) fn of(
        widget: Option<&TimerWidget>,
        tree: &Tree,
        name: &'static str,
    ) -> Option<Self> {
        let w = widget?;
        Some(Self {
            name,
            body: w.body_frame()?,
            origin: w.origin(),
            h: w.height(tree),
        })
    }
}

/// One stop of the column: its widgets (left first, each at its left), its
/// default top and its height.
struct Stop {
    items: Vec<(Item, Unit)>,
    y: Unit,
    h: Unit,
}

/// One column of the layout: its stops, top first, and its band
/// (`[top, bottom]`, [`band`]).
struct Column {
    stops: Vec<Stop>,
    band: [Unit; 2],
}

/// The height `stops` take one under another.
fn need(stops: &[Stop]) -> Unit {
    stops.iter().map(|s| s.h + GAP).sum::<Unit>() - GAP
}

/// The height of `n` Objective Timer lines.
#[allow(clippy::cast_precision_loss, reason = "a small line count")]
fn lines_h(n: usize) -> Unit {
    LINE_H * n as Unit
}

/// The default layout's `stops` in one column where its band holds them
/// all (every Normal size: the layout is unchanged). Else each widget is a
/// stop of its own, top first, in the first column left to right whose
/// band still holds it; else it starts a column right of the last (its
/// widest widget and [`GAP`]) where the screen's width holds it; else the
/// last column takes it (the Objective Timer then shows its first lines).
fn wrap(tree: &Tree, stops: Vec<Stop>, one_band: [Unit; 2], around: &Around) -> Vec<Column> {
    let room = one_band[1] - one_band[0];
    if need(&stops) <= room {
        return vec![Column {
            stops,
            band: one_band,
        }];
    }
    let screen_w = tree.scale().screen[0];
    let left = stops
        .iter()
        .flat_map(|s| &s.items)
        .map(|&(_, x)| x)
        .fold(Unit::INFINITY, Unit::min);
    // Each column's left, width and stops.
    let mut columns: Vec<(Unit, Unit, Vec<Stop>)> = Vec::new();
    for &(item, _) in stops.iter().flat_map(|s| &s.items) {
        let one = |x| Stop {
            items: vec![(item, x)],
            y: item.origin.y,
            h: item.h,
        };
        let w = item.origin.w;
        // The first column with room for it (no wider than the column, so
        // clear of the next).
        if let Some((x, _, column)) = columns
            .iter_mut()
            .find(|(_, cw, c)| w <= *cw && need(c) + GAP + item.h <= room)
        {
            column.push(one(*x));
            continue;
        }
        let next = columns.last().map_or(left, |&(x, cw, _)| x + cw + GAP);
        if columns.is_empty() || next + w <= screen_w - MARGIN {
            columns.push((next, w, vec![one(next)]));
        } else if let Some((x, cw, column)) = columns.last_mut() {
            *cw = cw.max(w);
            column.push(one(*x));
        }
    }
    columns
        .into_iter()
        .map(|(_, _, stops)| Column {
            band: band(tree, &stops, around),
            stops,
        })
        .collect()
}

/// The column's state between frames.
#[derive(Debug, Default)]
pub(super) struct ColumnFit {
    /// Where the fit last put each body (left, top).
    placed: BTreeMap<FrameId, [Unit; 2]>,
    /// The bodies found somewhere else (the user's move, a saved place):
    /// left where they are.
    left: BTreeSet<FrameId>,
    /// How many of the Objective Timer's lines fit (none: every line).
    objective_lines: Option<usize>,
    /// How many lines the Objective Timer has before the cut.
    objective_full: Option<usize>,
}

impl ColumnFit {
    /// `lines` cut to the Objective Timer's lines that fit, top first.
    pub(super) fn cut<T>(&mut self, mut lines: Vec<T>) -> Vec<T> {
        self.objective_full = Some(lines.len());
        if let Some(n) = self.objective_lines {
            lines.truncate(n.max(1));
        }
        lines
    }

    /// Whether the fit may move `item` (it is where the fit left it).
    fn holds(&mut self, tree: &Tree, item: &Item) -> bool {
        if self.left.contains(&item.body) {
            return false;
        }
        let Some(&[x, y]) = self.placed.get(&item.body) else {
            return true;
        };
        let here = tree
            .rect(item.body)
            .is_some_and(|r| (r.x - x).abs() < f32::EPSILON && (r.y - y).abs() < f32::EPSILON);
        if !here {
            self.placed.remove(&item.body);
            self.left.insert(item.body);
        }
        here
    }

    /// `rows` (each a widget and the one beside it, top first) without the
    /// widgets the fit leaves alone.
    fn held(&mut self, tree: &Tree, rows: &[[Option<Item>; 2]]) -> Vec<Vec<Item>> {
        rows.iter()
            .map(|row| {
                row.iter()
                    .flatten()
                    .copied()
                    .filter(|item| self.holds(tree, item))
                    .collect()
            })
            .collect()
    }

    /// The columns `rows` take ([`wrap`]), the Objective Timer at every
    /// line, then cut to the lines its column holds (that count).
    fn columns(
        &mut self,
        tree: &Tree,
        rows: &[[Option<Item>; 2]],
        around: &Around,
    ) -> (Vec<Column>, Option<usize>) {
        let mut held = self.held(tree, rows);
        if let (Some(objectives), Some(n)) = (around.objectives, self.objective_full) {
            for item in held.iter_mut().flatten().filter(|i| i.body == objectives) {
                item.h = item.h.max(lines_h(n));
            }
        }
        let (stops, band) = layout(tree, &held, around);
        let mut columns = wrap(tree, stops, band, around);
        let mut lines = None;
        for column in &mut columns {
            let [top, bottom] = column.band;
            let Some(n) = objective_room(&column.stops, around.objectives, top, bottom) else {
                continue;
            };
            for stop in &mut column.stops {
                for (item, _) in &mut stop.items {
                    if around.objectives == Some(item.body) {
                        item.h = item.h.min(lines_h(n.max(1)));
                    }
                }
                stop.h = stop.items.iter().map(|(i, _)| i.h).fold(0.0, Unit::max);
            }
            lines = Some(n);
        }
        (columns, lines)
    }

    /// How many of the Objective Timer's (`objectives`) lines fit beside
    /// the other widgets of `rows`, kept for [`Self::cut`].
    pub(super) fn room(
        &mut self,
        tree: &Tree,
        rows: &[[Option<Item>; 2]],
        around: &Around,
    ) -> Option<usize> {
        self.objective_lines = self.columns(tree, rows, around).1;
        self.objective_lines
    }

    /// Places `rows` on the screen. Returns the names of the widgets moved.
    pub(super) fn place(
        &mut self,
        tree: &mut Tree,
        rows: &[[Option<Item>; 2]],
        around: &Around,
    ) -> Vec<&'static str> {
        let (columns, _) = self.columns(tree, rows, around);
        let mut moved = Vec::new();
        for column in &columns {
            let [top, bottom] = column.band;
            let heights: Vec<(Unit, Unit)> = column.stops.iter().map(|s| (s.y, s.h)).collect();
            for (stop, y) in column.stops.iter().zip(tops(&heights, top, bottom)) {
                for &(item, x) in &stop.items {
                    let Some(r) = tree.rect(item.body) else {
                        continue;
                    };
                    if r.x.to_bits() != x.to_bits() || r.y.to_bits() != y.to_bits() {
                        tree.set_rect(item.body, Rect::new(x, y, r.w, r.h));
                        moved.push(item.name);
                    }
                    self.placed.insert(item.body, [x, y]);
                }
            }
        }
        self.placed.retain(|&b, _| tree.rect(b).is_some());
        self.left.retain(|&b| tree.rect(b).is_some());
        moved
    }
}

/// What the column keeps clear of besides the screen: the other shown
/// widgets above it (Gold, FPS, Health, Distance, ...), and the Objective
/// Timer whose lines are cut to the room.
#[derive(Debug, Default)]
pub(super) struct Around {
    /// The other widgets' rects with their lines.
    pub(super) others: Vec<Rect>,
    /// The Objective Timer's body.
    pub(super) objectives: Option<FrameId>,
}

impl Around {
    /// The shown widgets but `column`'s bodies.
    pub(super) fn find(tree: &mut Tree, column: &[FrameId], objectives: Option<FrameId>) -> Self {
        let others = eden_ui::game::line_widget::shown_bodies(tree)
            .into_iter()
            .filter(|(b, _)| !column.contains(b))
            .map(|(_, r)| r)
            .collect();
        Self { others, objectives }
    }
}

/// The column's stops and the band it may take (`[top, bottom]`).
/// Where a stop would lie over the chat window's
/// state button (on the screen's left edge), the column moves right of it.
fn layout(tree: &Tree, rows: &[Vec<Item>], around: &Around) -> (Vec<Stop>, [Unit; 2]) {
    let screen_w = tree.scale().screen[0];
    let plain = stops(rows, screen_w, 0.0);
    let plain_band = band(tree, &plain, around);
    let heights: Vec<(Unit, Unit)> = plain.iter().map(|s| (s.y, s.h)).collect();
    let toggle = widget_place::chat_toggle(tree);
    let left = plain
        .iter()
        .flat_map(|s| &s.items)
        .map(|&(_, x)| x)
        .fold(Unit::INFINITY, Unit::min);
    let under = toggle.filter(|t| {
        plain
            .iter()
            .zip(tops(&heights, plain_band[0], plain_band[1]))
            .any(|(stop, y)| {
                let across = stop
                    .items
                    .iter()
                    .any(|&(i, x)| x < t.right() && t.x < x + i.origin.w);
                across && y < t.bottom() && t.y < y + stop.h
            })
    });
    match under {
        Some(t) if t.right() + GAP > left => {
            let moved = stops(rows, screen_w, t.right() + GAP - left);
            let moved_band = band(tree, &moved, around);
            (moved, moved_band)
        }
        _ => (plain, plain_band),
    }
}

/// The band `stops` may take, `[top, bottom]`: from under the lowest other
/// widget above the column's first place and across it (else the screen's
/// margin) down to [`bottom`].
fn band(tree: &Tree, stops: &[Stop], around: &Around) -> [Unit; 2] {
    let items = || stops.iter().flat_map(|s| &s.items);
    let left = items().map(|&(_, x)| x).fold(Unit::INFINITY, Unit::min);
    let right = items().map(|&(i, x)| x + i.origin.w).fold(0.0, Unit::max);
    let first = stops.iter().map(|s| s.y).fold(Unit::INFINITY, Unit::min);
    let top = around
        .others
        .iter()
        .filter(|r| r.x < right && left < r.right() && r.y < first)
        .map(|r| r.bottom() + GAP)
        .fold(MARGIN, Unit::max);
    [top, bottom(tree, stops)]
}

/// The column's stops, `shift` right of the default places: a row's second
/// widget beside its first where the screen's width holds it, else under it.
fn stops(rows: &[Vec<Item>], screen_w: Unit, shift: Unit) -> Vec<Stop> {
    let mut out = Vec::new();
    for row in rows {
        let Some((first, rest)) = row.split_first() else {
            continue;
        };
        let mut stop = Stop {
            items: vec![(*first, first.origin.x + shift)],
            y: first.origin.y,
            h: first.h,
        };
        for item in rest {
            let right = item.origin.x + shift + item.origin.w;
            if right <= screen_w - MARGIN {
                stop.items.push((*item, item.origin.x + shift));
                stop.h = stop.h.max(item.h);
            } else {
                out.push(stop);
                stop = Stop {
                    items: vec![(*item, first.origin.x + shift)],
                    y: first.origin.y,
                    h: item.h,
                };
            }
        }
        out.push(stop);
    }
    out
}

/// The lowest the column may reach: the screen's bottom, or above the
/// client's Menu bar where it is under the column
/// (`widget_place::bottom_limit`, the widgets' one rule).
fn bottom(tree: &Tree, stops: &[Stop]) -> Unit {
    let items = || stops.iter().flat_map(|s| &s.items);
    let left = items().map(|&(_, x)| x).fold(Unit::INFINITY, Unit::min);
    let right = items().map(|&(i, x)| x + i.origin.w).fold(0.0, Unit::max);
    widget_place::bottom_limit(tree, left, right)
}

/// How many Objective Timer lines fit in the room the other stops leave
/// between `top` and `bottom`.
fn objective_room(
    stops: &[Stop],
    objectives: Option<FrameId>,
    top: Unit,
    bottom: Unit,
) -> Option<usize> {
    let objectives = objectives?;
    let at = stops
        .iter()
        .position(|s| s.items.iter().any(|(i, _)| i.body == objectives))?;
    let others: Unit = stops
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != at)
        .map(|(_, s)| s.h + GAP)
        .sum();
    let room = (bottom - top - others).max(0.0) / LINE_H;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small, non-negative line count"
    )]
    let lines = room.floor() as usize;
    Some(lines)
}

/// Each stop's top (`(default top, height)`, top first): its default where
/// it ends above `bottom`, under the stop above it; a stop past `bottom`
/// moves up, the stops above it only as far as they must; none above
/// `top` (the band's, [`band`]).
fn tops(stops: &[(Unit, Unit)], top: Unit, bottom: Unit) -> Vec<Unit> {
    let mut ys: Vec<Unit> = Vec::with_capacity(stops.len());
    let mut floor = Unit::NEG_INFINITY;
    for &(y, h) in stops {
        let y = y.max(floor);
        ys.push(y);
        floor = y + h + GAP;
    }
    let mut limit = bottom;
    for (y, &(_, h)) in ys.iter_mut().zip(stops).rev() {
        *y = y.min(limit - h);
        limit = *y - GAP;
    }
    let mut floor = top;
    for (y, &(_, h)) in ys.iter_mut().zip(stops) {
        *y = y.max(floor);
        floor = *y + h + GAP;
    }
    ys
}

#[cfg(test)]
mod tests {
    use super::{GAP, MARGIN, tops};

    /// The tops: kept where the screen holds them; moved up from the
    /// bottom only as far as needed; never above the margin. Fails when `tops`
    /// returns the defaults.
    #[test]
    fn the_column_moves_up_only_as_far_as_the_screen_needs() {
        let stops = [(268.0, 90.0), (430.0, 36.0), (480.0, 160.0)];
        assert_eq!(
            tops(&stops, MARGIN, 792.0),
            vec![268.0, 430.0, 480.0],
            "fits"
        );
        let ys = tops(&stops, MARGIN, 592.0);
        assert_eq!(ys.last().copied(), Some(592.0 - 160.0));
        assert_eq!(ys.first().copied(), Some(268.0), "the Timer stays");
        let ys = tops(&stops, MARGIN, 292.0);
        assert_eq!(ys.first().copied(), Some(MARGIN), "up to the top");
        for (pair, &(_, h)) in ys.windows(2).zip(&stops) {
            if let [a, b] = pair {
                assert!(a + h + GAP <= *b + 0.01, "{ys:?}: no overlap");
            }
        }
    }
}
