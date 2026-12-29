//! Customize mode's move handles: one over each HUD window while the Options
//! window's Interface page is shown.
//!
//! | Here | Client |
//! |---|---|
//! | [`PlaceHandles::open`] | a handle over each listed window; it snapshots the window's saved place and takes its rect |
//! | [`PlaceHandles::sync`] | the handle dragged or resized re-places the target with its anchors re-derived ([`lock_flags`]); the handle follows a target that moved by itself |
//! | [`PlaceHandles::on_notify`] | at a move or size end the handle snaps to the target and the window's place is saved (the tree saves a keyed window's row) |
//! | [`PlaceHandles::undo`] | "Undo Changes": each window back to its snapshot |
//! | the tree's grips ([`Control::place_handle`]) | 8 × 8 squares centred on the corners and edge midpoints, reaching 4 units OUTSIDE the rect, then the move element inside; a press on any element takes the key focus |
//! | [`PlaceHandle`] | the drawing, below |
//!
//! The drawing (every border is one-pixel lines textured by a 32-bit mask, bit
//! `i` lit at unit `i mod 32` along each edge):
//! - the colour: `0xFFFFFF00` while the handle has the key focus, else
//!   `0xFFFFFFFF` while the pointer is over one of its elements, else
//!   `0xFFC8C8C8`;
//! - the TARGET's rect, solid (mask `0xFFFFFFFF`);
//! - the handle's own rect, dashed (mask `0x0F0F0F0F`), when its size is more
//!   than 8 units from the target's (`dx² + dy² > 64`);
//! - with the key focus only, the eight squares, solid outlines;
//! - always, the target's title: the default text style, effects `0x40`, colour `0xFFFFFF00`,
//!   in the handle's rect moved one unit right and one unit up.
//!
//! [`lock_flags`] gives the anchors: left (`0x02`) when `|x| <= |x + w − W|`,
//! else right (`0x08`); unless forced to an edge, centre (`0`) wins when its
//! distance is below both; y likewise, bottom (`0x04`) / top (`0x10`).
//!
//! Eden's divergences: the dash phase starts at each edge's top or left end
//! (Assumed); no arrow-key nudge, no double-click restore. A keyed HUD piece's
//! new place is saved as its row (`Tree::save_hud_position`).

use eden_client::ui_strings::StringKey;

use super::layout::{FramePosition, frame_flags};
use super::skin;
use super::strings::{TextSlot, shown};
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::tree::PLACE_GRIP_HALF;
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect, Resources, Tree,
    Unit,
};

/// The border's colour with the key focus (`0xFFFFFF00`).
const FOCUSED: [u8; 4] = [0xff, 0xff, 0x00, 0xff];
/// The border's colour under the pointer (`0xFFFFFFFF`).
const TRACKED: [u8; 4] = [0xff; 4];
/// The border's colour otherwise (`0xFFC8C8C8`).
const IDLE: [u8; 4] = [0xc8, 0xc8, 0xc8, 0xff];
/// The title's colour (`0xFFFFFF00`).
const TITLE: [u8; 4] = [0xff, 0xff, 0x00, 0xff];
/// The mask for a solid line.
const SOLID: u32 = 0xffff_ffff;
/// The mask for the handle's own rect: four units on, four off.
const DASHED: u32 = 0x0f0f_0f0f;
/// The mask's period, frame units (one texel per unit, 32 texels).
const PERIOD: u32 = 32;
/// The handle's own rect is drawn when its size is this far from the
/// target's (squared: `dx² + dy² > 64`).
const APART_SQ: Unit = 64.0;
/// The title's offset from the handle's top-left corner, y-down: one unit
/// right (the client also lifts it one unit; Eden keeps the title at the
/// handle's top so it stays inside its frame, a one-unit divergence).
const TITLE_OFFSET: [Unit; 2] = [1.0, 0.0];
/// The tree's resize floor.
const MIN_SIDE: Unit = 10.0;
/// A caption tall enough to cover any handle: the whole handle moves it.
const WHOLE: Unit = 1.0e6;

/// The lock flags for a top-down `rect` on a `screen`-sized parent.
pub fn lock_flags(rect: Rect, screen: [Unit; 2], force_edge: bool) -> u32 {
    let [w, h] = screen;
    let pick = |near: Unit, far: Unit, centre: Unit, near_flag: u32, far_flag: u32| {
        if !force_edge && centre < near && centre < far {
            0
        } else if near <= far {
            near_flag
        } else {
            far_flag
        }
    };
    let left = rect.x.abs();
    let right = (rect.x + rect.w - w).abs();
    let across = (rect.x + rect.w * 0.5 - w * 0.5).abs();
    // y-up: the near edge is the bottom.
    let bottom = (h - (rect.y + rect.h)).abs();
    let top = rect.y.abs();
    let down = (rect.y + rect.h * 0.5 - h * 0.5).abs();
    pick(left, right, across, frame_flags::LEFT, frame_flags::RIGHT)
        | pick(bottom, top, down, frame_flags::BOTTOM, frame_flags::TOP)
}

/// The runs of `mask` along an edge `len` units long: `(start, length)` of
/// each lit stretch, bit `i` lighting unit `i mod 32`.
#[allow(clippy::cast_precision_loss)] // unit counts far below 2^24
fn lit_runs(len: Unit, mask: u32) -> Vec<(Unit, Unit)> {
    if mask == SOLID {
        return vec![(0.0, len.max(0.0))];
    }
    let mut runs: Vec<(Unit, Unit)> = Vec::new();
    let mut prev_lit = false;
    // Whole units; the last one is cut at `len`.
    for i in (0..u32::MAX).take_while(|i| (*i as Unit) < len) {
        let lit = (mask >> (i % PERIOD)) & 1 == 1;
        let at = i as Unit;
        let end = (at + 1.0).min(len);
        match runs.last_mut() {
            Some(run) if lit && prev_lit => run.1 = end - run.0,
            _ if lit => runs.push((at, end - at)),
            _ => {}
        }
        prev_lit = lit;
    }
    runs
}

/// A one-pixel line along each edge of `r`, lit where `mask` is.
fn border(out: &mut DrawList, r: Rect, view: &FrameView<'_>, colour: [u8; 4], mask: u32) {
    let s = view.scale;
    let px = 1.0 / s.px_per_unit.max(f32::EPSILON);
    for (at, len) in lit_runs(r.w, mask) {
        skin::solid(out, Rect::new(r.x + at, r.y, len, px), s, colour);
        skin::solid(
            out,
            Rect::new(r.x + at, r.bottom() - px, len, px),
            s,
            colour,
        );
    }
    for (at, len) in lit_runs(r.h, mask) {
        skin::solid(out, Rect::new(r.x, r.y + at, px, len), s, colour);
        skin::solid(out, Rect::new(r.right() - px, r.y + at, px, len), s, colour);
    }
}

/// One handle's frame content (module docs).
#[derive(Debug)]
pub struct PlaceHandle {
    title: Option<TextSlot>,
    /// The target's rect relative to the handle's origin.
    target: Rect,
}

impl PlaceHandle {
    /// The eight squares' centres: corners, then edge midpoints, in the
    /// hit-test's element order.
    fn grips(r: Rect) -> [[Unit; 2]; 8] {
        let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
        let (mx, my) = (f32::midpoint(x0, x1), f32::midpoint(y0, y1));
        [
            [x0, y0],
            [x1, y0],
            [x1, y1],
            [x0, y1],
            [mx, y0],
            [x1, my],
            [mx, y1],
            [x0, my],
        ]
    }
}

impl Control for PlaceHandle {
    fn kind(&self) -> &'static str {
        "place_handle"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let colour = if view.focused {
            FOCUSED
        } else if view.hovered {
            TRACKED
        } else {
            IDLE
        };
        let t = self.target;
        border(
            out,
            Rect::new(r.x + t.x, r.y + t.y, t.w, t.h),
            view,
            colour,
            SOLID,
        );
        let (dw, dh) = (t.w - r.w, t.h - r.h);
        if dw * dw + dh * dh > APART_SQ {
            border(out, r, view, colour, DASHED);
        }
        if view.focused {
            let side = 2.0 * PLACE_GRIP_HALF;
            for [x, y] in Self::grips(r) {
                let sq = Rect::new(x - PLACE_GRIP_HALF, y - PLACE_GRIP_HALF, side, side);
                border(out, sq, view, colour, SOLID);
            }
        }
        let Some((text, generation)) = self.title.as_ref().and_then(|t| shown(t, res.strings()))
        else {
            return;
        };
        let [ox, oy] = TITLE_OFFSET;
        let at = Rect::new(r.x + ox, r.y + oy, r.w.max(0.0), r.h.max(0.0));
        let req = TextRequest {
            text: text.rich(),
            rect: at,
            style: u32::MAX,
            extra_effects: effect::SOFT_SHADOW,
            colour: Some(TITLE),
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        text::frame_text(out, res, &req, view);
    }

    fn focusable(&self) -> bool {
        true
    }

    fn tab_stop(&self) -> bool {
        false
    }

    fn place_handle(&self) -> bool {
        true
    }
}

/// One window under a handle.
#[derive(Debug, Clone, Copy)]
struct Handle {
    frame: FrameId,
    target: FrameId,
    /// The target's rect as last applied or seen.
    last: Rect,
    /// The rect at open.
    snapshot: Rect,
    /// Never a centred anchor for this target.
    force_edge: bool,
}

/// A window customize mode places: its root-child frame, its title, and
/// whether it keeps to an edge.
#[derive(Debug, Clone, Copy)]
pub struct PlaceTarget {
    /// The window's frame (a child of the root).
    pub frame: FrameId,
    /// The frame's title.
    pub title: Option<StringKey>,
    /// Whether the target keeps to an edge (never centred).
    pub force_edge: bool,
}

/// The open handles.
#[derive(Debug, Default)]
pub struct PlaceHandles {
    handles: Vec<Handle>,
}

impl PlaceHandles {
    /// A handle over each shown target.
    pub fn open(tree: &mut Tree, targets: &[PlaceTarget]) -> Self {
        let root = tree.root();
        let mut handles = Vec::new();
        for t in targets {
            if !tree.visible(t.frame) {
                continue;
            }
            let Some(rect) = tree.rect(t.frame) else {
                continue;
            };
            let mut spec = FrameSpec::new(
                rect,
                Box::new(PlaceHandle {
                    title: t.title.map(TextSlot::new),
                    target: Rect::new(0.0, 0.0, rect.w, rect.h),
                }),
            );
            spec.nonclient = Some(Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, WHOLE),
                super::window_styles::WindowKind::Customize,
                [MIN_SIDE, MIN_SIDE],
            ));
            // Added last on the HUD's layer: over every window (the caller
            // raises its dialog over them).
            let frame = tree.add(root, spec);
            handles.push(Handle {
                frame,
                target: t.frame,
                last: rect,
                snapshot: rect,
                force_edge: t.force_edge,
            });
        }
        Self { handles }
    }

    /// Whether any handle is open.
    pub fn is_open(&self) -> bool {
        !self.handles.is_empty()
    }

    /// One frame: a moved handle re-places its target; a target that moved
    /// by itself takes its handle along; a target gone takes its handle.
    pub fn sync(&mut self, tree: &mut Tree) {
        let root = tree.root();
        let screen = tree.rect(root).map_or([0.0, 0.0], |r| [r.w, r.h]);
        self.handles.retain(|h| {
            let live = tree.rect(h.target).is_some() && tree.parent(h.target) == Some(root);
            if !live {
                tree.remove(h.frame);
            }
            live
        });
        for h in &mut self.handles {
            let (Some(handle), Some(target)) = (tree.rect(h.frame), tree.rect(h.target)) else {
                continue;
            };
            if handle != h.last {
                place(tree, h.target, handle, screen, h.force_edge);
                h.last = tree.rect(h.target).unwrap_or(handle);
            } else if target != h.last {
                tree.set_rect(h.frame, target);
                h.last = target;
            }
            tree.set_visible(h.frame, tree.visible(h.target));
            show_target(tree, h.frame, h.last);
        }
    }

    /// A handle's move or size end: the target placed for the last time
    /// (saved when it is a keyed window), and the handle snapped to it. `true`
    /// when it was a handle's.
    pub fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let (Notify::Moved(id) | Notify::Resized(id)) = n else {
            return false;
        };
        if !self.handles.iter().any(|h| h.frame == id) {
            return false;
        }
        self.sync(tree);
        for h in self.handles.iter().filter(|h| h.frame == id) {
            if let Some(target) = tree.rect(h.target) {
                tree.set_rect(h.frame, target);
                show_target(tree, h.frame, target);
            }
        }
        true
    }

    /// Whether a target was placed away from its rect at open (a window not
    /// equivalent to its snapshot enables "Undo Changes").
    pub fn changed(&self) -> bool {
        self.handles.iter().any(|h| h.last != h.snapshot)
    }

    /// "Undo Changes": every target back to its rect at open.
    pub fn undo(&mut self, tree: &mut Tree) {
        let root = tree.root();
        let screen = tree.rect(root).map_or([0.0, 0.0], |r| [r.w, r.h]);
        for h in &mut self.handles {
            place(tree, h.target, h.snapshot, screen, h.force_edge);
            tree.set_rect(h.frame, h.snapshot);
            h.last = h.snapshot;
            show_target(tree, h.frame, h.snapshot);
        }
    }

    /// Removes the handles.
    pub fn close(&mut self, tree: &mut Tree) {
        for h in self.handles.drain(..) {
            tree.remove(h.frame);
        }
    }
}

/// Tells the handle `frame` where its target is (`target`, parent-relative).
fn show_target(tree: &mut Tree, frame: FrameId, target: Rect) {
    let Some(handle) = tree.rect(frame) else {
        return;
    };
    if let Some(c) = tree.control_mut::<PlaceHandle>(frame) {
        c.target = Rect::new(target.x - handle.x, target.y - handle.y, target.w, target.h);
    }
}

/// An anchored frame takes the re-derived anchors; any other window moves as a
/// drop would.
fn place(tree: &mut Tree, target: FrameId, rect: Rect, screen: [Unit; 2], force_edge: bool) {
    // The target's size query answers the size it takes (the skill bar's
    // and the weapon bar's grids); the left and bottom edges stay (the y-up
    // origin). Assumed.
    let [w, h] = tree.size_query(target, [rect.w, rect.h]);
    let rect = Rect::new(rect.x, rect.bottom() - h, w, h);
    // A HUD piece at its code's rect (unanchored, no row) is anchored too,
    // or its move is never saved as its row.
    if tree.is_anchored(target) || tree.hud_key(target).is_some() {
        let flags = lock_flags(rect, screen, force_edge);
        let position = FramePosition::from_rect(rect, screen, flags);
        // A HUD piece's row takes the place (else a loaded row snaps it back).
        tree.save_hud_position(target, position, force_edge);
    } else {
        tree.set_window_rect(target, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes_are_four_on_four_off() {
        assert_eq!(lit_runs(10.0, SOLID), vec![(0.0, 10.0)]);
        assert_eq!(lit_runs(10.0, DASHED), vec![(0.0, 4.0), (8.0, 2.0)]);
        assert_eq!(lit_runs(3.5, DASHED), vec![(0.0, 3.5)]);
    }
}
