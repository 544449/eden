//! What the host feeds the open window and takes from it.

use super::super::list_edit::{ListContext, ListEditor, ListEvent};
use super::super::widgets::button::Button;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_view::ScrollView;
use super::super::{FrameId, FrameView, Tree};
use super::pages::{Action, Row};
use super::{OptionsWindow, pages};
use eden_client::keybinds::KeyBinds;
use eden_client::qol::lists::{ListId, Lists, Row as ListRow};
use eden_client::ui_strings::StringKey;

impl OptionsWindow {
    /// The list rows' editors over `lists` (the host's), the
    /// maps named as `context` names them. Call once after [`Self::open`];
    /// a list row shows only its heading until then.
    pub fn set_lists(&mut self, tree: &mut Tree, lists: &Lists, context: &ListContext) {
        for b in &self.rows {
            let (Row::List { list, .. }, Some(frame)) = (b.row, b.control) else {
                continue;
            };
            if self.lists.iter().any(|e| e.frame() == frame) {
                continue;
            }
            let editor = ListEditor::build(tree, frame, list, lists.get(list), context.clone());
            self.lists.push(editor);
        }
        self.relayout(tree);
    }

    /// Each list edited since the last call, as it now
    /// stands.
    pub fn take_lists(&mut self) -> Vec<(ListId, Vec<ListRow>)> {
        let changed = std::mem::take(&mut self.lists_changed);
        changed
            .into_iter()
            .filter_map(|id| {
                self.lists
                    .iter()
                    .find(|e| e.id() == id)
                    .map(|e| (id, e.rows().to_vec()))
            })
            .collect()
    }

    /// The list whose "Add current target" was pressed
    /// since the last call.
    pub fn take_add_target(&mut self) -> Option<ListId> {
        self.add_target.take()
    }

    /// The host's row appended to `list`'s editor,
    /// saved as an edit ([`Self::take_lists`]); `false` without the editor.
    pub fn push_list_row(&mut self, tree: &mut Tree, list: ListId, row: ListRow) -> bool {
        let Some(editor) = self.lists.iter_mut().find(|e| e.id() == list) else {
            return false;
        };
        if editor.push_row(tree, row) == ListEvent::Changed && !self.lists_changed.contains(&list) {
            self.lists_changed.push(list);
        }
        self.relayout(tree);
        true
    }

    /// The host's rows for `list`, shown in its open editor
    /// (not an edit: nothing is reported back).
    pub fn set_list_rows(&mut self, tree: &mut Tree, list: ListId, rows: Vec<ListRow>) {
        if let Some(editor) = self.lists.iter_mut().find(|e| e.id() == list) {
            editor.set_rows(tree, rows);
            self.relayout(tree);
        }
    }

    /// Whether an NPC is targeted, for every editor's
    /// "Add current target".
    pub fn set_target_available(&mut self, tree: &mut Tree, available: bool) {
        for editor in &mut self.lists {
            editor.set_target_available(tree, available);
        }
    }

    /// The editor of `list` (a probe for tests and shots).
    #[must_use]
    pub fn list_editor(&self, list: ListId) -> Option<&ListEditor> {
        self.lists.iter().find(|e| e.id() == list)
    }

    /// **OURS, shots only**: `list`'s page shown with its
    /// heading at the top, kept there each frame ([`Self::layout_tabs`]) as
    /// the rows' heights land.
    pub fn reveal_list(&mut self, tree: &mut Tree, list: ListId) {
        self.reveal = Some(list);
        let Some(k) = self
            .rows
            .iter()
            .position(|b| matches!(b.row, Row::List { list: l, .. } if l == list))
        else {
            return;
        };
        let page = self.rows.get(k).map_or(0, |b| b.page);
        self.goto_page(page);
        self.show(tree);
        self.scroll_to_list(tree);
    }

    /// The revealed list's heading at the top of its page.
    pub(super) fn scroll_to_list(&self, tree: &mut Tree) {
        let Some(list) = self.reveal else {
            return;
        };
        let Some(b) = self
            .rows
            .iter()
            .find(|b| matches!(b.row, Row::List { list: l, .. } if l == list))
        else {
            return;
        };
        let (Some(&view), Some(row)) = (self.views.get(b.page), b.label.and_then(|l| tree.rect(l)))
        else {
            return;
        };
        let Some(rect) = tree.abs_rect(view) else {
            return;
        };
        let scale = *tree.scale();
        if let Some(v) = tree.control_mut::<ScrollView>(view) {
            // The range follows the content first (a still advance).
            v.on_advance(&FrameView::new(view, rect, &scale), 0.0);
            #[allow(clippy::cast_possible_truncation, reason = "frame units")]
            v.set_pos(row.y.round() as i32);
        }
    }

    /// (a shot's): every page scrolled to its end.
    pub fn scroll_to_end(&self, tree: &mut Tree) {
        let scale = *tree.scale();
        for &view in &self.views {
            let Some(rect) = tree.abs_rect(view) else {
                continue;
            };
            if let Some(v) = tree.control_mut::<ScrollView>(view) {
                v.on_advance(&FrameView::new(view, rect, &scale), 0.0);
                let end = v.range(rect.h).max_pos();
                v.set_pos(end);
            }
        }
    }

    /// The Drops page's "Spawn all blocked
    /// items (n)" shows `blocked` (`ItemDrops.cpp` 698: the count is the
    /// blocked drops'); `true` once after it was pressed.
    pub fn blocked_drops(&mut self, tree: &mut Tree, blocked: usize) -> bool {
        let key = StringKey::Eden {
            text: eden_client::eden_text::EdenText::OptionsSpawnBlockedDrops,
            num: Some(u32::try_from(blocked).unwrap_or(u32::MAX)),
        };
        for id in self.buttons_of(Action::SpawnBlockedDrops) {
            if let Some(button) = tree.control_mut::<Button>(id) {
                button.set_label_key(key);
            }
        }
        std::mem::take(&mut self.spawn_blocked)
    }

    /// The favor sound's "Reset": its confirm (GWToolbox's `ConfirmButton`,
    /// "Are you sure you want to continue?"), opened once.
    pub fn ask_reset(&mut self, tree: &mut Tree) {
        if self.confirm.is_some() {
            return;
        }
        let c = super::super::item_drop::DropConfirm::open(tree, 0, 0);
        c.set_prompt(
            tree,
            StringKey::Eden {
                text: eden_client::eden_text::EdenText::OptionsFavorSoundResetConfirm,
                num: None,
            },
        );
        self.confirm = Some(c);
    }

    /// The open "Reset" confirm's `(OK, Cancel)` buttons.
    #[must_use]
    pub fn confirm_buttons(&self) -> Option<(FrameId, FrameId)> {
        self.confirm
            .as_ref()
            .map(super::super::item_drop::DropConfirm::buttons)
    }

    /// A host line ([`Row::Status`]): `line` (its text and colour, `None`
    /// the style's), or the row hidden with `None`. A shown or hidden row
    /// lays the page again.
    pub fn set_status(
        &mut self,
        tree: &mut Tree,
        status: pages::Status,
        line: Option<(StringKey, Option<[u8; 4]>)>,
    ) {
        self.update_status(tree, status, line.is_some(), |l| {
            let Some((key, colour)) = line else {
                return false;
            };
            let new = l.text_key() != Some(key);
            l.set_key(key);
            l.set_colour(colour);
            new
        });
    }

    /// A host line ([`Row::Status`]) of runtime text, not parsed (the voice
    /// log): `line` its text and colour, or the row hidden with `None`.
    pub fn set_status_text(
        &mut self,
        tree: &mut Tree,
        status: pages::Status,
        line: Option<(&str, Option<[u8; 4]>)>,
    ) {
        self.update_status(tree, status, line.is_some(), |l| {
            let Some((text, colour)) = line else {
                return false;
            };
            let rich = super::super::ui_art::RichText::from_text(text);
            let new = Label::text(l).authored() != Some(&rich);
            l.set_authored(text);
            l.set_colour(colour);
            new
        });
    }

    /// `status`'s lines written by `write` (`true`: a new text, which may
    /// wrap to another height and is measured again) and shown or hidden.
    fn update_status(
        &mut self,
        tree: &mut Tree,
        status: pages::Status,
        shown: bool,
        mut write: impl FnMut(&mut Label) -> bool,
    ) {
        let mut moved = false;
        for b in &self.rows {
            let (Row::Status(s), Some(id)) = (b.row, b.label) else {
                continue;
            };
            if s != status {
                continue;
            }
            let mut remeasure = tree.control_mut::<Label>(id).is_some_and(&mut write);
            if tree.visible(id) != shown {
                tree.set_visible(id, shown);
                (moved, remeasure) = (true, true);
            }
            if remeasure && let Some(page) = self.measured.get_mut(b.page) {
                *page = None;
            }
        }
        if moved {
            self.relayout(tree);
        }
    }

    /// The rows `which` picks shown or hidden (a hidden row takes no
    /// height); a change lays the page again. The text-to-speech rows the
    /// chosen provider has (`DrawSettingsInternal`'s `is_api_locked_down`).
    pub fn set_rows_shown(&mut self, tree: &mut Tree, which: impl Fn(&Row) -> bool, shown: bool) {
        let mut moved = false;
        for b in self.rows.iter().filter(|b| which(&b.row)) {
            for id in [b.label, b.control, b.value].into_iter().flatten() {
                if tree.visible(id) != shown {
                    tree.set_visible(id, shown);
                    moved = true;
                }
            }
        }
        if moved {
            self.relayout(tree);
        }
    }

    /// The buttons of `action`.
    pub(super) fn buttons_of(&self, action: Action) -> impl Iterator<Item = FrameId> + '_ {
        self.rows.iter().filter_map(move |b| match b.row {
            Row::Button { action: a, .. } if a == action => b.control,
            _ => None,
        })
    }

    /// `action`'s buttons labelled `key` (the sign-up link's provider).
    pub fn set_action_label(&mut self, tree: &mut Tree, action: Action, key: StringKey) {
        for id in self.buttons_of(action) {
            if let Some(button) = tree.control_mut::<Button>(id) {
                button.set_label_key(key);
            }
        }
    }

    /// The host's buttons pressed since the last call ("Check Now", the
    /// favor sound's "Play").
    pub fn take_pressed(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.pressed)
    }

    /// Interface's "Undo Changes" was pressed since the last call: the host
    /// puts the layout back as it was when the page opened.
    pub fn take_undo(&mut self) -> bool {
        std::mem::take(&mut self.undo)
    }

    /// Enables or disables `action`'s buttons (the host's verdict, e.g.
    /// "Undo Changes" while something moved since the page opened).
    pub fn set_action_enabled(&self, tree: &mut Tree, action: Action, enabled: bool) {
        for id in self.buttons_of(action) {
            tree.set_enabled(id, enabled);
        }
    }

    /// The binds, once after the Control page changed them.
    pub fn take_binds(&mut self) -> Option<KeyBinds> {
        if !std::mem::take(&mut self.binds_changed) {
            return None;
        }
        self.keys.as_ref().map(|(_, pane)| pane.binds().clone())
    }
}
