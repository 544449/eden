//! The Start menu:
//! the `Menu` button at the screen's bottom left, the menu it opens, and the
//! item icons a player drags out of the menu onto the screen. The rules —
//! which items exist, which are enabled, what each runs — are
//! `eden_client::start_menu`'s; the host runs the items.
//!
//! - [`StartMenuButton`]: the `Menu` button, `84 × 21`; art [`BUTTON_ART`], four `128 × 27` cells
//!   picked by hover and press; caption [`CAPTION`], text style 7, soft shadow, `0xfff0f0f0`
//! - [`StartMenuPopup`]: the menu: border `{4, 24, 10, 10}` (y-up), swapped by the quadrant; art
//!   [`MENU_ART`] as a `128 × 128` nine-slice; width the widest row, at least 180; rows stacked
//!   from the bottom up
//! - its item rows: `24` tall: icon `21 × 21` at `(0, (h − 21)/2)`; selection highlighted on hover;
//!   label at `x = 28`, text style 7, effects `0x10`, `0xffffeab8` or grey `0xffa0a0a0` when
//!   disabled; key on the right: `w − kw − 4` when wider than 26, else centred on `w − 13`; width
//!   `24 + label + 4 +` (key `> 26` ? `key + 8` : `30`)
//! - its separators: `1 px` line, 4 above and 3 below (device pixels); texel row 0 of
//!   [`SEPARATOR_ART`]
//! - [`StartMenuIcon`]: a placed icon, `24 × 24`; [`ICON_ART`], `24 × 24` cells in `256 × 256`, 72
//!   cells; drawn `(0, −3)`–`(24w/21, h)` y-up; the state cell `+1` highlighted, `+2` pressed
//!
//! The menu (top-down in [`menu_rect`]) hangs 15 units into the button: its
//! bottom 15 below the button's top when the button sits in the screen's lower
//! half, its top 15 above the button's bottom otherwise; left-aligned in the
//! left half (right of the button when it does not fit the taller side),
//! right-aligned in the right half.
//!
//! A press on the button opens the menu, or closes it; a press that slides ≥ 4
//! units ([`eden_client::start_menu::ITEM_DRAG_START_SQ`]) tracks the row under
//! it, and its release runs that row. A click on a row runs it if it is
//! enabled, and closes the menu; a disabled row does nothing. The menu's own
//! frame takes no mouse, only its rows do, so a press on its margin reaches
//! what lies under it: the button, which closes the menu. With pref `0x69`
//! (Enable dragging Start menu icons) a press on a row that moves ≥ 4 units
//! drags the item's icon; dropped on the game view it becomes a placed
//! [`StartMenuIcon`] centred on the drop. A placed icon runs its item on a
//! click, moves on a drag ≥ 8 units, and goes away when dropped on the menu or
//! its button, or when pref `0x69` is turned off.
//!
//! Eden's divergences: each row is drawn by the menu frame, not as separate
//! frames; the placed icons live for the session (the client saves them);
//! the hover sound (`0x010160db`) is not played; the drag ghost is the icon
//! cell at the pointer (the client's is smaller and tinted `0x80808080`).

use eden_client::start_menu::{Entry, ICON_DRAG_START_SQ, ITEM_DRAG_START_SQ, Item};

use super::measure::{self, Measure};
use super::skin::{self, ImageCell};
use super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::widgets::drop_list::SELECTION;
use super::widgets::tooltip::{TipPlacement, side};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, UiScale, Unit,
};

/// The button's image list: four `128 × 27` cells, normal, highlighted,
/// pressed, both (`0x010234a3`).
pub const BUTTON_ART: u32 = 143_780;
/// The menu's nine-slice (`0x010234a1`); its hook circle sits bottom
/// left.
pub const MENU_ART: u32 = 143_778;
/// The item icons (`0x010234a4`).
pub const ICON_ART: u32 = 143_781;
/// The separator line (`0x0102348f`), `32 × 4`.
pub const SEPARATOR_ART: u32 = 143_760;
/// The button's caption, "Menu".
pub const CAPTION: u32 = 0x34a;

/// The start menu button's native size.
pub const BUTTON_SIZE: [Unit; 2] = [84.0, 21.0];
/// The button cell's texels.
const BUTTON_CELL: [u32; 2] = [128, 27];
/// The image lists' sheet, texels.
const SHEET_128: [u32; 2] = [128, 128];
/// The button art's width at the native height (`128 × h/21`).
const BUTTON_ART_W: Unit = 128.0;
/// The art's overhang above and below the button
/// (`6 × h/21 × 0.5`).
const BUTTON_ART_OVERHANG: Unit = 3.0;
/// The caption's right inset, and its least left inset
/// (`(w − 9) − text`, at most 22; mirrored on the right side).
const CAPTION_INSET: Unit = 9.0;
/// See [`CAPTION_INSET`].
const CAPTION_LEFT_MAX: Unit = 22.0;
/// The caption's colour.
const CAPTION_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// Text style 7: the caption, the labels and the keys.
pub(super) const TEXT_STYLE: u32 = 7;

/// The menu's border, top-down `[left, top, right, bottom]`,
/// for a button in the lower left; [`StartMenuPopup::set_button`]
/// swaps it.
pub const MENU_BORDER: [Unit; 4] = [4.0, 10.0, 10.0, 24.0];
/// The menu's least content width: the widest row, at least 180.
pub const MENU_MIN_WIDTH: Unit = 180.0;
/// How far the menu reaches into the button.
const MENU_OVERLAP: Unit = 15.0;
/// A row's height, the label and key widths beside it.
pub const ROW_HEIGHT: Unit = 24.0;
/// The icon's side (`21 × 21` at `(0, (h − 21)/2)`).
pub(super) const ROW_ICON: Unit = 21.0;
/// The icon art's side: `24 × 24` cells, drawn `24w/21` wide.
pub(super) const ICON_SIDE: Unit = 24.0;
/// The label's left (`24` tall).
pub(super) const LABEL_X: Unit = 28.0;
/// The gap after the label (`+ label.w + 4`).
pub(super) const LABEL_GAP: Unit = 4.0;
/// The key column: at most this wide it is centred on `w − 13`.
const KEY_COLUMN: Unit = 26.0;
/// The key column's width when the key fits it (`+ 30`).
const KEY_COLUMN_W: Unit = 30.0;
/// A wide key's extra width (`+ key + 4 + 4`)…
const KEY_WIDE_PAD: Unit = 8.0;
/// …and its right inset (`x = w − kw − 4`).
const KEY_RIGHT: Unit = 4.0;
/// An enabled label's colour (`0xffffeab8`).
pub(super) const LABEL_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// A disabled row's colour, label and key (`0xffa0a0a0`).
const DISABLED_COLOUR: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// A separator, device pixels top-down: the border above, the line, the
/// border below.
const SEPARATOR_PX: [f32; 3] = [4.0, 1.0, 3.0];
/// The selection art's growth on every side.
pub(super) const SELECTION_GROW: Unit = 2.0;
/// The icon sheet's cell and size, texels (`24 × 24` in `256 × 256`, 72
/// cells).
pub(super) const ICON_CELL: [u32; 2] = [24, 24];
/// See [`ICON_CELL`].
const ICON_SHEET: [u32; 2] = [256, 256];
/// The icon art reaches this far below its frame.
pub(super) const ICON_ART_BELOW: Unit = 3.0;
/// A placed icon's side.
pub const PLACED_SIZE: [Unit; 2] = [24.0, 24.0];
/// The drop puts the icon's centre on the pointer.
pub const PLACED_HALF: Unit = 12.0;

/// The squared distance between two points.
fn dist_sq(a: [Unit; 2], b: [Unit; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

/// A placed icon's press, drag and release (the Start menu's icons and the
/// main window's, `main_window::MainIcon`): a
/// drag past [`ICON_DRAG_START_SQ`] from the press moves it (its drop point
/// in `dropped`), else a release inside is a click (`clicked`). Both notify
/// [`Notify::Activated`].
pub(super) fn icon_event(
    press: &mut Option<[Unit; 2]>,
    drag: &mut Option<[Unit; 2]>,
    dropped: &mut Option<[Unit; 2]>,
    clicked: &mut bool,
    view: &FrameView<'_>,
    ev: FrameEvent,
) -> Option<Notify> {
    match ev {
        FrameEvent::Press(local) => {
            *press = Some([view.rect.x + local[0], view.rect.y + local[1]]);
            *drag = None;
            None
        }
        FrameEvent::Drag(p) => {
            let from = (*press)?;
            if drag.is_some() || dist_sq(p, from) >= ICON_DRAG_START_SQ {
                *drag = Some(p);
            }
            None
        }
        FrameEvent::Release { inside } => {
            *press = None;
            if let Some(p) = drag.take() {
                *dropped = Some(p);
                return Some(Notify::Activated(view.id));
            }
            *clicked = inside;
            inside.then_some(Notify::Activated(view.id))
        }
        FrameEvent::Enter | FrameEvent::Leave => None,
    }
}

/// An icon cell (`state` 0..=3 added to the item's first cell) over `rect`,
/// drawn `(0, −3)`–`(24w/21, h)` y-up from the icon frame `rect`.
fn draw_icon(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    item: Item,
    state: u32,
    rect: Rect,
) {
    let quad = Rect::new(
        rect.x,
        rect.y,
        rect.w * ICON_SIDE / ROW_ICON,
        rect.h + ICON_ART_BELOW,
    );
    let cell = ImageCell {
        index: item.icon_cell().saturating_add(state),
        cell: ICON_CELL,
        sheet: ICON_SHEET,
    };
    skin::image(
        out,
        res,
        ICON_ART,
        Some(cell),
        quad,
        scale,
        [0xff; 4],
        Blend::CutOut,
    );
}

/// One line of text in `rect` (v-centred, no wrap), with `align`'s
/// further [`LayoutFlags`] (`H_CENTRE` across, `CAP_BAND`).
#[allow(
    clippy::too_many_arguments,
    reason = "one argument per text control input"
)]
pub(super) fn draw_line(
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
    label: &LabelText,
    rect: Rect,
    colour: Option<[u8; 4]>,
    effects: u32,
    align: u32,
) {
    let Some((now, generation)) = label.resolve(res) else {
        return;
    };
    let slots = now.slots();
    let flags = LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP | align;
    let req = TextRequest {
        text: now.rich(),
        rect,
        style: TEXT_STYLE,
        extra_effects: effects,
        colour,
        flags: LayoutFlags(flags),
        hovered_anchor: None,
        slots: &slots,
        frame: view.id,
        generation,
    };
    let _ = text::frame_layer_text(out, res, &req, view);
}

/// How far [`draw_line`]'s centred caption moves across so its glyphs
/// centre in `rect` ([`text::ink_centring`]; its cap band centres down by
/// `CAP_BAND`); zero while pending.
fn caption_shift(view: &FrameView<'_>, res: &mut Resources, label: &LabelText, rect: Rect) -> Unit {
    let Some((now, generation)) = label.resolve(res) else {
        return 0.0;
    };
    let slots = now.slots();
    let req = TextRequest {
        text: now.rich(),
        rect,
        style: TEXT_STYLE,
        extra_effects: effect::SOFT_SHADOW,
        colour: None,
        flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP | LayoutFlags::H_CENTRE),
        hovered_anchor: None,
        slots: &slots,
        frame: view.id,
        generation,
    };
    text::ink_centring(res, &req, view.scale)[0]
}

/// A label's one-line width at text style 7 with `effects`; 0 while pending.
fn label_width(res: &mut Resources, scale: &UiScale, label: &LabelText, effects: u32) -> Unit {
    measure::label_size(
        res,
        scale,
        label,
        &[],
        Measure::line(TEXT_STYLE).effects(effects),
    )
    .map_or(0.0, |[w, _]| w)
}

// ---- the button -----------------------------------------------------------------

/// The start menu button: the `Menu` pill. A press notifies
/// [`Notify::Activated`] (the host opens or closes the menu); a press that
/// slid notifies again at its release, with the point
/// ([`Self::take_released`]).
#[derive(Debug)]
pub struct StartMenuButton {
    caption: LabelText,
    press: Option<[Unit; 2]>,
    slide: Option<[Unit; 2]>,
    released: Option<[Unit; 2]>,
}

impl Default for StartMenuButton {
    fn default() -> Self {
        Self {
            caption: LabelText::client(CAPTION),
            press: None,
            slide: None,
            released: None,
        }
    }
}

impl StartMenuButton {
    /// Where a slide is, absolute, while the press holds.
    pub const fn slide(&self) -> Option<[Unit; 2]> {
        self.slide
    }

    /// A slid press's release point, taken once.
    pub const fn take_released(&mut self) -> Option<[Unit; 2]> {
        self.released.take()
    }
}

impl Control for StartMenuButton {
    fn kind(&self) -> &'static str {
        "start_menu_button"
    }

    #[allow(clippy::many_single_char_names, reason = "rect maths")]
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let s = r.h / BUTTON_SIZE[1];
        let left = r.x + r.w * 0.5 < view.scale.screen[0] * 0.5;
        // Down (pressed, or its menu open) picks cells 2/3, the
        // highlight 1/3.
        let down = view.pressed || view.popup_open;
        let state = u32::from(view.hovered) | if down { 2 } else { 0 };
        if let Some((tex, _)) = res.image(BUTTON_ART) {
            let cell = ImageCell {
                index: state,
                cell: BUTTON_CELL,
                sheet: SHEET_128,
            };
            let (offset, extent) = cell.texels();
            let [u0, v0, u1, v1] = skin::image_uv(offset, extent, SHEET_128);
            let w = BUTTON_ART_W * s;
            let y = r.y - BUTTON_ART_OVERHANG * s;
            let h = r.h + 2.0 * BUTTON_ART_OVERHANG * s;
            // In the right half the art runs leftward from the right edge,
            // mirrored (`x0 = right, x1 = right − 128s`).
            let (quad, uv) = if left {
                (Rect::new(r.x, y, w, h), [u0, v0, u1, v1])
            } else {
                (Rect::new(r.right() - w, y, w, h), [u1, v0, u0, v1])
            };
            out.push_quad(view.scale.to_device(quad), uv, tex, [0xff; 4], Blend::Alpha);
        }
        let tw = label_width(res, view.scale, &self.caption, effect::SOFT_SHADOW);
        let inset = (r.w - CAPTION_INSET - tw).min(CAPTION_LEFT_MAX);
        let (x0, x1) = if left {
            (r.x + inset, r.right() - CAPTION_INSET)
        } else {
            (r.x + CAPTION_INSET, r.right() - inset)
        };
        // (**OURS**): the caption is
        // centred across the bar right of the orb (between the client's
        // left inset and its right one) and by its cap band on the art's
        // body (rows 3-23 of the 27-row cell: the button's own rect); the
        // client's left-aligned line box left it left and high.
        let rect = Rect::new(x0, r.y, (x1 - x0).max(0.0), r.h);
        let dx = caption_shift(view, res, &self.caption, rect);
        let rect = Rect {
            x: rect.x + dx,
            ..rect
        };
        draw_line(
            view,
            out,
            res,
            &self.caption,
            rect,
            Some(CAPTION_COLOUR),
            effect::SOFT_SHADOW,
            LayoutFlags::H_CENTRE | LayoutFlags::CAP_BAND,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(local) => {
                self.press = Some([view.rect.x + local[0], view.rect.y + local[1]]);
                self.slide = None;
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Drag(p) => {
                let from = self.press?;
                if self.slide.is_some() || dist_sq(p, from) >= ITEM_DRAG_START_SQ {
                    self.slide = Some(p);
                }
                None
            }
            FrameEvent::Release { .. } => {
                self.press = None;
                let slid = self.slide.take()?;
                self.released = Some(slid);
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }

    fn min_size(&self) -> [Unit; 2] {
        BUTTON_SIZE
    }
}

/// The open button.
#[derive(Debug)]
pub struct StartMenuBar {
    /// The button frame (the bar's only child, so the bar is the button).
    pub button: FrameId,
}

impl StartMenuBar {
    /// Opens the button at `[GmView] StartMenuBar` (`0,768` locked `lb`, its
    /// native `84 × 21`) under the root.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let rect = Rect::new(
            0.0,
            (screen.h - BUTTON_SIZE[1]).max(0.0),
            BUTTON_SIZE[0],
            BUTTON_SIZE[1],
        );
        let button = tree.add_anchored(
            root,
            FrameSpec::new(rect, Box::new(StartMenuButton::default())),
            super::layout::frame_flags::LEFT | super::layout::frame_flags::BOTTOM,
        );
        tree.set_identity(button, Some(0x7b), Some("StartMenuBar"));
        // Its saved row, preference-window id `0x1d`.
        tree.set_hud_key(button, super::layout::hud::START_MENU_BAR);
        Self { button }
    }

    /// Removes it (and its menu).
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.button);
    }
}

/// Whether `button` is in the right half of `screen`, and in its upper half.
fn quadrant(button: Rect, screen: [Unit; 2]) -> [bool; 2] {
    [
        button.x + button.w * 0.5 >= screen[0] * 0.5,
        button.y + button.h * 0.5 <= screen[1] * 0.5,
    ]
}

/// The client's placement, top-down: where a menu of `size` goes for a `button` on a
/// `screen` (module docs).
pub fn menu_rect(button: Rect, size: [Unit; 2], screen: [Unit; 2]) -> Rect {
    let [w, h] = size;
    let [right, upper] = quadrant(button, screen);
    let y = if upper {
        button.bottom() - MENU_OVERLAP
    } else {
        button.y + MENU_OVERLAP - h
    };
    // The taller side's room: above the button, or below it.
    let room = button.y.max(screen[1] - button.bottom());
    let fits = h <= room;
    let x = match (right, fits) {
        (false, true) => button.x,
        (false, false) => button.right(),
        (true, true) => button.right() - w,
        (true, false) => button.x - w,
    };
    Rect::new(x, y, w, h)
}

// ---- the menu -------------------------------------------------------------------

/// One menu row.
#[derive(Debug)]
pub struct MenuRow {
    /// The item, or a separator.
    pub entry: Entry,
    /// The item's text.
    pub label: Option<LabelText>,
    /// Its first bound key's name.
    pub key: Option<LabelText>,
    /// The item enable test.
    pub enabled: bool,
    /// Frame-local rect, set by [`StartMenuPopup::layout`].
    rect: Rect,
    /// The label's and the key's measured widths.
    widths: [Unit; 2],
}

impl MenuRow {
    /// A row for `entry`: its `label` and `key` text, enabled or not.
    pub fn new(
        entry: Entry,
        label: Option<LabelText>,
        key: Option<LabelText>,
        enabled: bool,
    ) -> Self {
        Self {
            entry,
            label,
            key,
            enabled,
            rect: Rect::default(),
            widths: [0.0; 2],
        }
    }
}

/// The start menu with its rows ([`MenuRow`], creation order).
#[derive(Debug, Default)]
pub struct StartMenuPopup {
    rows: Vec<MenuRow>,
    /// Pref `0x69`: a row's press may drag its icon out.
    dragging: bool,
    /// The button's [`quadrant`].
    quadrant: [bool; 2],
    /// The row the button's slide is over.
    slide: Option<usize>,
    press: Option<(usize, [Unit; 2])>,
    drag: Option<(Item, [Unit; 2])>,
    picked: Option<Item>,
    dropped: Option<(Item, [Unit; 2])>,
}

impl StartMenuPopup {
    /// The menu over `rows`, dragging out allowed or not.
    pub fn new(rows: Vec<MenuRow>, dragging: bool) -> Self {
        Self {
            rows,
            dragging,
            ..Self::default()
        }
    }

    /// The menu's button at `button`: the client border and the art swap their
    /// sides by its half of the screen.
    pub fn set_button(&mut self, button: Rect, screen: [Unit; 2]) {
        self.quadrant = quadrant(button, screen);
    }

    /// Lays the rows out at `scale` and returns the
    /// frame's size, the client border included.
    pub fn layout(&mut self, res: &mut Resources, scale: &UiScale) -> [Unit; 2] {
        let px = 1.0 / scale.px_per_unit.max(f32::EPSILON);
        let separator: Unit = SEPARATOR_PX.iter().sum::<f32>() * px;
        let mut width: Unit = MENU_MIN_WIDTH;
        for row in &mut self.rows {
            if matches!(row.entry, Entry::Separator) {
                continue;
            }
            let label = row
                .label
                .as_ref()
                .map_or(0.0, |l| label_width(res, scale, l, effect::SHADOW));
            let key = row
                .key
                .as_ref()
                .map_or(0.0, |l| label_width(res, scale, l, effect::SHADOW));
            row.widths = [label, key];
            let mut w = ICON_SIDE + label + LABEL_GAP;
            if row.key.is_some() {
                w += if key > KEY_COLUMN {
                    key + KEY_WIDE_PAD
                } else {
                    KEY_COLUMN_W
                };
            }
            width = width.max(w);
        }
        let heights: Vec<Unit> = self
            .rows
            .iter()
            .map(|r| match r.entry {
                Entry::Separator => separator,
                Entry::Item(_) => ROW_HEIGHT,
            })
            .collect();
        let total: Unit = heights.iter().sum();
        // The first row at the bottom, stacked upward.
        let [mut bl, mut bt, mut br, mut bb] = MENU_BORDER;
        let [right, upper] = self.quadrant;
        if right {
            std::mem::swap(&mut bl, &mut br);
        }
        if upper {
            std::mem::swap(&mut bt, &mut bb);
        }
        let mut bottom = bt + total;
        for (row, h) in self.rows.iter_mut().zip(heights) {
            row.rect = Rect::new(bl, bottom - h, width, h);
            bottom -= h;
        }
        [width + bl + br, total + bt + bb]
    }

    /// The item row under `local` (frame-local).
    fn row_at(&self, local: [Unit; 2]) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| matches!(r.entry, Entry::Item(_)) && r.rect.hit(local))
    }

    /// The item row under `p` (absolute) in a menu at `frame`.
    pub fn item_at(&self, frame: Rect, p: [Unit; 2]) -> Option<(Item, bool)> {
        let row = self
            .rows
            .get(self.row_at([p[0] - frame.x, p[1] - frame.y])?)?;
        match row.entry {
            Entry::Item(item) => Some((item, row.enabled)),
            Entry::Separator => None,
        }
    }

    /// The row the button's slide is over: `p` absolute, `None`
    /// to clear.
    pub fn set_slide(&mut self, frame: Rect, p: Option<[Unit; 2]>) {
        self.slide = p.and_then(|p| self.row_at([p[0] - frame.x, p[1] - frame.y]));
    }

    /// Pref `0x69`.
    pub const fn set_dragging(&mut self, on: bool) {
        self.dragging = on;
    }

    /// The row a click picked, taken once.
    pub const fn take_picked(&mut self) -> Option<Item> {
        self.picked.take()
    }

    /// A drag out's drop, taken once: the item and the point (absolute).
    pub const fn take_dropped(&mut self) -> Option<(Item, [Unit; 2])> {
        self.dropped.take()
    }

    /// The item being dragged out and the pointer, while it is.
    pub const fn dragging_item(&self) -> Option<(Item, [Unit; 2])> {
        self.drag
    }

    fn draw_row(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        i: usize,
        hovered: Option<usize>,
    ) {
        let Some(row) = self.rows.get(i) else {
            return;
        };
        let r = row.rect.translate([view.rect.x, view.rect.y]);
        let Entry::Item(item) = row.entry else {
            // Texel row 0 of the line over the 1 px between its borders.
            let px = 1.0 / view.scale.px_per_unit.max(f32::EPSILON);
            let line = Rect::new(r.x, r.y + SEPARATOR_PX[0] * px, r.w, SEPARATOR_PX[1] * px);
            let cell = ImageCell {
                index: 0,
                cell: [32, 1],
                sheet: [32, 4],
            };
            skin::image(
                out,
                res,
                SEPARATOR_ART,
                Some(cell),
                line,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
            return;
        };
        let lit = hovered == Some(i) || self.slide == Some(i);
        if lit {
            let g = SELECTION_GROW;
            let sel = Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g);
            skin::nine_slice(
                out,
                res,
                SELECTION[0],
                sel,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        let icon = Rect::new(r.x, r.y + (r.h - ROW_ICON) * 0.5, ROW_ICON, ROW_ICON);
        draw_icon(out, res, view.scale, item, u32::from(lit), icon);
        let colour = if row.enabled {
            LABEL_COLOUR
        } else {
            DISABLED_COLOUR
        };
        if let Some(label) = &row.label {
            let rect = Rect::new(r.x + LABEL_X, r.y, row.widths[0], r.h);
            draw_line(view, out, res, label, rect, Some(colour), effect::SHADOW, 0);
        }
        if let Some(key) = &row.key {
            let kw = row.widths[1];
            let x = if kw > KEY_COLUMN {
                r.right() - kw - KEY_RIGHT
            } else {
                r.right() - KEY_COLUMN * 0.5 - kw * 0.5
            };
            let key_colour = (!row.enabled).then_some(DISABLED_COLOUR);
            draw_line(
                view,
                out,
                res,
                key,
                Rect::new(x, r.y, kw, r.h),
                key_colour,
                effect::SHADOW,
                0,
            );
        }
    }
}

impl Control for StartMenuPopup {
    fn kind(&self) -> &'static str {
        "start_menu"
    }

    fn hit_test(&self, local: [Unit; 2], _size: [Unit; 2]) -> bool {
        self.rows.iter().any(|r| r.rect.hit(local))
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        // The art mirrors by the button's half of the screen, so
        // its hook stays by the button.
        let [flip_x, flip_y] = self.quadrant;
        let bg = Rect::new(
            if flip_x { r.right() } else { r.x },
            if flip_y { r.bottom() } else { r.y },
            if flip_x { -r.w } else { r.w },
            if flip_y { -r.h } else { r.h },
        );
        skin::nine_slice(out, res, MENU_ART, bg, view.scale, [0xff; 4], Blend::Alpha);
        let hovered = view
            .pointer
            .and_then(|p| self.row_at([p[0] - r.x, p[1] - r.y]));
        for i in 0..self.rows.len() {
            self.draw_row(view, out, res, i, hovered);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let origin = [view.rect.x, view.rect.y];
        match ev {
            FrameEvent::Press(local) => {
                self.press = self
                    .row_at(local)
                    .map(|i| (i, [origin[0] + local[0], origin[1] + local[1]]));
                self.drag = None;
                None
            }
            FrameEvent::Drag(p) => {
                if let Some((_, at)) = self.drag.as_mut() {
                    *at = p;
                    return None;
                }
                let (i, from) = self.press?;
                if self.dragging
                    && dist_sq(p, from) >= ITEM_DRAG_START_SQ
                    && let Some(Entry::Item(item)) = self.rows.get(i).map(|r| r.entry)
                {
                    self.drag = Some((item, p));
                }
                None
            }
            FrameEvent::Release { inside } => {
                let press = self.press.take();
                if let Some(drop) = self.drag.take() {
                    self.dropped = Some(drop);
                    return Some(Notify::Activated(view.id));
                }
                let (i, _) = press?;
                let under = view
                    .pointer
                    .and_then(|p| self.row_at([p[0] - origin[0], p[1] - origin[1]]));
                if !inside || under != Some(i) {
                    return None;
                }
                let Entry::Item(item) = self.rows.get(i)?.entry else {
                    return None;
                };
                self.picked = Some(item);
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }
}

// ---- the placed icons -----------------------------------------------------------

/// The start menu icon: an item placed on the screen. A click notifies
/// [`Notify::Activated`] ([`Self::take_clicked`]); a drag's drop notifies too
/// ([`Self::take_dropped`]).
#[derive(Debug)]
pub struct StartMenuIcon {
    item: Item,
    press: Option<[Unit; 2]>,
    drag: Option<[Unit; 2]>,
    dropped: Option<[Unit; 2]>,
    clicked: bool,
}

impl StartMenuIcon {
    /// The icon of `item`.
    pub const fn new(item: Item) -> Self {
        Self {
            item,
            press: None,
            drag: None,
            dropped: None,
            clicked: false,
        }
    }

    /// Its item.
    pub const fn item(&self) -> Item {
        self.item
    }

    /// A click, taken once.
    pub const fn take_clicked(&mut self) -> bool {
        std::mem::replace(&mut self.clicked, false)
    }

    /// A move drag's drop point (absolute), taken once.
    pub const fn take_dropped(&mut self) -> Option<[Unit; 2]> {
        self.dropped.take()
    }

    /// The pointer while a move drag runs.
    pub const fn dragging(&self) -> Option<[Unit; 2]> {
        self.drag
    }
}

impl Control for StartMenuIcon {
    fn kind(&self) -> &'static str {
        "start_menu_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let state = u32::from(view.hovered) | if view.pressed { 2 } else { 0 };
        draw_icon(out, res, view.scale, self.item, state, view.rect);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        icon_event(
            &mut self.press,
            &mut self.drag,
            &mut self.dropped,
            &mut self.clicked,
            view,
            ev,
        )
    }

    fn min_size(&self) -> [Unit; 2] {
        PLACED_SIZE
    }
}

/// A placed icon's tip placement: beside
/// the icon toward the screen's centre — its left edges level in the left
/// half, the right ones in the right half — above it in the lower half,
/// below it in the upper.
pub fn icon_tip_placement(icon: Rect, screen: [Unit; 2]) -> TipPlacement {
    let right = icon.x >= screen[0] * 0.5;
    let lower = icon.bottom() > screen[1] * 0.5;
    let x = if right { side::RIGHT } else { side::LEFT };
    let (ay, py) = if lower {
        (side::TOP, side::BOTTOM)
    } else {
        (side::BOTTOM, side::TOP)
    };
    TipPlacement {
        anchor: x | ay,
        pivot: x | py,
        offset: [0.0, 0.0],
    }
}

/// The drag ghost: the item's icon (normal cell) centred on `pointer`.
pub fn draw_drag_ghost(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    item: Item,
    pointer: [Unit; 2],
) {
    let rect = Rect::new(
        pointer[0] - PLACED_HALF,
        pointer[1] - PLACED_HALF,
        PLACED_SIZE[0],
        PLACED_SIZE[1],
    );
    let cell = ImageCell {
        index: item.icon_cell(),
        cell: ICON_CELL,
        sheet: ICON_SHEET,
    };
    skin::image(
        out,
        res,
        ICON_ART,
        Some(cell),
        rect,
        scale,
        [0xff; 4],
        Blend::CutOut,
    );
}

/// Where a drop at `p` puts an icon, and the edges it keeps
/// (per axis the nearest of the two edges and the centre; the left / top edge
/// on a tie with it).
pub fn placed_rect(p: [Unit; 2], screen: [Unit; 2]) -> (Rect, u32) {
    use super::layout::frame_flags::{BOTTOM, LEFT, RIGHT, TOP};
    let rect = Rect::new(
        p[0] - PLACED_HALF,
        p[1] - PLACED_HALF,
        PLACED_SIZE[0],
        PLACED_SIZE[1],
    );
    let axis = |lo: Unit, size: Unit, span: Unit, near: u32, far: u32| {
        let to_near = lo.abs();
        let to_far = (lo + size - span).abs();
        let to_mid = (lo + size * 0.5 - span * 0.5).abs();
        let mut best = (to_near, near);
        if to_far < best.0 {
            best = (to_far, far);
        }
        if to_mid < best.0 {
            best = (to_mid, 0);
        }
        best.1
    };
    let flags =
        axis(rect.x, rect.w, screen[0], LEFT, RIGHT) | axis(rect.y, rect.h, screen[1], TOP, BOTTOM);
    (rect, flags)
}
