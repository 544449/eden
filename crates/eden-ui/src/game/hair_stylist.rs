//! The hair stylist ("makeover"), a floating dialog (`HairStyle`), opened by
//! `StoC InteractUi` kind 3. The window shows; the host (`eden-cli`'s hair
//! stylist host) keeps the choices, the credits and the one send.
//!
//! - [`HairStylistWindow::open`]: the preview doll, the labels (`84434`
//!   style, `84435` colour, `84436` face, `84437` skin colour, `84438` size),
//!   the extreme makeover (`84439`) and helm (`84440`) checks, Apply (`87740`),
//!   Cancel (`24`), Random (`34`), the credits (`87540` with both counts,
//!   `87739` without any), the cost line (`87541` / `87542`), the four pickers
//!   and the size slider.
//! - [`HairStylistWindow::layout`]: their placement by `[GmView-Hair]`, or
//!   `[GmView-HairMobile]` on the mobile interface.
//! - A strip: a scrolled row (horizontal bar at the bottom) of one option per
//!   choice, side by side at native size; scrolled to the selection.
//! - [`FaceTile`]: one option, a face doll over a background, `0xfff0d050`
//!   when selected, else `0xff100060`: the doll background's gradient and noise
//!   tinted (the posse roster's, `DollBackground`).
//! - The preview: the doll in a border box over a `0xff808080` doll background.
//! - [`HairView`]: what it shows (the ranges are
//!   `eden_client::armory::style`'s).
//! - [`HairNotify`]: what it reports.
//!
//! Divergences, recorded: the selected option's green frame is OURS; `Reset` is
//! not built.

use eden_client::ui_creation::AppearanceProperty;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::forms::plain::PlainForms;
use super::guild_window::parts::form_rect;
use super::inventory::posse::{DollBackground, SCROLL_TICK};
use super::screens::char_create::create_scene;
use super::skills_window::parts::BorderBox;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::viewport::{CARD_TEXELS, ViewportFrame};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar::BAR_WIDTH;
use super::widgets::scroll_view::ScrollView;
use super::widgets::slider::{self, Slider};
use super::widgets::window_frame::{Window, client_border};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit, ViewportId, skin,
};

/// The dialog's index among the floating dialogs.
pub const DIALOG_INDEX: u32 = 15;
/// The frame code.
pub const DIALOG_CODE: u32 = 0x22;
/// The window's style.
pub const WINDOW_STYLE: u32 = 0x141;
/// The window's title.
pub const TITLE: u32 = 84_433;
/// `[GmView-Dialog] HairStyle = 60,60,700,640,lt,700,640`.
pub const DEFAULT_RECT: Rect = Rect::new(60.0, 60.0, 700.0, 640.0);
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [700.0, 640.0];
/// The `Preview` doll's 3D scene (Eden's number).
pub const HAIR_DOLL: ViewportId = ViewportId(0x2500);
/// The most options a strip holds: the makeover's ranges reach 64 hair styles.
pub const MAX_OPTIONS: usize = 64;
/// The form, and the form on the mobile interface.
const FORM: &str = "GmView-Hair";
const FORM_MOBILE: &str = "GmView-HairMobile";
/// The stylist option's doll background, selected and not.
const GROUND_SELECTED: [u8; 4] = [0xf0, 0xd0, 0x50, 0xff];
const GROUND: [u8; 4] = [0x10, 0x00, 0x60, 0xff];
/// The selected option's frame (OURS) and its width.
const PICK_FRAME: [u8; 4] = [0x70, 0xe0, 0x60, 0xff];
const PICK_FRAME_W: Unit = 2.0;
/// The preview's doll background.
const PREVIEW_GROUND: [u8; 4] = [0x80, 0x80, 0x80, 0xff];
/// The size slider's stops (`-8..=7`).
const HEIGHT_STEPS: u32 = 16;
/// The height of stop 0.
const HEIGHT_MIN: i8 = -8;
/// The last stop's index, as the slider's span.
const HEIGHT_SPAN: f32 = 15.0;

/// The client's texts.
pub mod text {
    /// The four pickers' labels, in `AppearanceProperty::PICKERS` order
    /// (hair style, hair colour, face, skin colour).
    pub const PICK_LABELS: [u32; 4] = [84_434, 84_435, 84_436, 84_437];
    /// `ScaleLabel`.
    pub const SCALE: u32 = 84_438;
    /// `CheckboxGender`: the extreme makeover.
    pub const EXTREME: u32 = 84_439;
    /// `CheckboxHelm`.
    pub const HELM: u32 = 84_440;
    /// `Apply`.
    pub const APPLY: u32 = 87_740;
    /// `Cancel`.
    pub const CANCEL: u32 = 24;
    /// `Random`.
    pub const RANDOM: u32 = 34;
    /// The credits (`InfoText`): the makeover and the extreme makeover
    /// counts.
    pub const CREDITS: u32 = 87_540;
    /// The same with neither credit (both counts 0).
    pub const CREDITS_NONE: u32 = 87_739;
    /// The cost line: a credit will be used.
    pub const COST: u32 = 87_541;
    /// The cost line: the needed credit is missing.
    pub const NO_CREDIT: u32 = 87_542;
    /// The confirm box: one makeover credit.
    pub const CONFIRM: u32 = 87_543;
    /// The confirm box: one extreme makeover credit.
    pub const CONFIRM_EXTREME: u32 = 87_544;
    /// The box without a credit.
    pub const NO_CREDITS: u32 = 87_741;
}

/// The form rows of the four strips: label, picker.
const STRIP_ROWS: [(&str, &str); 4] = [
    ("StyleLabel", "HairStylePicker"),
    ("ColorLabel", "HairColorPicker"),
    ("FaceLabel", "FacePicker"),
    ("SkinColorLabel", "SkinColorPicker"),
];

/// Strip `strip`'s option `option`'s face scene index (each strip its own
/// block of [`MAX_OPTIONS`] creation scenes).
#[must_use]
pub const fn face_scene(strip: usize, option: usize) -> usize {
    strip.saturating_mul(MAX_OPTIONS).saturating_add(option)
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the dialog's two checks, the apply state and the credit state, each its own"
)]
pub struct HairView {
    /// The four picks: the option count and the selected option.
    pub picks: [(u8, Option<u8>); 4],
    /// `-8..=7`.
    pub height: i8,
    /// The extreme makeover check.
    pub extreme: bool,
    /// The helm check.
    pub helm: bool,
    /// The makeover and extreme makeover credits left.
    pub credits: [u32; 2],
    /// Something differs from the worn look: Apply enabled, the cost line shown.
    pub changed: bool,
    /// The needed credit is missing (the cost line's text).
    pub short: bool,
}

/// What the window reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HairNotify {
    /// A face picked.
    Pick {
        /// The strip (`AppearanceProperty::PICKERS` index).
        pick: usize,
        /// The option.
        index: u8,
    },
    /// The size slider.
    Height(i8),
    /// The extreme makeover check.
    Extreme(bool),
    /// The helm check.
    Helm(bool),
    /// `Random`.
    Random,
    /// `Apply`.
    Apply,
    /// `Cancel` or the close box.
    Close,
}

/// One stylist option: its ground and its face doll.
#[derive(Debug)]
pub struct FaceTile {
    scene: usize,
    selected: bool,
    /// The face doll drawn (off: the ground alone, an empty mercenary slot).
    face: bool,
    /// The doll's background: its colour eases, its noise drifts.
    background: DollBackground,
}

impl FaceTile {
    /// An option over creation scene `scene`, not selected (its ground at
    /// once).
    #[must_use]
    pub fn new(scene: usize) -> Self {
        let mut background = DollBackground::default();
        background.set(GROUND, true);
        Self {
            scene,
            selected: false,
            face: true,
            background,
        }
    }

    /// The pick's ground and frame on or off; the ground eases.
    pub fn set_selected(&mut self, on: bool) {
        if on != self.selected {
            self.selected = on;
            let ground = if on { GROUND_SELECTED } else { GROUND };
            self.background.set(ground, false);
        }
    }

    /// The face doll drawn or not (the ground alone).
    pub const fn set_face(&mut self, on: bool) {
        self.face = on;
    }
}

impl Control for FaceTile {
    fn kind(&self) -> &'static str {
        "hair_face"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        self.background.draw(r, view.scale, out, res);
        if let Some(id) = create_scene(self.scene).filter(|_| self.face) {
            let tex = res.scene_texture(id, CARD_TEXELS);
            out.push_scene_texture(
                id,
                tex,
                CARD_TEXELS,
                view.scale.to_device(r),
                [0.0, 0.0, 1.0, 1.0],
                [0xff; 4],
                Blend::Alpha,
            );
        }
        if self.selected {
            let w = PICK_FRAME_W;
            for edge in [
                Rect::new(r.x, r.y, r.w, w),
                Rect::new(r.x, r.y + r.h - w, r.w, w),
                Rect::new(r.x, r.y, w, r.h),
                Rect::new(r.x + r.w - w, r.y, w, r.h),
            ] {
                skin::solid(out, edge, view.scale, PICK_FRAME);
            }
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }

    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.background.advance(dt);
        None
    }

    fn next_tick(&self) -> Option<f32> {
        Some(background_tick(&self.background))
    }
}

/// When a doll background next steps: now while its colour eases, else at
/// the noise's scroll tick (the roster dolls' rate).
fn background_tick(background: &DollBackground) -> f32 {
    if background.easing() {
        0.0
    } else {
        SCROLL_TICK
    }
}

/// The preview's grey ground (the doll draws over it): the preview's doll
/// background, its noise drifting.
#[derive(Debug)]
pub(super) struct PreviewGround {
    background: DollBackground,
}

impl PreviewGround {
    /// The ground at its colour at once.
    pub(super) fn new() -> Self {
        let mut background = DollBackground::default();
        background.set(PREVIEW_GROUND, true);
        Self { background }
    }
}

impl Control for PreviewGround {
    fn kind(&self) -> &'static str {
        "hair_preview_ground"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.background.draw(view.rect, view.scale, out, res);
    }

    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.background.advance(dt);
        None
    }

    fn next_tick(&self) -> Option<f32> {
        Some(background_tick(&self.background))
    }
}

/// One strip: its label, its view and its options.
#[derive(Debug)]
pub struct Strip {
    label: FrameId,
    /// The view (the horizontal bar at the bottom).
    pub view: FrameId,
    /// Option `i`'s frame.
    pub tiles: Vec<FrameId>,
}

/// The open window.
#[derive(Debug)]
pub struct HairStylistWindow {
    /// The window.
    pub window: FrameId,
    preview_ground: FrameId,
    preview_box: FrameId,
    /// `Preview`.
    pub preview: FrameId,
    /// The four strips, in `AppearanceProperty::PICKERS` order.
    pub strips: [Strip; 4],
    /// `SizeSlider`.
    pub slider: FrameId,
    scale_label: FrameId,
    /// `CheckboxGender`.
    pub extreme: FrameId,
    /// `CheckboxHelm`.
    pub helm: FrameId,
    /// `Apply`.
    pub apply: FrameId,
    /// `Cancel` (hidden on the mobile interface: the mobile form has none).
    pub cancel: FrameId,
    /// `Random`.
    pub random: FrameId,
    info: FrameId,
    cost: FrameId,
    view: HairView,
    forms: Option<UiForms>,
}

pub(super) fn add(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(parent, FrameSpec::new(Rect::default(), control))
}

pub(super) fn label(tree: &mut Tree, parent: FrameId, key: StringKey) -> FrameId {
    let id = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(key)),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(0),
        )),
    );
    tree.set_mouse_enabled(id, false);
    id
}

pub(super) fn button(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    add(
        tree,
        parent,
        Box::new(Button::new(
            LabelText::client(id),
            TextSource::Authored(id),
            ButtonSkin::Standard,
        )),
    )
}

fn check(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    add(
        tree,
        parent,
        Box::new(CheckBox::new(
            LabelText::client(id),
            TextSource::Authored(id),
            false,
        )),
    )
}

/// Whether a dialog with a mobile form lays out by it: on the mobile
/// interface, or (OURS) when the screen is smaller than the dialog row's
/// least size `min`, where the desktop form's parts would lie past the
/// window.
pub(super) fn compact(tree: &Tree, min: [Unit; 2]) -> bool {
    let screen = tree.scale().screen;
    tree.is_mobile() || min[0] > screen[0] || min[1] > screen[1]
}

/// Opens such a dialog's window at its dialog row's place `default` (at the
/// mobile form's client size `mobile`, OURS as the tabard's).
pub(super) fn open_dialog(
    tree: &mut Tree,
    (default, min): (Rect, [Unit; 2]),
    mobile: Option<[Unit; 2]>,
    (style, title): (u32, u32),
    (code, name): (u32, &'static str),
) -> FrameId {
    let screen = tree.scale().screen;
    let [left, top, right, bottom] = client_border(style);
    let (default, min) = match mobile {
        Some([w, h]) => {
            let s = [w + left + right, h + top + bottom];
            (Rect::new(default.x, default.y, s[0], s[1]), s)
        }
        None => (default, min),
    };
    let size = [
        default.w.min(screen[0]).max(min[0].min(screen[0])),
        default.h.min(screen[1]).max(min[1].min(screen[1])),
    ];
    let rect = super::layout::dialog_default(
        default,
        super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
        super::layout::DIALOG_DESIGN,
        screen,
        size,
    );
    // OURS: the row's place moved in so the window stays on the screen
    // (its size is already the screen's at most).
    let rect = Rect::new(
        rect.x.min(screen[0] - rect.w).max(0.0),
        rect.y.min(screen[1] - rect.h).max(0.0),
        rect.w,
        rect.h,
    );
    let mut spec = FrameSpec::new(
        rect,
        Box::new(Window::new(
            LabelText::client(title),
            TextSource::Authored(title),
            style,
            [0; 4],
        )),
    );
    spec.nonclient = Some(super::window_styles::dialog(code).nonclient_min(top, min));
    let root = tree.root();
    let window = tree.add(root, spec);
    tree.set_identity(window, Some(code), Some(name));
    window
}

/// Eden's own layout, for a run without the game's archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[GmView-Hair] 680 600
18 Preview:320 StyleLabel
90 Preview:320 HairStylePicker
18 Preview:320 ColorLabel
90 Preview:320 HairColorPicker
18 Preview:320 FaceLabel
90 Preview:320 FacePicker
18 InfoText:320 SkinColorLabel
90 InfoText:320 SkinColorPicker
18 CostText:320 ScaleLabel
32 CostText:320 SizeSlider
*
28 CheckboxHelm:155 CheckboxGender:155 . Random:105 Apply:105 Cancel:105
[GmView-HairMobile] 680 350
40 Preview:240 StyleLabel:110 HairStylePicker
40 Preview:240 ColorLabel:110 HairColorPicker
40 Preview:240 FaceLabel:110 FacePicker
40 Preview:240 SkinColorLabel:110 SkinColorPicker
32 Preview:240 ScaleLabel:110 SizeSlider
* Preview:240
36 Preview:240 InfoText CheckboxHelm:150
36 Preview:240 CostText CheckboxGender:150
28 Preview:240 . Random:110 Apply:110",
);

/// `r` cut to `body` (OURS): a form's part that its own form or the
/// window's shrink puts past the client area ends at its edge.
pub(super) fn clip_in(r: Rect, body: Rect) -> Rect {
    let x = r.x.max(body.x);
    let y = r.y.max(body.y);
    let right = (r.x + r.w).min(body.x + body.w);
    let bottom = (r.y + r.h).min(body.y + body.h);
    Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
}

/// A part of a fixed height (a button, the slider) moved up into `body`
/// and cut to its width (OURS, as [`clip_in`]).
pub(super) fn lift_in(r: Rect, body: Rect) -> Rect {
    let y = r.y.min(body.y + body.h - r.h).max(body.y);
    let right = (r.x + r.w).min(body.x + body.w);
    Rect::new(r.x, y, (right - r.x).max(0.0), r.h)
}

/// The window's frame size by `form`: the dialog row's, or the mobile form's
/// plus the border.
fn wanted(forms: &UiForms, form: &'static str) -> [Unit; 2] {
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    match forms.form(form).filter(|_| form == FORM_MOBILE) {
        Some(f) => {
            let [w, h] = f.def_size.map(Unit::from);
            [w + left + right, h + top + bottom]
        }
        None => [DEFAULT_RECT.w, DEFAULT_RECT.h],
    }
}

/// The slider's position (0..=1) for `height`.
fn height_t(height: i8) -> f32 {
    f32::from(height.saturating_sub(HEIGHT_MIN)) / HEIGHT_SPAN
}

/// The height at slider position `t`.
fn height_at(t: f32) -> i8 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "0..=15 after the clamp and the round"
    )]
    let step = (t.clamp(0.0, 1.0) * HEIGHT_SPAN).round() as i8;
    HEIGHT_MIN.saturating_add(step)
}

impl HairStylistWindow {
    /// Opens the window at its dialog row's place (on the mobile interface
    /// at the mobile form's size, OURS as the tabard's) showing `view`.
    pub fn open(tree: &mut Tree, forms_given: Option<&UiForms>, view: &HairView) -> Self {
        let mobile = compact(tree, MIN_SIZE);
        let window = open_dialog(
            tree,
            (DEFAULT_RECT, MIN_SIZE),
            PLAIN
                .or(forms_given, FORM)
                .form(FORM_MOBILE)
                .filter(|_| mobile)
                .map(|form| form.def_size.map(Unit::from)),
            (WINDOW_STYLE, TITLE),
            (DIALOG_CODE, "HairStyle"),
        );
        let preview_ground = add(tree, window, Box::new(PreviewGround::new()));
        tree.set_mouse_enabled(preview_ground, false);
        let preview = add(tree, window, Box::new(ViewportFrame::new(HAIR_DOLL, true)));
        let preview_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(preview_box, false);
        let strips = std::array::from_fn(|s| {
            let text = text::PICK_LABELS.get(s).copied().unwrap_or_default();
            let label = label(tree, window, StringKey::Id(text));
            let view = add(tree, window, Box::new(ScrollView::horizontal(0.0)));
            let tiles = (0..MAX_OPTIONS)
                .map(|i| add(tree, view, Box::new(FaceTile::new(face_scene(s, i)))))
                .collect();
            Strip { label, view, tiles }
        });
        let scale_label = label(tree, window, StringKey::Id(text::SCALE));
        let slider = add(tree, window, Box::new(Slider::new(height_t(view.height))));
        if let Some(s) = tree.control_mut::<Slider>(slider) {
            s.set_steps(HEIGHT_STEPS);
        }
        let extreme = check(tree, window, text::EXTREME);
        let helm = check(tree, window, text::HELM);
        let random = button(tree, window, text::RANDOM);
        let apply = button(tree, window, text::APPLY);
        let cancel = button(tree, window, text::CANCEL);
        let info = label(tree, window, StringKey::Id(text::CREDITS));
        let cost = label(tree, window, StringKey::Id(text::COST));
        let mut out = Self {
            window,
            preview_ground,
            preview_box,
            preview,
            strips,
            slider,
            scale_label,
            extreme,
            helm,
            apply,
            cancel,
            random,
            info,
            cost,
            view: HairView::default(),
            forms: forms_given.filter(|f| f.form(FORM).is_some()).cloned(),
        };
        out.update(tree, view);
        out.layout(tree);
        out.scroll_to_picks(tree);
        tree.raise_top_level(window);
        out
    }

    /// Projects `view`.
    pub fn update(&mut self, tree: &mut Tree, view: &HairView) {
        for (strip, &(count, selected)) in self.strips.iter().zip(&view.picks) {
            for (i, &id) in strip.tiles.iter().enumerate() {
                tree.set_visible(id, i < usize::from(count));
                if let Some(t) = tree.control_mut::<FaceTile>(id) {
                    t.set_selected(selected.is_some_and(|s| usize::from(s) == i));
                }
            }
        }
        if let Some(s) = tree.control_mut::<Slider>(self.slider) {
            s.set_value(height_t(view.height));
        }
        for (id, on) in [(self.extreme, view.extreme), (self.helm, view.helm)] {
            if let Some(c) = tree.control_mut::<CheckBox>(id) {
                c.set_checked(on);
            }
        }
        // The credits line: `87540` with both counts while either is left, else
        // `87739`.
        let base = if view.credits == [0, 0] {
            text::CREDITS_NONE
        } else {
            text::CREDITS
        };
        if let (Some(l), Some(key)) = (
            tree.control_mut::<Label>(self.info),
            StringKey::numbered(base, &view.credits),
        ) {
            l.set_key(key);
        }
        if let Some(l) = tree.control_mut::<Label>(self.cost) {
            l.set_key(StringKey::Id(if view.short {
                text::NO_CREDIT
            } else {
                text::COST
            }));
        }
        tree.set_visible(self.cost, view.changed);
        tree.set_enabled(self.apply, view.changed);
        let counts = view.picks.map(|(c, _)| c) != self.view.picks.map(|(c, _)| c);
        self.view = view.clone();
        if counts {
            self.layout(tree);
        }
    }

    /// The children placement by `[GmView-Hair]` (`[GmView-HairMobile]` on
    /// the mobile interface); each strip's options side by side, square, as
    /// high as the strip less its bar.
    pub fn layout(&self, tree: &mut Tree) {
        let forms = PLAIN.or(self.forms.as_ref(), FORM);
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let mobile = compact(tree, MIN_SIZE);
        let form = if mobile && forms.form(FORM_MOBILE).is_some() {
            FORM_MOBILE
        } else {
            FORM
        };
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let body = Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        );
        let root = tree.scale().screen;
        // OURS: a window the screen held smaller than its form places the
        // form's parts shrunk by the same share (the client's form keeps its
        // size), so none lies past the window.
        let want = wanted(forms, form);
        let k = (frame.w / want[0]).min(frame.h / want[1]).clamp(0.0, 1.0);
        let size = [
            (want[0] - left - right).max(0.0),
            (want[1] - top - bottom).max(0.0),
        ];
        let at = |r: Rect| {
            clip_in(
                Rect::new(body.x + r.x * k, body.y + r.y * k, r.w * k, r.h * k),
                body,
            )
        };
        let native = slider::slider_native(0, HEIGHT_STEPS - 1);
        let rect_of = |ctl: &'static str, native: [Unit; 2]| {
            form_rect(forms, form, ctl, size, native, root).map(at)
        };
        let button_h = super::widgets::button::native_height(tree.scale());
        for (ctl, id) in [
            ("Preview", self.preview_ground),
            ("Preview", self.preview),
            ("Preview", self.preview_box),
            ("InfoText", self.info),
            ("CostText", self.cost),
            ("ScaleLabel", self.scale_label),
        ] {
            if let Some(r) = rect_of(ctl, [0.0; 2]) {
                tree.set_rect(id, r);
            }
        }
        // The checks keep their width, moved left into the body (OURS): cut,
        // their labels would wrap past them.
        for (ctl, id) in [
            ("CheckboxGender", self.extreme),
            ("CheckboxHelm", self.helm),
        ] {
            if let Some(r) = form_rect(forms, form, ctl, size, [0.0; 2], root) {
                let r = Rect::new(body.x + r.x * k, body.y + r.y * k, r.w * k, r.h * k);
                let x = r.x.min(body.x + body.w - r.w).max(body.x);
                tree.set_rect(id, clip_in(Rect::new(x, r.y, r.w, r.h), body));
            }
        }
        if let Some(r) = rect_of("SizeSlider", native) {
            let r = lift_in(Rect::new(r.x, r.y, r.w, native[1]), body);
            tree.set_rect(self.slider, r);
        }
        for (ctl, id) in [
            ("Random", self.random),
            ("Apply", self.apply),
            ("Cancel", self.cancel),
        ] {
            let r = rect_of(ctl, [0.0; 2]);
            tree.set_visible(id, r.is_some());
            if let Some(r) = r {
                tree.set_rect(id, lift_in(Rect::new(r.x, r.y, r.w, button_h), body));
            }
        }
        for ((strip, (label, picker)), &(count, _)) in
            self.strips.iter().zip(STRIP_ROWS).zip(&self.view.picks)
        {
            if let Some(r) = rect_of(label, [0.0; 2]) {
                tree.set_rect(strip.label, r);
            }
            let Some(r) = rect_of(picker, [0.0; 2]) else {
                continue;
            };
            tree.set_rect(strip.view, r);
            let tile = (r.h - BAR_WIDTH).max(0.0);
            for (i, &id) in strip.tiles.iter().enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "at most 64 options")]
                let x = i as Unit * tile;
                tree.set_rect(id, Rect::new(x, 0.0, tile, tile));
            }
            if let Some(v) = tree.control_mut::<ScrollView>(strip.view) {
                v.set_content_width(f32::from(count) * tile);
                v.fit(Rect::new(0.0, 0.0, r.w, r.h));
            }
        }
    }

    /// Scrolls each strip so its pick is in view (the open, Random).
    pub fn scroll_to_picks(&self, tree: &mut Tree) {
        for (strip, &(_, selected)) in self.strips.iter().zip(&self.view.picks) {
            let (Some(r), Some(sel)) = (tree.rect(strip.view), selected) else {
                continue;
            };
            let side = (r.h - BAR_WIDTH).max(0.0);
            let x = f32::from(sel) * side - (r.w - side) * 0.5;
            if let Some(v) = tree.control_mut::<ScrollView>(strip.view) {
                v.fit(Rect::new(0.0, 0.0, r.w, r.h));
                #[allow(clippy::cast_possible_truncation, reason = "a pixel offset")]
                v.set_pos(x.max(0.0).round() as i32);
            }
        }
    }

    /// `n` as the window's; `None` when not its.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> Option<HairNotify> {
        Some(match n {
            Notify::Activated(id) if id == self.apply => HairNotify::Apply,
            Notify::Activated(id) if id == self.random => HairNotify::Random,
            Notify::Activated(id) if id == self.cancel => HairNotify::Close,
            Notify::Activated(id) if id == self.slider => {
                let t = tree.control_mut::<Slider>(id).map_or(0.0, |s| s.value());
                HairNotify::Height(height_at(t))
            }
            Notify::CloseClicked(id) if id == self.window => HairNotify::Close,
            Notify::CheckedOn(id) if id == self.extreme => HairNotify::Extreme(true),
            Notify::CheckedOff(id) if id == self.extreme => HairNotify::Extreme(false),
            Notify::CheckedOn(id) if id == self.helm => HairNotify::Helm(true),
            Notify::CheckedOff(id) if id == self.helm => HairNotify::Helm(false),
            Notify::Activated(id) => {
                let (pick, index) =
                    self.strips.iter().enumerate().find_map(|(s, strip)| {
                        Some((s, strip.tiles.iter().position(|&t| t == id)?))
                    })?;
                HairNotify::Pick {
                    pick,
                    index: u8::try_from(index).ok()?,
                }
            }
            _ => return None,
        })
    }

    /// Every strip's option count (the face dolls to make).
    #[must_use]
    pub fn counts(&self) -> [u8; 4] {
        self.view.picks.map(|(c, _)| c)
    }

    /// The properties in strip order.
    #[must_use]
    pub const fn properties() -> [AppearanceProperty; 4] {
        AppearanceProperty::PICKERS
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
