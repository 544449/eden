//! The Select Mission dialog, opened by the party's "Select Mission" button once the
//! server's mission list (`StoC 471`) is in. The window shows; the host
//! (`eden-cli`'s party host) sends the pick.
//!
//! - [`SelectMissionWindow::open`]: Enter (`0x7acc`), Cancel (`0x18`), the mission list (row 0
//!   "random", then one row per mission) and the options panel
//! - [`SelectMissionWindow::layout`]: Cancel then Enter at the bottom right, each its label's width
//!   and at least 100 ([`SelectMissionWindow::measure`]); the options panel (160 high) above them
//!   across; the list takes the rest
//! - a row: 100 high; the mission's picture at the left, the row's height square; right of it the
//!   name (text style 8) inside half a line, the description (multi-line) a line below it
//! - [`MissionPicture`]: the mission table's thumbnail file, file [`RANDOM_PICTURE`] for row 0
//! - the options panel: the option label `0x345` at its text's width beside the drop list (`0x346`
//!   "random", then each option's name), the option's description under them (`0x347` for random),
//!   the selected mission's name on top
//! - [`SelectMissionWindow::notify`]: a row picked names the mission on the panel and enables
//!   Enter; Enter reads the row and the option (row 0 and option 0 each a random pick), Cancel
//!   closes
//! - [`RowBack`]: the row's background: the selection art, highlighted under the mouse, selected on
//!   the picked row
//!
//! Divergences: the thumbnail's text (string `0x2b3`) is not
//! made; the option description is centred as in the client; the window keeps
//! no saved size of its own.

use std::cell::Cell;

use eden_client::ui_strings::StringKey;

use super::hair_stylist::{add, button};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::drop_list::{self, DropList, SELECTION};
use super::widgets::label::Label;
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit, skin,
};

/// The floating-dialog index.
pub const DIALOG_INDEX: u32 = 43;
/// The frame code.
pub const DIALOG_CODE: u32 = 0x3e;
/// The window's style.
pub const WINDOW_STYLE: u32 = 0x159;
/// `[GmView-Dialog] SelectMission = 290,60,360,530,lt`.
pub const DEFAULT_RECT: Rect = Rect::new(290.0, 60.0, 360.0, 530.0);
/// The same row's `SizeMin`.
pub const MIN_SIZE: [Unit; 2] = [350.0, 300.0];
/// A mission row's height.
pub const ROW_H: Unit = 100.0;
/// The options panel's height.
pub const PANEL_H: Unit = 160.0;
/// The buttons' least width.
pub const BUTTON_W: Unit = 100.0;
/// The mission name's text style.
const NAME_STYLE: u32 = 8;
/// The selection art grows the row's rect by 2 on each side.
const SELECTION_GROW: Unit = 2.0;
/// Row 0's picture (the "?"): the thumbnail file for mission 0.
pub const RANDOM_PICTURE: u32 = 0x2_8283;

/// The client's texts.
pub mod text {
    /// The title.
    pub const TITLE: u32 = 0x344;
    /// Enter.
    pub const ENTER: u32 = 0x7acc;
    /// Cancel.
    pub const CANCEL: u32 = 0x18;
    /// Row 0's name: a random mission.
    pub const RANDOM_NAME: u32 = 0x349;
    /// Row 0's description.
    pub const RANDOM_DESC: u32 = 0x348;
    /// The option label.
    pub const OPTION_LABEL: u32 = 0x345;
    /// The drop list's first item: a random option.
    pub const RANDOM_OPTION: u32 = 0x346;
    /// Its description.
    pub const RANDOM_OPTION_DESC: u32 = 0x347;
}

/// One mission of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissionEntry {
    /// The mission.
    pub mission: u16,
    /// Its name text.
    pub name: u32,
    /// Its description text.
    pub desc: u32,
    /// Its picture's file (0 draws the missing square).
    pub picture: u32,
}

/// One option of the list (`StoC 471`'s three words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionEntry {
    /// The value sent.
    pub value: u32,
    /// Its name text.
    pub name: u32,
    /// Its description text.
    pub desc: u32,
}

/// What the dialog offers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectMissionView {
    /// The missions, in the server's order.
    pub missions: Vec<MissionEntry>,
    /// The options, in the server's order.
    pub options: Vec<OptionEntry>,
}

/// What the window reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectNotify {
    /// Enter: the mission and the option's value.
    Enter {
        /// The mission.
        mission: u16,
        /// The option's value.
        value: u32,
    },
    /// Cancel or the close box.
    Close,
    /// The window's own (a row picked, the drop list); nothing to do.
    Consumed,
}

/// A row's background, under the row's texts: the selection art over the row grown by
/// [`SELECTION_GROW`], its highlighted template while the mouse is over
/// the row, its selected one on the picked row, the both one when the
/// two meet. A press picks the row.
#[derive(Debug, Default)]
pub struct RowBack {
    picked: bool,
}

impl RowBack {
    /// The selection art shown: none, or [`SELECTION`]'s template for
    /// highlighted only, selected only, both.
    #[must_use]
    pub const fn art(&self, hovered: bool) -> Option<u32> {
        match (hovered, self.picked) {
            (false, false) => None,
            (true, false) => Some(SELECTION[0]),
            (false, true) => Some(SELECTION[1]),
            (true, true) => Some(SELECTION[2]),
        }
    }
}

impl Control for RowBack {
    fn kind(&self) -> &'static str {
        "mission_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(art) = self.art(view.hovered) else {
            return;
        };
        let (r, g) = (view.rect, SELECTION_GROW);
        skin::nine_slice(
            out,
            res,
            art,
            Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g),
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// A row's picture: the mission thumbnail, a square of the frame's
/// shorter side.
#[derive(Debug)]
pub struct MissionPicture {
    /// The image file.
    pub file: u32,
}

impl Control for MissionPicture {
    fn kind(&self) -> &'static str {
        "mission_thumbnail"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        super::world_map_info::draw_thumbnail(self.file, view.rect, view, out, res);
    }
}

/// One row's frames.
#[derive(Debug)]
struct Row {
    back: FrameId,
    picture: FrameId,
    name: FrameId,
    desc: FrameId,
}

/// The open window.
#[derive(Debug)]
pub struct SelectMissionWindow {
    /// The window.
    pub window: FrameId,
    /// Enter.
    pub enter: FrameId,
    /// Cancel.
    pub cancel: FrameId,
    /// The list's view.
    pub list: FrameId,
    rows: Vec<Row>,
    /// The panel's mission name.
    pub picked_name: FrameId,
    option_label: FrameId,
    /// The options' drop list.
    pub options: FrameId,
    /// The option's description.
    pub option_desc: FrameId,
    view: SelectMissionView,
    /// The picked row (0: random).
    picked: Option<usize>,
    /// The option label's, Enter's and Cancel's widths, once measured.
    widths: Option<[Unit; 3]>,
    /// The window's size at the last layout.
    laid: Cell<[Unit; 2]>,
}

/// The option label: centred on the drop list's height (the panel's
/// `LEFT | CENTER` placement).
fn option_label_frame(tree: &mut Tree, parent: FrameId) -> FrameId {
    let text = label(text::OPTION_LABEL, u32::MAX, LayoutFlags::V_CENTRE);
    let frame = add(tree, parent, Box::new(text));
    tree.set_mouse_enabled(frame, false);
    frame
}

/// A mission name: one line (the client's text control), cut at its rect
/// (a long German name would run past the row).
fn name_frame(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    let text = label(id, NAME_STYLE, LayoutFlags::NO_WRAP);
    let frame = add(tree, parent, Box::new(text.clipped()));
    tree.set_mouse_enabled(frame, false);
    frame
}

/// A multi-line description, its lines cut at its rect.
fn desc_frame(tree: &mut Tree, parent: FrameId, id: u32, flags: u32) -> FrameId {
    let frame = add(tree, parent, Box::new(label(id, u32::MAX, flags).clipped()));
    tree.set_mouse_enabled(frame, false);
    frame
}

fn label(id: u32, style: u32, flags: u32) -> Label {
    Label::new(
        LabelText::Client(TextSlot::new(StringKey::Id(id))),
        TextSource::Runtime,
        style,
        0,
        LayoutFlags(flags),
    )
}

/// Sets `frame`'s text to client string `id`.
fn set_text(tree: &mut Tree, frame: FrameId, id: u32) {
    if let Some(l) = tree.control_mut::<Label>(frame) {
        l.set_key(StringKey::Id(id));
    }
}

impl SelectMissionWindow {
    /// Opens the window at its dialog row's place offering `view`, nothing
    /// picked (Enter disabled).
    pub fn open(tree: &mut Tree, view: &SelectMissionView) -> Self {
        let screen = tree.scale().screen;
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let size = [DEFAULT_RECT.w.min(screen[0]), DEFAULT_RECT.h.min(screen[1])];
        let rect = super::layout::dialog_default(
            DEFAULT_RECT,
            super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
            super::layout::DIALOG_DESIGN,
            screen,
            size,
        );
        // Moved in so the window stays on the screen.
        let rect = Rect::new(
            rect.x.min(screen[0] - rect.w).max(0.0),
            rect.y.min(screen[1] - rect.h).max(0.0),
            rect.w,
            rect.h,
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(text::TITLE),
                TextSource::Authored(text::TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient =
            Some(super::window_styles::dialog(DIALOG_CODE).nonclient_min(top, MIN_SIZE));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(DIALOG_CODE), Some("SelectMission"));
        let enter = button(tree, window, text::ENTER);
        let cancel = button(tree, window, text::CANCEL);
        let list = add(tree, window, Box::new(ScrollView::new(0.0)));
        let entries = std::iter::once((text::RANDOM_NAME, text::RANDOM_DESC, RANDOM_PICTURE))
            .chain(view.missions.iter().map(|m| (m.name, m.desc, m.picture)));
        let rows = entries
            .map(|(name, desc, file)| {
                let back = add(tree, list, Box::new(RowBack::default()));
                let picture = add(tree, back, Box::new(MissionPicture { file }));
                tree.set_mouse_enabled(picture, false);
                Row {
                    back,
                    picture,
                    name: name_frame(tree, back, name),
                    desc: desc_frame(tree, back, desc, 0),
                }
            })
            .collect();
        let picked_name = name_frame(tree, window, text::RANDOM_NAME);
        tree.set_visible(picked_name, false);
        let option_label = option_label_frame(tree, window);
        let items: Vec<LabelText> = std::iter::once(text::RANDOM_OPTION)
            .chain(view.options.iter().map(|o| o.name))
            .map(LabelText::client)
            .collect();
        let options = add(
            tree,
            window,
            Box::new(DropList::new(items, TextSource::Runtime, 0)),
        );
        let option_desc = desc_frame(
            tree,
            window,
            text::RANDOM_OPTION_DESC,
            LayoutFlags::H_CENTRE,
        );
        tree.set_enabled(enter, false);
        let out = Self {
            window,
            enter,
            cancel,
            list,
            rows,
            picked_name,
            option_label,
            options,
            option_desc,
            view: view.clone(),
            picked: None,
            widths: None,
            laid: Cell::default(),
        };
        out.layout(tree);
        tree.raise_top_level(window);
        out
    }

    /// The placement.
    #[expect(
        clippy::many_single_char_names,
        reason = "layout maths in the usual x, y, w, h, l, t, r, b names"
    )]
    pub fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        self.laid.set([frame.w, frame.h]);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let (x0, y0) = (left, top);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        let line = super::party::line_height(tree.scale());
        let m = (line / 2.0).ceil();
        let button_h = super::widgets::button::native_height(tree.scale());
        // Cancel, then Enter left of it, at the bottom right.
        let [label_w, enter_w, cancel_w] =
            self.widths.unwrap_or([OPTION_LABEL_W, BUTTON_W, BUTTON_W]);
        let by = y0 + h - button_h;
        tree.set_rect(
            self.cancel,
            Rect::new(x0 + w - cancel_w, by, cancel_w, button_h),
        );
        tree.set_rect(
            self.enter,
            Rect::new(x0 + w - cancel_w - enter_w, by, enter_w, button_h),
        );
        // The panel above them, across.
        let panel = Rect::new(x0, (by - PANEL_H).max(y0), w, PANEL_H.min(by - y0).max(0.0));
        let drop_h = super::widgets::drop_list::drop_list_native(0.0, line)[1];
        // Trim m left, a line top, m bottom; the name on top.
        let name_h = super::screens::char_select::text_height(NAME_STYLE, tree.scale());
        let name = Rect::new(
            panel.x + m,
            panel.y + line,
            (panel.w - 2.0 * m).max(0.0),
            name_h,
        );
        tree.set_rect(self.picked_name, name);
        // Trim m left, m top: the label beside the drop list, centred on it.
        let row_y = name.y + name.h + m;
        let label_w = label_w.min(panel.w / 2.0);
        let label = Rect::new(panel.x + 2.0 * m, row_y, label_w, drop_h);
        tree.set_rect(self.option_label, label);
        let drop_x = label.x + label.w + m;
        let drop = Rect::new(
            drop_x,
            row_y,
            (panel.x + panel.w - m - drop_x).max(0.0),
            drop_h,
        );
        tree.set_rect(self.options, drop);
        // Trim m left, m right, m top: the description below.
        let desc_y = row_y + drop_h + m;
        let desc = Rect::new(
            panel.x + 2.0 * m,
            desc_y,
            (panel.w - 4.0 * m).max(0.0),
            (panel.y + panel.h - m - desc_y).max(0.0),
        );
        tree.set_rect(self.option_desc, desc);
        // The list takes the rest.
        let list = Rect::new(x0, y0, w, (panel.y - y0).max(0.0));
        tree.set_rect(self.list, list);
        #[allow(clippy::cast_precision_loss, reason = "a few dozen rows")]
        let content = self.rows.len() as Unit * ROW_H;
        let row_w = if content > list.h {
            (list.w - BAR_WIDTH - CONTENT_GAP).max(0.0)
        } else {
            list.w
        };
        for (i, row) in self.rows.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few dozen rows")]
            let y = i as Unit * ROW_H;
            tree.set_rect(row.back, Rect::new(0.0, y, row_w, ROW_H));
            // The picture at the left, the row's height and its size
            // query's width (the shorter side); the texts right of it.
            let side = ROW_H.min(row_w);
            tree.set_rect(row.picture, Rect::new(0.0, 0.0, side, side));
            // Trim m left and top, a line bottom: the name, then a line
            // down the description.
            let x = side + m;
            let inner_w = (row_w - x).max(0.0);
            tree.set_rect(row.name, Rect::new(x, m, inner_w, name_h));
            let dy = m + name_h + line;
            tree.set_rect(
                row.desc,
                Rect::new(x, dy, inner_w, (ROW_H - line - dy).max(0.0)),
            );
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(content);
            v.fit(Rect::new(0.0, 0.0, list.w, list.h));
        }
    }

    /// Sizes the option label to its text (the panel's placement takes its
    /// native width) and each button to its label's, at least
    /// [`BUTTON_W`], once the texts are in; lays out again when a width
    /// changes.
    #[allow(clippy::float_cmp, reason = "exact change detection of a stored size")]
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        use super::measure::{Measure, string_size};
        // Its grip is being dragged: laid out at the new size.
        if tree
            .rect(self.window)
            .is_some_and(|r| [r.w, r.h] != self.laid.get())
        {
            self.layout(tree);
        }
        let scale = *tree.scale();
        let Some([label, _]) =
            string_size(res, &scale, text::OPTION_LABEL, Measure::line(u32::MAX))
        else {
            return;
        };
        let button = |res: &mut Resources, id| {
            let m = Measure::line(u32::MAX).effects(super::text::effect::SOFT_SHADOW);
            string_size(res, &scale, id, m).map(|l| {
                super::widgets::button::native_size(l, 0, 0.0)[0]
                    .max(BUTTON_W)
                    .ceil()
            })
        };
        let (Some(enter), Some(cancel)) = (button(res, text::ENTER), button(res, text::CANCEL))
        else {
            return;
        };
        let widths = Some([label.ceil(), enter, cancel]);
        if self.widths != widths {
            self.widths = widths;
            self.layout(tree);
        }
    }

    /// Row `i`'s frame (0: random), the one a press picks.
    #[must_use]
    pub fn row(&self, i: usize) -> Option<FrameId> {
        self.rows.get(i).map(|r| r.back)
    }

    /// Picks row `row` (0: random): its band, the panel's name, Enter on.
    pub fn pick(&mut self, tree: &mut Tree, row: usize) {
        if row >= self.rows.len() {
            return;
        }
        self.picked = Some(row);
        for (i, r) in self.rows.iter().enumerate() {
            if let Some(b) = tree.control_mut::<RowBack>(r.back) {
                b.picked = i == row;
            }
        }
        let name = match row.checked_sub(1) {
            Some(i) => self.view.missions.get(i).map_or(0, |m| m.name),
            None => text::RANDOM_NAME,
        };
        set_text(tree, self.picked_name, name);
        tree.set_visible(self.picked_name, true);
        tree.set_enabled(self.enter, true);
    }

    /// `n` as the window's; `None` when not its. `roll` is the random
    /// number Enter draws its random picks from.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify, roll: u32) -> Option<SelectNotify> {
        let ours_drop = match n {
            Notify::Activated(id) => id == self.options || tree.popup_of(self.options) == Some(id),
            Notify::Selected { id, .. } => id == self.options,
            _ => false,
        };
        if ours_drop {
            if let Some(Notify::Activated(id)) = drop_list::route(tree, n)
                && id == self.options
            {
                let picked = self.option_index(tree);
                let desc = match picked.checked_sub(1) {
                    Some(i) => self.view.options.get(i).map_or(0, |o| o.desc),
                    None => text::RANDOM_OPTION_DESC,
                };
                set_text(tree, self.option_desc, desc);
            }
            return Some(SelectNotify::Consumed);
        }
        match n {
            Notify::Activated(id) if id == self.cancel => Some(SelectNotify::Close),
            Notify::CloseClicked(id) if id == self.window => Some(SelectNotify::Close),
            Notify::Activated(id) if id == self.enter => {
                Some(self.enter(tree, roll).unwrap_or(SelectNotify::Consumed))
            }
            Notify::Resized(id) if id == self.window => {
                self.layout(tree);
                Some(SelectNotify::Consumed)
            }
            Notify::Activated(id) => {
                let row = self.rows.iter().position(|r| r.back == id)?;
                self.pick(tree, row);
                Some(SelectNotify::Consumed)
            }
            _ => None,
        }
    }

    /// The drop list's selection (0: random).
    fn option_index(&self, tree: &mut Tree) -> usize {
        tree.control_mut::<DropList>(self.options)
            .map_or(0, |d| d.selected())
    }

    /// Enter: the picked row's mission and the option's value; row 0 and
    /// option 0 each a random entry (`roll`'s low and high halves).
    fn enter(&self, tree: &mut Tree, roll: u32) -> Option<SelectNotify> {
        let row = self.picked?;
        let (lo, hi) = (roll & 0xffff, roll >> 16);
        let at = |n: usize, r: u32| usize::try_from(r).ok()?.checked_rem(n);
        let mission = match row.checked_sub(1) {
            Some(i) => self.view.missions.get(i)?,
            None => self.view.missions.get(at(self.view.missions.len(), lo)?)?,
        }
        .mission;
        let option = match self.option_index(tree).checked_sub(1) {
            Some(i) => self.view.options.get(i),
            None => at(self.view.options.len(), hi).and_then(|i| self.view.options.get(i)),
        };
        Some(SelectNotify::Enter {
            mission,
            value: option.map_or(0, |o| o.value),
        })
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The option label's width until its text is measured.
const OPTION_LABEL_W: Unit = 40.0;

#[cfg(test)]
mod tests;
