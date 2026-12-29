//! The access key entry, `[ActCdKey]` (640 x 435): `Header`, `Explain` and
//! the five key groups with their dashes at y 310. The account-create screen's
//! key page and Edit Account's key path (its state 0, `CdKey`) both use it.
//!
//! The key is account data: never logged, shown only in these edits,
//! cleared when a screen is done with it ([`KeyEntry::clear`]).

use eden_client::ui_art::RichText;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::super::layout::{FramePosition, frame_flags};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::label::Label;
use super::super::{FrameId, FrameSpec, Rect, TextSource, Tree, Unit};
use super::account_create::{PAGE_STYLE, ctl, def_size};

/// The client's string ids.
pub mod text {
    /// `Header`: the key page's heading (account create re-texts it per region).
    pub const HEADER: u32 = 0x6d2a;
    /// `Explain`.
    pub const EXPLAIN: u32 = 0x7a0b;
}

/// The key page's form.
pub const FORM: &str = "ActCdKey";
/// Its retail size.
const RETAIL_SIZE: [u16; 2] = [640, 435];
/// One key group's character limit.
pub const KEY_GROUP_CHARS: u32 = 6;
/// A key group's length that moves the focus on.
const KEY_GROUP_FULL: usize = 5;
/// The length of a whole key.
pub const KEY_LEN: usize = 25;
/// The separators' text style.
const SEPARATOR_STYLE: u32 = 7;
/// A text row's height where the form gives size 0, design units.
const TEXT_H: Unit = 20.0;

/// The five groups' form lines (name, retail `x, y, w, h`).
const GROUPS: [(&str, [i16; 4]); 5] = [
    ("EditKeyGroup1", [10, 310, 110, 0]),
    ("EditKeyGroup2", [136, 310, 110, 0]),
    ("EditKeyGroup3", [262, 310, 110, 0]),
    ("EditKeyGroup4", [388, 310, 110, 0]),
    ("EditKeyGroup5", [516, 310, 110, 0]),
];
/// The four dashes' form lines.
const SEPARATORS: [(&str, [i16; 4]); 4] = [
    ("TxtSeparator1", [120, 310, 16, 0]),
    ("TxtSeparator2", [246, 310, 16, 0]),
    ("TxtSeparator3", [372, 310, 16, 0]),
    ("TxtSeparator4", [498, 310, 16, 0]),
];

fn add(tree: &mut Tree, parent: FrameId, control: Box<dyn super::super::Control>) -> FrameId {
    tree.add_anchored(
        parent,
        FrameSpec::new(Rect::default(), control),
        frame_flags::LEFT | frame_flags::TOP,
    )
}

fn label(tree: &mut Tree, parent: FrameId, id: u32, style: u32) -> FrameId {
    let f = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(StringKey::Id(id))),
            TextSource::Authored(id),
            style,
            0,
            LayoutFlags(0),
        )),
    );
    tree.set_mouse_enabled(f, false);
    f
}

/// The dash between two key boxes.
fn separator(tree: &mut Tree, parent: FrameId) -> FrameId {
    let frame = add(
        tree,
        parent,
        Box::new(Label::new(
            RichText::plain("-"),
            TextSource::None,
            SEPARATOR_STYLE,
            0,
            LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
        )),
    );
    tree.set_mouse_enabled(frame, false);
    frame
}

/// The key entry's frames, children of a page frame.
#[derive(Debug)]
pub struct KeyEntry {
    /// The five groups ([`EditBox`]), `EditKeyGroup1..5`.
    pub groups: [FrameId; 5],
    /// `TxtSeparator1..4`.
    separators: [FrameId; 4],
    /// `Header` and `Explain`.
    pub texts: [FrameId; 2],
}

impl KeyEntry {
    /// The entry under the page frame `parent`.
    pub fn new(tree: &mut Tree, parent: FrameId) -> Self {
        let groups = std::array::from_fn(|_| {
            let mut edit = EditBox::new();
            edit.set_max_char_count(KEY_GROUP_CHARS);
            add(tree, parent, Box::new(edit))
        });
        let texts = [
            label(tree, parent, text::HEADER, PAGE_STYLE),
            label(tree, parent, text::EXPLAIN, 0),
        ];
        let separators = std::array::from_fn(|_| separator(tree, parent));
        Self {
            groups,
            separators,
            texts,
        }
    }

    /// The groups and dashes shown or hidden (the texts stay as they are).
    pub fn set_entry_visible(&self, tree: &mut Tree, shown: bool) {
        for id in self.groups.into_iter().chain(self.separators) {
            tree.set_visible(id, shown);
        }
    }

    /// The entry and its texts shown or hidden.
    pub fn set_visible(&self, tree: &mut Tree, shown: bool) {
        self.set_entry_visible(tree, shown);
        for id in self.texts {
            tree.set_visible(id, shown);
        }
    }

    /// `[ActCdKey]`'s own size.
    #[must_use]
    pub fn page_size(forms: Option<&UiForms>) -> [Unit; 2] {
        def_size(forms, FORM, RETAIL_SIZE)
    }

    /// Places the entry by `[ActCdKey]`, the form centred in `page` (the
    /// parent's size).
    pub fn place(&self, tree: &mut Tree, forms: Option<&UiForms>, page: [Unit; 2]) {
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let key_page = Self::page_size(forms);
        let key_at = [(page[0] - key_page[0]) * 0.5, (page[1] - key_page[1]) * 0.5];
        let key_rect = |name: &'static str, retail: [i16; 4]| {
            let [x, y, w, h] = ctl(forms, FORM, name, retail);
            Rect::new(
                key_at[0] + x,
                key_at[1] + y,
                w,
                if h > 0.0 { h } else { TEXT_H },
            )
        };
        for (&id, (name, retail)) in self.groups.iter().zip(GROUPS) {
            tree.set_position(
                id,
                FramePosition::from_rect(key_rect(name, retail), page, flags),
            );
        }
        for (&id, (name, retail)) in self.separators.iter().zip(SEPARATORS) {
            tree.set_position(
                id,
                FramePosition::from_rect(key_rect(name, retail), page, flags),
            );
        }
        let wide = |name: &'static str, retail: [i16; 4]| {
            let r = key_rect(name, retail);
            Rect::new(r.x, r.y, r.w, 2.0 * TEXT_H)
        };
        tree.set_position(
            self.texts[0],
            FramePosition::from_rect(key_rect("Header", [10, 250, 620, 0]), page, flags),
        );
        tree.set_position(
            self.texts[1],
            FramePosition::from_rect(wide("Explain", [10, 280, 620, 0]), page, flags),
        );
    }

    /// An edit change in group `id`: a group that reaches 5 units moves the
    /// focus to the next. Returns whether `id` is a group.
    pub fn edit_changed(&self, tree: &mut Tree, id: FrameId) -> bool {
        let Some(i) = self.groups.iter().position(|&k| k == id) else {
            return false;
        };
        let full = tree
            .control_mut::<EditBox>(id)
            .is_some_and(|e| e.typed_units().len() == KEY_GROUP_FULL);
        if full && let Some(&next) = self.groups.iter().skip(i).nth(1) {
            tree.set_key_focus(Some(next));
        }
        true
    }

    /// Whether the five groups' lengths sum to 25.
    #[must_use]
    pub fn filled(&self, tree: &mut Tree) -> bool {
        let total: usize = self
            .groups
            .iter()
            .map(|&id| {
                tree.control_mut::<EditBox>(id)
                    .map_or(0, |e| e.typed_units().len())
            })
            .sum();
        total == KEY_LEN
    }

    /// The key as `CtoA 28` / `30` send it: the five groups joined, no
    /// dashes. Account data: never logged.
    #[must_use]
    pub fn key(&self, tree: &mut Tree) -> String {
        let mut units = Vec::new();
        for &id in &self.groups {
            if let Some(e) = tree.control_mut::<EditBox>(id) {
                units.extend_from_slice(e.typed_units());
            }
        }
        let key = String::from_utf16_lossy(&units);
        units.fill(0);
        key
    }

    /// The groups emptied, their storage zeroed: the key is gone from the
    /// screen.
    pub fn clear(&self, tree: &mut Tree) {
        for &id in &self.groups {
            if let Some(e) = tree.control_mut::<EditBox>(id) {
                e.clear();
            }
        }
    }
}
