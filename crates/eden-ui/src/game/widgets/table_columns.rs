//! (**OURS**; the tables' columns grow with the text
//! and scroll sideways): the column
//! state the Daily Quests table shares with the windows built on it
//! (`crate::game::daily_quests`: Completion, Audio; Materials keeps its fixed
//! columns). The header, the rows and the side bar hold one [`Shared`].
//!
//! | Here | GWToolbox / `ImGui` |
//! |---|---|
//! | A column's width: the larger of its given width and its widest text ([`Columns::width`]) | `DailyQuests::Draw`'s fixed `*_width * FontScale()` (`DailyQuestsWindow.cpp`); grown to the text |
//! | A drag on a header column's right edge sizes it; a double click there gives it back its own width | `ImGuiTableFlags_Resizable` (the Drop Tracker's tables, `DropTrackerWindow.cpp` 205); a border double click auto-fits (`ImGui`'s `TableUpdateBorders`) |
//! | The dragged widths saved in the layout file (`Tree::set_column_width`) | `imgui.ini`'s `[Table]` rows (`ImGui`'s table settings) |
//! | Every other row's band ([`ROW_BAND`]) | `ImGuiTableFlags_RowBg`: `ImGuiCol_TableRowBgAlt`, `ImGui`'s dark default `(1, 1, 1, 0.06)` (`ToolboxTheme.cpp` does not set it) |
//! | The side bar ([`SideBar`]) while the columns are wider than the rows' view | `ImGuiTableFlags_ScrollX` |
//!
//! Which columns show is GWToolbox's own: its Daily Quests settings' check
//! boxes (`DailyQuests::DrawSettingsInternal`), Eden's Options rows.
//!
//! Source: behaviour from GWToolbox++ `DailyQuestsWindow.cpp` /
//! `DropTrackerWindow.cpp` (`d67747b9b`) and `ImGui`'s table flags.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use eden_client::eden_text::{EdenText, template};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::{Language, StringKey};

use super::scroll_view::ScrollView;
use crate::game::measure::{Measure, text_size};
use crate::game::strings::{StringState, slot_values};
use crate::game::tree::input::Swipes;
use crate::game::{Control, DrawList, FrameEvent, FrameView, Notify, Resources, UiScale, Unit};

/// A cell's room beside its text, units (`ImGui`'s `CellPadding.x` both
/// sides, **OURS** value).
pub const CELL_PAD: Unit = 8.0;
/// The narrowest a drag leaves a column, units (**OURS**).
pub const MIN_WIDTH: Unit = 24.0;
/// How near a column's right edge a press starts a drag, units (`ImGui`'s
/// `TABLE_RESIZE_SEPARATOR_HALF_THICKNESS` 4).
pub const GRIP: Unit = 4.0;
/// `ImGuiCol_TableRowBgAlt`: white at 0.06.
pub const ROW_BAND: [u8; 4] = [0xff, 0xff, 0xff, 0x0f];
/// The widest a saved width may be, units.
pub const MAX_WIDTH: Unit = 4096.0;

/// The columns' state; index 0 is the first (date) column.
#[derive(Debug, Default)]
pub struct Columns {
    /// Each column's widest text (header or cell) with [`CELL_PAD`], units.
    text: Vec<Unit>,
    /// The rows' visible width, units (the header clips there: not under
    /// the rows' bar); `None` until the owner's first sync.
    seen: Option<Unit>,
    /// The dragged widths, units.
    user: Vec<Option<Unit>>,
    /// A drag ended since the last save.
    dirty: bool,
    /// How far the columns are scrolled left, units.
    offset: Unit,
    /// Measured client strings: `(version, width)`.
    keys: HashMap<StringKey, (u32, Unit)>,
    /// Measured literal text.
    plain: HashMap<String, Unit>,
    /// The scale and language the caches hold.
    measured_at: Option<(u32, u32)>,
}

/// The state one table's frames share.
pub type Shared = Rc<RefCell<Columns>>;

impl Columns {
    /// Column `i`'s width over its given width `base`, units.
    #[must_use]
    pub fn width(&self, i: usize, base: Unit) -> Unit {
        if let Some(w) = self.user.get(i).copied().flatten() {
            return w;
        }
        let text = self.text.get(i).copied().unwrap_or(0.0);
        base.max(text)
    }

    /// Each column's `(x, width)` from the table's left over the given
    /// widths `bases`, units.
    #[must_use]
    pub fn spans(&self, bases: &[Unit]) -> Vec<(Unit, Unit)> {
        let mut x = 0.0;
        bases
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                let w = self.width(i, b);
                let at = (x, w);
                x += w;
                at
            })
            .collect()
    }

    /// The whole width over `bases`, units.
    #[must_use]
    pub fn total(&self, bases: &[Unit]) -> Unit {
        self.spans(bases).last().map_or(0.0, |&(x, w)| x + w)
    }

    /// Column `i`'s dragged width (`None`: its own).
    pub fn set_user(&mut self, i: usize, width: Option<Unit>) {
        if self.user.len() <= i {
            self.user.resize(i.saturating_add(1), None);
        }
        if let Some(slot) = self.user.get_mut(i) {
            *slot = width.map(|w| w.clamp(MIN_WIDTH, MAX_WIDTH));
        }
    }

    /// Column `i`'s dragged width.
    #[must_use]
    pub fn user(&self, i: usize) -> Option<Unit> {
        self.user.get(i).copied().flatten()
    }

    /// A drag ended: the widths want saving.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Whether a drag ended since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// How far the columns are scrolled left, units.
    #[must_use]
    pub const fn offset(&self) -> Unit {
        self.offset
    }

    /// The rows' visible width, units.
    #[must_use]
    pub const fn seen(&self) -> Option<Unit> {
        self.seen
    }

    /// The rows' visible width now, units.
    pub fn set_seen(&mut self, seen: Unit) {
        self.seen = Some(seen);
    }

    /// The dragged widths and the measured texts forgotten (another set of
    /// columns).
    pub fn clear_widths(&mut self) {
        self.user.clear();
        self.text.clear();
    }

    /// Whether any text was measured yet.
    #[must_use]
    pub fn measured(&self) -> bool {
        self.text.iter().any(|&w| w > 0.0)
    }

    /// The columns' widest texts.
    pub fn set_text(&mut self, text: Vec<Unit>) {
        self.text = text;
    }

    /// Clears the caches when `scale` (its unit size or language) changed.
    fn check_scale(&mut self, scale: &UiScale) {
        let at = Some((scale.px_per_unit.to_bits(), scale.inputs.language));
        if self.measured_at != at {
            self.measured_at = at;
            self.keys.clear();
            self.plain.clear();
        }
    }

    /// `key`'s text width with [`CELL_PAD`], units; `None` while pending
    /// (a failed string measures nothing).
    pub fn measure_key(
        &mut self,
        res: &mut Resources,
        scale: &UiScale,
        key: StringKey,
    ) -> Option<Unit> {
        self.check_scale(scale);
        let t = match res.strings().get(key) {
            StringState::Ready(t) => t,
            StringState::Failed(_) => return Some(0.0),
            StringState::Pending => return None,
        };
        let version = res.strings().version(key);
        if let Some(&(v, w)) = self.keys.get(&key)
            && v == version
        {
            return Some(w);
        }
        let slots = slot_values(&t);
        let [w, _] = text_size(
            res,
            scale,
            t.rich(),
            &slots,
            Measure::line(crate::game::text::DEFAULT_STYLE),
        );
        let w = w + CELL_PAD;
        self.keys.insert(key, (version, w));
        Some(w)
    }

    /// Literal `text`'s width with [`CELL_PAD`], units.
    pub fn measure_plain(&mut self, res: &mut Resources, scale: &UiScale, text: &str) -> Unit {
        self.check_scale(scale);
        if let Some(&w) = self.plain.get(text) {
            return w;
        }
        let [w, _] = text_size(
            res,
            scale,
            &RichText::from_text(text),
            &[],
            Measure::line(crate::game::text::DEFAULT_STYLE),
        );
        let w = w + CELL_PAD;
        self.plain.insert(text.to_owned(), w);
        w
    }
}

/// A column's id in the layout file: FNV-1a of its header's English text
/// (stable while the text is; an `EdenText` index moves as ids are added).
#[must_use]
pub fn column_id(header: EdenText) -> u32 {
    template(header, Language::ENGLISH)
        .bytes()
        .fold(0x811c_9dc5_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        })
}

/// The header's drag: the column, the press's absolute x and the width
/// then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    column: usize,
    from_x: Unit,
    from_w: Unit,
}

/// The column whose right edge is within [`GRIP`] of table x `x` over
/// `spans` (the nearest).
#[must_use]
pub fn edge_at(spans: &[(Unit, Unit)], x: Unit) -> Option<usize> {
    spans
        .iter()
        .enumerate()
        .map(|(i, &(sx, w))| (i, (x - (sx + w)).abs()))
        .filter(|&(_, d)| d <= GRIP)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// A header's press, drag and release over `spans` (frame-local press,
/// absolute drag), updating `drag` and `cols`.
pub fn header_event(
    cols: &RefCell<Columns>,
    drag: &mut Option<Drag>,
    spans: &[(Unit, Unit)],
    view: &FrameView<'_>,
    ev: FrameEvent,
) {
    match ev {
        FrameEvent::Press(p) => {
            let x = p[0] + cols.borrow().offset();
            *drag = edge_at(spans, x).and_then(|column| {
                let &(_, from_w) = spans.get(column)?;
                Some(Drag {
                    column,
                    from_x: view.rect.x + p[0],
                    from_w,
                })
            });
        }
        FrameEvent::Drag(p) => {
            if let Some(d) = *drag {
                let w = (d.from_w + p[0] - d.from_x).max(MIN_WIDTH);
                cols.borrow_mut().set_user(d.column, Some(w));
            }
        }
        FrameEvent::Release { .. } => {
            if drag.take().is_some() {
                cols.borrow_mut().mark_dirty();
            }
        }
        FrameEvent::Enter | FrameEvent::Leave => {}
    }
}

/// A double click on a header column's right edge: back to its own width.
pub fn header_double(cols: &RefCell<Columns>, spans: &[(Unit, Unit)], x: Unit) {
    let mut c = cols.borrow_mut();
    let x = x + c.offset();
    if let Some(i) = edge_at(spans, x) {
        c.set_user(i, None);
        c.mark_dirty();
    }
}

/// The side bar under the rows: a horizontal view's bar whose position is
/// the columns' [`Columns::offset`]. Its owner sets the content width
/// (`ScrollView::set_content_width`; 0 hides it). Its frame is all bar, with
/// no content to swipe, so a finger drags the thumb and no glide runs: it
/// asks for no tick.
#[derive(Debug)]
pub struct SideBar {
    /// The bar.
    pub view: ScrollView,
    cols: Shared,
}

impl SideBar {
    /// A bar for `cols`, hidden.
    #[must_use]
    pub fn new(cols: Shared) -> Self {
        Self {
            view: ScrollView::horizontal(0.0),
            cols,
        }
    }

    /// The bar's position into the columns' offset.
    fn publish(&self) {
        self.cols.borrow_mut().offset = (-self.view.content_offset()[0]).max(0.0);
    }
}

impl Control for SideBar {
    fn kind(&self) -> &'static str {
        "table_side_bar"
    }

    fn clips_self(&self) -> bool {
        true
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.view.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let n = self.view.event(view, ev);
        self.publish();
        n
    }

    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        self.view.on_swipes(view, p)
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        let used = self.view.on_wheel(view, delta);
        self.publish();
        used
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.view.on_advance(view, dt);
        self.publish();
        None
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exact sums of small widths")]
mod tests {
    use super::{Columns, MIN_WIDTH, column_id, edge_at};
    use eden_client::eden_text::EdenText;

    /// A column is its given width until its text is wider; a dragged
    /// width wins. **Fails if** the
    /// text no longer grows a column (no clipped text).
    #[test]
    fn a_column_grows_to_its_text_and_a_drag_wins() {
        let mut c = Columns::default();
        c.set_text(vec![150.0, 300.0]);
        assert_eq!(c.spans(&[120.0, 170.0]), [(0.0, 150.0), (150.0, 300.0)]);
        c.set_user(1, Some(1.0));
        assert_eq!(c.width(1, 170.0), MIN_WIDTH, "clamped to the least");
        c.set_user(1, None);
        assert_eq!(c.total(&[120.0, 170.0]), 450.0);
    }

    /// The nearest right edge within the grip, none elsewhere.
    #[test]
    fn a_press_finds_the_edge_under_it() {
        let spans = [(0.0, 100.0), (100.0, 50.0)];
        assert_eq!(edge_at(&spans, 98.0), Some(0));
        assert_eq!(edge_at(&spans, 152.0), Some(1));
        assert_eq!(edge_at(&spans, 120.0), None);
    }

    /// The id is the English text's (two headers differ; one is stable).
    #[test]
    fn a_column_id_is_its_english_header() {
        let a = column_id(EdenText::DailyZaishenMission);
        assert_eq!(a, column_id(EdenText::DailyZaishenMission));
        assert_ne!(a, column_id(EdenText::DailyZaishenBounty));
    }
}
