//! The faction donation page (service 6) with its letter, in the merchant
//! window. The rules are `eden_client::vendor::guild_faction`'s.
//!
//! - [`GuildFactionWindow::open`]: the vendor window, the NPC's name, one tab captioned
//!   `0x3f0`; the greeting, the cost (text style 3), the letter, Sign `0x3f2`, Goodbye `0x3c7`.
//! - [`page_layout`]: from the top the greeting and a text line, the cost (when shown) and a
//!   line; Goodbye then Sign from the bottom right (at least 120 wide); the letter (when shown)
//!   from the top of the rest.
//! - [`letter_layout`]: the letter: the title (style 8), a line, the body, a line, the name
//!   edit, half a line.
//! - the edit: 20 units, prompt `0x3f1`; its change and Enter are the host's.
//!
//! Assumed: the greeting and cost take the page's width. Eden's divergence: the
//! cost line is a wrapped label (the client's own size for it is not known).

use eden_client::ui_strings::StringKey;
use eden_client::vendor::guild_faction::{NAME_UNITS, text};

use super::super::dlg_msg::MsgBox;
use super::super::measure::{Measure, label_size};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button;
use super::super::widgets::edit_box::{self, EditBox};
use super::super::widgets::label::Label;
use super::super::widgets::tab::Tab;
use super::super::{FrameId, Notify, Rect, Resources, TextSource, Tree, Unit};
use super::{DEFAULT_RECT, MIN_SIZE, add, button, open_vendor_frame};

/// The buttons' least width.
pub const BUTTON_W: Unit = 120.0;
/// The cost's text style.
const COST_STYLE: u32 = 3;
/// The letter title's style (8).
const TITLE_STYLE: u32 = 8;

/// The letter as shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LetterView {
    /// The title.
    pub title: StringKey,
    /// The body.
    pub body: StringKey,
    /// Takes input (no pledge pending).
    pub enabled: bool,
    /// GWToolbox's switch hid the name edit.
    pub edit_hidden: bool,
}

/// What the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuildFactionView {
    /// The NPC's name.
    pub title: StringKey,
    /// The greeting.
    pub greeting: StringKey,
    /// The cost, when shown.
    pub cost: Option<StringKey>,
    /// The letter, when shown; Sign is shown with it.
    pub letter: Option<LetterView>,
    /// Sign is enabled.
    pub sign_enabled: bool,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuildFactionNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// The name edit changed.
    Typed,
    /// Sign clicked while enabled, or Enter in the edit.
    Sign,
    /// Goodbye or the close box.
    Close,
}

/// The page's rects in its body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageRects {
    /// The greeting.
    pub greeting: Rect,
    /// The cost.
    pub cost: Rect,
    /// The letter.
    pub letter: Rect,
    /// Sign.
    pub sign: Rect,
    /// Goodbye.
    pub close: Rect,
}

/// The page's layout in `body` (top-down): the greeting `greeting_h` tall, the
/// cost `cost_h` (`None`: hidden), the default text `line`, the buttons
/// `button_h`.
#[must_use]
pub fn page_layout(
    body: Rect,
    greeting_h: Unit,
    cost_h: Option<Unit>,
    line: Unit,
    button_h: Unit,
) -> PageRects {
    let greeting = Rect::new(body.x, body.y, body.w, greeting_h);
    let mut top = greeting.y + greeting_h + line;
    let cost = Rect::new(body.x, top, body.w, cost_h.unwrap_or(0.0));
    if let Some(h) = cost_h {
        top += h + line;
    }
    let bottom = body.y + body.h - button_h;
    let close = Rect::new(body.x + body.w - BUTTON_W, bottom, BUTTON_W, button_h);
    let sign = Rect::new(close.x - BUTTON_W, bottom, BUTTON_W, button_h);
    let letter = Rect::new(body.x, top, body.w, (bottom - top).max(0.0));
    PageRects {
        greeting,
        cost,
        letter,
        sign,
        close,
    }
}

/// The letter's rects: the title, the body, the edit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterRects {
    /// The title.
    pub title: Rect,
    /// The body.
    pub body: Rect,
    /// The name edit.
    pub edit: Rect,
}

/// The letter's layout in `letter`.
#[must_use]
pub fn letter_layout(
    letter: Rect,
    title_h: Unit,
    body_h: Unit,
    edit_h: Unit,
    line: Unit,
) -> LetterRects {
    let title = Rect::new(letter.x, letter.y, letter.w, title_h);
    let body = Rect::new(letter.x, title.y + title_h + line, letter.w, body_h);
    let edit = Rect::new(letter.x, body.y + body_h + line, letter.w, edit_h);
    LetterRects { title, body, edit }
}

/// A wrapped label for `key` in `style`.
fn text_label(tree: &mut Tree, parent: FrameId, key: StringKey, style: u32) -> FrameId {
    let id = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(key)),
            TextSource::Runtime,
            style,
            0,
            LayoutFlags(0),
        )),
    );
    tree.set_mouse_enabled(id, false);
    id
}

/// The open window.
#[derive(Debug)]
pub struct GuildFactionWindow {
    /// The window.
    pub window: FrameId,
    tab: FrameId,
    /// The tab's native width, once measured (`super::measure_tabs`).
    tab_widths: Option<Vec<Unit>>,
    greeting: FrameId,
    cost: FrameId,
    title: FrameId,
    body: FrameId,
    edit: FrameId,
    sign: FrameId,
    close: FrameId,
    view: GuildFactionView,
    /// The measured heights: greeting, cost, body, title.
    heights: [Option<Unit>; 4],
    error: Option<MsgBox>,
    /// The size the page was laid out at.
    laid: super::super::window_styles::LaidSize,
}

impl GuildFactionWindow {
    /// Opens the window at the merchant window's place.
    #[must_use]
    pub fn open(tree: &mut Tree, view: &GuildFactionView) -> Self {
        let window = open_vendor_frame(tree, view.title, (DEFAULT_RECT, MIN_SIZE));
        let tab = add(
            tree,
            window,
            Box::new(Tab::new(
                LabelText::client(text::CAPTION),
                TextSource::Authored(text::CAPTION),
                true,
            )),
        );
        let greeting = text_label(tree, window, view.greeting, u32::MAX);
        let cost = text_label(
            tree,
            window,
            view.cost.unwrap_or(StringKey::Id(0)),
            COST_STYLE,
        );
        let title = text_label(tree, window, StringKey::Id(0), TITLE_STYLE);
        let body = text_label(tree, window, StringKey::Id(0), u32::MAX);
        let mut e = EditBox::new();
        // The max char count counts the terminator.
        e.set_max_char_count(u32::try_from(NAME_UNITS.saturating_add(1)).unwrap_or(u32::MAX));
        e.set_prompt(Some(StringKey::Id(text::PROMPT)));
        e.set_submit_on_enter(true);
        let edit = add(tree, window, Box::new(e));
        let sign = button(tree, window, text::PLEDGE);
        let close = button(tree, window, text::CLOSE);
        let mut out = Self {
            laid: super::super::window_styles::LaidSize::default(),
            window,
            tab,
            tab_widths: None,
            greeting,
            cost,
            title,
            body,
            edit,
            sign,
            close,
            view: *view,
            heights: [None; 4],
            error: None,
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view` and lays the page out.
    pub fn update(&mut self, tree: &mut Tree, view: &GuildFactionView) {
        if view.greeting != self.view.greeting {
            self.heights[0] = None;
        }
        if view.cost != self.view.cost {
            self.heights[1] = None;
        }
        if view.letter.map(|l| l.body) != self.view.letter.map(|l| l.body) {
            self.heights[2] = None;
        }
        if view.letter.map(|l| l.title) != self.view.letter.map(|l| l.title) {
            self.heights[3] = None;
        }
        self.view = *view;
        let set = |tree: &mut Tree, id: FrameId, key: StringKey| {
            if let Some(l) = tree.control_mut::<Label>(id) {
                l.set_key(key);
            }
        };
        set(tree, self.greeting, view.greeting);
        if let Some(c) = view.cost {
            set(tree, self.cost, c);
        }
        tree.set_visible(self.cost, view.cost.is_some());
        let letter = view.letter;
        for id in [self.title, self.body, self.edit, self.sign] {
            tree.set_visible(id, letter.is_some());
        }
        if let Some(l) = letter {
            set(tree, self.title, l.title);
            set(tree, self.body, l.body);
            tree.set_visible(self.edit, !l.edit_hidden);
            tree.set_enabled(self.edit, l.enabled);
        }
        tree.set_enabled(self.sign, view.sign_enabled);
        self.layout(tree);
    }

    /// The labels' wrapped heights with their ink (at a large interface
    /// size a CJK or Cyrillic glyph hangs past its line's cell), then the
    /// layout (each frame).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        // A grip drag lays the page out again.
        if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
        let body = self.body_rect(tree);
        super::measure_tabs(tree, res, &[self.tab], &mut self.tab_widths, body);
        let scale = *tree.scale();
        let Some(body) = self.body_rect(tree) else {
            return;
        };
        let keys = [
            Some((self.view.greeting, u32::MAX)),
            self.view.cost.map(|c| (c, COST_STYLE)),
            self.view.letter.map(|l| (l.body, u32::MAX)),
            self.view.letter.map(|l| (l.title, TITLE_STYLE)),
        ];
        let mut changed = false;
        for (slot, key) in self.heights.iter_mut().zip(keys) {
            let Some((key, style)) = key else {
                continue;
            };
            let h = label_size(
                res,
                &scale,
                &LabelText::Client(TextSlot::new(key)),
                &[],
                Measure::wrapped(style, body.w).ink(),
            )
            .map(|s| s[1])
            .filter(|&h| h > 0.0);
            if h.is_some() && h != *slot {
                *slot = h;
                changed = true;
            }
        }
        if changed {
            self.layout(tree);
        }
    }

    fn body_rect(&self, tree: &Tree) -> Option<Rect> {
        // One page: no strip (`super::tab_body`).
        tree.rect(self.window).map(|f| super::tab_body(f, 1))
    }

    fn layout(&self, tree: &mut Tree) {
        self.laid.note(tree, self.window);
        let Some(body) = self.body_rect(tree) else {
            return;
        };
        let scale = *tree.scale();
        let line = super::super::screens::char_select::text_height(u32::MAX, &scale);
        let title_h = super::super::screens::char_select::text_height(TITLE_STYLE, &scale);
        let r = page_layout(
            body,
            self.heights[0].unwrap_or(line),
            self.view.cost.map(|_| self.heights[1].unwrap_or(line)),
            line,
            button::native_height(&scale),
        );
        // The tab at its text width, as the trader's (the page's size,
        // `super::place_tabs`).
        super::place_tabs(tree, &[self.tab], body, self.tab_widths.as_deref());
        tree.set_rect(self.greeting, r.greeting);
        tree.set_rect(self.cost, r.cost);
        tree.set_rect(self.sign, r.sign);
        tree.set_rect(self.close, r.close);
        let l = letter_layout(
            r.letter,
            self.heights[3].unwrap_or(title_h),
            self.heights[2].unwrap_or(line),
            edit_box::native_height(&scale),
            line,
        );
        tree.set_rect(self.title, l.title);
        tree.set_rect(self.body, l.body);
        tree.set_rect(self.edit, l.edit);
    }

    /// The typed name.
    #[must_use]
    pub fn typed(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.edit)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// GWToolbox's switch: `units` into the name edit.
    pub fn fill_name(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.edit) {
            let _ = e.set_text(units);
        }
    }

    /// Sign (a probe).
    #[must_use]
    pub const fn sign_button(&self) -> FrameId {
        self.sign
    }

    /// The name edit (a probe).
    #[must_use]
    pub const fn name_edit(&self) -> FrameId {
        self.edit
    }

    /// The error box, replacing an earlier one.
    pub fn show_error(&mut self, tree: &mut Tree, text: u32) {
        MsgBox::open_error(&mut self.error, tree, "GuildFactionError", text);
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> GuildFactionNotify {
        if self.error.as_ref().is_some_and(|b| b.owns(n)) {
            MsgBox::close_in(&mut self.error, tree);
            return GuildFactionNotify::Consumed;
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => GuildFactionNotify::Close,
            Notify::Activated(id) if id == self.close => GuildFactionNotify::Close,
            Notify::EditChanged(id) if id == self.edit => GuildFactionNotify::Typed,
            Notify::Activated(id) if id == self.sign || id == self.edit => {
                if tree.is_enabled(self.sign) {
                    GuildFactionNotify::Sign
                } else {
                    GuildFactionNotify::Consumed
                }
            }
            _ => GuildFactionNotify::Pass(n),
        }
    }

    /// Closes the window and its box.
    pub fn close(mut self, tree: &mut Tree) {
        MsgBox::close_in(&mut self.error, tree);
        if tree.key_focus() == Some(self.edit) {
            tree.set_key_focus(None);
        }
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page: the greeting, a line, the cost, a line, the letter to
    /// the buttons; Goodbye then Sign bottom right, 120 wide; without the
    /// cost the letter rises. The letter: title, line, body, line, edit.
    /// Fails without the line under the cost.
    #[test]
    fn the_page_lays_out_as_the_client() {
        let body = Rect::new(0.0, 0.0, 400.0, 500.0);
        let r = page_layout(body, 60.0, Some(30.0), 16.0, 24.0);
        assert_eq!(r.close, Rect::new(280.0, 476.0, 120.0, 24.0));
        assert_eq!(r.sign, Rect::new(160.0, 476.0, 120.0, 24.0));
        assert_eq!(r.greeting, Rect::new(0.0, 0.0, 400.0, 60.0));
        assert_eq!(r.cost, Rect::new(0.0, 76.0, 400.0, 30.0));
        assert_eq!(r.letter, Rect::new(0.0, 122.0, 400.0, 354.0));
        let bare = page_layout(body, 60.0, None, 16.0, 24.0);
        assert_eq!(bare.letter.y, 76.0);
        let l = letter_layout(r.letter, 18.0, 80.0, 22.0, 16.0);
        assert_eq!(l.title, Rect::new(0.0, 122.0, 400.0, 18.0));
        assert_eq!(l.body, Rect::new(0.0, 156.0, 400.0, 80.0));
        assert_eq!(l.edit, Rect::new(0.0, 252.0, 400.0, 22.0));
    }
}
