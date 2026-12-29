//! The ground-drop item quantity prompt (text `0x327`,
//! an edit, a "Max ({num1})" button `0x3c2`, OK "Drop" `0x326`, Cancel
//! `0x18`). The values and the clamp are `eden_client::item_drop`'s; the box
//! and [`DropChoice`] are [`super::item_drop`]'s.
//!
//! The prompt's children sit where form `[GmItemSplit]` places them
//! ([`QuantityBox::open`]). The prompt is centred on the screen. Eden's
//! divergences, recorded: the box is modal; no spinner.

use eden_client::item_drop::text;
use eden_client::ui_strings::StringKey;

use super::item_drop::{DropChoice, button, open_sized_box};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::Button;
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// `[GmItemSplit]`'s `DefSize` (`240, 120`): the quantity prompt's client size.
const SPLIT_FORM: [Unit; 2] = [240.0, 120.0];

/// The edit's character limit, its terminator included: six digits.
const VALUE_CHARS: u32 = 7;

fn label(tree: &mut Tree, parent: FrameId, key: StringKey, at: Rect) -> FrameId {
    let id = tree.add(
        parent,
        FrameSpec::new(
            at,
            Box::new(Label::new(
                LabelText::Client(TextSlot::new(key)),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
            )),
        ),
    );
    tree.set_mouse_enabled(id, false);
    id
}

/// The item quantity prompt.
#[derive(Debug)]
pub struct QuantityBox {
    window: FrameId,
    edit: FrameId,
    max_button: FrameId,
    ok: FrameId,
    cancel: FrameId,
    /// The model.
    pub model: eden_client::item_drop::QuantityPrompt,
}

/// `units` as ASCII digits.
fn digits(n: u16) -> Vec<u16> {
    n.to_string().encode_utf16().collect()
}

impl QuantityBox {
    /// Opens the prompt for `item` with `max` (the stack count), its
    /// children where form `[GmItemSplit]` (forms file 96337, `DefSize
    /// 240,120`) puts them at its design size: the prompt `0,0,240,50`, the
    /// edit `20,56,74`, Max `120,54,120`, OK `0,120,120`, Cancel
    /// `120,120,120` (edit and buttons at their native height:
    /// `edit_box::native_height` / `button::native_height`). The form's spinner
    /// (`112,50`) is not built.
    pub fn open(tree: &mut Tree, item: u32, max: u16) -> Self {
        Self::open_with(tree, item, max, text::ITEM_OK, text::ITEM_PROMPT)
    }

    /// [`Self::open`] with another caller's two strings (the item drop: `0x326` /
    /// `0x327`; an add to the trade cart: `0x449` / `0x44a`).
    pub fn open_with(tree: &mut Tree, item: u32, max: u16, ok_text: u32, prompt: u32) -> Self {
        let scale = *tree.scale();
        let edit_h = super::widgets::edit_box::native_height(&scale);
        let button_h = super::widgets::button::native_height(&scale);
        let (window, inner) = open_sized_box(tree, "ItemSplit", SPLIT_FORM);
        let at = |x: Unit, y: Unit, w: Unit, h: Unit| Rect::new(inner.x + x, inner.y + y, w, h);
        label(
            tree,
            window,
            StringKey::Id(prompt),
            at(0.0, 0.0, 240.0, 50.0),
        );
        let mut e = EditBox::new();
        e.set_max_char_count(VALUE_CHARS);
        let edit = tree.add(
            window,
            FrameSpec::new(at(20.0, 56.0, 74.0, edit_h), Box::new(e)),
        );
        let max_key = max_label(max);
        let max_button = button(
            tree,
            window,
            max_key,
            text::MAX,
            at(120.0, 54.0, 120.0, button_h),
        );
        let bottom = SPLIT_FORM[1] - button_h;
        let ok = button(
            tree,
            window,
            StringKey::Id(ok_text),
            ok_text,
            at(0.0, bottom, 120.0, button_h),
        );
        let cancel = button(
            tree,
            window,
            StringKey::Id(text::CANCEL),
            text::CANCEL,
            at(120.0, bottom, 120.0, button_h),
        );
        let out = Self {
            window,
            edit,
            max_button,
            ok,
            cancel,
            model: eden_client::item_drop::QuantityPrompt::new(item, max),
        };
        out.show_value(tree);
        tree.set_key_focus(Some(edit));
        out
    }

    fn show_value(&self, tree: &mut Tree) {
        if let Some(e) = tree.control_mut::<EditBox>(self.edit) {
            let _ = e.set_text(&digits(self.model.value));
        }
        tree.set_enabled(self.ok, self.model.ok_enabled());
    }

    /// A notify for the prompt.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<DropChoice> {
        match n {
            Notify::EditChanged(id) if id == self.edit => {
                let typed: String = tree
                    .control_mut::<EditBox>(self.edit)
                    .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
                let value = if typed.is_empty() {
                    Some(0)
                } else {
                    typed.parse::<u32>().ok()
                };
                if let Some(v) = value {
                    self.model.typed(v);
                }
                // A rejected value (past max, or not a number): the old one
                // stays, and the edit shows it again.
                if value != Some(u32::from(self.model.value)) && !typed.is_empty() {
                    self.show_value(tree);
                }
                tree.set_enabled(self.ok, self.model.ok_enabled());
                Some(DropChoice::Consumed)
            }
            Notify::Activated(id) if id == self.max_button => {
                self.model.maximum();
                self.show_value(tree);
                Some(DropChoice::Consumed)
            }
            Notify::Activated(id) if id == self.ok && self.model.ok_enabled() => {
                Some(DropChoice::Drop(self.model.value))
            }
            Notify::Activated(id) if id == self.cancel => Some(DropChoice::Cancel),
            _ => None,
        }
    }

    /// The item's count now: a changed count moves `max`, the Max label and a
    /// value past it. An item that left the inventory closes the box: the
    /// host's [`Self::close`].
    pub fn follow_count(&mut self, tree: &mut Tree, count: u16) {
        if !self.model.set_count(count) {
            return;
        }
        if let Some(b) = tree.control_mut::<Button>(self.max_button) {
            b.set_label_key(max_label(count));
        }
        self.show_value(tree);
    }

    /// Closes the box.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The Max button's label: string `0x3c2` with `max`.
fn max_label(max: u16) -> StringKey {
    StringKey::numbered(text::MAX, &[u32::from(max)]).unwrap_or(StringKey::Id(text::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        crate::game::test_support::tree([1024, 768])
    }

    /// A material storage stack of 2500: the edit shows all four digits and
    /// they are the amount. **Fails if** the limit is shorter.
    #[test]
    fn the_edit_holds_a_long_count() {
        let mut tree = tree();
        let mut q = QuantityBox::open(&mut tree, 5, 2500);
        for amount in [100, 2500] {
            let edit = q.edit;
            let e = tree.control_mut::<EditBox>(edit).expect("the edit");
            assert!(e.set_text(&digits(amount)));
            let _ = q.notify(&mut tree, Notify::EditChanged(edit));
            assert_eq!(q.model.value, amount);
        }
        q.close(&mut tree);
    }

    /// The stack shrinks under the prompt; Max then gives the
    /// new count and the edit shows the clamped value.
    #[test]
    fn the_prompt_follows_a_shrinking_stack() {
        let mut tree = tree();
        let mut q = QuantityBox::open(&mut tree, 5, 20);
        let max = q.max_button;
        assert_eq!(
            q.notify(&mut tree, Notify::Activated(max)),
            Some(DropChoice::Consumed)
        );
        assert_eq!(q.model.value, 20);
        q.follow_count(&mut tree, 6);
        assert_eq!((q.model.max, q.model.value), (6, 6));
        let shown: String = tree
            .control_mut::<EditBox>(q.edit)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
        assert_eq!(shown, "6");
        q.close(&mut tree);
    }
}
