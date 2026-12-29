//! The titled, bordered list of skill rows the tome and the capture dialogs
//! carry.

use eden_client::skill::SkillId;
use eden_client::ui_strings::StringKey;

use super::super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::super::skills_window::{ENTRY_H, SkillEntry, ViewMode};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::{FrameId, Rect, TextSource, Tree, Unit};
use super::add;
use super::unlock_skill::RowView;

/// The skill list frame's size: 4 before the title …
const TITLE_TOP: Unit = 4.0;
/// … and 2 between it and the bordered view.
const TITLE_GAP: Unit = 2.0;
/// The list title's and a heading's style.
pub(super) const HEADER_STYLE: u32 = 8;

/// A style-8 label.
pub(super) fn header(tree: &mut Tree, parent: FrameId, key: StringKey) -> FrameId {
    let id = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(key)),
            TextSource::Runtime,
            HEADER_STYLE,
            0,
            LayoutFlags(LayoutFlags::NO_WRAP),
        )),
    );
    tree.set_mouse_enabled(id, false);
    id
}

/// The list's frames and rows.
#[derive(Debug)]
pub(super) struct SkillList {
    title: FrameId,
    list_box: FrameId,
    list: FrameId,
    pub(super) rows: Vec<FrameId>,
    /// Each row's skill ([`Self::hovered_skill`]).
    row_skills: Vec<SkillId>,
}

impl SkillList {
    /// The title `key`, the box and the scrolled list, child `code` of
    /// `window`.
    pub(super) fn open(tree: &mut Tree, window: FrameId, key: StringKey, code: u32) -> Self {
        let title = header(tree, window, key);
        let list_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let list = add(tree, window, Box::new(ScrollView::new(0.0)));
        tree.set_identity(list, Some(code), None);
        Self {
            title,
            list_box,
            list,
            rows: Vec::new(),
            row_skills: Vec::new(),
        }
    }

    /// Re-projects the title `key` and `rows`.
    pub(super) fn update(&mut self, tree: &mut Tree, key: StringKey, rows: &[RowView]) {
        if let Some(l) = tree.control_mut::<Label>(self.title) {
            l.set_key(key);
        }
        let same = self.rows.len() == rows.len()
            && self.rows.iter().zip(rows).all(|(&id, v)| {
                tree.control_mut::<SkillEntry>(id)
                    .is_some_and(|e| e.skill() == v.skill.skill)
            });
        if !same {
            for id in self.rows.drain(..) {
                tree.remove(id);
            }
            for v in rows {
                let id = add(
                    tree,
                    self.list,
                    Box::new(SkillEntry::new(v.skill, ViewMode::List)),
                );
                self.rows.push(id);
            }
        }
        for (&id, v) in self.rows.iter().zip(rows) {
            if let Some(e) = tree.control_mut::<SkillEntry>(id) {
                e.set_selected(v.selected);
            }
        }
        self.row_skills = rows.iter().map(|v| v.skill.skill).collect();
    }

    /// Places the list in `area`, its title `title_h` tall.
    pub(super) fn layout(&self, tree: &mut Tree, area: Rect, title_h: Unit) {
        let title = Rect::new(area.x, area.y + TITLE_TOP, area.w, title_h);
        tree.set_rect(self.title, title);
        let view_top = title.y + title.h + TITLE_GAP;
        let boxed = Rect::new(
            area.x,
            view_top,
            area.w,
            (area.y + area.h - view_top).max(0.0),
        );
        tree.set_rect(self.list_box, boxed);
        let [bl, bt, br, bb] = BOX_BORDER;
        let list = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, list);
        let row_w = (list.w - BAR_WIDTH - CONTENT_GAP).max(0.0);
        let mut y: Unit = 0.0;
        for &id in &self.rows {
            tree.set_rect(id, Rect::new(0.0, y, row_w, ENTRY_H));
            y += ENTRY_H;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
    }

    /// The list row under the pointer and its skill — the client registers the
    /// skill tip on the row's own frame, as in the skills window.
    pub(super) fn hovered_skill(&self, tree: &Tree) -> Option<(SkillId, FrameId)> {
        let hovered = tree.hovered()?;
        let i = self.rows.iter().position(|&r| r == hovered)?;
        Some((*self.row_skills.get(i)?, hovered))
    }

    /// The skill of row `id`, if it is one.
    pub(super) fn picked(&self, tree: &mut Tree, id: FrameId) -> Option<u32> {
        self.rows
            .iter()
            .find(|&&r| r == id)
            .and_then(|&r| tree.control_mut::<SkillEntry>(r).map(|e| e.skill().0))
    }
}
