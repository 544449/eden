//! The upgrade window, opened from the inventory. A projection: the session is
//! `eden_client::upgrade`'s; this draws the prompt and the item being applied,
//! and reports Upgrade / Cancel.
//!
//! - The window: style [`WINDOW_STYLE`], title [`text::TITLE`];
//!   `[GmView-Dialog] InvUpgrade = 250,300 0x0 lt min 500x0` ([`DEFAULT_RECT`]).
//! - The parts: the prompt (string `0xcca7`, 10 component, 11 target), the
//!   applied item's icon, its name (text style [`NAME_STYLE`]) and description,
//!   Cancel, Upgrade.
//! - [`UpgradeWindow::notify`]: Upgrade upgrades; Cancel, the close box and
//!   Escape ([`Notify::EscapeClosed`]) close it.
//! - [`place`]: the layout (below).
//!
//! The layout, `g = default_text_height · 0.5`: the prompt at the top, trim
//! `g`; Cancel bottom-right, trim `g` right; Upgrade bottom-right of the rest
//! (the bottom trimmed by it), then the left and right edges restored; trim `g`
//! top, bottom and left; the icon (exactly [`ICON_SIZE`]), trim `g` left; the
//! name, trim `g` top; the description in the rest.
//!
//! Eden's divergences: the height is what the layout needs, not what the client
//! asks for (which measures the icon, the description, the name and the prompt,
//! never the buttons) because how the dialog turns that answer into its height
//! is not known; the width is the form row's minimum; the buttons have no width
//! floor (assumed: the client gives them none); the texts take the line height
//! until they land and measure.

use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::StringKey;

use super::measure::{Measure, label_size};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags, effect};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::label::Label;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// The window's style word (`0x141`).
pub const WINDOW_STYLE: u32 = 0x141;
/// `[GmView-Dialog] InvUpgrade`: x, y and the minimum width at 1024 × 768
/// (the size is the content's).
pub const DEFAULT_RECT: Rect = Rect::new(250.0, 300.0, 500.0, 0.0);
/// Lock `lt` as frame anchors.
const ANCHOR: u32 = super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP;
/// The icon's size (exact width and height).
pub const ICON_SIZE: [Unit; 2] = [52.0, 64.0];
/// The item icon's width over its height (as the vendor's).
const ICON_ASPECT: Unit = 0.8125;
/// The name's default text style.
pub const NAME_STYLE: u32 = 7;
/// The frame default text style.
const DEFAULT_STYLE: u32 = u32::MAX;

/// The client strings.
pub mod text {
    /// The title and the Upgrade button.
    pub const TITLE: u32 = 0x9be5;
    /// Cancel.
    pub const CANCEL: u32 = 0x18;
    /// The prompt: "Your %str1% will be applied to %str2%. Would you like
    /// to perform this upgrade?"
    pub const PROMPT: u32 = 0xcca7;
}

/// What the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpgradeView {
    /// The prompt, composed.
    pub prompt: StringKey,
    /// `b`'s coded name.
    pub name: StringKey,
    /// `b`'s description.
    pub description: StringKey,
    /// `b`'s icon: the model file and the composite's dye.
    pub icon: Option<(u32, ItemDye)>,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeNotify {
    /// Not the window's.
    Pass(Notify),
    /// Upgrade clicked.
    Upgrade,
    /// Cancel or the close box.
    Close,
}

/// The icon.
#[derive(Debug)]
struct Icon {
    icon: Option<(u32, ItemDye)>,
}

impl Control for Icon {
    fn kind(&self) -> &'static str {
        "upgrade_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some((tex, _)) = self.icon.and_then(|(model, dye)| res.item_icon(model, dye)) {
            out.push_quad(
                view.scale.to_device(view.rect),
                [0.0, 0.0, ICON_ASPECT, 1.0],
                tex,
                [0xff; 4],
                Blend::Alpha,
            );
        }
    }
}

/// The measured parts [`place`] puts at their native sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    /// The prompt's height at the client width.
    pub prompt_h: Unit,
    /// The name's height at the text column's width.
    pub name_h: Unit,
    /// The description's height at the text column's width.
    pub description_h: Unit,
    /// Cancel's and Upgrade's native sizes.
    pub cancel: [Unit; 2],
    /// …
    pub upgrade: [Unit; 2],
}

/// The children's rects (client space, top-down).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    /// The prompt.
    pub prompt: Rect,
    /// Cancel.
    pub cancel: Rect,
    /// Upgrade.
    pub upgrade: Rect,
    /// The icon.
    pub icon: Rect,
    /// The name.
    pub name: Rect,
    /// The description.
    pub description: Rect,
}

/// The text column's width in a client `w` wide (right of the icon).
#[must_use]
pub fn text_width(w: Unit, g: Unit) -> Unit {
    (w - g - ICON_SIZE[0] - g).max(0.0)
}

/// The client height [`place`]'s chain needs (module docs).
#[must_use]
pub fn content_height(m: &Measured, g: Unit) -> Unit {
    let body = ICON_SIZE[1].max(m.name_h + g + m.description_h);
    m.prompt_h + g + g + body + g + m.upgrade[1]
}

/// The layout in a client `inner` (`[w, h]`, top-down), `g` the half
/// line (module docs).
#[must_use]
pub fn place(inner: [Unit; 2], m: &Measured, g: Unit) -> Placed {
    let (mut left, mut top, mut right, mut bottom) = (0.0, 0.0, inner[0], inner[1]);
    // 1. The prompt, then `g`.
    let prompt = Rect::new(left, top, (right - left).max(0.0), m.prompt_h);
    top += m.prompt_h + g;
    // 2. Cancel, then `g` at the right.
    let (left0, right0) = (left, right);
    let cancel = Rect::new(
        right - m.cancel[0],
        bottom - m.cancel[1],
        m.cancel[0],
        m.cancel[1],
    );
    right -= m.cancel[0] + g;
    // 3. Upgrade: the bottom goes up by it; the edges come back.
    let upgrade = Rect::new(
        right - m.upgrade[0],
        bottom - m.upgrade[1],
        m.upgrade[0],
        m.upgrade[1],
    );
    bottom -= m.upgrade[1];
    (left, right) = (left0, right0);
    // 4. `g` off the top, the bottom and the left.
    top += g;
    bottom -= g;
    left += g;
    // 5. The icon (exact size), then `g` at the left.
    let icon = Rect::new(left, top, ICON_SIZE[0], ICON_SIZE[1]);
    left += ICON_SIZE[0] + g;
    // 6. The name, then `g`.
    let name = Rect::new(left, top, (right - left).max(0.0), m.name_h);
    top += m.name_h + g;
    // 7. The description in the rest.
    let description = Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0));
    Placed {
        prompt,
        cancel,
        upgrade,
        icon,
        name,
        description,
    }
}

/// The open window.
#[derive(Debug)]
pub struct UpgradeWindow {
    /// The window.
    pub window: FrameId,
    prompt: FrameId,
    icon: FrameId,
    name: FrameId,
    description: FrameId,
    cancel: FrameId,
    upgrade: FrameId,
    view: UpgradeView,
    measured: Option<Measured>,
}

fn label(tree: &mut Tree, parent: FrameId, key: StringKey, style: u32) -> FrameId {
    let id = tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Label::new(
                LabelText::Client(TextSlot::new(key)),
                TextSource::Runtime,
                style,
                0,
                LayoutFlags(0),
            )),
        ),
    );
    tree.set_mouse_enabled(id, false);
    id
}

fn button(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            )),
        ),
    )
}

impl UpgradeWindow {
    /// Opens the window at its form row.
    #[must_use]
    pub fn open(tree: &mut Tree, view: UpgradeView) -> Self {
        // Created at its form place, so the anchored default
        // below is that place.
        let at = Self::default_at(tree, Self::size(tree, &Self::stand_in(tree)));
        let mut spec = FrameSpec::new(
            at,
            Box::new(Window::new(
                LabelText::client(text::TITLE),
                TextSource::Authored(text::TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        let top = client_border(WINDOW_STYLE)[1];
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::window_styles::WindowKind::Dialog(0x29),
            [0.0, 0.0],
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("InvUpgrade"));
        // Placed from its saved window row and saved on a drop; its size stays
        // the content's (no resizable axis).
        tree.anchor_window(window, super::layout::WindowKey(0x5f), ANCHOR);
        let prompt = label(tree, window, view.prompt, DEFAULT_STYLE);
        let icon = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(Icon { icon: view.icon })),
        );
        tree.set_mouse_enabled(icon, false);
        let name = label(tree, window, view.name, NAME_STYLE);
        let description = label(tree, window, view.description, DEFAULT_STYLE);
        let cancel = button(tree, window, text::CANCEL);
        let upgrade = button(tree, window, text::TITLE);
        let out = Self {
            window,
            prompt,
            icon,
            name,
            description,
            cancel,
            upgrade,
            view,
            measured: None,
        };
        out.place(tree);
        tree.raise_top_level(window);
        out
    }

    /// The half line `g` and the client width.
    fn metrics(tree: &Tree) -> (Unit, Unit) {
        let scale = tree.scale();
        let g = super::screens::char_select::text_height(DEFAULT_STYLE, scale) * 0.5;
        let [left, _, right, _] = client_border(WINDOW_STYLE);
        let w = DEFAULT_RECT.w.min(scale.screen[0]) - left - right;
        (g, w.max(0.0))
    }

    /// Stand-ins until the texts land: one line each, buttons of the
    /// native height and no width beyond their border.
    fn stand_in(tree: &Tree) -> Measured {
        let scale = tree.scale();
        let line = super::screens::char_select::text_height(DEFAULT_STYLE, scale);
        let button_h = super::widgets::button::native_height(scale);
        let button = super::widgets::button::native_size([line, line], 0, 0.0);
        Measured {
            prompt_h: line,
            name_h: super::screens::char_select::text_height(NAME_STYLE, scale),
            description_h: line,
            cancel: [button[0], button_h],
            upgrade: [button[0], button_h],
        }
    }

    /// Measures the texts and the buttons and places the window. Called each
    /// frame with the resources (as `NpcDialog::layout`).
    pub fn layout(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let (g, w) = Self::metrics(tree);
        let column = text_width(w, g);
        let fallback = self.measured.unwrap_or_else(|| Self::stand_in(tree));
        let height = |res: &mut Resources, key: StringKey, style: u32, wrap: Unit| {
            let label = LabelText::Client(TextSlot::new(key));
            label_size(
                res,
                &scale,
                &label,
                &[],
                Measure::wrapped(style, wrap.max(1.0)),
            )
            .map(|s| s[1])
        };
        let button_size = |res: &mut Resources, id: u32| {
            let m = Measure::line(DEFAULT_STYLE).effects(effect::SOFT_SHADOW | effect::MNEMONIC);
            super::measure::string_size(res, &scale, id, m)
                .map(|s| super::widgets::button::native_size(s, 0, 0.0))
        };
        let m = Measured {
            prompt_h: height(res, self.view.prompt, DEFAULT_STYLE, w).unwrap_or(fallback.prompt_h),
            name_h: height(res, self.view.name, NAME_STYLE, column).unwrap_or(fallback.name_h),
            description_h: height(res, self.view.description, DEFAULT_STYLE, column)
                .unwrap_or(fallback.description_h),
            cancel: button_size(res, text::CANCEL).unwrap_or(fallback.cancel),
            upgrade: button_size(res, text::TITLE).unwrap_or(fallback.upgrade),
        };
        if self.measured != Some(m) {
            self.measured = Some(m);
            self.place(tree);
        }
    }

    /// The window's size for `measured` content.
    fn size(tree: &Tree, measured: &Measured) -> [Unit; 2] {
        let (g, w) = Self::metrics(tree);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let h = content_height(measured, g);
        [
            w + left + right,
            (h + top + bottom).min(tree.scale().screen[1]),
        ]
    }

    /// The form row's place for a window of `size`.
    fn default_at(tree: &Tree, size: [Unit; 2]) -> Rect {
        super::layout::dialog_default(
            Rect::new(DEFAULT_RECT.x, DEFAULT_RECT.y, size[0], size[1]),
            ANCHOR,
            super::layout::DIALOG_DESIGN,
            tree.scale().screen,
            size,
        )
    }

    /// Sizes the window from its content and places the children. The
    /// window keeps its place (its saved row's, or the form's):
    /// only the size follows the content.
    fn place(&self, tree: &mut Tree) {
        let measured = self.measured.unwrap_or_else(|| Self::stand_in(tree));
        let (g, w) = Self::metrics(tree);
        let [left, top, _, _] = client_border(WINDOW_STYLE);
        let h = content_height(&measured, g);
        let size = Self::size(tree, &measured);
        let at = tree
            .rect(self.window)
            .unwrap_or_else(|| Self::default_at(tree, size));
        tree.set_rect(self.window, Rect::new(at.x, at.y, size[0], size[1]));
        let p = place([w, h], &measured, g);
        let at = |r: Rect| Rect::new(left + r.x, top + r.y, r.w, r.h);
        for (id, r) in [
            (self.prompt, p.prompt),
            (self.cancel, p.cancel),
            (self.upgrade, p.upgrade),
            (self.icon, p.icon),
            (self.name, p.name),
            (self.description, p.description),
        ] {
            tree.set_rect(id, at(r));
        }
    }

    /// A notify from the tree.
    #[must_use]
    pub fn notify(&self, n: Notify) -> UpgradeNotify {
        match n {
            Notify::CloseClicked(id) | Notify::EscapeClosed(id) if id == self.window => {
                UpgradeNotify::Close
            }
            Notify::Activated(id) if id == self.cancel => UpgradeNotify::Close,
            Notify::Activated(id) if id == self.upgrade => UpgradeNotify::Upgrade,
            _ => UpgradeNotify::Pass(n),
        }
    }

    /// The Upgrade button (shots, tests).
    #[must_use]
    pub const fn upgrade_button(&self) -> FrameId {
        self.upgrade
    }

    /// The Cancel button.
    #[must_use]
    pub const fn cancel_button(&self) -> FrameId {
        self.cancel
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: Unit = 6.0;

    fn measured() -> Measured {
        Measured {
            prompt_h: 24.0,
            name_h: 16.0,
            description_h: 60.0,
            cancel: [70.0, 32.0],
            upgrade: [80.0, 32.0],
        }
    }

    /// The layout: the prompt on top; Cancel at the bottom-right, Upgrade
    /// `g` left of it; the icon under the prompt `2g` down and `g` in; the
    /// name and the description right of the icon; the description ends `g`
    /// above the buttons.
    #[test]
    fn the_children_follow_on_frame_size() {
        let m = measured();
        let h = content_height(&m, G);
        assert_eq!(h, 24.0 + 6.0 + 6.0 + (16.0 + 6.0 + 60.0) + 6.0 + 32.0);
        let p = place([472.0, h], &m, G);
        assert_eq!(p.prompt, Rect::new(0.0, 0.0, 472.0, 24.0));
        assert_eq!(p.cancel, Rect::new(402.0, h - 32.0, 70.0, 32.0));
        assert_eq!(p.upgrade, Rect::new(316.0, h - 32.0, 80.0, 32.0));
        assert_eq!(p.icon, Rect::new(6.0, 36.0, 52.0, 64.0));
        assert_eq!(p.name, Rect::new(64.0, 36.0, 408.0, 16.0));
        assert_eq!(p.description.y, 58.0);
        assert_eq!(p.description.bottom(), h - 32.0 - 6.0);
        assert_eq!(text_width(472.0, G), 408.0);
        // A short body still leaves the icon's height.
        let short = Measured {
            description_h: 0.0,
            ..measured()
        };
        assert_eq!(
            content_height(&short, G),
            24.0 + 6.0 + 6.0 + 64.0 + 6.0 + 32.0
        );
    }

    /// Cancel, the close box and Escape close; Upgrade upgrades; anything else
    /// passes.
    #[test]
    fn escape_closes_like_cancel() {
        let mut t = crate::game::test_support::tree([1024, 768]);
        let view = UpgradeView {
            prompt: StringKey::Id(text::PROMPT),
            name: StringKey::Id(0),
            description: StringKey::Id(0),
            icon: None,
        };
        let w = UpgradeWindow::open(&mut t, view);
        assert_eq!(
            w.notify(Notify::EscapeClosed(w.window)),
            UpgradeNotify::Close
        );
        assert_eq!(
            w.notify(Notify::CloseClicked(w.window)),
            UpgradeNotify::Close
        );
        assert_eq!(w.notify(Notify::Activated(w.cancel)), UpgradeNotify::Close);
        assert_eq!(
            w.notify(Notify::Activated(w.upgrade)),
            UpgradeNotify::Upgrade
        );
        let other = Notify::EscapeClosed(w.cancel);
        assert_eq!(w.notify(other), UpgradeNotify::Pass(other));
    }
}
