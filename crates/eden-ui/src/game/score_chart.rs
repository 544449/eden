//! The Score Chart (`O`): the teams' score
//! history drawn as a graph over time, one line per team, with a drop list
//! choosing the score.
//!
//! | Here | Client |
//! |---|---|
//! | [`ScoreChartWindow`] | the Score Chart window: title **`0x47f`**, toggled by action **`0xbd`** (`O`); `[GmView-Dialog] ScoreChart = 0,64 0x0 lt`, min `230x154` |
//! | the frame | the drop list `ScoreDroplist` (items `0xd1e8` → score 2, `0xcfeb` → 0, `0xcfec` → 1, the one of the session's last score chosen), the graph `History` and a horizontal scroll bar |
//! | [`ScoreChartWindow::notify`] | a drop list choice changes the graph's score |
//! | [`ScoreHistory`] | a `0xc0000000` backdrop; dashed grey lines (dash 4, gap 4) at a quarter, half and three quarters of `H − 12` above 12; an axis line with a tick every 32; time labels every 32 units, `x · 30 / 32` s as `%02u:%02u` (`%u:%02u:%02u` from an hour), colour `0xffffeab8`, at the bottom; per team a line 3 wide in its colour at alpha `0xc0`, 32/15 units a sample, `v / 255 · (H − 12) + 12` above the bottom |
//! | the scroll | range `2 · count − ⌊W⌋` (0 below); a position at the end follows the newest sample; the position is even |
//!
//! Where Eden differs:
//! - the horizontal scroll bar is not built (Eden has none yet): the
//!   graph always follows the newest slice, at `r + 32` (assumed: the bar's
//!   page of 1, so `r + 64` clamps there);
//! - the labels draw in the default text face scaled to 7 units, not the
//!   chart's own 7-unit font (glyphs `(`–`>` of file `0x0101b699`);
//! - the grid's dashes are 1 unit tall (assumed: the client's quads are flat in
//!   y);
//! - a series' joins are mitred by the two segments' normals (the client
//!   intersects the offset edges, clamped).

use egui::epaint::{Color32, Mesh, Vertex};

use eden_client::ui_art::RichText;
use eden_client::ui_forms::UiForms;

use super::forms::plain::PlainForms;
use super::guild_window::parts::{Composite, form_rect};
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::drop_list::{self, DropList};
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect, Resources,
    TextSource, Tree, Unit, WHITE,
};

/// The title (`0x47f`, also the Start menu item's).
pub const TITLE: u32 = 0x47f;
/// The bound action that toggles it (`O`).
pub const TOGGLE_ACTION: u16 = 0xbd;
/// The window's frame code.
pub const CHILD_CODE: u32 = 0x3d;
/// The form key.
pub const FRAME_NAME: &str = "ScoreChart";
/// Style `0x159`: caption, close box, resizable.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// `[GmView-Dialog] ScoreChart = 0,64 0x0 lt` at 1024 × 768; a zero size is
/// the frame's own ([`DEF_SIZE`]).
const DEFAULT_POS: [Unit; 2] = [0.0, 64.0];
/// `[ScoreChart]` `DefSize 512,292`: the client size (assumed: used for the
/// window's zero size).
pub const DEF_SIZE: [Unit; 2] = [512.0, 292.0];
/// The minimum size.
pub const MIN_SIZE: [Unit; 2] = [230.0, 154.0];
/// The preference-window id.
const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x55);
/// The drop list's items and their scores (score team id), in order.
pub const SCORES: [(u32, u32); 3] = [(0xd1e8, 2), (0xcfeb, 0), (0xcfec, 1)];

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[ScoreChart] 480 300
30 . ScoreDroplist:180
*  History
16",
);

/// The drop list's item for score `score`; item 0 for an unknown one.
#[must_use]
pub fn item_of(score: u32) -> usize {
    SCORES.iter().position(|&(_, s)| s == score).unwrap_or(0)
}

/// One team's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Series {
    /// The team's colour, `0xAARRGGBB` (the chart sets alpha `0xc0`).
    pub colour: u32,
    /// The score of every sample.
    pub values: Vec<u32>,
}

/// What the graph shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScoreView {
    /// The teams, in the team enumeration order.
    pub series: Vec<Series>,
    /// The slice count.
    pub slices: u32,
}

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreChartNotify {
    /// Not this window's.
    Pass(Notify),
    /// Taken, nothing for the host.
    Consumed,
    /// The close box.
    Closed,
    /// The drop list chose a score.
    Score(u32),
}

/// The backdrop (`0xc0000000`).
const BACKDROP: [u8; 4] = [0, 0, 0, 0xc0];
/// The values' floor above the frame's bottom (`v / 255 · (H − 12) + 12`).
const FLOOR: Unit = 12.0;
/// A value's full scale.
const FULL: f32 = 255.0;
/// A slice's x step (`2.1333334` = 32 / 15).
const SLICE_STEP: Unit = 32.0 / 15.0;
/// The scroll units of one slice.
const SCROLL_PER_SLICE: u32 = 2;
/// A line's half width.
const HALF_WIDTH: Unit = 1.5;
/// The series' alpha.
const SERIES_ALPHA: u8 = 0xc0;
/// The label and grid period, units.
const PERIOD: u32 = 32;
/// A period's seconds.
const PERIOD_SECONDS: u32 = 30;
/// The stipple's period and dash, units.
const DASH_PERIOD: Unit = 8.0;
const DASH: Unit = 4.0;
/// The stipple's grey (`0xff808080`).
const GRID: [u8; 4] = [0x80, 0x80, 0x80, 0xff];
/// The axis band: its line and its ticks, y up.
const AXIS_LINE: [Unit; 2] = [9.86, 11.0];
const AXIS_TICK: [Unit; 2] = [7.57, 15.0];
/// The axis texture's white.
const AXIS: [u8; 4] = [0xff; 4];
/// The labels' height.
const LABEL_SIZE: Unit = 7.0;
/// The labels' colour (`0xffffeab8`).
const LABEL: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// An hour, seconds.
const HOUR: u32 = 3600;
/// The follow position past the range (assumed: the bar's page 1).
const FOLLOW_SLACK: u32 = 32;

/// The scroll range `2 · count − ⌊W⌋`, 0 below.
#[must_use]
pub fn scroll_range(slices: u32, width: Unit) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the float-to-unsigned floor of a frame width"
    )]
    let w = width.max(0.0).floor() as u32;
    slices.saturating_mul(SCROLL_PER_SLICE).saturating_sub(w)
}

/// The following position for range `r` (always even).
#[must_use]
pub fn follow_scroll(range: u32) -> u32 {
    if range == 0 {
        0
    } else {
        range.saturating_add(FOLLOW_SLACK) & !1
    }
}

/// The label's text for `seconds`.
#[must_use]
pub fn label(seconds: u32) -> String {
    if seconds < HOUR {
        format!("{:02}:{:02}", seconds.div_euclid(60), seconds % 60)
    } else {
        format!(
            "{}:{:02}:{:02}",
            seconds.div_euclid(HOUR),
            seconds.div_euclid(60) % 60,
            seconds % 60
        )
    }
}

/// `0xAARRGGBB` → straight RGBA with alpha `a`.
const fn rgba(argb: u32, a: u8) -> [u8; 4] {
    let [_, r, g, b] = argb.to_be_bytes();
    [r, g, b, a]
}

/// The graph.
#[derive(Debug, Default)]
pub struct ScoreHistory {
    view: ScoreView,
}

impl ScoreHistory {
    /// A model point (y up from the frame's bottom, x in the scrolled
    /// view) as a frame-local device point.
    fn point(view: &FrameView<'_>, scroll: Unit, [x, y]: [Unit; 2]) -> egui::Pos2 {
        let r = view.rect;
        let k = view.scale.px_per_unit;
        egui::pos2((r.x + x - scroll) * k, (r.y + r.h - y) * k)
    }

    /// A solid model rect `[x0, x1] × [y0, y1]` (y up).
    #[allow(clippy::too_many_arguments, reason = "one rect's corners")]
    fn bar(
        out: &mut DrawList,
        view: &FrameView<'_>,
        scroll: Unit,
        x: [Unit; 2],
        y: [Unit; 2],
        colour: [u8; 4],
    ) {
        let r = view.rect;
        let rect = Rect::new(
            r.x + x[0] - scroll,
            r.y + r.h - y[1],
            x[1] - x[0],
            y[1] - y[0],
        );
        super::skin::solid(out, rect, view.scale, colour);
    }

    /// The time labels: one each period from the period boundary at or before
    /// the scroll position to past the right edge, at the frame's bottom,
    /// [`LABEL_SIZE`] tall (the default face drawn at that height).
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "scroll units far below 2^24; a frame width"
    )]
    fn labels(out: &mut DrawList, res: &mut Resources, view: &FrameView<'_>, scroll_u: u32) {
        let r = view.rect;
        let line = super::screens::char_select::text_height(text::DEFAULT_STYLE, view.scale);
        let mut scale = *view.scale;
        if line > 0.0 {
            scale.font_unit *= LABEL_SIZE / line;
        }
        let mut x = scroll_u & !(PERIOD - 1);
        let end = scroll_u
            .saturating_add(r.w.max(0.0) as u32)
            .saturating_add(PERIOD);
        while x < end {
            let rich =
                RichText::from_text(&label(x.div_euclid(PERIOD).saturating_mul(PERIOD_SECONDS)));
            let req = TextRequest {
                text: &rich,
                // The first period can start left of the view.
                rect: Rect::new(r.x + x as Unit - scroll_u as Unit, r.y, r.w, r.h),
                style: text::DEFAULT_STYLE,
                extra_effects: 0,
                colour: Some(LABEL),
                flags: LayoutFlags(LayoutFlags::BOTTOM | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &[],
                frame: view.id,
                generation: 0,
            };
            let _ = text::text(out, res, &req, &scale);
            x = x.saturating_add(PERIOD);
        }
    }

    /// One team's line through `points` (model units), 3 wide, mitred.
    fn line(
        out: &mut DrawList,
        view: &FrameView<'_>,
        scroll: Unit,
        points: &[[Unit; 2]],
        colour: [u8; 4],
    ) {
        if points.len() < 2 {
            return;
        }
        let [red, green, blue, alpha] = colour;
        let colour = Color32::from_rgba_premultiplied(red, green, blue, alpha);
        let normal = |p: [Unit; 2], q: [Unit; 2]| {
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let len = dx.hypot(dy).max(f32::EPSILON);
            [-dy / len, dx / len]
        };
        let mut mesh = Mesh::with_texture(WHITE.texture_id());
        for (i, &p) in points.iter().enumerate() {
            let before = i.checked_sub(1).and_then(|j| points.get(j));
            let after = i.checked_add(1).and_then(|j| points.get(j));
            let n = match (before, after) {
                (Some(&prev), Some(&next)) => {
                    let (n1, n2) = (normal(prev, p), normal(p, next));
                    let m = [n1[0] + n2[0], n1[1] + n2[1]];
                    let len = m[0].hypot(m[1]);
                    // A reversal keeps the first normal; the miter is capped
                    // at twice the half width.
                    if len < f32::EPSILON {
                        n1
                    } else {
                        let m = [m[0] / len, m[1] / len];
                        let k = (1.0 / (m[0] * n1[0] + m[1] * n1[1]).max(0.5)).min(2.0);
                        [m[0] * k, m[1] * k]
                    }
                }
                (None, Some(&next)) => normal(p, next),
                (Some(&prev), None) => normal(prev, p),
                (None, None) => return,
            };
            let side = |s: Unit| [p[0] + n[0] * HALF_WIDTH * s, p[1] + n[1] * HALF_WIDTH * s];
            for s in [1.0, -1.0] {
                mesh.vertices.push(Vertex {
                    pos: Self::point(view, scroll, side(s)),
                    uv: egui::pos2(0.5, 0.5),
                    color: colour,
                });
            }
            if i > 0 {
                let base = u32::try_from(i.saturating_mul(2)).unwrap_or(u32::MAX);
                mesh.add_triangle(base.saturating_sub(2), base.saturating_sub(1), base);
                mesh.add_triangle(base.saturating_sub(1), base.saturating_add(1), base);
            }
        }
        out.push_mesh(mesh, Blend::Alpha);
    }
}

impl Control for ScoreHistory {
    fn kind(&self) -> &'static str {
        "score_history"
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::many_single_char_names,
        reason = "slice indices and scroll units far below 2^24; r/w/h/s/v are the rect and series"
    )]
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let (w, h) = (r.w, r.h);
        let scroll_u = follow_scroll(scroll_range(self.view.slices, w));
        let scroll = scroll_u as Unit;
        let grid = (scroll_u & !(PERIOD - 1)) as Unit;
        // Everything clips to the frame.
        let clip = view.scale.to_device(r.intersect(view.clip));
        out.with_clip(clip, |out| {
            super::skin::solid(out, r, view.scale, BACKDROP);
            // The grid starts at a period boundary: dashes and ticks from it.
            let span = w + PERIOD as Unit;
            for k in 1..=3 {
                let y = (h - FLOOR) * k as Unit * 0.25 + FLOOR;
                let mut x = 0.0;
                while x < span {
                    Self::bar(
                        out,
                        view,
                        scroll,
                        [grid + x, grid + x + DASH],
                        [y - 0.5, y + 0.5],
                        GRID,
                    );
                    x += DASH_PERIOD;
                }
            }
            Self::bar(out, view, scroll, [grid, grid + span], AXIS_LINE, AXIS);
            let mut x = 0.0;
            while x < span {
                Self::bar(
                    out,
                    view,
                    scroll,
                    [grid + x, grid + x + 1.0],
                    AXIS_TICK,
                    AXIS,
                );
                x += PERIOD as Unit;
            }
            for s in &self.view.series {
                let start =
                    usize::try_from(scroll_u.div_euclid(SCROLL_PER_SLICE)).unwrap_or(usize::MAX);
                let points: Vec<[Unit; 2]> = s
                    .values
                    .iter()
                    .enumerate()
                    .skip(start)
                    .map(|(i, &v)| {
                        [
                            scroll + i.saturating_sub(start) as Unit * SLICE_STEP,
                            v as f32 / FULL * (h - FLOOR) + FLOOR,
                        ]
                    })
                    .take_while(|p| p[0] <= scroll + w + SLICE_STEP)
                    .collect();
                Self::line(out, view, scroll, &points, rgba(s.colour, SERIES_ALPHA));
            }
            Self::labels(out, res, view, scroll_u);
        });
    }
}

/// The open window.
#[derive(Debug)]
pub struct ScoreChartWindow {
    /// The window.
    pub window: FrameId,
    body: FrameId,
    droplist: FrameId,
    history: FrameId,
}

impl ScoreChartWindow {
    /// Opens it on score `score` (the session's last).
    pub fn open(tree: &mut Tree, score: u32) -> Self {
        let root = tree.root();
        let screen = tree.scale().screen;
        let [l, t, r, b] = client_border(WINDOW_STYLE);
        let size = [
            (DEF_SIZE[0] + l + r).min(screen[0]),
            (DEF_SIZE[1] + t + b).min(screen[1]),
        ];
        let rect = super::layout::dialog_default(
            Rect::new(DEFAULT_POS[0], DEFAULT_POS[1], 0.0, 0.0),
            super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
            super::layout::DIALOG_DESIGN,
            screen,
            size,
        );
        let mut spec = FrameSpec::new(
            Rect::new(rect.x, rect.y, size[0], size[1]),
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, t),
            super::window_styles::WindowKind::Dialog(0x3d),
            MIN_SIZE,
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(CHILD_CODE), Some(FRAME_NAME));
        tree.anchor_window(window, PREF_WINDOW, 0);
        let body = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(Composite::default())),
        );
        let items: Vec<LabelText> = SCORES
            .iter()
            .map(|&(id, _)| LabelText::client(id))
            .collect();
        let droplist = tree.add(
            body,
            FrameSpec::new(
                Rect::default(),
                Box::new(DropList::new(items, TextSource::None, item_of(score))),
            ),
        );
        tree.set_identity(droplist, Some(1), Some("ScoreDroplist"));
        let history = tree.add(
            body,
            FrameSpec::new(Rect::default(), Box::new(ScoreHistory::default())),
        );
        tree.set_identity(history, Some(0), Some("History"));
        tree.set_mouse_enabled(history, false);
        let out = Self {
            window,
            body,
            droplist,
            history,
        };
        out.layout(tree, None);
        tree.raise_top_level(window);
        out
    }

    /// The toggle's key name after the caption.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// The graph's data.
    pub fn set_view(&self, tree: &mut Tree, view: ScoreView) {
        if let Some(h) = tree.control_mut::<ScoreHistory>(self.history) {
            h.view = view;
        }
    }

    /// Places the children by the form for the window's current size.
    pub fn layout(&self, tree: &mut Tree, given: Option<&UiForms>) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [l, t, r, b] = tree.content_inset(self.window);
        let size = [(frame.w - l - r).max(0.0), (frame.h - t - b).max(0.0)];
        tree.set_rect(self.body, Rect::new(l, t, size[0], size[1]));
        let screen = tree.scale().screen;
        let root = [screen[0], screen[1]];
        let forms = PLAIN.or(given, FRAME_NAME);
        let place = |ctl: &'static str| form_rect(forms, FRAME_NAME, ctl, size, [0.0, 0.0], root);
        if let Some(rect) = place("ScoreDroplist") {
            tree.set_rect(self.droplist, rect);
        }
        if let Some(rect) = place("History") {
            tree.set_rect(self.history, rect);
        }
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> ScoreChartNotify {
        if let Notify::CloseClicked(id) = n
            && id == self.window
        {
            return ScoreChartNotify::Closed;
        }
        // `Selected` is the drop list's keyboard pick.
        let (Notify::Activated(id) | Notify::Selected { id, .. }) = n else {
            return ScoreChartNotify::Pass(n);
        };
        let owns = id == self.droplist
            || tree
                .control_mut::<drop_list::DropListPopup>(id)
                .is_some_and(|p| p.owner() == self.droplist);
        if !owns {
            return ScoreChartNotify::Pass(n);
        }
        match drop_list::route(tree, n) {
            Some(Notify::Activated(owner)) if owner == self.droplist => tree
                .control_mut::<DropList>(self.droplist)
                .and_then(|d| SCORES.get(d.selected()))
                .map_or(ScoreChartNotify::Consumed, |&(_, s)| {
                    ScoreChartNotify::Score(s)
                }),
            _ => ScoreChartNotify::Consumed,
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The label: minutes and seconds under an hour, then hours.
    #[test]
    fn labels_are_the_clients() {
        assert_eq!(label(0), "00:00");
        assert_eq!(label(90), "01:30");
        assert_eq!(label(3_661), "1:01:01");
    }

    /// The range is `2 · count − ⌊W⌋`, 0 below; the follow position is
    /// past it by the bar's slack, even.
    #[test]
    fn the_scroll_follows_the_newest_slice() {
        assert_eq!(scroll_range(100, 512.0), 0);
        assert_eq!(follow_scroll(0), 0);
        assert_eq!(scroll_range(300, 512.7), 88);
        assert_eq!(follow_scroll(89), 120);
    }

    /// A key moving the drop list's value picks that score, as a press on
    /// its row does. Fails if only `Activated` is taken: the list shows the
    /// new item and the chart keeps the old score.
    #[test]
    fn a_keyboard_pick_chooses_the_score() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut w = ScoreChartWindow::open(&mut tree, SCORES[0].1);
        if let Some(d) = tree.control_mut::<DropList>(w.droplist) {
            d.set_selected(2);
        }
        let picked = w.notify(
            &mut tree,
            Notify::Selected {
                id: w.droplist,
                index: 2,
            },
        );
        assert_eq!(picked, ScoreChartNotify::Score(SCORES[2].1));
    }

    /// The drop list's item for each score.
    #[test]
    fn the_last_score_chooses_its_item() {
        assert_eq!(item_of(2), 0);
        assert_eq!(item_of(0), 1);
        assert_eq!(item_of(1), 2);
    }
}
