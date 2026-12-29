//! The client's Announcement window: a server announcement (`StoC 51`) in a
//! titled dialog paging its text.
//!
//! - [`AnnouncementWindow::open`]: a dialog titled [`TITLE`], with a close box, resizable both
//!   ways; default `362,140 300×350` (centre-relative), least `200×200`; its text is the
//!   announcement, in a view that scrolls.
//! - [`AnnouncementWindow::layout`]: the view fills the client; the text wraps at the view's width,
//!   less the bar while it scrolls.
//! - The host (`eden-cli`): `51 Announcement` closes an open announcement and opens one with the
//!   new text.
//!
//! The dialog keeps no open state and has no Start menu item: it opens only from the wire.

use eden_client::ui_strings::StringKey;

use super::layout::{DIALOG_DESIGN, dialog_default};
use super::measure::{Measure, label_size};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::label::Label;
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border, style};
use super::window_styles::{LaidSize, WindowKind};
use super::{FrameId, FrameSpec, Nonclient, Notify, Rect, Resources, TextSource, Tree, Unit};

/// The title ("Announcement").
pub const TITLE: u32 = 0x337;
/// The dialog's code.
pub const CHILD_CODE: u32 = 0x1a;
/// The dialog's frame name.
pub const FRAME_NAME: &str = "Announcement";
/// Caption, close box, resizable both ways.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The default place and size at 1024 × 768 (no lock).
pub const DEFAULT_RECT: Rect = Rect::new(362.0, 140.0, 300.0, 350.0);
/// The least size.
pub const MIN_SIZE: [Unit; 2] = [200.0, 200.0];

/// The text's wrap width in a view `view_w` wide: the whole width, or less
/// the bar when the text (`full_h` tall at the whole width) is taller than
/// the view (`view_h`).
#[must_use]
pub fn wrap_width(view_w: Unit, view_h: Unit, full_h: Unit) -> Unit {
    if full_h > view_h {
        (view_w - BAR_WIDTH - CONTENT_GAP).max(0.0)
    } else {
        view_w
    }
}

/// The open window's frames.
#[derive(Debug)]
pub struct AnnouncementWindow {
    /// The window.
    pub window: FrameId,
    /// The view.
    view: FrameId,
    /// The text in the view.
    text: FrameId,
    /// The text's key.
    key: StringKey,
    /// The text's wrapped height and the width it wraps at, once landed.
    measured: Option<(Unit, Unit)>,
    laid: LaidSize,
}

impl AnnouncementWindow {
    /// Opens the window with the coded `text`, at the default place.
    #[must_use]
    pub fn open(tree: &mut Tree, text: StringKey) -> Self {
        let screen = tree.scale().screen;
        let size = [
            DEFAULT_RECT
                .w
                .min(screen[0])
                .max(MIN_SIZE[0].min(screen[0])),
            DEFAULT_RECT
                .h
                .min(screen[1])
                .max(MIN_SIZE[1].min(screen[1])),
        ];
        let mut rect = dialog_default(DEFAULT_RECT, 0, DIALOG_DESIGN, screen, size);
        // Assumed: kept on the screen (at a large interface the centred default
        // would put the caption above it).
        rect.x = rect.x.min(screen[0] - rect.w).max(0.0);
        rect.y = rect.y.min(screen[1] - rect.h).max(0.0);
        let window = super::widgets::window_frame::add_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
                WindowKind::Dialog(CHILD_CODE),
                MIN_SIZE,
            ),
            Some(CHILD_CODE),
            FRAME_NAME,
        );
        let view = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        tree.set_identity(view, Some(0), None);
        let label = tree.add(
            view,
            FrameSpec::new(
                Rect::default(),
                Box::new(
                    Label::new(
                        LabelText::Client(TextSlot::new(text)),
                        TextSource::None,
                        0,
                        0,
                        LayoutFlags(0),
                    )
                    .without_anchors(),
                ),
            ),
        );
        tree.set_mouse_enabled(label, false);
        tree.raise_top_level(window);
        let out = Self {
            window,
            view,
            text: label,
            key: text,
            measured: None,
            laid: LaidSize::default(),
        };
        out.layout(tree);
        out
    }

    /// The view's rect in the window: the client area.
    fn client(&self, tree: &Tree) -> Option<Rect> {
        let frame = tree.rect(self.window)?;
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        Some(Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        ))
    }

    /// The text's wrapped height once it has landed, then the layout (each
    /// frame; a grip drag measures again).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let resized = self.laid.changed(tree, self.window);
        let Some(client) = self.client(tree) else {
            return;
        };
        let scale = *tree.scale();
        let label = LabelText::Client(TextSlot::new(self.key));
        let mut height = |w: Unit| {
            label_size(res, &scale, &label, &[], Measure::wrapped(u32::MAX, w)).map(|s| s[1])
        };
        let Some(full) = height(client.w) else {
            return;
        };
        let w = wrap_width(client.w, client.h, full);
        let h = if w < client.w {
            height(w).unwrap_or(full)
        } else {
            full
        };
        if resized || self.measured != Some((h, w)) {
            self.measured = Some((h, w));
            self.layout(tree);
        }
    }

    /// Places the view and the text for the window's size.
    pub fn layout(&self, tree: &mut Tree) {
        let Some(client) = self.client(tree) else {
            return;
        };
        tree.set_rect(self.view, client);
        let (h, w) = self.measured.unwrap_or((0.0, client.w));
        tree.set_rect(self.text, Rect::new(0.0, 0.0, w, h));
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(h);
        }
        self.laid.note(tree, self.window);
    }

    /// The text's key.
    #[must_use]
    pub const fn key(&self) -> StringKey {
        self.key
    }

    /// The text frame (a probe).
    #[must_use]
    pub const fn text_frame(&self) -> FrameId {
        self.text
    }

    /// `true` when `n` is the window's close box.
    #[must_use]
    pub fn close_clicked(&self, n: Notify) -> bool {
        matches!(n, Notify::CloseClicked(id) if id == self.window)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
