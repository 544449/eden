//! GWToolbox's Info window (`Windows/InfoWindow.cpp`,
//! `upstream/dev`) in the client's look: the
//! client's captioned window, a scrolling view (the view control), and per item one
//! of the client's controls.
//!
//! | GWToolbox (`ImGui`) | here (client parts) |
//! |---|---|
//! | `CollapsingHeader` / `TreeNodeEx` | the client's group header (the group header frame, 25 high: the expander and the name), stacked without a gap as the Skills window's attribute groups and the party window's sections (was a 32-high standard button and a gap) |
//! | `InfoField` / `EncInfoField` (`InputTextEx`, read-only, label on the right) | a read-only edit box (the edit; select and Ctrl+C copies), its label on the right |
//! | `ImGui::Text` | a label |
//! | `Checkbox` (the widget toggles) | the client's check box (the button check style, the Options window's), in GWToolbox's `ceil(width / 200)` columns |
//! | `SmallButton` / `Button` | a check-skin button (the party window's compact button, one line + 11 high, assumed to be the client's small button), text beside it on the same row; `Button(-1, 0)` a standard button across the view |
//! | `InputInt` (lookups) | an editable edit box, its label on the right |
//! | `MapPicker` ("Lookup Map") | [`super::widgets::map_picker`], its label on the right |
//!
//! The items are the host's ([`InfoWindow::set`]): the same items in the
//! same order only refresh the edit boxes' and labels' texts (a selection
//! survives while its text does not change); any other change rebuilds the
//! view.
//!
//! Source: layout transcribed from GWToolbox++ `InfoWindow.cpp`
//! (`InfoField`'s `-160` label column, the first-use width 300).

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;

use super::layout::{FramePosition, frame_flags};
use super::skills_window::parts::{GroupHeader, header_h};
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::edit_box::{self, EditBox};
use super::widgets::label::Label;
use super::widgets::map_picker::{MapCatalog, MapPicker, PickerSpec};
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{Control, FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The frame name.
pub const FRAME_NAME: &str = "EdenInfoWindow";
/// The first content size (**OURS**: GWToolbox's first-use width 300 with
/// its auto height; Eden's view needs one).
pub const SIZE: [Unit; 2] = [340.0, 460.0];
/// The least content size (**OURS**).
const MIN_SIZE: [Unit; 2] = [240.0, 120.0];
/// A captioned, closable window, resizable both ways.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [360.0, 140.0];
/// The label column right of a field (`InfoField`'s `-160 * FontScale`).
pub const LABEL_W: Unit = 160.0;
/// Between items and columns.
const GAP: Unit = 4.0;
/// A text line's height.
const LINE_H: Unit = 20.0;
/// An edit box's longest text (**OURS**; GWToolbox's buffer is 128 bytes
/// for a field, unbounded for an encoded one).
const MAX_CHARS: u32 = 2048;
/// An input's longest text (**OURS**: an id, or a frame label, 64 as
/// GWToolbox's `frame_label`).
const INPUT_CHARS: u32 = 64;
/// A small button's width (**OURS**).
const BUTTON_W: Unit = 80.0;
/// A check box row (the Options window's `CHECK_ROW`).
const CHECK_H: Unit = 22.0;
/// The widest a check box column is before another column
/// starts (`InfoWindow::Draw`: `ceil(GetWindowSize().x / 200)` columns).
const CHECK_COLUMN_W: Unit = 200.0;
/// The narrowest a check box column gets (**OURS**): under it a name takes
/// two lines, taller than its row at the largest interface size.
const CHECK_COLUMN_MIN_W: Unit = 150.0;

const ONE_LINE: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;
const TOP_WIDE: u32 = TOP_LEFT | frame_flags::RIGHT;
const TOP_RIGHT: u32 = frame_flags::RIGHT | frame_flags::TOP;
const FILL: u32 = TOP_WIDE | frame_flags::BOTTOM;

/// One item of the view, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InfoItem {
    /// A section's header (`CollapsingHeader`), open or closed.
    Header {
        /// Its title.
        title: String,
        /// Whether its items show.
        open: bool,
    },
    /// A copyable value (`InfoField`): the value in a read-only edit box,
    /// its label on the right.
    Field {
        /// The label.
        label: String,
        /// The value.
        value: String,
    },
    /// A line of text (`ImGui::Text`).
    Text(String),
    /// A number the player types (`InputInt`), its
    /// label on the right; read back with [`InfoWindow::input`]. Its text
    /// is the player's: [`InfoWindow::set`] never rewrites it.
    Input {
        /// The label.
        label: String,
    },
    /// GWToolbox's `MapPicker` (`{.none_label = nullptr,
    /// .include_unavailable_maps = true}`), its label on the right; read
    /// back with [`InfoWindow::map`]. The pick is the player's.
    MapPicker {
        /// The label.
        label: String,
    },
    /// A button (`SmallButton`, e.g. "Reset";
    /// a check-skin button, `after` beside it); its press comes back
    /// as [`InfoWindow::on_notify`]'s index, as a header's does.
    Button {
        /// Its label.
        label: String,
        /// The text right of it on the same row (`SameLine`), or empty.
        after: String,
        /// `Button(label, ImVec2(-1, 0))`: a standard button across the view.
        wide: bool,
    },
    /// A switch (`Checkbox`); its click comes back as
    /// [`InfoWindow::on_notify`]'s index. Consecutive ones share columns.
    Check {
        /// Its label.
        label: String,
        /// Checked.
        on: bool,
    },
}

impl InfoItem {
    /// What a rebuild depends on: the kind and the fixed text.
    fn shape(&self) -> (u8, &str) {
        match self {
            Self::Header { title, open } => (u8::from(*open), title),
            Self::Field { label, .. } => (2, label),
            Self::Text(_) => (3, ""),
            Self::Input { label } => (4, label),
            Self::MapPicker { label } => (8, label),
            Self::Button { label, wide, .. } => (if *wide { 7 } else { 5 }, label),
            Self::Check { label, .. } => (6, label),
        }
    }
}

/// One item's frames.
#[derive(Clone, Copy, Debug)]
enum Part {
    Header(FrameId),
    Field {
        edit: FrameId,
        label: FrameId,
    },
    Text(FrameId),
    Input {
        edit: FrameId,
        label: FrameId,
    },
    /// `picker`: an index into `InfoWindow::pickers`.
    Map {
        picker: usize,
        label: FrameId,
    },
    Button {
        id: FrameId,
        after: Option<FrameId>,
    },
    Check(FrameId),
}

fn plain_label(text: &str) -> Label {
    Label::new(
        LabelText::Authored(RichText::from_text(text)),
        TextSource::Runtime,
        u32::MAX,
        0,
        ONE_LINE,
    )
}

/// `n` as frame units (a small count).
fn count_units(n: usize) -> Unit {
    Unit::from(u16::try_from(n).unwrap_or(u16::MAX))
}

/// `n` rows of `h`.
fn rows_height(n: usize, h: Unit) -> Unit {
    count_units(n) * h
}

/// GWToolbox's `ceil(width / 200)` columns, at least one, none narrower than
/// [`CHECK_COLUMN_MIN_W`].
fn column_count(width: Unit) -> usize {
    let mut n = 1;
    while n < 8
        && count_units(n) * CHECK_COLUMN_W < width
        && count_units(n.saturating_add(1)) * CHECK_COLUMN_MIN_W <= width
    {
        n = n.saturating_add(1);
    }
    n
}

/// A frame in the list, not placed yet ([`InfoWindow::lay`]).
fn add(tree: &mut Tree, list: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(list, FrameSpec::new(Rect::default(), control))
}

/// [`add`] for a line of text; the mouse goes through it.
fn add_label(tree: &mut Tree, list: FrameId, text: &str) -> FrameId {
    let id = add(tree, list, Box::new(plain_label(text)));
    tree.set_mouse_enabled(id, false);
    id
}

/// The window: its chrome, the scrolling view and the items' frames.
#[derive(Debug)]
pub struct InfoWindow {
    /// The window frame.
    pub window: FrameId,
    list: FrameId,
    parts: Vec<Part>,
    items: Vec<InfoItem>,
    /// The inputs' typed text by label, kept across rebuilds.
    inputs: std::collections::BTreeMap<String, Vec<u16>>,
    /// The map pickers shown, and their picks by label (kept across
    /// rebuilds), over `catalog`.
    pickers: Vec<MapPicker>,
    maps: std::collections::BTreeMap<String, u32>,
    catalog: MapCatalog,
    /// The items' width [`Self::lay`] last laid them out for.
    laid: Option<Unit>,
}

impl InfoWindow {
    /// Opens it empty.
    pub fn open(tree: &mut Tree) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            SIZE[0] + left + right,
            SIZE[1] + top + bottom,
        );
        let title = LabelText::eden(EdenText::OptionsInfoWindow);
        let chrome =
            Window::new(title, TextSource::None, WINDOW_STYLE, [0; 4]).named("info_window");
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [MIN_SIZE[0] + left + right, MIN_SIZE[1] + top + bottom],
            FRAME_NAME,
        );
        let list = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, SIZE[0], SIZE[1]),
                Box::new(ScrollView::new(0.0)),
            ),
            FILL,
        );
        tree.set_wheel_catch(list, true);
        super::toolbox::place(tree, window, super::toolbox::key::INFO);
        Self {
            window,
            list,
            parts: Vec::new(),
            items: Vec::new(),
            inputs: std::collections::BTreeMap::new(),
            pickers: Vec::new(),
            maps: std::collections::BTreeMap::new(),
            catalog: MapCatalog::from([]),
            laid: None,
        }
    }

    /// The maps the pickers list (the host's, once).
    pub fn set_map_catalog(&mut self, catalog: MapCatalog) {
        self.catalog = catalog;
    }

    /// Shows `items`: the texts refreshed when only they changed, else the
    /// view rebuilt; laid out again when the window's width changed.
    pub fn set(&mut self, tree: &mut Tree, items: &[InfoItem]) {
        let same = self.items.len() == items.len()
            && self
                .items
                .iter()
                .zip(items)
                .all(|(a, b)| a.shape() == b.shape());
        if !same {
            self.rebuild(tree, items);
            return;
        }
        for (i, item) in items.iter().enumerate() {
            if self.items.get(i) == Some(item) {
                continue;
            }
            match (self.parts.get(i).copied(), item) {
                (Some(Part::Field { edit, .. }), InfoItem::Field { value, .. }) => {
                    if let Some(e) = tree.control_mut::<EditBox>(edit) {
                        set_read_only_text(e, value);
                    }
                }
                (Some(Part::Check(id)), InfoItem::Check { on, .. }) => {
                    if let Some(c) = tree.control_mut::<CheckBox>(id) {
                        c.set_checked(*on);
                    }
                }
                // Re-texted in place: a line that changes every second (an
                // effect's time left) would otherwise add a frame each time.
                (Some(Part::Button { after: Some(a), .. }), InfoItem::Button { after, .. }) => {
                    if let Some(l) = tree.control_mut::<Label>(a) {
                        l.set_authored(after);
                    }
                }
                (Some(Part::Text(id)), InfoItem::Text(text)) => {
                    if let Some(l) = tree.control_mut::<Label>(id) {
                        l.set_authored(text);
                    }
                }
                _ => {}
            }
        }
        self.items = items.to_vec();
        self.lay(tree);
    }

    #[allow(clippy::similar_names, reason = "a picker and the pickers")]
    fn rebuild(&mut self, tree: &mut Tree, items: &[InfoItem]) {
        // The typed numbers survive the rebuild.
        for (part, item) in self.parts.iter().zip(&self.items) {
            if let (Part::Input { edit, .. }, InfoItem::Input { label }) = (part, item)
                && let Some(e) = tree.control_mut::<EditBox>(*edit)
            {
                self.inputs.insert(label.clone(), e.typed_units().to_vec());
            }
            if let (Part::Map { picker, .. }, InfoItem::MapPicker { label }) = (part, item)
                && let Some(p) = self.pickers.get(*picker)
            {
                self.maps.insert(label.clone(), p.map(tree));
            }
        }
        for mut p in self.pickers.drain(..) {
            p.close(tree);
            tree.remove(p.bar);
        }
        for part in self.parts.drain(..) {
            match part {
                Part::Header(id) | Part::Text(id) | Part::Check(id) => tree.remove(id),
                Part::Button { id, after } => {
                    tree.remove(id);
                    if let Some(a) = after {
                        tree.remove(a);
                    }
                }
                Part::Field { edit, label } | Part::Input { edit, label } => {
                    tree.remove(edit);
                    tree.remove(label);
                }
                Part::Map { label, .. } => tree.remove(label),
            }
        }
        // Built without a place: `lay` gives each frame its own.
        for item in items {
            let part = match item {
                InfoItem::Header { title, open } => {
                    let header = GroupHeader {
                        name: LabelText::Authored(RichText::from_text(title)),
                        open: *open,
                        fixed: false,
                    };
                    Part::Header(add(tree, self.list, Box::new(header)))
                }
                InfoItem::Field { label, value } => {
                    let mut e = EditBox::new();
                    e.set_max_char_count(MAX_CHARS);
                    set_read_only_text(&mut e, value);
                    let edit = add(tree, self.list, Box::new(e));
                    let label = add_label(tree, self.list, label);
                    Part::Field { edit, label }
                }
                InfoItem::Button { label, after, wide } => {
                    let text = LabelText::Authored(RichText::from_text(label));
                    let skin = if *wide {
                        ButtonSkin::Standard
                    } else {
                        ButtonSkin::Check
                    };
                    let button = Button::new(text, TextSource::Runtime, skin);
                    let id = add(tree, self.list, Box::new(button));
                    let after = (!after.is_empty()).then(|| add_label(tree, self.list, after));
                    Part::Button { id, after }
                }
                InfoItem::Check { label, on } => {
                    let text = LabelText::Authored(RichText::from_text(label));
                    let check = CheckBox::new(text, TextSource::Runtime, *on);
                    Part::Check(add(tree, self.list, Box::new(check)))
                }
                InfoItem::Input { label } => {
                    let mut e = EditBox::new();
                    e.set_max_char_count(INPUT_CHARS);
                    if let Some(units) = self.inputs.get(label) {
                        let _ = e.set_text(units);
                    }
                    let edit = add(tree, self.list, Box::new(e));
                    let label = add_label(tree, self.list, label);
                    Part::Input { edit, label }
                }
                InfoItem::MapPicker { label } => {
                    let picked = self.maps.get(label).copied().unwrap_or(0);
                    let picker = MapPicker::add(
                        tree,
                        (self.list, Rect::default(), TOP_WIDE),
                        MapCatalog::clone(&self.catalog),
                        PickerSpec::ANY_MAP_ID,
                        vec![picked],
                    );
                    let label = add_label(tree, self.list, label);
                    self.pickers.push(picker);
                    Part::Map {
                        picker: self.pickers.len().saturating_sub(1),
                        label,
                    }
                }
                InfoItem::Text(text) => Part::Text(add_label(tree, self.list, text)),
            };
            self.parts.push(part);
        }
        self.items = items.to_vec();
        self.laid = None;
        self.lay(tree);
    }

    /// Lays the items out by the list's width, the one place they are
    /// moved: a check box run in GWToolbox's columns for that width
    /// ([`column_count`]), what is under it moved with its rows. It acts
    /// when the width or the items changed; [`Self::set`] calls it each
    /// frame.
    pub fn lay(&mut self, tree: &mut Tree) {
        let Some(list) = tree.rect(self.list) else {
            return;
        };
        let width = list.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
        #[allow(clippy::float_cmp, reason = "a re-layout on any change")]
        if self.laid == Some(width) {
            return;
        }
        self.laid = Some(width);
        let scale = *tree.scale();
        let eh = edit_box::native_height(&scale);
        let field_w = (width - LABEL_W - GAP).max(0.0);
        let label_x = (width - LABEL_W).max(0.0);
        let put = |tree: &mut Tree, id: FrameId, r: Rect, flags: u32| {
            let at = FramePosition::from_rect(r, [list.w, list.h], flags);
            tree.set_position(id, at);
        };
        let mut y = 0.0;
        // The check box run being laid out: its first part,
        // top, rows per column and column width.
        let mut run: Option<(usize, Unit, usize, Unit)> = None;
        for (i, part) in self.parts.iter().enumerate() {
            if !matches!(part, Part::Check(_))
                && let Some((_, top, per_col, _)) = run.take()
            {
                y = top + rows_height(per_col, CHECK_H) + GAP;
            }
            match *part {
                Part::Header(id) => {
                    let h = header_h(tree);
                    put(tree, id, Rect::new(0.0, y, width, h), TOP_WIDE);
                    y += h;
                }
                Part::Field { edit, label } | Part::Input { edit, label } => {
                    put(tree, edit, Rect::new(0.0, y, field_w, eh), TOP_WIDE);
                    put(tree, label, Rect::new(label_x, y, LABEL_W, eh), TOP_RIGHT);
                    y += eh + GAP;
                }
                Part::Map { picker, label } => {
                    let line = super::screens::char_select::text_height(u32::MAX, &scale);
                    let h = super::widgets::drop_list::drop_list_native(LABEL_W, line)[1];
                    if let Some(p) = self.pickers.get(picker) {
                        put(tree, p.bar, Rect::new(0.0, y, field_w, h), TOP_WIDE);
                    }
                    put(tree, label, Rect::new(label_x, y, LABEL_W, h), TOP_RIGHT);
                    y += h + GAP;
                }
                Part::Button { id, after } => {
                    let wide =
                        matches!(self.items.get(i), Some(InfoItem::Button { wide: true, .. }));
                    let (w, h, flags) = if wide {
                        (width, button::native_height(&scale), TOP_WIDE)
                    } else {
                        let h = button::check_native_height(&scale);
                        (BUTTON_W.min(width), h, TOP_LEFT)
                    };
                    put(tree, id, Rect::new(0.0, y, w, h), flags);
                    if let Some(a) = after {
                        let x = w + GAP;
                        put(tree, a, Rect::new(x, y, (width - x).max(0.0), h), TOP_WIDE);
                    }
                    y += h + GAP;
                }
                Part::Check(id) => {
                    let (start, top, per_col, col_w) = *run.get_or_insert_with(|| {
                        let checks = self.parts.iter().skip(i);
                        let n = checks
                            .take_while(|p| matches!(p, Part::Check(_)))
                            .count()
                            .max(1);
                        let cols = column_count(width).min(n);
                        (i, y, n.div_ceil(cols), width / count_units(cols))
                    });
                    let j = i.saturating_sub(start);
                    let per = per_col.max(1);
                    let col = j.checked_div(per).unwrap_or(0);
                    let row = j.checked_rem(per).unwrap_or(0);
                    let x = count_units(col) * col_w;
                    let top = top + count_units(row) * CHECK_H;
                    put(tree, id, Rect::new(x, top, col_w, CHECK_H), TOP_LEFT);
                }
                Part::Text(id) => {
                    put(tree, id, Rect::new(0.0, y, width, LINE_H), TOP_WIDE);
                    y += LINE_H + GAP;
                }
            }
        }
        // A trailing check run ends the content too, and a header adds no gap
        // after it.
        if let Some((_, top, per_col, _)) = run {
            y = top + rows_height(per_col, CHECK_H) + GAP;
        }
        let trailing = if matches!(self.parts.last(), Some(Part::Header(_))) {
            0.0
        } else {
            GAP
        };
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height((y - trailing).max(0.0));
            v.fit(list);
        }
    }

    /// Input `label`'s typed text (empty when it is not
    /// shown and was never typed).
    pub fn input(&self, tree: &mut Tree, label: &str) -> String {
        let shown = self
            .parts
            .iter()
            .zip(&self.items)
            .find_map(|(p, i)| match (p, i) {
                (Part::Input { edit, .. }, InfoItem::Input { label: l }) if l == label => {
                    Some(*edit)
                }
                _ => None,
            });
        let units = match shown.and_then(|e| tree.control_mut::<EditBox>(e)) {
            Some(e) => e.typed_units().to_vec(),
            None => self.inputs.get(label).cloned().unwrap_or_default(),
        };
        String::from_utf16_lossy(&units)
    }

    /// Map picker `label`'s map (0: none picked, or not shown and never
    /// picked).
    pub fn map(&self, tree: &mut Tree, label: &str) -> u32 {
        let shown = self
            .parts
            .iter()
            .zip(&self.items)
            .find_map(|(p, i)| match (p, i) {
                (Part::Map { picker, .. }, InfoItem::MapPicker { label: l }) if l == label => {
                    self.pickers.get(*picker)
                }
                _ => None,
            });
        match shown {
            Some(p) => p.map(tree),
            None => self.maps.get(label).copied().unwrap_or(0),
        }
    }

    /// A tree notify for a map picker (its list opened, searched or
    /// picked): `true` when taken.
    pub fn on_picker_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        self.pickers
            .iter_mut()
            .any(|p| p.on_notify(tree, notify).is_some())
    }

    /// The map pickers (tests and shots).
    pub fn pickers(&mut self) -> &mut [MapPicker] {
        &mut self.pickers
    }

    /// The items as set (a probe for tests and shots).
    pub fn items(&self) -> &[InfoItem] {
        &self.items
    }

    /// A tree notify: the index (in the items) of the header or button
    /// pressed.
    #[must_use]
    pub fn on_notify(&self, notify: Notify) -> Option<usize> {
        let (Notify::Activated(id) | Notify::CheckedOn(id) | Notify::CheckedOff(id)) = notify
        else {
            return None;
        };
        self.parts.iter().position(|p| {
            matches!(p, Part::Header(h) | Part::Check(h) | Part::Button { id: h, .. } if *h == id)
        })
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// Removes the window (and an open map list).
    pub fn close(mut self, tree: &mut Tree) {
        for p in &mut self.pickers {
            p.close(tree);
        }
        tree.remove(self.window);
    }
}

/// Setting a read-only box's text: opened for the write (Eden's box refuses
/// typing while read-only), as the guild window's MOTD.
fn set_read_only_text(e: &mut EditBox, text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    e.set_read_only(false);
    if units.is_empty() {
        e.clear();
    } else {
        let _ = e.set_text(&units);
    }
    e.set_read_only(true);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]
    use super::*;
    use crate::game::widgets::map_picker::MapRow;

    /// A changed text line is re-texted in its own frame. Fails if the line
    /// is removed and added again: a new frame (and tree slot) per change.
    #[test]
    fn a_changed_text_line_keeps_its_frame() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut w = InfoWindow::open(&mut tree);
        w.set(&mut tree, &[InfoItem::Text("10 s".to_owned())]);
        let Some(&Part::Text(before)) = w.parts.first() else {
            panic!("a text part");
        };
        w.set(&mut tree, &[InfoItem::Text("9 s".to_owned())]);
        assert!(matches!(w.parts.first(), Some(&Part::Text(id)) if id == before));
        let nine = RichText::from_text("9 s");
        assert!(
            tree.control_mut::<Label>(before)
                .is_some_and(|l| matches!(Label::text(l), LabelText::Authored(r) if *r == nine))
        );
    }

    /// While the window is dragged the check boxes re-flow into GWToolbox's
    /// columns for the width and what is under them moves with their rows,
    /// in the same frames; back at the opening size every frame is where it
    /// opened, and each layout is the one a window built at that width has.
    /// Fails when `set` does not call `lay`.
    #[test]
    fn the_check_boxes_reflow_with_a_dragged_width() {
        let mut tree = crate::game::test_support::tree([1600, 1200]);
        let mut items: Vec<InfoItem> = (0..9)
            .map(|i| InfoItem::Check {
                label: format!("Widget {i}"),
                on: false,
            })
            .collect();
        items.extend([
            InfoItem::Button {
                label: "Send".to_owned(),
                after: "a line".to_owned(),
                wide: false,
            },
            InfoItem::Header {
                title: "Map".to_owned(),
                open: true,
            },
            InfoItem::Field {
                label: "Map ID".to_owned(),
                value: "248".to_owned(),
            },
            InfoItem::MapPicker {
                label: "Map".to_owned(),
            },
            InfoItem::Text("a text".to_owned()),
        ]);
        let all = |t: &mut Tree, w: &InfoWindow| -> Vec<Rect> {
            let frames = w.parts.iter().flat_map(|p| match *p {
                Part::Header(id) | Part::Text(id) | Part::Check(id) => vec![id],
                Part::Button { id, after } => std::iter::once(id).chain(after).collect(),
                Part::Field { edit, label } | Part::Input { edit, label } => vec![edit, label],
                Part::Map { picker, label } => vec![w.pickers[picker].bar, label],
            });
            frames.map(|id| t.rect(id).expect("placed")).collect()
        };
        let mut w = InfoWindow::open(&mut tree);
        w.set(&mut tree, &items);
        let opened = all(&mut tree, &w);
        let r = tree.rect(w.window).expect("the window");
        // Two columns of five rows at 320 (the list less its bar).
        let rows = |rects: &[Rect]| rects.iter().take(9).filter(|r| r.x == 0.0).count();
        assert_eq!(rows(&opened), 5);

        for (dw, want) in [(400.0, 3), (-80.0, 9), (0.0, 5)] {
            let size = Rect::new(r.x, r.y, r.w + dw, r.h);
            tree.set_rect(w.window, size);
            w.set(&mut tree, &items);
            let dragged = all(&mut tree, &w);
            assert_eq!(rows(&dragged), want, "{dw}");

            let mut other = InfoWindow::open(&mut tree);
            tree.set_rect(other.window, size);
            other.set(&mut tree, &items);
            assert_eq!(all(&mut tree, &other), dragged, "{dw}");
            other.close(&mut tree);
        }
        assert_eq!(all(&mut tree, &w), opened);
    }

    /// "Lookup Map" is GWToolbox's `MapPicker` (`InfoWindow.cpp` 1165):
    /// a bar, no map picked until one is; the pick survives the window's
    /// items changing around it (a header opened above).
    /// Fails on the pick lost or read from another frame.
    #[test]
    fn lookup_map_is_a_map_picker_kept_across_rebuilds() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut w = InfoWindow::open(&mut tree);
        let row = MapRow {
            id: 77,
            name: 0,
            available: true,
        };
        w.set_map_catalog(vec![row].into());
        let map = InfoItem::MapPicker {
            label: "Map".to_owned(),
        };
        w.set(&mut tree, std::slice::from_ref(&map));
        assert_eq!(w.map(&mut tree, "Map"), 0);
        let bar = w.pickers()[0].bar;
        assert!(w.on_picker_notify(&mut tree, Notify::Activated(bar)));
        assert!(w.pickers()[0].is_open(&mut tree));
        w.pickers()[0].set_selected(&mut tree, vec![77]);
        let header = InfoItem::Header {
            title: "Lookup Map".to_owned(),
            open: true,
        };
        w.set(&mut tree, &[header, map]);
        assert_eq!(w.map(&mut tree, "Map"), 77);
        assert!(!w.on_picker_notify(&mut tree, Notify::Activated(FrameId(9999))));
    }
}
