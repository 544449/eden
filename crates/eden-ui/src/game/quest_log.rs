//! The quest log window (`L`): a projection
//! of `eden_client::quest_log`'s store as a [`QuestLogView`].
//!
//! | Here | Client |
//! |---|---|
//! | [`QuestLogWindow`] | the quest log, title `0x45c`, form row `[GmView-Dialog] Quest` ([`WINDOW_RECT`]) |
//! | the headings | `0x460` over the list and `0x468` over the summary, `0xffffeab8` |
//! | the list | per group a header (the skills window's [`GroupHeader`]) and under it its rows, a [`QuestEntry`] each, in a bordered scroll view (the skills window's [`BorderBox`]) |
//! | [`QuestSummary`] | the chosen quest's name, description and objectives, or the mission's goals |
//! | the button | "Abandon Quest" (`0x45d`) |
//! | the confirm | body `0x45e`, buttons `0x17` (confirm) / `0x18` |
//! | [`TaskTracker`] | the mission's open goals, else the active quest |
//!
//! Layout (desktop): the list heading docked top, 4; the list inset 2 left and
//! right at the top of the top 40 % of what is left, its native height at least
//! 80, then 4; one row with the abandon button at the right (100 wide) and the
//! summary heading at the left, then 5; the summary fills the rest, full width.
//!
//! The host composes the headings (`0x463` / `0x464` / `0x11678` /
//! `0x465`), the earned row (`0x461`) and the "given by" line (`0x467` /
//! `0x466`) (`eden_client::quest_log`); a heading's press toggles its group
//! (the host keeps the collapsed set for the session); a status line is drawn
//! as its steps ([`SummaryLine::steps`]).
//!
//! The summary scrolls: it is a page in a view, as tall as its lines at the
//! view's content width, so a long description stays inside the window.
//!
//! Where Eden differs: each summary line wraps at the view's width; the abandon
//! tooltip is not shown; the list is its rows' height plus the box border, at
//! most its share, at least 80 (Assumed: the box adds its border); the abandon
//! button is its native height (`button::native_height`: one default line + the
//! button's border).
//!
//! [`BorderBox`]: super::skills_window::parts::BorderBox
//! [`GroupHeader`]: super::skills_window::parts::GroupHeader
//!
//! The confirm is the client's: a small caption-less dialog box (body `0x45e`,
//! buttons `0x17` / `0x18`) that is part of the quest log window, not a
//! top-level dialog. It lands at the window's bottom-left (see `layout`). Its
//! size and layout are the message dialog's ([`dlg_msg`]): the body 10 down at
//! full width, the buttons at the bottom-right, "no" (`0x18`) rightmost and the
//! confirm (`0x17`) left of it, each 120 wide, the box at least 330 × 130.

use eden_client::quest_log::{GroupKey, QuestTag, TASK_STEPS_MAX, parse_status, text as qtext};
use eden_client::ui_art::{RichText, RunContent, TextRun};
use eden_client::ui_strings::StringKey;

use super::dlg_msg;
use super::skills_window::parts::{BOX_BORDER, BorderBox, GroupHeader, header_h};
use super::skin::{self, ImageCell};
use super::strings::{TextSlot, shown};
use super::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::drop_list::SELECTION;
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::world_map_info::{draw_thumb_border, draw_thumbnail};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, UiScale, Unit,
};

/// Room for the scroll bar right of the rows: the bar's width and its gap
/// (`scroll_bar::BAR_WIDTH` + `scroll_bar::CONTENT_GAP`, as the skills window's list).
const SCROLL_ROOM: Unit =
    super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP;

/// The window's style: caption, close box, resizable.
/// Without the `0x100` pin: the window keeps it only with pref `0x67`, and the
/// host adds it then (`super::widgets::window_frame::show_pin`).
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// Forms file 96337 `[GmView-Dialog]` `Quest = 296, 60, 288, 442, lt, 200,
/// 300`, at 1024 × 768.
pub const WINDOW_RECT: Rect = Rect::new(296.0, 60.0, 288.0, 442.0);
/// The same row's minimum: `200, 300`.
pub const WINDOW_MIN: [Unit; 2] = [200.0, 300.0];
/// A summary line's least height (one line of the default style at Normal) for
/// Eden's clip test. The client does not clip.
pub const LINE_H: Unit = 18.0;
/// The list's share of the height left under its heading (desktop)…
const LIST_SHARE: f32 = 0.4;
/// …and its least height.
const LIST_MIN_H: Unit = 80.0;
/// The gap under the list's heading.
const UNDER_HEADING: Unit = 4.0;
/// The list's inset at each side.
const LIST_INSET: Unit = 2.0;
/// The gap under the list.
const UNDER_LIST: Unit = 4.0;
/// The gap under the row of the abandon button and the summary heading (the row
/// is as tall as the taller of the two).
const UNDER_ROW: Unit = 5.0;
/// On the mobile menu the list takes this share of the width, the left
/// half.
const MOBILE_LIST_SHARE: f32 = 0.5;
/// On the mobile menu the list heading keeps at least the abandon button's
/// height plus this.
const MOBILE_HEADING_RESERVE: Unit = 5.0;
/// On the mobile menu the right half starts this far past the list's edge.
const MOBILE_COLUMN_GAP: Unit = 8.0;
/// The abandon button's width (top right; only when shown).
const ABANDON_MIN_W: Unit = 100.0;
/// The mission row's name: the coded text `(0x462)`.
pub const MISSION_ROW: u32 = 0x462;
/// The text over the list (the coded text `(0x460)`).
const LIST_HEADING: u32 = 0x460;
/// The text over the summary (the coded text `(0x468)`).
const SUMMARY_HEADING: u32 = 0x468;
/// The headings' frame codes.
const HEADING_CODES: [u32; 2] = [4, 5];
/// The headings' text style.
const HEADING_STYLE: u32 = 8;
/// The headings' colour.
const HEADING: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// A row's name colour (`0xfff0f0f0`).
const ROW: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The chosen row's name colour (`0xffffeab8`).
const CHOSEN: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// A summary line's look: the name is in `0xffffeab8` ([`HEADING`]); the
/// description has the default style and its colour, no extra effects.
const SUMMARY_EFFECTS: u32 = 0;
/// A list row's height: forms file 96337 `[GmQuestLog-Entry]` `DefSize = 280,
/// 18`.
pub const ROW_H: Unit = 18.0;
/// The name is 18 in, its centre 10 down (no vertical lock: centre-relative,
/// native height).
const ROW_TEXT_X: Unit = 18.0;
const ROW_TEXT_CY: Unit = 10.0;
/// The chosen row's highlight grows the row's rect by 2 on each side.
const SELECTION_GROW: Unit = 2.0;

/// One list line.
#[derive(Clone, Debug, PartialEq)]
pub enum ListLine {
    /// A group heading: its text, its group, and whether it is collapsed (its
    /// rows are then not listed).
    Heading {
        /// The text.
        key: StringKey,
        /// The group (the expander's toggle names it).
        group: GroupKey,
        /// Collapsed.
        collapsed: bool,
    },
    /// A row.
    Row {
        /// Which.
        tag: QuestTag,
        /// Its text.
        name: StringKey,
        /// A guide quest (`logState & 0x4`; a mission row is not one): sorted
        /// first in its group
        guide: bool,
    },
}

/// A list line's height: a group header's or a row's.
const fn line_height(line: &ListLine, header: Unit) -> Unit {
    match line {
        ListLine::Heading { .. } => header,
        ListLine::Row { .. } => ROW_H,
    }
}

/// One summary line.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent line flags")]
pub struct SummaryLine {
    /// The text.
    pub key: StringKey,
    /// Done (a goal): struck through.
    pub done: bool,
    /// A status text: drawn as its steps (the quest status parse over the
    /// resolved text, [`eden_client::quest_log::parse_status`]), one per
    /// line; a done step struck through.
    pub steps: bool,
    /// The "given by" line's colour (`0xffffeab8`), else the pane's.
    pub cream: bool,
    /// One blank line of the default text height above it.
    pub gap_before: bool,
    /// A mission goal, listed with `done` = goal bit 1 and drawn as a quest
    /// step is; `Some(bullet)`: the bullet only with goal bit 0. `None`: not a
    /// goal.
    pub goal: Option<bool>,
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct QuestLogView {
    /// The list, headings and rows in order.
    pub lines: Vec<ListLine>,
    /// The highlighted row.
    pub chosen: Option<QuestTag>,
    /// The summary.
    pub summary: Vec<SummaryLine>,
    /// The abandon button: shown, enabled.
    pub abandon: (bool, bool),
}

/// A line with its text slot.
#[derive(Debug)]
struct Slotted<T> {
    item: T,
    slot: TextSlot,
}

/// One list row ([`ROW_H`]). The chosen row is highlighted (122681 row 1 over
/// the row grown by 2); the name (not wrapping, no effects) is in
/// `0xfff0f0f0`, or `0xffffeab8` while chosen. A left press chooses it.
#[derive(Debug)]
pub struct QuestEntry {
    name: TextSlot,
    chosen: bool,
}

impl Control for QuestEntry {
    fn kind(&self) -> &'static str {
        "quest_entry"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if self.chosen {
            let g = SELECTION_GROW;
            skin::nine_slice(
                out,
                res,
                SELECTION[1],
                Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        let Some((t, generation)) = shown(&self.name, res.strings()) else {
            return;
        };
        // A coded name's wire runs fill its slots.
        let slots = t.slots();
        let req = TextRequest {
            text: t.rich(),
            rect: Rect::new(
                r.x + ROW_TEXT_X,
                r.y + ROW_TEXT_CY - ROW_H * 0.5,
                (r.w - ROW_TEXT_X).max(0.0),
                ROW_H,
            ),
            style: u32::MAX,
            extra_effects: 0,
            colour: Some(if self.chosen { CHOSEN } else { ROW }),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        let _ = text::frame_text(out, res, &req, view);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// The characters of `rich`'s text runs (the decoded name the sort compares).
fn plain_chars(rich: &RichText) -> Vec<char> {
    rich.runs
        .iter()
        .filter_map(|r| match &r.content {
            RunContent::Text(c) => Some(c.iter().copied()),
            RunContent::Slot(_) => None,
        })
        .flatten()
        .collect()
}

/// One list frame: a group's header or a row.
#[derive(Clone, Debug, PartialEq)]
enum ListFrame {
    Heading(GroupKey),
    Row(QuestTag),
}

/// A resolved status text cut into its steps (`parse_status` over the text
/// runs' chars), each step's runs keeping their styles, its known token
/// (`{s}` / `{sc}`) dropped: the client skips a known token and copies the step
/// from there to the next `{` (token id 1 sets the done flag); an unknown
/// prefix stays, as the parser keeps it. Slots are dropped (a status text has
/// none).
pub(super) fn step_texts(rich: &RichText) -> Vec<(RichText, bool)> {
    let chars: Vec<(char, usize)> = rich
        .runs
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match &r.content {
            RunContent::Text(c) => Some(c.iter().map(move |&ch| (ch, i))),
            RunContent::Slot(_) => None,
        })
        .flatten()
        .collect();
    let plain: Vec<char> = chars.iter().map(|&(c, _)| c).collect();
    parse_status(&plain)
        .into_iter()
        .filter_map(|step| {
            let part = chars.get(step.start.saturating_add(step.token)..step.end)?;
            let mut runs: Vec<TextRun> = Vec::new();
            for &(ch, i) in part {
                let src = rich.runs.get(i)?;
                match runs.last_mut() {
                    Some(last) if last.style == src.style => {
                        if let RunContent::Text(c) = &mut last.content {
                            c.push(ch);
                        }
                    }
                    _ => {
                        // A step is its own line: no break inside it.
                        let mut run = src.clone();
                        run.content = RunContent::Text(vec![ch]);
                        run.break_before = eden_client::ui_art::Break::default();
                        runs.push(run);
                    }
                }
            }
            (!runs.is_empty()).then(|| {
                (
                    RichText {
                        runs,
                        anchors: rich.anchors.clone(),
                    },
                    step.done,
                )
            })
        })
        .collect()
}

/// The step bullet: an image list of two 13² cells in 32 × 16 (cell 1 open,
/// cell 0 done).
const BULLET_ART: u32 = 108_147;
/// The bullet's native side…
const BULLET_SIDE: Unit = 10.0;
/// …and the space at its right.
/// Assumed: it adds to the bullet's width, so the text starts past it.
const BULLET_BORDER: Unit = 2.0;
/// A step's border: 1 above and below.
const TASK_BORDER: Unit = 1.0;
/// An open step's colour (`0xfff0f0f0`, effects 0)…
const STEP_OPEN: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// …a done step's (`0xffa0a0a0`, effects `0x80`, struck through).
const STEP_DONE: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];

/// The summary lines.
#[derive(Debug, Default)]
pub struct QuestSummary {
    lines: Vec<Slotted<SummaryLine>>,
}

impl QuestSummary {
    /// One step at `y`: the bullet top-left, the text beside it, centred down;
    /// returns its height. Draws only with `out`.
    /// Without `bullet` the text starts at the left.
    #[allow(
        clippy::too_many_arguments,
        clippy::unused_self,
        reason = "one draw call's state; a method beside the frame's other draws"
    )]
    fn draw_task(
        &self,
        (rich, slots): (&RichText, &[SlotValue<'_>]),
        (done, bullet): (bool, bool),
        generation: u32,
        r: Rect,
        y: Unit,
        view: &FrameView<'_>,
        out: Option<&mut DrawList>,
        res: &mut Resources,
    ) -> Unit {
        let x = if bullet {
            r.x + BULLET_SIDE + BULLET_BORDER
        } else {
            r.x
        };
        let mut req = TextRequest {
            text: rich,
            rect: Rect::new(x, y + TASK_BORDER, (r.x + r.w - x).max(0.0), 0.0),
            style: u32::MAX,
            extra_effects: if done { effect::STRIKE } else { 0 },
            colour: Some(if done { STEP_DONE } else { STEP_OPEN }),
            flags: LayoutFlags(LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots,
            frame: view.id,
            generation,
        };
        let text_h = text::measure(res, &req, view.scale)[1];
        let inner = if bullet {
            text_h.max(BULLET_SIDE)
        } else {
            text_h
        };
        req.rect.h = inner;
        let Some(out) = out else {
            return inner + 2.0 * TASK_BORDER;
        };
        if bullet {
            let cell = ImageCell {
                index: u32::from(!done),
                cell: [13, 13],
                sheet: [32, 16],
            };
            skin::image(
                out,
                res,
                BULLET_ART,
                Some(cell),
                Rect::new(r.x, y + TASK_BORDER, BULLET_SIDE, BULLET_SIDE),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        let _ = text::frame_text(out, res, &req, view);
        inner + 2.0 * TASK_BORDER
    }
}

impl QuestSummary {
    /// The lines' total height at `width`: the page the pane's view
    /// scrolls over.
    fn content_height(
        &self,
        id: FrameId,
        width: Unit,
        scale: &UiScale,
        res: &mut Resources,
    ) -> Unit {
        let page = FrameView::new(id, Rect::new(0.0, 0.0, width, Unit::INFINITY), scale);
        self.pass(&page, None, res, 0.0)
    }

    /// One pass over the lines from `y0`: draws them when `out` is given,
    /// and answers their total height either way.
    fn pass(
        &self,
        view: &FrameView<'_>,
        mut out: Option<&mut DrawList>,
        res: &mut Resources,
        y0: Unit,
    ) -> Unit {
        let r = view.rect;
        let gap = super::screens::char_select::text_height(u32::MAX, view.scale);
        let bottom = r.y + r.h;
        let mut y = y0;
        for l in &self.lines {
            if l.item.gap_before {
                y += gap;
            }
            if y + LINE_H > bottom {
                break;
            }
            let Some((t, generation)) = shown(&l.slot, res.strings()) else {
                continue;
            };
            // The coded string's own runs — a numeric parameter's digits among
            // them (the numeric parse, `Origin::Coded`) — are slots; drawn with
            // no slot values they would vanish.
            let slots = t.slots();
            let parts: Vec<(RichText, bool)> = if l.item.steps {
                step_texts(t.rich())
            } else {
                vec![(t.rich().clone(), l.item.done)]
            };
            for (rich, done) in &parts {
                if y + LINE_H > bottom {
                    break;
                }
                let task = if l.item.steps {
                    Some(true)
                } else {
                    l.item.goal
                };
                if let Some(bullet) = task {
                    y += self.draw_task(
                        (rich, &slots),
                        (*done, bullet),
                        generation,
                        r,
                        y,
                        view,
                        out.as_deref_mut(),
                        res,
                    );
                    continue;
                }
                let colour = if l.item.cream {
                    Some(HEADING)
                } else {
                    // The style's colour.
                    None
                };
                let mut req = TextRequest {
                    text: rich,
                    rect: Rect::new(r.x, y, r.w, 0.0),
                    style: u32::MAX,
                    extra_effects: SUMMARY_EFFECTS,
                    colour,
                    flags: LayoutFlags(0),
                    hovered_anchor: None,
                    slots: &slots,
                    frame: view.id,
                    generation,
                };
                let h = text::measure(res, &req, view.scale)[1].max(LINE_H);
                req.rect.h = h;
                if let Some(out) = out.as_deref_mut() {
                    let _ = text::frame_text(out, res, &req, view);
                }
                y += h;
            }
        }
        y - y0
    }
}

impl Control for QuestSummary {
    fn kind(&self) -> &'static str {
        "quest_summary"
    }

    /// Each line wraps at the frame's width (a description is a paragraph)
    /// and the next starts under it.
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let _ = self.pass(view, Some(out), res, view.rect.y);
    }
}

/// The task tracker's default top-left at 1024 × 768 (`10,150`, anchor `lt`;
/// the form's size is 0, the frame sizes itself).
pub const TRACKER_AT: [Unit; 2] = [10.0, 150.0];
/// The task tracker's own size: `275 × 32`.
pub const TRACKER_SIZE: [Unit; 2] = [275.0, 32.0];
/// The narrowest the tracker gets (**OURS**): the picture and a few words.
const TRACKER_MIN_W: Unit = 150.0;
/// The task label's text style (effects `0x10`)…
const TASK_STYLE: u32 = 7;
/// …where it starts beside a picture on the left…
const TASK_LABEL_X: Unit = 42.0;
/// …and the picture's side, also the task's least height; the label is as
/// wide as the tracker less this, wherever it starts.
const TASK_PICTURE_SIDE: Unit = 32.0;

/// What the task tracker shows (`eden_client::quest_log::task`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    /// The name, with a mission's open goals behind it.
    pub text: StringKey,
    /// A quest's status text: its first open steps follow the name.
    pub status: Option<StringKey>,
    /// The picture's file without an open step, and with one; 0 draws none.
    pub pictures: [u32; 2],
}

/// The task: its picture and, in one paragraph, its text. The picture is on
/// the side of the screen's nearer edge, level with the text's top; the text
/// keeps clear of its place also without one. It starts at the tracker's top;
/// one taller than the tracker grows up from its bottom.
#[derive(Debug, Default)]
struct TaskFrame {
    task: Option<Task>,
    text: Option<TextSlot>,
    status: Option<TextSlot>,
    /// OURS: grow down instead: the mobile interface's compass is right
    /// above.
    down: bool,
}

impl TaskFrame {
    /// Takes `task`; a text not there yet leaves the old one up.
    fn set(&mut self, task: Option<Task>) {
        if self.task == task {
            return;
        }
        let same_text = task.map(|t| t.text) == self.task.map(|t| t.text);
        let old = self.text.take();
        self.text = task.map(|t| TextSlot::renew(old, t.text));
        // Another task's steps never stand behind this one's name.
        let old = self.status.take().filter(|_| same_text);
        self.status = task
            .and_then(|t| t.status)
            .map(|key| TextSlot::renew(old, key));
        self.task = task;
    }
}

/// Joins the first open ones of `steps` behind `text` as the task-step joins
/// do, with a space between two; whether there was one.
fn join_steps(text: &mut RichText, steps: Vec<(RichText, bool)>) -> bool {
    let mut joined = false;
    let open = steps.into_iter().filter(|(_, done)| !done);
    for (step, _) in open.take(TASK_STEPS_MAX) {
        if joined {
            text.runs.extend(RichText::plain(" ").runs);
        }
        joined = true;
        let first = u16::try_from(text.anchors.len()).unwrap_or(u16::MAX);
        text.anchors.extend(step.anchors);
        text.runs.extend(step.runs.into_iter().map(|mut run| {
            run.style.anchor = run.style.anchor.map(|a| a.saturating_add(first));
            run
        }));
    }
    joined
}

impl Control for TaskFrame {
    fn kind(&self) -> &'static str {
        "task_tracker"
    }

    /// **OURS**: a saved place or a customize drag sizes the tracker (the
    /// client's keeps [`TRACKER_SIZE`]); one saved without a width has its own.
    fn size_query(&self, [w, h]: [Unit; 2]) -> Option<[Unit; 2]> {
        let [own_w, own_h] = TRACKER_SIZE;
        let w = if w < 1.0 { own_w } else { w.max(TRACKER_MIN_W) };
        Some([w, h.max(own_h)])
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let (Some(task), Some(text)) = (self.task, &self.text) else {
            return;
        };
        let Some((name, generation)) = shown(text, res.strings()) else {
            return;
        };
        let status = self.status.as_ref();
        let steps = status
            .and_then(|slot| shown(slot, res.strings()))
            .map_or_default(|(status, _)| step_texts(status.rich()));
        let mut rich = name.rich().clone();
        let stepped = join_steps(&mut rich, steps);
        let r = view.rect;
        let width = r.w;
        let left = r.x + width * 0.5 < view.scale.screen[0] * 0.5;
        let (picture_x, label_x) = if left {
            (r.x, r.x + TASK_LABEL_X)
        } else {
            (r.x + width - TASK_PICTURE_SIDE, r.x)
        };
        let slots = name.slots();
        let mut req = TextRequest {
            text: &rich,
            rect: Rect::new(label_x, r.y, (width - TASK_PICTURE_SIDE).max(0.0), 0.0),
            style: TASK_STYLE,
            extra_effects: effect::SHADOW,
            colour: None,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        req.rect.h = text::measure(res, &req, view.scale)[1];
        if !self.down {
            req.rect.y = r.y + r.h - req.rect.h.max(r.h).max(TASK_PICTURE_SIDE);
        }
        let at = Rect::new(picture_x, req.rect.y, TASK_PICTURE_SIDE, TASK_PICTURE_SIDE);
        let _ = text::frame_text(out, res, &req, view);
        let [plain, open] = task.pictures;
        let file = if stepped { open } else { plain };
        if file != 0 {
            draw_thumbnail(file, at, view, out, res);
            draw_thumb_border(at, view, out, res);
        }
    }
}

/// The task tracker: one task, the mouse passes through.
#[derive(Debug)]
pub struct TaskTracker {
    /// The frame.
    pub window: FrameId,
}

impl TaskTracker {
    /// Opens the tracker at its default place.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let [x, y] = TRACKER_AT;
        let [w, h] = TRACKER_SIZE;
        let window = tree.add(
            root,
            FrameSpec::new(Rect::new(x, y, w, h), Box::new(TaskFrame::default())),
        );
        tree.set_identity(window, Some(0x7d), Some("TaskTracker"));
        tree.set_hud_key(window, super::layout::hud::TASK_TRACKER);
        tree.set_mouse_enabled(window, false);
        Self { window }
    }

    /// Shows `task`, or nothing.
    pub fn update(&self, tree: &mut Tree, task: Option<Task>) {
        let down = tree.is_mobile();
        if let Some(frame) = tree.control_mut::<TaskFrame>(self.window) {
            frame.down = down;
            frame.set(task);
        }
    }

    /// What it shows.
    pub fn task(&self, tree: &mut Tree) -> Option<Task> {
        tree.control_mut::<TaskFrame>(self.window)?.task
    }

    /// Closes the tracker.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

impl QuestSummary {
    /// Takes `lines` (keeps the slots when they did not change); `true` when
    /// they changed.
    fn set(&mut self, lines: &[SummaryLine]) -> bool {
        let same = self.lines.len() == lines.len()
            && self.lines.iter().zip(lines).all(|(a, b)| a.item == *b);
        if !same {
            // Kept slots re-keyed: a changed count holds its old text until
            // it lands (the `strings` module doc's hold).
            let mut old = std::mem::take(&mut self.lines).into_iter();
            self.lines = lines
                .iter()
                .map(|line| Slotted {
                    item: *line,
                    slot: TextSlot::renew(old.next().map(|o| o.slot), line.key),
                })
                .collect();
        }
        !same
    }
}

/// The confirm's frame codes: the body, the confirm button, the other one.
mod confirm_code {
    pub(super) const BODY: u32 = 0;
    pub(super) const CONFIRM: u32 = 1;
    pub(super) const CANCEL: u32 = 2;
}

/// The body's stand-in width until its string has landed (the trash
/// prompt's, `inventory::confirm`). First frames only.
const CONFIRM_BODY_W: Unit = 300.0;

/// The confirm's button slots: 5 the confirm (`0x17`), 2 the other (`0x18`).
const CONFIRM_SLOTS: [u32; 2] = [5, 2];

/// The confirm box's outer size: the message dialog's size ([`dlg_msg::size`])
/// for the body's stand-in size (one line [`CONFIRM_BODY_W`] wide until the
/// string is measured) plus the caption-less dialog border.
fn confirm_size(scale: &super::UiScale) -> [Unit; 2] {
    let line = super::screens::char_select::text_height(u32::MAX, scale);
    let [w, h] = dlg_msg::size(
        [CONFIRM_BODY_W, line],
        CONFIRM_SLOTS.len(),
        super::widgets::button::native_height(scale),
    );
    let [left, top, right, below] = client_border(0);
    [w + left + right, h + top + below]
}

/// What a notify meant to the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestLogNotify {
    /// A row chosen.
    Chosen(QuestTag),
    /// A group's expander pressed.
    Toggle(GroupKey),
    /// The confirm's confirm button.
    ConfirmAbandon,
    /// The window's close box.
    Closed,
    /// Taken (the abandon button opened the confirm, its other button
    /// closed it).
    Consumed,
    /// Not the window's.
    Pass(Notify),
}

/// The open window.
#[derive(Debug)]
pub struct QuestLogWindow {
    /// The window.
    pub window: FrameId,
    /// The headings over the list and the summary.
    headings: [FrameId; 2],
    /// The list's border and the scrolling view.
    list_box: FrameId,
    list: FrameId,
    /// The view's lines as the host gave them.
    lines: Vec<ListLine>,
    /// The view's frames, in display order ([`Self::sort`]), with what each
    /// shows.
    rows: Vec<(FrameId, ListLine)>,
    /// The summary's border box on the mobile menu, hidden on the desktop.
    summary_box: FrameId,
    /// The summary's view, and its page, the summary.
    summary_view: FrameId,
    summary: FrameId,
    /// The page's size as last measured ([`Self::sort`]): its lines' height
    /// at the view's content width.
    summary_page: [Unit; 2],
    /// The list heading's measured height with its ink (0: not measured).
    heading_h: Unit,
    abandon: FrameId,
    /// The confirm: its frame, body and the two buttons.
    confirm: Option<(FrameId, [FrameId; 2])>,
}

impl QuestLogWindow {
    /// Opens the window showing `view`.
    pub fn open(tree: &mut Tree, view: &QuestLogView) -> Self {
        let root = tree.root();
        let mut spec = FrameSpec::new(
            WINDOW_RECT,
            Box::new(Window::new(
                LabelText::client(qtext::TITLE),
                TextSource::Authored(qtext::TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
            super::window_styles::WindowKind::Dialog(0x3b),
            WINDOW_MIN,
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(0x3b), Some("Quest"));
        // `[GmView-Dialog]` `Quest` lock `lt`, preference-window id `0x53`: placed and
        // remembered as a window, re-resolved on a resize.
        tree.anchor_window(
            window,
            super::layout::WindowKey(0x53),
            super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
        );
        let zero = Rect::default();
        // No wrap and no ellipsis: a heading is drawn whole from its left
        // under the window's (unclipped) area, so one wider than its cell runs
        // past it as the client's does.
        let heading = |tree: &mut Tree, code: u32, id: u32| {
            let f = tree.add(
                window,
                FrameSpec::new(
                    zero,
                    Box::new(
                        Label::new(
                            LabelText::client(id),
                            TextSource::Authored(id),
                            HEADING_STYLE,
                            0,
                            LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                        )
                        .with_colour(HEADING),
                    ),
                ),
            );
            tree.set_mouse_enabled(f, false);
            tree.set_identity(f, Some(code), None);
            f
        };
        // The button first: siblings paint in creation order, so a heading
        // wider than its cell draws over the button.
        let abandon = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(Button::new(
                    LabelText::client(qtext::ABANDON),
                    TextSource::Authored(qtext::ABANDON),
                    ButtonSkin::Standard,
                )),
            ),
        );
        let [list_code, summary_code] = HEADING_CODES;
        let headings = [
            heading(tree, list_code, LIST_HEADING),
            heading(tree, summary_code, SUMMARY_HEADING),
        ];
        let list_box = tree.add(window, FrameSpec::new(zero, Box::new(BorderBox)));
        tree.set_mouse_enabled(list_box, false);
        let list = tree.add(window, FrameSpec::new(zero, Box::new(ScrollView::new(0.0))));
        let summary_box = tree.add(window, FrameSpec::new(zero, Box::new(BorderBox)));
        tree.set_mouse_enabled(summary_box, false);
        tree.set_visible(summary_box, false);
        // The summary's view, the summary its page.
        let summary_view = tree.add(window, FrameSpec::new(zero, Box::new(ScrollView::new(0.0))));
        let summary = tree.add(
            summary_view,
            FrameSpec::new(zero, Box::new(QuestSummary::default())),
        );
        tree.set_mouse_enabled(summary, false);
        let mut out = Self {
            window,
            headings,
            list_box,
            list,
            lines: Vec::new(),
            rows: Vec::new(),
            summary_box,
            summary_view,
            summary,
            summary_page: [0.0, 0.0],
            heading_h: 0.0,
            abandon,
            confirm: None,
        };
        out.update(tree, view);
        out.layout(tree);
        out
    }

    /// Re-projects `view`: the list's frames are rebuilt when its lines
    /// changed; the chosen row is re-marked.
    pub fn update(&mut self, tree: &mut Tree, view: &QuestLogView) {
        if self.lines != view.lines {
            self.lines.clone_from(&view.lines);
            for (id, _) in self.rows.drain(..) {
                tree.remove(id);
            }
            for line in &view.lines {
                let control: Box<dyn Control> = match line {
                    ListLine::Heading { key, collapsed, .. } => Box::new(GroupHeader {
                        name: LabelText::Client(TextSlot::new(*key)),
                        open: !collapsed,
                        fixed: false,
                    }),
                    ListLine::Row { name, .. } => Box::new(QuestEntry {
                        name: TextSlot::new(*name),
                        chosen: false,
                    }),
                };
                let id = tree.add(self.list, FrameSpec::new(Rect::default(), control));
                self.rows.push((id, line.clone()));
            }
            self.layout(tree);
        }
        for (id, line) in &self.rows {
            if let ListLine::Row { tag, .. } = line
                && let Some(e) = tree.control_mut::<QuestEntry>(*id)
            {
                e.chosen = view.chosen == Some(*tag);
            }
        }
        let changed = tree
            .control_mut::<QuestSummary>(self.summary)
            .is_some_and(|s| s.set(&view.summary));
        // A new summary starts at its top (every selection has its own
        // page).
        if changed && let Some(v) = tree.control_mut::<ScrollView>(self.summary_view) {
            v.set_pos(0);
        }
        let (shown_btn, enabled) = view.abandon;
        tree.set_visible(self.abandon, shown_btn);
        tree.set_enabled(self.abandon, enabled);
    }

    /// Stacks the view's frames from its top, `width` wide less the scroll
    /// bar's room: a header `HEADER_H` tall (`[UiCtlGroupHeader]` `DefSize
    /// 300,25`, docked top), its rows under it, each [`ROW_H`].
    fn layout_rows(&self, tree: &mut Tree, width: Unit) {
        let row_w = (width - SCROLL_ROOM).max(0.0);
        let mut y = 0.0;
        for (id, line) in &self.rows {
            let h = line_height(line, header_h(tree));
            tree.set_rect(*id, Rect::new(0.0, y, row_w, h));
            y += h;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
    }

    /// The rows' stacked height (the list page's native height).
    fn rows_height(&self, header: Unit) -> Unit {
        self.rows
            .iter()
            .map(|(_, line)| line_height(line, header))
            .sum()
    }

    /// Orders each group's rows as the client's list does: guides first, then
    /// by the string compare of the decoded names; a name that has not landed
    /// sorts as empty until it does. Re-lays the rows out when the order
    /// changed. Called each frame with the resources (the names are resolved
    /// there), it also measures the summary's page ([`Self::fit_summary`]).
    #[allow(
        clippy::indexing_slicing,
        reason = "a, b come from `order`, built over the rows `keyed` has one entry for"
    )]
    pub fn sort(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.fit_summary(tree, res);
        self.fit_heading(tree, res);
        let mut keyed: Vec<(bool, Vec<char>)> = Vec::with_capacity(self.rows.len());
        for (id, line) in &self.rows {
            let guide = matches!(line, ListLine::Row { guide: true, .. });
            let name = tree
                .control_mut::<QuestEntry>(*id)
                .and_then(|e| shown(&e.name, res.strings()).map(|(t, _)| plain_chars(t.rich())))
                .unwrap_or_default();
            keyed.push((guide, name));
        }
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        let mut start = 0;
        while start < order.len() {
            if matches!(self.rows.get(start), Some((_, ListLine::Heading { .. }))) {
                start = start.saturating_add(1);
                continue;
            }
            let end = (start..self.rows.len())
                .find(|&i| matches!(self.rows.get(i), Some((_, ListLine::Heading { .. }))))
                .unwrap_or(self.rows.len());
            if let Some(run) = order.get_mut(start..end) {
                run.sort_by(|&a, &b| {
                    let (ga, na) = &keyed[a];
                    let (gb, nb) = &keyed[b];
                    gb.cmp(ga).then_with(|| na.cmp(nb))
                });
            }
            start = end;
        }
        if order.iter().enumerate().all(|(i, &o)| i == o) {
            return;
        }
        let old = std::mem::take(&mut self.rows);
        let mut slots: Vec<Option<(FrameId, ListLine)>> = old.into_iter().map(Some).collect();
        self.rows = order
            .into_iter()
            .filter_map(|i| slots.get_mut(i).and_then(Option::take))
            .collect();
        self.layout(tree);
    }

    /// The list frame `id` shows, if it is one.
    fn list_frame(&self, id: FrameId) -> Option<ListFrame> {
        self.rows
            .iter()
            .find(|(f, _)| *f == id)
            .map(|(_, line)| match line {
                ListLine::Heading { group, .. } => ListFrame::Heading(group.clone()),
                ListLine::Row { tag, .. } => ListFrame::Row(*tag),
            })
    }

    /// Measures the summary's page for the view's current size: its lines'
    /// height at the view's width, or, when that is taller than the view
    /// (the bar shows), at the width left of the bar; then places it.
    pub fn fit_summary(&mut self, tree: &mut Tree, res: &mut Resources) {
        let Some(view) = tree.rect(self.summary_view) else {
            return;
        };
        let scale = *tree.scale();
        let id = self.summary;
        let Some(page) = tree.control_mut::<QuestSummary>(id) else {
            return;
        };
        let mut width = view.w;
        let mut height = page.content_height(id, width, &scale, res);
        let probe = ScrollView::new(height);
        if probe.shows_bar(view.h) {
            width = probe.content_rect(view).w;
            height = page.content_height(id, width, &scale, res);
        }
        self.summary_page = [width, height];
        self.place_summary(tree);
    }

    /// The list heading's height with its glyphs' ink (a scaled CJK glyph is
    /// taller than the heading style's cell); lays out again when it changed.
    fn fit_heading(&mut self, tree: &mut Tree, res: &mut Resources) {
        use super::measure::{Measure, label_size};
        let scale = *tree.scale();
        let Some(key) = tree
            .control_mut::<Label>(self.headings[0])
            .and_then(|l| l.text_key())
        else {
            return;
        };
        let label = LabelText::Client(super::strings::TextSlot::new(key));
        let Some([_, h]) = label_size(res, &scale, &label, &[], Measure::line(HEADING_STYLE).ink())
        else {
            return;
        };
        if (h - self.heading_h).abs() > 0.01 {
            self.heading_h = h;
            self.layout(tree);
        }
    }

    /// The summary page at the view's top-left, [`Self::fit_summary`]'s
    /// size (at least the view's height), and the view's range over it.
    fn place_summary(&self, tree: &mut Tree) {
        let Some(view) = tree.rect(self.summary_view) else {
            return;
        };
        let [w, h] = self.summary_page;
        // Not measured yet: the view's width.
        let w = if w > 0.0 { w.min(view.w) } else { view.w };
        if let Some(v) = tree.control_mut::<ScrollView>(self.summary_view) {
            v.set_content_height(h);
            v.fit(view);
        }
        tree.set_rect(self.summary, Rect::new(0.0, 0.0, w, h.max(view.h)));
    }

    /// Places the parts for the window's size (module docs).
    pub fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        let line = super::screens::char_select::text_height(HEADING_STYLE, tree.scale());
        if tree.is_mobile() {
            self.layout_mobile(tree, Rect::new(left, top, w, h), line);
            self.place_confirm(tree, left, top, h);
            return;
        }
        tree.set_visible(self.summary_box, false);
        // The list heading docked top (its native height), then 4.
        let mut y = top;
        let heading_h = line.max(self.heading_h);
        tree.set_rect(self.headings[0], Rect::new(left, y, w, heading_h));
        y += heading_h + UNDER_HEADING;
        // The list: 2 in from each side, in the top 40 % of the rest: its
        // native height clamped to the room, at least 80.
        let [bl, bt, br, bb] = BOX_BORDER;
        let share = (top + h - y) * LIST_SHARE;
        let list_h = (self.rows_height(header_h(tree)) + bt + bb)
            .min(share)
            .max(LIST_MIN_H);
        let boxed = Rect::new(
            left + LIST_INSET,
            y,
            (w - 2.0 * LIST_INSET).max(0.0),
            list_h,
        );
        tree.set_rect(self.list_box, boxed);
        let inner = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, inner);
        self.layout_rows(tree, inner.w);
        y += list_h + UNDER_LIST;
        // The row: the abandon button at the right (100 wide) when shown, the
        // summary heading at the left; then 5.
        let native_h = super::widgets::button::native_height(tree.scale());
        let button_h = if tree.visible(self.abandon) {
            native_h
        } else {
            0.0
        };
        let bw = ABANDON_MIN_W.min(w);
        tree.set_rect(self.abandon, Rect::new(left + w - bw, y, bw, native_h));
        tree.set_rect(
            self.headings[1],
            Rect::new(left, y, (w - bw).max(0.0), line),
        );
        y += button_h.max(line) + UNDER_ROW;
        // The summary fills the rest.
        tree.set_rect(
            self.summary_view,
            Rect::new(left, y, w, (top + h - y).max(0.0)),
        );
        self.place_summary(tree);
        self.place_confirm(tree, left, top, h);
    }

    /// The layout on the mobile menu: the list in the left half under its
    /// heading (which keeps at least the abandon row's height + 5), filling
    /// it down to the bottom; the right half, 8 past the list's trimmed edge
    /// and as wide as it, has the row (the abandon button, the summary
    /// heading) under 4, then 5, then the summary in its border box down to
    /// the bottom.
    fn layout_mobile(&self, tree: &mut Tree, area: Rect, line: Unit) {
        let Rect {
            x: left,
            y: top,
            w,
            h,
        } = area;
        let native_h = super::widgets::button::native_height(tree.scale());
        let half = w * MOBILE_LIST_SHARE;
        let head_h = line.max(native_h + MOBILE_HEADING_RESERVE);
        tree.set_rect(self.headings[0], Rect::new(left, top, half, head_h));
        let mut y = top + head_h + UNDER_HEADING;
        let [bl, bt, br, bb] = BOX_BORDER;
        let boxed = Rect::new(
            left + LIST_INSET,
            y,
            (half - 2.0 * LIST_INSET).max(0.0),
            (top + h - y).max(0.0),
        );
        tree.set_rect(self.list_box, boxed);
        let inner = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, inner);
        self.layout_rows(tree, inner.w);
        let x = boxed.x + boxed.w + MOBILE_COLUMN_GAP;
        let rw = (boxed.w - MOBILE_COLUMN_GAP).max(0.0);
        y = top + UNDER_HEADING;
        let button_h = if tree.visible(self.abandon) {
            native_h
        } else {
            0.0
        };
        let bw = ABANDON_MIN_W.min(rw);
        tree.set_rect(self.abandon, Rect::new(x + rw - bw, y, bw, native_h));
        tree.set_rect(self.headings[1], Rect::new(x, y, (rw - bw).max(0.0), line));
        y += button_h.max(line) + UNDER_ROW;
        let view_box = Rect::new(x, y, rw, (top + h - y).max(0.0));
        tree.set_visible(self.summary_box, true);
        tree.set_rect(self.summary_box, view_box);
        tree.set_rect(
            self.summary_view,
            Rect::new(
                view_box.x + bl,
                view_box.y + bt,
                (view_box.w - bl - br).max(0.0),
                (view_box.h - bt - bb).max(0.0),
            ),
        );
        self.place_summary(tree);
    }

    /// The confirm, at the client area's bottom-left (`left`, `top` + `h`).
    fn place_confirm(&self, tree: &mut Tree, left: Unit, top: Unit, h: Unit) {
        if let Some((c, _)) = self.confirm {
            // At the client area's bottom-left, its native size. Not clamped
            // to the window (no frame clips it either), so its buttons stay
            // inside it at every window size.
            let scale = *tree.scale();
            let [cw, ch] = confirm_size(&scale);
            tree.set_rect(c, Rect::new(left, top + h - ch, cw, ch));
            // The message dialog's layout ([`dlg_msg::place`]) in its client.
            let [bl, bt, br, bb] = client_border(0);
            let inner = [(cw - bl - br).max(0.0), (ch - bt - bb).max(0.0)];
            let (body, buttons) = dlg_msg::place(
                inner,
                &CONFIRM_SLOTS,
                super::widgets::button::native_height(&scale),
            );
            let codes = [
                (confirm_code::BODY, Some(body)),
                (
                    confirm_code::CONFIRM,
                    buttons.iter().find(|b| b.0 == 5).map(|b| b.1),
                ),
                (
                    confirm_code::CANCEL,
                    buttons.iter().find(|b| b.0 == 2).map(|b| b.1),
                ),
            ];
            for (code, r) in codes {
                if let (Some(id), Some(r)) = (tree.child(c, code), r) {
                    tree.set_rect(id, r.translate([bl, bt]));
                }
            }
        }
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> QuestLogNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => QuestLogNotify::Closed,
            // A header's toggle, a row's press.
            Notify::Activated(id) if self.list_frame(id).is_some() => match self.list_frame(id) {
                Some(ListFrame::Heading(group)) => QuestLogNotify::Toggle(group),
                Some(ListFrame::Row(tag)) => QuestLogNotify::Chosen(tag),
                None => QuestLogNotify::Consumed,
            },
            Notify::Activated(id) if id == self.abandon => {
                self.open_confirm(tree);
                QuestLogNotify::Consumed
            }
            Notify::Activated(id) if self.confirm.is_some_and(|(_, b)| b.contains(&id)) => {
                let confirm = self.confirm.is_some_and(|(_, [yes, _])| yes == id);
                self.close_confirm(tree);
                if confirm {
                    QuestLogNotify::ConfirmAbandon
                } else {
                    QuestLogNotify::Consumed
                }
            }
            other => QuestLogNotify::Pass(other),
        }
    }

    /// Opens the abandon confirm (what the abandon button's press does).
    pub fn open_confirm(&mut self, tree: &mut Tree) {
        if self.confirm.is_some() {
            return;
        }
        // The caption-less dialog box, inside the window.
        let panel = window_frame::add_dialog(
            tree,
            self.window,
            Rect::default(),
            Box::new(Window::untitled()),
            false,
            (Some(1), None),
        );
        tree.set_layer(panel, 2);
        // Placed by `layout`, not anchored.
        let child = |tree: &mut Tree, code: u32, control: Box<dyn Control>| {
            let id = tree.add(panel, FrameSpec::new(Rect::default(), control));
            tree.set_identity(id, Some(code), None);
            id
        };
        let body = child(
            tree,
            confirm_code::BODY,
            Box::new(Label::new(
                LabelText::client(qtext::CONFIRM),
                TextSource::Authored(qtext::CONFIRM),
                u32::MAX,
                0,
                LayoutFlags(0),
            )),
        );
        tree.set_mouse_enabled(body, false);
        let button = |tree: &mut Tree, code: u32, id: u32, skin: ButtonSkin| {
            let b = Button::new(LabelText::client(id), TextSource::Authored(id), skin)
                .with_min_width(dlg_msg::BUTTON_MIN_W);
            child(tree, code, Box::new(b))
        };
        let [yes, no] = qtext::CONFIRM_BUTTONS;
        let buttons = [
            button(tree, confirm_code::CONFIRM, yes, ButtonSkin::Primary),
            button(tree, confirm_code::CANCEL, no, ButtonSkin::Standard),
        ];
        self.confirm = Some((panel, buttons));
        self.layout(tree);
    }

    /// Closes the confirm (also when its quest is removed).
    pub fn close_confirm(&mut self, tree: &mut Tree) {
        if let Some((panel, _)) = self.confirm.take() {
            tree.remove(panel);
        }
    }

    /// Whether the confirm is open.
    #[must_use]
    pub fn confirming(&self) -> bool {
        self.confirm.is_some()
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use eden_client::eden_text::EdenText;
    use eden_client::ui_strings::StringKey;

    use std::sync::Arc;

    use eden_client::ui_art::{RichText, RunContent, UiGlyph, UiGlyphFace};
    use eden_client::ui_strings::{Landed, UiText};

    use super::{
        HEADING_STYLE, LINE_H, QuestLogView, QuestLogWindow, SUMMARY_HEADING, ScrollView,
        SummaryLine, TRACKER_MIN_W, TRACKER_SIZE, Task, TaskTracker, WINDOW_MIN, join_steps,
        plain_chars,
    };
    use crate::game::overflow::{self, OverflowKind};
    use crate::game::screens::char_select::text_height;
    use crate::game::test_support::insert_ascii_faces_at;
    use crate::game::world_map_info::THUMB_BORDER_ART;
    use crate::game::{DeviceRect, Rect, Tree};

    /// The summary heading (`0x468`) is drawn whole, with no wrap (bottom
    /// aligned) and no ellipsis, under the window's area, which does not clip,
    /// placed at its left with no width bound. So a heading wider than its cell
    /// at the window's minimum is drawn whole, on one line, from the cell's
    /// left, past the window: the census's `Quest label#5 text_window` row is
    /// the client's own. Fixture: a heading wider than the whole window (a
    /// fixture guard asserts it). The button (created first) paints under it.
    /// Fails when the button is created after the headings (the order),
    /// `LayoutFlags::NO_WRAP` is taken off the headings (the ink wraps to
    /// several lines and the census finds a `Text` overflow), or the headings'
    /// `set_identity` is taken out (the path is `label`).
    #[test]
    fn a_heading_wider_than_its_cell_runs_past_the_window_on_one_line() {
        const LONG: &str = "Zusammenfassung der ausgewaehlten Quest und aller ihrer Ziele, \
                            Belohnungen und Auftraggeber";
        let mut res = crate::game::test_support::resources();
        let mut tree = crate::game::test_support::tree([1280, 800]);
        // Every glyph 5 wide (6 with the spacing), 10 tall, every face.
        let glyph = UiGlyph {
            atlas: [0, 0, 5, 10],
            bearing_y: 0,
            advance: 5,
            kern_left: [0; 4],
            kern_width: [5; 4],
            kerned: false,
        };
        let face = Arc::new(UiGlyphFace {
            language: 0,
            size_step: 0,
            face: 0,
            extra_scale: 1.0,
            cell_height: 12,
            letter_spacing: 1,
            space_gap: 3,
            atlas_size: [8, 10],
            coverage: Arc::from(vec![255_u8; 80]),
            glyphs: ('!'..='~').map(|c| (c, glyph)).collect(),
        });
        let step = tree.scale().text_step();
        for f in 0..8 {
            res.insert_face(0, step, f, Arc::clone(&face));
        }
        let view = QuestLogView {
            lines: Vec::new(),
            chosen: None,
            summary: Vec::new(),
            abandon: (true, true),
        };
        let w = QuestLogWindow::open(&mut tree, &view);
        // The census's narrow size: the window at its minimum width.
        let r = tree.rect(w.window).expect("the window");
        tree.set_rect(
            w.window,
            Rect {
                w: WINDOW_MIN[0],
                ..r
            },
        );
        w.layout(&mut tree);
        let heading = w.headings[1];
        assert_eq!(overflow::frame_path(&tree, w.window, heading), "label#5");
        // The first paint asks for the strings; then the heading lands.
        let _ = tree.paint_text_inks(&mut res);
        let epoch = res.strings().epoch();
        res.strings().land(Landed {
            key: StringKey::Id(SUMMARY_HEADING),
            epoch,
            result: Ok(Arc::new(UiText::from_rich(RichText::plain(LONG)))),
        });
        let inks = tree.paint_text_inks(&mut res);
        let ink = *inks
            .iter()
            .find(|i| i.frame == heading)
            .expect("the heading drew");
        let scale = *tree.scale();
        let cell = scale.to_device(tree.abs_rect(heading).expect("placed"));
        let window = scale.to_device(tree.abs_rect(w.window).expect("placed"));
        let line = scale
            .to_device(Rect::new(0.0, 0.0, 0.0, text_height(HEADING_STYLE, &scale)))
            .h;
        assert!(ink.visible.w > window.w, "fixture: {ink:?} vs {window:?}");
        assert!(!ink.wraps, "no wrap (style 0x80000)");
        assert!(
            ink.visible.h <= line + overflow::SLACK_PX,
            "one line: {ink:?}"
        );
        assert!(
            (ink.visible.x - cell.x).abs() <= overflow::SLACK_PX,
            "from the cell's left: {ink:?} vs {cell:?}"
        );
        assert!(
            ink.visible.x + ink.visible.w > window.x + window.w,
            "whole, past the window: {ink:?} vs {window:?}"
        );
        let found: Vec<_> = overflow::census(&mut tree, &inks)
            .iter()
            .map(|o| (o.frame, o.kind))
            .collect();
        assert_eq!(found, vec![(heading, OverflowKind::TextWindow)]);
        // Siblings paint in creation order and the button is created before
        // the heading: the heading draws over it.
        let at = |f| tree.children(w.window).iter().position(|&c| c == f);
        assert!(at(w.abandon) < at(heading), "the heading over the button");
    }

    /// The summary is a view's page, as tall as its lines, the
    /// view clips it and its range covers it, so nothing shows past the window
    /// and every line can be scrolled to; a new summary starts at the top.
    /// Fails when the summary is placed in the window at the pane's height (no
    /// view), or the range is left unset.
    #[test]
    fn a_long_summary_scrolls_inside_the_window() {
        /// More lines than the default pane holds.
        const LINES: usize = 40;
        let mut res = crate::game::test_support::resources();
        let mut tree = crate::game::test_support::tree([1280, 800]);
        // An Eden string resolves at once: each line is at least `LINE_H`.
        let line = SummaryLine {
            key: StringKey::Eden {
                text: EdenText::ArmoryDyeSlotTip,
                num: Some(2),
            },
            done: false,
            steps: false,
            cream: false,
            gap_before: false,
            goal: None,
        };
        let view = QuestLogView {
            lines: Vec::new(),
            chosen: None,
            summary: vec![line; LINES],
            abandon: (false, false),
        };
        let mut w = QuestLogWindow::open(&mut tree, &view);
        w.sort(&mut tree, &mut res);
        let total = LINE_H * f32::from(u8::try_from(LINES).expect("a small count"));
        let page = tree.rect(w.summary).expect("the page");
        assert!(page.h >= total, "the page holds every line: {page:?}");
        assert!(tree.clips_children(w.summary_view), "under a view");
        let v = tree
            .control_mut::<ScrollView>(w.summary_view)
            .expect("the view");
        assert!(v.content_height() >= total, "{}", v.content_height());
        v.set_pos(i32::MAX);
        assert_eq!(overflow::census(&mut tree, &[]), Vec::new());
        // Another quest's summary: back at the top.
        let other = QuestLogView {
            summary: vec![
                SummaryLine {
                    gap_before: true,
                    ..line
                };
                LINES
            ],
            ..view
        };
        w.update(&mut tree, &other);
        let v = tree
            .control_mut::<ScrollView>(w.summary_view)
            .expect("the view");
        assert_eq!(v.pos(), 0);
    }

    /// A quest's name, description, reward and objectives are coded strings
    /// whose own runs (a numeric parameter's digits, `Origin::Coded`) are
    /// slots, so every text request here takes the shown text's slot values;
    /// none passes an empty slot list. Fails when the summary's lines get
    /// `slots: &[]`.
    #[test]
    fn every_quest_text_fills_its_coded_slots() {
        let source = include_str!("quest_log.rs");
        let code = source.split("#[cfg(test)]").next().expect("the code half");
        assert!(!code.contains(concat!("slots: ", "&[]")));
        assert_eq!(code.matches("t.slots()").count(), 2);
    }

    /// A tree and its resources with glyphs.
    fn glyphs() -> (Tree, crate::game::Resources) {
        let mut res = crate::game::test_support::resources();
        let tree = crate::game::test_support::tree([1280, 800]);
        insert_ascii_faces_at(&mut res, tree.scale().text_step(), 12);
        (tree, res)
    }

    fn land(res: &mut crate::game::Resources, id: u32, text: RichText) {
        crate::game::test_support::land(res.strings(), StringKey::Id(id), text);
    }

    /// A saved place without a size leaves the tracker at its own; a customize
    /// handle sizes it, and its text wraps at the new width.
    ///
    /// Fails with a fixed size query, or with none (a row without a height
    /// leaves nothing to grab).
    #[test]
    fn the_tracker_takes_the_size_it_is_dragged_to() {
        use crate::game::layout::{LayoutFile, hud, to_placement};
        use crate::game::place::{PlaceHandles, PlaceTarget};
        let (mut tree, _) = glyphs();
        let w = TaskTracker::open(&mut tree);
        let saved = Rect::new(10.0, 150.0, 0.0, 0.0);
        let mut file = LayoutFile::default();
        let row = to_placement(saved, tree.scale().screen, false);
        file.rows.insert(hud::TASK_TRACKER, row);
        tree.apply_placements(&file);
        let placed = tree.rect(w.window).expect("placed");
        assert_eq!([placed.x, placed.y], [saved.x, saved.y]);
        assert_eq!([placed.w, placed.h], TRACKER_SIZE);
        let target = PlaceTarget {
            frame: w.window,
            title: None,
            force_edge: false,
        };
        let root = tree.root();
        let mut handles = PlaceHandles::open(&mut tree, &[target]);
        let handle = *tree.children(root).last().expect("the handle");
        assert_eq!(tree.rect(handle), Some(placed), "a box to grab");
        tree.set_rect(handle, Rect::new(60.0, 300.0, 400.0, 90.0));
        handles.sync(&mut tree);
        let moved = tree.rect(w.window).expect("placed");
        assert_eq!(moved, Rect::new(60.0, 300.0, 400.0, 90.0));
        tree.set_rect(handle, Rect::new(60.0, 300.0, 20.0, 10.0));
        handles.sync(&mut tree);
        let least = tree.rect(w.window).expect("placed");
        assert_eq!([least.w, least.h], [TRACKER_MIN_W, TRACKER_SIZE[1]]);
    }

    /// The tracker at `x` with a text of one line or of many: the text's ink
    /// and the frame, device pixels.
    fn tracker_ink(x: f32, mobile: bool, long: bool) -> (DeviceRect, DeviceRect) {
        sized_tracker_ink(Rect::new(x, 300.0, 275.0, 32.0), mobile, long)
    }

    /// [`tracker_ink`] with the tracker at `at`.
    fn sized_tracker_ink(at: Rect, mobile: bool, long: bool) -> (DeviceRect, DeviceRect) {
        let (mut tree, mut res) = glyphs();
        if mobile {
            tree.set_mobile_places(&[]);
        }
        let w = TaskTracker::open(&mut tree);
        tree.set_rect(w.window, at);
        let task = Task {
            text: StringKey::Id(7),
            status: None,
            pictures: [0; 2],
        };
        w.update(&mut tree, Some(task));
        let _ = tree.paint_text_inks(&mut res);
        let mut words = RichText::plain("goal");
        for run in &mut words.runs {
            let all = "goal ".repeat(if long { 60 } else { 1 });
            run.content = RunContent::Text(all.chars().collect());
        }
        land(&mut res, 7, words);
        let inks = tree.paint_text_inks(&mut res);
        let ink = inks.iter().find(|i| i.frame == w.window).expect("drew");
        let frame = tree
            .scale()
            .to_device(tree.abs_rect(w.window).expect("placed"));
        (ink.visible, frame)
    }

    /// The text starts 42 in on the left half of the screen, where the
    /// picture is left of it, and at the frame's left on the right half. A
    /// short text starts at the frame's top, a long one ends at its bottom
    /// and grows up; on the mobile interface it grows down.
    /// Fails when the side is fixed, the label is at 0, or `down` is always or
    /// never set.
    #[test]
    fn the_trackers_text_leaves_the_picture_its_side_and_grows_up() {
        let near = |a: f32, b: f32| (a - b).abs() <= 3.0;
        let (left, frame) = tracker_ink(10.0, false, false);
        let k = frame.w / 275.0;
        assert!(near(left.x, frame.x + 42.0 * k), "{left:?} {frame:?}");
        assert!(near(left.y, frame.y), "{left:?} {frame:?}");
        let (right, frame) = tracker_ink(700.0, false, false);
        assert!(near(right.x, frame.x), "{right:?} {frame:?}");
        let (long, frame) = tracker_ink(10.0, false, true);
        assert!(long.h > 2.0 * frame.h, "fixture: {long:?}");
        assert!(long.w <= 243.0 * k + 1.0, "wraps at 243: {long:?}");
        assert!(long.y < frame.y - frame.h, "{long:?} {frame:?}");
        assert!(long.y + long.h <= frame.y + frame.h + 1.0, "{long:?}");
        let wide = Rect::new(10.0, 300.0, 475.0, 300.0);
        let (ink, frame) = sized_tracker_ink(wide, false, true);
        assert!(ink.w > long.w + 100.0 * k, "wraps at its width: {ink:?}");
        assert!(ink.h < long.h && near(ink.y, frame.y), "{ink:?} {frame:?}");
        let (down, frame) = tracker_ink(10.0, true, true);
        assert!(near(down.y, frame.y), "{down:?} {frame:?}");
    }

    /// The steps behind the name: the open ones, three at most, a space
    /// between two; none leaves the name alone, and so the first picture.
    /// Fails when a done step is taken, four are taken, or there is no space.
    #[test]
    fn the_open_steps_follow_the_name_in_one_paragraph() {
        let step = |t: &'static str, done| (RichText::plain(t), done);
        let mut text = RichText::plain("Name: ");
        assert!(!join_steps(&mut text, vec![step("done", true)]));
        assert_eq!(text, RichText::plain("Name: "));
        let steps = ["a", "b", "c", "d"].map(|t| step(t, false));
        let steps = [vec![step("done", true)], steps.to_vec()].concat();
        assert!(join_steps(&mut text, steps));
        let all: String = plain_chars(&text).into_iter().collect();
        assert_eq!(all, "Name: a b c");
        assert!(
            text.runs
                .iter()
                .all(|r| r.break_before == eden_client::ui_art::Break::None)
        );
    }

    /// The picture: the first file while no open step is there, the second
    /// with one, and none for 0 or without a text. Fails when the files are
    /// swapped, 0 is drawn, or the picture is drawn before the text landed.
    #[test]
    fn the_trackers_picture_follows_the_text() {
        let (mut tree, mut res) = glyphs();
        let w = TaskTracker::open(&mut tree);
        let mut task = Task {
            text: StringKey::Id(7),
            status: Some(StringKey::Id(8)),
            pictures: [101, 102],
        };
        let asked = |tree: &mut Tree, res: &mut crate::game::Resources| {
            let _ = tree.paint_text_inks(res);
            [101, 102, THUMB_BORDER_ART].map(|file| res.image_registered(file))
        };
        w.update(&mut tree, Some(task));
        assert_eq!(asked(&mut tree, &mut res), [false; 3], "no text yet");
        land(&mut res, 7, RichText::plain("Name: "));
        assert_eq!(asked(&mut tree, &mut res), [true, false, true]);
        land(&mut res, 8, RichText::plain("{sc}done{s}open"));
        assert_eq!(asked(&mut tree, &mut res), [true; 3]);
        // A picture of file 0: no frame either.
        let (mut tree, mut res) = glyphs();
        let w = TaskTracker::open(&mut tree);
        task.pictures = [0; 2];
        w.update(&mut tree, Some(task));
        let _ = tree.paint_text_inks(&mut res);
        land(&mut res, 7, RichText::plain("Name: "));
        assert_eq!(asked(&mut tree, &mut res), [false; 3]);
    }

    /// On the mobile menu the list fills the left half down to the bottom
    /// and the summary stands in its border box in the right half, beside
    /// it; on the desktop the box is hidden and the summary is under the
    /// list.
    #[test]
    fn the_mobile_menu_puts_the_summary_beside_the_list() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let view = QuestLogView {
            lines: Vec::new(),
            chosen: None,
            summary: Vec::new(),
            abandon: (false, false),
        };
        let w = QuestLogWindow::open(&mut tree, &view);
        assert!(!tree.visible(w.summary_box), "no box on the desktop");
        let rect = |tree: &Tree, id| tree.rect(id).expect("placed");
        let (list, summary) = (rect(&tree, w.list_box), rect(&tree, w.summary_view));
        assert!(summary.y > list.y + list.h - 0.5, "desktop: under the list");
        tree.set_mobile_places(&[]);
        tree.set_rect(w.window, Rect::new(0.0, 0.0, 1000.0, 600.0));
        w.layout(&mut tree);
        let (list, boxed) = (rect(&tree, w.list_box), rect(&tree, w.summary_box));
        assert!(tree.visible(w.summary_box));
        assert!(boxed.x > list.x + list.w, "mobile: beside the list");
        assert!(
            (list.w - boxed.w - super::MOBILE_COLUMN_GAP).abs() < 0.5,
            "as wide, less 8"
        );
        let window = rect(&tree, w.window);
        let [_, top, _, bottom] = tree.content_inset(w.window);
        let floor = window.h - bottom;
        assert!((list.y + list.h - floor).abs() < 0.5, "the list fills down");
        assert!(
            (boxed.y + boxed.h - floor).abs() < 0.5,
            "the box fills down"
        );
        assert!(list.y > top, "below the top border");
    }
}
