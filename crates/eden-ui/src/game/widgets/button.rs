//! Push buttons, drawn with the client's skins.
//!
//! Covered: the texture state machine, the twelve file ids, the metrics and
//! the label colour (click on release).
//!
//! A button is two archive reads and arithmetic. The body is a 32×32
//! nine-slice picked by skin and state. Hover is a second layer, the DXTL
//! overlay 134700 at texture-stage op 14 ([`Blend::Mod2x`]), never a hover texture.
//! The label uses the frame's default style with `SOFT_SHADOW` (`0x40`) and
//! the `'_'` mnemonic flag (`0x02`) OR'd in.

use crate::game::layout::{FramePosition, frame_flags};
use crate::game::skin;
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use crate::game::ui_art::RichText;
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameView, Notify, Rect, Resources, TextSource,
    UiScale, Unit,
};

/// Hover overlay: `ATEX`/`DXTL`, drawn white at [`Blend::Mod2x`].
pub const HOVER: u32 = 134_700;
/// The disabled body, shared by all three skins.
pub const BODY_DISABLED: u32 = 134_703;

/// Label colour, enabled and disabled.
pub const LABEL_COLOUR: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
/// Label colour when disabled.
pub const LABEL_DISABLED: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];

/// A skinned push button's label layout: centred on both axes, wrapping, over
/// the whole client rect. Eden adds
/// [`LayoutFlags::TIGHT_WRAP`]: a wrapped label's lines sit closer than the
/// client's.
pub const LABEL_FLAGS: LayoutFlags =
    LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::TIGHT_WRAP);
/// A page tab's label layout. Assumed: centred on both axes, one line.
pub const TAB_LABEL_FLAGS: LayoutFlags =
    LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);

/// The button's client border summed per axis (`{10, 11, 10, 9}`, skinned
/// only), which the native size adds.
pub const BORDER_SUM: [Unit; 2] = [20.0, 20.0];

/// The button's width floor as a multiple of the label's height, by style
/// bits `0x600000`: 1, 3, 4.5, 6 (`w = max(w, h · k)`).
pub const fn aspect_floor(style_word: u32) -> Unit {
    match style_word & 0x60_0000 {
        0x20_0000 => 3.0,
        0x40_0000 => 4.5,
        0x60_0000 => 6.0,
        _ => 1.0,
    }
}

/// A skinned push button's native size for its label
/// measured on one line, `[w, h]`: the aspect floor, then the width floor
/// (`class_floor`, 100 or 120), then the client border.
pub fn native_size(label: [Unit; 2], style_word: u32, class_floor: Unit) -> [Unit; 2] {
    let [w, h] = label;
    let w = w.max(h * aspect_floor(style_word)).max(class_floor);
    [w + BORDER_SUM[0], h + BORDER_SUM[1]]
}

/// The native height of a skinned button whose label draws in the frame's
/// default style: one line plus [`BORDER_SUM`] (32 at the default scale).
pub fn native_height(scale: &UiScale) -> Unit {
    crate::game::screens::char_select::text_height(u32::MAX, scale) + BORDER_SUM[1]
}

/// The button's style bits. Play and create-with-no-character are green (A);
/// create character, play with no character, edit account, delete and rename
/// character and logout are blue (C); log in is green (A).
pub mod style {
    /// Draw the game skin; cleared, the button draws a flat quad instead.
    pub const SKIN: u32 = 0x4_0000;
    /// Skin A (primary, green).
    pub const PRIMARY: u32 = 0x80_0000;
    /// The default button: Enter reaches it past a focused control. Also
    /// selects skin A (mask `0x804000`).
    pub const DEFAULT: u32 = 0x4000;
    /// The cancel button: Escape.
    pub const CANCEL: u32 = 0x2000;
    /// Skin B (variant).
    pub const VARIANT: u32 = 0x8000;
    /// Present in every image-button word: with `0x200000` (bits
    /// `0x600000`) it sets the button's width floor, `0x400000` alone = 4.5×
    /// the label height ([`super::aspect_floor`]).
    pub const IMAGE_400000: u32 = 0x40_0000;
}

/// Which body family a button draws (style bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSkin {
    /// A, primary: [`style::PRIMARY`] or [`style::DEFAULT`]. Idle 134702 (green), down 195338.
    Primary,
    /// B, variant: [`style::VARIANT`]. Idle 382135, down 382137.
    Variant,
    /// C, standard: neither. Idle 134705 (blue), down 134704.
    Standard,
    /// The check skin: idle 134709, checked or pushed 134708, disabled 134707,
    /// whatever the style. The party window's buttons.
    Check,
}

impl ButtonSkin {
    /// The skin a style word selects: A when
    /// `style & 0x804000`, else B when `& 0x8000`, else C. The `0x40000`
    /// (skinned) bit is assumed set: every screen button has it.
    pub const fn of_style(style_word: u32) -> Self {
        if style_word & (style::PRIMARY | style::DEFAULT) != 0 {
            Self::Primary
        } else if style_word & style::VARIANT != 0 {
            Self::Variant
        } else {
            Self::Standard
        }
    }

    /// The texture choice. `down` is checked-or-pushed.
    pub const fn art(self, enabled: bool, down: bool) -> u32 {
        if let Self::Check = self {
            return match (enabled, down) {
                (false, _) => 134_707,
                (true, true) => 134_708,
                (true, false) => 134_709,
            };
        }
        if !enabled {
            return BODY_DISABLED;
        }
        match (self, down) {
            (Self::Check, _) => 134_709,
            (Self::Primary, false) => 134_702,
            (Self::Primary, true) => 195_338,
            (Self::Variant, false) => 382_135,
            (Self::Variant, true) => 382_137,
            (Self::Standard, false) => 134_705,
            (Self::Standard, true) => 134_704,
        }
    }
}

/// Where the button's press is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Press {
    /// Not pressed.
    #[default]
    Up,
    /// Pressed, pointer over the button: drawn pushed.
    Down,
    /// Pressed and captured, pointer off the button: drawn up. Re-entering
    /// makes it `Down` again. The pushed state follows `inside` while the left
    /// button is held (re-entering pushes only an enabled button), and a release
    /// clicks only while it is still pushed.
    DownOutside,
}

/// A button's pointer state machine, driven by the tree's [`FrameEvent`]s.
/// The click fires on release inside; firing
/// on press is not modelled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonState {
    /// Pointer over the button.
    pub hovered: bool,
    /// The press.
    pub press: Press,
}

impl ButtonState {
    /// Applies `ev`. Returns `true` when it completes a click.
    pub fn on(&mut self, ev: FrameEvent, enabled: bool) -> bool {
        if !enabled {
            // A disabled frame neither takes focus nor keeps a press.
            *self = Self::default();
            return false;
        }
        match ev {
            FrameEvent::Enter => {
                self.hovered = true;
                if self.press == Press::DownOutside {
                    self.press = Press::Down;
                }
                false
            }
            FrameEvent::Leave => {
                self.hovered = false;
                if self.press == Press::Down {
                    self.press = Press::DownOutside;
                }
                false
            }
            FrameEvent::Press(_) => {
                self.hovered = true;
                self.press = Press::Down;
                false
            }
            // Moves while captured: Enter/Leave already track inside/outside.
            FrameEvent::Drag(_) => false,
            FrameEvent::Release { inside } => {
                let click = inside && self.press != Press::Up;
                self.press = Press::Up;
                self.hovered = inside;
                click
            }
        }
    }

    /// Drawn pushed: pressed with the pointer over it.
    pub fn down(&self) -> bool {
        self.press == Press::Down
    }
}

/// The label rect inside a button rect (top-down frame units).
///
/// The client border is `{10, 11, 10, 9}`, plus
/// `{1, −1, −1, 1}` when checked or pushed. Both are in the client's y-up `{left,
/// bottom, right, top}` order, which makes the inset top 9 and bottom 11. The
/// press then moves the label one unit
/// right and one unit down, which is the usual look of a pushed button.
pub fn label_rect(rect: Rect, down: bool) -> Rect {
    let [mut l, mut b, mut r, mut t] = [10.0, 11.0, 10.0, 9.0];
    if down {
        l += 1.0;
        b -= 1.0;
        r -= 1.0;
        t += 1.0;
    }
    inset(rect, [l, b, r, t])
}

/// [`label_rect`] for the check skin ([`ButtonSkin::Check`]): client border
/// `{6, 5, 8, 6}` y-up `{l, b, r, t}`, plus `{0, −1, 0, 1}` when checked or
/// pushed.
pub fn check_label_rect(rect: Rect, down: bool) -> Rect {
    let [l, mut b, r, mut t] = CHECK_BORDER;
    if down {
        b -= 1.0;
        t += 1.0;
    }
    inset(rect, [l, b, r, t])
}

/// The check skin's client border, y-up `{l, b, r, t}`.
pub const CHECK_BORDER: [Unit; 4] = [6.0, 5.0, 8.0, 6.0];
/// [`CHECK_BORDER`] summed per axis, what the native size adds.
pub const CHECK_BORDER_SUM: [Unit; 2] = [14.0, 11.0];

/// A check-skin button's native height: one default line plus
/// [`CHECK_BORDER_SUM`].
pub fn check_native_height(scale: &UiScale) -> Unit {
    crate::game::screens::char_select::text_height(u32::MAX, scale) + CHECK_BORDER_SUM[1]
}

/// `rect` inset by a y-up `{l, b, r, t}` border, top-down.
fn inset(rect: Rect, [l, b, r, t]: [Unit; 4]) -> Rect {
    Rect {
        x: rect.x + l,
        y: rect.y + t,
        w: rect.w - l - r,
        h: rect.h - t - b,
    }
}

/// Draws `label` at `rect` if it has text this frame (a pending client
/// string draws nothing).
pub(super) fn draw_label(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    label: &LabelText,
    rect: Rect,
    flags: LayoutFlags,
) {
    let Some((now, generation)) = label.resolve(res) else {
        return;
    };
    // A `Wire` label's wire runs (a coded name: the Party
    // Search window's leader buttons) fill its slots, as a label's.
    let slots = now.slots();
    let mut req = TextRequest {
        flags,
        generation,
        slots: &slots,
        extra_effects: label_effects(label),
        ..label_request(now.rich(), view.id, rect, view.enabled)
    };
    // In a toolbox window a push button's one-line label is centred across by
    // its glyphs, not its line box, which left "Edit" half a unit left (its
    // cap band centres down in `text::text_runs`). The client's own screens
    // keep the client's placement.
    if flags == LABEL_FLAGS && out.toolbox_look() {
        let [dx, _] = text::ink_centring(res, &req, view.scale);
        req.rect = Rect::new(rect.x + dx, rect.y, rect.w, rect.h);
    }
    text::frame_text(out, res, &req, view);
}

/// Every shown push button whose label would be cut inside a word grows to
/// its one-line native width (label plus [`BORDER_SUM`]). The client's text
/// cuts such a word between characters as Eden's does; its buttons never
/// meet one, as each takes its native size (the label
/// measured on one line). Eden's fixed-width buttons take it here. The
/// button grows away from a button beside it in its row (left when one is on
/// its right, right when one is on its left), else about its centre. Call
/// once per frame after the windows lay out.
pub fn grow_split_labels(tree: &mut super::super::Tree, res: &mut Resources) {
    let scale = *tree.scale();
    let mut stack = vec![tree.root()];
    while let Some(id) = stack.pop() {
        stack.extend(tree.children(id).iter().copied());
        let Some(rect) = tree.rect(id).filter(|_| tree.shown(id)) else {
            continue;
        };
        let Some(w) = split_label_width(tree, res, &scale, id, rect).filter(|&w| w > rect.w) else {
            continue;
        };
        // The width floor: an anchored or laid-out frame is raised to its
        // control's minimum size when it is placed.
        if let Some(b) = tree.control_mut::<Button>(id) {
            b.min_width = b.min_width.max(w);
        }
        let grow = w - rect.w;
        let anchors = tree.position(id).map(|p| p.flags);
        let edges = anchors.map(|f| (f & frame_flags::LEFT != 0, f & frame_flags::RIGHT != 0));
        let (left, right) = match edges {
            // An anchored button keeps the edge it is anchored to.
            Some((true, false)) => (true, false),
            Some((false, true)) => (false, true),
            _ => row_neighbours(tree, id, rect),
        };
        let x = match (left, right) {
            (false, true) => rect.x - grow,
            (true, false) => rect.x,
            _ => rect.x - grow * 0.5,
        };
        let grown = Rect::new(x, rect.y, w, rect.h);
        match (anchors, tree.parent(id)) {
            (Some(flags), Some(parent)) => {
                // A position is kept inside the parent's inset.
                let [l, t, _, _] = tree.content_inset(parent);
                let size = tree.content_size(parent);
                let inner = Rect::new(grown.x - l, grown.y - t, grown.w, grown.h);
                tree.set_position(id, FramePosition::from_rect(inner, size, flags));
            }
            _ => tree.set_rect(id, grown),
        }
    }
}

/// For a push button at `rect` whose wrapped label cuts a word: its
/// one-line label plus [`BORDER_SUM`]. `None` for any other frame.
fn split_label_width(
    tree: &mut super::super::Tree,
    res: &mut Resources,
    scale: &UiScale,
    id: FrameId,
    rect: Rect,
) -> Option<Unit> {
    let b = tree.control_mut::<Button>(id)?;
    if b.skin == ButtonSkin::Check {
        return None;
    }
    let (now, _) = b.label.resolve(res)?;
    let slots = now.slots();
    let mut req = TextRequest {
        flags: LABEL_FLAGS,
        slots: &slots,
        extra_effects: label_effects(&b.label),
        ..label_request(now.rich(), id, label_rect(rect, false), true)
    };
    if !text::splits_a_word(res, &req, scale) {
        return None;
    }
    // One line, uncut (as `measure::text_size` measures a line).
    req.flags = LayoutFlags(LayoutFlags::NO_WRAP);
    req.rect = Rect::new(0.0, 0.0, 0.0, 0.0);
    Some(text::measure(res, &req, scale)[0] + BORDER_SUM[0])
}

/// Whether a shown sibling button of `id` (at `rect`) shares its row on its
/// left, and on its right.
fn row_neighbours(tree: &mut super::super::Tree, id: FrameId, rect: Rect) -> (bool, bool) {
    let siblings: Vec<FrameId> = tree
        .parent(id)
        .map_or_else(Vec::new, |p| tree.children(p).to_vec());
    let (mut left, mut right) = (false, false);
    for s in siblings {
        if s == id || !tree.shown(s) || tree.control_mut::<Button>(s).is_none() {
            continue;
        }
        let Some(o) = tree.rect(s) else {
            continue;
        };
        if o.y >= rect.y + rect.h || rect.y >= o.y + o.h {
            continue;
        }
        if o.x + o.w <= rect.x + rect.w * 0.5 {
            left = true;
        } else if o.x >= rect.x + rect.w * 0.5 {
            right = true;
        }
    }
    (left, right)
}

/// A button or tab label: the frame's default style with `SOFT_SHADOW` OR'd
/// in and the mnemonic flag, so `"_Play"` draws `Play` with `P` underlined
/// ([`effect::MNEMONIC`]; assumed from the button's hot keys).
pub(super) fn label_request(
    label: &RichText,
    frame: FrameId,
    rect: Rect,
    enabled: bool,
) -> TextRequest<'_> {
    TextRequest {
        text: label,
        rect,
        style: u32::MAX,
        extra_effects: effect::SOFT_SHADOW | effect::MNEMONIC,
        colour: Some(if enabled {
            LABEL_COLOUR
        } else {
            LABEL_DISABLED
        }),
        flags: TAB_LABEL_FLAGS,
        hovered_anchor: None,
        slots: &[],
        frame,
        generation: 0,
    }
}

/// A push button with the game skin.
#[derive(Debug)]
pub struct Button {
    label: LabelText,
    source: TextSource,
    skin: ButtonSkin,
    min_width: Unit,
    state: ButtonState,
    /// The style word whose key bits [`Tree::add`] registers
    /// ([`Self::with_style`]); 0 registers nothing.
    ///
    /// [`Tree::add`]: crate::game::Tree::add
    style: u32,
    /// The text tip, drawn while hovered
    /// (disabled or not, as the hover overlay); `None`: no tip.
    tip: Option<eden_client::ui_strings::StringKey>,
    /// The label's mnemonic ([`mnemonic_of`]), kept by the last draw (a
    /// client label resolves there).
    mnemonic: std::cell::Cell<Option<char>>,
}

/// The hotkey: the character after the first `'_'` of
/// `label`, lower case, when it is a digit or a letter.
#[must_use]
pub fn mnemonic_of(label: &RichText) -> Option<char> {
    use crate::game::ui_art::RunContent;
    let mut chars = label.runs.iter().flat_map(|run| match &run.content {
        RunContent::Text(text) => text.clone(),
        RunContent::Slot(_) => Vec::new(),
    });
    chars.find(|&c| c == '_')?;
    let c = chars.next()?.to_lowercase().next()?;
    (c.is_ascii_digit() || c.is_alphabetic()).then_some(c)
}

/// Whether `label` is client text (a table or wire string), the only kind
/// whose `'_'` is a mnemonic (underlined, a hot key). A name, a typed build
/// or template title or an Eden/GWToolbox text keeps its `'_'` as a
/// character (GWToolbox shows "`a_b`") and never takes a game key.
pub(super) fn client_label(label: &LabelText) -> bool {
    use eden_client::ui_strings::StringKey;
    match label {
        LabelText::Authored(_) | LabelText::Piece(_) => false,
        LabelText::Client(slot) => !matches!(
            slot.key(),
            StringKey::Eden { .. } | StringKey::EdenArgs { .. } | StringKey::EdenIds { .. }
        ),
    }
}

/// [`label_request`]'s effects for `label`: the mnemonic only for client
/// text ([`client_label`]); other text draws every `'_'`.
pub(crate) fn label_effects(label: &LabelText) -> u32 {
    if client_label(label) {
        effect::SOFT_SHADOW | effect::MNEMONIC
    } else {
        effect::SOFT_SHADOW
    }
}

impl Button {
    /// The body family it draws.
    #[must_use]
    pub const fn skin(&self) -> ButtonSkin {
        self.skin
    }

    /// A button with an authored label ([`RichText`]) or a client string
    /// ([`LabelText::client`]). `source` is what the probe reports.
    pub fn new(label: impl Into<LabelText>, source: TextSource, skin: ButtonSkin) -> Self {
        Self {
            label: label.into(),
            source,
            skin,
            min_width: 0.0,
            state: ButtonState::default(),
            style: 0,
            tip: None,
            mnemonic: std::cell::Cell::new(None),
        }
    }

    /// Its style word, so that adding it registers [`style::DEFAULT`] /
    /// [`style::CANCEL`] as the client's buttons do.
    #[must_use]
    pub const fn with_style(mut self, style: u32) -> Self {
        self.style = style;
        self
    }

    /// Registers the text tip with `Some`, removes it with `None`.
    pub fn set_tip(&mut self, tip: Option<eden_client::ui_strings::StringKey>) {
        self.tip = tip;
    }

    /// The registered tip (a probe).
    #[must_use]
    pub fn tip(&self) -> Option<eden_client::ui_strings::StringKey> {
        self.tip
    }

    /// Its label (its own slot, the one that holds the
    /// landed text: a caller measures it).
    #[must_use]
    pub const fn label(&self) -> &LabelText {
        &self.label
    }

    /// The width floor, 100 or 120.
    #[must_use]
    pub fn with_min_width(mut self, w: Unit) -> Self {
        self.min_width = w;
        self
    }

    /// Sets the label to the client string `id`; the slot is kept (see
    /// `Window::set_title_key`).
    pub fn set_label_id(&mut self, id: u32) {
        let key = eden_client::ui_strings::StringKey::Id(id);
        match &mut self.label {
            LabelText::Client(slot) => {
                if slot.key() != key {
                    slot.set_key(key);
                }
            }
            label => {
                *label = LabelText::client(id);
            }
        }
        self.source = TextSource::Authored(id);
    }

    /// [`Self::set_label_id`] with a composed key (a numbered label such
    /// as string `0x3c2` with `(1, max)`); the source stays.
    pub fn set_label_key(&mut self, key: eden_client::ui_strings::StringKey) {
        match &mut self.label {
            LabelText::Client(slot) => {
                if slot.key() != key {
                    slot.set_key(key);
                }
            }
            label => {
                *label = LabelText::Client(crate::game::strings::TextSlot::new(key));
            }
        }
    }

    /// The pointer state.
    pub fn state(&self) -> ButtonState {
        self.state
    }

    /// Sets the pointer state directly: for scripted captures, which have no
    /// pointer.
    pub fn set_state(&mut self, state: ButtonState) {
        self.state = state;
    }
}

impl Control for Button {
    fn kind(&self) -> &'static str {
        "button"
    }

    fn button_style(&self) -> u32 {
        self.style
    }

    fn mnemonic(&self) -> Option<char> {
        self.mnemonic.get()
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some((now, _)) = self.label.resolve(res) {
            let hot = client_label(&self.label).then(|| mnemonic_of(now.rich()));
            self.mnemonic.set(hot.flatten());
        }
        let down = self.state.down();
        let body = self.skin.art(view.enabled, down);
        skin::nine_slice(
            out,
            res,
            body,
            view.rect,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
        // The hover overlay follows the hover state alone, disabled or not.
        if view.hovered {
            skin::image(
                out,
                res,
                HOVER,
                None,
                view.rect,
                view.scale,
                [255; 4],
                Blend::Mod2x,
            );
        }
        draw_label(
            out,
            res,
            view,
            &self.label,
            if self.skin == ButtonSkin::Check {
                check_label_rect(view.rect, down)
            } else {
                label_rect(view.rect, down)
            },
            LABEL_FLAGS,
        );
        if view.hovered
            && let Some(key) = self.tip
        {
            super::tooltip::draw_line_tip(out, res, view.scale, view.rect, &[key]);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }

    fn min_size(&self) -> [Unit; 2] {
        [self.min_width, 0.0]
    }
}

#[cfg(test)]
mod tests;
