//! The measures the layout hangs on: tab widths and rows' text heights.

use super::super::measure::{Measure, label_size};
use super::super::widgets::check_box::{CHECK_GAP, CHECK_SIZE};
use super::super::widgets::label::Label;
use super::super::widgets::list_box::ListBox;
use super::super::widgets::tab::Tab;
use super::super::widgets::window_frame::client_border;
use super::super::{FrameId, Rect, Resources, Tree, Unit};
use super::layout::{feature_width, nest_rect, page_width};
use super::pages::{EDEN_TAB, Row, SOUND_TAB, Text};
use super::{
    Built, HEADER_STYLE, LABEL_WIDTH, MODULE_BOX, MODULE_COLUMN, MeasureKey, OptionsWindow,
    PAGE_INSET, WINDOW_STYLE, finder, values,
};
use eden_client::ui_strings::StringKey;

impl OptionsWindow {
    /// The tabs at their labels' widths once every label landed
    /// (the page's size asks each tab's native size). Call each
    /// frame; it re-lays only on a change. A window size the last layout
    /// did not see (a grip drag in progress) re-lays at once, as the client
    /// re-places its tabs, page and rows on every size change; Eden's `Resized`
    /// notify comes only on release.
    pub fn layout_tabs(&mut self, tree: &mut Tree, res: &mut Resources) {
        let size = tree.rect(self.window).map(|r| [r.w, r.h]);
        if size.is_some() && size != self.laid.get() {
            self.relayout(tree);
        }
        self.search_frame(tree, res);
        let mut moved = self.keys.as_mut().is_some_and(|(_, pane)| pane.sort(res));
        let key = (size, *tree.scale(), res.strings().epoch());
        if self.tabs_measured != Some(key) {
            moved |= self.measure_tabs(tree, res, key);
        }
        let page = self.shown_view();
        let known = |w: &Self| w.measured.get(page).copied().flatten() == Some(key);
        // A picked row is put in the middle until its page is measured, or
        // the player scrolls.
        let picked = self.centre.take().filter(|_| !known(self));
        let picked = picked.filter(|&(k, pos)| self.stands_at(tree, k, pos));
        if !known(self) {
            moved |= self.measure_page(tree, res, page, key);
        }
        if moved {
            self.relayout(tree);
        }
        if let Some((k, _)) = picked {
            let pos = self.scroll_to_row(tree, k);
            self.centre = pos.filter(|_| !known(self)).map(|pos| (k, pos));
        }
        // A shot's list stays at the top.
        self.scroll_to_list(tree);
    }

    /// The tabs' native widths and the feature lists' widest entry (the Eden
    /// pages' width hangs on it); `true` when one changed. A pending label
    /// keeps the last width and is measured again the next frame.
    fn measure_tabs(&mut self, tree: &mut Tree, res: &mut Resources, key: MeasureKey) -> bool {
        // The client's texts of the pages not shown yet are asked for now, so
        // a page has them when it is shown.
        for text in self.rows.iter().filter_map(|b| finder::row_text(b.row)) {
            if let Text::Client(id) = text {
                let _ = res.strings().get(StringKey::Id(id));
            }
        }
        let scale = key.1;
        let mut widths = |tabs: &[FrameId]| -> Option<Vec<Unit>> {
            let widths = tabs.iter().map(|&id| {
                let tab = tree.control_mut::<Tab>(id)?;
                tab.native_width(res, &scale, id)
            });
            widths.collect()
        };
        let (tabs, categories) = (widths(&self.tabs), widths(&self.category_tabs));
        let mut need: Option<Unit> = Some(0.0);
        for &id in &self.feature_lists {
            let w = tree
                .control_mut::<ListBox>(id)
                .and_then(|l| l.label_width(res, &scale));
            need = need.zip(w).map(|(a, b)| a.max(b));
        }
        let landed = tabs.is_some() && categories.is_some() && need.is_some();
        self.tabs_measured = landed.then_some(key);
        let mut moved = false;
        if tabs.is_some() && tabs != self.tab_widths {
            (self.tab_widths, moved) = (tabs, true);
        }
        if categories.is_some() && categories != self.category_widths {
            (self.category_widths, moved) = (categories, true);
        }
        if need.is_some() && need != self.feature_need {
            (self.feature_need, moved) = (need, true);
            for page in self.measured.iter_mut().skip(EDEN_TAB) {
                *page = None;
            }
        }
        moved
    }

    /// The text heights ([`Self::text_heights`]) and the widest values of
    /// `page`'s rows; `true` when one changed.
    fn measure_page(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        page: usize,
        key: MeasureKey,
    ) -> bool {
        let (heights, landed) = self.text_heights(tree, res, page);
        if let Some(measured) = self.measured.get_mut(page) {
            *measured = landed.then_some(key);
        }
        let mut moved = false;
        for (k, height) in heights {
            let value = self
                .rows
                .get(k)
                .map_or(0.0, |b| values::widest(b.row, res, &key.1));
            for (kept, now) in [(&mut self.heights, height), (&mut self.value_widths, value)] {
                if let Some(kept) = kept.get_mut(k)
                    && kept.to_bits() != now.to_bits()
                {
                    (*kept, moved) = (now, true);
                }
            }
        }
        moved
    }

    /// Each of `page`'s rows' text height wrapped at the width its row gives
    /// it (the page width the window's size leaves; 0 while a text is
    /// pending), a button's its label's one-line width, a shown host line its
    /// text's wrapped height; and whether every text had landed.
    fn text_heights(
        &self,
        tree: &mut Tree,
        res: &mut Resources,
        page: usize,
    ) -> (Vec<(usize, Unit)>, bool) {
        let Some(frame) = tree.rect(self.window) else {
            return (Vec::new(), false);
        };
        let mut landed = true;
        let [left, _, right, _] = client_border(WINDOW_STYLE);
        let client_w = (frame.w - left - right).max(0.0);
        let page_w = (client_w - 2.0 * PAGE_INSET).max(0.0);
        let scale = *tree.scale();
        // An Eden page is narrower by its feature list.
        let width = if page >= EDEN_TAB {
            let list_w = feature_width(self.feature_need, page_w);
            page_width(nest_rect(Rect::new(0.0, 0.0, page_w, 0.0), list_w).w)
        } else {
            page_width(page_w)
        };
        let check_w = (width - CHECK_SIZE - CHECK_GAP).max(0.0);
        let mut height = |b: &Built| -> Unit {
            let (text, style, wrap) = match b.row {
                Row::Header(t) => (t, HEADER_STYLE, width),
                Row::Note(t) | Row::List { text: t, .. } | Row::SettingCommands { text: t } => {
                    (t, u32::MAX, width)
                }
                // A feature's box wraps in its column.
                Row::Check {
                    name: MODULE_BOX,
                    text,
                    ..
                } => (text, u32::MAX, MODULE_COLUMN - CHECK_SIZE - CHECK_GAP),
                Row::Check { text, .. } => (text, u32::MAX, check_w),
                // The Sound page's label stands over its slider.
                Row::Slider { text, .. } if b.page == SOUND_TAB => {
                    let value_w = values::widest(b.row, res, &scale) + values::VALUE_GAP;
                    (text, u32::MAX, (width - value_w).max(0.0))
                }
                Row::Drop { text, .. }
                | Row::Slider { text, .. }
                | Row::Number { text, .. }
                | Row::Colour { text, .. } => (text, u32::MAX, LABEL_WIDTH),
                Row::Quality => (Text::Client(0x54d), u32::MAX, LABEL_WIDTH),
                Row::Gamma => (Text::Client(0x558), u32::MAX, LABEL_WIDTH),
                // A button: its label's one-line width (it grows to it).
                Row::Button { text, .. } => {
                    let size = label_size(res, &scale, &text.label(), &[], Measure::line(u32::MAX));
                    landed &= size.is_some();
                    return size.map_or(0.0, |[w, _]| w);
                }
                // Measured through the label that draws it (a client
                // line in a long translation wraps).
                Row::Status(_) => {
                    let Some(id) = b.label.filter(|&id| tree.visible(id)) else {
                        return 0.0;
                    };
                    let size = tree.control_mut::<Label>(id).and_then(|l| {
                        let m = Measure::wrapped(u32::MAX, width);
                        label_size(res, &scale, Label::text(l), &[], m)
                    });
                    landed &= size.is_some();
                    return size.map_or(0.0, |[_, h]| h);
                }
                Row::Remainder { .. }
                | Row::Keys
                | Row::Windows
                | Row::Titles
                | Row::Bonds
                | Row::Modules
                | Row::ToolboxWindow { .. } => return 0.0,
            };
            let m = Measure::wrapped(style, wrap);
            let size = label_size(res, &scale, &text.label(), &[], m);
            landed &= size.is_some();
            size.map_or(0.0, |[_, h]| h)
        };
        let rows = self.rows.iter().enumerate();
        let heights = rows
            .filter(|(_, b)| b.page == page)
            .map(|(k, b)| (k, height(b)))
            .collect();
        (heights, landed)
    }
}
