//! The "other district" dialog, opened from the district list
//! ([`super::district`]). The rules are
//! `eden_client::maps::world_map::district`'s; this module draws and lays out.
//!
//! [`DistrictDialog`] holds OK ("Travel" when opened from the HUD), Cancel and
//! three drop lists: districts, languages, regions. Both buttons are at least
//! 100 wide. Cancel sits at the bottom right with OK left of it; the districts
//! list is at the top right (at least its widest width yet), the languages left
//! of it while shown, the regions in what is left. The dialog is as wide as the
//! lists (each the widest yet) or the buttons, whichever is wider, and as tall
//! as the tallest list plus the tallest button.

use eden_client::ui_strings::StringKey;

use super::district::{
    DistrictBar, close_list, native_size, set_entries, take_click, take_pick, widest,
};
use super::inspect::TextSource;
use super::text::LabelText;
use super::tree::spec::Nonclient;
use super::ui_art::RichText;
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::window_frame::{self, Window};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
};
use super::{Tree, Unit};

/// The dialog's OK label (the HUD's reads "Travel").
pub const DIALOG_OK: u32 = 0x23;
/// The dialog's "Travel" label.
pub const DIALOG_TRAVEL: u32 = 0x2af;
/// The dialog's Cancel label.
pub const DIALOG_CANCEL: u32 = 0x18;
/// The dialog buttons' least width.
const DIALOG_BUTTON_FLOOR: Unit = 100.0;
/// The OK button's style word.
const DIALOG_OK_STYLE: u32 = 0x44300;
/// The Cancel button's style word.
const DIALOG_CANCEL_STYLE: u32 = 0x42300;
/// The dialog's style: no resize grip.
const DIALOG_STYLE: u32 = 0x20;

/// The "other district" dialog.
#[derive(Debug)]
pub struct DistrictDialog {
    /// The window.
    pub window: FrameId,
    /// OK / Travel.
    pub ok: FrameId,
    /// Cancel.
    pub cancel: FrameId,
    /// The districts.
    pub instances: FrameId,
    /// The languages.
    pub languages: FrameId,
    /// The regions.
    pub regions: FrameId,
    /// The widest each list has been: districts, languages, regions.
    widths: [Unit; 3],
    /// Each list measured once: the dialog shows only then (no stand-in
    /// width that jumps when the strings land).
    measured: [bool; 3],
    /// The OK button's label: [`DIALOG_TRAVEL`] or [`DIALOG_OK`], measured
    /// for its size.
    ok_text: u32,
}

/// A button that latches its click for the host.
#[derive(Debug)]
struct LatchButton {
    inner: Button,
    clicked: bool,
}

impl Control for LatchButton {
    fn kind(&self) -> &'static str {
        "button"
    }

    fn text_source(&self) -> TextSource {
        self.inner.text_source()
    }

    fn button_style(&self) -> u32 {
        self.inner.button_style()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.inner.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if self.inner.event(view, ev).is_some() {
            self.clicked = true;
        }
        None
    }
}

/// What the dialog's controls did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogInput {
    /// OK / Travel.
    Ok,
    /// Cancel (or Escape).
    Cancel,
    /// A list asks to open: 2 districts, 3 languages, 4 regions.
    OpenList(u32),
    /// A list's pick: (child, row).
    Pick(u32, usize),
}

impl DistrictDialog {
    /// Opens the dialog, centred (assumed); `travel` for the HUD's (OK reads
    /// "Travel").
    pub fn open(tree: &mut Tree, travel: bool) -> Self {
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let mut spec = FrameSpec::new(
            Rect::new(0.0, 0.0, 1.0, 1.0),
            Box::new(Window::new(
                RichText::default(),
                TextSource::None,
                DIALOG_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::default(),
            super::window_styles::WindowKind::Style(DIALOG_STYLE),
            [0.0, 0.0],
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(1), Some("DistrictSelection"));
        let child = |tree: &mut Tree, code: u32, control: Box<dyn Control>| {
            let id = tree.add(window, FrameSpec::new(Rect::default(), control));
            tree.set_identity(id, Some(code), None);
            id
        };
        let button = |tree: &mut Tree, code: u32, text: u32, style: u32| {
            child(
                tree,
                code,
                Box::new(LatchButton {
                    inner: Button::new(
                        LabelText::client(text),
                        TextSource::Authored(text),
                        ButtonSkin::of_style(style),
                    )
                    .with_min_width(DIALOG_BUTTON_FLOOR)
                    .with_style(style),
                    clicked: false,
                }),
            )
        };
        let ok_text = if travel { DIALOG_TRAVEL } else { DIALOG_OK };
        let ok = button(tree, 0, ok_text, DIALOG_OK_STYLE);
        let cancel = button(tree, 1, DIALOG_CANCEL, DIALOG_CANCEL_STYLE);
        let list =
            |tree: &mut Tree, code| child(tree, code, Box::new(DistrictBar::new(Vec::new(), 0)));
        let instances = list(tree, 2);
        let languages = list(tree, 3);
        let regions = list(tree, 4);
        let d = Self {
            window,
            ok,
            cancel,
            instances,
            languages,
            regions,
            widths: [0.0; 3],
            measured: [false; 3],
            ok_text,
        };
        d.place(tree, screen, None);
        tree.set_visible(window, false);
        tree.raise_top_level(window);
        d
    }

    /// The button's native size: its label measured, else the floor.
    fn button_size(tree: &Tree, res: Option<&mut Resources>, text: u32, style: u32) -> [Unit; 2] {
        let scale = *tree.scale();
        let h = super::screens::char_select::text_height(u32::MAX, &scale);
        let label = res
            .and_then(|r| {
                super::measure::string_size(
                    r,
                    &scale,
                    text,
                    super::measure::Measure::line(u32::MAX),
                )
            })
            .filter(|s| s[0] > 0.0)
            .unwrap_or([0.0, h]);
        button::native_size(label, style, DIALOG_BUTTON_FLOOR)
    }

    /// Sets a list's entries and selection, and enables it.
    pub fn set_list(
        &self,
        tree: &mut Tree,
        child: u32,
        keys: &[StringKey],
        selected: usize,
        enabled: bool,
    ) {
        let id = self.list_id(child);
        set_entries(tree, id, keys, selected);
        tree.set_enabled(id, enabled);
    }

    /// Shows or hides the language list.
    pub fn show_languages(&self, tree: &mut Tree, shown: bool) {
        tree.set_visible(self.languages, shown);
    }

    fn list_id(&self, child: u32) -> FrameId {
        match child {
            2 => self.instances,
            3 => self.languages,
            _ => self.regions,
        }
    }

    /// Sizes the dialog from the lists' and buttons' native sizes (`res`
    /// measures them), then places them.
    pub fn layout(&mut self, tree: &mut Tree, mut res: Option<&mut Resources>) {
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let lists = [self.instances, self.languages, self.regions];
        for (i, &id) in lists.iter().enumerate() {
            let keys = tree
                .control_mut::<DistrictBar>(id)
                .map_or_default(|b| b.keys().to_vec());
            // A list with no entries (no languages) has nothing to wait for.
            let widest = if keys.is_empty() {
                Some(0.0)
            } else {
                res.as_deref_mut().and_then(|r| widest(tree, r, &keys))
            };
            if let Some(widest) = widest {
                let [w, _] = native_size(tree, widest);
                if let (Some(slot), Some(m)) = (self.widths.get_mut(i), self.measured.get_mut(i)) {
                    *slot = slot.max(w);
                    *m = true;
                }
            }
        }
        self.place(tree, screen, res);
        tree.set_visible(self.window, self.measured.iter().all(|&m| m));
    }

    fn place(&self, tree: &mut Tree, screen: Rect, mut res: Option<&mut Resources>) {
        let [_, list_h] = native_size(tree, 0.0);
        let ok = Self::button_size(tree, res.as_deref_mut(), self.ok_text, DIALOG_OK_STYLE);
        let cancel = Self::button_size(tree, res, DIALOG_CANCEL, DIALOG_CANCEL_STYLE);
        let [wi, wl, wr] = self.widths;
        let row_w = wi + wl + wr;
        let buttons_w = ok[0] + cancel[0];
        let button_h = ok[1].max(cancel[1]);
        let inner = [row_w.max(buttons_w), list_h + button_h];
        let [left, top, right, below] = window_frame::client_border(DIALOG_STYLE);
        let size = [inner[0] + left + right, inner[1] + top + below];
        let rect = Rect::new(
            ((screen.w - size[0]) * 0.5).trunc(),
            ((screen.h - size[1]) * 0.5).trunc(),
            size[0],
            size[1],
        );
        tree.set_rect(self.window, rect);
        let at = |x: Unit, y: Unit, w: Unit, h: Unit| Rect::new(left + x, top + y, w, h);
        tree.set_rect(
            self.cancel,
            at(
                inner[0] - cancel[0],
                inner[1] - cancel[1],
                cancel[0],
                cancel[1],
            ),
        );
        tree.set_rect(
            self.ok,
            at(inner[0] - cancel[0] - ok[0], inner[1] - ok[1], ok[0], ok[1]),
        );
        let mut right_edge = inner[0];
        right_edge -= wi;
        tree.set_rect(self.instances, at(right_edge, 0.0, wi, list_h));
        if tree.visible(self.languages) {
            right_edge -= wl;
            tree.set_rect(self.languages, at(right_edge, 0.0, wl, list_h));
        }
        tree.set_rect(self.regions, at(0.0, 0.0, right_edge.max(0.0), list_h));
    }

    /// What the dialog's controls did since the last call, in order.
    pub fn take_inputs(&self, tree: &mut Tree) -> Vec<DialogInput> {
        let mut out = Vec::new();
        let latched = |tree: &mut Tree, id| {
            tree.control_mut::<LatchButton>(id)
                .is_some_and(|b| std::mem::take(&mut b.clicked))
        };
        if latched(tree, self.ok) {
            out.push(DialogInput::Ok);
        }
        if latched(tree, self.cancel) {
            out.push(DialogInput::Cancel);
        }
        for (child, id) in [(4, self.regions), (3, self.languages), (2, self.instances)] {
            if let Some(row) = take_pick(tree, id) {
                out.push(DialogInput::Pick(child, row));
            }
            if take_click(tree, id) {
                out.push(DialogInput::OpenList(child));
            }
        }
        out
    }

    /// Whether the dialog is still on the tree (Escape closes a dialog
    /// window: the host takes that as Cancel).
    #[must_use]
    pub fn is_live(&self, tree: &Tree) -> bool {
        tree.rect(self.window).is_some()
    }

    /// The list frame of `child` (2, 3, 4).
    #[must_use]
    pub fn list(&self, child: u32) -> FrameId {
        self.list_id(child)
    }

    /// Removes the dialog.
    pub fn close(self, tree: &mut Tree) {
        for id in [self.instances, self.languages, self.regions] {
            close_list(tree, id);
        }
        if self.is_live(tree) {
            tree.remove(self.window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{KeyEvent, Modifiers, UiKey};

    fn press(tree: &mut Tree, key: UiKey) {
        let _ = tree.key(KeyEvent {
            key,
            pressed: true,
            mods: Modifiers::default(),
            repeat: false,
        });
        let _ = tree.key(KeyEvent {
            key,
            pressed: false,
            mods: Modifiers::default(),
            repeat: false,
        });
    }

    /// The HUD's dialog sizes its OK button for the "Travel" label. Fails if
    /// "OK" is measured instead: a Travel wider than the floor overflows.
    #[test]
    fn the_travel_button_is_sized_for_its_label() {
        use eden_client::ui_art::RichText;
        use eden_client::ui_strings::{Landed, StringKey, UiText};
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let land = |res: &mut Resources, id: u32, text: &'static str| {
            let epoch = res.strings().epoch();
            res.strings().land(Landed {
                key: StringKey::Id(id),
                epoch,
                result: Ok(std::sync::Arc::new(UiText::from_rich(RichText::plain(
                    text,
                )))),
            });
        };
        land(&mut res, DIALOG_OK, "OK");
        land(
            &mut res,
            DIALOG_TRAVEL,
            "Travel to the selected district now",
        );
        let mut d = DistrictDialog::open(&mut tree, true);
        d.layout(&mut tree, Some(&mut res));
        let travel =
            DistrictDialog::button_size(&tree, Some(&mut res), DIALOG_TRAVEL, DIALOG_OK_STYLE);
        assert!(travel[0] > DIALOG_BUTTON_FLOOR, "{travel:?}");
        assert_eq!(tree.rect(d.ok).map(|r| r.w), Some(travel[0]));
    }

    /// OK / Travel and Cancel register their keys when made: Space and Enter
    /// travel, Escape cancels, through the buttons' own latch.
    ///
    /// Fails if the dialog's buttons are made without `with_style`.
    #[test]
    fn space_and_enter_travel_and_escape_cancels() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut d = DistrictDialog::open(&mut tree, true);
        // The frame's layout with its strings measured shows it (hidden until
        // then).
        let mut res = crate::game::test_support::resources();
        d.layout(&mut tree, Some(&mut res));
        for key in [UiKey::Space, UiKey::Enter] {
            press(&mut tree, key);
            assert_eq!(d.take_inputs(&mut tree), [DialogInput::Ok], "{key:?}");
        }
        press(&mut tree, UiKey::Escape);
        let inputs = d.take_inputs(&mut tree);
        assert!(
            inputs == [DialogInput::Cancel] || !d.is_live(&tree),
            "{inputs:?}"
        );
    }
}
