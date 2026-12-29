//! GWToolbox's Notepad window (`Windows/NotePadWindow.cpp`): a
//! movable, resizable window of note tabs, each a multi-line note the host
//! keeps on disk.
//!
//! | GWToolbox | here |
//! |---|---|
//! | the tab bar (`Reorderable`, `AutoSelectNewTabs`), the trailing `+` (`AddTab`) | [`TabStrip`]; [`NotepadWindow::frame`] |
//! | the close box on the active tab only, while there are two or more | the strip's `closable` |
//! | the tab's right-click menu: Rename, and Close while there are two or more | [`NotepadWindow::on_notify`] |
//! | Close asks "Are you sure you want to close this tab?" (`ConfirmDialog`, Yes / No), then `DeleteTab` | [`ConfirmBox`]; [`NotepadWindow::take_deleted`] |
//! | the rename box above the note, full width, focused, all selected: Enter keeps a non-empty name, leaving it cancels | [`NotepadWindow::frame`] |
//! | `ImGuiTabItemFlags_UnsavedDocument` while a tab is dirty | a `*` after its name ([`NotepadWindow::set_unsaved`]) |
//!
//! **OURS**: the window's place and the edit's skin are Eden's, its text at
//! GWToolbox's text size ([`NotepadWindow::set_text_px`]) (GWToolbox's
//! first-use size, 300 × 200); the text bound is GWToolbox's buffer,
//! `2024 * 16` bytes, as UTF-16 units less its terminator; the tab strip is
//! the page tab's art at the toolbox windows' tab height ([`TAB_H`]).
//!
//! Source: behaviour transcribed from GWToolbox++ `NotePadWindow.cpp`
//! (`origin/dev` `727a07bbb`).

use eden_client::eden_text::EdenText;
use eden_client::qol::notepad::Notes;
use eden_client::ui_art::RichText;

use super::dlg_msg::ConfirmBox;
use super::text::LabelText;
use super::tree::spec::Nonclient;
use super::widgets::drop_list::{DropList, DropListPopup};
use super::widgets::edit_box::{self, EditBox};
use super::widgets::tab_strip::{TabStrip, TabStripEvent};
use super::widgets::window_frame::{Window, client_border, style};
use super::{Control, FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The window's default rect (**OURS** place, GWToolbox's 300 × 200).
pub const DEFAULT_RECT: Rect = Rect::new(600.0, 300.0, 300.0, 200.0);
/// Its least size (**OURS**).
pub const MIN_SIZE: [Unit; 2] = [160.0, 100.0];
/// Resizable both ways.
const RESIZE_BOTH: [bool; 2] = [true, true];
/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable(RESIZE_BOTH);
/// GWToolbox's `text_buffer_length` (`2024 * 16`): the box's character
/// count, its terminator included, as the client's edit counts it (it keeps
/// one unit less, [`MAX_UNITS`]).
pub const MAX_CHARS: u32 = 2024 * 16;
/// The units a note holds.
pub const MAX_UNITS: usize = 2024 * 16 - 1;
/// The tab strip's height (the toolbox windows' tabs, **OURS**).
pub const TAB_H: Unit = 26.0;
/// The rename box's character count: GWToolbox's `tab_name_length`, its
/// terminator included.
const NAME_CHARS: u32 = 64;
/// The client's "Yes" and "No" (the close confirm's buttons).
const YES_NO: [u32; 2] = [0x19, 0x1a];
/// The close confirm's identity (**OURS**).
const CONFIRM_NAME: &str = "QolNotepadCloseConfirm";
/// The tab menu's width, units (**OURS**).
const MENU_W: Unit = 120.0;

/// A pending rename (GWToolbox's `renaming_tab`): the tab, its box once
/// that tab shows, and whether the box has had the focus.
#[derive(Debug)]
struct Rename {
    tab: u32,
    field: Option<FrameId>,
    focused: bool,
}

/// The open window.
#[derive(Debug)]
pub struct NotepadWindow {
    /// The window frame.
    pub window: FrameId,
    /// The tab strip.
    pub strip: FrameId,
    /// The active tab's edit box.
    pub edit: FrameId,
    notes: Notes,
    active: usize,
    unsaved: Vec<u32>,
    rename: Option<Rename>,
    /// The open tab menu and its tab.
    menu: Option<(FrameId, u32)>,
    /// The open close confirm and its tab.
    confirm: Option<(ConfirmBox, u32)>,
    deleted: Vec<u32>,
}

impl NotepadWindow {
    /// Opens it titled `title` on `notes` (none: GWToolbox's `"Note 1"`),
    /// tab `active` shown.
    pub fn open(tree: &mut Tree, title: &str, mut notes: Notes, active: usize) -> Self {
        if notes.tabs.is_empty() {
            notes.add("Note 1", None);
        }
        let active = active.min(notes.tabs.len().saturating_sub(1));
        let chrome = Window::new(
            RichText::from_text(title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("notepad_window");
        let window = super::widgets::window_frame::add_window(
            tree,
            DEFAULT_RECT,
            Box::new(chrome),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
                super::window_styles::WindowKind::Toolbox,
                MIN_SIZE,
            ),
            None,
            "QolNotepad",
        );
        // Its saved place and size (the children are laid out below).
        super::toolbox::place(tree, window, super::toolbox::key::NOTEPAD);
        //At s3/s4 the
        // default place ran past the screen's right edge.
        super::toolbox::keep_on_screen(tree, window);
        let strip = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(TabStrip::new())),
        );
        let mut edit = EditBox::new();
        edit.set_multi_line(true);
        edit.set_max_char_count(MAX_CHARS);
        let edit = tree.add(window, FrameSpec::new(Rect::default(), Box::new(edit)));
        let mut w = Self {
            window,
            strip,
            edit,
            notes,
            active,
            unsaved: Vec::new(),
            rename: None,
            menu: None,
            confirm: None,
            deleted: Vec::new(),
        };
        w.load_active(tree);
        w.layout(tree);
        w
    }

    /// The active tab's note into the edit (cut first: the box refuses an
    /// over-long insert whole).
    fn load_active(&self, tree: &mut Tree) {
        let text = self
            .notes
            .tabs
            .get(self.active)
            .map_or(&[][..], |t| &t.text[..]);
        if let Some(e) = tree.control_mut::<EditBox>(self.edit) {
            let _ = e.set_text(text.get(..MAX_UNITS).unwrap_or(text));
        }
    }

    /// The edit's text into the active tab.
    fn store_active(&mut self, tree: &mut Tree) {
        let text = tree
            .control_mut::<EditBox>(self.edit)
            .map_or_default(|e| e.typed_units().to_vec());
        if let Some(tab) = self.notes.tabs.get_mut(self.active) {
            tab.text = text;
        }
    }

    /// The tabs, the active one's note as typed.
    pub fn notes(&mut self, tree: &mut Tree) -> &Notes {
        self.store_active(tree);
        &self.notes
    }

    /// The shown tab's index.
    #[must_use]
    pub const fn active(&self) -> usize {
        self.active
    }

    /// The tabs whose notes are not on disk yet (their `*`).
    pub fn set_unsaved(&mut self, ids: &[u32]) {
        ids.clone_into(&mut self.unsaved);
    }

    /// The tabs closed since the last call (the host removes their files).
    pub fn take_deleted(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.deleted)
    }

    /// The rename box, removed (GWToolbox's `renaming_tab = -1`).
    fn end_rename(&mut self, tree: &mut Tree) {
        if let Some(field) = self.rename.take().and_then(|r| r.field) {
            if tree.key_focus() == Some(field) {
                tree.set_key_focus(None);
            }
            tree.remove(field);
        }
    }

    /// Shows tab `at`: a shown rename box loses its focus and ends.
    fn select(&mut self, tree: &mut Tree, at: usize) {
        self.store_active(tree);
        if self.rename.as_ref().is_some_and(|r| r.field.is_some()) {
            self.end_rename(tree);
        }
        self.active = at.min(self.notes.tabs.len().saturating_sub(1));
        self.load_active(tree);
    }

    /// The tab menu at `at` (absolute) for tab `tab`.
    fn open_menu(&mut self, tree: &mut Tree, tab: usize, at: [Unit; 2]) {
        let Some(id) = self.notes.tabs.get(tab).map(|t| t.id) else {
            return;
        };
        let mut items = vec![LabelText::eden(EdenText::QolNotepadRename)];
        if self.notes.tabs.len() > 1 {
            items.push(LabelText::eden(EdenText::QolNotepadClose));
        }
        let popup = DropList::new(items, TextSource::Runtime, usize::MAX).popup(self.strip);
        let size = [MENU_W, popup.check_height()];
        if let Some(open) = tree.open_popup(self.strip, size, Box::new(popup)) {
            let r = Rect::new(at[0], at[1], size[0], size[1]);
            tree.set_rect(
                open,
                super::tree::spec::keep_in_view(r, tree.scale().screen),
            );
            self.menu = Some((open, id));
        }
    }

    /// GWToolbox's `ConfirmDialog` before closing tab `id`.
    fn ask_close(&mut self, tree: &mut Tree, id: u32) {
        if let Some((old, _)) = self.confirm.take() {
            old.close(tree);
        }
        let body = (
            LabelText::eden(EdenText::QolNotepadCloseAsk),
            TextSource::Runtime,
        );
        let confirm = ConfirmBox::open_body(tree, body, YES_NO, 0, CONFIRM_NAME);
        self.confirm = Some((confirm, id));
    }

    /// GWToolbox's `DeleteTab` on the confirm's Yes.
    fn delete(&mut self, tree: &mut Tree, id: u32) {
        let Some(at) = self.notes.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.store_active(tree);
        let Some(id) = self.notes.delete(at) else {
            return;
        };
        self.deleted.push(id);
        if self.rename.as_ref().is_some_and(|r| r.tab == id) {
            self.end_rename(tree);
        }
        if at < self.active {
            self.active = self.active.saturating_sub(1);
        }
        self.active = self.active.min(self.notes.tabs.len().saturating_sub(1));
        self.load_active(tree);
    }

    /// Each frame: the strip's clicks, the confirm's answer, the rename
    /// box's focus, then the layout.
    pub fn frame(&mut self, tree: &mut Tree) {
        let events = tree
            .control_mut::<TabStrip>(self.strip)
            .map_or_default(TabStrip::take_events);
        for ev in events {
            match ev {
                TabStripEvent::Select(at) => self.select(tree, at),
                TabStripEvent::Add => {
                    let at = self.notes.add("", None);
                    self.select(tree, at);
                }
                TabStripEvent::Close(at) => {
                    if let Some(id) = self.notes.tabs.get(at).map(|t| t.id) {
                        self.ask_close(tree, id);
                    }
                }
                TabStripEvent::Menu { tab, at } => self.open_menu(tree, tab, at),
                TabStripEvent::Move { from, to } => {
                    self.store_active(tree);
                    self.notes.move_tab(from, to);
                    self.active = to;
                }
            }
        }
        if let Some((confirm, id)) = &self.confirm
            && let Some(yes) = confirm.take_answer(tree)
        {
            let id = *id;
            if let Some((c, _)) = self.confirm.take() {
                c.close(tree);
            }
            if yes {
                self.delete(tree, id);
            }
        }
        // Closed by the tree (a press outside it, Esc).
        if self
            .menu
            .is_some_and(|(id, _)| tree.popup_of(self.strip) != Some(id))
        {
            self.menu = None;
        }
        self.rename_frame(tree);
        self.layout(tree);
    }

    /// The rename box shows with its tab, takes the focus once, and ends
    /// when it loses it (`IsItemDeactivated`).
    fn rename_frame(&mut self, tree: &mut Tree) {
        let active_id = self.notes.tabs.get(self.active).map(|t| t.id);
        let Some(rename) = &mut self.rename else {
            return;
        };
        let mut end = false;
        match rename.field {
            None if Some(rename.tab) == active_id => {
                let name = self
                    .notes
                    .tabs
                    .get(self.active)
                    .map_or_default(|t| t.name.encode_utf16().collect::<Vec<_>>());
                let mut field = EditBox::new();
                field.set_max_char_count(NAME_CHARS);
                field.set_submit_on_enter(true);
                let _ = field.set_text(&name);
                let id = tree.add(
                    self.window,
                    FrameSpec::new(Rect::default(), Box::new(field)),
                );
                tree.set_key_focus(Some(id));
                rename.field = Some(id);
            }
            None => {}
            Some(field) => {
                if tree.key_focus() == Some(field) {
                    rename.focused = true;
                } else if rename.focused || Some(rename.tab) != active_id {
                    end = true;
                }
            }
        }
        if end {
            self.end_rename(tree);
        }
    }

    /// The layout alone, as [`Self::frame`] runs it: for a host that lays
    /// the window out at its size without its clicks (a shot page).
    pub fn relayout(&mut self, tree: &mut Tree) {
        self.layout(tree);
    }

    /// The strip on top, the rename box under it while shown, the note
    /// below; the strip's tabs follow the notes.
    fn layout(&mut self, tree: &mut Tree) {
        let [w, h] = tree.content_size(self.window);
        // A fixed child's rect is in the window's frame: past its border.
        let [x, top, _, _] = tree
            .control_mut::<Window>(self.window)
            .and_then(|c| c.client_border())
            .unwrap_or_default();
        tree.set_rect(self.strip, Rect::new(x, top, w, TAB_H));
        let mut y = TAB_H;
        if let Some(field) = self.rename.as_ref().and_then(|r| r.field) {
            let fh = edit_box::native_height(tree.scale());
            tree.set_rect(field, Rect::new(x, top + y, w, fh));
            y += fh;
        }
        tree.set_rect(self.edit, Rect::new(x, top + y, w, (h - y).max(0.0)));
        let names = self
            .notes
            .tabs
            .iter()
            .map(|t| {
                if self.unsaved.contains(&t.id) {
                    RichText::from_text(&format!("{} *", t.name))
                } else {
                    RichText::from_text(&t.name)
                }
            })
            .collect();
        let closable = self.notes.tabs.len() > 1;
        if let Some(s) = tree.control_mut::<TabStrip>(self.strip) {
            s.set_tabs(names, self.active, closable);
        }
    }

    /// A notify: the tab menu's pick or the rename box's Enter; `true`
    /// when taken.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Notify::Activated(id) = notify else {
            return false;
        };
        if let Some((menu, tab)) = self.menu.filter(|&(m, _)| m == id) {
            let picked = tree
                .control_mut::<DropListPopup>(menu)
                .and_then(DropListPopup::take_picked);
            tree.close_popup(menu);
            self.menu = None;
            match picked {
                Some(0) => {
                    self.end_rename(tree);
                    self.rename = Some(Rename {
                        tab,
                        field: None,
                        focused: false,
                    });
                }
                Some(1) => self.ask_close(tree, tab),
                _ => {}
            }
            return true;
        }
        let field = self.rename.as_ref().and_then(|r| r.field);
        if field == Some(id) {
            let typed = tree
                .control_mut::<EditBox>(id)
                .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
            let tab = self.rename.as_ref().map(|r| r.tab);
            if let Some(at) = self.notes.tabs.iter().position(|t| Some(t.id) == tab) {
                self.notes.rename(at, &typed);
            }
            self.end_rename(tree);
            return true;
        }
        false
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// The note's text size, GWToolbox px
    /// (`NotePadWindow::Settings::font_size`), read every frame.
    pub fn set_text_px(&self, tree: &mut Tree, px: u32) {
        if let Some(e) = tree.control_mut::<EditBox>(self.edit) {
            e.set_text_px(Some(px));
        }
    }

    /// Opens the rename box on the active tab, as its menu's Rename does
    /// (a shot page's).
    pub fn rename_active(&mut self, tree: &mut Tree) {
        if let Some(tab) = self.notes.tabs.get(self.active).map(|t| t.id) {
            self.end_rename(tree);
            self.rename = Some(Rename {
                tab,
                field: None,
                focused: false,
            });
            self.rename_frame(tree);
            self.layout(tree);
        }
    }

    /// Removes the window, its menu and its confirm.
    pub fn close(mut self, tree: &mut Tree) {
        if let Some((menu, _)) = self.menu.take() {
            tree.close_popup(menu);
        }
        if let Some((c, _)) = self.confirm.take() {
            c.close(tree);
        }
        self.end_rename(tree);
        if tree.key_focus() == Some(self.edit) {
            tree.set_key_focus(None);
        }
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
