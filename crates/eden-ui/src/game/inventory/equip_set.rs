//! The Weapon Sets dialog (style [`WINDOW_STYLE`], title [`TITLE`], form rect
//! 250,60 `lt`), opened by the Inventory dialog's Weapon Sets.
//!
//! A text ([`TEXT`]) and four check boxes "Weapon Set n", placed by the
//! `Inventory-EquipSet` form.
//!
//! Eden's divergences: the flags live in the dialog's caller (no preference
//! store is wired for them), and nothing reads them yet (the weapon bar is not
//! done yet).

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::super::forms::{SafeZone, place_form};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::label::Label;
use super::super::widgets::window_frame::{Window, client_border};
use super::super::{FrameId, FrameSpec, Nonclient, Notify, Rect, TextSource, Tree, Unit};

/// The dialog's style.
pub const WINDOW_STYLE: u32 = 0x141;
/// "Enable Weapon Sets".
pub const TITLE: u32 = 0x489;
/// "Select weapon sets to enable:".
pub const TEXT: u32 = 0x48a;
/// "Weapon Set %num1%".
pub const CHECK_TEXT: u32 = 0x48b;
/// The form.
pub const FORM: &str = "Inventory-EquipSet";
/// The form position.
pub const WINDOW_POS: [Unit; 2] = [250.0, 60.0];
/// The weapon sets (F1–F4).
pub const SETS: usize = 4;
/// The checks' names.
const CHECKS: [&str; SETS] = ["CheckF1", "CheckF2", "CheckF3", "CheckF4"];
/// A check's stand-in height until the form sizes it.
const CHECK_H: Unit = 20.0;

/// The open dialog.
#[derive(Debug)]
pub struct EquipSetWindow {
    /// The dialog.
    pub window: FrameId,
    checks: [FrameId; SETS],
}

impl EquipSetWindow {
    /// Opens the dialog with the sets' `enabled` flags; `None` without the
    /// form.
    pub fn open(tree: &mut Tree, forms: &UiForms, enabled: [bool; SETS]) -> Option<Self> {
        let form = forms.form(FORM)?;
        let [dw, dh] = form.def_size.map(Unit::from);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            WINDOW_POS[0],
            WINDOW_POS[1],
            dw + left + right,
            dh + top + bottom,
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::super::window_styles::WindowKind::Dialog(0x28),
            [0.0, 0.0],
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("InvEquipSet"));
        tree.set_content_inset(window, [left, top, right, bottom]);
        let text = Label::new(
            LabelText::client(TEXT),
            TextSource::Authored(TEXT),
            u32::MAX,
            0,
            LayoutFlags(0),
        );
        let text = tree.add(
            window,
            FrameSpec::new(Rect::new(0.0, 0.0, dw, CHECK_H), Box::new(text)),
        );
        tree.set_identity(text, Some(0), Some("Text"));
        tree.set_mouse_enabled(text, false);
        let mut checks = [text; SETS];
        for (i, (slot, on)) in checks.iter_mut().zip(enabled).enumerate() {
            let n = u32::try_from(i.saturating_add(1)).unwrap_or(1);
            let key = StringKey::numbered(CHECK_TEXT, &[n]).unwrap_or(StringKey::Id(CHECK_TEXT));
            let check = CheckBox::new(
                LabelText::Client(TextSlot::new(key)),
                TextSource::Authored(CHECK_TEXT),
                on,
            );
            let id = tree.add(
                window,
                FrameSpec::new(Rect::new(0.0, 0.0, 0.0, CHECK_H), Box::new(check)),
            );
            tree.set_identity(id, Some(n), CHECKS.get(i).copied());
            *slot = id;
        }
        let _ = place_form(tree, window, forms, FORM, SafeZone::NONE);
        tree.raise_top_level(window);
        Some(Self { window, checks })
    }

    /// A check toggled: `(set index, enabled)`.
    #[must_use]
    pub fn toggled(&self, n: Notify) -> Option<(usize, bool)> {
        match n {
            Notify::CheckedOn(id) => self.checks.iter().position(|&c| c == id).map(|i| (i, true)),
            Notify::CheckedOff(id) => self
                .checks
                .iter()
                .position(|&c| c == id)
                .map(|i| (i, false)),
            _ => None,
        }
    }

    /// Closes the dialog.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}
