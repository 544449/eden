//! Placement: the form, then the text-sized parts.

use super::children::{BOTTOM_ROW, CHILDREN};
use super::info_block::{InfoBlock, info_native, text_height};
use super::sort::SORT_ITEMS;
use super::territory::territory_items;
use super::{
    CharSelectScreen, FORM, PLAIN, SORT_LABEL, SORT_LABEL_STYLE, SORT_LABEL_W, SORT_LIST_W,
};
use crate::game::forms::{SafeZone, place_form};
use crate::game::layout::{FramePosition, frame_flags};
use crate::game::measure::{self, Measure};
use crate::game::text::{self, LayoutFlags, TextRequest, effect};
use crate::game::ui_art::RichText;
use crate::game::widgets::button;
use crate::game::widgets::drop_list::{self};
use crate::game::widgets::{caption_buttons, store_promo};
use crate::game::{FrameId, Rect, Resources, Tree, UiScale, Unit, widgets};
use eden_client::ui_forms::UiForms;

/// The top-right group under the caption buttons, right
/// to left (`[UiCharSelect]` `StatusOverride`, `CurrTerritory`: `rzt`).
const TOP_RIGHT: [&str; 2] = ["StatusOverride", "CurrTerritory"];

const LEFT_TOP: u32 = frame_flags::LEFT | frame_flags::TOP;
const RIGHT_TOP: u32 = frame_flags::RIGHT | frame_flags::TOP;

/// The widest of the strings `ids` at the frame's default style; `None`
/// until every one has landed.
fn widest_string(
    res: &mut Resources,
    scale: &UiScale,
    ids: impl IntoIterator<Item = u32>,
) -> Option<Unit> {
    let widths: Option<Vec<Unit>> = ids
        .into_iter()
        .map(|id| measure::string_size(res, scale, id, Measure::line(u32::MAX)).map(|s| s[0]))
        .collect();
    widths?.into_iter().reduce(Unit::max)
}

impl CharSelectScreen {
    /// Places every child by the `UiCharSelect` form. Call again after
    /// `Tree::set_scale` or a screen resize (the anchors hold within a unit until
    /// then, [`place_form`]).
    ///
    /// The text-sized parts take their English stand-ins here
    /// ([`SORT_LABEL_W`], [`info_native`], the delete prompt's two lines);
    /// [`Self::place_measured`] measures them.
    pub fn place(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        self.place_with(tree, forms, None);
        self.clear_caption_buttons(tree);
    }

    /// (OURS; the client draws its caption
    /// buttons over these): while the borderless window's caption buttons
    /// show, the top-right group sits left of them by their width
    /// ([`caption_buttons::span`]) plus the gap the form keeps between the group's
    /// two combos (`StatusOverride.x − CurrTerritory.right`); placed back when
    /// they hide.
    pub fn set_caption_buttons(&mut self, tree: &mut Tree, shown: bool) {
        if self.caption_buttons == shown {
            return;
        }
        self.caption_buttons = shown;
        self.shift_top_right(tree, if shown { 1.0 } else { -1.0 });
    }

    /// After a placement by the form: the shift, while the buttons show.
    pub(super) fn clear_caption_buttons(&self, tree: &mut Tree) {
        if self.caption_buttons {
            self.shift_top_right(tree, 1.0);
        }
    }

    /// [`TOP_RIGHT`] moved left by `sign` × (span + gap).
    pub(super) fn shift_top_right(&self, tree: &mut Tree, sign: Unit) {
        let rect = |name: &str| self.ids.child(name).and_then(|id| tree.rect(id));
        let (Some(status), Some(territory)) = (rect(TOP_RIGHT[0]), rect(TOP_RIGHT[1])) else {
            return;
        };
        let dx = sign * (caption_buttons::span() + (status.x - territory.right()).max(0.0));
        for name in TOP_RIGHT {
            if let Some((id, r)) = self.child_rect(tree, name) {
                let moved = Rect::new(r.x - dx, r.y, r.w, r.h);
                self.pin(tree, id, moved, RIGHT_TOP);
            }
        }
    }

    /// [`Self::place`], with every text-sized part measured in the current
    /// language: the `Sort:`
    /// label, the info block, and an open delete dialog. A string still
    /// loading keeps its stand-in until the next call, so call this after
    /// every scale change, resize, `LanguageChanged` and `TextLanded`.
    pub fn place_measured(&self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        self.place_with(tree, forms, Some(res));
        self.clear_caption_buttons(tree);
    }

    pub(super) fn place_with(
        &self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        res: Option<&mut Resources>,
    ) {
        // Every control of the form is a child here: it places.
        let _ = place_form(
            tree,
            self.frame,
            PLAIN.or(forms, FORM),
            FORM,
            SafeZone::NONE,
        );
        let scale = *tree.scale();
        let Some(res) = res else {
            self.size_info(tree, info_native(&scale));
            self.place_sort_label(tree, SORT_LABEL_W);
            self.show_sort(tree, false);
            return;
        };
        self.size_info_measured(tree, res);
        let label_w =
            measure::string_size(res, &scale, SORT_LABEL, Measure::line(SORT_LABEL_STYLE))
                .filter(|s| s[0] > 0.0)
                .map(|s| s[0]);
        self.place_sort_label(tree, label_w.unwrap_or(SORT_LABEL_W));
        // The list at its native size, once every item has landed.
        let widest = widest_string(res, &scale, SORT_ITEMS);
        if let Some(widest) = widest {
            let native = drop_list::drop_list_native(widest, text_height(u32::MAX, &scale));
            self.size_sort_list(tree, native);
        }
        self.align_sort_label(tree, res);
        // Shown once measured, never at the stand-ins (they jumped once the
        // strings landed).
        self.show_sort(tree, label_w.is_some() && widest.is_some());
        // `CurrTerritory = 824,0 0×32 rzt`: a zero form width takes the
        // native one, kept by the right lock.
        let items = territory_items(self.roster.territory());
        if let Some(widest) = widest_string(res, &scale, items.iter().map(|&(id, _)| id)) {
            let [w, _] = drop_list::drop_list_native(widest, text_height(u32::MAX, &scale));
            self.size_right_locked(tree, "CurrTerritory", w);
        }
        if let Some(promo) = self.ids.child("Purchase") {
            store_promo::place_store_promo(tree, promo, store_promo::XUNLAI_STORAGE, res);
        }
        self.fit_bottom_row(tree, res);
        self.relayout_delete(tree, res);
    }

    /// OURS: the bottom row's
    /// buttons shrink to fit when the left- and right-locked groups overlap
    /// ([`crate::game::button_row`]); each keeps at least its label's
    /// width plus the skinned frame's padding ([`button::BORDER_SUM`]).
    pub(super) fn fit_bottom_row(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let m = Measure::line(u32::MAX).effects(effect::SOFT_SHADOW | effect::MNEMONIC);
        let row: Vec<crate::game::button_row::RowButton> = BOTTOM_ROW
            .iter()
            .filter_map(|&name| {
                let id = self.ids.child(name)?;
                let text = CHILDREN.iter().find(|d| d.name == name)?.text?;
                let [w, _] = measure::string_size(res, &scale, text, m)?;
                Some(crate::game::button_row::RowButton {
                    id,
                    min_w: w + button::BORDER_SUM[0],
                })
            })
            .collect();
        crate::game::button_row::fit_row(tree, &row);
    }

    /// Child `name` and its rect.
    fn child_rect(&self, tree: &Tree, name: &str) -> Option<(FrameId, Rect)> {
        let id = self.ids.child(name)?;
        Some((id, tree.rect(id)?))
    }

    /// Places `id` at `rect`, anchored by `flags`.
    fn pin(&self, tree: &mut Tree, id: FrameId, rect: Rect, flags: u32) {
        let size = tree.content_size(self.frame);
        tree.set_position(id, FramePosition::from_rect(rect, size, flags));
    }

    /// Child `name` (right-locked, zero form width) at width `w`, its right
    /// edge kept.
    pub(super) fn size_right_locked(&self, tree: &mut Tree, name: &str, w: Unit) {
        if let Some((id, r)) = self.child_rect(tree, name) {
            self.pin(tree, id, Rect::new(r.right() - w, r.y, w, r.h), RIGHT_TOP);
        }
    }

    /// The `Sort:` label and its list shown or hidden together.
    pub(super) fn show_sort(&self, tree: &mut Tree, shown: bool) {
        if let Some(sort) = self.ids.child("Sort") {
            tree.set_visible(sort, shown);
            tree.set_visible(self.ids.sort_label, shown);
        }
    }

    /// The `Sort` drop list at its native size, where the label put it
    /// (left, top, no fill).
    pub(super) fn size_sort_list(&self, tree: &mut Tree, [w, h]: [Unit; 2]) {
        if let Some((sort, r)) = self.child_rect(tree, "Sort") {
            self.pin(tree, sort, Rect::new(r.x, r.y, w, h), LEFT_TOP);
        }
    }

    /// The info block at its measured size for the card it shows (Eden
    /// measures it on every placement and every notify, [`Self::event`]).
    pub(super) fn size_info_measured(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let native = self
            .named::<InfoBlock>(tree, "Info")
            .and_then(|info| info.native(res, &scale))
            .unwrap_or_else(|| info_native(&scale));
        self.size_info(tree, native);
    }

    /// `Info = 0,36 0×0 lt` takes its native size: re-sized at the form's
    /// position.
    pub(super) fn size_info(&self, tree: &mut Tree, [w, h]: [Unit; 2]) {
        if let Some((info, r)) = self.child_rect(tree, "Info") {
            self.pin(tree, info, Rect::new(r.x, r.y, w, h), LEFT_TOP);
        }
    }

    /// The form's `Sort` rect is split: the label at its native size (left, vertically
    /// centred), then a gap of half the default text height, then the drop list (left,
    /// top). Eden's `Sort` child is the drop list itself, so it moves right of the label
    /// at its own width ([`SORT_LIST_W`]); a wider label pushes it right, because the
    /// label keeps its native size. `label_w` is the label's measured width, or
    /// [`SORT_LABEL_W`].
    pub(super) fn place_sort_label(&self, tree: &mut Tree, label_w: Unit) {
        let Some((sort, bar)) = self.child_rect(tree, "Sort") else {
            return;
        };
        let scale = *tree.scale();
        let label_h = text_height(SORT_LABEL_STYLE, &scale);
        let label = Rect::new(bar.x, bar.y + (bar.h - label_h) * 0.5, label_w, label_h);
        let x = bar.x + label_w + text_height(u32::MAX, &scale) * 0.5;
        let list = Rect::new(x, bar.y, SORT_LIST_W, bar.h);
        self.pin(tree, self.ids.sort_label, label, LEFT_TOP);
        self.pin(tree, sort, list, LEFT_TOP);
    }

    /// (**OURS**): the `Sort:` label
    /// moved down so its cap band centres on the drop list's shown text's
    /// (`drop_list::DROP_BAR_BORDER`'s client rect), not on the bar: the
    /// client's line-box placement left the larger style-8 label 1.5 to 2
    /// units high of the list's text at every size.
    pub(super) fn align_sort_label(&self, tree: &mut Tree, res: &mut Resources) {
        let (Some(sort), label) = (self.ids.child("Sort"), self.ids.sort_label) else {
            return;
        };
        let (Some(bar), Some(at)) = (tree.rect(sort), tree.rect(label)) else {
            return;
        };
        let scale = *tree.scale();
        let probe = RichText::from_text("H");
        let cap_dy = |res: &mut Resources, style: u32, rect: Rect| {
            let req = TextRequest {
                text: &probe,
                rect,
                style,
                extra_effects: 0,
                colour: None,
                flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &[],
                frame: label,
                generation: 0,
            };
            text::ink_centring(res, &req, &scale)[1]
        };
        let client = widgets::inset(bar, drop_list::DROP_BAR_BORDER);
        let list_cap = client.y + client.h * 0.5 - cap_dy(res, u32::MAX, client);
        let label_cap = at.y + at.h * 0.5 - cap_dy(res, SORT_LABEL_STYLE, at);
        let moved = Rect {
            y: at.y + list_cap - label_cap,
            ..at
        };
        self.pin(tree, label, moved, LEFT_TOP);
    }
}
