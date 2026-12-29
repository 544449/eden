//! The Options window's settings search, wired into the window (**OURS**;
//! the scoring and the flash are [`super::search`]):
//! a one-line field above the tab rows; while it holds text the page area
//! shows the results instead of the page; Up / Down choose, Enter or a press
//! activates, Escape clears. Activating an option shows its tab (and Eden
//! category), scrolls its row to the middle of the page and flashes it;
//! activating a window hands it to the host ([`OptionsEvent::OpenWindow`]).
//!
//! **Eden's, recorded:** the HUD windows are found as the Interface page's
//! boxes (an option row), not as windows; a window entry's line is its name
//! alone; the pregame dialog has no arrow keys for the list (its host routes
//! no keys to the window).

use eden_client::eden_text::{self, EdenText};
use eden_client::ui_strings::{Language, StringKey};

use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_view::ScrollView;
use super::super::{FrameId, FrameSpec, Rect, Resources, TextSource, Tree, UiKey, Unit};
use super::pages::{EDEN_TAB, PAGES, Row, Text};
use super::search::{self, Candidate, Flash, RESULT_ROW, ResultRow};
use super::{OptionsEvent, OptionsWindow, registry};

/// The field's band above the tab rows.
pub const SEARCH_H: Unit = 24.0;
/// Between a result's parts (GWToolbox's `"{} > {}"`; the client's fonts
/// have no `›`).
const SEPARATOR: &str = " > ";

/// A window the search can open, as the host lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchWindow {
    /// Its name.
    pub name: StringKey,
    /// The host's id for it ([`OptionsEvent::OpenWindow`]).
    pub id: u32,
    /// Whether it can open here (a world window in the pregame: greyed).
    pub enabled: bool,
}

/// What a result activates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    /// An option row (an index into the window's rows).
    Row(usize),
    /// A window (an index into [`Finder::windows`]).
    Window(usize),
}

/// The search's frames and state.
#[derive(Debug)]
pub(super) struct Finder {
    pub(super) field: FrameId,
    pub(super) results: FrameId,
    none: FrameId,
    pub(super) rows: Vec<FrameId>,
    hits: Vec<(Hit, String, bool)>,
    selected: usize,
    pub(super) query: String,
    dirty: bool,
    /// The query and strings' epoch the hits were last
    /// ranked for with every text landed (no rank a frame while it holds).
    ranked_for: Option<(String, u32)>,
    windows: Vec<SearchWindow>,
    flash: FrameId,
    flash_target: Option<FrameId>,
}

impl Finder {
    /// Whether the hits are ranked for the current query with every label
    /// settled, so the next frame does not rank again (tests).
    #[cfg(test)]
    pub(super) const fn settled(&self) -> bool {
        self.ranked_for.is_some()
    }

    /// The field and the result list on `area`, the flash on `window`.
    pub(super) fn build(tree: &mut Tree, window: FrameId, area: FrameId) -> Self {
        let mut edit = EditBox::new();
        edit.set_prompt(Some(StringKey::Eden {
            text: EdenText::OptionsSearchHint,
            num: None,
        }));
        edit.set_submit_on_enter(true);
        let field = tree.add(area, FrameSpec::new(Rect::default(), Box::new(edit)));
        tree.set_identity(field, None, Some("EdenSearch"));
        let results = tree.add(
            area,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        tree.set_visible(results, false);
        let none = tree.add(
            results,
            FrameSpec::new(
                Rect::default(),
                Box::new(Label::new(
                    LabelText::eden(EdenText::OptionsSearchNone),
                    TextSource::None,
                    u32::MAX,
                    0,
                    LayoutFlags(0),
                )),
            ),
        );
        let flash = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::<Flash>::default()),
        );
        tree.set_mouse_enabled(flash, false);
        Self {
            field,
            results,
            none,
            rows: Vec::new(),
            hits: Vec::new(),
            selected: 0,
            query: String::new(),
            dirty: false,
            ranked_for: None,
            windows: Vec::new(),
            flash,
            flash_target: None,
        }
    }

    /// Whether the results replace the page.
    pub(super) fn searching(&self) -> bool {
        !self.query.is_empty()
    }

    /// The results: an option row's index, `None` for a window; and whether
    /// each is enabled.
    #[cfg(test)]
    pub(super) fn results(&self) -> Vec<(Option<usize>, bool)> {
        self.hits
            .iter()
            .map(|&(hit, _, enabled)| match hit {
                Hit::Row(k) => (Some(k), enabled),
                Hit::Window(_) => (None, enabled),
            })
            .collect()
    }

    /// The flash's age, `None` when idle.
    #[cfg(test)]
    pub(super) fn flash_age(&self, tree: &mut Tree) -> Option<f32> {
        tree.control_mut::<Flash>(self.flash).and_then(|f| f.age)
    }
}

/// The key a row's text is resolved by.
fn key(text: Text) -> StringKey {
    match text {
        Text::Client(id) => StringKey::Id(id),
        Text::Eden(text) => StringKey::Eden { text, num: None },
    }
}

/// The text a row shows, if it is a searchable option (not a note, the
/// key editor or the window list).
pub(super) fn row_text(row: Row) -> Option<Text> {
    match row {
        Row::Header(t)
        | Row::Check { text: t, .. }
        | Row::Drop { text: t, .. }
        | Row::Slider { text: t, .. }
        | Row::Number { text: t, .. }
        | Row::Colour { text: t, .. }
        | Row::List { text: t, .. }
        | Row::SettingCommands { text: t }
        | Row::Button { text: t, .. } => Some(t),
        Row::Quality => Some(Text::Client(0x54d)),
        Row::Gamma => Some(Text::Client(0x558)),
        Row::Note(_)
        | Row::Status(_)
        | Row::Remainder { .. }
        | Row::Keys
        | Row::Windows
        | Row::Titles
        | Row::Bonds
        | Row::Modules
        | Row::ToolboxWindow { .. } => None,
    }
}

impl OptionsWindow {
    /// The windows the search lists by name (the host's).
    pub fn set_windows(&mut self, windows: Vec<SearchWindow>) {
        self.find.windows = windows;
        self.find.dirty = true;
    }

    /// Types `text` into the search field, as the keyboard would (a shot
    /// page's query).
    pub fn type_search(&mut self, tree: &mut Tree, text: &str) {
        tree.set_key_focus(Some(self.find.field));
        for ch in text.chars() {
            let _ = tree.text(ch);
        }
        self.search_changed(tree);
    }

    /// The hotkey ([`super::ACTION_SEARCH`]): the field empty and focused.
    pub fn focus_search(&mut self, tree: &mut Tree) {
        self.clear_search(tree);
        tree.set_key_focus(Some(self.find.field));
    }

    /// The search's text changed (`Notify::EditChanged` on its field).
    pub(super) fn search_changed(&mut self, tree: &mut Tree) {
        let typed = tree
            .control_mut::<EditBox>(self.find.field)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
        if typed != self.find.query {
            self.find.query = typed;
            self.find.selected = 0;
            self.find.dirty = true;
            self.show(tree);
        }
    }

    /// Up / Down / Escape while the field holds text and the keyboard: the
    /// selection moves, Escape clears. `true` when it took the key.
    pub fn search_key(&mut self, tree: &mut Tree, key: UiKey) -> bool {
        if !self.find.searching() || tree.key_focus() != Some(self.find.field) {
            return false;
        }
        let n = self.find.hits.len();
        match key {
            UiKey::Down => {
                self.find.selected = self
                    .find
                    .selected
                    .saturating_add(1)
                    .min(n.saturating_sub(1));
            }
            UiKey::Up => self.find.selected = self.find.selected.saturating_sub(1),
            UiKey::Escape => self.clear_search(tree),
            _ => return false,
        }
        self.mark_selected(tree);
        true
    }

    /// Empties the field and shows the page again.
    fn clear_search(&mut self, tree: &mut Tree) {
        if let Some(e) = tree.control_mut::<EditBox>(self.find.field) {
            e.clear();
        }
        self.find.query.clear();
        self.find.selected = 0;
        self.find.dirty = true;
        self.show(tree);
    }

    fn mark_selected(&self, tree: &mut Tree) {
        for (i, &id) in self.find.rows.iter().enumerate() {
            if let Some(r) = tree.control_mut::<ResultRow>(id) {
                r.selected = i == self.find.selected;
            }
        }
    }

    /// Enter on the field: the selected result. A press on a result: that
    /// one. `None` when `id` is neither.
    pub(super) fn search_activated(
        &mut self,
        tree: &mut Tree,
        id: FrameId,
    ) -> Option<OptionsEvent> {
        let at = if id == self.find.field {
            self.find.selected
        } else {
            self.find.rows.iter().position(|&r| r == id)?
        };
        let Some(&(hit, _, enabled)) = self.find.hits.get(at) else {
            return Some(OptionsEvent::Handled);
        };
        if !enabled {
            return Some(OptionsEvent::Handled);
        }
        self.clear_search(tree);
        Some(match hit {
            Hit::Row(k) => {
                self.locate(tree, k);
                OptionsEvent::Handled
            }
            Hit::Window(w) => self
                .find
                .windows
                .get(w)
                .map_or(OptionsEvent::Handled, |w| OptionsEvent::OpenWindow(w.id)),
        })
    }

    /// Shows row `k`: its tab (and category), its page scrolled so its top
    /// sits in the middle, and the flash on it.
    pub(super) fn locate(&mut self, tree: &mut Tree, k: usize) {
        let Some(built) = self.rows.get(k) else {
            return;
        };
        let (page, frame) = (built.page, built.control.or(built.label));
        self.goto_page(page);
        self.show(tree);
        let Some(frame) = frame else {
            return;
        };
        // Again once a page shown for the first time is measured.
        self.centre = self.scroll_to_row(tree, k).map(|pos| (k, pos));
        self.find.flash_target = Some(frame);
        if let Some(f) = tree.control_mut::<Flash>(self.find.flash) {
            f.age = Some(0.0);
        }
        // The field loses the keys (`Tree::set_key_focus_frame`).
        tree.set_key_focus_frame(frame);
    }

    /// Row `k`'s top in the middle of its page; the page's position then.
    pub(super) fn scroll_to_row(&self, tree: &mut Tree, k: usize) -> Option<i32> {
        let b = self.rows.get(k)?;
        let row = tree.rect(b.control.or(b.label)?)?;
        let &view = self.views.get(b.page)?;
        let rect = tree.abs_rect(view)?;
        let scale = *tree.scale();
        let v = tree.control_mut::<ScrollView>(view)?;
        // The range follows the content first (a still advance).
        v.on_advance(&super::super::FrameView::new(view, rect, &scale), 0.0);
        v.set_pos(search::centre_pos(row.y, rect.h, v.content_height()));
        Some(v.pos())
    }

    /// Whether row `k`'s page still stands at `pos`: the player has not
    /// scrolled it since, and does not now.
    pub(super) fn stands_at(&self, tree: &mut Tree, k: usize, pos: i32) -> bool {
        let view = self.rows.get(k).and_then(|b| self.views.get(b.page));
        view.and_then(|&view| tree.control_mut::<ScrollView>(view))
            .is_some_and(|v| v.pos() == pos && !v.bar().gliding() && v.bar().held().is_none())
    }

    /// GWToolbox's title-bar cog (`SettingsWindow::NavigateToSection`):
    /// toolbox window `slot`'s first layout row shown, as a search pick
    /// shows a row.
    pub fn show_toolbox_window(&mut self, tree: &mut Tree, slot: u8) {
        use eden_client::options::PrefId;
        let k = self.rows.iter().position(|b| {
            matches!(b.row,
                Row::Check { pref: PrefId::ToolboxWindow(s, _), .. }
                    | Row::Drop { pref: PrefId::ToolboxWindow(s, _), .. }
                    | Row::Slider { pref: PrefId::ToolboxWindow(s, _), .. } if s == slot)
        });
        if let Some(k) = k {
            self.locate(tree, k);
        }
    }

    /// **OURS, shots only**: `pref`'s row shown as a search pick shows it.
    pub fn show_pref(&self, tree: &mut Tree, pref: eden_client::options::EdenPref) {
        let mut rows = self.rows.iter();
        if let Some(k) = rows.position(|b| pref_of(b.row) == Some(pref)) {
            self.scroll_to_row(tree, k);
        }
    }

    /// Every frame: the results follow the query and the strings as they
    /// land; the flash follows its row.
    pub(super) fn search_frame(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.place_flash(tree);
        if !self.find.searching() {
            return;
        }
        let epoch = res.strings().epoch();
        if !self.find.dirty
            && self
                .find
                .ranked_for
                .as_ref()
                .is_some_and(|(q, e)| *q == self.find.query && *e == epoch)
        {
            return;
        }
        let (candidates, hits, landed) = self.candidates(res);
        self.find.ranked_for = landed.then(|| (self.find.query.clone(), epoch));
        let ranked: Vec<(Hit, String, bool)> = search::rank(&candidates, &self.find.query)
            .into_iter()
            .filter_map(|(_, i)| hits.get(i).cloned())
            .collect();
        if !self.find.dirty && ranked == self.find.hits {
            return;
        }
        self.find.dirty = false;
        for id in std::mem::take(&mut self.find.rows) {
            tree.remove(id);
        }
        for (_, line, enabled) in &ranked {
            let row = tree.add(
                self.find.results,
                FrameSpec::new(Rect::default(), Box::new(ResultRow::new(line, *enabled))),
            );
            self.find.rows.push(row);
        }
        self.find.hits = ranked;
        self.find.selected = self
            .find
            .selected
            .min(self.find.hits.len().saturating_sub(1));
        self.mark_selected(tree);
        self.layout_results(tree);
    }

    /// Every searchable thing with the line its result shows.
    /// And whether every row's and window's label had landed.
    fn candidates(&self, res: &mut Resources) -> (Vec<Candidate>, Vec<(Hit, String, bool)>, bool) {
        let strings = res.strings();
        let mut candidates = Vec::new();
        let mut hits = Vec::new();
        let mut landed = true;
        let eden_tab = PAGES
            .get(EDEN_TAB)
            .and_then(|p| search::resolved(strings, key(p.tab)));
        for (k, b) in self.rows.iter().enumerate() {
            let Some(text) = row_text(b.row) else {
                continue;
            };
            // A label that failed for good is unsearchable but settled: only
            // a pending one makes the next frame rank again.
            let Some(label) = search::resolved(strings, key(text)) else {
                landed &= !search::pending(strings, key(text));
                continue;
            };
            let mut texts = vec![label.clone()];
            if let Row::Drop { items, .. } = b.row {
                texts.extend(
                    items
                        .iter()
                        .filter_map(|&(t, _)| search::resolved(strings, key(t))),
                );
            }
            let path = if b.page < EDEN_TAB {
                PAGES
                    .get(b.page)
                    .and_then(|p| search::resolved(strings, key(p.tab)))
                    .into_iter()
                    .collect::<Vec<_>>()
            } else {
                // The row's section and list entry, found by
                // and shown in the result's line.
                let place = self
                    .nest_views
                    .get(b.page.saturating_sub(EDEN_TAB))
                    .copied();
                let section = place.and_then(|(c, _)| self.categories.get(c).copied());
                let entry = place.and_then(|(c, e)| self.entries.get(c)?.get(e));
                let name: Vec<String> = section
                    .map(super::nest::Section::label)
                    .into_iter()
                    .chain(entry.map(|e| e.label))
                    .filter_map(|t| search::resolved(strings, key(t)))
                    .collect();
                texts.extend(name.clone());
                if let Text::Eden(t) = text {
                    texts.push(eden_text::template(t, Language::ENGLISH).to_owned());
                }
                if let Some(s) = setting(b.row) {
                    texts.extend(s.keywords.iter().map(|&w| w.to_owned()));
                    // A row its page relabels is still
                    // found by its registry label.
                    if Text::Eden(s.label) != text {
                        texts.extend(search::resolved(strings, key(Text::Eden(s.label))));
                        texts.push(eden_text::template(s.label, Language::ENGLISH).to_owned());
                    }
                }
                eden_tab.clone().into_iter().chain(name).collect()
            };
            let line = path
                .into_iter()
                .chain(std::iter::once(label))
                .collect::<Vec<_>>()
                .join(SEPARATOR);
            candidates.push(Candidate {
                target: k,
                order: (b.page, k),
                texts,
            });
            hits.push((Hit::Row(k), line, true));
        }
        for (i, w) in self.find.windows.iter().enumerate() {
            let Some(name) = search::resolved(strings, w.name) else {
                landed &= !search::pending(strings, w.name);
                continue;
            };
            candidates.push(Candidate {
                target: i,
                order: (usize::MAX, i),
                texts: vec![name.clone()],
            });
            hits.push((Hit::Window(i), name, w.enabled));
        }
        (candidates, hits, landed)
    }

    /// The results stacked from the top of their view, or "No options
    /// match".
    pub(super) fn layout_results(&self, tree: &mut Tree) {
        let w = tree.rect(self.find.results).map_or(0.0, |r| r.w);
        let width = super::page_width(w);
        tree.set_visible(self.find.none, self.find.rows.is_empty());
        super::set_rect(tree, self.find.none, Rect::new(0.0, 0.0, width, RESULT_ROW));
        let mut y = 0.0;
        for &id in &self.find.rows {
            super::set_rect(tree, id, Rect::new(0.0, y, width, RESULT_ROW));
            y += RESULT_ROW;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.find.results) {
            v.set_content_height(y);
        }
    }

    /// The flash over its row, in the window's coordinates.
    fn place_flash(&self, tree: &mut Tree) {
        let active = tree
            .control_mut::<Flash>(self.find.flash)
            .is_some_and(|f| f.active());
        let rect = self
            .find
            .flash_target
            .filter(|_| active)
            .and_then(|t| Some((tree.abs_rect(t)?, tree.abs_rect(self.window)?)))
            .map(|(r, w)| {
                let o = search::FLASH_OUTSET;
                Rect::new(r.x - w.x - o, r.y - w.y - o, r.w + 2.0 * o, r.h + 2.0 * o)
            });
        tree.set_visible(self.find.flash, rect.is_some());
        if let Some(r) = rect {
            super::set_rect(tree, self.find.flash, r);
        }
    }
}

/// The Eden pref a row edits.
fn pref_of(row: Row) -> Option<eden_client::options::EdenPref> {
    match row {
        Row::Check {
            pref: eden_client::options::PrefId::Eden(p),
            ..
        }
        | Row::Drop {
            pref: eden_client::options::PrefId::Eden(p),
            ..
        }
        | Row::Slider {
            pref: eden_client::options::PrefId::Eden(p),
            ..
        }
        | Row::Number {
            pref: eden_client::options::PrefId::Eden(p),
            ..
        } => Some(p),
        _ => None,
    }
}

/// An Eden row's registry entry: by its pref, or an action button by its
/// label.
fn setting(row: Row) -> Option<&'static registry::Setting> {
    let pref = pref_of(row);
    let action = match row {
        Row::Button {
            text: Text::Eden(label),
            ..
        }
        // A list row by its heading.
        | Row::List {
            text: Text::Eden(label),
            ..
        } => Some(label),
        _ => None,
    };
    registry::SETTINGS.iter().find(|s| {
        (pref.is_some() && s.pref() == pref) || (s.pref().is_none() && Some(s.label) == action)
    })
}
