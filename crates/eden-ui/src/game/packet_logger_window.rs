//! GWToolbox's Packet Logger window
//! (`Windows/PacketLoggerWindow.cpp` `Draw`, `upstream/dev`): the "Enable
//! Packet Logging", "Log Packet Content" and "Auto ignore incoming packets"
//! boxes on one line, "Log NPC Dialogs" under them, then the lists:
//! "Ignored Packets" and "Blocked Packets", each with Select All, Deselect
//! All and one box per `StoC` header, twelve to a row (`i % 12`, 80 wide).
//! A click is a
//! [`PacketLoggerAction`]; the host decides
//! (`eden_client::qol::packet_logger`, `eden_link::block_list`).
//!
//! GWToolbox prints its lines to the debug console; here they show in the
//! window, between the boxes and the lists, newest at the bottom (the lines
//! that fit; the view takes a resize), a `StoC` line in [`STOC`] and a `CtoS`
//! line in [`CTOS`]. A row over the log with the Filter box (a packet's name
//! holds the term), Pause (no new lines), Clear and Copy (the shown lines to
//! the clipboard); a third list, "Blocked `CtoS`", one box per `CtoS` opcode
//! (GWToolbox blocks only `StoC`). The lists share one place, picked by page
//! tabs (GWToolbox's `CollapsingHeader`s, which start closed), and scroll in a
//! view ([`ScrollView`]). A header's box has no tooltip (GWToolbox's shows
//! details of the client's memory), nor a box its help mark. The window's place
//! is Eden's (GWToolbox's first-use 256 × 128, centred, is too small for the
//! lists). Kept on the screen as every toolbox window: its least size
//! ([`MIN_W`]) fits the largest interface size's screen, where the first three
//! boxes wrap, the tabs and buttons narrow and a list holds fewer columns than
//! twelve ([`PacketLoggerWindow::relayout`]).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use std::cell::Cell;

use eden_client::ui_art::RichText;

use super::layout::frame_flags;
use super::text::{self, LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::Tab;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// `i % 12`: the boxes a row of a list holds.
pub const COLUMNS: u16 = 12;
/// `offset += 80.0f * FontScale()`: a box's column.
pub const COLUMN_W: Unit = 80.0;
/// The window's content width when opened: twelve columns and the list's
/// scroll bar.
pub const WIDTH: Unit = COLUMN_W * 12.0 + scroll_bar::BAR_WIDTH + scroll_bar::CONTENT_GAP;
/// One log line's height.
pub const LINE_H: Unit = 16.0;
/// The log lines the window shows when opened.
pub const LOG_LINES: u16 = 16;
/// A list's rows shown when opened; more scroll.
pub const LIST_ROWS: u16 = 6;
/// The fewest rows a list shows.
pub const MIN_LIST_ROWS: u16 = 2;
/// The fewest lines the log shows.
pub const MIN_LOG_LINES: u16 = 4;
/// The least client width: it fits the largest interface size's screen (590
/// units at 1280 × 800), as the GWMarket window's.
pub const MIN_W: Unit = 540.0;
/// The four boxes' widths (their labels fit); the fourth starts the next line.
const CHECK_WIDTHS: [Unit; 4] = [210.0, 180.0, 270.0, 180.0];
/// A button's width.
const BUTTON_W: Unit = 110.0;
/// The filter box's width.
const FILTER_W: Unit = 200.0;
/// The filter's label width.
const LABEL_W: Unit = 50.0;
/// An edit box's height.
const EDIT_H: Unit = 20.0;
/// A tab's width.
const TAB_W: Unit = 150.0;
/// A tab's height.
const TAB_H: Unit = 26.0;
/// `ItemSpacing`.
const GAP: Unit = 4.0;
/// The space under the caption.
const TOP_PAD: Unit = 8.0;
/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left.
const ORIGIN: [Unit; 2] = [160.0, 120.0];
/// A `StoC` line's colour.
pub const STOC: [u8; 4] = [0xc8, 0xe6, 0xff, 0xff];
/// A `CtoS` line's colour.
pub const CTOS: [u8; 4] = [0xff, 0xe0, 0xa0, 0xff];
/// Anchored at the client area's top-left.
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;

/// The log: the last lines that fit, newest at the bottom, each in its
/// colour.
#[derive(Debug, Default)]
struct LogView {
    lines: Vec<(RichText, [u8; 4])>,
    generation: u32,
}

impl Control for LogView {
    fn kind(&self) -> &'static str {
        "packet_logger_log"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few dozen lines"
        )]
        let fit = (r.h / LINE_H).floor().max(0.0) as usize;
        let shown = self.lines.len().min(fit);
        let first = self.lines.len().saturating_sub(shown);
        for (i, (line, colour)) in self.lines.iter().skip(first).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few dozen lines")]
            let y = r.y + r.h - shown.saturating_sub(i) as Unit * LINE_H;
            let rect = Rect::new(r.x, y, r.w, LINE_H);
            text::cell_text(out, res, view, line, &[], rect, *colour, self.generation);
        }
    }
}

/// The window's words: GWToolbox's, in the host's language.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    /// The title (`Name()`).
    pub title: &'a str,
    /// "Enable Packet Logging", "Log Packet Content", "Auto ignore incoming
    /// packets", "Log NPC Dialogs".
    pub checks: [&'a str; 4],
    /// The lists: "Ignored Packets", "Blocked Packets", "Blocked `CtoS`".
    pub lists: [&'a str; 3],
    /// "Select All", "Deselect All".
    pub buttons: [&'a str; 2],
    /// "Filter", "Pause", "Clear", "Copy".
    pub log: [&'a str; 4],
}

/// Which list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// "Ignored Packets" (`StoC` headers).
    Ignored,
    /// "Blocked Packets" (`StoC` headers).
    Blocked,
    /// "Blocked `CtoS`" (`CtoS` opcodes).
    BlockedOut,
}

impl List {
    const ALL: [Self; 3] = [Self::Ignored, Self::Blocked, Self::BlockedOut];
}

/// What a click on the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketLoggerAction {
    /// Box `index` of the four (enable, content, auto ignore, NPC dialogs)
    /// is now `on`.
    Switch {
        /// 0 enable, 1 content, 2 auto ignore, 3 NPC dialogs.
        index: usize,
        /// Checked.
        on: bool,
    },
    /// A list's box is now `on`.
    Toggle {
        /// The list.
        list: List,
        /// The header (or `CtoS` opcode).
        header: u16,
        /// Checked.
        on: bool,
    },
    /// Select All (`true`) or Deselect All on the shown list.
    All(List, bool),
    /// Pause is now on or off.
    Pause(bool),
    /// Clear.
    Clear,
    /// Copy.
    Copy,
}

/// One list's frames.
#[derive(Debug)]
struct ListFrames {
    view: FrameId,
    boxes: Vec<FrameId>,
}

/// The open window.
#[derive(Debug)]
pub struct PacketLoggerWindow {
    /// The window frame.
    pub window: FrameId,
    checks: [FrameId; 4],
    filter_label: FrameId,
    log: FrameId,
    filter: FrameId,
    pause: FrameId,
    clear: FrameId,
    copy: FrameId,
    tabs: [FrameId; 3],
    buttons: [FrameId; 2],
    lists: [ListFrames; 3],
    shown: List,
    /// The client area and the button and box heights last laid out by.
    laid: Cell<Option<(Rect, [Unit; 2])>>,
}

fn authored(s: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(s))
}

fn button(s: &str) -> Box<dyn Control> {
    Box::new(Button::new(
        authored(s),
        TextSource::Runtime,
        ButtonSkin::Standard,
    ))
}

/// The four boxes' places at client width `w`: each one's x and its line
/// (0 the first). The first three flow, the next line taking one that
/// would pass the edge; "Log NPC Dialogs" has no `SameLine`.
fn check_places(w: Unit) -> [[Unit; 2]; 4] {
    let mut out = [[0.0; 2]; 4];
    let (mut x, mut line) = (0.0, 0.0);
    for (i, (slot, cw)) in out.iter_mut().zip(CHECK_WIDTHS).enumerate() {
        if i == 3 || (x > 0.0 && x + cw > w) {
            x = 0.0;
            line += 1.0;
        }
        *slot = [x, line];
        x += cw + GAP * 2.0;
    }
    out
}

/// A box line's top.
fn check_y(line: Unit, ch: Unit) -> Unit {
    TOP_PAD + line * (ch + GAP)
}

/// The log's top at client width `w`: under the boxes and the Filter row.
fn log_top(w: Unit, ch: Unit, bh: Unit) -> Unit {
    let last = check_places(w)[3][1];
    check_y(last, ch) + ch + GAP + bh + GAP
}

/// The height under the log beside the list's view: a gap, the tab row,
/// a gap and the bottom gap.
fn below_log(bh: Unit) -> Unit {
    GAP + bh.max(TAB_H) + GAP + GAP
}

/// One list of `count` boxes in a view (placed by
/// [`PacketLoggerWindow::relayout`]).
fn list(tree: &mut Tree, window: FrameId, count: u16, on: &dyn Fn(u16) -> bool) -> ListFrames {
    let zero = Rect::new(0.0, 0.0, 0.0, 0.0);
    let view = tree.add_anchored(
        window,
        FrameSpec::new(zero, Box::new(ScrollView::new(0.0))),
        TOP_LEFT,
    );
    tree.set_wheel_catch(view, true);
    let boxes = (0..count)
        .map(|h| {
            let b = CheckBox::new(authored(&h.to_string()), TextSource::Runtime, on(h));
            tree.add_anchored(view, FrameSpec::new(zero, Box::new(b)), TOP_LEFT)
        })
        .collect();
    ListFrames { view, boxes }
}

/// What the window shows: the four switches, Pause, and each list's boxes.
pub struct LoggerState<'a> {
    /// Enable, content, auto ignore, NPC dialogs.
    pub switches: [bool; 4],
    /// Pause.
    pub paused: bool,
    /// Each list's size (the `StoC` table's twice, then the `CtoS` table's).
    pub counts: [u16; 3],
    /// Whether a list's box is on.
    pub on: &'a dyn Fn(List, u16) -> bool,
}

impl std::fmt::Debug for LoggerState<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoggerState")
            .field("switches", &self.switches)
            .field("paused", &self.paused)
            .field("counts", &self.counts)
            .finish_non_exhaustive()
    }
}

impl PacketLoggerWindow {
    /// Opens it with `words` and the host's `state`, on the Ignored list.
    #[allow(clippy::too_many_lines, reason = "one window's frames")]
    pub fn open(tree: &mut Tree, words: Words<'_>, state: &LoggerState<'_>) -> Self {
        let bh = button::native_height(tree.scale());
        let ch = button::check_native_height(tree.scale());
        let log_h = LINE_H * Unit::from(LOG_LINES);
        let list_h = rows_height(LIST_ROWS, ch);
        let content = [
            WIDTH,
            log_top(WIDTH, ch, bh) + log_h + below_log(bh) + list_h,
        ];
        let least_h = log_top(MIN_W, ch, bh)
            + LINE_H * Unit::from(MIN_LOG_LINES)
            + below_log(bh)
            + rows_height(MIN_LIST_ROWS, ch);
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top_border + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(words.title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("packet_logger_window");
        // The log takes a resize; the lists keep to the bottom
        // ([`Self::relayout`]).
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [MIN_W + left + right, least_h + top_border + bottom],
            "QolPacketLogger",
        );
        // Every frame is placed by `relayout` below.
        let zero = Rect::new(0.0, 0.0, 0.0, 0.0);
        let add = |tree: &mut Tree, control: Box<dyn Control>| {
            tree.add_anchored(window, FrameSpec::new(zero, control), TOP_LEFT)
        };
        let mut checks = [window; 4];
        for ((slot, label), on) in checks.iter_mut().zip(words.checks).zip(state.switches) {
            *slot = add(
                tree,
                Box::new(CheckBox::new(authored(label), TextSource::Runtime, on)),
            );
        }
        // Filter, Pause, Clear, Copy.
        let [filter_word, pause_word, clear_word, copy_word] = words.log;
        let filter_label = add(
            tree,
            Box::new(Label::new(
                authored(filter_word),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            )),
        );
        let mut edit = EditBox::new();
        edit.set_max_char_count(32);
        let filter = add(tree, Box::new(edit));
        let pause = add(
            tree,
            Box::new(CheckBox::new(
                authored(pause_word),
                TextSource::Runtime,
                state.paused,
            )),
        );
        let clear = add(tree, button(clear_word));
        let copy = add(tree, button(copy_word));
        let log = add(tree, Box::<LogView>::default());
        let mut tabs = [window; 3];
        for (i, (slot, label)) in tabs.iter_mut().zip(words.lists).enumerate() {
            *slot = add(
                tree,
                Box::new(Tab::new(authored(label), TextSource::Runtime, i == 0)),
            );
        }
        let mut buttons = [window; 2];
        for (slot, label) in buttons.iter_mut().zip(words.buttons) {
            *slot = add(tree, button(label));
        }
        let lists = List::ALL.map(|which| {
            let count = state.counts.get(which as usize).copied().unwrap_or(0);
            list(tree, window, count, &|h| (state.on)(which, h))
        });
        let w = Self {
            window,
            checks,
            filter_label,
            log,
            filter,
            pause,
            clear,
            copy,
            tabs,
            buttons,
            lists,
            shown: List::Ignored,
            laid: Cell::new(None),
        };
        w.show(tree, List::Ignored);
        super::toolbox::place(tree, window, super::toolbox::key::PACKET_LOGGER);
        w.relayout(tree);
        w
    }

    /// Lays the window's frames out in its client area, at its size: the
    /// first three boxes flow, wrapping at the edge, "Log NPC Dialogs" on
    /// its own line; the Filter box narrows to keep Pause, Clear and Copy
    /// on its row; the log takes the height left over the list (which keeps
    /// [`LIST_ROWS`] rows while the log keeps four lines, then gives way
    /// down to [`MIN_LIST_ROWS`]); the tabs and Select All / Deselect All
    /// narrow together; a list holds the columns that fit, up to
    /// [`COLUMNS`]. The host calls it every frame; nothing moves until the
    /// size changes.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        reason = "a handful of buttons and columns"
    )]
    pub fn relayout(&self, tree: &mut Tree) {
        use super::toolbox::put;
        let Some(c) = super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let bh = button::native_height(tree.scale());
        let ch = button::check_native_height(tree.scale());
        if self.laid.get() == Some((c, [bh, ch])) {
            return;
        }
        self.laid.set(Some((c, [bh, ch])));
        let at = |x: Unit, y: Unit, w: Unit, h: Unit| Rect::new(c.x + x, c.y + y, w, h);
        let places = check_places(c.w);
        for ((&id, [x, line]), w) in self.checks.iter().zip(places).zip(CHECK_WIDTHS) {
            put(tree, id, at(x, check_y(line, ch), w, ch));
        }
        let tools_top = log_top(c.w, ch, bh) - bh - GAP;
        let fixed = LABEL_W + GAP * 4.0 + BUTTON_W * 3.0;
        let filter_w = (c.w - fixed).clamp(0.0, FILTER_W);
        put(tree, self.filter_label, at(0.0, tools_top, LABEL_W, bh));
        put(
            tree,
            self.filter,
            at(LABEL_W, tools_top + (bh - EDIT_H) / 2.0, filter_w, EDIT_H),
        );
        let mut x = LABEL_W + filter_w + GAP * 2.0;
        put(
            tree,
            self.pause,
            at(x, tools_top + (bh - ch) / 2.0, BUTTON_W, ch),
        );
        for id in [self.clear, self.copy] {
            x += BUTTON_W + GAP;
            put(tree, id, at(x, tools_top, BUTTON_W, bh));
        }
        let log_y = log_top(c.w, ch, bh);
        let room = (c.h - log_y - below_log(bh)).max(0.0);
        let list_h = (room - LINE_H * Unit::from(MIN_LOG_LINES))
            .clamp(rows_height(MIN_LIST_ROWS, ch), rows_height(LIST_ROWS, ch));
        let log_h = (room - list_h).max(0.0);
        put(tree, self.log, at(0.0, log_y, c.w, log_h));
        let row_top = log_y + log_h + GAP;
        let share = ((c.w - 4.0 - GAP * 2.0) / (TAB_W * 3.0 + BUTTON_W * 2.0)).clamp(0.0, 1.0);
        let (tab_w, button_w) = (TAB_W * share, BUTTON_W * share);
        for (i, &id) in (0u8..).zip(&self.tabs) {
            put(
                tree,
                id,
                at(Unit::from(i) * (tab_w + 2.0), row_top, tab_w, TAB_H),
            );
        }
        for (i, &id) in (0u8..).zip(&self.buttons) {
            let x = c.w - (button_w + GAP) * Unit::from(2 - i);
            put(tree, id, at(x, row_top, button_w, bh));
        }
        let list_top = row_top + bh.max(TAB_H) + GAP;
        let inner = c.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a dozen columns at most"
        )]
        let columns = ((inner / COLUMN_W).floor() as u16).clamp(1, COLUMNS);
        for frames in &self.lists {
            let view = at(0.0, list_top, c.w, list_h);
            put(tree, frames.view, view);
            for (h, &id) in (0u16..).zip(&frames.boxes) {
                let x = COLUMN_W * Unit::from(h % columns);
                let y = Unit::from(h / columns) * (ch + GAP);
                put(tree, id, Rect::new(x, y, COLUMN_W - GAP, ch));
            }
            let rows = u16::try_from(frames.boxes.len())
                .unwrap_or(u16::MAX)
                .div_ceil(columns);
            if let Some(v) = tree.control_mut::<ScrollView>(frames.view) {
                v.set_content_height(rows_height(rows, ch));
                v.fit(view);
            }
        }
    }

    fn show(&self, tree: &mut Tree, which: List) {
        for (l, (frames, &tab)) in List::ALL.iter().zip(self.lists.iter().zip(&self.tabs)) {
            tree.set_visible(frames.view, *l == which);
            if let Some(t) = tree.control_mut::<Tab>(tab) {
                t.set_checked(*l == which);
            }
        }
    }

    /// The log's lines (oldest first, each with whether it is a `CtoS`
    /// line) and their generation (the host's, bumped whenever they or the
    /// filter change).
    pub fn set_lines<'a>(
        &self,
        tree: &mut Tree,
        lines: impl Iterator<Item = (&'a str, bool)>,
        generation: u32,
    ) {
        if let Some(v) = tree.control_mut::<LogView>(self.log)
            && v.generation != generation
        {
            v.lines = lines
                .map(|(l, out)| (RichText::from_text(l), if out { CTOS } else { STOC }))
                .collect();
            v.generation = generation;
        }
    }

    /// The Filter box's text.
    pub fn filter(&self, tree: &mut Tree) -> String {
        tree.control_mut::<EditBox>(self.filter)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
    }

    /// The switches, Pause and the shown list's boxes as the host holds them
    /// (auto ignore and Select All change them outside a click).
    pub fn sync(&self, tree: &mut Tree, state: &LoggerState<'_>) {
        for (&id, on) in self.checks.iter().zip(state.switches) {
            set_checked(tree, id, on);
        }
        set_checked(tree, self.pause, state.paused);
        let which = self.shown;
        if let Some(frames) = self.lists.get(which as usize) {
            for (h, &id) in (0u16..).zip(&frames.boxes) {
                set_checked(tree, id, (state.on)(which, h));
            }
        }
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// A tree notify on the window; `None` when it is not the window's. A
    /// tab switches the list here (`Some(None)`).
    pub fn on_notify(
        &mut self,
        tree: &mut Tree,
        notify: Notify,
    ) -> Option<Option<PacketLoggerAction>> {
        match notify {
            Notify::CheckedOn(id) | Notify::CheckedOff(id) | Notify::Activated(id)
                if self.tabs.contains(&id) =>
            {
                let i = self.tabs.iter().position(|&t| t == id)?;
                self.shown = *List::ALL.get(i)?;
                self.show(tree, self.shown);
                Some(None)
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let on = matches!(notify, Notify::CheckedOn(_));
                if let Some(index) = self.checks.iter().position(|&c| c == id) {
                    return Some(Some(PacketLoggerAction::Switch { index, on }));
                }
                if id == self.pause {
                    return Some(Some(PacketLoggerAction::Pause(on)));
                }
                for (which, frames) in List::ALL.iter().zip(&self.lists) {
                    if let Some(i) = frames.boxes.iter().position(|&b| b == id) {
                        return Some(Some(PacketLoggerAction::Toggle {
                            list: *which,
                            header: u16::try_from(i).ok()?,
                            on,
                        }));
                    }
                }
                None
            }
            Notify::Activated(id) => {
                if id == self.clear {
                    return Some(Some(PacketLoggerAction::Clear));
                }
                if id == self.copy {
                    return Some(Some(PacketLoggerAction::Copy));
                }
                let i = self.buttons.iter().position(|&b| b == id)?;
                Some(Some(PacketLoggerAction::All(self.shown, i == 0)))
            }
            _ => None,
        }
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

fn set_checked(tree: &mut Tree, id: FrameId, on: bool) {
    if let Some(c) = tree.control_mut::<CheckBox>(id)
        && c.checked() != on
    {
        c.set_checked(on);
    }
}

/// `n` rows of boxes with their gaps.
fn rows_height(n: u16, ch: Unit) -> Unit {
    if n == 0 {
        0.0
    } else {
        Unit::from(n) * (ch + GAP) - GAP
    }
}

#[cfg(test)]
mod tests;
