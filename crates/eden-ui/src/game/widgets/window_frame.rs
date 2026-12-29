//! The dialog window's chrome and its title buttons.
//!
//! There is no separate title gradient: the title strip is 134731's own pixels.
//!
//! ```text
//! skin  = frame rect grown 3 left and right, 5 below, 12 above
//! caption:  title strip 134731 (128×32 nine-slice) over the skin's top titleH (32; 48 with 0x200)
//!           body by style (128×128 nine-slice) over the rest; both on layer 1
//! no caption: 134710 over the whole skin (translucent white with 0x80)
//! title text: 16 in from each side, the frame's top 20 units (38 with 0x200),
//!             centred vertically, one line, style 1 (8 with 0x200), soft shadow, 0xffdcdcdc,
//!             layer 3
//! title buttons: image list 134733, 16×16 cells in 128×16, layer 2
//! ```
//!
//! Eden stores rects top-down, so "12 above" is `y − 12` here; formulas given
//! as y-up `{left, bottom, right, top}` say so.

use eden_client::ui_strings::StringKey;

use crate::game::skin::{self, ImageCell};
use crate::game::strings::TextSlot;
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use crate::game::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use crate::game::window_styles::WindowKind;
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, STYLE_MODAL, TextSource, Tree, Unit,
};

/// Captionless window skin.
pub const CAPTIONLESS: u32 = 134_710;
/// The title strip (not the body).
pub const TITLE_STRIP: u32 = 134_731;
/// Title-button image list: 7 cells of 16×16 in a 128×16 sheet.
pub const TITLE_BUTTONS: u32 = 134_733;
/// The same list for the large title bar: 7 cells of 28×28 in a 256×32 sheet.
pub const TITLE_BUTTONS_LARGE: u32 = 388_480;
/// Body with no `0x18` style bit.
pub const BODY_DEFAULT: u32 = 134_712;
/// Body when the window has a fill colour.
pub const BODY_COLOURED: u32 = 158_484;
/// Body with `0x08` and not `0x10` (the demo's).
pub const BODY_08: u32 = 293_020;
/// Body with `0x10` and not `0x08`.
pub const BODY_10: u32 = 293_021;
/// Body with both.
pub const BODY_18: u32 = 134_711;

/// Window style bits of a dialog.
pub mod style {
    /// The close box ([`close_box`](super::close_box)); the title text leaves room for it
    /// (`frame.right − 16` less the button area).
    pub const BUTTON_AREA: u32 = 0x1;
    /// Selects a body variant, and implies [`CAPTION`].
    pub const BODY_08: u32 = 0x08;
    /// Selects a body variant, and implies [`CAPTION`].
    pub const BODY_10: u32 = 0x10;
    /// Has a caption: title strip and title text.
    pub const CAPTION: u32 = 0x40;
    /// Captionless: the skin is tinted translucent white (`0x50ffffff`).
    pub const TRANSLUCENT: u32 = 0x80;
    /// A 48-unit title strip, a 38-unit text band, and title style Header2.
    pub const TITLE_LARGE: u32 = 0x200;
    /// The pin button ([`pin_box`](super::pin_box)), drawn
    /// with this bit. Opening a dialog clears it unless
    /// the `DialogPinning` preference is set.
    pub const PIN: u32 = 0x100;

    /// The style bits for a window resizable in `[width, height]`: `0x08` for
    /// width and `0x10` for height, the bits the dialog's resize grips follow.
    /// The same bits pick
    /// the body ([`Chrome::new`](super::Chrome::new)): both
    /// → 134711, width → 293020 (↔ grip), height → 293021 (↕), none
    /// → 134712. Pass the same `axes` to the tree's `Nonclient::resizable` so
    pub const fn resizable(axes: [bool; 2]) -> u32 {
        let [w, h] = axes;
        (if w { BODY_08 } else { 0 }) | (if h { BODY_10 } else { 0 })
    }
}

/// The window's client
/// border, the inset between its frame and the rect its children are laid
/// out in. Returned
/// top-down `[left, top, right, bottom]`, frame units, for
/// `Tree::set_content_inset`. The alternate title-button
/// art preference is taken as off: Eden has no prefs yet ([`client_border_with`]).
///
/// Style `0` (the captionless login window) gives `[14, 10, 14, 16]`; a
/// caption adds 20 to the top (38 with [`style::TITLE_LARGE`]).
pub const fn client_border(style_bits: u32) -> [f32; 4] {
    client_border_with(style_bits, false)
}

/// [`client_border`] with that preference (`pref_0x71`) given. The arithmetic, y-up
/// `{l, b, r, t}`:
/// - style `0x18` implies the caption `0x40`; with the pref, a caption
///   gains `0x200` (unless `0x400`) and every window loses `0x100`;
/// - base `{9, 10, 9, 3}`, plus `{5, 6, 5, 7}` unless `0x20`;
/// - with a caption, top += 20, or 38 with `0x200`;
/// - without one, the top becomes 16 with `0x1` (24 with `0x200`), else 16
///   with `0x100`, else stays.
pub const fn client_border_with(style_bits: u32, pref_0x71: bool) -> [f32; 4] {
    let mut bits = style_bits;
    if bits & (style::BODY_08 | style::BODY_10) != 0 {
        bits |= style::CAPTION;
    }
    if pref_0x71 {
        if style_bits & style::CAPTION != 0 && bits & 0x400 == 0 {
            bits |= style::TITLE_LARGE;
        }
        bits &= !0x100;
    }
    let large = bits & style::TITLE_LARGE != 0;
    let (mut side, mut bottom, mut top) = (9.0, 10.0, 3.0);
    if bits & 0x20 == 0 {
        side += 5.0;
        bottom += 6.0;
        top += 7.0;
    }
    if bits & style::CAPTION != 0 {
        top += if large { 38.0 } else { 20.0 };
    } else if bits & style::BUTTON_AREA != 0 {
        top = if large { 24.0 } else { 16.0 };
    } else if bits & 0x100 != 0 {
        top = 16.0;
    }
    [side, top, side, bottom]
}

/// How far a captioned window's body art starts
/// below its frame top: the title strip is 32 high from the skin's top, 12
/// above the frame ([`Chrome::new`]), so the body begins 20 below it. The
/// band a window without its title bar leaves undrawn
/// ([`Tree::set_titleless`](crate::game::Tree::set_titleless)).
pub const CAPTION_STRIP: f32 = 20.0;

/// Title text colour, explicit rather than the style's (`0xffdcdcdc`).
pub const TITLE_COLOUR: [u8; 4] = [0xdc, 0xdc, 0xdc, 0xff];

/// How far the title text's right edge stays from the frame's right edge
/// with [`style::BUTTON_AREA`]: room for the close box and the pin
/// (8 more with `0x200`). Without the bit the text keeps its
/// 16-unit margin.
pub const BUTTON_AREA_WIDTH: f32 = 46.0;

/// The title with a hotkey is
/// `"%s  [%s]"`: the title, two spaces, the key in
/// brackets. Drawn only without [`style::TITLE_LARGE`] and with no gamepad.
pub const HOTKEY_OPEN: &str = "  [";
/// See [`HOTKEY_OPEN`].
pub const HOTKEY_CLOSE: &str = "]";

/// Everything placed for one window, in top-down frame units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chrome {
    /// The frame rect grown `{3, 12, 3, 5}` (left, top, right, bottom).
    pub skin: Rect,
    /// The title strip (134731), when the window has a caption.
    pub strip: Option<Rect>,
    /// The body nine-slice and its art.
    pub body: (Rect, u32),
    /// The body tint: translucent white for a captionless `0x80` window.
    pub body_colour: [u8; 4],
    /// The solid fill under the body (layer 0), when the colour has alpha.
    pub fill: Option<Rect>,
    /// The title text rect, style and flags, when the window has a caption.
    pub title: Option<(Rect, u32)>,
}

impl Chrome {
    /// The layout for a frame rect, style word and fill
    /// colour (alpha 0 = none).
    pub fn new(frame: Rect, style_bits: u32, fill_colour: [u8; 4]) -> Self {
        let mut s = style_bits;
        if s & (style::BODY_08 | style::BODY_10) != 0 {
            s |= style::CAPTION;
        }
        let skin = Rect {
            x: frame.x - 3.0,
            y: frame.y - 12.0,
            w: frame.w + 6.0,
            h: frame.h + 17.0,
        };
        if s & style::CAPTION == 0 {
            let tint = if s & style::TRANSLUCENT != 0 {
                [0xff, 0xff, 0xff, 0x50]
            } else {
                [0xff; 4]
            };
            return Self {
                skin,
                strip: None,
                body: (skin, CAPTIONLESS),
                body_colour: tint,
                fill: None,
                title: None,
            };
        }
        let large = s & style::TITLE_LARGE != 0;
        let title_h = if large { 48.0 } else { 32.0 };
        let strip = Rect { h: title_h, ..skin };
        let body_rect = Rect {
            x: skin.x,
            y: skin.y + title_h,
            w: skin.w,
            h: skin.h - title_h,
        };
        let coloured = fill_colour[3] != 0;
        let art = if s & (style::BODY_08 | style::BODY_10) == 0 {
            BODY_DEFAULT
        } else if coloured {
            BODY_COLOURED
        } else if s & style::BODY_10 == 0 {
            BODY_08
        } else if s & style::BODY_08 == 0 {
            BODY_10
        } else {
            BODY_18
        };
        // The fill is the body rect less 10 at each side and 14 at the top.
        let fill = coloured.then_some(Rect {
            x: body_rect.x + 10.0,
            y: body_rect.y,
            w: body_rect.w - 20.0,
            h: body_rect.h - 14.0,
        });
        let band = if large { 38.0 } else { 20.0 };
        let right_cut = if s & style::BUTTON_AREA != 0 {
            BUTTON_AREA_WIDTH + if large { 8.0 } else { 0.0 }
        } else {
            16.0
        };
        let title = Rect {
            x: frame.x + 16.0,
            y: frame.y,
            w: frame.w - 16.0 - right_cut,
            h: band,
        };
        Self {
            skin,
            strip: Some(strip),
            body: (body_rect, art),
            body_colour: [0xff; 4],
            fill,
            title: Some((title, if large { 8 } else { 1 })),
        }
    }
}

/// The dialog window: its own chrome, the close box included.
/// Children (controls) are separate frames drawn over it.
#[derive(Debug)]
pub struct Window {
    title: LabelText,
    source: TextSource,
    style: u32,
    fill: [u8; 4],
    close: ClosePress,
    /// The bound key's name, drawn after the title.
    hotkey: Option<LabelText>,
    /// A press on the pin.
    pin: ClosePress,
    /// The window is pinned (the pin's cells 5 / 6).
    pinned: bool,
    /// (**OURS**, a GWToolbox mode): no chrome drawn and no
    /// close or pin box (GWToolbox's "Widget": its window without title bar
    /// or background); the children draw as before.
    bare: bool,
    /// Built with a close box
    /// ([`style::BUTTON_AREA`]), so [`Self::set_close_shown`] may show it
    /// (GWToolbox's `has_closebutton`).
    closable: bool,
    /// The grip art's style bits it was built with ([`Self::set_grip_art`]).
    grip_bits: u32,
    /// GWToolbox's title-bar cog and camera ([`Self::set_tools`]).
    tools: TitleTools,
    /// A press on one of them.
    tool_press: Option<(TitleTool, ClosePress)>,
    /// A click on one of them, until [`Self::take_tool_click`].
    tool_clicked: Option<TitleTool>,
    /// The cog's and the camera's tips ([`Self::set_tool_tips`]).
    tool_tips: [Option<StringKey>; 2],
    /// The frame's kind name ([`Self::named`]).
    kind: &'static str,
}

/// A title-bar button of a toolbox window (GWToolbox's
/// `ToolboxSettings::DrawSettingsCogButtons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleTool {
    /// The cog: opens the window's settings.
    Cog,
    /// The camera: saves an image of the window.
    Camera,
}

/// Which [`TitleTool`]s a window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TitleTools {
    /// The cog.
    pub cog: bool,
    /// The camera.
    pub camera: bool,
}

/// A title tool's side, units (the close box's drawn cell).
const TOOL_SIDE: Unit = 16.0;

/// The shown title tools' boxes, frame-local and top-down, right to left
/// (the cog first, as GWToolbox draws them): beside the close box (or the
/// pin) when it shows, else in the close box's place. None without a
/// caption.
#[must_use]
pub fn tool_boxes(style_bits: u32, frame_w: Unit, tools: TitleTools) -> Vec<(TitleTool, Rect)> {
    let caption = style_bits & (style::CAPTION | style::BODY_08 | style::BODY_10) != 0;
    let Some(slot) = close_box(style_bits | style::BUTTON_AREA, frame_w).filter(|_| caption) else {
        return Vec::new();
    };
    let slot = close_art_rect(slot);
    let mut right = if style_bits & style::BUTTON_AREA != 0 {
        slot.x
    } else {
        slot.x + slot.w
    };
    if let Some(pin) = pin_box(style_bits, frame_w) {
        right = right.min(pin.x);
    }
    let mut out = Vec::new();
    for (tool, shown) in [
        (TitleTool::Cog, tools.cog),
        (TitleTool::Camera, tools.camera),
    ] {
        if shown {
            right -= TOOL_SIDE;
            out.push((tool, Rect::new(right, slot.y, TOOL_SIDE, slot.h)));
        }
    }
    out
}

/// A press on the close box: held, and whether the pointer is still over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ClosePress {
    held: bool,
    over: bool,
}

/// The close box, frame-local and top-down, for a window of `style_bits` and
/// width `frame_w`; `None` without [`style::BUTTON_AREA`].
///
/// The hit area, y-up: `w + xo − s − p <= x < w + xo + p`,
/// `h + yo − s − p <= y < h + yo + p`, `s` 16 (24 with `0x200`), `p` 0 (8 with
/// `0x200`), `xo` −8, `yo` −2 (−6 with a caption and `0x200`). A caption is
/// `0x40`, or implied by `0x18`. The large-caption preference is taken as
/// off, as in [`client_border`].
pub fn close_box(style_bits: u32, frame_w: Unit) -> Option<Rect> {
    if style_bits & style::BUTTON_AREA == 0 {
        return None;
    }
    let caption = style_bits & (style::CAPTION | style::BODY_08 | style::BODY_10) != 0;
    let large = style_bits & style::TITLE_LARGE != 0;
    let (s, p) = if large { (24.0, 8.0) } else { (16.0, 0.0) };
    // Without a caption the box sits as with a small one, as the client's NPC
    // dialog draws it.
    let xo = -8.0;
    let yo = if caption && large { -6.0 } else { -2.0 };
    // Top-down: y-up `[h + yo − s − p, h + yo + p)` is `[−yo − p, −yo + s)`.
    Some(Rect::new(
        frame_w + xo - s - p,
        -yo - p,
        s + 2.0 * p,
        s + 2.0 * p,
    ))
}

/// [`Window::show_pin`] on the window frame `id`, when it is a window.
pub fn show_pin(tree: &mut Tree, id: FrameId, shown: bool) {
    if let Some(w) = tree.control_mut::<Window>(id) {
        w.show_pin(shown);
    }
}

/// Adds a top-level window frame under the root: `control` at `rect`, moved
/// and sized by its `nonclient` caption and grips, named `name` with child
/// code `code`. How a titled dialog opens.
pub fn add_window(
    tree: &mut Tree,
    rect: Rect,
    control: Box<dyn Control>,
    nonclient: Nonclient,
    code: Option<u32>,
    name: &'static str,
) -> FrameId {
    let root = tree.root();
    let mut spec = FrameSpec::new(rect, control);
    spec.nonclient = Some(nonclient);
    let window = tree.add(root, spec);
    tree.set_identity(window, code, Some(name));
    window
}

/// [`add_window`] for a GWToolbox window: its caption band is the top of
/// `control`'s own client border, and it resizes both ways down to `min`.
pub(crate) fn add_toolbox_window(
    tree: &mut Tree,
    rect: Rect,
    control: Box<dyn Control>,
    min: [Unit; 2],
    name: &'static str,
) -> FrameId {
    let top = control.client_border().map_or(0.0, |b| b[1]);
    let caption = Rect::new(0.0, 0.0, 0.0, top);
    let nonclient = Nonclient::new(caption, WindowKind::Toolbox, min);
    add_window(tree, rect, control, nonclient, None, name)
}

/// [`add_window`] for a GWToolbox widget: no title bar (its body moves it),
/// resizing both ways down to `min`.
pub(crate) fn add_toolbox_widget(
    tree: &mut Tree,
    rect: Rect,
    control: Box<dyn Control>,
    min: [Unit; 2],
    name: &'static str,
) -> FrameId {
    let body = Rect::new(0.0, 0.0, 0.0, Unit::MAX);
    let nonclient = Nonclient::new(body, WindowKind::Toolbox, min);
    add_window(tree, rect, control, nonclient, None, name)
}

/// Adds a dialog under `parent` with a prompt's frame (no caption, no grips):
/// `control` at `rect`, `modal` or not, with its child code and name.
pub(crate) fn add_dialog(
    tree: &mut Tree,
    parent: FrameId,
    rect: Rect,
    control: Box<dyn Control>,
    modal: bool,
    (code, name): (Option<u32>, Option<&'static str>),
) -> FrameId {
    let mut spec = FrameSpec::new(rect, control);
    let grips = Nonclient::new(Rect::default(), WindowKind::Prompt, [0.0, 0.0]);
    spec.nonclient = Some(grips);
    spec.modal = modal;
    let window = tree.add(parent, spec);
    tree.set_identity(window, code, name);
    window
}

/// Adds an untitled prompt window centred on the screen, its client area
/// `client`, of dialog style `style` (modal with [`STYLE_MODAL`]), named
/// `name`: how a message box prompt opens.
pub fn add_prompt(tree: &mut Tree, client: [Unit; 2], style: u32, name: &'static str) -> FrameId {
    let [left, top, right, below] = client_border(0);
    let size = [client[0] + left + right, client[1] + top + below];
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let rect = Rect::new(
        ((screen.w - size[0]) * 0.5).trunc(),
        ((screen.h - size[1]) * 0.5).trunc(),
        size[0],
        size[1],
    );
    add_dialog(
        tree,
        tree.root(),
        rect,
        Box::new(Window::untitled()),
        style & STYLE_MODAL != 0,
        (None, Some(name)),
    )
}

/// The pin button, frame-local and top-down, for a window of `style_bits`
/// and width `frame_w`; `None` without [`style::PIN`].
///
/// The box, y-up: `x ∈ [w + o − 16, w + o)`
/// with `o = (caption ? −8 : −10) − 18`, `y ∈ [h + yo − 16, h + yo)` with
/// the close box's `yo` (no large variant: always 16 square). The cell
/// is `TITLE_BUTTONS` 3 (4 under the pointer), or 5 (6) while pinned.
pub fn pin_box(style_bits: u32, frame_w: Unit) -> Option<Rect> {
    if style_bits & style::PIN == 0 {
        return None;
    }
    let caption = style_bits & (style::CAPTION | style::BODY_08 | style::BODY_10) != 0;
    let large = style_bits & style::TITLE_LARGE != 0;
    let o = if caption { -8.0 } else { -10.0 } - 18.0;
    let yo = match (caption, large) {
        (true, true) => -6.0,
        (true, false) => -2.0,
        (false, _) => 2.0,
    };
    Some(Rect::new(frame_w + o - 16.0, -yo, 16.0, 16.0))
}

/// The pin's image-list cells: unpinned, unpinned hovered, pinned, pinned
/// hovered (a press draws the plain cell).
const PIN_CELLS: [u32; 4] = [3, 4, 5, 6];

/// The hotkey text's generations sit this far from the title's (the two
/// share the window's frame id). No glyph band needs it: `BandKey` holds the
/// text.
const HOTKEY_GENERATION: u32 = 0x4000_0000;

/// `key` as `"  [key]"`.
fn bracketed(key: &RichText) -> RichText {
    let run = |s: &str| TextRun {
        content: RunContent::Text(s.chars().collect()),
        style: RunStyle::default(),
        break_before: Break::None,
        indent: 0,
        bullet: false,
    };
    let mut runs = vec![run(HOTKEY_OPEN)];
    runs.extend(key.runs.iter().cloned());
    runs.push(run(HOTKEY_CLOSE));
    RichText {
        runs,
        anchors: key.anchors.clone(),
    }
}

/// `req`'s text as the client lays no-wrap text out: one line of the
/// characters that fit in the rect's width, the rest
/// dropped. A slot's value becomes literal text. `None`: it fits whole.
fn fit_one_line(
    req: &TextRequest<'_>,
    res: &mut Resources,
    scale: &crate::game::UiScale,
) -> Option<RichText> {
    if text::measure(res, req, scale)[0] <= req.rect.w {
        return None;
    }
    let runs: Vec<TextRun> = req
        .text
        .runs
        .iter()
        .map(|run| match &run.content {
            RunContent::Slot(n) => TextRun {
                content: RunContent::Text(
                    req.slots
                        .get(usize::from(*n))
                        .map_or_else(Vec::new, |v| v.literal().chars().collect()),
                ),
                ..run.clone()
            },
            RunContent::Text(_) => run.clone(),
        })
        .collect();
    let first = |n: usize| {
        let mut left = n;
        let runs = runs
            .iter()
            .map(|run| {
                let RunContent::Text(chars) = &run.content else {
                    return run.clone();
                };
                let keep = left.min(chars.len());
                left = left.saturating_sub(keep);
                TextRun {
                    content: RunContent::Text(chars.get(..keep).unwrap_or_default().to_vec()),
                    ..run.clone()
                }
            })
            .collect();
        RichText {
            runs,
            anchors: req.text.anchors.clone(),
        }
    };
    let total: usize = runs
        .iter()
        .map(|r| match &r.content {
            RunContent::Text(c) => c.len(),
            RunContent::Slot(_) => 0,
        })
        .sum();
    // The most leading characters that fit (widths grow with the count).
    let (mut lo, mut hi) = (0, total);
    while lo < hi {
        let mid = lo.saturating_add(hi).div_ceil(2);
        let text = first(mid);
        let at = TextRequest {
            text: &text,
            slots: &[],
            ..*req
        };
        if text::measure(res, &at, scale)[0] <= req.rect.w {
            lo = mid;
        } else {
            hi = mid.saturating_sub(1);
        }
    }
    Some(first(lo))
}

/// Where the close cell is drawn: the `s × s` box at the hit area's
/// top-right-most `s`, i.e. the hit area less its `p` margin. For a captioned
/// window the cell's right edge is 8 in from the frame's and its top `d` below
/// the frame's, `s` 16 (24 with `0x200`), `d` 2
/// (6 with `0x200`). Assumed: the same without a caption, where the hit test's
/// offsets (−10, +2) differ from the draw's.
pub(crate) fn close_art_rect(hit: Rect) -> Rect {
    let s = if hit.w > 16.0 { 24.0 } else { 16.0 };
    let p = (hit.w - s) / 2.0;
    Rect::new(hit.x + p, hit.y + p, s, s)
}

impl Window {
    /// The chrome of a dialog with no title: its controls say what it asks.
    #[must_use]
    pub fn untitled() -> Self {
        Self::new(RichText::default(), TextSource::None, 0, [0; 4])
    }

    /// A window with a title (authored, or a client string), a style word
    /// ([`style`]) and a fill colour (alpha 0 = none).
    pub fn new(
        title: impl Into<LabelText>,
        source: TextSource,
        style_bits: u32,
        fill: [u8; 4],
    ) -> Self {
        Self {
            title: title.into(),
            source,
            style: style_bits,
            fill,
            close: ClosePress::default(),
            hotkey: None,
            pin: ClosePress::default(),
            pinned: false,
            bare: false,
            closable: style_bits & style::BUTTON_AREA != 0,
            grip_bits: style_bits & (style::BODY_08 | style::BODY_10),
            tools: TitleTools::default(),
            tool_press: None,
            tool_clicked: None,
            tool_tips: [None; 2],
            kind: "window",
        }
    }

    /// The same window under its own kind name, for the probe.
    #[must_use]
    pub const fn named(mut self, kind: &'static str) -> Self {
        self.kind = kind;
        self
    }

    /// GWToolbox's "Show cog in" / "Show screenshot button in": the title
    /// bar's cog and camera ([`tool_boxes`]) shown or gone. A press on one,
    /// released over it, is kept for [`Self::take_tool_click`].
    pub fn set_tools(&mut self, tools: TitleTools) {
        if self.tools != tools {
            self.tools = tools;
            self.tool_press = None;
        }
    }

    /// The tips shown over the cog and the camera while hovered.
    pub const fn set_tool_tips(&mut self, tips: [Option<StringKey>; 2]) {
        self.tool_tips = tips;
    }

    /// The cog's and the camera's tips ([`Self::set_tool_tips`]).
    #[must_use]
    pub const fn tool_tips(&self) -> [Option<StringKey>; 2] {
        self.tool_tips
    }

    /// The title tools shown ([`Self::set_tools`]).
    #[must_use]
    pub const fn tools(&self) -> TitleTools {
        self.tools
    }

    /// The title tool clicked since the last call.
    pub const fn take_tool_click(&mut self) -> Option<TitleTool> {
        self.tool_clicked.take()
    }

    /// Draws no chrome and takes no close or pin press
    /// ([`Self::bare`]'s field).
    pub const fn set_bare(&mut self, bare: bool) {
        self.bare = bare;
    }

    /// GWToolbox's "Show close button"
    /// (`show_closebutton`): the close box ([`style::BUTTON_AREA`]) shown or
    /// gone; gone, it neither draws nor takes a press, and the title keeps
    /// the plain 16-unit right margin. A window built without one never
    /// gains it. `true` when it changed.
    pub fn set_close_shown(&mut self, shown: bool) -> bool {
        let style = if shown && self.closable {
            self.style | style::BUTTON_AREA
        } else {
            self.style & !style::BUTTON_AREA
        };
        let changed = style != self.style;
        self.style = style;
        if changed {
            self.close = ClosePress::default();
        }
        changed
    }

    /// The body's resize grip art shown or gone, with the tree's grips: gone
    /// while GWToolbox's "Auto Size" or "Lock Size" takes them (`ImGui` then
    /// draws no grip). The caption those bits implied stays.
    pub const fn set_grip_art(&mut self, shown: bool) {
        let bits = style::BODY_08 | style::BODY_10;
        if shown {
            self.style |= self.grip_bits;
        } else if self.style & bits != 0 {
            self.style = (self.style & !bits) | style::CAPTION;
        }
    }

    /// Whether it draws bare.
    #[must_use]
    pub const fn bare(&self) -> bool {
        self.bare
    }

    /// Sets the key name drawn as `"  [key]"` after the
    /// title ([`HOTKEY_OPEN`]); `None` clears it.
    pub fn set_title_hotkey(&mut self, key: Option<LabelText>) {
        self.hotkey = key;
    }

    /// The title hotkey ([`Self::set_title_hotkey`]).
    #[must_use]
    pub const fn title_hotkey(&self) -> Option<&LabelText> {
        self.hotkey.as_ref()
    }

    /// Sets the fill colour (alpha 0 = none) drawn
    /// under the coloured body ([`Chrome::new`]).
    pub const fn set_fill(&mut self, fill: [u8; 4]) {
        self.fill = fill;
    }

    /// The fill colour ([`Self::set_fill`]).
    #[must_use]
    pub const fn fill(&self) -> [u8; 4] {
        self.fill
    }

    /// The title's client string, `None` for an authored title.
    #[must_use]
    pub fn title_key(&self) -> Option<StringKey> {
        match &self.title {
            LabelText::Client(slot) => Some(slot.key()),
            LabelText::Authored(_) | LabelText::Piece(_) => None,
        }
    }

    /// Whether the pin is in (the dialog is pinned).
    pub const fn pinned(&self) -> bool {
        self.pinned
    }

    /// The dialog style bits ([`style`]).
    pub const fn style(&self) -> u32 {
        self.style
    }

    /// As the client shows a dialog: the row's
    /// [`style::PIN`] stays only while the `DialogPinning` preference is set
    /// (`shown`), except for a fixed set of rows. The large title
    /// bar has no pin.
    pub const fn show_pin(&mut self, shown: bool) {
        if shown && self.style & style::TITLE_LARGE == 0 {
            self.style |= style::PIN;
        } else {
            self.style &= !style::PIN;
        }
    }

    /// Puts on the mobile menu's frame: the large title bar with the close
    /// box, no grip and no pin.
    pub const fn wear_menu_frame(&mut self) {
        self.style = style::BUTTON_AREA | style::CAPTION | style::TITLE_LARGE;
        self.grip_bits = 0;
    }

    /// The pin's image-list cell for this draw.
    fn pin_cell(&self, view: &FrameView<'_>) -> u32 {
        let Some(hit) = pin_box(self.style, view.rect.w) else {
            return 0;
        };
        let over = view.hovered
            && view
                .pointer
                .is_some_and(|[x, y]| hit.hit([x - view.rect.x, y - view.rect.y]));
        let hover = over && !self.pin.held;
        let i = usize::from(self.pinned)
            .saturating_mul(2)
            .saturating_add(usize::from(hover));
        PIN_CELLS.get(i).copied().unwrap_or(PIN_CELLS[0])
    }

    /// Shows `title` (an authored, typed name)
    /// as the title.
    pub fn set_title(&mut self, title: LabelText) {
        self.title = title;
    }

    /// Shows the client string `key` as the title. The
    /// slot is kept, so the last title shows until the new one lands: a
    /// fresh slot has no held text.
    pub fn set_title_key(&mut self, key: StringKey) {
        match &mut self.title {
            LabelText::Client(slot) => slot.set_key(key),
            title => *title = LabelText::Client(TextSlot::new(key)),
        }
    }

    /// The drawn skin's extent for a frame rect: the frame grown `{3, 12, 3,
    /// 5}` (left, top, right, bottom), as [`Chrome::new`] lays it out.
    pub fn skin_extent(&self, frame: Rect) -> Rect {
        Chrome::new(frame, self.style, self.fill).skin
    }

    /// The close box's image-list cell: 2 pressed (held with the pointer
    /// over it), 1 under the pointer, else 0. The list has 7 cells
    /// of 16², 128 × 16: close `0` / `1` / `2`, pin `3 + 2·pinned`,
    /// `+1` under the pointer.
    pub fn close_cell(&self, view: &FrameView<'_>) -> u32 {
        let Some(hit) = close_box(self.style, view.rect.w) else {
            return 0;
        };
        if self.close.held && self.close.over {
            return 2;
        }
        let over = view
            .pointer
            .is_some_and(|[x, y]| hit.hit([x - view.rect.x, y - view.rect.y]));
        u32::from(view.hovered && over)
    }
}

impl Control for Window {
    fn window_mut(&mut self) -> Option<&mut Window> {
        Some(self)
    }

    fn window(&self) -> Option<&Window> {
        Some(self)
    }

    /// The drawn skin's extent, for the inspector's outline (F6).
    /// A bare window draws no skin, so none takes the pointer.
    fn skin_rect(&self, frame: Rect) -> Option<Rect> {
        (!self.bare).then(|| self.skin_extent(frame))
    }

    /// [`client_border`] of its style. The tree makes it the
    /// content inset, so every child laid out in the window (anchors, forms,
    /// code layouts) lands inside the border.
    fn client_border(&self) -> Option<[f32; 4]> {
        Some(client_border(self.style))
    }

    /// A dialog takes Escape only when it has the close box, is not pinned,
    /// and Escape closing is on (the tree's own switch). Escape presses the
    /// close box
    /// (Eden: the close box's own click, so each host closes as for a click).
    fn escape_point(&self, size: [Unit; 2]) -> Option<[Unit; 2]> {
        if self.style & 0x2 != 0 || self.pinned {
            return None;
        }
        close_box(self.style, size[0]).map(|r| [r.x + r.w / 2.0, r.y + r.h / 2.0])
    }

    /// A window keeps its parent's clip: the caption bit `0x40` of `style` is
    /// not the frame's clip-my-content style, which no window uses.
    fn clips_self(&self) -> bool {
        false
    }

    /// The close box comes before the caption:
    /// a press there is the window's own, not a drag.
    fn claims_point(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        if self.bare {
            return false;
        }
        close_box(self.style, size[0]).is_some_and(|r| r.hit(local))
            || pin_box(self.style, size[0]).is_some_and(|r| r.hit(local))
            || tool_boxes(self.style, size[0], self.tools)
                .iter()
                .any(|(_, r)| r.hit(local))
    }

    fn kind(&self) -> &'static str {
        self.kind
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    #[allow(clippy::too_many_lines, reason = "the chrome's layers, in draw order")]
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.bare {
            return;
        }
        let c = Chrome::new(view.rect, self.style, self.fill);
        let scale = view.scale;
        // Layer 0: the solid fill.
        if let Some(fill) = c.fill {
            skin::solid(out, fill, scale, self.fill);
        }
        // Layer 1: the strip, then the body.
        if let Some(strip) = c.strip {
            skin::nine_slice(out, res, TITLE_STRIP, strip, scale, [255; 4], Blend::Alpha);
        }
        skin::nine_slice(
            out,
            res,
            c.body.1,
            c.body.0,
            scale,
            c.body_colour,
            Blend::Alpha,
        );
        // Layer 2: the close box, a 134733 cell, under the parent's clip, so
        // the window's client clip never cuts it.
        if let Some(hit) = close_box(self.style, view.rect.w) {
            let art = close_art_rect(hit).translate([view.rect.x, view.rect.y]);
            let (list, cell, sheet) = if self.style & style::TITLE_LARGE == 0 {
                (TITLE_BUTTONS, [16, 16], [128, 16])
            } else {
                (TITLE_BUTTONS_LARGE, [28, 28], [256, 32])
            };
            let cell = ImageCell {
                index: self.close_cell(view),
                cell,
                sheet,
            };
            skin::image(
                out,
                res,
                list,
                Some(cell),
                art,
                scale,
                [255; 4],
                Blend::Alpha,
            );
        }
        // Layer 2: the pin, the same image list.
        if let Some(hit) = pin_box(self.style, view.rect.w) {
            let cell = ImageCell {
                index: self.pin_cell(view),
                cell: [16, 16],
                sheet: [128, 16],
            };
            skin::image(
                out,
                res,
                TITLE_BUTTONS,
                Some(cell),
                hit.translate([view.rect.x, view.rect.y]),
                scale,
                [255; 4],
                Blend::Alpha,
            );
        }
        // GWToolbox's cog and camera: a light square under the pointer, the
        // glyph at half alpha when not.
        let tools = tool_boxes(self.style, view.rect.w, self.tools);
        let mut tip = None;
        if !tools.is_empty() {
            use crate::game::main_window::icons::{GLYPHS_KEY, Glyph, stage_glyphs};
            stage_glyphs(res);
            for &(tool, hit) in &tools {
                let r = hit.translate([view.rect.x, view.rect.y]);
                let over = view.hovered && view.pointer.is_some_and(|p| r.hit(p));
                if over {
                    skin::solid(out, r, scale, [255, 255, 255, 30]);
                    let key = match tool {
                        TitleTool::Cog => self.tool_tips[0],
                        TitleTool::Camera => self.tool_tips[1],
                    };
                    tip = key.map(|k| (r, k));
                }
                let [cr, cg, cb, ca] = TITLE_COLOUR;
                let colour = [cr, cg, cb, if over { ca } else { ca >> 1 }];
                let glyph = match tool {
                    TitleTool::Cog => Glyph::Cog,
                    TitleTool::Camera => Glyph::Camera,
                };
                let inset = 2.0;
                let art = Rect::new(
                    r.x + inset,
                    r.y + inset,
                    r.w - 2.0 * inset,
                    r.h - 2.0 * inset,
                );
                skin::image(
                    out,
                    res,
                    GLYPHS_KEY,
                    Some(glyph.cell()),
                    art,
                    scale,
                    colour,
                    Blend::Alpha,
                );
            }
        }
        // The title stops short of the tools.
        let title = c.title.map(|(rect, style)| {
            let left = tools
                .last()
                .map_or(Unit::MAX, |(_, r)| view.rect.x + r.x - 2.0);
            (
                Rect {
                    w: rect.w.min(left - rect.x).max(0.0),
                    ..rect
                },
                style,
            )
        });
        // Layer 3: the title, then `"  [key]"` (`L"%s  [%s]"`) when a key is
        // bound and the caption is not the large one.
        if let Some((rect, title_style)) = title
            && let Some((title, generation)) = self.title.resolve(res)
        {
            let title_rich = title.rich().clone();
            // A composed caption's name slot.
            let title_slots = title.slots();
            let hotkey = self
                .hotkey
                .as_ref()
                .filter(|_| self.style & style::TITLE_LARGE == 0)
                .and_then(|k| k.resolve(res))
                .map(|(k, g)| (bracketed(k.rich()), g));
            let req = TextRequest {
                text: &title_rich,
                rect,
                style: title_style,
                extra_effects: effect::SOFT_SHADOW,
                colour: Some(TITLE_COLOUR),
                flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &title_slots,
                frame: view.id,
                generation,
            };
            // A title wider than its band is cut, as the
            // client's is.
            let fitted = fit_one_line(&req, res, view.scale);
            let req = fitted.as_ref().map_or(req, |text| TextRequest {
                text,
                slots: &[],
                ..req
            });
            // Layer 3: the parent's clip, never the window's client clip.
            text::frame_layer_text(out, res, &req, view);
            if let Some((key, key_generation)) = hotkey {
                let w = text::measure(res, &req, view.scale)[0];
                let key_req = TextRequest {
                    text: &key,
                    rect: Rect::new(rect.x + w, rect.y, (rect.w - w).max(0.0), rect.h),
                    // Its own band: the title's frame id and a generation
                    // apart from the title's.
                    generation: key_generation.wrapping_add(HOTKEY_GENERATION),
                    ..req
                };
                // Assumed: the key goes whole or not at all (a cut key reads as
                // a stray bracket).
                if text::measure(res, &key_req, view.scale)[0] <= key_req.rect.w {
                    text::frame_layer_text(out, res, &key_req, view);
                }
            }
        }
        // The hovered tool's tip (GWToolbox's `SetTooltip`).
        if let Some((r, key)) = tip {
            super::tooltip::draw_line_tip(out, res, view.scale, r, &[key]);
        }
    }

    /// The close box as a push button: a press in it, released over it, is
    /// [`Notify::CloseClicked`] for the window. Other presses reach the
    /// window only in its client area and do nothing here.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !view.enabled || self.bare {
            self.close = ClosePress::default();
            self.pin = ClosePress::default();
            self.tool_press = None;
            return None;
        }
        // A title tool: a press there, released over it, is its click.
        let tools = tool_boxes(self.style, view.rect.w, self.tools);
        let tool_at = |[x, y]: [Unit; 2]| tools.iter().find(|(_, r)| r.hit([x, y])).map(|t| t.0);
        match ev {
            FrameEvent::Press(local) if tool_at(local).is_some() => {
                self.tool_press = tool_at(local).map(|t| {
                    (
                        t,
                        ClosePress {
                            held: true,
                            over: true,
                        },
                    )
                });
                return None;
            }
            FrameEvent::Drag([x, y]) if self.tool_press.is_some() => {
                let local = [x - view.rect.x, y - view.rect.y];
                if let Some((tool, press)) = self.tool_press.as_mut() {
                    press.over = tool_at(local) == Some(*tool);
                }
                return None;
            }
            FrameEvent::Release { inside } if self.tool_press.is_some() => {
                if let Some((tool, press)) = self.tool_press.take()
                    && inside
                    && press.over
                {
                    self.tool_clicked = Some(tool);
                }
                return None;
            }
            _ => {}
        }
        // The pin: a press there, released over it, toggles it.
        if let Some(pin) = pin_box(self.style, view.rect.w) {
            match ev {
                FrameEvent::Press(local) if pin.hit(local) => {
                    self.pin = ClosePress {
                        held: true,
                        over: true,
                    };
                    return None;
                }
                FrameEvent::Drag([x, y]) if self.pin.held => {
                    self.pin.over = pin.hit([x - view.rect.x, y - view.rect.y]);
                    return None;
                }
                FrameEvent::Release { inside } if self.pin.held => {
                    if inside && self.pin.over {
                        self.pinned = !self.pinned;
                    }
                    self.pin = ClosePress::default();
                    return None;
                }
                _ => {}
            }
        }
        let hit = close_box(self.style, view.rect.w)?;
        match ev {
            FrameEvent::Press(local) if hit.hit(local) => {
                self.close = ClosePress {
                    held: true,
                    over: true,
                };
                None
            }
            FrameEvent::Drag([x, y]) if self.close.held => {
                self.close.over = hit.hit([x - view.rect.x, y - view.rect.y]);
                None
            }
            FrameEvent::Release { inside } if self.close.held => {
                let click = inside && self.close.over;
                self.close = ClosePress::default();
                click.then_some(Notify::CloseClicked(view.id))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
