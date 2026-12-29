//! The user's actions: the tree's notifies, the row menu, the MOTD's edit
//! mode and the confirm and error boxes.

use super::build::{label, show_motd};
use super::{GuildNotify, GuildWindow, InviteList, Overlay, Typed, child};
use crate::game::skills_window::menu::{MenuItem, MenuKind, MenuPopup};
use crate::game::skills_window::parts::ImageList;
use crate::game::text::LabelText;
use crate::game::ui_art::RichText;
use crate::game::widgets::button::{Button, ButtonSkin};
use crate::game::widgets::edit_box::EditBox;
use crate::game::widgets::page_item::page_tab_layer;
use crate::game::widgets::tab::Tab;
use crate::game::widgets::window_frame::Window;
use crate::game::{FrameId, FrameSpec, Nonclient, Notify, Rect, TextSource, Tree, dlg_msg};
use eden_client::guild_window::{MENU_WHISPER, ally_button};
use eden_client::ui_strings::StringKey;
impl GuildWindow {
    /// Opens the confirm (`text`, buttons `(slot, label)`), or the error box
    /// when `error`. A box already open closes first.
    pub fn open_box(
        &mut self,
        tree: &mut Tree,
        text: StringKey,
        buttons: &[(u32, u32)],
        error: bool,
    ) {
        self.close_box(tree);
        let root = tree.root();
        let mut spec = FrameSpec::new(
            Rect::default(),
            Box::new(Window::new(
                RichText::default(),
                TextSource::None,
                0,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::default(),
            crate::game::window_styles::WindowKind::Prompt,
            [0.0, 0.0],
        ));
        let frame = tree.add(root, spec);
        tree.set_layer(frame, 2);
        let body = child(tree, frame, label(text, u32::MAX, None, 0));
        tree.set_mouse_enabled(body, false);
        let buttons = buttons
            .iter()
            .map(|&(slot, id)| {
                let b = Button::new(
                    LabelText::client(id),
                    TextSource::Authored(id),
                    ButtonSkin::Standard,
                )
                .with_min_width(dlg_msg::BUTTON_MIN_W);
                (slot, child(tree, frame, Box::new(b)))
            })
            .collect();
        self.overlay = Some((
            Overlay {
                frame,
                body,
                buttons,
            },
            error,
        ));
        self.layout_overlay(tree);
        tree.raise_top_level(frame);
    }

    /// Closes the confirm or error box.
    pub fn close_box(&mut self, tree: &mut Tree) {
        if let Some((o, _)) = self.overlay.take() {
            tree.remove(o.frame);
        }
    }

    /// Whether a confirm or an error box is open.
    #[must_use]
    pub const fn box_open(&self) -> bool {
        self.overlay.is_some()
    }

    /// Opens a row's menu under its button.
    pub fn open_menu(&mut self, tree: &mut Tree, row: u32, entries: &[(u32, StringKey, bool)]) {
        let Some(owner) = self.arrow_of(row) else {
            return;
        };
        if let Some(open) = tree.popup_of(owner) {
            tree.close_popup(open);
            return;
        }
        let items: Vec<MenuItem> = entries
            .iter()
            .map(|&(value, text, enabled)| MenuItem {
                value,
                icon: 0,
                text,
                enabled,
            })
            .collect();
        if items.is_empty() {
            return;
        }
        let icons = ImageList {
            file: 0,
            cell: [0, 0],
            sheet: [0, 0],
        };
        let popup =
            MenuPopup::new(MenuKind::GuildMember, owner, items, icons, None).with_button(0.0);
        let size = popup.size();
        let _ = tree.open_popup(owner, size, Box::new(popup));
    }

    /// The menu button of row `row`.
    fn arrow_of(&self, row: u32) -> Option<FrameId> {
        let mut rows = self.nav.as_ref()?.member_rows();
        rows.find(|(_, _, k)| *k == row).map(|&(_, arrow, _)| arrow)
    }

    /// Clears an invite box's edit after a send.
    pub fn clear_invite(&self, tree: &mut Tree, kind: u8) {
        if let Some(b) = self
            .nav
            .as_ref()
            .and_then(|n| n.all_invite_boxes().find(|b| b.kind == kind))
            && let Some(e) = tree.control_mut::<EditBox>(b.edit)
        {
            e.clear();
        }
    }

    /// The MOTD's edit mode: editing shows submit and cancel and makes the edit
    /// writable; leaving it shows edit. The Edit button's press (shots and
    /// tests): the MOTD writable, the key focus on it.
    pub fn edit_motd(&mut self, tree: &mut Tree) {
        self.set_motd_editing(tree, true);
    }

    fn set_motd_editing(&mut self, tree: &mut Tree, editing: bool) {
        let Some(nav) = &self.nav else {
            return;
        };
        let [_, _, edit, edit_btn, cancel, submit] = nav.motd;
        self.motd_editing = editing;
        // Shown with the right, enabled by the mode.
        let can = self.view.motd.can_edit;
        for b in [edit_btn, cancel, submit] {
            tree.set_visible(b, can);
        }
        tree.set_enabled(cancel, editing);
        tree.set_enabled(submit, editing);
        tree.set_enabled(edit_btn, !editing);
        show_motd(tree, edit, &self.view.motd.text, editing);
        if editing {
            tree.set_key_focus(Some(edit));
        }
    }

    /// The MOTD's submit: the edit's text goes to the host (`CtoS 190`), and the
    /// edit mode ends.
    fn submit_motd(&mut self, tree: &mut Tree, edit: FrameId) -> GuildNotify {
        let text = tree
            .control_mut::<EditBox>(edit)
            .map_or_default(|e| e.typed_units().to_vec());
        self.set_motd_editing(tree, false);
        GuildNotify::MotdSubmit(Typed(text))
    }

    /// A row's double click: the button it stands for, when that is shown and
    /// enabled (the press before it chose the row). An ally's visits its hall,
    /// or leaves the own hall; an invitation's accepts it; an online member's
    /// whispers.
    fn double_clicked(&mut self, tree: &mut Tree, id: FrameId) -> GuildNotify {
        let Some(nav) = &self.nav else {
            return self.double_clicked_invitation(tree, id);
        };
        if nav.ally_rows.iter().any(|(f, _)| *f == id) {
            let travel = [ally_button::LEAVE_HALL, ally_button::VISIT_HALL]
                .into_iter()
                .filter_map(|code| nav.ally_buttons.iter().find(|(c, _)| *c == code))
                .find(|(_, b)| tree.visible(*b));
            return match travel {
                Some(&(_, b)) if tree.is_enabled(b) => self.notify(tree, Notify::Activated(b)),
                _ => GuildNotify::Consumed,
            };
        }
        let member = nav.member_rows().find(|(f, _, _)| *f == id).map(|r| r.2);
        if let Some(row) = member {
            let online = self
                .view
                .categories
                .iter()
                .flat_map(|c| &c.rows)
                .any(|r| r.key == row && r.online);
            return if online {
                GuildNotify::MenuPick {
                    row,
                    value: MENU_WHISPER,
                }
            } else {
                GuildNotify::Consumed
            };
        }
        self.double_clicked_invitation(tree, id)
    }

    /// An invitation row's double click: its list's accept button.
    fn double_clicked_invitation(&mut self, tree: &mut Tree, id: FrameId) -> GuildNotify {
        let accept = self
            .incoming
            .iter()
            .chain(self.nav.as_ref().and_then(|n| n.ally_invites.as_ref()))
            .find(|l| l.rows.iter().any(|(f, _)| *f == id))
            .map(|l| l.accept);
        match accept {
            Some(b) if tree.visible(b) && tree.is_enabled(b) => {
                self.notify(tree, Notify::Activated(b))
            }
            Some(_) => GuildNotify::Consumed,
            None => GuildNotify::Pass(Notify::DoubleClicked(id)),
        }
    }

    /// A notify from the tree.
    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over the window's frames"
    )]
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> GuildNotify {
        if let Notify::CloseClicked(id) = n
            && id == self.window
        {
            return GuildNotify::Closed;
        }
        // A menu pick.
        if let Notify::Activated(id) = n
            && let Some(popup) = tree.control_mut::<MenuPopup>(id)
            && popup.kind() == MenuKind::GuildMember
        {
            let (owner, picked) = (popup.owner(), popup.take_picked());
            tree.close_popup(id);
            let row = self
                .nav
                .as_ref()
                .and_then(|nav| nav.member_rows().find(|(_, a, _)| *a == owner).map(|r| r.2));
            return match (row, picked) {
                (Some(row), Some(value)) => GuildNotify::MenuPick { row, value },
                _ => GuildNotify::Consumed,
            };
        }
        // The MOTD edit: Enter clicks Submit and Escape clicks Cancel. A click on
        // a disabled button does nothing (assumed), and the two are enabled only
        // while editing.
        if let Some(edit) = self.nav.as_ref().map(|nav| nav.motd[2])
            && matches!(n, Notify::Activated(id) | Notify::EditEscape(id) if id == edit)
        {
            if !self.motd_editing {
                return GuildNotify::Consumed;
            }
            if matches!(n, Notify::EditEscape(_)) {
                self.set_motd_editing(tree, false);
                return GuildNotify::Consumed;
            }
            return self.submit_motd(tree, edit);
        }
        if let Notify::DoubleClicked(id) = n {
            return self.double_clicked(tree, id);
        }
        let (Notify::Activated(id) | Notify::CheckedOn(id)) = n else {
            return GuildNotify::Pass(n);
        };
        // The confirm or the error box.
        if let Some((o, error)) = &self.overlay
            && let Some(&(slot, _)) = o.buttons.iter().find(|(_, b)| *b == id)
        {
            let error = *error;
            self.close_box(tree);
            return if error {
                GuildNotify::ErrorOk
            } else if slot == 6 {
                GuildNotify::PromptYes
            } else {
                GuildNotify::PromptNo
            };
        }
        // The invitation lists (the page's and the alliance's).
        let mut lists: Vec<&mut InviteList> = self.incoming.iter_mut().collect();
        if let Some(l) = self.nav.as_mut().and_then(|n| n.ally_invites.as_mut()) {
            lists.push(l);
        }
        for l in lists {
            if let Some(&(_, key)) = l.rows.iter().find(|(f, _)| *f == id) {
                l.chosen = Some(key);
                Self::mark_list(tree, l);
                return GuildNotify::Consumed;
            }
            if id == l.accept {
                return l
                    .chosen
                    .map_or(GuildNotify::Consumed, |row| GuildNotify::Accept {
                        kind: l.view.kind,
                        row,
                    });
            }
            if id == l.decline {
                return l
                    .chosen
                    .map_or(GuildNotify::Consumed, |row| GuildNotify::Decline {
                        kind: l.view.kind,
                        row,
                    });
            }
        }
        let Some(nav) = self.nav.as_mut() else {
            return GuildNotify::Pass(n);
        };
        if let Some(i) = nav.tabs.iter().position(|&t| t == id) {
            nav.active = i;
            for (j, &t) in nav.tabs.iter().enumerate() {
                if let Some(tab) = tree.control_mut::<Tab>(t) {
                    tab.set_checked(j == i);
                }
                tree.set_layer(t, page_tab_layer(j == i));
            }
            for (j, &b) in nav.bodies.iter().enumerate() {
                tree.set_visible(b, j == i);
            }
            return GuildNotify::Page(i);
        }
        if id == nav.travel {
            tree.set_enabled(nav.travel, false);
            return GuildNotify::Travel;
        }
        if let Some(c) = nav.categories.iter().find(|c| c.header == id) {
            return GuildNotify::Toggle(c.rank);
        }
        if let Some(&(_, _, row)) = nav.member_rows().find(|(_, a, _)| *a == id) {
            return GuildNotify::MenuOpen { row };
        }
        if let Some(c) = nav.ally_heads.iter().find(|c| c.header == id) {
            return GuildNotify::ToggleAllies(c.rank);
        }
        if let Some(b) = nav
            .all_invite_boxes()
            .find(|b| b.plus == id || b.edit == id)
        {
            let kind = b.kind;
            let name = tree
                .control_mut::<EditBox>(b.edit)
                .map_or_default(|e| e.typed_units().to_vec());
            if name.is_empty() {
                return GuildNotify::Consumed;
            }
            return GuildNotify::Invite {
                kind,
                name: Typed(name),
            };
        }
        let [_, _, edit, edit_btn, cancel, submit] = nav.motd;
        if id == edit_btn {
            self.set_motd_editing(tree, true);
            return GuildNotify::Consumed;
        }
        if id == cancel {
            self.set_motd_editing(tree, false);
            return GuildNotify::Consumed;
        }
        if id == submit {
            return self.submit_motd(tree, edit);
        }
        if let Some(&(_, key)) = nav.ally_rows.iter().find(|(f, _)| *f == id) {
            nav.ally_chosen = Some(key);
            Self::mark_allies(tree, nav, &self.view.alliance);
            self.layout(tree, None, None);
            return GuildNotify::Consumed;
        }
        if let Some(&(code, _)) = nav.ally_buttons.iter().find(|(_, b)| *b == id) {
            return GuildNotify::Ally {
                code,
                row: nav.ally_chosen,
            };
        }
        GuildNotify::Pass(n)
    }
}
