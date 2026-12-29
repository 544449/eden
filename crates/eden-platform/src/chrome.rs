//! The borderless window's own frame: where a press moves or resizes it.
//!
//! Eden-original; no reference-project provenance. **An Eden addition, not
//! client behaviour**: the client's borderless window is moved and resized by
//! the OS only, and a window with no decorations would otherwise be stuck where
//! it opened.
//!
//! [`frame_hit`] is the one decision: given where the cursor is, the window's
//! size and whether it is maximised, the press is a resize at an edge, a move
//! in the top strip, or nothing. The caller asks it only for a press nothing
//! else took (the caption buttons, then the UI under the strip), and turns
//! the answer into [`crate::WindowCommand::DragResize`] or
//! [`crate::WindowCommand::DragMove`].

use crate::surface::ResizeEdge;

/// How far in from each window edge a press resizes, physical pixels.
/// Eden's number.
pub const RESIZE_BORDER: f32 = 6.0;

/// The height of the top strip a press drags the window by, physical pixels.
/// Eden's number.
pub const DRAG_STRIP: f32 = 28.0;

/// What a press at a point of a borderless window's client area does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameHit {
    /// Drag the window.
    Move,
    /// Resize it from this edge or corner.
    Resize(ResizeEdge),
}

/// Where a press at `cursor` lands on a borderless window of `size`, both in
/// physical pixels with the origin at the client area's top-left.
///
/// - Outside the window (or not a number): `None`.
/// - Within [`RESIZE_BORDER`] of an edge: that edge; of two, the corner.
///   **Never while `maximised`**: a maximised window has no edges to drag.
/// - Else above [`DRAG_STRIP`]: [`FrameHit::Move`].
/// - Else `None`.
///
/// Each band is half-open, `[0, RESIZE_BORDER)` and `[size − RESIZE_BORDER,
/// size)`, so a point exactly `RESIZE_BORDER` in from an edge is inside.
pub fn frame_hit(cursor: [f32; 2], size: [f32; 2], maximised: bool) -> Option<FrameHit> {
    let [x, y] = cursor;
    let [w, h] = size;
    if !((0.0..w).contains(&x) && (0.0..h).contains(&y)) {
        return None;
    }
    if !maximised {
        let west = x < RESIZE_BORDER;
        let east = x >= w - RESIZE_BORDER;
        let north = y < RESIZE_BORDER;
        let south = y >= h - RESIZE_BORDER;
        let edge = match (north, south, west, east) {
            (true, _, true, _) => Some(ResizeEdge::NorthWest),
            (true, _, _, true) => Some(ResizeEdge::NorthEast),
            (_, true, true, _) => Some(ResizeEdge::SouthWest),
            (_, true, _, true) => Some(ResizeEdge::SouthEast),
            (true, ..) => Some(ResizeEdge::North),
            (_, true, ..) => Some(ResizeEdge::South),
            (_, _, true, _) => Some(ResizeEdge::West),
            (_, _, _, true) => Some(ResizeEdge::East),
            _ => None,
        };
        if let Some(edge) = edge {
            return Some(FrameHit::Resize(edge));
        }
    }
    (y < DRAG_STRIP).then_some(FrameHit::Move)
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "whole-pixel fixtures: exact in f32")]
mod tests {
    use super::{DRAG_STRIP, FrameHit, RESIZE_BORDER, frame_hit};
    use crate::surface::ResizeEdge;

    const SIZE: [f32; 2] = [800.0, 600.0];

    fn hit(x: f32, y: f32) -> Option<FrameHit> {
        frame_hit([x, y], SIZE, false)
    }

    /// Each edge band ends exactly at `RESIZE_BORDER`: one pixel in, the
    /// edge; at the border, not.
    ///
    /// Fails if the bands are widened by one (`<=`): the points at the border
    /// resize.
    #[test]
    fn each_edge_resizes_up_to_its_border_and_not_past_it() {
        let inside = RESIZE_BORDER - 1.0;
        let mid = [400.0, 300.0];
        assert_eq!(
            hit(inside, mid[1]),
            Some(FrameHit::Resize(ResizeEdge::West))
        );
        assert_eq!(hit(RESIZE_BORDER, mid[1]), None);
        assert_eq!(
            hit(SIZE[0] - RESIZE_BORDER, mid[1]),
            Some(FrameHit::Resize(ResizeEdge::East))
        );
        assert_eq!(hit(SIZE[0] - RESIZE_BORDER - 1.0, mid[1]), None);
        assert_eq!(
            hit(mid[0], SIZE[1] - 1.0),
            Some(FrameHit::Resize(ResizeEdge::South))
        );
        assert_eq!(hit(mid[0], SIZE[1] - RESIZE_BORDER - 1.0), None);
        assert_eq!(hit(mid[0], 0.0), Some(FrameHit::Resize(ResizeEdge::North)));
        // The top band ends in the drag strip, not in nothing.
        assert_eq!(hit(mid[0], RESIZE_BORDER), Some(FrameHit::Move));
    }

    /// Where two bands meet, the corner.
    #[test]
    fn the_four_corners_resize_diagonally() {
        let far = [SIZE[0] - 1.0, SIZE[1] - 1.0];
        assert_eq!(hit(0.0, 0.0), Some(FrameHit::Resize(ResizeEdge::NorthWest)));
        assert_eq!(
            hit(far[0], 0.0),
            Some(FrameHit::Resize(ResizeEdge::NorthEast))
        );
        assert_eq!(
            hit(0.0, far[1]),
            Some(FrameHit::Resize(ResizeEdge::SouthWest))
        );
        assert_eq!(
            hit(far[0], far[1]),
            Some(FrameHit::Resize(ResizeEdge::SouthEast))
        );
    }

    /// The strip moves down to `DRAG_STRIP` and no further.
    ///
    /// Fails if the strip test is `<=`: the row at the strip moves.
    #[test]
    fn the_top_strip_moves_and_ends_at_its_height() {
        assert_eq!(hit(400.0, DRAG_STRIP - 1.0), Some(FrameHit::Move));
        assert_eq!(hit(400.0, DRAG_STRIP), None);
        assert_eq!(hit(400.0, 300.0), None);
    }

    /// A maximised window has no resize edges: the top edge is strip, the
    /// others nothing.
    ///
    /// Fails if the `maximised` guard is dropped: the corners resize.
    #[test]
    fn a_maximised_window_never_resizes() {
        for (x, y) in [
            (0.0, 0.0),
            (SIZE[0] - 1.0, 0.0),
            (0.0, 300.0),
            (SIZE[0] - 1.0, 300.0),
            (400.0, SIZE[1] - 1.0),
            (0.0, SIZE[1] - 1.0),
        ] {
            let got = frame_hit([x, y], SIZE, true);
            assert!(
                !matches!(got, Some(FrameHit::Resize(_))),
                "({x}, {y}) resized a maximised window: {got:?}"
            );
        }
        assert_eq!(frame_hit([0.0, 0.0], SIZE, true), Some(FrameHit::Move));
        assert_eq!(frame_hit([0.0, 300.0], SIZE, true), None);
    }

    /// Adversarial: outside the window, at its far edge, or not a number.
    #[test]
    fn outside_or_nan_hits_nothing() {
        for p in [
            [-1.0, 10.0],
            [10.0, -1.0],
            [SIZE[0], 10.0],
            [10.0, SIZE[1]],
            [f32::NAN, 10.0],
            [10.0, f32::INFINITY],
        ] {
            assert_eq!(frame_hit(p, SIZE, false), None, "{p:?}");
        }
        // A window too small for its bands: every point is an edge, none
        // panics.
        assert_eq!(
            frame_hit([1.0, 1.0], [2.0, 2.0], false),
            Some(FrameHit::Resize(ResizeEdge::NorthWest))
        );
        assert_eq!(frame_hit([0.0, 0.0], [0.0, 0.0], false), None);
    }
}
