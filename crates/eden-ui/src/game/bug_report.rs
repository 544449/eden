//! Eden's bug report window (`/bug`, Ctrl+Shift+F9): a note, a preview of
//! the grabbed frame with Mark the spot, what the report holds in plain
//! words, two opt-in boxes (the run's log, the settings files; both off) and
//! Save / Cancel; once saved, the archive's name with Open
//! folder, Copy path and Close. The host grabs the frame before the window
//! opens, re-reads the triage for a new mark, and writes the archive on
//! [`BugAction::Save`].
//!
//! **Mark the spot** hides the window and shows the grabbed frame over the
//! whole screen ([`mark::MarkOverlay`]): a click marks a point, a drag a
//! rectangle, Esc or a right press cancels (the last mark stays); then the
//! window comes back with the mark on its preview. A new mark replaces the
//! last.
//!
//! The client has no such window; Eden picks its place (centred), size and
//! rows; built from the client's window skin, labels, edit box and buttons, as
//! the Eden-only windows are.

pub mod mark;

use std::sync::Arc;

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar::BAR_WIDTH;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border, style};
use super::{FrameId, FrameSpec, Nonclient, Notify, Rect, Resources, TextSource, Tree, Unit};
use mark::{Mark, MarkOverlay, Preview};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenBugReport";
/// The marking overlay's frame name.
pub const MARK_FRAME_NAME: &str = "EdenBugReportMark";
/// A captioned window with a close box, not resizable.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA;
/// The client width.
pub const WIDTH: Unit = 440.0;
/// A button row's height.
const LINE_H: Unit = 28.0;
/// A one-line label's height when its text cannot be measured.
const LABEL_H: Unit = 16.0;
/// The note's height: about four lines (it scrolls past them).
const NOTE_H: Unit = 60.0;
/// The preview's height.
const PREVIEW_H: Unit = 200.0;
/// The what-is-included text's height when it cannot be measured (it
/// wraps; measured, it takes what it needs).
const INCLUDED_H: Unit = 110.0;
/// The warning's height when it cannot be measured (it wraps).
const WARNING_H: Unit = 32.0;
/// An opt-in box's row (its label wraps to two lines).
const OPT_H: Unit = 32.0;
/// The gap around and between the rows.
const GAP: Unit = 6.0;
/// A button's width.
const BUTTON_W: Unit = 130.0;
/// The status row's head width ("Saved as:", "Not saved:").
const STATUS_HEAD_W: Unit = 90.0;
/// The note's length bound, units, its terminator included.
pub const NOTE_CHARS: u32 = 4096;
/// The preview copy's widest side, pixels (the window shows it smaller).
pub const PREVIEW_MAX_PX: u32 = 640;

/// What a click on the window asks of the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BugAction {
    /// Save report ([`BugReportWindow::note`] is the note).
    Save,
    /// Cancel, Close or the close box: nothing (more) is written.
    Closed,
    /// Open the folder holding the saved archive.
    OpenFolder,
    /// Copy the saved archive's path.
    CopyPath,
    /// Mark the spot: the host calls [`BugReportWindow::start_mark`].
    Mark,
    /// The marking ended: the host calls [`BugReportWindow::finish_mark`].
    MarkDone,
}

/// Where the report is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BugPlace {
    /// Over a map: what lies under the mark is read too.
    World,
    /// On the login screen: nothing to mark, and another account of what the
    /// report holds.
    Login,
}

impl BugPlace {
    /// What the report holds, in words.
    const fn included(self) -> EdenText {
        match self {
            Self::World => EdenText::BugReportIncluded,
            Self::Login => EdenText::BugReportIncludedLogin,
        }
    }
}

/// The wrapped texts' heights: the note's heading, what is included, the
/// warning.
#[derive(Debug, Clone, Copy)]
struct TextRows {
    heading: Unit,
    included: Unit,
    warning: Unit,
}

impl TextRows {
    /// Each text measured as its label draws it at `width`, else its
    /// fallback height.
    fn measure(tree: &Tree, res: &mut Resources, place: BugPlace, width: Unit) -> Self {
        let mut h = |text, fallback| text_height(tree, res, text, width).unwrap_or(fallback);
        Self {
            heading: h(EdenText::BugReportNote, LABEL_H),
            included: h(place.included(), INCLUDED_H),
            warning: h(EdenText::BugReportWarning, WARNING_H),
        }
    }

    /// The scrolled part's height: the note with its heading, the preview,
    /// what is included, the opt-ins and the warning.
    fn scrolled_height(self) -> Unit {
        GAP + self.heading
            + NOTE_H
            + GAP
            + PREVIEW_H
            + GAP
            + self.included
            + GAP
            + 2.0 * OPT_H
            + self.warning
            + GAP
    }
}

/// `text` wrapped at `width` as a label draws it, its height; `None` while
/// it cannot be measured (its string or the scale's faces not there).
fn text_height(tree: &Tree, res: &mut Resources, text: EdenText, width: Unit) -> Option<Unit> {
    let slot = TextSlot::new(StringKey::Eden { text, num: None });
    let (shown, _) = super::strings::shown(&slot, res.strings())?;
    let m = super::measure::Measure::wrapped(u32::MAX, width);
    let h = super::measure::text_size(res, tree.scale(), shown.rich(), &[], m)[1];
    (h > 0.0).then_some(h)
}

/// The status line's height.
const STATUS_H: Unit = LABEL_H;

/// The rows under it that never scroll: the status line, then the buttons.
const PINNED_H: Unit = STATUS_H + GAP + LINE_H + GAP;

/// The shortest the scrolled part gets on a short screen.
const MIN_SCROLLED_H: Unit = 2.0 * LINE_H;

/// What the user chose to add (both off by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OptIns {
    /// This run's log, its tail.
    pub log: bool,
    /// Eden's settings files.
    pub settings: bool,
}

/// `rgba` (an `extent` frame) cut to at most `max` pixels on its widest
/// side by nearest sampling, with its new size; as it is when already small.
#[must_use]
pub fn shrink(rgba: &[u8], extent: [u32; 2], max: u32) -> (Vec<u8>, [u32; 2]) {
    let [w, h] = extent;
    let side = w.max(h);
    if side <= max || max == 0 {
        return (rgba.to_vec(), extent);
    }
    // `a * b / c` in u64: a u32 product cannot overflow it.
    let muldiv = |a: u32, b: u32, c: u32| {
        u64::from(a)
            .saturating_mul(u64::from(b))
            .checked_div(u64::from(c))
            .unwrap_or(0)
    };
    let scale = |v: u32| u32::try_from(muldiv(v, max, side)).unwrap_or(max).max(1);
    let (nw, nh) = (scale(w), scale(h));
    let texels = u64::from(nw).saturating_mul(u64::from(nh));
    let mut out = Vec::with_capacity(usize::try_from(texels.saturating_mul(4)).unwrap_or(0));
    for y in 0..nh {
        let sy = muldiv(y, h, nh);
        for x in 0..nw {
            let sx = muldiv(x, w, nw);
            let at = sy.saturating_mul(u64::from(w)).saturating_add(sx);
            let at = usize::try_from(at.saturating_mul(4)).unwrap_or(usize::MAX);
            out.extend_from_slice(
                rgba.get(at..at.saturating_add(4))
                    .unwrap_or(&[0, 0, 0, 255]),
            );
        }
    }
    (out, [nw, nh])
}

/// The open window.
#[derive(Debug)]
pub struct BugReportWindow {
    /// The window frame.
    pub window: FrameId,
    /// The note.
    pub note: FrameId,
    /// The preview.
    pub preview: FrameId,
    /// Mark the spot, until saved.
    pub mark_button: Option<FrameId>,
    /// Save report, until saved.
    pub save: Option<FrameId>,
    /// Cancel, until saved.
    pub cancel: Option<FrameId>,
    /// The saved line or the failure line: its head and its value.
    status: Option<[FrameId; 2]>,
    /// Open folder, Copy path and Close, once saved.
    saved: Option<[FrameId; 3]>,
    /// The opt-in boxes: the log, the settings files.
    pub opt_ins: [FrameId; 2],
    /// The marking overlay, while shown.
    overlay: Option<FrameId>,
    /// The grabbed frame's size (the mark's space).
    extent: [u32; 2],
    /// The mark, once made.
    mark: Option<Mark>,
    /// The status line's top in the window.
    status_y: Unit,
    /// The scrolled rows' view on a screen too short for them, and its rect
    /// once the status line needs its room.
    cut: Option<(FrameId, Rect)>,
}

impl BugReportWindow {
    /// Opens it centred on the screen, the note focused; the preview shows
    /// `frame` (the grabbed frame's pixels and size), scaled down. Mark the
    /// spot needs a map ([`BugPlace::World`]).
    #[allow(clippy::too_many_lines, reason = "one window's frames, top to bottom")]
    pub fn open(
        tree: &mut Tree,
        res: &mut Resources,
        place: BugPlace,
        frame: Option<(&[u8], [u32; 2])>,
    ) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let screen = tree.rect(tree.root()).unwrap_or_default();
        // The texts measured at the narrower width (the bar showing), so
        // they fit either way.
        let texts = TextRows::measure(tree, res, place, WIDTH - 2.0 * GAP - BAR_WIDTH);
        let full = texts.scrolled_height();
        // On a screen too short for it all, the upper rows scroll and the
        // status line and buttons stay in reach, a gap under the cut rows (the
        // whole part ends with its own).
        let room = screen.h - top - bottom - PINNED_H;
        let view_h = if full <= room {
            full
        } else {
            (room - GAP).max(MIN_SCROLLED_H).min(full)
        };
        let scrolls = view_h < full;
        let cut_gap = if scrolls { GAP } else { 0.0 };
        let (w, h) = (
            left + WIDTH + right,
            top + view_h + cut_gap + PINNED_H + bottom,
        );
        let rect = Rect::new(
            ((screen.w - w) * 0.5).max(0.0),
            ((screen.h - h) * 0.5).max(0.0),
            w,
            h,
        );
        let window = super::widgets::window_frame::add_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(EdenText::BugReportTitle),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, top),
                // Its rows are laid out once, for this size.
                super::window_styles::WindowKind::ToolboxFixed,
                [w, h],
            ),
            None,
            FRAME_NAME,
        );
        let above_status = Rect::new(left, top, WIDTH, view_h);
        // Cut rows go down to the buttons until there is a status.
        let mut shown = above_status;
        if scrolls {
            shown.h += STATUS_H + GAP;
        }
        let view = tree.add(
            window,
            FrameSpec::new(shown, Box::new(ScrollView::new(full))),
        );
        tree.set_wheel_catch(view, true);
        if let Some(v) = tree.control_mut::<ScrollView>(view) {
            v.fit(shown);
        }
        // The scrolled rows sit in the view (its own coordinates), narrower
        // by the bar when it shows.
        let at = |x: Unit, y: Unit, w: Unit, h: Unit| Rect::new(x, y, w, h);
        let bar = if scrolls { BAR_WIDTH } else { 0.0 };
        let inner = WIDTH - 2.0 * GAP - bar;
        let mut y = GAP;
        label(
            tree,
            view,
            at(GAP, y, inner, texts.heading),
            LabelText::eden(EdenText::BugReportNote),
        );
        y += texts.heading;
        let mut edit = EditBox::new();
        edit.set_multi_line(true);
        edit.set_line_breaks(true);
        edit.set_max_char_count(NOTE_CHARS);
        let note = tree.add(
            view,
            FrameSpec::new(at(GAP, y, inner, NOTE_H), Box::new(edit)),
        );
        y += NOTE_H + GAP;
        let extent = frame.map_or([0, 0], |(_, e)| e);
        let tex = frame.map(|(rgba, extent)| {
            let (small, size) = shrink(rgba, extent, PREVIEW_MAX_PX);
            res.register(size, Arc::from(small))
        });
        let preview = tree.add(
            view,
            FrameSpec::new(
                at(GAP, y, inner, PREVIEW_H),
                Box::new(Preview::new(tex, extent)),
            ),
        );
        tree.set_mouse_enabled(preview, false);
        y += PREVIEW_H + GAP;
        label(
            tree,
            view,
            at(GAP, y, inner, texts.included),
            LabelText::eden(place.included()),
        );
        y += texts.included + GAP;
        let mut opt = |y: Unit, text: EdenText| {
            tree.add(
                view,
                FrameSpec::new(
                    at(GAP, y, inner, OPT_H),
                    Box::new(CheckBox::new(
                        LabelText::eden(text),
                        TextSource::Runtime,
                        false,
                    )),
                ),
            )
        };
        let opt_ins = [
            opt(y, EdenText::BugReportOptLog),
            opt(y + OPT_H, EdenText::BugReportOptSettings),
        ];
        y += 2.0 * OPT_H;
        label(
            tree,
            view,
            at(GAP, y, inner, texts.warning),
            LabelText::eden(EdenText::BugReportWarning),
        );
        // The pinned rows, in the window: the status line, then the buttons.
        let status_y = top + view_h + cut_gap;
        let pinned = |x: Unit, w: Unit| Rect::new(left + x, status_y + STATUS_H + GAP, w, LINE_H);
        let mark_button = (frame.is_some() && place == BugPlace::World)
            .then(|| button(tree, window, pinned(GAP, BUTTON_W), EdenText::BugReportMark));
        let save = button(
            tree,
            window,
            pinned(WIDTH - 2.0 * (BUTTON_W + GAP), BUTTON_W),
            EdenText::BugReportSave,
        );
        let cancel = button(
            tree,
            window,
            pinned(WIDTH - BUTTON_W - GAP, BUTTON_W),
            EdenText::BugReportCancel,
        );
        tree.raise_top_level(window);
        tree.set_key_focus(Some(note));
        Self {
            window,
            note,
            preview,
            mark_button,
            save: Some(save),
            cancel: Some(cancel),
            status: None,
            saved: None,
            opt_ins,
            overlay: None,
            extent,
            mark: None,
            status_y,
            cut: scrolls.then_some((view, above_status)),
        }
    }

    /// The note as typed.
    #[must_use]
    pub fn note(&self, tree: &mut Tree) -> String {
        tree.control_mut::<EditBox>(self.note)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
    }

    /// The mark, once made.
    #[must_use]
    pub const fn mark(&self) -> Option<Mark> {
        self.mark
    }

    /// The note set to `text` (a shot page's; the player types it).
    pub fn set_note(&self, tree: &mut Tree, text: &str) {
        if let Some(e) = tree.control_mut::<EditBox>(self.note) {
            let units: Vec<u16> = text.encode_utf16().collect();
            let _ = e.set_text(&units);
        }
    }

    /// `mark` made, as a marking would make it, shown on the preview (a shot
    /// page's; the player marks on the frozen frame).
    pub fn set_mark(&mut self, tree: &mut Tree, mark: Mark) {
        self.mark = Some(mark);
        if let Some(p) = tree.control_mut::<Preview>(self.preview) {
            p.set_mark(Some(mark));
        }
    }

    /// The opt-in boxes as ticked.
    #[must_use]
    pub fn opt_ins(&self, tree: &mut Tree) -> OptIns {
        let mut ticked = |id: FrameId| {
            tree.control_mut::<CheckBox>(id)
                .is_some_and(|c| c.checked())
        };
        OptIns {
            log: ticked(self.opt_ins[0]),
            settings: ticked(self.opt_ins[1]),
        }
    }

    /// Mark the spot: the window hides and `frame` (the grabbed frame at
    /// full size) covers the screen, taking the click or drag.
    pub fn start_mark(&mut self, tree: &mut Tree, res: &mut Resources, frame: Arc<[u8]>) {
        if self.overlay.is_some() {
            return;
        }
        let tex = res.register(self.extent, frame);
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let root = tree.root();
        let overlay = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, screen.w, screen.h),
                Box::new(MarkOverlay::new(tex, self.extent)),
            ),
        );
        tree.set_identity(overlay, None, Some(MARK_FRAME_NAME));
        tree.set_shown(self.window, false);
        tree.raise_top_level(overlay);
        tree.set_key_focus(Some(overlay));
        self.overlay = Some(overlay);
    }

    /// The marking ended: the overlay goes, the window comes back; a new
    /// mark (returned) shows on the preview, a cancel keeps the last.
    pub fn finish_mark(&mut self, tree: &mut Tree, res: &mut Resources) -> Option<Mark> {
        let overlay = self.overlay.take()?;
        let (answer, tex) = tree
            .control_mut::<MarkOverlay>(overlay)
            .map_or_default(|o| (o.take().flatten(), Some(o.texture())));
        if let Some(tex) = tex {
            res.free(tex);
        }
        tree.remove(overlay);
        tree.set_shown(self.window, true);
        tree.raise_top_level(self.window);
        tree.set_key_focus(Some(self.note));
        if let Some(mark) = answer {
            self.mark = Some(mark);
            if let Some(p) = tree.control_mut::<Preview>(self.preview) {
                p.set_mark(Some(mark));
            }
        }
        answer
    }

    /// Shows `prefix` then `value` in the status row (above the buttons). Cut
    /// rows end above it from now on; none of them moves.
    fn set_status(&mut self, tree: &mut Tree, prefix: EdenText, value: &str) {
        for old in self.status.take().into_iter().flatten() {
            tree.remove(old);
        }
        if let Some((view, rect)) = self.cut.take() {
            tree.set_rect(view, rect);
            if let Some(v) = tree.control_mut::<ScrollView>(view) {
                v.fit(rect);
            }
        }
        let [left, _, _, _] = client_border(WINDOW_STYLE);
        let y = self.status_y;
        let x = left + GAP;
        let head = label(
            tree,
            self.window,
            Rect::new(x, y, STATUS_HEAD_W, STATUS_H),
            LabelText::eden(prefix),
        );
        let rest = WIDTH - 2.0 * GAP - STATUS_HEAD_W;
        let value = LabelText::Authored(RichText::from_text(value));
        let tail = label(
            tree,
            self.window,
            Rect::new(x + STATUS_HEAD_W, y, rest, STATUS_H),
            value,
        );
        self.status = Some([head, tail]);
    }

    /// Saved as `file`: Mark the spot, Save and Cancel go, Open folder, Copy
    /// path and Close come; the note stays as typed, read-only.
    pub fn set_saved(&mut self, tree: &mut Tree, file: &str) {
        self.set_status(tree, EdenText::BugReportSaved, file);
        if self.saved.is_some() {
            return;
        }
        let r = tree
            .rect(self.save.unwrap_or(self.window))
            .unwrap_or_default();
        for id in [
            self.save.take(),
            self.cancel.take(),
            self.mark_button.take(),
        ]
        .into_iter()
        .flatten()
        {
            tree.remove(id);
        }
        if let Some(e) = tree.control_mut::<EditBox>(self.note) {
            e.set_read_only(true);
        }
        let [left, _, _, _] = client_border(WINDOW_STYLE);
        let mut x = left + WIDTH - 3.0 * (BUTTON_W + GAP);
        let mut ids = [self.window; 3];
        for (slot, text) in ids.iter_mut().zip([
            EdenText::BugReportOpenFolder,
            EdenText::BugReportCopyPath,
            EdenText::BugReportClose,
        ]) {
            *slot = button(tree, self.window, Rect::new(x, r.y, BUTTON_W, LINE_H), text);
            x += BUTTON_W + GAP;
        }
        // Android hands no folder to a file manager: no Open folder there.
        if cfg!(target_os = "android") {
            tree.set_shown(ids[0], false);
        }
        self.saved = Some(ids);
    }

    /// The save failed with `why`: shown, Save stays for another try.
    pub fn set_failed(&mut self, tree: &mut Tree, why: &str) {
        self.set_status(tree, EdenText::BugReportFailed, why);
    }

    /// Whether `n` is one of its parts'.
    #[must_use]
    pub fn owns(&self, n: Notify) -> bool {
        let (Notify::Activated(id)
        | Notify::CloseClicked(id)
        | Notify::CheckedOn(id)
        | Notify::CheckedOff(id)) = n
        else {
            return false;
        };
        id == self.window
            || Some(id) == self.save
            || Some(id) == self.cancel
            || Some(id) == self.mark_button
            || Some(id) == self.overlay
            || self.opt_ins.contains(&id)
            || self.saved.is_some_and(|s| s.contains(&id))
    }

    /// A notify on its parts.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<BugAction> {
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(BugAction::Closed),
            Notify::Activated(id) if Some(id) == self.save => Some(BugAction::Save),
            Notify::Activated(id) if Some(id) == self.cancel => Some(BugAction::Closed),
            Notify::Activated(id) if Some(id) == self.mark_button => Some(BugAction::Mark),
            Notify::Activated(id) if Some(id) == self.overlay => Some(BugAction::MarkDone),
            Notify::Activated(id) => match self.saved {
                Some([open, _, _]) if id == open => Some(BugAction::OpenFolder),
                Some([_, copy, _]) if id == copy => Some(BugAction::CopyPath),
                Some([_, _, close]) if id == close => Some(BugAction::Closed),
                _ => None,
            },
            _ => None,
        }
    }

    /// Removes the window and its overlay, their textures freed.
    pub fn close(mut self, tree: &mut Tree, res: &mut Resources) {
        let _ = self.finish_mark(tree, res);
        if let Some(tex) = tree
            .control_mut::<Preview>(self.preview)
            .and_then(|p| p.texture())
        {
            res.free(tex);
        }
        if tree.key_focus() == Some(self.note) {
            tree.set_key_focus(None);
        }
        tree.remove(self.window);
    }
}

/// A wrapping label at `r`, not clickable.
fn label(tree: &mut Tree, window: FrameId, r: Rect, text: LabelText) -> FrameId {
    let id = tree.add(
        window,
        FrameSpec::new(
            r,
            Box::new(Label::new(
                text,
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(0),
            )),
        ),
    );
    tree.set_mouse_enabled(id, false);
    id
}

/// A standard button at `r`.
fn button(tree: &mut Tree, window: FrameId, r: Rect, text: EdenText) -> FrameId {
    tree.add(
        window,
        FrameSpec::new(
            r,
            Box::new(Button::new(
                LabelText::eden(text),
                TextSource::Runtime,
                ButtonSkin::Standard,
            )),
        ),
    )
}

#[cfg(test)]
mod tests;
