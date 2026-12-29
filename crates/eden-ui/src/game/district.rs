//! The district list: the HUD `District` window and the same control in the
//! world map's info panel. Its "other district" dialog is
//! [`super::district_dialog`], the HUD's travel confirm
//! [`super::travel_confirm`]. The rules are
//! `eden_client::maps::world_map::district`'s; this module draws and lays out.
//!
//! - [`DistrictBar`]: a drop list of districts.
//! - [`DistrictWindow`]: the HUD's `District` window, shown in an outpost with a
//!   district, not on the mobile layout. Its rect is `[GmView] District =
//!   0,0 500x0 lt`: the list's native height and width, at most 500.

use eden_client::ui_strings::StringKey;

use super::inspect::TextSource;
use super::strings::TextSlot;
use super::text::LabelText;
use super::widgets::drop_list::{self, DropList, DropListPopup};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
};
use super::{Tree, Unit};

/// The HUD window's child code.
pub const HUD_CODE: u32 = 0x4e;
/// Its name (`[GmView]` key).
pub const HUD_NAME: &str = "District";
/// Its title.
pub const HUD_TITLE: u32 = 0x2e0;
/// `[GmView] District`'s rect at 1024 × 768 (`0,0,500,0,lt`; height 0:
/// native).
pub const HUD_RECT: Rect = Rect::new(0.0, 0.0, 500.0, 0.0);

/// The client strings as drop list items, each its own slot.
fn items(keys: &[StringKey]) -> Vec<LabelText> {
    keys.iter()
        .map(|&k| LabelText::Client(TextSlot::new(k)))
        .collect()
}

/// A drop list that records its clicks for the host, which decides whether
/// the list opens (the counts are asked for first).
#[derive(Debug)]
pub struct DistrictBar {
    list: DropList,
    keys: Vec<StringKey>,
    clicked: bool,
}

impl DistrictBar {
    /// A list over `keys`, showing `selected`.
    #[must_use]
    pub fn new(keys: Vec<StringKey>, selected: usize) -> Self {
        Self {
            list: DropList::new(items(&keys), TextSource::None, selected),
            keys,
            clicked: false,
        }
    }

    /// Fills the list again when the entries changed (the chosen item keeps
    /// its slot), else sets only the selection.
    pub fn set_entries(&mut self, keys: &[StringKey], selected: usize) {
        if self.keys == keys {
            self.list.set_selected(selected);
            return;
        }
        self.keys = keys.to_vec();
        self.list.set_items(items(keys), selected);
    }

    /// The entries' texts.
    #[must_use]
    pub fn keys(&self) -> &[StringKey] {
        &self.keys
    }

    /// The chosen entry.
    #[must_use]
    pub fn selected(&self) -> usize {
        self.list.selected()
    }

    /// A click since the last call.
    pub fn take_clicked(&mut self) -> bool {
        std::mem::take(&mut self.clicked)
    }
}

impl Control for DistrictBar {
    fn kind(&self) -> &'static str {
        "district_bar"
    }

    fn text_source(&self) -> TextSource {
        self.list.text_source()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.list.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if self.list.event(view, ev).is_some() {
            self.clicked = true;
        }
        None
    }
}

/// Whether `bar`'s list is open.
#[must_use]
pub fn list_open(tree: &Tree, bar: FrameId) -> bool {
    tree.popup_of(bar).is_some()
}

/// Opens `bar`'s list under it (above when it does not fit),
/// at the drop list's offsets (`drop_list::route`'s open).
pub fn open_list(tree: &mut Tree, bar: FrameId) {
    let Some(popup) = tree
        .control_mut::<DistrictBar>(bar)
        .map(|b| (b.list.popup(bar), b.list.len()))
    else {
        return;
    };
    let Some(rect) = tree.abs_rect(bar) else {
        return;
    };
    let (popup, count) = popup;
    let size = drop_list::list_size(rect, count);
    if let Some(open) = tree.open_popup(bar, size, Box::new(popup)) {
        let above = tree.abs_rect(open).is_some_and(|r| r.y < rect.y);
        tree.set_rect(open, drop_list::list_rect(rect, size, above));
    }
}

/// Closes `bar`'s list.
pub fn close_list(tree: &mut Tree, bar: FrameId) {
    if let Some(open) = tree.popup_of(bar) {
        tree.close_popup(open);
    }
}

/// The row picked in `bar`'s open list since the last call (the list then
/// closes and the bar shows it).
pub fn take_pick(tree: &mut Tree, bar: FrameId) -> Option<usize> {
    let open = tree.popup_of(bar)?;
    let picked = tree.control_mut::<DropListPopup>(open)?.take_picked()?;
    tree.close_popup(open);
    if let Some(b) = tree.control_mut::<DistrictBar>(bar) {
        b.list.set_selected(picked);
    }
    Some(picked)
}

/// The bar's click since the last call.
pub fn take_click(tree: &mut Tree, bar: FrameId) -> bool {
    tree.control_mut::<DistrictBar>(bar)
        .is_some_and(DistrictBar::take_clicked)
}

/// Sets `bar`'s entries and selection.
pub fn set_entries(tree: &mut Tree, bar: FrameId, keys: &[StringKey], selected: usize) {
    if let Some(b) = tree.control_mut::<DistrictBar>(bar) {
        b.set_entries(keys, selected);
    }
}

/// The drop list's native size for its entries' widest one-line width
/// `widest`.
#[must_use]
pub fn native_size(tree: &Tree, widest: Unit) -> [Unit; 2] {
    let scale = *tree.scale();
    let h = super::screens::char_select::text_height(u32::MAX, &scale);
    drop_list::drop_list_native(widest, h)
}

/// The widest one-line text of `keys`, `None` while one has not landed.
pub fn widest(tree: &Tree, res: &mut Resources, keys: &[StringKey]) -> Option<Unit> {
    let scale = *tree.scale();
    keys.iter()
        .map(|&k| {
            super::measure::label_size(
                res,
                &scale,
                &LabelText::Client(TextSlot::new(k)),
                &[],
                super::measure::Measure::line(u32::MAX),
            )
            .map(|s| s[0])
        })
        .collect::<Option<Vec<Unit>>>()
        .and_then(|w| w.into_iter().reduce(Unit::max))
}

/// A frame that draws nothing (around the HUD window's list).
#[derive(Debug)]
struct Holder;

impl Control for Holder {
    fn kind(&self) -> &'static str {
        "district"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The HUD's `District` window.
#[derive(Debug)]
pub struct DistrictWindow {
    /// The window's frame (`"District"`).
    pub frame: FrameId,
    /// Its drop list.
    pub bar: FrameId,
}

impl DistrictWindow {
    /// Opens the window at `[GmView] District`'s place (`0,0`, locked
    /// top-left), its list empty.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let [w, h] = native_size(tree, 0.0);
        let rect = Rect::new(HUD_RECT.x, HUD_RECT.y, w.min(HUD_RECT.w), h);
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(rect, Box::new(Holder)),
            super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
        );
        tree.set_identity(frame, Some(HUD_CODE), Some(HUD_NAME));
        // Its saved row.
        tree.set_hud_key(frame, super::layout::hud::DISTRICT);
        let bar = tree.add(
            frame,
            FrameSpec::new(
                Rect::new(0.0, 0.0, rect.w, rect.h),
                Box::new(DistrictBar::new(Vec::new(), 0)),
            ),
        );
        tree.set_identity(bar, Some(0), None);
        // Hidden until its entries are measured ([`Self::size_to`]), never
        // shown at a stand-in width.
        tree.set_visible(frame, false);
        Self { frame, bar }
    }

    /// Sizes the window to the list's native size: the frame
    /// `min(native w, 500)` × native h, the list at its native width;
    /// shown from the first measured size.
    pub fn size_to(&self, tree: &mut Tree, native: [Unit; 2]) {
        let Some(rect) = tree.rect(self.frame) else {
            return;
        };
        tree.set_visible(self.frame, true);
        let w = native[0].min(HUD_RECT.w);
        if (rect.w - w).abs() > f32::EPSILON || (rect.h - native[1]).abs() > f32::EPSILON {
            // Anchored: a new position, kept against the top-left edges.
            let screen = tree.rect(tree.root()).unwrap_or_default();
            let at = Rect::new(rect.x, rect.y, w, native[1]);
            tree.set_position(
                self.frame,
                super::layout::FramePosition::from_rect(
                    at,
                    [screen.w, screen.h],
                    super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
                ),
            );
            tree.set_rect(self.bar, Rect::new(0.0, 0.0, w, native[1]));
        }
    }

    /// Removes the window (and its list).
    pub fn close(self, tree: &mut Tree) {
        close_list(tree, self.bar);
        tree.remove(self.frame);
    }
}
