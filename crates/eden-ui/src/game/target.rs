//! The target bar: a pure projection of a [`TargetView`]
//! (`eden_client::target_bar`). The skill monitor under it is
//! [`super::skill_monitor`].
//!
//! | Here | What it is |
//! |---|---|
//! | [`TargetWindow`] | the window, default rect `384,10 256x44` top: centred across |
//! | [`Backdrop`] | a solid fill inset 2 when tinted, then nine-slice 284000 / 143005 |
//! | the bar | the party bar's [`MemberBar`] (fill, profession tag, name), no number, no arrows |
//! | [`DotFrame`] | 16-px dots placed from the right edge leftwards (164481, 143004) |
//! | [`CloseButton`] | 16×16, art 293019 cells normal / hover / pressed |
//!
//! The backdrop's art is 284000 tinted, 143005 untinted; the dots are combo
//! (164481), enchanted, conditioned, hexed, weapon spell (143004). A click on
//! the close button clears the manual target.
//!
//! Layout: the bar's insets are 7 at the sides and 9 top and bottom;
//! then ([`dock`]) the close button at the right edge, vertically centred, its
//! 16 taken off the right; the bar fills what is left, full height, no gap.
//!
//! The client's re-target pulse (0.65 → 1.0 over 0.25 s on the bar) is not
//! drawn: OURS; a dead target's labels grey
//! (`0xFFA0A0A0`, [`TargetView::dead`]).

use eden_client::target_bar::Dots;
use eden_client::ui_strings::StringKey;

use super::party::bar::{BarFill, MemberBar};
use super::scale::UiScale;
use super::skin::{self, ImageCell};
use super::widgets::button::ButtonState;
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, Unit,
};

/// The window's default size.
pub const TARGET_SIZE: [Unit; 2] = [256.0, 44.0];
/// Its top, at the default 1024 × 768 (`[GmView]` `Target = 384,10,256,44,t`).
pub const TARGET_TOP: Unit = 10.0;

/// The window's insets: sides, top/bottom.
pub const INSETS: [Unit; 2] = [7.0, 9.0];
/// The tooltip panel's art: tinted, untinted.
pub const BACKDROP_ART: [u32; 2] = [284_000, 143_005];
/// The tinted fill's inset.
pub const BACKDROP_FILL_INSET: Unit = 2.0;
/// The close button's art: 64×16, three 16×16 cells.
pub const CLOSE_ART: u32 = 293_019;
/// Its side.
pub const CLOSE_SIDE: Unit = 16.0;
/// Its cells: normal, hovered, pressed.
pub const CLOSE_CELLS: [u32; 3] = [0, 1, 2];
/// The status dots' list: four 16×16 cells in 32×32.
pub const DOT_ART: u32 = 143_004;
/// The dagger-combo list: three cells.
pub const COMBO_ART: u32 = 164_481;
/// A dot's side at most (`min(16, h)`).
pub const DOT_SIDE: Unit = 16.0;
/// The combo list's sheet: three 16×16 cells in a 32×32 texture, row-major
/// (the decoded file is 32×32; assumed: the cell order is the list's index
/// order).
const COMBO_SHEET: [u32; 2] = [32, 32];
/// The dots' sheet.
const DOT_SHEET: [u32; 2] = [32, 32];
/// A dot cell.
const DOT_CELL: [u32; 2] = [16, 16];
/// Untinted.
const WHITE: [u8; 4] = [0xff; 4];

/// What the target window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetView {
    /// The bound agent (the manual target).
    pub agent: u32,
    /// The backdrop's tint, `0xAARRGGBB`; `None` for the dark frame.
    pub backdrop: Option<u32>,
    /// The bar's fill.
    pub fill: BarFill,
    /// The profession / level line.
    pub tag: Option<StringKey>,
    /// The name.
    pub name: StringKey,
    /// The status dots; `None` for anything but a character, whose name is
    /// then centred.
    pub dots: Option<Dots>,
    /// Dead: the labels grey (`MemberBar::set_dead`; a dead ally stays
    /// targeted).
    pub dead: bool,
}

/// The bar with its fade opacity: the party bar drawn, then its
/// alpha scaled (`DrawList::fade_from`).
#[derive(Debug)]
pub struct TargetBar {
    bar: MemberBar,
    opacity: f32,
}

impl Control for TargetBar {
    fn kind(&self) -> &'static str {
        "target_bar"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let mark = out.mark();
        self.bar.draw(view, out, res);
        if self.opacity < 1.0 {
            out.fade_from(mark, self.opacity);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.bar.event(view, ev)
    }
}

/// The tooltip panel, tinted or dark. A press on the window selects
/// its agent again.
#[derive(Debug, Default)]
pub struct Backdrop {
    tint: Option<u32>,
    agent: u32,
}

impl Control for Backdrop {
    fn kind(&self) -> &'static str {
        "target_backdrop"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let rect = view.rect;
        let art = if let Some(argb) = self.tint {
            let [alpha, red, green, blue] = argb.to_be_bytes();
            let inset = BACKDROP_FILL_INSET;
            let fill = Rect::new(
                rect.x + inset,
                rect.y + inset,
                (rect.w - 2.0 * inset).max(0.0),
                (rect.h - 2.0 * inset).max(0.0),
            );
            skin::solid(out, fill, view.scale, [red, green, blue, alpha]);
            BACKDROP_ART[0]
        } else {
            BACKDROP_ART[1]
        };
        skin::nine_slice(out, res, art, rect, view.scale, WHITE, Blend::Alpha);
    }

    fn event(&mut self, _: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::SelectAgent { agent: self.agent })
    }
}

/// The dot frame's layout: side `min(16, h)`, the visible dots from `r`'s right
/// edge leftwards, centred down.
pub fn draw_dots(out: &mut DrawList, res: &mut Resources, r: Rect, scale: &UiScale, dots: &Dots) {
    let side = DOT_SIDE.min(r.h);
    let y = r.y + (r.h - side) * 0.5;
    let mut x = r.x + r.w;
    for (art, index) in DotFrame::cells(dots) {
        x -= side;
        let sheet = if art == COMBO_ART {
            COMBO_SHEET
        } else {
            DOT_SHEET
        };
        let cell = ImageCell {
            index,
            cell: DOT_CELL,
            sheet,
        };
        let rect = Rect::new(x, y, side, side);
        skin::image(out, res, art, Some(cell), rect, scale, WHITE, Blend::Alpha);
    }
}

/// The dot frame: the visible dots from the right edge leftwards.
#[derive(Debug, Default)]
pub struct DotFrame {
    dots: Dots,
}

impl DotFrame {
    /// The dots' cells in placement order (right to left): `(art, cell)`.
    pub fn cells(dots: &Dots) -> Vec<(u32, u32)> {
        let mut v = Vec::new();
        if let Some(c) = dots.combo {
            v.push((COMBO_ART, u32::from(c)));
        }
        for (cell, on) in (0u32..).zip(dots.status) {
            if on {
                v.push((DOT_ART, cell));
            }
        }
        v
    }
}

impl Control for DotFrame {
    fn kind(&self) -> &'static str {
        "target_dots"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_dots(out, res, view.rect, view.scale, &self.dots);
    }
}

/// The 16×16 close button.
#[derive(Debug, Default)]
pub struct CloseButton {
    state: ButtonState,
}

impl Control for CloseButton {
    fn kind(&self) -> &'static str {
        "target_close"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let [normal, hovered, pressed] = CLOSE_CELLS;
        let index = if view.pressed {
            pressed
        } else if view.hovered {
            hovered
        } else {
            normal
        };
        let cell = ImageCell {
            index,
            cell: [16, 16],
            sheet: [64, 16],
        };
        skin::image(
            out,
            res,
            CLOSE_ART,
            Some(cell),
            view.rect,
            view.scale,
            WHITE,
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// The open target window's frames.
#[derive(Debug)]
pub struct TargetWindow {
    /// The window.
    pub window: FrameId,
    backdrop: FrameId,
    bar: FrameId,
    dots: FrameId,
    /// The close button.
    pub close: FrameId,
}

/// The dock codes (bits, [`dock`]).
pub mod dock_code {
    /// Fill the width.
    pub const FILL_W: u32 = 0x20;
    /// Fill the height.
    pub const FILL_H: u32 = 0x40;
    /// Left (with [`FILL_W`] too).
    pub const LEFT: u32 = 0x4;
    /// Right.
    pub const RIGHT: u32 = 0x8;
    /// Top (with [`FILL_H`] too).
    pub const TOP: u32 = 0x1;
    /// Bottom.
    pub const BOTTOM: u32 = 0x10;
    /// Centred on an axis with neither side.
    pub const CENTRE: u32 = 0x2;
    /// Take the placed width off the rect (the `LEFT`/`RIGHT` side).
    pub const CONSUME_W: u32 = 0x80;
    /// Take the placed height off the rect (the `TOP`/`BOTTOM` side).
    pub const CONSUME_H: u32 = 0x100;
    /// The close button: `0x8a`.
    pub const CLOSE: u32 = CONSUME_W | RIGHT | CENTRE;
    /// The status bar: `0x60`.
    pub const BAR: u32 = FILL_W | FILL_H;
}

/// The client's dock: places a
/// child of `size` (a filled axis takes the rect's) in
/// `rect` by `code` and, with `0x80`/`0x100`, takes the placed extent off
/// `rect`'s docked side (a filled axis collapses to its
/// middle). Sides: `0x24` left, `8` right, `2` centre across; `0x41` top,
/// `0x10` bottom, `2` centre down.
pub fn dock(rect: &mut Rect, code: u32, size: [Unit; 2]) -> Rect {
    use dock_code as c;
    let w = if code & c::FILL_W != 0 {
        rect.w
    } else {
        size[0]
    };
    let h = if code & c::FILL_H != 0 {
        rect.h
    } else {
        size[1]
    };
    let x = if code & (c::FILL_W | c::LEFT) != 0 {
        rect.x
    } else if code & c::RIGHT != 0 {
        rect.x + rect.w - w
    } else {
        rect.x + (rect.w - w) * 0.5
    };
    let y = if code & (c::FILL_H | c::TOP) != 0 {
        rect.y
    } else if code & c::BOTTOM != 0 {
        rect.y + rect.h - h
    } else {
        rect.y + (rect.h - h) * 0.5
    };
    if code & c::CONSUME_W != 0 {
        if code & c::FILL_W != 0 {
            *rect = Rect::new(rect.x + rect.w * 0.5, rect.y, 0.0, rect.h);
        } else {
            let take = w.min(rect.w);
            if code & c::LEFT != 0 {
                rect.x += take;
            }
            if code & (c::LEFT | c::RIGHT) != 0 {
                rect.w -= take;
            }
        }
    }
    if code & c::CONSUME_H != 0 {
        if code & c::FILL_H != 0 {
            *rect = Rect::new(rect.x, rect.y + rect.h * 0.5, rect.w, 0.0);
        } else {
            let take = h.min(rect.h);
            if code & c::TOP != 0 {
                rect.y += take;
            }
            if code & (c::TOP | c::BOTTOM) != 0 {
                rect.h -= take;
            }
        }
    }
    Rect::new(x, y, w, h)
}

/// A rect centred across `screen_w` at `top`.
pub(super) fn centred(screen_w: Unit, [w, h]: [Unit; 2], top: Unit) -> Rect {
    Rect::new(((screen_w - w) * 0.5).trunc().max(0.0), top, w, h)
}

impl TargetWindow {
    /// Opens the window showing `view`.
    pub fn open(tree: &mut Tree, view: &TargetView) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        // Locks `t`: the top kept, centred across on a resize.
        let window = tree.add_anchored(
            root,
            FrameSpec::new(
                centred(screen.w, TARGET_SIZE, TARGET_TOP),
                Box::new(Backdrop::default()),
            ),
            super::layout::frame_flags::TOP,
        );
        tree.set_identity(window, None, Some("Target"));
        // Its saved row.
        tree.set_hud_key(window, super::layout::hud::TARGET);
        let zero = Rect::default();
        let bar = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(TargetBar {
                    // The window's own dot frame draws the dots.
                    bar: MemberBar::new(view.fill, view.tag, view.name).compact(),
                    opacity: 1.0,
                }),
            ),
        );
        tree.set_mouse_enabled(bar, false);
        let dots = tree.add(window, FrameSpec::new(zero, Box::new(DotFrame::default())));
        tree.set_mouse_enabled(dots, false);
        let close = tree.add(
            window,
            FrameSpec::new(zero, Box::new(CloseButton::default())),
        );
        tree.set_layer(close, 1);
        let out = Self {
            window,
            backdrop: window,
            bar,
            dots,
            close,
        };
        out.update(tree, view);
        out
    }

    /// Re-projects `view`, the children placed for the window's size: its
    /// saved row may have changed it (observer mode has a row of its own).
    pub fn update(&self, tree: &mut Tree, view: &TargetView) {
        self.layout(tree);
        let mut switched = false;
        if let Some(b) = tree.control_mut::<Backdrop>(self.backdrop) {
            b.tint = view.backdrop;
            switched = b.agent != view.agent;
            b.agent = view.agent;
        }
        if let Some(b) = tree.control_mut::<TargetBar>(self.bar) {
            // A new agent never shows the old
            // one's name or tag while its own resolve.
            if switched {
                b.bar.set_other(view.fill, view.tag, view.name);
            } else {
                b.bar.set(view.fill, view.tag, view.name);
            }
            b.bar.set_dead(view.dead);
            b.bar.set_name_centred(view.dots.is_none());
            // OURS: no re-target pulse.
            b.opacity = 1.0;
        }
        let dots = view.dots.unwrap_or_default();
        // The name stops left of the dots.
        let n = DotFrame::cells(&dots).len();
        let reserve = match (n, tree.rect(self.dots)) {
            (0, _) | (_, None) => 0.0,
            (n, Some(r)) => {
                let w = DOT_SIDE.min(r.h) * Unit::from(u16::try_from(n).unwrap_or(u16::MAX));
                let bar_right = tree.rect(self.bar).map_or(r.x + r.w, |b| b.x + b.w);
                bar_right - (r.x + r.w) + w
            }
        };
        if let Some(b) = tree.control_mut::<TargetBar>(self.bar) {
            b.bar.set_label_reserve(reserve);
        }
        if let Some(d) = tree.control_mut::<DotFrame>(self.dots) {
            d.dots = dots;
        }
    }

    /// Places the children for the window's size: the insets, then the close
    /// button docked right, centred down, at 16×16 (its width taken off the
    /// right), then the bar filling the rest — [`dock`].
    pub fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [side, top] = INSETS;
        let mut inner = Rect::new(
            side,
            top,
            (frame.w - 2.0 * side).max(0.0),
            (frame.h - 2.0 * top).max(0.0),
        );
        let close = dock(&mut inner, dock_code::CLOSE, [CLOSE_SIDE, CLOSE_SIDE]);
        let bar = dock(&mut inner, dock_code::BAR, [0.0, 0.0]);
        let dots = Rect::new(
            bar.x,
            bar.y + 2.0,
            (bar.w - 2.0).max(0.0),
            (bar.h - 4.0).max(0.0),
        );
        for (child, rect) in [(self.close, close), (self.bar, bar), (self.dots, dots)] {
            if tree.rect(child) != Some(rect) {
                tree.set_rect(child, rect);
            }
        }
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
