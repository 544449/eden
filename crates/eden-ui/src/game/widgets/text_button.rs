//! The text button: its text in its normal or mouse-over colour, no body
//! ([`TextButton`]).

use super::button::ButtonState;
use crate::game::skin;
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, TextSource,
};

/// The text button's colours, normal and mouse-over: the blue link.
pub const TEXT_BUTTON_COLOURS: [[u8; 4]; 2] = [[0x64, 0xbe, 0xeb, 0xff], [0x78, 0xd2, 0xff, 0xff]];
/// The pale-gold pair every pregame link sets (`0xffffeab8` / `0xfffff5df`).
pub const LINK_GOLD: [[u8; 4]; 2] = [[0xff, 0xea, 0xb8, 0xff], [0xff, 0xf5, 0xdf, 0xff]];
/// The bullet: art 192402, a
/// 16×16 orange star.
pub const BULLET: u32 = 192_402;

/// Where the bullet is drawn for a text rect: `{x − 16, top −
/// 12, x, top + 4}` y-up, so 16×16 left of the text, its top 4 units
/// above the text's. `x` and `top` are the content rect's left and y-up top.
pub fn bullet_rect(text: Rect) -> Rect {
    Rect {
        x: text.x - 16.0,
        y: text.y - 4.0,
        w: 16.0,
        h: 16.0,
    }
}

/// The text button's text effects: underlined (no pregame link sets others).
pub const TEXT_BUTTON_EFFECTS: u32 = effect::UNDERLINE;
/// The text button's layout flags: left, centred vertically, wrapping.
pub const TEXT_BUTTON_FLAGS: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE);

/// A link. No image,
/// its text in its normal or mouse-over colour ([`TEXT_BUTTON_EFFECTS`],
/// [`TEXT_BUTTON_FLAGS`], the frame's default style); a click on
/// release notifies [`Notify::Activated`]. The client shows the hand cursor
/// over it: the screen sets that with `Tree::set_cursor`.
/// There is no disabled colour: the mouse-over colour under the pointer (mouse
/// focus), else the normal one.
#[derive(Debug)]
pub struct TextButton {
    label: LabelText,
    source: TextSource,
    colours: [[u8; 4]; 2],
    bullet: bool,
    state: ButtonState,
}

impl TextButton {
    /// A link in the engine's blue ([`TEXT_BUTTON_COLOURS`]).
    pub fn new(label: impl Into<LabelText>, source: TextSource) -> Self {
        Self {
            label: label.into(),
            source,
            colours: TEXT_BUTTON_COLOURS,
            bullet: false,
            state: ButtonState::default(),
        }
    }

    /// Normal and mouse-over colours; the pregame
    /// links pass [`LINK_GOLD`].
    #[must_use]
    pub fn with_colours(mut self, colours: [[u8; 4]; 2]) -> Self {
        self.colours = colours;
        self
    }

    /// Adds the bullet left of the text ([`bullet_rect`]).
    #[must_use]
    pub fn with_bullet(mut self) -> Self {
        self.bullet = true;
        self
    }

    /// The colour it draws in now: mouse-over while under the pointer (a
    /// disabled frame takes no mouse focus), else normal.
    pub fn colour(&self, enabled: bool) -> [u8; 4] {
        if enabled && self.state.hovered {
            self.colours[1]
        } else {
            self.colours[0]
        }
    }

    /// The pointer state.
    pub fn state(&self) -> ButtonState {
        self.state
    }

    /// Sets the pointer state directly: for scripted captures.
    pub fn set_state(&mut self, state: ButtonState) {
        self.state = state;
    }
}

impl Control for TextButton {
    fn kind(&self) -> &'static str {
        "text_button"
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.bullet {
            // Straight alpha stands in for the client's blend.
            skin::image(
                out,
                res,
                BULLET,
                None,
                bullet_rect(view.rect),
                view.scale,
                [255; 4],
                Blend::Alpha,
            );
        }
        let Some((now, generation)) = self.label.resolve(res) else {
            return;
        };
        // A composed text's values and a coded name's runs.
        let slots = now.slots();
        let req = TextRequest {
            text: now.rich(),
            rect: view.rect,
            style: u32::MAX,
            extra_effects: TEXT_BUTTON_EFFECTS,
            colour: Some(self.colour(view.enabled)),
            flags: TEXT_BUTTON_FLAGS,
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        text::frame_text(out, res, &req, view);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}
