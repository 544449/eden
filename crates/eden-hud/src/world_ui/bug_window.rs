//! The bug report window's host (`eden_ui::game::bug_report`): opened by
//! the map view once its frame is grabbed (`crate::map_view`), its clicks
//! queued for the map view, which writes the archive (`crate::bug_report`).
//!
//! Eden-original; no reference-project provenance.

use std::sync::Arc;

use eden_ui::game::bug_report::mark::Mark;
use eden_ui::game::bug_report::{BugAction, BugPlace, BugReportWindow, OptIns};
use eden_ui::game::{Notify, Resources, Tree};

use super::WorldUi;

/// The shot page's name.
pub(crate) const SHOT_PAGE: &str = "bug_report";
/// The same window once saved: the archive named, Open folder offered.
pub(crate) const SHOT_SAVED_PAGE: &str = "bug_report_saved";
/// The saved page's archive name.
const SHOT_ARCHIVE: &str = "eden-bug-20261215_000000_000.zip";
/// Its note, three lines.
const SHOT_NOTE: &str = "The gate flickers when the camera turns.\nIt happens after zoning.\n\
                         Marked: the arch on the left.";
/// The invented frame's blue channel.
const SHOT_BLUE: u8 = 96;
/// The invented frame's size, pixels.
const SHOT_FRAME: [u32; 2] = [1280, 800];

/// The window, while open, and its clicks since the map view last took them.
#[derive(Debug, Default)]
pub(crate) struct BugHost {
    window: Option<BugReportWindow>,
    actions: Vec<BugAction>,
}

impl WorldUi {
    /// Opens the window over `frame` (the grabbed frame's pixels and size,
    /// for its preview and marking); one already open stays.
    pub fn bug_open(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        frame: Option<(&[u8], [u32; 2])>,
    ) {
        if self.bug.window.is_none() {
            self.bug.window = Some(BugReportWindow::open(tree, res, BugPlace::World, frame));
        }
    }

    /// Whether the window is open.
    pub const fn bug_is_open(&self) -> bool {
        self.bug.window.is_some()
    }

    /// The window's clicks since the last call.
    pub fn take_bug_actions(&mut self) -> Vec<BugAction> {
        std::mem::take(&mut self.bug.actions)
    }

    /// The note as typed (empty with no window).
    pub fn bug_note(&self, tree: &mut Tree) -> String {
        self.bug.window.as_ref().map_or_default(|w| w.note(tree))
    }

    /// The opt-in boxes as ticked (none with no window).
    pub fn bug_opt_ins(&self, tree: &mut Tree) -> OptIns {
        self.bug.window.as_ref().map_or_default(|w| w.opt_ins(tree))
    }

    /// Mark the spot over `frame`, the grabbed frame at full size.
    pub fn bug_start_mark(&mut self, tree: &mut Tree, res: &mut Resources, frame: Arc<[u8]>) {
        if let Some(w) = self.bug.window.as_mut() {
            w.start_mark(tree, res, frame);
        }
    }

    /// The marking ended: the new mark, or `None` (cancelled).
    pub fn bug_finish_mark(&mut self, tree: &mut Tree, res: &mut Resources) -> Option<Mark> {
        self.bug.window.as_mut()?.finish_mark(tree, res)
    }

    /// Saved as `file`.
    pub fn bug_saved(&mut self, tree: &mut Tree, file: &str) {
        if let Some(w) = self.bug.window.as_mut() {
            w.set_saved(tree, file);
        }
    }

    /// Not saved, for `why`.
    pub fn bug_failed(&mut self, tree: &mut Tree, why: &str) {
        if let Some(w) = self.bug.window.as_mut() {
            w.set_failed(tree, why);
        }
    }

    /// Closes the window.
    pub fn bug_close(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.bug.window.take() {
            w.close(tree, res);
        }
        self.bug.actions.clear();
    }

    /// The shot pages: the window open over an invented frame (a gradient,
    /// [`SHOT_FRAME`]), a note of several lines and a rectangle marked on it;
    /// `saved`, then as after a save of [`SHOT_ARCHIVE`].
    pub fn bug_shot(&mut self, tree: &mut Tree, res: &mut Resources, saved: bool) {
        let extent = SHOT_FRAME;
        let [w, h] = extent;
        let rgba: Vec<u8> = (0..h)
            .flat_map(|y| {
                (0..w).flat_map(move |x| {
                    let shade = |v: u32, of: u32| {
                        let s = v.saturating_mul(255).checked_div(of).unwrap_or(0);
                        u8::try_from(s).unwrap_or(u8::MAX)
                    };
                    [shade(x, w), shade(y, h), SHOT_BLUE, u8::MAX]
                })
            })
            .collect();
        self.bug_open(tree, res, Some((&rgba, extent)));
        if let Some(window) = self.bug.window.as_mut() {
            window.set_note(tree, SHOT_NOTE);
            let part = |v: u32, n: u32| v.checked_div(n).unwrap_or(0);
            let third = part(h, 3);
            let mark = [part(w, 4), third, part(w, 2), third.saturating_mul(2)];
            window.set_mark(tree, Mark::Rect(mark));
            if saved {
                window.set_saved(tree, SHOT_ARCHIVE);
            }
        }
    }

    /// The window's clicks and close box.
    pub(super) fn bug_notify(&mut self, n: Notify) -> bool {
        let Some(w) = self.bug.window.as_ref() else {
            return false;
        };
        if !w.owns(n) {
            return false;
        }
        if let Some(a) = w.notify(n) {
            self.bug.actions.push(a);
        }
        true
    }
}
