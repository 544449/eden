//! The NPC / gadget interaction dialog: a projection: the host
//! (`eden_client::npc_dialog`) keeps the session; this draws the coded body and
//! one [`DialogButton`] per option, and reports the option clicked.
//!
//! | Here | What |
//! |---|---|
//! | [`NpcDialog::open`] | the body text (colour `0xfff0f0f0`) |
//! | [`NpcDialog::add_option`] | an option button carrying the option id |
//! | `NpcDialog::sync_anchors` | the body's `<a=id>` anchors, stripped from the text: each is an option before the server's, icon [`anchor_icon`], id the anchor's — a quest offer's answers |
//! | [`NpcDialog::skill_images`] | icon type `0x1b`: a skill image of the option's skill word in place of an image-list cell |
//! | [`NpcDialog::notify`] | the option's id, then the dialog closes |
//! | [`NpcDialog::layout`] | the dialog's sizing |
//!
//! Layout: the dialog's content is [`CONTENT_W`] wide (widened only by a bottom
//! button row); the speaker's name (text style 8) and a blank line of the default
//! text height above the view (at most [`VIEW_MAX_H`] tall); in the view, the
//! body full width at its native (wrapped) height, a blank line, then the options
//! centred, at most [`OPTION_MAX_W`] wide, [`OPTION_GAP`] apart. The form
//! `[GmView-Dialog] NPCInteract = 512,384,0,0` has no anchor: the window is
//! centred at its size.
//!
//! The window (`WINDOW_STYLE`) has no caption, only the close box. Its click
//! only closes the window ([`NpcDialog::closed`]):
//! nothing is sent on close or destroy.
//!
//! The speaker's name ([`NpcDialog::set_speaker`]) is the host's tag name
//! for the agent (its `86`/`89`/`155` record).
//!
//! The view scrolls: content taller than [`VIEW_MAX_H`] shows the view's bar
//! (the bar past `content > height + 0.1`, the content re-measured 4 + 16
//! narrower; Eden's [`ScrollView`]). An option is as tall as its wrapped label
//! or its icon ([`option_height`]), so a long label wraps inside its outline.
//!
//! Eden's divergences, recorded: the body's and each label's height is the
//! line height (an option's its icon's) until its text has landed and
//! measured. The speaker's portrait is not drawn.

use std::sync::Arc;

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, UiText};

use super::measure::{Measure, label_size, text_size};
use super::strings::{StringState, TextSlot};
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::dialog_button::{
    DIALOG_BUTTON_STYLE, DIALOG_ICON_SLOT, DialogButton, DialogSkill, SKILL_ICON_KIND,
    dialog_button_layout, dialog_icon_size,
};
use super::widgets::label::Label;
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP, HIDE_SLACK};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border};
use super::{FrameId, FrameSpec, Notify, Rect, Resources, TextSource, Tree, UiScale, Unit};

/// The content's width.
pub const CONTENT_W: Unit = 272.0;
/// …and the view's height at most (`min(350, avail)`).
pub const VIEW_MAX_H: Unit = 350.0;
/// An option's width at most (`min(250, w)`), centred…
pub const OPTION_MAX_W: Unit = 250.0;
/// …and the gap between two options (`−4` before every option but the
/// first).
pub const OPTION_GAP: Unit = 4.0;
/// An option's client border: 4 on every side, `{5, 3, 3, 5}` (y-up) while
/// pushed.
pub const OPTION_BORDER: Unit = 4.0;
/// An option's least height with a large icon: the taller of the icon and the
/// text, plus [`OPTION_BORDER`] above and below (40 with a 32-unit icon, 24
/// with a 16-unit one).
pub const OPTION_H: Unit = DIALOG_ICON_SLOT + 2.0 * OPTION_BORDER;
/// …and without an icon a text-only option is at least 16 tall.
pub const TEXT_ONLY_H: Unit = 16.0;
/// The content's width while the view's bar shows: [`CONTENT_W`] less the
/// bar and its 4-unit trim.
pub const SCROLLED_W: Unit = CONTENT_W - BAR_WIDTH - CONTENT_GAP;
/// The window's style: the close box and no caption.
const WINDOW_STYLE: u32 = super::widgets::window_frame::style::BUTTON_AREA;
/// The body's colour (`0xfff0f0f0`).
const BODY_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The speaker's name's text style.
pub const NAME_STYLE: u32 = 8;
/// The form section and control that place it (`NPCInteract`, no anchor).
pub const FORM: (&str, &str) = ("GmView-Dialog", "NPCInteract");

/// The first anchor id with an icon of its own; four ids have one.
pub const ANCHOR_ICON_FIRST: u32 = 0x7f;
/// …and the icon types of anchors `0x7f..=0x82`.
pub const ANCHOR_ICONS: [u32; 4] = [0x1a, 0x0f, 0x0b, 0x15];
/// Every other anchor's icon type.
pub const ANCHOR_ICON: u32 = 0x0b;

/// The icon type of the option made from body anchor `id`.
#[must_use]
pub fn anchor_icon(id: u32) -> u32 {
    id.checked_sub(ANCHOR_ICON_FIRST)
        .and_then(|i| ANCHOR_ICONS.get(usize::try_from(i).ok()?))
        .copied()
        .unwrap_or(ANCHOR_ICON)
}

/// The id of a body anchor without a number.
pub const NO_ANCHOR_ID: u32 = u32::MAX;

/// The body's anchors as options, in order: each one's id (`<a=id>`, or
/// [`NO_ANCHOR_ID`]) and its text as a label, its parameters included.
fn anchor_options(text: &UiText) -> Vec<(u32, LabelText)> {
    text.anchor_texts()
        .into_iter()
        .map(|(id, text)| {
            let label = LabelText::Piece(Arc::new(text));
            (id.unwrap_or(NO_ANCHOR_ID), label)
        })
        .collect()
}

/// An option's height for a label `text_h` tall (`None` until it has
/// measured): the taller of the label and its icon (`icon`, its size; or
/// [`TEXT_ONLY_H`]), plus [`OPTION_BORDER`] above and below.
#[must_use]
pub fn option_height(text_h: Option<Unit>, icon: Option<Unit>) -> Unit {
    let least = icon.unwrap_or(TEXT_ONLY_H);
    text_h.unwrap_or(0.0).max(least) + 2.0 * OPTION_BORDER
}

/// Below a body `body_h` tall and a blank `line`, each option of `heights`
/// [`OPTION_GAP`] after the one before. Returns each option's top and the
/// content's height.
#[must_use]
pub fn stack(body_h: Unit, line: Unit, heights: &[Unit]) -> (Vec<Unit>, Unit) {
    let mut y = body_h + line;
    let mut tops = Vec::with_capacity(heights.len());
    for (i, h) in heights.iter().enumerate() {
        if i > 0 {
            y += OPTION_GAP;
        }
        tops.push(y);
        y += h;
    }
    (tops, y)
}

/// The icon type that is a bottom button, not an option
/// (style [`BOTTOM_STYLE`], the option's text and id).
pub const BOTTOM_ICON: u32 = 0xc;
/// A bottom button's style.
pub const BOTTOM_STYLE: u32 = 0x4_0300;
/// A bottom button's width at least (`max(100, native w)`).
pub const BOTTOM_MIN_W: Unit = 100.0;

/// One bottom button: its frame, its id, its label and its size (`None`
/// until the label has measured).
#[derive(Debug)]
struct BottomButton {
    frame: FrameId,
    id: u32,
    label: LabelText,
    size: Option<[Unit; 2]>,
}

/// One option: its frame, its id, its label, its icon's size, its skill
/// word (a [`SKILL_ICON_KIND`] option's skill) and its label's measured
/// height.
#[derive(Debug)]
struct DialogOption {
    frame: FrameId,
    id: u32,
    label: LabelText,
    icon: Option<Unit>,
    skill: Option<u32>,
    text_h: Option<Unit>,
    /// Made from a body anchor, not one of the server's options.
    from_anchor: bool,
}

/// The open dialog's frames.
#[derive(Debug)]
pub struct NpcDialog {
    /// The window.
    pub window: FrameId,
    /// The view the body and the options scroll in.
    view: FrameId,
    /// The body.
    body: FrameId,
    /// Each option.
    options: Vec<DialogOption>,
    /// The bottom buttons ([`BOTTOM_ICON`]), in arrival order.
    bottom: Vec<BottomButton>,
    /// The body's text.
    body_key: StringKey,
    /// The body's measured height, once its text has landed.
    body_h: Option<Unit>,
    /// The speaker's name and its key, when the speaker has one.
    name: Option<(FrameId, StringKey)>,
    /// The name's measured height, once its text has landed.
    name_h: Option<Unit>,
    /// The width the view gives its content: [`CONTENT_W`], or
    /// [`SCROLLED_W`] while it scrolls.
    inner_w: Unit,
    /// The body string's version whose anchors are the anchor options.
    anchors_at: Option<u32>,
}

impl NpcDialog {
    /// Opens the dialog with the coded `body`, centred (`forms` is kept for
    /// the call's shape: the `NPCInteract` row has no anchor, so it centres).
    pub fn open(tree: &mut Tree, forms: Option<&UiForms>, body: StringKey) -> Self {
        let _ = forms;
        let body_text = body;
        let root = tree.root();
        let spec = FrameSpec {
            rect: Rect::default(),
            control: Box::new(Window::new(
                LabelText::client(0),
                TextSource::None,
                WINDOW_STYLE,
                [0; 4],
            )),
            enabled: true,
            nonclient: None,
            window: None,
            modal: false,
        };
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("NpcDialog"));
        // Hidden until the body's string has landed
        // ([`Self::layout`]), so it never shows at the empty size.
        tree.set_visible(window, false);
        // The view the body and the options scroll in.
        let view = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        let body = tree.add(
            view,
            FrameSpec::new(
                Rect::default(),
                Box::new(
                    Label::new(
                        LabelText::Client(TextSlot::new(body)),
                        TextSource::None,
                        0,
                        0,
                        LayoutFlags(0),
                    )
                    .with_colour(BODY_COLOUR)
                    .without_anchors(),
                ),
            ),
        );
        tree.set_mouse_enabled(body, false);
        let out = Self {
            window,
            view,
            body,
            options: Vec::new(),
            bottom: Vec::new(),
            body_key: body_text,
            body_h: None,
            name: None,
            name_h: None,
            inner_w: CONTENT_W,
            anchors_at: None,
        };
        out.place(tree);
        out
    }

    /// The speaker's coded name: a text control (left, top, wrapping) in text
    /// style [`NAME_STYLE`], no colour set. `None` removes it.
    pub fn set_speaker(&mut self, tree: &mut Tree, name: Option<StringKey>) {
        match (self.name, name) {
            (Some((_, old)), Some(new)) if old == new => return,
            // Re-keyed in place: the old name holds until the new one lands
            // (the `strings` module doc's hold).
            (Some((id, _)), Some(new)) => {
                if let Some(l) = tree.control_mut::<Label>(id) {
                    l.set_key(new);
                }
                self.name = Some((id, new));
                self.place(tree);
                return;
            }
            (Some((id, _)), None) => {
                tree.remove(id);
                self.name = None;
                self.name_h = None;
            }
            (None, _) => {}
        }
        if let Some(key) = name {
            let id = tree.add(
                self.window,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(Label::new(
                        LabelText::Client(TextSlot::new(key)),
                        TextSource::None,
                        NAME_STYLE,
                        0,
                        LayoutFlags(0),
                    )),
                ),
            );
            tree.set_mouse_enabled(id, false);
            self.name = Some((id, key));
        }
        self.place(tree);
    }

    /// One option: icon type `icon`, coded `label`, option `id`, and the
    /// option's `skill` word, which only an icon-[`SKILL_ICON_KIND`] option
    /// shows ([`NpcDialog::skill_images`]).
    pub fn add_option(
        &mut self,
        tree: &mut Tree,
        icon: u32,
        label: StringKey,
        id: u32,
        skill: u32,
    ) {
        if icon == BOTTOM_ICON {
            let text = LabelText::Client(TextSlot::new(label));
            let button = Button::new(text.clone(), TextSource::None, ButtonSkin::Standard);
            let frame = tree.add(
                self.window,
                FrameSpec::new(Rect::default(), Box::new(button)),
            );
            self.bottom.push(BottomButton {
                frame,
                id,
                label: text,
                size: None,
            });
            self.place(tree);
            return;
        }
        let frame = tree.add(
            self.view,
            FrameSpec::new(
                Rect::default(),
                Box::new(DialogButton::new(
                    LabelText::Client(TextSlot::new(label)),
                    TextSource::None,
                    icon,
                )),
            ),
        );
        self.options.push(DialogOption {
            frame,
            id,
            label: LabelText::Client(TextSlot::new(label)),
            icon: dialog_icon_size(icon),
            skill: (icon == SKILL_ICON_KIND).then_some(skill),
            text_h: None,
            from_anchor: false,
        });
        self.place(tree);
    }

    /// When the body's text lands (or changes), every anchor option goes and
    /// each `<a=id>` of the body becomes one — a [`DialogButton`] of icon
    /// [`anchor_icon`], labelled with the anchor's text, its id the anchor's —
    /// before the server's options. The body draws without its anchors
    /// ([`Label::without_anchors`]).
    fn sync_anchors(&mut self, tree: &mut Tree, res: &mut Resources) {
        let StringState::Ready(text) = res.strings().get(self.body_key) else {
            return;
        };
        let version = res.strings().version(self.body_key);
        if self.anchors_at == Some(version) {
            return;
        }
        self.anchors_at = Some(version);
        self.options.retain(|o| {
            if o.from_anchor {
                tree.remove(o.frame);
            }
            !o.from_anchor
        });
        for (at, (id, label)) in anchor_options(&text).into_iter().enumerate() {
            let icon = anchor_icon(id);
            let frame = tree.add(
                self.view,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(DialogButton::new(label.clone(), TextSource::None, icon)),
                ),
            );
            self.options.insert(
                at,
                DialogOption {
                    frame,
                    id,
                    label,
                    icon: dialog_icon_size(icon),
                    skill: None,
                    text_h: None,
                    from_anchor: true,
                },
            );
        }
    }

    /// Whether any option shows a skill image.
    #[must_use]
    pub fn has_skill_options(&self) -> bool {
        self.options.iter().any(|o| o.skill.is_some())
    }

    /// The skill option under the pointer: its skill word and its frame,
    /// for the host's skill tip (as the skill capture's rows,
    /// `vendor::skill_capture::SkillCapture::hovered_skill`).
    #[must_use]
    pub fn hovered_skill(&self, tree: &Tree) -> Option<(u32, FrameId)> {
        let hovered = tree.hovered()?;
        let option = self.options.iter().find(|o| o.frame == hovered)?;
        Some((option.skill?, hovered))
    }

    /// The pointer over option `index`'s centre (the hover shot page);
    /// `false` without it.
    pub fn hover_option(&self, tree: &mut Tree, index: usize) -> bool {
        let Some(r) = self.options.get(index).and_then(|o| tree.abs_rect(o.frame)) else {
            return false;
        };
        let k = tree.scale().px_per_unit;
        let centre = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
        let _ = tree.input(super::GameInput::PointerMoved(centre));
        true
    }

    /// Each skill option's image from its skill word (`resolve`: the host's
    /// skill table).
    pub fn skill_images(&self, tree: &mut Tree, resolve: impl Fn(u32) -> DialogSkill) {
        for o in &self.options {
            if let Some(skill) = o.skill
                && let Some(b) = tree.control_mut::<DialogButton>(o.frame)
            {
                b.set_skill(resolve(skill));
            }
        }
    }

    /// Measures the body's and the options' wrapped texts (their native
    /// heights) and places the dialog for the current screen. Called each
    /// frame with the resources. Content past [`VIEW_MAX_H`] at
    /// [`CONTENT_W`] is measured again at [`SCROLLED_W`], beside the bar.
    pub fn layout(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.sync_anchors(tree, res);
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        for b in &mut self.bottom {
            if let Some(label) = label_size(res, &scale, &b.label, &[], Measure::line(u32::MAX)) {
                let [w, h] = super::widgets::button::native_size(label, BOTTOM_STYLE, 0.0);
                b.size = Some([w.max(BOTTOM_MIN_W), h]);
            }
        }
        let width = self.width(&scale);
        for inner in [width, width - BAR_WIDTH - CONTENT_GAP] {
            self.measure(res, &scale, inner);
            self.inner_w = inner;
            if self.content_height(line) <= VIEW_MAX_H + HIDE_SLACK {
                break;
            }
        }
        if let Some((_, key)) = self.name {
            let label = LabelText::Client(TextSlot::new(key));
            let h = label_size(
                res,
                &scale,
                &label,
                &[],
                Measure::wrapped(NAME_STYLE, width),
            )
            .map(|s| s[1])
            .filter(|&h| h > 0.0);
            if h.is_some() {
                self.name_h = h;
            }
        }
        self.place(tree);
        // Shown once the body's string and every
        // option's and bottom button's label are no longer pending, already
        // measured and placed. The client has its texts at once; Eden's string
        // service answers frames later.
        if !tree.visible(self.window) && self.texts_landed(res) {
            tree.set_visible(self.window, true);
        }
    }

    /// Whether the body's string and every label's are no longer pending
    /// (landed or failed).
    fn texts_landed(&self, res: &mut Resources) -> bool {
        let labels = self.options.iter().map(|o| &o.label);
        let labels = labels.chain(self.bottom.iter().map(|b| &b.label));
        let mut keys = vec![self.body_key];
        keys.extend(labels.filter_map(|l| match l {
            LabelText::Client(slot) => Some(slot.key()),
            LabelText::Authored(_) | LabelText::Piece(_) => None,
        }));
        keys.into_iter()
            .all(|key| !matches!(res.strings().get(key), StringState::Pending))
    }

    /// A bottom button's size: its measured one, or the least.
    fn bottom_size(b: &BottomButton, scale: &UiScale) -> [Unit; 2] {
        b.size
            .unwrap_or([BOTTOM_MIN_W, super::widgets::button::native_height(scale)])
    }

    /// The content's width: [`CONTENT_W`], or the bottom row's when that is
    /// wider.
    fn width(&self, scale: &UiScale) -> Unit {
        let row: Unit = self
            .bottom
            .iter()
            .map(|b| Self::bottom_size(b, scale)[0])
            .sum();
        CONTENT_W.max(row)
    }

    /// The body's and the labels' heights for a content `inner` wide: the
    /// body at the full width, each label at its text rect's width in an
    /// option `min(250, inner)` wide (the icon, a 4-unit trim, the text in the
    /// rest). A text that has not landed keeps its last height.
    fn measure(&mut self, res: &mut Resources, scale: &UiScale, inner: Unit) {
        let height = |res: &mut Resources, label: &LabelText, m: Measure| {
            label_size(res, scale, label, &[], m)
                .map(|s| s[1])
                .filter(|&h| h > 0.0)
        };
        // The body as it draws: without its anchors.
        let body = LabelText::Client(TextSlot::new(self.body_key));
        if let Some((now, _)) = body.resolve(res) {
            let rich = super::widgets::label::without_anchors(now.rich());
            let m = Measure::wrapped(0, inner);
            let h = text_size(res, scale, &rich, &now.slots(), m)[1];
            if h > 0.0 {
                self.body_h = Some(h);
            }
        }
        let ow = OPTION_MAX_W.min(inner);
        for o in &mut self.options {
            let (_, text) = dialog_button_layout(Rect::new(0.0, 0.0, ow, 0.0), o.icon);
            let m = Measure::wrapped(DIALOG_BUTTON_STYLE, text.w);
            if let Some(h) = height(res, &o.label, m) {
                o.text_h = Some(h);
            }
        }
    }

    /// Each option's height ([`option_height`]).
    fn option_heights(&self) -> Vec<Unit> {
        self.options
            .iter()
            .map(|o| option_height(o.text_h, o.icon))
            .collect()
    }

    /// The view's content height ([`stack`]) with a blank `line`.
    fn content_height(&self, line: Unit) -> Unit {
        let body_h = self.body_h.unwrap_or(line);
        stack(body_h, line, &self.option_heights()).1
    }

    /// Places the body and the options in the view and sizes and centres the
    /// window.
    fn place(&self, tree: &mut Tree) {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let scale = *tree.scale();
        let width = self.width(&scale);
        let line = super::screens::char_select::text_height(u32::MAX, tree.scale());
        // The name at the top at its native size, then a blank line of the
        // default text height, then the view (`min(350, rest)`).
        let head = self.name.map_or(0.0, |(id, _)| {
            let name_h = self.name_h.unwrap_or_else(|| {
                super::screens::char_select::text_height(NAME_STYLE, tree.scale())
            });
            tree.set_rect(id, Rect::new(left, top, width, name_h));
            name_h + line
        });
        let top = top + head;
        // In the view's content: the body, a blank line, the options.
        let inner = self.inner_w;
        let body_h = self.body_h.unwrap_or(line);
        tree.set_rect(self.body, Rect::new(0.0, 0.0, inner, body_h));
        let heights = self.option_heights();
        let (tops, content_h) = stack(body_h, line, &heights);
        let ow = OPTION_MAX_W.min(inner);
        let ox = (inner - ow) * 0.5;
        for ((o, y), h) in self.options.iter().zip(tops).zip(heights) {
            tree.set_rect(o.frame, Rect::new(ox, y, ow, h));
        }
        let view_h = content_h.min(VIEW_MAX_H);
        tree.set_rect(self.view, Rect::new(left, top, width, view_h));
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(content_h);
        }
        // The bottom buttons under the view, each at its size, from the right
        // edge leftwards with no gap, the row as tall as the tallest. Assumed:
        // in arrival order.
        let mut x = left + width;
        let mut row_h: Unit = 0.0;
        for b in &self.bottom {
            let [w, h] = Self::bottom_size(b, &scale);
            x -= w;
            tree.set_rect(b.frame, Rect::new(x, top + view_h, w, h));
            row_h = row_h.max(h);
        }
        // `top` carries the name's head.
        let (w, h) = (width + left + right, view_h + row_h + top + bottom);
        let screen = tree.rect(tree.root()).unwrap_or_default();
        tree.set_rect(
            self.window,
            Rect::new(
                ((screen.w - w) * 0.5).max(0.0).trunc(),
                ((screen.h - h) * 0.5).max(0.0).trunc(),
                w,
                h,
            ),
        );
    }

    /// A notify: the id of the option clicked, if it is one of this
    /// dialog's.
    pub fn notify(&self, n: Notify) -> Option<u32> {
        let Notify::Activated(id) = n else {
            return None;
        };
        let bottom = self.bottom.iter().map(|b| (b.frame, b.id));
        self.options
            .iter()
            .map(|o| (o.frame, o.id))
            .chain(bottom)
            .find_map(|(frame, option)| (frame == id).then_some(option))
    }

    /// Whether `n` is a click on a bottom button ([`BOTTOM_ICON`];
    /// [`Self::notify`] gives its id).
    #[must_use]
    pub fn from_bottom(&self, n: Notify) -> bool {
        let Notify::Activated(id) = n else {
            return false;
        };
        self.bottom.iter().any(|b| b.frame == id)
    }

    /// Whether `n` is this window's close box.
    #[must_use]
    pub fn closed(&self, n: Notify) -> bool {
        n == Notify::CloseClicked(self.window)
    }

    /// Whether `n` is a click on an option made from a body anchor
    /// ([`Self::notify`] gives its id).
    #[must_use]
    pub fn from_anchor(&self, n: Notify) -> bool {
        let Notify::Activated(id) = n else {
            return false;
        };
        self.options.iter().any(|o| o.frame == id && o.from_anchor)
    }

    /// The frame of the option with `id`, a probe.
    #[must_use]
    pub fn option_frame(&self, id: u32) -> Option<FrameId> {
        let bottom = self.bottom.iter().map(|b| (b.frame, b.id));
        self.options
            .iter()
            .map(|o| (o.frame, o.id))
            .chain(bottom)
            .find_map(|(frame, option)| (option == id).then_some(frame))
    }

    /// How many of the server's options the dialog has, bottom buttons
    /// included (the anchors' are not counted).
    pub fn option_count(&self) -> usize {
        let server = self.options.iter().filter(|o| !o.from_anchor).count();
        server.saturating_add(self.bottom.len())
    }

    /// The body frame.
    pub const fn body(&self) -> FrameId {
        self.body
    }

    /// Closes the dialog.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::unit_tree as tree;
    use crate::game::widgets::dialog_button::{DialogIcon, dialog_icon};

    /// An option icon type that has an icon (`SHOT_OPTIONS`' "Leave").
    const ICON: u32 = 0x0f;
    /// No skill word (`0xFFFFFFFF`, every non-skill option).
    const NO_SKILL: u32 = u32::MAX;

    /// An icon-`0x1b` option is as tall as a 32 icon, its label starts after
    /// the slot, and it shows the skill its word names; other options ignore
    /// the word.
    #[test]
    fn a_skill_option_shows_its_skill_image_beside_the_label() {
        let (mut tree, mut res) = (tree(), res());
        let mut d = NpcDialog::open(&mut tree, None, StringKey::Id(1));
        d.add_option(&mut tree, SKILL_ICON_KIND, StringKey::Id(2), 0, 2_420);
        d.add_option(&mut tree, ICON, StringKey::Id(3), 1, 2_420);
        d.layout(&mut tree, &mut res);
        assert!(d.has_skill_options());
        let image = DialogSkill {
            icon: Some(99),
            elite: false,
        };
        d.skill_images(&mut tree, |s| {
            if s == 2_420 {
                image
            } else {
                DialogSkill::default()
            }
        });
        let frames: Vec<FrameId> = d.options.iter().map(|o| o.frame).collect();
        let r = tree.rect(frames[0]).unwrap_or_default();
        assert_eq!(r.h, OPTION_H);
        let (icon, text) = dialog_button_layout(r, d.options[0].icon);
        assert_eq!(icon.map(|i| i.w), Some(DIALOG_ICON_SLOT));
        assert!(text.x >= r.x + DIALOG_ICON_SLOT, "{text:?}");
        let mut skill = |f| tree.control_mut::<DialogButton>(f).and_then(|b| b.skill());
        assert_eq!(skill(frames[0]), Some(image));
        assert_eq!(skill(frames[1]), None);
    }

    /// A skill option under the pointer names its skill word and frame (the
    /// host's skill tip); another option, or none, names nothing. Catches an
    /// option's word taken from a non-skill option, or the frame mixed up.
    #[test]
    fn a_hovered_skill_option_names_its_skill() {
        let (mut tree, mut res) = (tree(), res());
        let mut d = NpcDialog::open(&mut tree, None, StringKey::Id(1));
        d.add_option(&mut tree, SKILL_ICON_KIND, StringKey::Id(2), 0, 2_420);
        d.add_option(&mut tree, ICON, StringKey::Id(3), 1, 2_421);
        d.layout(&mut tree, &mut res);
        // Shown as once its texts land (the test's strings never do).
        tree.set_visible(d.window, true);
        assert_eq!(d.hovered_skill(&tree), None, "no pointer yet");
        let frames: Vec<FrameId> = d.options.iter().map(|o| o.frame).collect();
        let at = |tree: &mut Tree, f| {
            let r = tree.abs_rect(f).expect("an option");
            let px = tree.scale().px_per_unit;
            let _ = tree.input(crate::game::GameInput::PointerMoved([
                (r.x + r.w * 0.5) * px,
                (r.y + r.h * 0.5) * px,
            ]));
        };
        at(&mut tree, frames[0]);
        assert_eq!(d.hovered_skill(&tree), Some((2_420, frames[0])));
        at(&mut tree, frames[1]);
        assert_eq!(d.hovered_skill(&tree), None, "not a skill option");
    }

    fn res() -> Resources {
        crate::game::test_support::resources()
    }

    /// The client: the taller of the label and the icon (16 without
    /// one), plus the border: a wrapped label grows its option.
    #[test]
    fn an_option_is_as_tall_as_its_wrapped_label() {
        let large = Some(DIALOG_ICON_SLOT);
        assert_eq!(option_height(None, large), OPTION_H);
        assert_eq!(option_height(Some(16.0), large), OPTION_H);
        assert_eq!(option_height(Some(48.0), large), 48.0 + 2.0 * OPTION_BORDER);
        // A 16-unit icon's row: 24.
        assert_eq!(option_height(Some(12.0), Some(16.0)), 24.0);
        assert_eq!(option_height(None, None), TEXT_ONLY_H + 2.0 * OPTION_BORDER);
        assert_eq!(option_height(Some(32.0), None), 32.0 + 2.0 * OPTION_BORDER);
    }

    /// The client: the body, a blank line, the options 4 apart.
    #[test]
    fn options_stack_below_the_body_four_apart() {
        let (tops, h) = stack(30.0, 12.0, &[40.0, 56.0, 40.0]);
        assert_eq!(tops, vec![42.0, 86.0, 146.0]);
        assert_eq!(h, 186.0);
        assert_eq!(stack(30.0, 12.0, &[]), (Vec::new(), 42.0));
    }

    /// Few options: no bar, the content the full width, the view as tall
    /// as the content.
    #[test]
    fn a_short_dialog_does_not_scroll() {
        let (mut tree, mut res) = (tree(), res());
        let mut d = NpcDialog::open(&mut tree, None, StringKey::Id(1));
        for id in 0..3 {
            d.add_option(&mut tree, ICON, StringKey::Id(2), id, NO_SKILL);
        }
        d.layout(&mut tree, &mut res);
        assert_eq!(d.inner_w, CONTENT_W);
        let view = tree.rect(d.view).unwrap_or_default();
        assert!(view.h < VIEW_MAX_H, "{view:?}");
        assert!(
            tree.control_mut::<ScrollView>(d.view)
                .is_some_and(|v| !v.shows_bar(view.h))
        );
    }

    /// Content past the view's 350 shows the bar and is laid out beside it, the
    /// options still `min(250, w)` wide and centred; the window stops at the
    /// view.
    #[test]
    fn a_long_dialog_scrolls_in_its_view() {
        let (mut tree, mut res) = (tree(), res());
        let mut d = NpcDialog::open(&mut tree, None, StringKey::Id(1));
        for id in 0..12 {
            d.add_option(&mut tree, ICON, StringKey::Id(2), id, NO_SKILL);
        }
        d.layout(&mut tree, &mut res);
        assert_eq!(d.inner_w, SCROLLED_W);
        let view = tree.rect(d.view).unwrap_or_default();
        assert_eq!(view.h, VIEW_MAX_H);
        assert!(
            tree.control_mut::<ScrollView>(d.view)
                .is_some_and(|v| v.shows_bar(view.h))
        );
        let first = d.options.first().map(|o| o.frame);
        let r = first.and_then(|f| tree.rect(f)).unwrap_or_default();
        assert_eq!(r.w, OPTION_MAX_W.min(SCROLLED_W));
        assert_eq!(r.x, (SCROLLED_W - r.w) * 0.5);
        let window = tree.rect(d.window).unwrap_or_default();
        let [_, top, _, bottom] = client_border(WINDOW_STYLE);
        assert_eq!(window.h, VIEW_MAX_H + top + bottom);
    }

    /// Fails when the anchor without a number is 0.
    #[test]
    fn an_anchor_without_a_number_is_not_answer_0() {
        use eden_client::ui_art::{Template, rich_text};
        let units: &'static [u16] = Box::leak("<a>x</a><a=0>y</a>".encode_utf16().collect());
        let text = UiText::from_rich(rich_text(&Template::from_static(units)));
        let options = super::anchor_options(&text);
        let ids: Vec<u32> = options.iter().map(|&(id, _)| id).collect();
        assert_eq!(ids, [super::NO_ANCHOR_ID, 0]);
    }

    /// The parameter in an answer's own text is on its button, between the
    /// words around it. **Fails if** it is dropped from the label.
    #[test]
    fn an_answer_keeps_the_parameter_in_its_text() {
        use eden_client::ui_art::{RunContent, Template, rich_text};
        let units = |s: &str| -> &'static [u16] { Box::leak(s.encode_utf16().collect()) };
        let text = Template::from_static(units("Go?<p><a=5>Pay "))
            .with_slot(0)
            .then(units(" gold</a>"));
        let text = UiText::from_rich(rich_text(&text));
        let options = super::anchor_options(&text);
        let mut res = res();
        let (now, _) = options[0].1.resolve(&mut res).expect("never pending");
        let runs: Vec<Option<u8>> = now
            .rich()
            .runs
            .iter()
            .map(|r| match r.content {
                RunContent::Slot(n) => Some(n),
                RunContent::Text(_) => None,
            })
            .collect();
        assert_eq!((options[0].0, runs), (5, vec![None, Some(0), None]));
    }

    /// Lands `markup` (parsed as a text-table string is) as `key`'s text.
    fn land(res: &mut Resources, key: StringKey, markup: &str) {
        use eden_client::ui_art::{Template, rich_text};
        use eden_client::ui_strings::{Landed, UiText};
        let units: &'static [u16] = Box::leak(markup.encode_utf16().collect());
        let epoch = res.strings().epoch();
        res.strings().land(Landed {
            key,
            epoch,
            result: Ok(std::sync::Arc::new(UiText::from_rich(rich_text(
                &Template::from_static(units),
            )))),
        });
    }

    /// A left click at `frame`'s centre: whether the UI takes the pointer
    /// there, and what the press and release notify.
    fn click(tree: &mut Tree, frame: FrameId) -> (bool, Vec<Notify>) {
        use crate::game::GameInput;
        let r = tree
            .scale()
            .to_device(tree.abs_rect(frame).unwrap_or_default());
        let pos = [r.x + r.w * 0.5, r.y + r.h * 0.5];
        let taken = tree.wants_pointer(pos);
        let mut out = tree.input(GameInput::PointerMoved(pos));
        for pressed in [true, false] {
            out.extend(tree.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            }));
        }
        (taken, out)
    }

    /// An icon-`0xc` option is a bottom button, not an option row: under the
    /// view, at the right edge, at least 100 wide, the window taller by its
    /// height; its click yields its id.
    #[test]
    fn an_icon_0xc_option_is_a_bottom_button_whose_click_yields_its_id() {
        let (mut tree, mut res) = (tree(), res());
        let body = StringKey::Id(1);
        let mut d = NpcDialog::open(&mut tree, None, body);
        d.layout(&mut tree, &mut res);
        let plain = tree.rect(d.window).unwrap_or_default();
        d.add_option(&mut tree, BOTTOM_ICON, StringKey::Id(2), 0x85, NO_SKILL);
        d.layout(&mut tree, &mut res);
        land(&mut res, body, "Bring it back?");
        land(&mut res, StringKey::Id(2), "Okay");
        d.layout(&mut tree, &mut res);
        assert_eq!((d.options.len(), d.option_count()), (0, 1));
        let frame = d.option_frame(0x85).expect("the bottom button");
        assert!(tree.control_mut::<Button>(frame).is_some());
        let (b, view) = (
            tree.rect(frame).unwrap_or_default(),
            tree.rect(d.view).unwrap_or_default(),
        );
        assert!(b.w >= BOTTOM_MIN_W && b.h > 0.0, "{b:?}");
        assert_eq!((b.x + b.w, b.y), (view.x + view.w, view.y + view.h));
        let window = tree.rect(d.window).unwrap_or_default();
        assert_eq!(window.h, plain.h + b.h);
        let (taken, notifies) = click(&mut tree, frame);
        assert!(taken);
        let picked: Vec<(u32, bool)> = notifies
            .into_iter()
            .filter_map(|n| Some((d.notify(n)?, d.from_bottom(n))))
            .collect();
        assert_eq!(picked, [(0x85, true)]);
    }

    /// The window is not shown while its body's string is
    /// pending, and is shown by the layout that follows its landing.
    #[test]
    fn the_dialog_is_not_shown_until_its_body_has_landed() {
        let (mut tree, mut res) = (tree(), res());
        let body = StringKey::Id(1);
        let mut d = NpcDialog::open(&mut tree, None, body);
        d.add_option(&mut tree, ICON, StringKey::Id(2), 0x84, NO_SKILL);
        assert!(!tree.shown(d.window), "at open");
        d.layout(&mut tree, &mut res);
        assert!(!tree.shown(d.window), "the body pending");
        land(&mut res, body, "Bring it back?");
        d.layout(&mut tree, &mut res);
        assert!(!tree.shown(d.window), "the option's label pending");
        land(&mut res, StringKey::Id(2), "Sure.");
        d.layout(&mut tree, &mut res);
        assert!(tree.shown(d.window), "every text landed");
    }

    /// The body's `<a=id>` anchors are options, before the server's, each with
    /// its anchor's id and the icon of [`anchor_icon`]; a click on one is the
    /// UI's and yields that id; the body keeps the pointer from the world.
    #[test]
    fn a_body_anchor_is_an_option_whose_click_yields_its_id() {
        let (mut tree, mut res) = (tree(), res());
        let body = StringKey::Id(1);
        let mut d = NpcDialog::open(&mut tree, None, body);
        d.add_option(&mut tree, ICON, StringKey::Id(2), 0x84, NO_SKILL);
        d.layout(&mut tree, &mut res);
        land(
            &mut res,
            body,
            "Bring it back?<p><a=152>Sure.</a><p><a=128>No.</a>",
        );
        land(&mut res, StringKey::Id(2), "Later.");
        d.layout(&mut tree, &mut res);
        d.layout(&mut tree, &mut res);
        let ids: Vec<u32> = d.options.iter().map(|o| o.id).collect();
        assert_eq!(ids, [152, 0x80, 0x84], "the anchors' first, once");
        assert_eq!(d.option_count(), 1, "the server's options");
        let frames: Vec<FrameId> = d.options.iter().map(|o| o.frame).collect();
        let icons: Vec<Option<DialogIcon>> = frames
            .iter()
            .map(|&f| tree.control_mut::<DialogButton>(f).and_then(|b| b.icon()))
            .collect();
        assert_eq!(icons[0], dialog_icon(0x0b));
        assert_eq!(icons[1], dialog_icon(0x0f));
        for (frame, id, anchor) in [(frames[0], 152, true), (frames[2], 0x84, false)] {
            let (taken, notifies) = click(&mut tree, frame);
            assert!(taken, "the UI's click, not the world's");
            let picked: Vec<(u32, bool)> = notifies
                .into_iter()
                .filter_map(|n| Some((d.notify(n)?, d.from_anchor(n))))
                .collect();
            assert_eq!(picked, [(id, anchor)]);
        }
        let (taken, notifies) = click(&mut tree, d.body());
        assert!(
            taken && notifies.is_empty(),
            "the body: the UI's, no option"
        );
    }
}
