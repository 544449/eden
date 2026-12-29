//! When the controls overflow, the buttons shrink to still fit the text and not
//! overflow.
//!
//! The client has no row layout to follow: each button of a pregame row is
//! placed on its own by its form row (the form's position), e.g. `[UiCharSelect]`'s
//! `Logout=12,734,120,32,lzb` … `CharDelete= 892,734,120,32,rzb`, so at a large interface scale the
//! left-locked and the right-locked groups run into each other. The rule here is Eden's:
//!
//! - a row is the visible buttons given, in x order; nothing changes unless
//!   two neighbours overlap or a button is narrower than its minimum;
//! - a button narrower than its minimum (a longer language's label) grows
//!   to it when the row has room: its right-hand neighbours are pushed
//!   right as far as they would overlap (a gap takes the push first), and
//!   past the row's right edge pushed back left the same way; without room
//!   the row is left as placed;
//! - the row keeps its outer edges (the first button's left, the last one's
//!   right) and the gaps its buttons had (an overlap counts as no gap);
//! - widths shrink widest-slack first (water-filling over `width − minimum`),
//!   never below a button's minimum: its label's width plus the frame's
//!   padding, which the caller measures;
//! - if even the minimums do not fit, the row is left as placed (the
//!   client's behaviour).
//!
//! Each button keeps its anchor flags, so the row stays put until the next
//! placement by the form, which the screens redo on every resize and
//! re-scale, and then fit again.

use super::layout::FramePosition;
use super::{FrameId, Rect, Tree, Unit};

/// One button of a row and the narrowest it may get.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowButton {
    /// The button.
    pub id: FrameId,
    /// Its label's width plus the frame's padding.
    pub min_w: Unit,
}

/// Overlap below this is rounding, not an overlap.
const EPS: Unit = 1e-3;

/// The widths `widths` shrink to so they lose `excess` in all, widest slack
/// first and none below `mins`; `None` when the slack is short.
#[must_use]
pub fn shrink(widths: &[Unit], mins: &[Unit], excess: Unit) -> Option<Vec<Unit>> {
    let slack: Vec<Unit> = widths
        .iter()
        .zip(mins)
        .map(|(w, m)| (w - m).max(0.0))
        .collect();
    if excess <= 0.0 {
        return Some(widths.to_vec());
    }
    if slack.iter().sum::<Unit>() + EPS < excess {
        return None;
    }
    // The level `t` every slack above it is cut to: the top `k` slacks,
    // sorted, lose `Σ s − k·t = excess`, with `t` between the k-th and the
    // (k+1)-th.
    let mut sorted = slack.clone();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let mut sum = 0.0;
    let mut level = 0.0;
    for (k, s) in sorted.iter().enumerate() {
        sum += s;
        let n = Unit::from(u16::try_from(k.saturating_add(1)).unwrap_or(u16::MAX));
        let t = (sum - excess) / n;
        let next = sorted.get(k.saturating_add(1)).copied().unwrap_or(0.0);
        if t >= next - EPS {
            level = t.max(0.0);
            break;
        }
    }
    Some(
        widths
            .iter()
            .zip(mins)
            .zip(&slack)
            .map(|((w, m), s)| if *s > level { m + level } else { *w })
            .collect(),
    )
}

/// Fits the row of `buttons` (one parent) as the module says. `true` when
/// it moved anything.
pub fn fit_row(tree: &mut Tree, buttons: &[RowButton]) -> bool {
    let mut row: Vec<(RowButton, Rect)> = buttons
        .iter()
        .filter(|b| tree.visible(b.id))
        .filter_map(|b| Some((*b, tree.rect(b.id)?)))
        .collect();
    row.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let overlaps = row
        .iter()
        .zip(row.iter().skip(1))
        .any(|(a, b)| a.1.right() > b.1.x + EPS);
    let (Some(first), Some(last)) = (row.first(), row.last()) else {
        return false;
    };
    if !overlaps {
        let rects: Vec<Rect> = row.iter().map(|(_, r)| *r).collect();
        let mins: Vec<Unit> = row.iter().map(|(b, _)| b.min_w).collect();
        let Some(spread) = grow(&rects, &mins, first.1.x, last.1.right()) else {
            return false;
        };
        for ((b, _), placed) in row.iter().zip(spread) {
            place(tree, b.id, placed);
        }
        return true;
    }
    let (left, right) = (first.1.x, last.1.right());
    let gaps: Vec<Unit> = row
        .iter()
        .zip(row.iter().skip(1))
        .map(|(a, b)| (b.1.x - a.1.right()).max(0.0))
        .collect();
    let widths: Vec<Unit> = row.iter().map(|(_, r)| r.w).collect();
    let mins: Vec<Unit> = row.iter().map(|(b, r)| b.min_w.min(r.w)).collect();
    let need: Unit = widths.iter().sum::<Unit>() + gaps.iter().sum::<Unit>();
    let Some(fitted) = shrink(&widths, &mins, need - (right - left)) else {
        return false;
    };
    let mut x = left;
    for (i, ((b, r), w)) in row.iter().zip(fitted).enumerate() {
        let placed = Rect::new(x, r.y, w, r.h);
        x += w + gaps.get(i).copied().unwrap_or(0.0);
        place(tree, b.id, placed);
    }
    true
}

/// `id` at `placed`, keeping its anchor flags.
fn place(tree: &mut Tree, id: FrameId, placed: Rect) {
    match (tree.position(id), tree.parent(id)) {
        (Some(pos), Some(parent)) => {
            let size = tree.content_size(parent);
            tree.set_position(id, FramePosition::from_rect(placed, size, pos.flags));
        }
        _ => tree.set_rect(id, placed),
    }
}

/// `rects` (a row in x order, no overlap) with each button grown to its
/// minimum in `mins`, its right-hand neighbours pushed right as far as they
/// would overlap (a gap takes the push up first) and, past `right`, pushed
/// back left the same way; `None` when no button grows or the grown row
/// does not fit between `left` and `right`.
#[must_use]
pub fn grow(rects: &[Rect], mins: &[Unit], left: Unit, right: Unit) -> Option<Vec<Rect>> {
    if !rects.iter().zip(mins).any(|(r, &m)| m > r.w + EPS) {
        return None;
    }
    let mut out: Vec<Rect> = Vec::with_capacity(rects.len());
    let mut end = Unit::NEG_INFINITY;
    for (r, &m) in rects.iter().zip(mins) {
        let x = r.x.max(end);
        let w = r.w.max(m);
        end = x + w;
        out.push(Rect::new(x, r.y, w, r.h));
    }
    let mut limit = right;
    for r in out.iter_mut().rev() {
        r.x = r.x.min(limit - r.w);
        limit = r.x;
    }
    out.first()
        .is_some_and(|r| r.x >= left - EPS)
        .then_some(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp, reason = "whole-unit widths")]

    use super::{grow, shrink};
    use crate::game::Rect;

    /// **A button narrower than its label grows to it** (the Russian Edit
    /// Account label wrapped to two lines past its 32-unit button). The
    /// char select's bottom row, Logout / Edit Account / Rename at 12, 132,
    /// 252 (120 wide) and Play at 652: Edit Account's 150 pushes Rename to
    /// 282 and the gap before Play takes the push; a grown row past the
    /// right edge is pushed back left; without room, or with every label
    /// fitting, nothing. Fails when nothing grows (the label keeps wrapping).
    #[test]
    fn a_button_grows_to_its_label_where_the_row_has_room() {
        let at = |x: f32| Rect::new(x, 734.0, 120.0, 32.0);
        let row = [at(12.0), at(132.0), at(252.0), at(652.0)];
        let mins = [60.0, 150.0, 80.0, 70.0];
        let grown = grow(&row, &mins, 12.0, 772.0).expect("room");
        let xs: Vec<f32> = grown.iter().map(|r| r.x).collect();
        assert_eq!(xs, vec![12.0, 132.0, 282.0, 652.0]);
        assert_eq!(grown[1].w, 150.0);
        let spaced = [at(12.0), at(152.0), at(292.0)];
        let back = grow(&spaced, &[60.0, 60.0, 150.0], 12.0, 412.0).expect("the gaps take it");
        let xs: Vec<f32> = back.iter().map(|r| r.x).collect();
        assert_eq!(xs, vec![12.0, 142.0, 262.0]);
        assert!(
            grow(&spaced, &[60.0, 60.0, 400.0], 12.0, 412.0).is_none(),
            "no room"
        );
        assert!(
            grow(&row, &[60.0; 4], 12.0, 772.0).is_none(),
            "every label fits"
        );
    }

    /// Widest slack first: 120/120/80 with minimums 50/90/40 (slacks 70,
    /// 30, 40) losing 40 cut the first and the third to a common slack of 35;
    /// the second (slack 30) is untouched. Losing 100 cuts all three to one
    /// slack, none under its minimum; past the total slack, no fit.
    #[test]
    fn the_widest_slack_goes_first_and_no_minimum_is_crossed() {
        let w = shrink(&[120.0, 120.0, 80.0], &[50.0, 90.0, 40.0], 40.0).expect("fits");
        assert_eq!(w, vec![85.0, 120.0, 75.0]);
        let w = shrink(&[120.0, 120.0, 80.0], &[50.0, 90.0, 40.0], 100.0).expect("fits");
        assert_eq!(w.iter().sum::<f32>(), 220.0);
        assert!(
            w.iter().zip([50.0, 90.0, 40.0]).all(|(w, m)| *w >= m),
            "{w:?}"
        );
        assert_eq!(
            shrink(&[120.0, 120.0], &[100.0, 100.0], 41.0),
            None,
            "short"
        );
    }
}
