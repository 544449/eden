//! The client's game-account chooser (name `ChooseAccount`, title id 1), opened over the
//! login screen when Eden's portal offers a choice of game accounts. Retail never
//! opens it from the login screen (it shows error `0xf5`; it opens it
//! only from the account-create flow); Eden does, a **divergence**
//! `eden_portal::Blocked::ChooseGameAccount` labels. The switch is one place:
//! the `n > 1` arm of `eden_portal`'s account-list step
//! (`PortalClient::after_login`), which could return `0xf5` instead. Texts and
//! rules: `eden_client::choose_account`.
//!
//! - [`ChooseAccountDialog::open`]: the header, OK, Cancel and the bordered, scrolling list: one
//!   row per alias, sorted by name, the first selected; no rows: OK disabled
//! - [`layout`]: where the parts go
//! - [`AccountRow`]: one row, 32 high: the selection behind the alias, which is `0xfff0f0f0`, or
//!   `0xffffeab8` while selected
//! - [`ChooseAccountDialog::notify`]: a click selects a row and a double click also clicks OK; OK
//!   disables itself and sends the pick; Cancel leaves
//!
//! Placed by `[ActFrLogin] ChooseAccount = 262,184,500,500,tb`: 500 wide, centred, from
//! 184 down
//! with the screen's extra height. The header's string is the placeholder
//! `"..."` with no anchor (`eden_client::choose_account::text::HEADER`), so
//! the client's link has nothing to click. The aliases are runtime text: never
//! in a dump, never logged.

use eden_client::choose_account::{self, text};
use eden_client::ui_art::RichText;

use super::super::measure::{self, Measure};
use super::super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::super::skin;
use super::super::text::{self as game_ui_text, LabelText, LayoutFlags, TextRequest, effect};
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::drop_list::{SELECTION, selection_art};
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::window_frame::{self, Window, client_border};
use super::super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton,
    Notify, Rect, Resources, TextSource, Tree, Unit,
};
use super::char_select::text_height;

/// The dialog's code under the screen.
pub const CODE: u32 = 0xf;
/// Its name, `[ActFrLogin]`'s key.
pub const NAME: &str = "ChooseAccount";
/// OK's and Cancel's style word.
pub const BUTTON_STYLE: u32 = 0x4_0100;
/// The buttons are at least 100 wide.
pub const MIN_W: Unit = 100.0;
/// A row's native height.
pub const ROW_H: Unit = 32.0;
/// A row's insets: 2 off the top and bottom for the selection; 2
/// more, and 4 off the left and right, for the alias.
pub const ROW_INSETS: [Unit; 2] = [2.0, 4.0];
/// The alias's colour.
pub const ROW: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The selected alias's colour.
pub const CHOSEN: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// `[ActFrLogin] ChooseAccount`: `262,184,500,500,tb` at design `1024×768`.
pub const FORM: [Unit; 4] = [262.0, 184.0, 500.0, 500.0];
/// `[ActFrLogin]`'s design size.
pub const DESIGN: [Unit; 2] = [1024.0, 768.0];
/// [`Notify::Selected`]'s index for a row's double click.
const DOUBLE: u32 = 9;
/// The selection art grows the rect by 2 on each side.
const SELECTION_GROW: Unit = 2.0;
/// The room the list's bar takes when it shows.
const SCROLL_ROOM: Unit = BAR_WIDTH + CONTENT_GAP;

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChooseAccountEvent {
    /// OK: this alias, by its index in the portal's order.
    Chosen(usize),
    /// Cancel: back to the login dialog.
    Cancel,
}

/// The dialog's rects in the client rect `[w, h]`, top-down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChooseAccountRects {
    /// The header.
    pub header: Rect,
    /// The list (its box).
    pub list: Rect,
    /// OK.
    pub ok: Rect,
    /// Cancel.
    pub cancel: Rect,
}

/// The layout in the client rect `[w, h]`: `header_h`
/// is the header's wrapped height at `w`, `text_h` the default text
/// height, `ok` / `cancel` the buttons' native sizes. The header is at the top,
/// `text_h` under it starts the list; Cancel and then OK sit at the bottom right
/// (each at least 100 wide, OK left of Cancel); the list fills what is left above
/// OK's height.
#[must_use]
pub fn layout(
    [w, h]: [Unit; 2],
    header_h: Unit,
    text_h: Unit,
    ok: [Unit; 2],
    cancel: [Unit; 2],
) -> ChooseAccountRects {
    let header = Rect::new(0.0, 0.0, w, header_h.min(h));
    let top = (header_h + text_h).min(h);
    let cancel_w = cancel[0].max(MIN_W);
    let ok_w = ok[0].max(MIN_W);
    let cancel = Rect::new(w - cancel_w, h - cancel[1], cancel_w, cancel[1]);
    let ok = Rect::new(cancel.x - ok_w, h - ok[1], ok_w, ok[1]);
    let bottom = (h - ok.h).max(top);
    let list = Rect::new(0.0, top, w, bottom - top);
    ChooseAccountRects {
        header,
        list,
        ok,
        cancel,
    }
}

/// The dialog's rect in a login screen of `[w, h]` frame units:
/// `[ActFrLogin] ChooseAccount`'s `262,184,500,500,tb` — no x lock, so the
/// centre keeps its offset from the screen's; `tb`, so the height grows with
/// the screen (`forms.rs`' rules, floored at 1).
#[must_use]
pub fn form_rect([w, h]: [Unit; 2]) -> Rect {
    let [x, y, fw, fh] = FORM;
    let [dw, dh] = DESIGN;
    let left = (w * 0.5 - dw * 0.5 + x).trunc();
    Rect::new(left, y, fw, (fh + h - dh).max(1.0))
}

/// One row: an alias, selected or not. The name is runtime text
/// (`TextSource::Runtime`); `Debug` does not print it.
pub struct AccountRow {
    name: RichText,
    /// The alias's index in the portal's order.
    index: usize,
    selected: bool,
}

impl std::fmt::Debug for AccountRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountRow")
            .field("index", &self.index)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

impl AccountRow {
    /// Whether the list selected it.
    #[must_use]
    pub fn selected(&self) -> bool {
        self.selected
    }

    /// The alias's index in the portal's order.
    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }
}

impl Control for AccountRow {
    fn kind(&self) -> &'static str {
        "account_row"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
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
        let req = TextRequest {
            text: &self.name,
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
            slots: &[],
            frame: view.id,
            generation: 0,
        };
        game_ui_text::frame_text(out, res, &req, view);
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

/// The header, a multi-line text (`"..."`).
#[derive(Debug)]
struct Header {
    text: LabelText,
}

impl Control for Header {
    fn kind(&self) -> &'static str {
        "label"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(text::HEADER)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((now, generation)) = self.text.resolve(res) else {
            return;
        };
        let req = TextRequest {
            text: now.rich(),
            rect: view.rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        game_ui_text::frame_text(out, res, &req, view);
    }
}

/// The open dialog.
#[derive(Debug)]
pub struct ChooseAccountDialog {
    /// The window.
    pub window: FrameId,
    /// The header.
    pub header: FrameId,
    /// The list's box (its border).
    list_box: FrameId,
    /// The view paging the rows.
    pub list: FrameId,
    /// The rows, in display order.
    pub rows: Vec<FrameId>,
    /// OK ("Log In").
    pub ok: FrameId,
    /// Cancel.
    pub cancel: FrameId,
    /// The pick went out.
    issued: bool,
}

fn button(tree: &mut Tree, parent: FrameId, id: u32, code: u32) -> FrameId {
    let b = tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::of_style(BUTTON_STYLE),
            )),
        ),
    );
    tree.set_identity(b, Some(code), None);
    b
}

impl ChooseAccountDialog {
    /// Opens over the login screen frame `parent`, one row per alias of `names` (the
    /// portal's order), sorted, the first selected ([`Self::relayout`] measures its
    /// strings).
    pub fn open(tree: &mut Tree, parent: FrameId, names: &[String]) -> Self {
        let window = window_frame::add_dialog(
            tree,
            parent,
            Rect::default(),
            Box::new(Window::new(
                LabelText::client(text::TITLE),
                TextSource::Authored(text::TITLE),
                0,
                [0; 4],
            )),
            true,
            (Some(CODE), Some(NAME)),
        );
        let header = tree.add(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(Header {
                    text: LabelText::client(text::HEADER),
                }),
            ),
        );
        tree.set_identity(header, Some(0), None);
        tree.set_mouse_enabled(header, false);
        let ok = button(tree, window, text::OK, 3);
        let cancel = button(tree, window, text::CANCEL, 2);
        let list_box = tree.add(window, FrameSpec::new(Rect::default(), Box::new(BorderBox)));
        tree.set_mouse_enabled(list_box, false);
        let list = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        tree.set_identity(list, Some(1), None);
        let order = choose_account::sorted(names);
        let rows = order
            .iter()
            .enumerate()
            .map(|(at, &index)| {
                let name = names.get(index).map_or("", String::as_str);
                tree.add(
                    list,
                    FrameSpec::new(
                        Rect::default(),
                        Box::new(AccountRow {
                            name: RichText::from_text(name),
                            index,
                            selected: at == 0,
                        }),
                    ),
                )
            })
            .collect();
        // **OURS**: the client's OK and Cancel take no Enter / Escape; Eden's take
        // both.
        tree.set_default_button(window, Some(ok));
        tree.set_cancel_button(window, Some(cancel));
        tree.raise_top_level(window);
        let dialog = Self {
            window,
            header,
            list_box,
            list,
            rows,
            ok,
            cancel,
            issued: false,
        };
        dialog.accept_update(tree);
        let scale = *tree.scale();
        let text_h = text_height(u32::MAX, &scale);
        dialog.apply(tree, 2.0 * text_h, text_h);
        dialog
    }

    /// Re-lays the dialog with its strings measured now.
    pub fn relayout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let text_h = text_height(u32::MAX, &scale);
        let [l, _, r, _] = client_border(0);
        let w = (FORM[2] - l - r).max(0.0);
        let header_h = measure::label_size(
            res,
            &scale,
            &LabelText::client(text::HEADER),
            &[],
            Measure::wrapped(u32::MAX, w),
        )
        .map_or(2.0 * text_h, |s| s[1]);
        self.apply(tree, header_h, text_h);
    }

    fn apply(&self, tree: &mut Tree, header_h: Unit, text_h: Unit) {
        let parent = tree.parent(self.window).unwrap_or_else(|| tree.root());
        let outer = form_rect(tree.content_size(parent));
        tree.set_rect(self.window, outer);
        let [left, top, right, bottom] = client_border(0);
        let size = [
            (outer.w - left - right).max(0.0),
            (outer.h - top - bottom).max(0.0),
        ];
        let label = [0.0, text_h];
        let ok = button::native_size(label, BUTTON_STYLE, 0.0);
        let cancel = button::native_size(label, BUTTON_STYLE, 0.0);
        let rects = layout(size, header_h, text_h, ok, cancel);
        let at = |rect: Rect| rect.translate([left, top]);
        tree.set_rect(self.header, at(rects.header));
        tree.set_rect(self.ok, at(rects.ok));
        tree.set_rect(self.cancel, at(rects.cancel));
        let boxed = at(rects.list);
        tree.set_rect(self.list_box, boxed);
        let [bl, bt, br, bb] = BOX_BORDER;
        let inner = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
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
            (inner.w - SCROLL_ROOM).max(0.0)
        } else {
            inner.w
        };
        let mut y = 0.0;
        for &row in &self.rows {
            tree.set_rect(row, Rect::new(0.0, y, row_w, ROW_H));
            y += ROW_H;
        }
    }

    /// The selected row's alias index (portal order), if any.
    pub fn selected(&self, tree: &mut Tree) -> Option<usize> {
        self.rows.iter().find_map(|&row| {
            tree.control_mut::<AccountRow>(row)
                .filter(|r| r.selected)
                .map(|r| r.index)
        })
    }

    /// OK follows [`choose_account::ok_enabled`].
    fn accept_update(&self, tree: &mut Tree) {
        let selected = self.selected(tree).is_some();
        tree.set_enabled(self.ok, choose_account::ok_enabled(selected, self.issued));
    }

    fn select(&self, tree: &mut Tree, row: FrameId) {
        for &r in &self.rows {
            if let Some(c) = tree.control_mut::<AccountRow>(r) {
                c.selected = r == row;
            }
        }
        self.accept_update(tree);
    }

    /// Whether `n` comes from one of the dialog's controls (a row, OK or
    /// Cancel): the screen behind never sees it.
    #[must_use]
    pub fn owns(&self, n: Notify) -> bool {
        match n {
            Notify::Activated(id) | Notify::Selected { id, .. } => {
                id == self.ok || id == self.cancel || self.rows.contains(&id)
            }
            _ => false,
        }
    }

    /// A notify: a row's press selects it; its double click clicks OK; OK
    /// sends the pick once (it disables itself); Cancel leaves. Others pass.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<ChooseAccountEvent> {
        match n {
            Notify::Activated(id) if self.rows.contains(&id) => {
                self.select(tree, id);
                None
            }
            Notify::Selected { id, index } if index == DOUBLE && self.rows.contains(&id) => {
                self.select(tree, id);
                self.ok(tree)
            }
            Notify::Activated(id) if id == self.ok => self.ok(tree),
            Notify::Activated(id) if id == self.cancel => Some(ChooseAccountEvent::Cancel),
            _ => None,
        }
    }

    /// OK's click: marks the pick as gone out and names the selected alias.
    fn ok(&mut self, tree: &mut Tree) -> Option<ChooseAccountEvent> {
        if self.issued || !tree.is_enabled(self.ok) {
            return None;
        }
        let index = self.selected(tree)?;
        self.issued = true;
        self.accept_update(tree);
        Some(ChooseAccountEvent::Chosen(index))
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The rows' selection art (a probe for tests): `SELECTION[1]`.
#[must_use]
pub const fn selected_art() -> u32 {
    SELECTION[1]
}

#[cfg(test)]
mod tests;
