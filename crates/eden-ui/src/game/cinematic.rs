//! The cinematic's screen effects.
//!
//! - [`CinematicOverlay::open`]: at a cinematic's start: the skip button (string `0x2f3`, layer 2),
//!   the skip count (layer 2) and the bars.
//! - [`bar_height`]: each bar `clamp(H − W/1.85, H/8, H/2) / 2` (the 1.85:1 letterbox).
//! - The bars: bottom and top, solid black, layer 1.
//! - The skip button's place: its native size at the bottom-right corner, less the safe-zone
//!   margin.
//! - The skip count's place: centred in the top bar.
//! - The subtitle: multi-line text, layer 2, text style [`SUBTITLE_STYLE`]; its native size for
//!   `(0.8 W, bar)`, centred in the bottom bar.
//! - [`fade_colour`]: the palette entry: an RGBA colour and its blend.
//! - The fade: the fade-out (an RGBA colour, a blend, seconds): a solid colour, eased **linearly**,
//!   `src + (dst − src)·min(t / s, 1)`.
//!
//! The skip button's click (Assumed: the client disables the button, one press, one
//! request, and sends `CtoS 99`): [`CinematicOverlay::notify`] reports it and disables
//! the button.
//!
//! The subtitle's colour is its style's.
//!
//! Assumed: its lines start at the box's left (the box is centred, the alignment of its lines is
//! not known); a cinematic's clear-screen statement read as the fade back to clear; the skip
//! label's own width (see [`skip_size`]).

use eden_client::post_override::{CINEMATIC_PALETTE, CinematicBlend};
use eden_client::ui_strings::StringKey;

use super::layout::frame_flags;
use super::skin;
use super::strings::{Shown, TextSlot, shown, slot_values};
use super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::widgets::button::{self, Button, ButtonSkin};
use super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource,
    Tree, Unit,
};

/// The skip button's label (string `0x2f3`).
pub const SKIP_TEXT: u32 = 0x2f3;
/// The aspect the bars letterbox to.
const LETTERBOX: Unit = 1.85;
/// The bars' colour.
const BAR: [u8; 4] = [0, 0, 0, 0xff];
/// The subtitle's widest, a share of the screen (its native size for `0.8 W`).
const SUBTITLE_WIDTH: Unit = 0.8;
/// The subtitle's default text style.
pub const SUBTITLE_STYLE: u32 = 0xb;
/// The skip count's colour (the labels' cream; the client's colour for it is
/// not known).
const COUNT_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The skip button's style. Its native size is [`button::native_size`] with no class floor.
pub const SKIP_STYLE: u32 = 0x44_2000;

/// The skip button's native size before its label lands: one line under
/// the 4.5 aspect floor, plus the client border
/// ([`CinematicOverlay::measure`] takes the measured label).
#[must_use]
pub fn skip_size(scale: &super::UiScale) -> [Unit; 2] {
    let line = super::screens::char_select::text_height(u32::MAX, scale);
    button::native_size([0.0, line], SKIP_STYLE, 0.0)
}

/// Statement 12's fade for palette `index`, as `(RGBA, blend)`, from
/// [`CINEMATIC_PALETTE`]; `None` past its end.
#[must_use]
pub fn fade_colour(index: u8) -> Option<([u8; 4], Blend)> {
    let entry = CINEMATIC_PALETTE.get(usize::from(index))?;
    let blend = match entry.blend {
        CinematicBlend::Alpha => Blend::Alpha,
        CinematicBlend::AddAlpha => Blend::AddAlpha,
    };
    Some((entry.rgba(), blend))
}
/// The default fade: black.
pub const FADE_DEFAULT: ([u8; 4], Blend) = ([0, 0, 0, 0xff], Blend::Alpha);

/// Each letterbox bar's height on a `screen` of `[W, H]`.
#[must_use]
pub fn bar_height(screen: [Unit; 2]) -> Unit {
    let [w, h] = screen;
    (h - w / LETTERBOX).min(h * 0.5).max(h * 0.125) * 0.5
}

/// What the effects show this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CinematicView {
    /// The fade's colour now (alpha included) and its op; `None` clear.
    pub fade: Option<([u8; 4], Blend)>,
    /// The subtitle.
    pub subtitle: Option<StringKey>,
    /// The skip count.
    pub skip_count: Option<StringKey>,
}

/// The full-screen layer: the fade, the bars, the subtitle, the count.
#[derive(Debug, Default)]
struct EffectsLayer {
    view: CinematicView,
    subtitle: Option<TextSlot>,
    count: Option<TextSlot>,
}

impl EffectsLayer {
    /// The skip count, centred in `rect` (the top bar).
    fn line(
        slot: &TextSlot,
        rect: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let Some((text, generation)) = shown(slot, res.strings()) else {
            return;
        };
        // A script string is wire runs: its slots carry the glyphs.
        let slots = match &text {
            Shown::Text(resolved) => slot_values(resolved),
            Shown::Digits(_) => Vec::new(),
        };
        let req = TextRequest {
            text: text.rich(),
            rect,
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(COUNT_COLOUR),
            flags: LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        let _ = text::frame_text(out, res, &req, view);
    }

    /// The subtitle: its native size for `0.8 W` (wrapped there), centred in
    /// the bottom bar `bar`; style [`SUBTITLE_STYLE`] with effects `0x10`.
    fn subtitle(
        slot: &TextSlot,
        bar: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let Some((text, generation)) = shown(slot, res.strings()) else {
            return;
        };
        let slots = match &text {
            Shown::Text(resolved) => slot_values(resolved),
            Shown::Digits(_) => Vec::new(),
        };
        let mut req = TextRequest {
            text: text.rich(),
            rect: Rect::new(0.0, 0.0, bar.w * SUBTITLE_WIDTH, 0.0),
            style: SUBTITLE_STYLE,
            extra_effects: effect::SHADOW,
            colour: None,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        let [w, h] = text::measure(res, &req, view.scale);
        req.rect = Rect::new(bar.x + (bar.w - w) * 0.5, bar.y + (bar.h - h) * 0.5, w, h);
        let _ = text::frame_text(out, res, &req, view);
    }
}

impl Control for EffectsLayer {
    fn kind(&self) -> &'static str {
        "cinematic_effects"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if let Some((colour, blend)) = self.view.fade {
            out.push_quad(
                view.scale.to_device(r),
                [0.5, 0.5, 0.5, 0.5],
                super::WHITE,
                colour,
                blend,
            );
        }
        let bar = bar_height([r.w, r.h]);
        skin::solid(out, Rect::new(r.x, r.y, r.w, bar), view.scale, BAR);
        let bottom = Rect::new(r.x, r.y + r.h - bar, r.w, bar);
        skin::solid(out, bottom, view.scale, BAR);
        if let Some(slot) = &self.subtitle {
            Self::subtitle(slot, bottom, view, out, res);
        }
        if let Some(slot) = &self.count {
            Self::line(slot, Rect::new(r.x, r.y, r.w, bar), view, out, res);
        }
    }
}

/// The open effects.
#[derive(Debug)]
pub struct CinematicOverlay {
    layer: FrameId,
    skip: FrameId,
}

impl CinematicOverlay {
    /// At a cinematic's start: the layer over the whole screen (it takes no mouse) and
    /// the skip button at the bottom-right corner, both following a resize.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.scale().screen;
        let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
        let layer = tree.add_anchored(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, screen[0], screen[1]),
                Box::new(EffectsLayer::default()),
            ),
            all,
        );
        tree.set_mouse_enabled(layer, false);
        let [w, h] = skip_size(tree.scale());
        let skip = tree.add_anchored(
            root,
            FrameSpec::new(
                Rect::new((screen[0] - w).max(0.0), (screen[1] - h).max(0.0), w, h),
                Box::new(Button::new(
                    LabelText::client(SKIP_TEXT),
                    TextSource::Authored(SKIP_TEXT),
                    ButtonSkin::Standard,
                )),
            ),
            frame_flags::RIGHT | frame_flags::BOTTOM,
        );
        // The cinematic's own frames stay while it hides the game
        // controls (`Tree::set_controls_hidden`).
        tree.set_not_a_control(layer);
        tree.set_not_a_control(skip);
        tree.raise_top_level(layer);
        tree.raise_top_level(skip);
        Self { layer, skip }
    }

    /// The skip button at its native size once its label has landed: the label measured on one
    /// line, then [`button::native_size`]; kept at the bottom-right corner. Call each frame.
    pub fn measure(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let m = super::measure::Measure::line(u32::MAX).effects(effect::SOFT_SHADOW);
        let Some(label) = super::measure::string_size(res, &scale, SKIP_TEXT, m) else {
            return;
        };
        let [w, h] = button::native_size(label, SKIP_STYLE, 0.0);
        if let Some(r) = tree.rect(self.skip)
            && ((r.w - w).abs() > Unit::EPSILON || (r.h - h).abs() > Unit::EPSILON)
        {
            let screen = scale.screen;
            tree.set_rect(
                self.skip,
                Rect::new((screen[0] - w).max(0.0), (screen[1] - h).max(0.0), w, h),
            );
        }
    }

    /// Re-projects `view`.
    pub fn update(&self, tree: &mut Tree, view: &CinematicView) {
        if let Some(l) = tree.control_mut::<EffectsLayer>(self.layer) {
            let keyed =
                |slot: &mut Option<TextSlot>, key: Option<StringKey>| match (slot.as_mut(), key) {
                    (Some(s), Some(k)) if s.key() == k => {}
                    (_, k) => *slot = k.map(|k| TextSlot::renew(slot.take(), k)),
                };
            keyed(&mut l.subtitle, view.subtitle);
            keyed(&mut l.count, view.skip_count);
            l.view = view.clone();
        }
    }

    /// `true` for the skip button's click; it disables itself (one press,
    /// one request).
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> bool {
        if n == Notify::Activated(self.skip) {
            tree.set_enabled(self.skip, false);
            return true;
        }
        false
    }

    /// The skip button, for a host's test of the press.
    #[must_use]
    pub const fn skip_button(&self) -> FrameId {
        self.skip
    }

    /// At a cinematic's end: everything goes.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.skip);
        tree.remove(self.layer);
    }
}

#[cfg(test)]
mod tests {
    use super::{Blend, fade_colour};

    /// The fade reads the shared palette as RGBA with its blend; past the
    /// end there is none (the caller falls back to the default).
    #[test]
    fn the_fade_reads_the_shared_palette() {
        assert_eq!(fade_colour(0), Some(([0, 0, 0, 0xff], Blend::Alpha)));
        assert_eq!(
            fade_colour(3),
            Some(([0xff, 0x8c, 0x28, 0x23], Blend::AddAlpha))
        );
        assert_eq!(
            fade_colour(7),
            Some(([0x12, 0x26, 0x5e, 0xff], Blend::Alpha))
        );
        assert_eq!(fade_colour(10), None);
    }
}
