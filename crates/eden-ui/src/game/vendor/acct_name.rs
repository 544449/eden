//! The account-name page (service 0) in the merchant window: the help, the
//! account's characters, Accept Name and Goodbye, and its confirm. The
//! rules are `eden_client::vendor::acct_name`'s.
//!
//! - [`AcctNameWindow::open`]: the vendor window, the NPC's name as title, one tab `0xe58d`;
//!   the help `0xe58f`, Accept Name, Goodbye `0x3c7`, the bordered list.
//! - [`page_layout`]: the help at the top, a default-text-height gap, Goodbye then Accept Name
//!   at the bottom right (margins `{4, 100}`), the list in the space above.
//! - [`NameRow`]: one account character (assumed: 32 tall, the selection behind).
//! - [`AcctNameWindow::notify`]: Accept Name → the confirm; Goodbye → the host closes; a row's
//!   double click clicks Accept Name; the confirm's Accept / Cancel.
//! - the confirm: `screens::char_delete::open_account_name`, laid out as the delete box.
//! - [`AcctNameWindow::show_error`]: an error box.
//!
//! Runtime text: the names are drawn only through
//! `SlotValue::Glyphs(card.name.as_str_for_glyph())` at the draw call.

use std::sync::Arc;

use eden_client::pregame::PregameCharacters;
use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use eden_client::ui_strings::StringKey;
use eden_client::vendor::acct_name::text;

use super::super::dlg_msg::MsgBox;
use super::super::measure::{self, Measure};
use super::super::screens::char_delete::{self, DeleteIds};
use super::super::screens::char_select::text_height;
use super::super::screens::choose_account::{self, CHOSEN, ROW, ROW_H, ROW_INSETS};
use super::super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::super::skin;
use super::super::text::{self as ui_text, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use super::super::widgets::button;
use super::super::widgets::drop_list::selection_art;
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::tab::Tab;
use super::super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameView, MouseButton, Notify,
    Rect, Resources, TextSource, Tree, Unit,
};
use super::{DEFAULT_RECT, MIN_SIZE, add, button, open_vendor_frame};

/// The buttons' least width.
pub const BUTTON_W: Unit = 100.0;
/// [`Notify::Selected`]'s index for a row's double click.
const DOUBLE: u32 = 9;
/// The selection art grows the rect by 2 on each side.
const SELECTION_GROW: Unit = 2.0;

/// What the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcctNameView {
    /// The NPC's name.
    pub title: StringKey,
    /// Accept Name is enabled.
    pub accept_enabled: bool,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcctNameNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled (a row chosen, the box acknowledged, a key in the confirm).
    Consumed,
    /// Accept Name (or a row's double click) while enabled: the confirm.
    Accept,
    /// Goodbye or the close box.
    Goodbye,
    /// The confirm's Accept Name while the typed name matches.
    ConfirmAccept,
    /// The confirm's Cancel.
    ConfirmCancel,
}

/// The page's layout in `body` (window-local): `help_h` the help's
/// wrapped height, `text_h` the default text height, `button_h` the
/// buttons' height. `choose_account::layout`'s steps; Accept Name is its OK,
/// Goodbye its Cancel.
#[must_use]
pub fn page_layout(
    body: Rect,
    help_h: Unit,
    text_h: Unit,
    button_h: Unit,
) -> choose_account::ChooseAccountRects {
    let r = choose_account::layout(
        [body.w, body.h],
        help_h,
        text_h,
        [BUTTON_W, button_h],
        [BUTTON_W, button_h],
    );
    let at = |rect: Rect| rect.translate([body.x, body.y]);
    choose_account::ChooseAccountRects {
        header: at(r.header),
        list: at(r.list),
        ok: at(r.ok),
        cancel: at(r.cancel),
    }
}

/// One account character: its roster card's name, selected or not.
#[derive(Debug)]
pub struct NameRow {
    roster: Arc<PregameCharacters>,
    /// The card's index in the roster.
    slot: usize,
    selected: bool,
    line: RichText,
}

impl NameRow {
    fn new(roster: Arc<PregameCharacters>, slot: usize, selected: bool) -> Self {
        Self {
            roster,
            slot,
            selected,
            line: RichText {
                runs: vec![TextRun {
                    content: RunContent::Slot(0),
                    style: RunStyle::default(),
                    break_before: Break::None,
                    indent: 0,
                    bullet: false,
                }],
                anchors: Vec::new(),
            },
        }
    }

    /// The roster card it names.
    #[must_use]
    pub const fn slot(&self) -> usize {
        self.slot
    }

    /// Whether the list selected it.
    #[must_use]
    pub const fn selected(&self) -> bool {
        self.selected
    }
}

impl Control for NameRow {
    fn kind(&self) -> &'static str {
        "account_row"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(card) = self.roster.characters().get(self.slot) else {
            return;
        };
        let r = view.rect;
        let [v, side] = ROW_INSETS;
        if let Some(art) = selection_art(self.selected, false) {
            let g = SELECTION_GROW;
            let sel = Rect::new(r.x, r.y + v, r.w, (r.h - 2.0 * v).max(0.0));
            skin::nine_slice(
                out,
                res,
                art,
                Rect::new(sel.x - g, sel.y - g, sel.w + 2.0 * g, sel.h + 2.0 * g),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        let slots = [SlotValue::Glyphs(card.name.as_str_for_glyph())];
        let req = TextRequest {
            text: &self.line,
            rect: Rect::new(
                r.x + side,
                r.y + 2.0 * v,
                (r.w - 2.0 * side).max(0.0),
                (r.h - 4.0 * v).max(0.0),
            ),
            style: u32::MAX,
            extra_effects: effect::SOFT_SHADOW,
            colour: Some(if self.selected { CHOSEN } else { ROW }),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation: 0,
        };
        ui_text::frame_text(out, res, &req, view);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        (ev.button == MouseButton::Primary && ev.pressed && ev.double).then_some(Notify::Selected {
            id: view.id,
            index: DOUBLE,
        })
    }
}

/// The open window.
#[derive(Debug)]
pub struct AcctNameWindow {
    /// The window.
    pub window: FrameId,
    tab: FrameId,
    tab_widths: Option<Vec<Unit>>,
    help: FrameId,
    /// The help's wrapped height, once measured.
    help_h: Option<Unit>,
    list_box: FrameId,
    list: FrameId,
    /// The rows, in display order.
    rows: Vec<FrameId>,
    accept: FrameId,
    goodbye: FrameId,
    roster: Arc<PregameCharacters>,
    /// The confirm and the card it names.
    confirm: Option<DeleteIds>,
    /// The confirm's prompt size it was laid out with.
    confirm_prompt: Option<[Unit; 2]>,
    /// The error box.
    error: Option<MsgBox>,
    laid: super::super::window_styles::LaidSize,
}

impl AcctNameWindow {
    /// Opens the window at the merchant window's place: one row per
    /// roster card in name order, `chosen` (a card index) selected.
    #[must_use]
    pub fn open(
        tree: &mut Tree,
        view: &AcctNameView,
        roster: Arc<PregameCharacters>,
        order: &[usize],
        chosen: Option<usize>,
    ) -> Self {
        let window = open_vendor_frame(tree, view.title, (DEFAULT_RECT, MIN_SIZE));
        let tab = add(
            tree,
            window,
            Box::new(Tab::new(
                LabelText::client(text::CAPTION),
                TextSource::Authored(text::CAPTION),
                true,
            )),
        );
        let help = add(
            tree,
            window,
            Box::new(Label::new(
                LabelText::client(text::HELP),
                TextSource::Authored(text::HELP),
                u32::MAX,
                0,
                LayoutFlags(0),
            )),
        );
        tree.set_identity(help, Some(0), None);
        tree.set_mouse_enabled(help, false);
        let accept = button(tree, window, text::ACCEPT);
        tree.set_identity(accept, Some(3), None);
        let goodbye = button(tree, window, text::GOODBYE);
        tree.set_identity(goodbye, Some(2), None);
        let list_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let list = add(tree, window, Box::new(ScrollView::new(0.0)));
        tree.set_identity(list, Some(1), None);
        let rows = order
            .iter()
            .map(|&slot| {
                let row = NameRow::new(Arc::clone(&roster), slot, chosen == Some(slot));
                add(tree, list, Box::new(row))
            })
            .collect();
        let out = Self {
            window,
            tab,
            tab_widths: None,
            help,
            help_h: None,
            list_box,
            list,
            rows,
            accept,
            goodbye,
            roster,
            confirm: None,
            confirm_prompt: None,
            error: None,
            laid: super::super::window_styles::LaidSize::default(),
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Each frame with the resources: the tab and the help measured, the
    /// confirm's prompt measured, the page laid out again when they or the
    /// window's size changed.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let body = self.body(tree);
        super::measure_tabs(tree, res, &[self.tab], &mut self.tab_widths, body);
        let scale = *tree.scale();
        let help_h = body.and_then(|b| {
            measure::label_size(
                res,
                &scale,
                &LabelText::client(text::HELP),
                &[],
                Measure::wrapped(u32::MAX, b.w),
            )
            .map(|s| s[1])
        });
        if help_h.is_some() && help_h != self.help_h {
            self.help_h = help_h;
            self.layout(tree);
        } else if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
        if let Some(d) = self.confirm {
            let prompt = self.roster.characters().get(d.slot).and_then(|card| {
                char_delete::measure_prompt_text(res, &scale, card, text::CONFIRM)
            });
            if prompt.is_some() && prompt != self.confirm_prompt {
                self.confirm_prompt = prompt;
                if let Some(p) = prompt {
                    char_delete::relayout(tree, &d, p);
                }
            }
        }
    }

    /// The page under the (hidden, single) tab strip, window-local.
    fn body(&self, tree: &Tree) -> Option<Rect> {
        tree.rect(self.window).map(|f| super::tab_body(f, 1))
    }

    /// Re-projects `view` and lays the page out.
    pub fn update(&self, tree: &mut Tree, view: &AcctNameView) {
        tree.set_enabled(self.accept, view.accept_enabled);
        self.layout(tree);
    }

    fn layout(&self, tree: &mut Tree) {
        self.laid.note(tree, self.window);
        let Some(body) = self.body(tree) else {
            return;
        };
        let scale = *tree.scale();
        let text_h = text_height(u32::MAX, &scale);
        let help_h = self.help_h.unwrap_or(2.0 * text_h);
        let rects = page_layout(body, help_h, text_h, button::native_height(&scale));
        super::place_tabs(tree, &[self.tab], body, self.tab_widths.as_deref());
        tree.set_rect(self.help, rects.header);
        tree.set_rect(self.accept, rects.ok);
        tree.set_rect(self.goodbye, rects.cancel);
        tree.set_rect(self.list_box, rects.list);
        let [bl, bt, br, bb] = BOX_BORDER;
        let inner = Rect::new(
            rects.list.x + bl,
            rects.list.y + bt,
            (rects.list.w - bl - br).max(0.0),
            (rects.list.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, inner);
        #[allow(
            clippy::cast_precision_loss,
            reason = "a row count, far below f32's exact range"
        )]
        let content = self.rows.len() as Unit * ROW_H;
        let bar = tree.control_mut::<ScrollView>(self.list).is_some_and(|v| {
            v.set_content_height(content);
            v.fit(inner);
            v.shows_bar(inner.h)
        });
        let row_w = if bar {
            (inner.w - BAR_WIDTH - CONTENT_GAP).max(0.0)
        } else {
            inner.w
        };
        let mut y = 0.0;
        for &row in &self.rows {
            tree.set_rect(row, Rect::new(0.0, y, row_w, ROW_H));
            y += ROW_H;
        }
    }

    /// The chosen row's roster card, if any.
    pub fn chosen(&self, tree: &mut Tree) -> Option<usize> {
        self.rows.iter().find_map(|&row| {
            tree.control_mut::<NameRow>(row)
                .filter(|r| r.selected)
                .map(|r| r.slot)
        })
    }

    /// Whether the chosen card is named `units` (the account's name).
    pub fn chosen_is(&self, tree: &mut Tree, units: &[u16]) -> bool {
        self.chosen(tree)
            .and_then(|slot| self.roster.characters().get(slot))
            .is_some_and(|card| card.name.equals_units(units))
    }

    fn select(&self, tree: &mut Tree, row: FrameId) {
        for &r in &self.rows {
            if let Some(c) = tree.control_mut::<NameRow>(r) {
                c.selected = r == row;
            }
        }
    }

    /// Accept Name.
    #[must_use]
    pub const fn accept_button(&self) -> FrameId {
        self.accept
    }

    /// Goodbye.
    #[must_use]
    pub const fn goodbye_button(&self) -> FrameId {
        self.goodbye
    }

    /// The rows (tests, the shot).
    #[must_use]
    pub fn rows(&self) -> &[FrameId] {
        &self.rows
    }

    /// The open confirm.
    #[must_use]
    pub const fn confirm(&self) -> Option<&DeleteIds> {
        self.confirm.as_ref()
    }

    /// The confirm for the chosen card; its prompt is measured at the next
    /// [`Self::measure`].
    pub fn open_confirm(&mut self, tree: &mut Tree) {
        let Some(slot) = self.chosen(tree) else {
            return;
        };
        self.close_confirm(tree);
        self.confirm = Some(char_delete::open_account_name(
            tree,
            &self.roster,
            slot,
            None,
        ));
        self.confirm_prompt = None;
    }

    /// The confirm goes.
    pub fn close_confirm(&mut self, tree: &mut Tree) {
        if let Some(d) = self.confirm.take() {
            if tree.key_focus() == Some(d.edit) {
                tree.set_key_focus(None);
            }
            tree.remove(d.window);
        }
    }

    /// The confirm's typed units, when they equal the chosen card's name
    /// exactly; `None` otherwise.
    pub fn confirmed_name(&self, tree: &mut Tree) -> Option<Vec<u16>> {
        let d = self.confirm?;
        let card = self.roster.characters().get(d.slot)?;
        let typed = tree
            .control_mut::<EditBox>(d.edit)
            .map(|e| e.typed_units().to_vec())?;
        card.name.equals_units(&typed).then_some(typed)
    }

    /// The confirm's Accept Name follows the typed name (each frame).
    pub fn sync_confirm(&self, tree: &mut Tree) {
        if let Some(d) = self.confirm {
            let ok = self.confirmed_name(tree).is_some();
            tree.set_enabled(d.delete, ok);
        }
    }

    /// The error box, replacing an earlier one.
    pub fn show_error(&mut self, tree: &mut Tree, text: u32) {
        MsgBox::open_error(&mut self.error, tree, "AcctNameError", text);
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> AcctNameNotify {
        if self.error.as_ref().is_some_and(|b| b.owns(n)) {
            MsgBox::close_in(&mut self.error, tree);
            return AcctNameNotify::Consumed;
        }
        if let Some(d) = self.confirm {
            match n {
                Notify::Activated(id) if id == d.delete => {
                    return if self.confirmed_name(tree).is_some() {
                        AcctNameNotify::ConfirmAccept
                    } else {
                        AcctNameNotify::Consumed
                    };
                }
                Notify::Activated(id) if id == d.cancel => return AcctNameNotify::ConfirmCancel,
                Notify::CloseClicked(id) if id == d.window => {
                    return AcctNameNotify::ConfirmCancel;
                }
                _ => {}
            }
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => AcctNameNotify::Goodbye,
            Notify::Activated(id) if id == self.goodbye => AcctNameNotify::Goodbye,
            Notify::Activated(id) if id == self.accept => {
                if tree.is_enabled(id) {
                    AcctNameNotify::Accept
                } else {
                    AcctNameNotify::Consumed
                }
            }
            Notify::Activated(id) if self.rows.contains(&id) => {
                self.select(tree, id);
                AcctNameNotify::Consumed
            }
            // A double click clicks Accept Name; the host's gate decides.
            Notify::Selected { id, index } if index == DOUBLE && self.rows.contains(&id) => {
                self.select(tree, id);
                AcctNameNotify::Accept
            }
            _ => AcctNameNotify::Pass(n),
        }
    }

    /// Closes the window, its confirm and its box.
    pub fn close(mut self, tree: &mut Tree) {
        self.close_confirm(tree);
        MsgBox::close_in(&mut self.error, tree);
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page: the help on top, a line, the list, then
    /// Accept Name left of Goodbye at the bottom right, each 100 wide.
    /// Fails when the buttons are swapped or the list overlaps them.
    #[test]
    fn the_page_stacks_help_list_and_buttons() {
        let r = page_layout(Rect::new(10.0, 20.0, 450.0, 400.0), 42.0, 14.0, 32.0);
        assert_eq!(r.header, Rect::new(10.0, 20.0, 450.0, 42.0));
        assert_eq!(r.cancel, Rect::new(360.0, 388.0, 100.0, 32.0));
        assert_eq!(r.ok, Rect::new(260.0, 388.0, 100.0, 32.0));
        assert_eq!(r.list, Rect::new(10.0, 76.0, 450.0, 312.0));
    }
}
