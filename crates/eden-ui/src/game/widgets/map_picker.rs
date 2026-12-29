//! GWToolbox's map picker (`ImGuiAddons.cpp` `DrawMapPicker` 24-118,
//! `ImGui::MapPicker` 219-249, `ImGuiAddons.h` 71-82): a combo whose open
//! list has a search box ("Search name or ID", an `ImGuiTextFilter`), a
//! "Clear selection" button when it picks several, and the maps as
//! "Name (id)" in the client's language ("Map id" without a name), sorted by
//! that text, then id. One map closes the list; several toggle and keep it
//! open (`ImGuiSelectableFlags_NoAutoClosePopups`).
//!
//! - `BeginCombo(label, preview, HeightLarge)`: [`MapPickerBar`], the drop
//!   list bar showing the preview; a click opens [`MapPickerPopup`] under it
//!   ([`MapPicker::on_notify`]).
//! - The popup at least `300 * FontScale` wide: [`POPUP_MIN_W`] units, else
//!   the bar's width.
//! - `InputTextWithHint("##search", ...)`, focused when the popup appears:
//!   an edit box with that prompt, given the key focus.
//! - `BeginChild("##maps", 12 lines)`, scrolled to the top when the search
//!   changes: [`MapPickerRows`], [`ROWS_SHOWN`] list rows in a scroll view.
//! - `TextDisabled("No matching maps")`: that text in the disabled colour.
//! - The maps listed (a name, not `IsExcludedMapInfo`, not region `Unknown`
//!   or `DevRegion`, unless `include_unavailable_maps`): [`catalog`]
//!   ([`MapRow::available`]), [`PickerSpec::include_unavailable`].
//!
//! **OURS**: the bar and the list wear the client's drop list art (the
//! client has no searchable map list).
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) `ImGuiAddons.cpp`.

use std::cell::RefCell;
use std::sync::Arc;

use eden_client::eden_text::{EdenText, resolve};
use eden_client::ui_art::RichText;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::{Language, StringKey};

use super::button::{Button, ButtonSkin, ButtonState};
use super::drop_list::{
    DROP_LIST_BODY, DropList, ROW_PITCH, row_at, row_colour, row_rect, selection_art,
    selection_rect,
};
use super::edit_box::EditBox;
use super::scroll_view::ScrollView;
use super::{GREY, WHITE, label, rows_height};
use crate::game::skin;
use crate::game::strings::{StringState, plain_text};
use crate::game::text::{LabelText, effect};
use crate::game::tree::input::{Swipe, Swipes};
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, KeyEvent, KeyOutcome,
    Notify, Rect, Resources, TextSource, Tree, Unit,
};

/// GWCA `MapID::Count`: ids `1..MAP_COUNT` are listed.
pub const MAP_COUNT: u32 = 0x373;
/// GWCA `RegionType::Unknown` and `DevRegion`.
const UNKNOWN_REGION: u32 = 20;
const DEV_REGION: u32 = 21;
/// `IsExcludedMapInfo`: `placeholder_map_name_id`, `bogus_area_info_flags`
/// (both bits) and `debug_area_info_flag`.
const PLACEHOLDER_NAME: u32 = 0x3;
const BOGUS_FLAGS: u32 = 0x0500_0000;
const DEBUG_FLAG: u32 = 0x8000_0000;
/// `SetNextWindowSizeConstraints(300 * FontScale, 0)`.
pub const POPUP_MIN_W: Unit = 300.0;
/// `GetTextLineHeightWithSpacing() * 12`: the list's rows.
pub const ROWS_SHOWN: usize = 12;
/// The popup's padding and the gap between its parts (**OURS**).
const PAD: Unit = 6.0;
/// The search box's and the Clear button's heights (**OURS**).
const SEARCH_H: Unit = 20.0;
const CLEAR_H: Unit = 22.0;
const CLEAR_W: Unit = 120.0;
/// The gap before a bar's label (`ItemInnerSpacing`, **OURS**).
const LABEL_GAP: Unit = 4.0;
/// `ShowHelp`'s "(?)" width (**OURS**).
pub const HELP_W: Unit = 18.0;

/// One map of the catalog: its id, its name string id (0: none) and whether
/// a picker without `include_unavailable_maps` lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapRow {
    /// `MapID`.
    pub id: u32,
    /// The area's `name_id` (0: none).
    pub name: u32,
    /// Listed by default.
    pub available: bool,
}

/// Every map `1..MAP_COUNT`, shared by the pickers.
pub type MapCatalog = Arc<[MapRow]>;

/// The catalog from the exe's area table: a row past the table has no name
/// and is not available.
#[must_use]
pub fn catalog(missions: &MissionNames) -> MapCatalog {
    (1..MAP_COUNT)
        .map(|id| {
            let m = u16::try_from(id).unwrap_or(u16::MAX);
            let name = missions.name_id(m).unwrap_or(0);
            let available = missions
                .kind_flags(m)
                .is_some_and(|(kind, flags)| available(name, kind, flags));
            MapRow {
                id,
                name,
                available,
            }
        })
        .collect()
}

/// `DrawMapPicker`'s default filter for an area with name `name`, region
/// type `kind` and `flags`: a name, not `IsExcludedMapInfo`, not region
/// `Unknown` or `DevRegion`.
#[must_use]
pub const fn available(name: u32, kind: u32, flags: u32) -> bool {
    name != 0
        && name != PLACEHOLDER_NAME
        && flags & BOGUS_FLAGS != BOGUS_FLAGS
        && flags & DEBUG_FLAG == 0
        && kind != UNKNOWN_REGION
        && kind != DEV_REGION
}

/// `MapPickerOptions` and which `MapPicker` overload: one map or several.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickerSpec {
    /// The `std::vector` overload: several maps.
    pub multi: bool,
    /// `none_label` (one map: a "\<none> (0)" row first).
    pub none_label: Option<EdenText>,
    /// `any_label` (several: a row that clears them).
    pub any_label: Option<EdenText>,
    /// `preview_label` (one map, none chosen).
    pub preview_label: Option<EdenText>,
    /// `include_unavailable_maps`.
    pub include_unavailable: bool,
}

impl PickerSpec {
    /// Info's "Lookup Map" and the String Decoder's "Map"
    /// (`{.none_label = nullptr, .include_unavailable_maps = true}`).
    pub const ANY_MAP_ID: Self = Self {
        multi: false,
        none_label: None,
        any_label: None,
        preview_label: None,
        include_unavailable: true,
    };
    /// A hotkey's "Include maps" / "Exclude maps" (the defaults, several).
    pub const SEVERAL: Self = Self {
        multi: true,
        none_label: Some(EdenText::MapPickerAnyMap),
        any_label: None,
        preview_label: None,
        include_unavailable: false,
    };
}

/// What a list row stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowValue {
    /// A map.
    Map(u32),
    /// The `none_label` row (map 0).
    None,
    /// The `any_label` row (no maps).
    Any,
}

/// `ImGuiTextFilter::PassFilter`: comma-separated terms, blanks trimmed; a
/// `-term` found rejects; a term found accepts; with no plain terms
/// anything not rejected passes. Case-insensitive (ASCII, `ImStristr`).
#[must_use]
pub fn passes(filter: &str, text: &str) -> bool {
    let found = |needle: &str| {
        text.to_ascii_lowercase()
            .contains(&needle.to_ascii_lowercase())
    };
    let mut plain = 0_usize;
    for term in filter.split(',').map(|t| t.trim_matches([' ', '\t'])) {
        if term.is_empty() {
            continue;
        }
        if let Some(rest) = term.strip_prefix('-') {
            if found(rest) {
                return false;
            }
        } else {
            plain = plain.saturating_add(1);
            if found(term) {
                return true;
            }
        }
    }
    plain == 0
}

/// `MapPickerLabel`: "Name (id)", or "Map id" for a map with no name (or an
/// empty one). `name` answers a name string id (`None`: not landed yet).
pub fn map_label(
    catalog: &[MapRow],
    id: u32,
    name: &mut dyn FnMut(u32) -> Option<String>,
    language: Language,
) -> Option<String> {
    let name_id = catalog.iter().find(|r| r.id == id).map_or(0, |r| r.name);
    let text = if name_id == 0 {
        String::new()
    } else {
        name(name_id)?
    };
    Some(if text.is_empty() {
        resolve(EdenText::MapPickerMap, Some(id), language)
    } else {
        format!("{text} ({id})")
    })
}

/// The combo's preview: nothing chosen → `any_label` or "None" (several),
/// `preview_label`, `none_label` or "Select map..." (one); one map → its
/// label; more → "n maps selected". `None` while a name is pending.
pub fn preview(
    catalog: &[MapRow],
    spec: &PickerSpec,
    selected: &[u32],
    name: &mut dyn FnMut(u32) -> Option<String>,
    language: Language,
) -> Option<String> {
    let text = |t| resolve(t, None, language);
    if selected.is_empty() || (!spec.multi && selected.first() == Some(&0)) {
        return Some(if spec.multi {
            text(spec.any_label.unwrap_or(EdenText::MapPickerNone))
        } else {
            text(
                spec.preview_label
                    .or(spec.none_label)
                    .unwrap_or(EdenText::MapPickerSelect),
            )
        });
    }
    match selected {
        [one] => map_label(catalog, *one, name, language),
        more => Some(resolve(
            EdenText::MapPickerCount,
            u32::try_from(more.len()).ok(),
            language,
        )),
    }
}

/// The open list's rows: the `none_label` / `any_label` row, then the maps
/// (several: a chosen map not listed is added "(unavailable)"), sorted by
/// label then id; each kept when it passes `filter`. `None` while a name is
/// pending; every name is asked for first, so they all land together.
pub fn listing(
    catalog: &[MapRow],
    spec: &PickerSpec,
    selected: &[u32],
    filter: &str,
    name: &mut dyn FnMut(u32) -> Option<String>,
    language: Language,
) -> Option<Vec<(RowValue, String)>> {
    let mut maps = Vec::new();
    let mut pending = false;
    for row in catalog {
        if !spec.include_unavailable && !row.available {
            continue;
        }
        match map_label(catalog, row.id, name, language) {
            Some(label) => maps.push((row.id, label)),
            None => pending = true,
        }
    }
    if pending {
        return None;
    }
    if spec.multi {
        let unavailable = resolve(EdenText::MapPickerUnavailable, None, language);
        for &id in selected {
            if !maps.iter().any(|(m, _)| *m == id) {
                let l = map_label(catalog, id, name, language)?;
                maps.push((id, format!("{l} {unavailable}")));
            }
        }
    }
    maps.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    let mut out = Vec::new();
    if !spec.multi
        && let Some(none) = spec.none_label
    {
        let l = format!("{} (0)", resolve(none, None, language));
        if passes(filter, &l) {
            out.push((RowValue::None, l));
        }
    }
    if spec.multi
        && let Some(any) = spec.any_label
    {
        let l = resolve(any, None, language);
        if passes(filter, &l) {
            out.push((RowValue::Any, l));
        }
    }
    out.extend(
        maps.into_iter()
            .filter(|(_, l)| passes(filter, l))
            .map(|(id, l)| (RowValue::Map(id), l)),
    );
    Some(out)
}

/// A row's pick applied to `selected` (`DrawMapPicker`'s `Selectable`s);
/// returns whether it changed.
pub fn pick(multi: bool, selected: &mut Vec<u32>, value: RowValue) -> bool {
    match value {
        RowValue::None => {
            let changed = selected.first().is_some_and(|&m| m != 0);
            *selected = vec![0];
            changed
        }
        RowValue::Any => {
            let changed = !selected.is_empty();
            selected.clear();
            changed
        }
        RowValue::Map(id) => {
            let was = selected.contains(&id);
            if !multi {
                *selected = vec![id];
            } else if was {
                selected.retain(|&m| m != id);
            } else {
                selected.push(id);
            }
            multi || !was
        }
    }
}

/// A name string id's text from the strings store (`None`: pending; a
/// failed one is empty).
fn name_in(res: &mut Resources) -> impl FnMut(u32) -> Option<String> + '_ {
    |id| match res.strings().get(StringKey::Id(id)) {
        StringState::Ready(t) => Some(plain_text(&t)),
        StringState::Pending => None,
        StringState::Failed(_) => Some(String::new()),
    }
}

fn authored(s: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(s))
}

/// The combo: the client's drop list bar showing [`preview`]. Clicking it
/// notifies [`Notify::Activated`]; [`MapPicker::on_notify`] opens the list.
#[derive(Debug)]
pub struct MapPickerBar {
    catalog: MapCatalog,
    spec: PickerSpec,
    selected: Vec<u32>,
    inner: RefCell<DropList>,
    shown: RefCell<Option<String>>,
    /// `BeginCombo`'s label right of the bar, and its width (none: the bar
    /// fills the frame).
    label: Option<(LabelText, Unit)>,
    /// `ShowHelp` after the label: a "(?)" whose hover shows this text.
    help: Option<EdenText>,
}

impl MapPickerBar {
    /// A bar over `catalog` with `selected` chosen.
    #[must_use]
    pub fn new(catalog: MapCatalog, spec: PickerSpec, selected: Vec<u32>) -> Self {
        Self {
            catalog,
            spec,
            selected,
            inner: RefCell::new(DropList::new(vec![authored("")], TextSource::Runtime, 0)),
            shown: RefCell::new(None),
            label: None,
            help: None,
        }
    }

    /// The "(?)" of `ShowHelp`, at the label area's right end.
    fn help_rect(&self, rect: Rect) -> Option<Rect> {
        self.help
            .map(|_| Rect::new(rect.right() - HELP_W, rect.y, HELP_W, rect.h))
    }

    /// The bar's part of a frame at `rect` (left of the label).
    fn bar_rect(&self, rect: Rect) -> Rect {
        match &self.label {
            Some((_, w)) => Rect {
                w: (rect.w - w - LABEL_GAP).max(0.0),
                ..rect
            },
            None => rect,
        }
    }

    /// The chosen maps (one map: `[id]`, `0` none).
    #[must_use]
    pub fn selected(&self) -> &[u32] {
        &self.selected
    }
}

impl Control for MapPickerBar {
    fn kind(&self) -> &'static str {
        "map_picker"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let language = res.strings().language();
        let now = preview(
            &self.catalog,
            &self.spec,
            &self.selected,
            &mut name_in(res),
            language,
        );
        if let Some(now) = now
            && self.shown.borrow().as_ref() != Some(&now)
        {
            self.inner.borrow_mut().set_items(vec![authored(&now)], 0);
            *self.shown.borrow_mut() = Some(now);
        }
        let bar = FrameView {
            rect: self.bar_rect(view.rect),
            hovered: view.hovered
                && view
                    .pointer
                    .is_some_and(|p| self.bar_rect(view.rect).hit(p)),
            ..*view
        };
        self.inner.borrow().draw(&bar, out, res);
        if let Some((text, w)) = &self.label {
            let help_w = if self.help.is_some() { HELP_W } else { 0.0 };
            let r = Rect::new(view.rect.right() - w, view.rect.y, w - help_w, view.rect.h);
            label(out, res, text, view, r, effect::SHADOW, WHITE);
        }
        if let (Some(r), Some(help)) = (self.help_rect(view.rect), self.help) {
            label(out, res, &authored("(?)"), view, r, effect::SHADOW, GREY);
            if view.pointer.is_some_and(|p| r.hit(p)) {
                let tip = [StringKey::Eden {
                    text: help,
                    num: None,
                }];
                super::tooltip::draw_line_tip(out, res, view.scale, r, &tip);
            }
        }
    }

    /// A press on the label does nothing (`BeginCombo`'s button is the
    /// frame alone).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if let FrameEvent::Press(p) = ev
            && p[0] > self.bar_rect(view.rect).w
        {
            return None;
        }
        self.inner.get_mut().event(view, ev)
    }

    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        self.inner.get_mut().key(view, ev)
    }

    fn focusable(&self) -> bool {
        self.inner.borrow().focusable()
    }
}

/// The open list's frame: the client's open drop list body; the search box,
/// the Clear button and [`MapPickerRows`] are its children.
#[derive(Debug, Default)]
pub struct MapPickerPopup;

impl Control for MapPickerPopup {
    fn kind(&self) -> &'static str {
        "map_picker_popup"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nine_slice(
            out,
            res,
            DROP_LIST_BODY,
            view.rect,
            view.scale,
            WHITE,
            Blend::Alpha,
        );
    }
}

/// The rows as last built: `(filter, selected)` they were built for, and
/// the rows (`None` until built, and again while a name is pending).
#[derive(Debug, Default)]
struct Built {
    key: Option<(String, Vec<u32>)>,
    rows: Vec<(RowValue, LabelText)>,
}

/// `BeginChild("##maps")`: the maps passing the search, as list rows, the
/// chosen ones and the one under the pointer wearing the client's
/// selection art; "No matching maps" when none pass. A release on a row
/// notifies [`Notify::Activated`] ([`Self::take_picked`]).
#[derive(Debug)]
pub struct MapPickerRows {
    catalog: MapCatalog,
    spec: PickerSpec,
    selected: Vec<u32>,
    filter: String,
    built: RefCell<Built>,
    scroll: ScrollView,
    state: ButtonState,
    picked: Option<RowValue>,
}

impl MapPickerRows {
    fn new(catalog: MapCatalog, spec: PickerSpec, selected: Vec<u32>) -> Self {
        let mut scroll = ScrollView::new(0.0);
        #[expect(clippy::cast_possible_truncation, reason = "a small constant")]
        scroll.set_increment(ROW_PITCH as i32);
        Self {
            catalog,
            spec,
            selected,
            filter: String::new(),
            built: RefCell::new(Built::default()),
            scroll,
            state: ButtonState::default(),
            picked: None,
        }
    }

    /// The search changed: the rows again, scrolled to the top.
    pub fn set_filter(&mut self, filter: String) {
        self.filter = filter;
        self.scroll.set_pos(0);
    }

    /// The row picked by the last release.
    pub fn take_picked(&mut self) -> Option<RowValue> {
        self.picked.take()
    }

    /// A row picked as a release would (a window's test).
    #[cfg(test)]
    pub(crate) fn set_picked(&mut self, value: RowValue) {
        self.picked = Some(value);
    }

    /// The rows shown (built by the last draw).
    #[must_use]
    pub fn rows(&self) -> Vec<RowValue> {
        self.built.borrow().rows.iter().map(|(v, _)| *v).collect()
    }

    fn rows_rect(&self, rect: Rect) -> Rect {
        let content = self.scroll.content_rect(rect);
        Rect::new(
            rect.x,
            rect.y + self.scroll.content_offset()[1],
            content.w,
            rect.h,
        )
    }

    fn chosen(&self, v: RowValue) -> bool {
        match v {
            RowValue::Map(id) => self.selected.contains(&id),
            RowValue::None => self.selected.is_empty() || self.selected.first() == Some(&0),
            RowValue::Any => self.selected.is_empty(),
        }
    }

    /// Builds the rows when the search or the choice moved, or a name was
    /// pending.
    fn build(&self, res: &mut Resources) {
        let key = (self.filter.clone(), self.selected.clone());
        if self.built.borrow().key.as_ref() == Some(&key) {
            return;
        }
        let language = res.strings().language();
        let Some(rows) = listing(
            &self.catalog,
            &self.spec,
            &self.selected,
            &self.filter,
            &mut name_in(res),
            language,
        ) else {
            return;
        };
        *self.built.borrow_mut() = Built {
            key: Some(key),
            rows: rows.into_iter().map(|(v, l)| (v, authored(&l))).collect(),
        };
    }
}

impl Control for MapPickerRows {
    fn kind(&self) -> &'static str {
        "map_picker_rows"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.build(res);
        let built = self.built.borrow();
        let scale = view.scale;
        if built.key.is_some() && built.rows.is_empty() {
            let row = row_rect(view.rect, 0);
            let text = resolve(EdenText::MapPickerNoMatch, None, res.strings().language());
            label(out, res, &authored(&text), view, row, effect::SHADOW, GREY);
        }
        let list = self.rows_rect(view.rect);
        let hot = view
            .pointer
            .filter(|&p| self.scroll.content_rect(view.rect).hit(p))
            .and_then(|p| row_at(list, built.rows.len(), p));
        out.with_clip(scale.to_device(view.rect.intersect(view.clip)), |out| {
            for (i, (value, text)) in built.rows.iter().enumerate() {
                let row = row_rect(list, i);
                if row.bottom() < view.rect.y || row.y > view.rect.bottom() {
                    continue;
                }
                let chosen = self.chosen(*value);
                if let Some(art) = selection_art(chosen, hot == Some(i)) {
                    skin::nine_slice(
                        out,
                        res,
                        art,
                        selection_rect(row),
                        scale,
                        WHITE,
                        Blend::Alpha,
                    );
                }
                let colour = row_colour(view.enabled, chosen);
                label(out, res, text, view, row, effect::SHADOW, colour);
            }
        });
        self.scroll.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let on_bar = match ev {
            FrameEvent::Press(p) => {
                self.scroll.shows_bar(view.rect.h)
                    && ScrollView::bar_rect(view.rect).hit([view.rect.x + p[0], view.rect.y + p[1]])
            }
            FrameEvent::Drag(_) | FrameEvent::Release { .. } => self.scroll.bar().held().is_some(),
            FrameEvent::Enter | FrameEvent::Leave => false,
        };
        if on_bar {
            return self.scroll.event(view, ev);
        }
        if !self.state.on(ev, view.enabled) {
            return None;
        }
        let content = self.scroll.content_rect(view.rect);
        let list = self.rows_rect(view.rect);
        let count = self.built.borrow().rows.len();
        let row = view
            .pointer
            .filter(|&p| content.hit(p))
            .and_then(|p| row_at(list, count, p))?;
        self.picked = self.built.borrow().rows.get(row).map(|(v, _)| *v);
        self.picked.map(|_| Notify::Activated(view.id))
    }

    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        self.scroll.on_swipes(view, p)
    }

    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        self.scroll.on_swipe(view, ev)
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        self.scroll.on_wheel(view, delta)
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let count = self.built.borrow().rows.len();
        self.scroll.set_content_height(rows_height(count));
        self.scroll.fit(view.rect);
        self.scroll.on_advance(view, dt);
        None
    }

    fn next_tick(&self) -> Option<f32> {
        Some(0.0)
    }
}

/// The open list's frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Open {
    popup: FrameId,
    search: FrameId,
    clear: Option<FrameId>,
    rows: FrameId,
}

/// A map picker in a window: its bar, and its list while open.
#[derive(Debug)]
pub struct MapPicker {
    /// The bar (place it with `Tree::set_rect`).
    pub bar: FrameId,
    catalog: MapCatalog,
    spec: PickerSpec,
    open: Option<Open>,
}

impl MapPicker {
    /// Adds the bar at `rect` in `parent`, anchored by `anchor`.
    pub fn add(
        tree: &mut Tree,
        (parent, rect, anchor): (FrameId, Rect, u32),
        catalog: MapCatalog,
        spec: PickerSpec,
        selected: Vec<u32>,
    ) -> Self {
        let bar = MapPickerBar::new(Arc::clone(&catalog), spec, selected);
        let bar = tree.add_anchored(parent, FrameSpec::new(rect, Box::new(bar)), anchor);
        Self {
            bar,
            catalog,
            spec,
            open: None,
        }
    }

    /// [`Self::add`] with `BeginCombo`'s `label` right of the bar, `label_w`
    /// wide (a `help` "(?)" included, [`HELP_W`]).
    pub fn add_labelled(
        tree: &mut Tree,
        place: (FrameId, Rect, u32),
        (catalog, spec, selected): (MapCatalog, PickerSpec, Vec<u32>),
        (text, label_w, help): (LabelText, Unit, Option<EdenText>),
    ) -> Self {
        let picker = Self::add(tree, place, catalog, spec, selected);
        if let Some(b) = tree.control_mut::<MapPickerBar>(picker.bar) {
            b.label = Some((text, label_w));
            b.help = help;
        }
        picker
    }

    /// The chosen maps (one map: `[id]`, `[0]` or empty for none).
    pub fn selected(&self, tree: &mut Tree) -> Vec<u32> {
        tree.control_mut::<MapPickerBar>(self.bar)
            .map_or_default(|b| b.selected.clone())
    }

    /// One map's id (0: none).
    pub fn map(&self, tree: &mut Tree) -> u32 {
        self.selected(tree).first().copied().unwrap_or(0)
    }

    /// Chooses `ids` (a host's restore).
    pub fn set_selected(&mut self, tree: &mut Tree, ids: Vec<u32>) {
        self.sync_open(tree);
        if let Some(o) = self.open
            && let Some(r) = tree.control_mut::<MapPickerRows>(o.rows)
        {
            r.selected.clone_from(&ids);
        }
        if let Some(b) = tree.control_mut::<MapPickerBar>(self.bar) {
            b.selected = ids;
        }
    }

    /// The list is open.
    pub fn is_open(&mut self, tree: &mut Tree) -> bool {
        self.sync_open(tree);
        self.open.is_some()
    }

    /// The list closed by the tree (a press outside, Escape) is forgotten.
    fn sync_open(&mut self, tree: &Tree) {
        if self
            .open
            .is_some_and(|o| tree.popup_of(self.bar) != Some(o.popup))
        {
            self.open = None;
        }
    }

    /// Closes the list.
    pub fn close(&mut self, tree: &mut Tree) {
        if let Some(o) = self.open.take() {
            tree.close_popup(o.popup);
        }
    }

    fn open_list(&mut self, tree: &mut Tree) {
        let Some(bar) = tree.abs_rect(self.bar) else {
            return;
        };
        let selected = self.selected(tree);
        let w = bar.w.max(POPUP_MIN_W);
        let clear_h = if self.spec.multi { CLEAR_H + PAD } else { 0.0 };
        let rows_h = rows_height(ROWS_SHOWN);
        let h = PAD + SEARCH_H + PAD + clear_h + rows_h + PAD;
        let Some(popup) = tree.open_popup(self.bar, [w, h], Box::new(MapPickerPopup)) else {
            return;
        };
        let inner = w - 2.0 * PAD;
        let mut search = EditBox::new();
        search.set_prompt(Some(StringKey::Eden {
            text: EdenText::MapPickerSearch,
            num: None,
        }));
        search.set_max_char_count(256);
        let search = tree.add(
            popup,
            FrameSpec::new(Rect::new(PAD, PAD, inner, SEARCH_H), Box::new(search)),
        );
        let mut y = PAD + SEARCH_H + PAD;
        let clear = self.spec.multi.then(|| {
            let b = Button::new(
                LabelText::Client(crate::game::strings::TextSlot::new(StringKey::Eden {
                    text: EdenText::MapPickerClear,
                    num: None,
                })),
                TextSource::Runtime,
                ButtonSkin::Standard,
            );
            let id = tree.add(
                popup,
                FrameSpec::new(Rect::new(PAD, y, CLEAR_W, CLEAR_H), Box::new(b)),
            );
            y += CLEAR_H + PAD;
            id
        });
        let rows = MapPickerRows::new(Arc::clone(&self.catalog), self.spec, selected);
        let rows = tree.add(
            popup,
            FrameSpec::new(Rect::new(PAD, y, inner, rows_h), Box::new(rows)),
        );
        tree.set_key_focus(Some(search));
        self.open = Some(Open {
            popup,
            search,
            clear,
            rows,
        });
    }

    /// The chosen maps written to the bar and the open rows.
    fn write(&self, tree: &mut Tree, selected: &[u32]) {
        if let Some(b) = tree.control_mut::<MapPickerBar>(self.bar) {
            b.selected = selected.to_vec();
        }
        if let Some(o) = self.open
            && let Some(r) = tree.control_mut::<MapPickerRows>(o.rows)
        {
            r.selected = selected.to_vec();
        }
    }

    /// A tree notify: `None` when it is not the picker's, else whether the
    /// choice changed (`MapPicker`'s return).
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> Option<bool> {
        self.sync_open(tree);
        let open = self.open;
        match notify {
            Notify::Activated(id) if id == self.bar => {
                if open.is_some() {
                    self.close(tree);
                } else {
                    self.open_list(tree);
                }
                Some(false)
            }
            Notify::EditChanged(id) if open.is_some_and(|o| o.search == id) => {
                let text = tree
                    .control_mut::<EditBox>(id)
                    .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
                if let Some(r) = open.and_then(|o| tree.control_mut::<MapPickerRows>(o.rows)) {
                    r.set_filter(text);
                }
                Some(false)
            }
            Notify::Activated(id) | Notify::EditEscape(id)
                if open.is_some_and(|o| o.search == id) =>
            {
                if matches!(notify, Notify::EditEscape(_)) {
                    self.close(tree);
                }
                Some(false)
            }
            Notify::Activated(id) if open.is_some_and(|o| o.clear == Some(id)) => {
                let changed = !self.selected(tree).is_empty();
                self.write(tree, &[]);
                Some(changed)
            }
            Notify::Activated(id) if open.is_some_and(|o| o.rows == id) => {
                let value = tree
                    .control_mut::<MapPickerRows>(id)
                    .and_then(MapPickerRows::take_picked)?;
                let mut selected = self.selected(tree);
                let changed = pick(self.spec.multi, &mut selected, value);
                self.write(tree, &selected);
                if !self.spec.multi {
                    self.close(tree);
                }
                Some(changed)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
