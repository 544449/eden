//! The drop list: the bar ([`DropList`]),
//! its open list [`DropListPopup`], and [`route`] between them.
//!
//! - Drop list bar: nine-slice `{128, 32}`. The art is
//!   134715 while the list is open, else 134713 when
//!   enabled and 300838 when disabled. The arrow is part of the art. Hover is
//!   134700 drawn modulate-2x, over the bar inset by 3. The text
//!   inset is `{14, 9, 36, 11}`, y-up `{l, b, r, t}`. The label is centred
//!   vertically, with a hard shadow, white or
//!   `0xffa0a0a0` disabled.
//! - The open list: body 134714 nine-slice `{32, 32}`, text inset
//!   `{4, 4, 4, 2}`. A row's colour is `0xfff0f0f0`, `0xffa0a0a0` disabled, or
//!   `0xffffeab8` (the list's selected row), with a hard shadow.
//!   The selected row (the drop list's value at open, then the row
//!   last under the pointer) gets the selection art: the row rect
//!   grown `{3, 1, 5, 1}`, then 2 on every side, 16×16 nine-slice 122681
//!   (selected only; 122679 = highlighted only, 122683 = both).

use std::borrow::Cow;
use std::cell::Cell;

use super::check_box::CHECK_GAP;
use super::{
    GREY, Rows, WHITE, contains, draw_check_rows, draw_rows, inset, label_in, rows_height, to_unit,
};
use crate::game::measure::{self, Measure};
use crate::game::skin;
use crate::game::text::{LabelText, effect};
use crate::game::tree::input::{Swipe, Swipes};
use crate::game::widgets::button::ButtonState;
use crate::game::widgets::scroll_view::ScrollView;
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameView, KeyEvent, KeyOutcome, Notify, Rect,
    Resources, TextSource, Tree, UiKey, UiScale, Unit,
};

// ---- drop list ----------------------------------------------------------------

/// Bar art, enabled.
pub const DROP_BAR: u32 = 134_713;
/// Bar art, disabled.
pub const DROP_BAR_DISABLED: u32 = 300_838;
/// Bar art while the list is open.
pub const DROP_BAR_OPEN: u32 = 134_715;
/// The open list's body.
pub const DROP_LIST_BODY: u32 = 134_714;
/// Row selection art by two flags: `[highlighted-only, selected,
/// both]` = `[122679, 122681, 122683]`. The rect is grown by 2 on every side; neither flag adds
/// nothing.
pub const SELECTION: [u32; 3] = [122_679, 122_681, 122_683];

/// The [`SELECTION`] art for the two flags, `None` when neither is set.
pub fn selection_art(selected: bool, highlighted: bool) -> Option<u32> {
    match (selected, highlighted) {
        (false, false) => None,
        (false, true) => Some(SELECTION[0]),
        (true, false) => Some(SELECTION[1]),
        (true, true) => Some(SELECTION[2]),
    }
}

/// Draws the [`SELECTION`] art for the two flags over `rect` (frame units)
/// grown by 2, as the client does.
pub fn draw_selection(
    out: &mut DrawList,
    res: &mut Resources,
    rect: Rect,
    scale: &UiScale,
    selected: bool,
    highlighted: bool,
) {
    const GROW: Unit = 2.0;
    let Some(art) = selection_art(selected, highlighted) else {
        return;
    };
    let grown = Rect::new(
        rect.x - GROW,
        rect.y - GROW,
        rect.w + 2.0 * GROW,
        rect.h + 2.0 * GROW,
    );
    skin::nine_slice(out, res, art, grown, scale, [0xff; 4], Blend::Alpha);
}

/// The bar's text inset, y-up `{l, b, r, t}`.
pub const DROP_BAR_BORDER: [Unit; 4] = [14.0, 9.0, 36.0, 11.0];
/// The list's text inset, y-up `{l, b, r, t}`.
pub const DROP_LIST_BORDER: [Unit; 4] = [4.0, 4.0, 4.0, 2.0];
/// A row's text colours: normal, disabled, selected.
pub const ROW_COLOURS: [[u8; 4]; 3] = [[0xf0, 0xf0, 0xf0, 0xff], GREY, [0xff, 0xea, 0xb8, 0xff]];
/// Row pitch in frame units at the default scale: a row is its text's height,
/// at least the default text height, one Body line
/// (12); every row after the first adds a row spacing of 2.
/// At other scales it differs by the line.
pub const ROW_PITCH: Unit = 14.0;
/// The row spacing the first row does not have (see [`ROW_PITCH`]).
pub const ROW_SPACING: Unit = 2.0;
/// The rows' margins inside the list's client
/// rect, top-down `[left, top, right, bottom]`. Each row starts at x = left and
/// y + top; the list's native size adds left + right to the width and top +
/// bottom to the height. So a row's text
/// starts 4 + 4 in from the list's edge.
pub const LIST_ROW_MARGINS: [Unit; 4] = [4.0, 2.0, 4.0, 2.0];
/// The drop list's native size for its items' widest
/// one-line text `widest` and the default text height `h`:
/// at least `{h, h}`, the width raised to each item's text, plus the bar's
/// client border
/// ([`DROP_BAR_BORDER`]): 32 high at the default scale.
#[allow(
    clippy::many_single_char_names,
    reason = "the border's l, b, r, t and h"
)]
pub fn drop_list_native(widest: Unit, h: Unit) -> [Unit; 2] {
    let [l, b, r, t] = DROP_BAR_BORDER;
    [widest.max(h) + l + r, h + b + t]
}

/// The bar's text rect: inside [`DROP_BAR_BORDER`]. The border's 11 over 9
/// puts the text 1 unit below the middle of the client's 32-unit bar;
/// under the toolbox look (bars as short as 20, centred text) the rect
/// keeps only the border's sides and the label centres on the bar (Eden's).
pub fn bar_text_rect(bar: Rect, toolbox_look: bool) -> Rect {
    let client = inset(bar, DROP_BAR_BORDER);
    if toolbox_look {
        Rect {
            y: bar.y,
            h: bar.h,
            ..client
        }
    } else {
        client
    }
}

/// The list's offsets from the bar, `{4, −4, 5, −5}`: x
/// from the bar's left + 4, width the bar's − 4 − 4, and the list's top 5
/// units ABOVE the bar's bottom edge (it overlaps the bar). When it does not
/// fit below, its bottom sits 5 below the bar's top instead.
pub const LIST_OFFSETS: [Unit; 4] = [4.0, -4.0, 5.0, -5.0];

/// The open list's size for a bar and `count` rows: the bar's width less the
/// two x offsets, and the rows (no spacing above the first) plus the text
/// inset.
pub fn list_size(bar: Rect, count: usize) -> [Unit; 2] {
    let rows = Unit::from(u16::try_from(count).unwrap_or(u16::MAX));
    let [_, bottom, _, top] = DROP_LIST_BORDER;
    let [dl, dr, _, _] = LIST_OFFSETS;
    let [_, mt, _, mb] = LIST_ROW_MARGINS;
    let body = (rows * ROW_PITCH - ROW_SPACING).max(0.0);
    [bar.w - dl + dr, top + mt + body + mb + bottom]
}

/// The open list's rect under `bar` (or above it when `above`), absolute
/// frame units.
pub fn list_rect(bar: Rect, size: [Unit; 2], above: bool) -> Rect {
    let [dl, _, dy_below, dy_above] = LIST_OFFSETS;
    let y = if above {
        bar.y - dy_above - size[1]
    } else {
        bar.y + bar.h - dy_below
    };
    Rect {
        x: bar.x + dl,
        y,
        w: size[0],
        h: size[1],
    }
}

/// Where an open list of `size` goes for `bar` on a
/// screen `screen_h` tall: below the bar ([`list_rect`]) when it fits there,
/// else above when it fits there, else on the side with more room, cut to
/// it (its rows then scroll, as a height-capped list's do).
/// The size, and whether above.
pub fn list_place(bar: Rect, size: [Unit; 2], screen_h: Unit) -> ([Unit; 2], bool) {
    let [_, _, dy_below, dy_above] = LIST_OFFSETS;
    let below = (screen_h - (bar.y + bar.h - dy_below)).max(0.0);
    let above = (bar.y - dy_above).max(0.0);
    let [w, h] = size;
    if h <= below {
        ([w, h], false)
    } else if h <= above {
        ([w, h], true)
    } else if below >= above {
        ([w, below], false)
    } else {
        ([w, above], true)
    }
}

/// Row `i`'s text rect inside a list rect.
pub fn row_rect(list: Rect, i: usize) -> Rect {
    let body = inset(list, DROP_LIST_BORDER);
    let [ml, mt, mr, _] = LIST_ROW_MARGINS;
    let i = Unit::from(u16::try_from(i).unwrap_or(u16::MAX));
    Rect {
        x: body.x + ml,
        y: body.y + mt + i * ROW_PITCH,
        w: (body.w - ml - mr).max(0.0),
        h: ROW_PITCH - ROW_SPACING,
    }
}

/// The row under `p` (absolute frame units), if any: a row's extent takes
/// the spacing above it.
pub fn row_at(list: Rect, count: usize, p: [Unit; 2]) -> Option<usize> {
    (0..count).find(|&i| {
        let r = row_rect(list, i);
        let above = if i == 0 { 0.0 } else { ROW_SPACING };
        contains(Rect::new(r.x, r.y - above, r.w, r.h + above), p)
    })
}

/// A row's text colour: `0xffffeab8` for the list's selected row, else
/// `0xfff0f0f0`, or `0xffa0a0a0` disabled. The drop
/// list's selection is the hovered row once the pointer has moved
/// ([`DropListPopup`]), so the current value's row shows white then, as the
/// client shows it.
pub fn row_colour(enabled: bool, selected: bool) -> [u8; 4] {
    if selected {
        ROW_COLOURS[2]
    } else if enabled {
        ROW_COLOURS[0]
    } else {
        ROW_COLOURS[1]
    }
}

/// The selection art's rect for a row: grown `{3, 1, 5, 1}` (y-up
/// `{l, b, r, t}`), then 2 on every side.
pub fn selection_rect(row: Rect) -> Rect {
    Rect {
        x: row.x - 5.0,
        y: row.y - 3.0,
        w: row.w + 12.0,
        h: row.h + 6.0,
    }
}

/// The drop list's bar, showing the chosen item. Clicking it opens
/// a [`DropListPopup`] under it through [`route`].
#[derive(Debug)]
pub struct DropList {
    items: Vec<LabelText>,
    source: TextSource,
    selected: usize,
    pointer: ButtonState,
    /// The `(item, its text generation)` last drawn, and the bar's text
    /// generation, which moves whenever that pair does. While glyph bands
    /// were kept by it, two items of equal length shared one and the bar
    /// kept the old item's text; `BandKey` holds the text now.
    shown: Cell<Option<(usize, u32)>>,
    band: Cell<u32>,
    /// A drop list of check boxes ([`Self::flags`]).
    multi: Option<Multi>,
    /// Each item's icon in the open list
    /// ([`Self::with_icons`]); empty: none.
    icons: Vec<ItemIcon>,
    /// The open list's height cap ([`Self::with_max_height`]).
    max_height: Option<Unit>,
    /// Its open list's rows drag to a new place ([`Self::with_reorder`]),
    /// and the last drag, `(from, to)`, until taken.
    reorder: bool,
    moved: Option<(usize, usize)>,
}

/// An open list row's icon, an image file and
/// its cell (`None`: no icon, the text at the row's left).
pub type ItemIcon = Option<(u32, skin::ImageCell)>;

/// A [`DropList`] of check boxes, GWToolbox's
/// `ImGui::MultiSelectCombo` (`ImGuiAddons.cpp` 187): the bar shows the
/// chosen items joined by ", " ("None" for none), a click on a row of the
/// open list flips its box and leaves the list open
/// (`ImGuiSelectableFlags_NoAutoClosePopups`). **OURS**: the client has no
/// such control; built from its drop list, list rows and check box art.
#[derive(Debug)]
struct Multi {
    /// The chosen items, item `i` bit `i`.
    bits: u32,
    /// The bar's text with nothing chosen.
    none: LabelText,
}

impl DropList {
    /// A drop list of check boxes over `items` (at
    /// most 32), `bits` chosen; `none` is the bar's text with none.
    pub fn flags(
        items: Vec<impl Into<LabelText>>,
        source: TextSource,
        bits: u32,
        none: impl Into<LabelText>,
    ) -> Self {
        Self {
            multi: Some(Multi {
                bits,
                none: none.into(),
            }),
            ..Self::new(items, source, 0)
        }
    }

    /// The chosen items' bits of a drop list of check
    /// boxes; `None` for a plain one.
    pub fn checks(&self) -> Option<u32> {
        self.multi.as_ref().map(|m| m.bits)
    }

    /// The bar's text of a drop list of check boxes,
    /// the chosen items' runs joined by ", ", and its band generation;
    /// `None` while an item's string is pending.
    fn flags_text<'a>(
        &'a self,
        multi: &'a Multi,
        res: &mut Resources,
    ) -> Option<(Cow<'a, LabelText>, u32)> {
        let mut rich = eden_client::ui_art::RichText::default();
        let mut generation = multi.bits;
        for (i, item) in self.items.iter().enumerate().take(32) {
            if multi.bits & (1 << i) == 0 {
                continue;
            }
            let (now, g) = item.resolve(res)?;
            if !rich.runs.is_empty() {
                rich.runs
                    .extend(eden_client::ui_art::RichText::from_text(", ").runs);
            }
            rich.runs.extend(now.rich().runs.iter().cloned());
            generation = generation.wrapping_mul(31).wrapping_add(g);
        }
        if rich.runs.is_empty() {
            let (_, g) = multi.none.resolve(res)?;
            return Some((Cow::Borrowed(&multi.none), g));
        }
        Some((Cow::Owned(LabelText::Authored(rich)), generation))
    }
    /// A drop list over `items`, showing `selected`. Each item is an
    /// authored [`RichText`](crate::game::ui_art::RichText) or a client string
    /// ([`LabelText::client`]), which draws nothing while pending.
    pub fn new(items: Vec<impl Into<LabelText>>, source: TextSource, selected: usize) -> Self {
        Self {
            items: items.into_iter().map(Into::into).collect(),
            source,
            selected,
            pointer: ButtonState::default(),
            shown: Cell::new(None),
            band: Cell::new(0),
            multi: None,
            icons: Vec::new(),
            max_height: None,
            reorder: false,
            moved: None,
        }
    }

    /// A press on one row of the open list and a release on another moves
    /// the row there (GWToolbox's rule table drag, `ImGui::BeginDragDropSource`
    /// on a row): the list closes and the move waits in
    /// [`Self::take_moved`]; a release on the pressed row picks it as
    /// before. **OURS**: the client's drop list has no drag.
    #[must_use]
    pub const fn with_reorder(mut self) -> Self {
        self.reorder = true;
        self
    }

    /// The last drag of its open list's rows, `(from, to)`, once.
    pub const fn take_moved(&mut self) -> Option<(usize, usize)> {
        self.moved.take()
    }

    /// Each item's icon, drawn in the open list
    /// as a row-high square before its text (GWToolbox's hero combo:
    /// `ImGui::Image` then `SameLine` before each `Selectable`, `TeamBuild.cpp`
    /// 1107-1113). The bar shows the text only, as GWToolbox's preview.
    #[must_use]
    pub fn with_icons(mut self, icons: Vec<ItemIcon>) -> Self {
        self.icons = icons;
        self
    }

    /// Caps the open list's whole height (border and margins included) at
    /// `h` frame units; longer lists scroll. Without it the list is as tall
    /// as its rows, cut only by the screen.
    #[must_use]
    pub fn with_max_height(mut self, h: Unit) -> Self {
        self.max_height = Some(h);
        self
    }

    /// The open list's size for `bar`: [`list_size`], or under a
    /// [`Self::with_max_height`] cap the most whole rows that fit it (at
    /// least one).
    pub fn open_size(&self, bar: Rect) -> [Unit; 2] {
        let full = list_size(bar, self.len());
        match self.max_height {
            Some(m) if full[1] > m => {
                let rows = (1..self.len())
                    .rev()
                    .find(|&n| list_size(bar, n)[1] <= m + 1e-5)
                    .unwrap_or(1);
                list_size(bar, rows)
            }
            _ => full,
        }
    }

    /// The bar's band generation for the chosen item at text generation
    /// `generation` (see `shown`).
    fn band_generation(&self, generation: u32) -> u32 {
        self.band_for(self.selected, generation)
    }

    /// The bar's band generation for the text `(key, generation)` (see
    /// `shown`).
    fn band_for(&self, key: usize, generation: u32) -> u32 {
        let now = Some((key, generation));
        if self.shown.get() != now {
            self.shown.set(now);
            self.band.set(self.band.get().wrapping_add(1));
        }
        self.band.get()
    }

    /// The chosen item.
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Chooses an item (ignored past the end).
    pub fn set_selected(&mut self, i: usize) {
        if i < self.items.len() {
            self.selected = i;
        }
    }

    /// Replaces the items, `selected` chosen.
    pub fn set_items(&mut self, items: Vec<impl Into<LabelText>>, selected: usize) {
        let mut items: Vec<LabelText> = items.into_iter().map(Into::into).collect();
        // The bar keeps the chosen item's text until the new one lands (the
        // `strings` module doc's hold).
        let mut old = std::mem::take(&mut self.items);
        if self.selected < old.len()
            && let LabelText::Client(prev) = old.swap_remove(self.selected)
            && let Some(LabelText::Client(slot)) = items.get_mut(selected)
        {
            let key = slot.key();
            *slot = crate::game::strings::TextSlot::renew(Some(prev), key);
        }
        self.items = items;
        self.selected = selected;
        self.shown.set(None);
    }

    /// How many items it has.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Item `i`'s label (tests).
    #[cfg(test)]
    pub(crate) fn item(&self, i: usize) -> Option<&LabelText> {
        self.items.get(i)
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The list this drop list opens.
    pub fn popup(&self, owner: FrameId) -> DropListPopup {
        DropListPopup {
            items: self.items.clone(),
            owner,
            track: Cell::new(
                (self.multi.is_none() && self.selected < self.items.len()).then_some(self.selected),
            ),
            picked: None,
            state: ButtonState::default(),
            checks: self.checks(),
            icons: self.icons.clone(),
            scroll: {
                let mut scroll = ScrollView::new(rows_height(self.items.len()));
                #[expect(clippy::cast_possible_truncation, reason = "a small constant")]
                scroll.set_increment(ROW_PITCH as i32);
                scroll
            },
            need_w: Cell::new(0.0),
            above: false,
            reorder: self.reorder,
            pressed: None,
            moved: None,
        }
    }
}

impl Control for DropList {
    fn kind(&self) -> &'static str {
        "drop_list"
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let scale = view.scale;
        let art = if view.popup_open {
            DROP_BAR_OPEN
        } else if view.enabled {
            DROP_BAR
        } else {
            DROP_BAR_DISABLED
        };
        skin::nine_slice(out, res, art, view.rect, scale, WHITE, Blend::Alpha);
        // The hover overlay follows the hover state alone (no enabled test).
        if view.hovered {
            let r = view.rect;
            let hot = Rect {
                x: r.x + 3.0,
                y: r.y + 3.0,
                w: r.w - 6.0,
                h: r.h - 6.0,
            };
            skin::image(
                out,
                res,
                crate::game::widgets::button::HOVER,
                None,
                hot,
                scale,
                WHITE,
                Blend::Mod2x,
            );
        }
        let colour = if view.enabled { WHITE } else { GREY };
        // A drop list of check boxes shows the chosen.
        if let Some(multi) = &self.multi {
            if let Some((text, generation)) = self.flags_text(multi, res) {
                let client = bar_text_rect(view.rect, out.toolbox_look());
                let key = usize::try_from(multi.bits).unwrap_or(usize::MAX);
                label_in(
                    out,
                    res,
                    &text,
                    view,
                    client,
                    effect::SHADOW,
                    colour,
                    Some(client),
                    |_| self.band_for(key, generation),
                );
            }
            return;
        }
        if let Some(item) = self.items.get(self.selected) {
            // The client rect (`DROP_BAR_BORDER`, right 36 = the arrow) is also
            // the clip: the text stops at the arrow and is never shortened
            // (no ellipsis). A deviation: the client lets a drop list's text run
            // on.
            let client = bar_text_rect(view.rect, out.toolbox_look());
            label_in(
                out,
                res,
                item,
                view,
                client,
                effect::SHADOW,
                colour,
                Some(client),
                |g| self.band_generation(g),
            );
        }
    }

    /// A click (release inside) asks [`route`] to open or close the list.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.pointer
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }

    /// Key down. Down / Right: list open, the next item
    /// (stops at the last); closed, the list opens. Up / Left: list open, the
    /// previous item (stops at the first);
    /// closed, nothing. A moved item is the value at once:
    /// [`Notify::Selected`], which [`route`] turns into the value
    /// notify. Enter with the list open closes it. The typed search over the
    /// item names is not built.
    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        if !ev.pressed || !view.enabled {
            return KeyOutcome::Ignored;
        }
        let next = match (ev.key, view.popup_open) {
            (UiKey::Down | UiKey::Right, true) => self
                .selected
                .saturating_add(1)
                .min(self.items.len().saturating_sub(1)),
            (UiKey::Up | UiKey::Left, true) => self.selected.saturating_sub(1),
            // [`route`]'s toggle: opens the closed list, closes the open one.
            (UiKey::Down | UiKey::Right, false) | (UiKey::Enter, true) => {
                return KeyOutcome::Consumed(Some(Notify::Activated(view.id)));
            }
            _ => return KeyOutcome::Ignored,
        };
        if next == self.selected {
            return KeyOutcome::Consumed(None);
        }
        self.selected = next;
        let index = u32::try_from(next).unwrap_or(u32::MAX);
        KeyOutcome::Consumed(Some(Notify::Selected { id: view.id, index }))
    }
}

/// The open list of a [`DropList`], a popup frame, its selection set to the
/// drop list's value.
/// The selection moves to the
/// row under the pointer on every move; off the rows it stays. The list draws
/// its one selected row with
/// the selected-only [`SELECTION`] art and the selected
/// text colour ([`row_colour`]); there is no separate hover art.
#[derive(Debug)]
pub struct DropListPopup {
    items: Vec<LabelText>,
    owner: FrameId,
    /// The list's selection.
    track: Cell<Option<usize>>,
    picked: Option<usize>,
    state: ButtonState,
    /// A drop list of check boxes' chosen bits.
    checks: Option<u32>,
    /// Each row's icon ([`DropList::with_icons`]).
    icons: Vec<ItemIcon>,
    /// The rows' scroll when the list is cut to the
    /// screen (the list keeps its own
    /// bar; Eden's rows scroll as [`ListBox`]'s, one row a step).
    scroll: ScrollView,
    /// A check menu's width for its labels, from
    /// its last draw ([`Self::check_width`]; 0 before).
    need_w: Cell<Unit>,
    /// Opened above its bar ([`list_place`]): the art is drawn flipped, so
    /// its border edge is on top and its plain edge sits under the bar.
    above: bool,
    /// Rows drag ([`DropList::with_reorder`]): the row pressed, and a
    /// drag released on another row, `(from, to)`.
    reorder: bool,
    pressed: Option<usize>,
    moved: Option<(usize, usize)>,
}

impl DropListPopup {
    /// Its client border: [`DROP_LIST_BORDER`], top and bottom swapped when
    /// it opened above its bar.
    fn border(&self) -> [Unit; 4] {
        let [l, b, r, t] = DROP_LIST_BORDER;
        if self.above {
            [l, t, r, b]
        } else {
            [l, b, r, t]
        }
    }

    /// [`Self::rows_rect`], for the widget tests.
    #[cfg(test)]
    pub(crate) fn rows_rect_for_test(&self, rect: Rect) -> Rect {
        self.rows_rect(rect)
    }

    /// Opened above its bar (set before [`Self::fit`]).
    pub fn set_above(&mut self, above: bool) {
        self.above = above;
    }

    /// The list's body at `rect`: inside its client border, where the rows
    /// scroll and the bar stands.
    fn body(&self, rect: Rect) -> Rect {
        inset(rect, self.border())
    }

    /// The rect the rows are laid from ([`row_rect`]) in a list at `rect`:
    /// scrolled, and left of the bar while it shows.
    fn rows_rect(&self, rect: Rect) -> Rect {
        let body = self.body(rect);
        let cut = body.w - self.scroll.content_rect(body).w;
        // `row_rect` insets by the downward border; a list opened above has
        // the thicker edge on top.
        let shift = self.border()[3] - DROP_LIST_BORDER[3];
        Rect::new(
            rect.x,
            rect.y + shift + self.scroll.content_offset()[1],
            (rect.w - cut).max(0.0),
            rect.h,
        )
    }

    /// The owner's layout: the scroll fitted to a
    /// list at `rect`, the current row scrolled into view.
    pub fn fit(&mut self, rect: Rect) {
        let body = self.body(rect);
        self.scroll.fit(body);
        let Some(row) = self.track.get() else {
            return;
        };
        let [_, mt, _, mb] = LIST_ROW_MARGINS;
        let i = Unit::from(u16::try_from(row).unwrap_or(u16::MAX));
        let top = i * ROW_PITCH;
        let bottom = top + mt + ROW_PITCH - ROW_SPACING + mb;
        let pos = to_unit(self.scroll.pos());
        #[expect(clippy::cast_possible_truncation, reason = "frame units")]
        if top < pos {
            self.scroll.set_pos(top.floor() as i32);
        } else if bottom > pos + body.h {
            self.scroll.set_pos((bottom - body.h).ceil() as i32);
        }
    }

    /// The view of the list's body (the rows' scroll) for a list at `view`.
    fn body_view<'a>(&self, view: &FrameView<'a>) -> FrameView<'a> {
        FrameView {
            rect: self.body(view.rect),
            ..*view
        }
    }
    /// The boxes' bits of a drop list of check boxes'
    /// open list.
    pub fn checks(&self) -> Option<u32> {
        self.checks
    }

    /// The drop list it belongs to.
    pub fn owner(&self) -> FrameId {
        self.owner
    }

    /// The row clicked, once.
    pub fn take_picked(&mut self) -> Option<usize> {
        self.picked.take()
    }

    /// A menu of check boxes over `items` (at most
    /// 32; `bits` the ticked ones) that `owner` opens, not a drop list's
    /// list: a pick flips its box and the menu stays open
    /// ([`Self::take_flip`]), as `ImGui`'s table context menu.
    pub fn check_menu(items: Vec<LabelText>, owner: FrameId, bits: u32) -> Self {
        let none = LabelText::Authored(eden_client::ui_art::RichText::default());
        DropList::flags(items, TextSource::Runtime, bits, none).popup(owner)
    }

    /// The row clicked, once, its box flipped.
    pub fn take_flip(&mut self) -> Option<usize> {
        let row = self.picked.take().filter(|&r| r < 32)?;
        self.checks = self.checks.map(|bits| bits ^ (1 << row));
        Some(row)
    }

    /// The width its check rows need: the list's
    /// border and row margins, a box and its gap, the widest label on one
    /// line; `None` while a label's string is pending.
    pub fn check_width(&self, res: &mut Resources, scale: &crate::game::UiScale) -> Option<Unit> {
        let [bl, _, br, _] = DROP_LIST_BORDER;
        let [ml, _, mr, _] = LIST_ROW_MARGINS;
        let mut widest: Unit = 0.0;
        for item in &self.items {
            let [w, _] = measure::label_size(res, scale, item, &[], Measure::line(u32::MAX))?;
            widest = widest.max(w.ceil());
        }
        let glyph = ROW_PITCH - ROW_SPACING;
        Some(bl + ml + glyph + CHECK_GAP + widest + mr + br)
    }

    /// The width its plain rows need: the list's border and row margins and
    /// the widest label on one line; `None` while a label's string is
    /// pending.
    pub fn label_width(&self, res: &mut Resources, scale: &crate::game::UiScale) -> Option<Unit> {
        let [bl, _, br, _] = DROP_LIST_BORDER;
        let [ml, _, mr, _] = LIST_ROW_MARGINS;
        let mut widest: Unit = 0.0;
        for item in &self.items {
            let [w, _] = measure::label_size(res, scale, item, &[], Measure::line(u32::MAX))?;
            widest = widest.max(w.ceil());
        }
        Some(bl + ml + widest + mr + br)
    }

    /// The boxes ticked now (the host's switches).
    pub fn set_checks(&mut self, bits: u32) {
        if self.checks.is_some() {
            self.checks = Some(bits);
        }
    }

    /// The width its last draw measured its labels
    /// to need (0 before its first draw).
    #[must_use]
    pub fn need_w(&self) -> Unit {
        self.need_w.get()
    }

    /// Its height for its rows (as [`list_size`]).
    #[must_use]
    pub fn check_height(&self) -> Unit {
        let [_, bottom, _, top] = DROP_LIST_BORDER;
        top + rows_height(self.items.len()) + bottom
    }

    /// Forces the list's selection, as a pointer move over `row` would: for
    /// scripted captures with no pointer.
    pub fn set_hover(&mut self, row: Option<usize>) {
        self.track.set(row);
    }

    /// The row under the pointer, or with no pointer the selection.
    fn hot_row(&self, view: &FrameView<'_>) -> Option<usize> {
        let content = self.scroll.content_rect(self.body(view.rect));
        view.pointer.map_or(self.track.get(), |p| {
            row_at(self.rows_rect(view.rect), self.items.len(), p).filter(|_| content.hit(p))
        })
    }
}

impl Control for DropListPopup {
    fn kind(&self) -> &'static str {
        "drop_list_popup"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let scale = view.scale;
        // No fill under the body: the client draws only the template, whose
        // interior is nearly opaque.
        skin::nine_slice_flip(
            out,
            res,
            DROP_LIST_BODY,
            view.rect,
            scale,
            WHITE,
            self.above,
        );
        if let Some(row) = self.hot_row(view) {
            self.track.set(Some(row));
        }
        // The rows clip to the body's height (the
        // selection art reaches past a row's sides, inside the frame).
        let [_, bottom, _, top] = self.border();
        let mut clip = inset(view.rect, [0.0, bottom, 0.0, top]).intersect(view.clip);
        let body = self.body(view.rect);
        if self.scroll.shows_bar(body.h) {
            // A row longer than the list ends at the bar, not under it.
            clip.w = (ScrollView::bar_rect(body).x - clip.x).clamp(0.0, clip.w);
        }
        let rows_at = self.rows_rect(view.rect);
        out.with_clip(scale.to_device(clip), |out| {
            let rows_view = FrameView {
                rect: rows_at,
                ..*view
            };
            if let Some(bits) = self.checks {
                draw_check_rows(out, res, &rows_view, &self.items, bits, self.track.get());
                if let Some(w) = self.check_width(res, scale) {
                    self.need_w.set(w);
                }
            } else {
                let rows = Rows {
                    items: &self.items,
                    icons: &self.icons,
                };
                draw_rows(out, res, view, rows, rows_at, self.track.get());
            }
        });
        self.scroll.draw(&self.body_view(view), out, res);
    }

    /// A release on a row picks it: [`route`] applies it to the owner. A
    /// press on the bar scrolls.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let body = self.body_view(view);
        let on_bar = match ev {
            FrameEvent::Press(p) => {
                self.scroll.shows_bar(body.rect.h)
                    && ScrollView::bar_rect(body.rect).hit([view.rect.x + p[0], view.rect.y + p[1]])
            }
            FrameEvent::Drag(_) | FrameEvent::Release { .. } => self.scroll.bar().held().is_some(),
            FrameEvent::Enter | FrameEvent::Leave => false,
        };
        if on_bar {
            let ev = match ev {
                FrameEvent::Press(p) => FrameEvent::Press([
                    p[0] + view.rect.x - body.rect.x,
                    p[1] + view.rect.y - body.rect.y,
                ]),
                other => other,
            };
            return self.scroll.event(&body, ev);
        }
        if self.reorder && matches!(ev, FrameEvent::Press(_)) {
            self.pressed = self.hot_row(view);
        }
        if !self.state.on(ev, view.enabled) {
            if matches!(ev, FrameEvent::Release { .. }) {
                self.pressed = None;
            }
            return None;
        }
        let row = self.hot_row(view);
        if let (Some(from), Some(to)) = (self.pressed.take(), row)
            && from != to
        {
            self.moved = Some((from, to));
            return Some(Notify::Activated(view.id));
        }
        self.picked = row;
        self.picked.map(|_| Notify::Activated(view.id))
    }

    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        self.scroll.on_swipes(&self.body_view(view), p)
    }

    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        self.scroll.on_swipe(&self.body_view(view), ev)
    }

    fn next_tick(&self) -> Option<f32> {
        self.scroll.gliding().then_some(0.0)
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        self.scroll.on_wheel(&self.body_view(view), delta)
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.scroll.on_advance(&self.body_view(view), dt);
        None
    }

    /// As the list control it is.
    fn takes_other_buttons(&self) -> bool {
        true
    }
}

/// `owner`'s open list widened to its longest row, the scroll bar beside it
/// counted, and kept on the screen. **OURS**: the client's list is as wide as
/// its bar and cuts longer rows. Every frame, as a row's text may land late.
pub fn widen_open(tree: &mut Tree, res: &mut Resources, owner: FrameId) {
    let Some(open) = tree.popup_of(owner) else {
        return;
    };
    let (scale, Some(rect)) = (*tree.scale(), tree.rect(open)) else {
        return;
    };
    let need = tree.control_mut::<DropListPopup>(open).and_then(|p| {
        let bar = rect.w - p.rows_rect(rect).w;
        p.label_width(res, &scale).map(|w| w + bar)
    });
    if let Some(need) = need.filter(|&w| w > rect.w + 0.5) {
        let wide = Rect { w: need, ..rect };
        tree.set_rect(
            open,
            crate::game::tree::spec::keep_in_view(wide, scale.screen),
        );
    }
}

/// Drop-list plumbing between the tree and its controls. Call it with every
/// notify from `Tree::input`; it returns the notify to pass on, if any.
///
/// - `Activated(drop list)`: opens its list under it, or closes it if open.
///   Consumed.
/// - `Activated(list)`: a row was picked. The owner takes it and the list
///   closes. `Activated(owner)` is passed on when the value changed.
/// - `Selected` from a drop list (a key moved its value, [`DropList`]'s
///   `key`): the open list's selection follows, and `Activated(owner)` is
///   passed on.
/// - The tree closes a list on a press outside it and on Esc.
pub fn route(tree: &mut Tree, notify: Notify) -> Option<Notify> {
    if let Notify::Selected { id, index } = notify
        && tree.control_mut::<DropList>(id).is_some()
    {
        if let Some(open) = tree.popup_of(id)
            && let Some(popup) = tree.control_mut::<DropListPopup>(open)
        {
            popup.set_hover(usize::try_from(index).ok());
        }
        return Some(Notify::Activated(id));
    }
    let Notify::Activated(id) = notify else {
        return Some(notify);
    };
    if let Some(list) = tree.control_mut::<DropList>(id) {
        let popup = list.popup(id);
        if let Some(open) = tree.popup_of(id) {
            tree.close_popup(open);
        } else if let Some(bar) = tree.abs_rect(id) {
            let want = tree.control_mut::<DropList>(id).map(|l| l.open_size(bar));
            let want = want.unwrap_or_else(|| list_size(bar, 0));
            let (size, above) = list_place(bar, want, tree.scale().screen[1]);
            if let Some(open) = tree.open_popup(id, size, Box::new(popup)) {
                let rect = list_rect(bar, size, above);
                tree.set_rect(open, rect);
                if let Some(p) = tree.control_mut::<DropListPopup>(open) {
                    p.set_above(above);
                    p.fit(rect);
                }
            }
        }
        return None;
    }
    if let Some(popup) = tree.control_mut::<DropListPopup>(id) {
        let owner = popup.owner();
        // A row dragged onto another: the list closes, the move waits on
        // its drop list.
        if let Some(moved) = popup.moved.take() {
            tree.close_popup(id);
            tree.control_mut::<DropList>(owner)?.moved = Some(moved);
            return Some(Notify::Activated(owner));
        }
        let picked = popup.take_picked();
        // A row of a drop list of check boxes flips its
        // box; the list stays open (`NoAutoClosePopups`).
        if let Some(bits) = popup.checks {
            let row = picked.filter(|&r| r < 32)?;
            let bits = bits ^ (1 << row);
            popup.checks = Some(bits);
            let list = tree.control_mut::<DropList>(owner)?;
            if let Some(multi) = list.multi.as_mut() {
                multi.bits = bits;
            }
            return Some(Notify::Activated(owner));
        }
        tree.close_popup(id);
        let list = tree.control_mut::<DropList>(owner)?;
        let row = picked?;
        let changed = row != list.selected();
        list.set_selected(row);
        return changed.then_some(Notify::Activated(owner));
    }
    Some(notify)
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exactly representable fixture values")]
mod tests;
