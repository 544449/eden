//! The guild emblemer's tabard designer: the guild tabard
//! (service 9) in `GmView-Vendor-Big`. The rules are
//! `eden_client::vendor::guild_tabard`'s.
//!
//! - [`TabardWindow::open`]: without a guild, `[VnGuildTabard-Empty]`: the help (`0x40d`) and
//!   Cancel; with one, `[VnGuildTabard-Full]`: the help (`0x403`, style 8), the doll, the zoom
//!   button, the colour, pattern and emblem pickers, the price, Accept (`0x23`), Random
//!   (`0x22`) and Cancel (`0x3c7`), placed by the form.
//! - the pattern picker: a caption (`0x404`) and four arrow buttons, placed by
//!   `[VnGuldTabardPattern]`.
//! - [`ArtButton`]: 10 cells of 21 × 21 in 128 × 64, the cell by the button's kind and the
//!   pushed state.
//! - the emblem picker: a view with one horizontal bar, at the bottom, over one slot per valid
//!   emblem, placed by `[VnGuildTabardEmblem]`; two rows; the selection scrolled to.
//! - `EmblemSlot`: the emblem slot: 64 × 64, the art of file 61201 under / over the emblem's
//!   texture; a press with button 0 picks it.
//! - the colour picker: Emblem (`0x405`, checked), Background (`0x406`) and Pattern (`0x407`)
//!   check-style radio buttons ([`CheckBox`]); the guild colours (16 swatches in 4 rows); the
//!   brightness slider (0 to 15); placed by `[VnGuildTabardColor]`.
//! - `swatch_pick::SwatchPick` (shared): square cells `min(w / columns, h)`, rows from the top;
//!   one button per colour, the checked one lit; a click picks its index.
//!
//! The doll is a [`ViewportFrame`] on scene [`TABARD_DOLL`] with camera input;
//! the composition root draws the controlled player in it wearing the design
//! (`ui_viewport_scene::tabard_doll_key`) on the page's zoom preset.
//!
//! On the mobile interface the full page is placed by
//! `[VnGuildTabard-FullMobile]` and the colour picker by
//! `[VnGuildTabardColorMobile]`; the window is then the mobile form's size
//! (OURS: the window's size there is not known). A body smaller than the form
//! (the largest interface size on a small screen) keeps the form's layout and
//! scrolls it, up and down and sideways (OURS).
//!
//! Eden's divergences: the page is a window of its own with the merchant
//! window's chrome and one tab; the
//! doll is a 3D agent doll wearing the design. The emblem textures are staged a
//! few per frame (`SLOTS_PER_STAGE`, OURS). The wheel over a slot does not
//! reach the view (the engine does not bubble it).

use std::collections::BTreeSet;
use std::sync::Arc;

use eden_client::tabard::{self, GuildTabard};
use eden_client::ui_art::UiImage;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::guild_tabard::{self as gt, ArrowKind, ColourPicker, ColourTarget, text};

use super::super::dlg_msg::MsgBox;
use super::super::forms::plain::PlainForms;
use super::super::guild_window::parts::form_rect;
use super::super::inventory::gold::GoldDisplay;
use super::super::screens::char_create::body as swatch;
use super::super::skills_window::parts::ImageList;
use super::super::skin;
use super::super::strings::TextSlot;
use super::super::swatch_pick::SwatchPick;
use super::super::text::{LabelText, LayoutFlags};
use super::super::viewport::ViewportFrame;
use super::super::widgets::button::ButtonState;
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP, HIDE_SLACK};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::slider::{self, Slider};
use super::super::widgets::tab::Tab;
use super::super::widgets::window_frame::client_border;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameView, Notify, Rect, Resources, TextSource,
    Tree, Unit, ViewportId,
};
use super::{WINDOW_STYLE, add, button, label, open_vendor_frame};

/// `[GmView-Vendor-Big] Vendor = 287, 84, 450, 600, , 450, 600`.
pub const DEFAULT_RECT: Rect = Rect::new(287.0, 84.0, 450.0, 600.0);
/// … its `SizeMin`.
pub const MIN_SIZE: [Unit; 2] = [450.0, 600.0];
/// The page's tab.
pub const CAPTION: u32 = 0x40c;
/// The forms.
const FORM_EMPTY: &str = "VnGuildTabard-Empty";
const FORM_FULL: &str = "VnGuildTabard-Full";
const FORM_PATTERN: &str = "VnGuldTabardPattern";
const FORM_EMBLEM: &str = "VnGuildTabardEmblem";
const FORM_COLOUR: &str = "VnGuildTabardColor";
/// The full page's and the colour picker's forms on the mobile interface.
const FORM_FULL_MOBILE: &str = "VnGuildTabard-FullMobile";
const FORM_COLOUR_MOBILE: &str = "VnGuildTabardColorMobile";
/// On the mobile interface, the brightness slider's gap after the pattern
/// arrows and before the page's right edge (OURS).
const MOBILE_SLIDER_GAP: Unit = 10.0;
/// The help's text style on the full page.
const HELP_STYLE: u32 = 8;
/// The doll's 3D scene (Eden's number).
pub const TABARD_DOLL: ViewportId = ViewportId(0x2000);
/// The art buttons' sheet.
const ART: ImageList = ImageList {
    file: gt::BUTTON_ART,
    cell: [21, 21],
    sheet: [128, 64],
};
/// The emblem slots' art.
const SLOT_ART: ImageList = ImageList {
    file: gt::SLOT_ART,
    cell: [gt::SLOT_SIDE, gt::SLOT_SIDE],
    sheet: [256, 64],
};

/// Eden's own layout, for a run without the game's archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[VnGuildTabard-Empty] 360 70
* TxtHelp
32 . BtnCancel:110
[VnGuildTabard-Full] 360 520
32 TxtHelp
* Doll ColorPicker:200
21 Doll Doll+BtnZoom:21 ColorPicker:200
40 PatternPicker ColorPicker:200
148 EmblemPicker
26 Gold
32 . BtnAccept:110 BtnRandom:110 BtnCancel:110
[VnGuldTabardPattern] 110 40
13 TxtPattern
21 BtnLeftLarge:21 BtnLeft:21 BtnRight:21 BtnRightLarge:21
[VnGuildTabardEmblem] 64 64
* Emblems
[VnGuildTabardColor] 200 254
26 BtnEmblem
26 BtnPattern
26 BtnBackground
120 . ColorPick:120 .
32 . Brightness~:150 .
[VnGuildTabard-FullMobile] 740 330
24 Doll:250 TxtHelp Gold:130
96 Doll:250 ColorPicker:256 PatternPicker
* Doll:250 EmblemPicker
21 Doll:223 Doll+BtnZoom:21 EmblemPicker
32 . BtnAccept:110 BtnRandom:110 BtnCancel:110
[VnGuildTabardColorMobile] 256 96
28 ColorPick:96 BtnEmblem
28 ColorPick:96 BtnPattern
28 ColorPick:96 BtnBackground",
);

/// The full page's form: [`FORM_FULL_MOBILE`] on the mobile interface when
/// `forms` has it.
fn full_form(forms: &UiForms, mobile: bool) -> &'static str {
    if mobile && forms.form(FORM_FULL_MOBILE).is_some() {
        FORM_FULL_MOBILE
    } else {
        FORM_FULL
    }
}

/// The colour picker's form: [`FORM_COLOUR_MOBILE`] on the mobile interface
/// when `forms` has it.
fn colour_form(forms: &UiForms, mobile: bool) -> &'static str {
    if mobile && forms.form(FORM_COLOUR_MOBILE).is_some() {
        FORM_COLOUR_MOBILE
    } else {
        FORM_COLOUR
    }
}

/// What the page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabardView {
    /// The NPC's name.
    pub title: StringKey,
    /// The full page (a guild); else the empty one.
    pub full: bool,
    /// The design.
    pub design: GuildTabard,
    /// The price.
    pub price: u32,
    /// Accept is enabled.
    pub accept_enabled: bool,
    /// The emblem picker's selection.
    pub emblem: Option<u32>,
    /// The colour picker.
    pub colour: ColourPicker,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabardNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// Accept clicked while enabled.
    Accept,
    /// Random.
    Random,
    /// The zoom button.
    Zoom,
    /// A pattern picker arrow.
    Arrow(ArrowKind),
    /// An emblem slot pressed, with its index.
    Emblem(u32),
    /// A colour radio button.
    ColourTarget(ColourTarget),
    /// A colour swatch, with its index.
    Colour(u32),
    /// The brightness slider moved: its integer value.
    Brightness(u32),
    /// Cancel or the close box.
    Exit,
}

/// A tabard art button.
#[derive(Debug)]
pub struct ArtButton {
    kind: ArrowKind,
    state: ButtonState,
}

impl Control for ArtButton {
    fn kind(&self) -> &'static str {
        "tabard_art_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        ART.draw(
            gt::button_cell(self.kind, view.pressed),
            view.rect,
            view,
            out,
            res,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// The emblem slot: one emblem of the strip, 64 × 64. Its image list's
/// layers: 0 the backdrop, 1 the emblem, 2 the selection when selected, then
/// the frame on top.
#[derive(Debug)]
struct EmblemSlot {
    /// The emblem.
    index: u32,
    /// Selected.
    selected: bool,
    /// The emblem's texture is staged ([`TabardWindow::stage`]).
    staged: bool,
    /// Staging was tried (a file that will not load is not retried).
    tried: bool,
}

impl Control for EmblemSlot {
    fn kind(&self) -> &'static str {
        "tabard_emblem_slot"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        SLOT_ART.draw(gt::slot_cell::BACKDROP, r, view, out, res);
        if self.staged {
            skin::image(
                out,
                res,
                slot_key(self.index),
                None,
                r,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        if self.selected {
            SLOT_ART.draw(gt::slot_cell::SELECTED, r, view, out, res);
        }
        SLOT_ART.draw(gt::slot_cell::FRAME, r, view, out, res);
    }

    /// A press with button 0 picks the slot.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        (view.enabled && matches!(ev, FrameEvent::Press(_))).then_some(Notify::Activated(view.id))
    }
}

/// The emblem picker: a view (the bar along the bottom) over the slots.
#[derive(Debug)]
struct EmblemStrip {
    view: FrameId,
    /// Slot `i` is emblem `i`.
    slots: Vec<FrameId>,
    /// The selected emblem.
    selected: Option<u32>,
    /// Every slot's staging was tried.
    staged: bool,
}

impl EmblemStrip {
    /// Stages up to [`SLOTS_PER_STAGE`] slots' textures, those nearest the
    /// scroll position first.
    fn stage(&mut self, tree: &mut Tree, res: &mut Resources) {
        if self.staged {
            return;
        }
        let count = gt::valid_emblems();
        let pos = tree
            .control_mut::<ScrollView>(self.view)
            .map_or(0, |v| i64::from(v.pos()));
        let mut todo: Vec<(i64, FrameId)> = self
            .slots
            .iter()
            .filter_map(|&id| {
                let slot = tree.control_mut::<EmblemSlot>(id)?;
                if slot.tried {
                    return None;
                }
                let (col, _) = gt::slot_cell_at(slot.index, count);
                let x = i64::from(col).saturating_mul(i64::from(gt::SLOT_SIDE));
                Some((x.saturating_sub(pos).saturating_abs(), id))
            })
            .collect();
        if todo.is_empty() {
            self.staged = true;
            return;
        }
        todo.sort_unstable();
        for (_, id) in todo.into_iter().take(SLOTS_PER_STAGE) {
            let Some(slot) = tree.control_mut::<EmblemSlot>(id) else {
                continue;
            };
            slot.tried = true;
            let image = gt::slot_image(slot.index, |file| {
                res.pixels(file).map(|i| tabard::EmblemImage {
                    width: i.width,
                    height: i.height,
                    pixels: i.rgba.to_vec(),
                })
            });
            if let Some(image) = image {
                res.insert_image(UiImage {
                    file_id: slot_key(slot.index),
                    width: image.width,
                    height: image.height,
                    rgba: Arc::from(image.pixels),
                });
                slot.staged = true;
            }
        }
    }
}

/// The emblem slots' staged textures: this plus the emblem (above every
/// archive file id, below `tabard::UI_KEY_BASE`).
const SLOT_KEY_BASE: u32 = 0xE000_0000;
/// Slot textures staged per frame at most. **OURS**: the client loads every
/// slot's at create; Eden spreads the reads.
const SLOTS_PER_STAGE: usize = 16;

fn slot_key(index: u32) -> u32 {
    SLOT_KEY_BASE.saturating_add(index)
}

/// `part` moved into `body`, shrunk to it on an axis where it is larger.
fn inside(part: Rect, body: Rect) -> Rect {
    let width = part.w.min(body.w);
    let height = part.h.min(body.h);
    let left = part.x.min(body.x + body.w - width).max(body.x);
    let top = part.y.min(body.y + body.h - height).max(body.y);
    Rect::new(left, top, width, height)
}

/// A small count as frame units.
fn units(n: u32) -> Unit {
    Unit::from(u16::try_from(n).unwrap_or(u16::MAX))
}

/// The guild swatches' staged textures: this plus the packed colour (`<
/// 0x100`; above the emblem slots' keys, below `tabard::UI_KEY_BASE`).
const SWATCH_KEY_BASE: u32 = 0xE100_0000;

fn swatch_key(packed: u32) -> u32 {
    SWATCH_KEY_BASE.saturating_add(packed & 0xff)
}

/// The colour picker's frames.
#[derive(Debug)]
struct ColourFrames {
    /// The radio buttons, in order.
    radios: [(ColourTarget, FrameId); 3],
    pick: FrameId,
    slider: FrameId,
    /// [`ColourPicker::slider_sends`] last applied.
    slider_sends: u32,
    /// The packed colours whose swatch is staged.
    staged: BTreeSet<u32>,
    /// The packed colours on show ([`ColourPicker::swatches`]).
    swatches: [u32; gt::GUILD_COLOURS as usize],
}

impl ColourFrames {
    fn build(tree: &mut Tree, w: FrameId) -> Self {
        // Check-style buttons: the check glyph beside the label, one of the
        // three checked.
        let radios = ColourTarget::ALL.map(|t| {
            let id = add(
                tree,
                w,
                Box::new(CheckBox::new(
                    LabelText::client(t.text()),
                    TextSource::Authored(t.text()),
                    false,
                )),
            );
            (t, id)
        });
        // The shared swatch pick over the guild colours.
        let pick = add(
            tree,
            w,
            Box::new(SwatchPick::new(
                vec![swatch_key(0); gt::GUILD_COLOURS as usize],
                gt::PICK_ROWS,
            )),
        );
        let slider = add(tree, w, Box::new(Slider::new(0.0)));
        Self {
            radios,
            pick,
            slider,
            // Never a send count, so the first update sets the slider.
            slider_sends: u32::MAX,
            staged: BTreeSet::new(),
            swatches: [0; gt::GUILD_COLOURS as usize],
        }
    }

    /// The radios' checks, the swatches and, after a new send, the slider.
    fn update(&mut self, tree: &mut Tree, c: &ColourPicker) {
        for (t, id) in self.radios {
            if let Some(b) = tree.control_mut::<CheckBox>(id) {
                b.set_checked(t == c.current);
            }
        }
        let (swatches, checked) = c.swatches();
        self.swatches = swatches;
        if let Some(p) = tree.control_mut::<SwatchPick>(self.pick) {
            p.keys = swatches.iter().map(|&s| swatch_key(s)).collect();
            p.checked = Some(checked);
        }
        if self.slider_sends != c.slider_sends {
            self.slider_sends = c.slider_sends;
            if let Some(s) = tree.control_mut::<Slider>(self.slider) {
                s.set_value(gt::brightness_position(c.slider));
            }
        }
    }

    /// The swatches' textures for the colours on show.
    fn stage(&mut self, res: &mut Resources) {
        let todo: Vec<u32> = self
            .swatches
            .iter()
            .copied()
            .filter(|s| !self.staged.contains(s))
            .collect();
        if todo.is_empty() {
            return;
        }
        let Some(cell) = swatch::swatch_cell(res) else {
            return;
        };
        for packed in todo {
            let image = gt::swatch_image(packed, &cell, swatch::SWATCH_TEXELS);
            res.insert_image(UiImage {
                file_id: swatch_key(packed),
                width: image.width,
                height: image.height,
                rgba: Arc::from(image.pixels),
            });
            self.staged.insert(packed);
        }
    }

    /// A notify of the picker's.
    fn notify(&self, tree: &mut Tree, n: Notify) -> Option<TabardNotify> {
        match n {
            Notify::Selected { id, index } if id == self.pick => Some(TabardNotify::Colour(index)),
            Notify::Activated(id) if id == self.slider => {
                let t = tree.control_mut::<Slider>(id).map_or(0.0, |s| s.value());
                Some(TabardNotify::Brightness(gt::brightness_at(t)))
            }
            // A radio: a click on the checked one keeps it (the update re-checks
            // the current target).
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => self
                .radios
                .iter()
                .find(|&&(_, b)| b == id)
                .map(|&(t, _)| TabardNotify::ColourTarget(t)),
            _ => None,
        }
    }

    /// Places `VnGuildTabardColor` inside `picker` ([`colour_form`]), each kept
    /// inside the page's `body`.
    fn layout(&self, tree: &mut Tree, forms: &UiForms, picker: Rect, body: Rect) {
        let root = tree.scale().screen;
        let inner = [picker.w, picker.h];
        let form = colour_form(forms, tree.is_mobile());
        let put = |tree: &mut Tree, ctl: &'static str, id: FrameId, native: [Unit; 2]| {
            if let Some(r) = form_rect(forms, form, ctl, inner, native, root) {
                let r = Rect::new(picker.x + r.x, picker.y + r.y, r.w, r.h);
                tree.set_rect(id, inside(r, body));
            }
        };
        for (t, id) in self.radios {
            let name = match t {
                ColourTarget::Background => "BtnBackground",
                ColourTarget::Emblem => "BtnEmblem",
                ColourTarget::Pattern => "BtnPattern",
            };
            put(tree, name, id, [0.0; 2]);
        }
        put(tree, "ColorPick", self.pick, [0.0; 2]);
        put(
            tree,
            "Brightness",
            self.slider,
            slider::slider_native(0, gt::BRIGHTNESSES - 1),
        );
    }
}

/// The full page's frames.
#[derive(Debug)]
struct Full {
    /// `Doll`: a [`ViewportFrame`] on [`TABARD_DOLL`].
    doll: FrameId,
    zoom: FrameId,
    pattern_text: FrameId,
    arrows: [(ArrowKind, FrameId); 4],
    emblems: EmblemStrip,
    colours: ColourFrames,
    gold: FrameId,
    accept: FrameId,
    random: FrameId,
}

/// The open window.
#[derive(Debug)]
pub struct TabardWindow {
    /// The window.
    pub window: FrameId,
    tab: FrameId,
    /// The tab's native width, once measured (`super::measure_tabs`).
    tab_widths: Option<Vec<Unit>>,
    /// OURS: the body's view, scrolling sideways over [`Self::inner`] (its
    /// bar along the body's bottom).
    outer: FrameId,
    /// OURS: the up-and-down view inside [`Self::outer`] (the wheel's); the
    /// page's parts are its children, placed at the form's size where the
    /// body is smaller.
    inner: FrameId,
    /// The body at the window's minimum size: a smaller body scrolls (OURS).
    min_body: [Unit; 2],
    help: FrameId,
    cancel: FrameId,
    full: Option<Full>,
    /// The error box.
    error: Option<MsgBox>,
    /// The size the page was laid out at, and the archive's
    /// forms it opened with, to lay it out again after a grip drag.
    laid: super::super::window_styles::LaidSize,
    forms: Option<UiForms>,
}

impl TabardWindow {
    /// Opens the window at `GmView-Vendor-Big`'s place.
    #[must_use]
    pub fn open(tree: &mut Tree, forms_given: Option<&UiForms>, view: &TabardView) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        // On the mobile interface the page is its mobile form's size (OURS).
        let (default, min) = match PLAIN
            .or(forms_given, FORM_FULL)
            .form(FORM_FULL_MOBILE)
            .filter(|_| tree.is_mobile())
        {
            Some(form) => {
                let [w, h] = form.def_size.map(Unit::from);
                let s = [w + left + right, h + top + bottom];
                (Rect::new(DEFAULT_RECT.x, DEFAULT_RECT.y, s[0], s[1]), s)
            }
            None => (DEFAULT_RECT, MIN_SIZE),
        };
        let window = open_vendor_frame(tree, view.title, (default, min));
        let tab = add(
            tree,
            window,
            Box::new(Tab::new(
                LabelText::client(CAPTION),
                TextSource::Authored(CAPTION),
                true,
            )),
        );
        let outer = add(tree, window, Box::new(ScrollView::horizontal(0.0)));
        let inner = add(tree, outer, Box::new(ScrollView::new(0.0)));
        let help = label(tree, inner, StringKey::Id(text::HELP_EMPTY), 0);
        let cancel = button(tree, inner, super::text::EXIT);
        let mut out = Self {
            window,
            tab,
            tab_widths: None,
            outer,
            inner,
            min_body: [
                (min[0] - left - right).max(0.0),
                (min[1] - top - bottom).max(0.0),
            ],
            help,
            cancel,
            full: None,
            error: None,
            laid: super::super::window_styles::LaidSize::default(),
            forms: forms_given.filter(|f| f.form(FORM_FULL).is_some()).cloned(),
        };
        out.update(tree, forms_given, view);
        tree.raise_top_level(window);
        out
    }

    /// The full page's frames.
    fn build_full(&mut self, tree: &mut Tree) -> Full {
        let w = self.inner;
        let doll = add(tree, w, Box::new(ViewportFrame::new(TABARD_DOLL, true)));
        let art = |tree: &mut Tree, kind| {
            add(
                tree,
                w,
                Box::new(ArtButton {
                    kind,
                    state: ButtonState::default(),
                }),
            )
        };
        let zoom = art(tree, ArrowKind::Zoom);
        // The pattern caption is centred across.
        let pattern_text = label(tree, w, StringKey::Id(text::PATTERN), LayoutFlags::H_CENTRE);
        let arrows = [
            ArrowKind::LeftLarge,
            ArrowKind::Left,
            ArrowKind::Right,
            ArrowKind::RightLarge,
        ]
        .map(|k| (k, art(tree, k)));
        // The view, then one slot per valid emblem.
        let view = add(tree, w, Box::new(ScrollView::horizontal(0.0)));
        let slots = (0..gt::valid_emblems())
            .map(|index| {
                add(
                    tree,
                    view,
                    Box::new(EmblemSlot {
                        index,
                        selected: false,
                        staged: false,
                        tried: false,
                    }),
                )
            })
            .collect();
        let emblems = EmblemStrip {
            view,
            slots,
            selected: None,
            staged: false,
        };
        let colours = ColourFrames::build(tree, w);
        let gold = add(tree, w, Box::new(GoldDisplay::bare(0, None)));
        tree.set_mouse_enabled(gold, false);
        let accept = button(tree, w, text::ACCEPT);
        let random = button(tree, w, text::RANDOM);
        Full {
            doll,
            zoom,
            pattern_text,
            arrows,
            emblems,
            colours,
            gold,
            accept,
            random,
        }
    }

    /// Re-projects `view` and lays the page out.
    pub fn update(&mut self, tree: &mut Tree, forms_given: Option<&UiForms>, view: &TabardView) {
        if view.full && self.full.is_none() {
            let full = self.build_full(tree);
            self.full = Some(full);
            // The full page makes its own help, text style 8.
            tree.remove(self.help);
            self.help = add(
                tree,
                self.inner,
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(StringKey::Id(text::HELP))),
                    TextSource::Runtime,
                    HELP_STYLE,
                    0,
                    LayoutFlags(0),
                )),
            );
            tree.set_mouse_enabled(self.help, false);
        }
        if let Some(full) = &mut self.full {
            // A new selection or a click: the old slot unselected, the new one selected.
            let strip = &mut full.emblems;
            if strip.selected != view.emblem {
                for (index, on) in [(strip.selected, false), (view.emblem, true)] {
                    let slot = index
                        .and_then(|i| usize::try_from(i).ok())
                        .and_then(|i| strip.slots.get(i));
                    if let Some(s) = slot.and_then(|&s| tree.control_mut::<EmblemSlot>(s)) {
                        s.selected = on;
                    }
                }
                strip.selected = view.emblem;
            }
            full.colours.update(tree, &view.colour);
            if let Some(g) = tree.control_mut::<GoldDisplay>(full.gold) {
                g.set_amount(view.price);
            }
            tree.set_enabled(full.accept, view.accept_enabled);
        }
        self.layout(tree, forms_given);
    }

    /// The emblem slots' textures staged with the UI's art.
    pub fn stage(&mut self, tree: &mut Tree, res: &mut Resources) {
        // A grip drag lays the page out again.
        if self.laid.changed(tree, self.window) {
            self.layout(tree, self.forms.as_ref());
        }
        let body = self.body(tree);
        super::measure_tabs(tree, res, &[self.tab], &mut self.tab_widths, body);
        if let Some(full) = &mut self.full {
            full.emblems.stage(tree, res);
            full.colours.stage(res);
        }
    }

    /// The doll's scene and rect, while the full page is up.
    #[must_use]
    pub fn doll(&self, tree: &Tree) -> Option<(ViewportId, Rect)> {
        let full = self.full.as_ref()?;
        tree.abs_rect(full.doll).map(|r| (TABARD_DOLL, r))
    }

    /// The page's body: the client area under the tab.
    fn body(&self, tree: &Tree) -> Option<Rect> {
        // One page: no strip (`super::tab_body`).
        tree.rect(self.window).map(|f| super::tab_body(f, 1))
    }

    /// OURS: places the two views on `body` for a page that needs `def`: a
    /// bar shows on each axis it passes (the other's bar taken off);
    /// returns the page's scrolled size, the room the bars leave or `def`,
    /// whichever is larger.
    fn fit_views(&self, tree: &mut Tree, body: Rect, def: [Unit; 2]) -> [Unit; 2] {
        let gap = BAR_WIDTH + CONTENT_GAP;
        let less = |on: bool| if on { gap } else { 0.0 };
        // Each bar takes room from the other axis: twice reaches the fixed point.
        let (mut wide, mut tall) = (false, false);
        for _ in 0..2 {
            wide = def[0] > body.w - less(tall) + HIDE_SLACK;
            tall = def[1] > body.h - less(wide) + HIDE_SLACK;
        }
        let room = [body.w - less(tall), body.h - less(wide)];
        let size = [room[0].max(def[0]), room[1].max(def[1])];
        let inner_w = size[0] + less(tall);
        tree.set_rect(self.outer, body);
        if let Some(v) = tree.control_mut::<ScrollView>(self.outer) {
            v.set_content_width(inner_w);
            v.fit(body);
        }
        let inner = Rect::new(0.0, 0.0, inner_w, room[1].max(0.0));
        tree.set_rect(self.inner, inner);
        if let Some(v) = tree.control_mut::<ScrollView>(self.inner) {
            v.set_content_height(size[1]);
            v.fit(inner);
        }
        size
    }

    /// Places the parts by the page's form, the pattern picker's
    /// by its own.
    fn layout(&self, tree: &mut Tree, forms_given: Option<&UiForms>) {
        self.laid.note(tree, self.window);
        let Some(body) = self.body(tree) else {
            return;
        };
        let forms = PLAIN.or(forms_given, FORM_FULL);
        // The tab at its text width, as the trader's (the page's size,
        // `super::place_tabs`).
        super::place_tabs(tree, &[self.tab], body, self.tab_widths.as_deref());
        let root = tree.scale().screen;
        let form = if self.full.is_some() {
            full_form(forms, tree.is_mobile())
        } else {
            FORM_EMPTY
        };
        // OURS: the page is laid out at least at the form's size; a part
        // that then passes the page moves in. A body smaller than the one
        // at the window's minimum (the mobile form on a small screen)
        // scrolls the page instead.
        let def = forms
            .form(form)
            .map_or([0.0; 2], |f| f.def_size.map(Unit::from));
        let need = [def[0].min(self.min_body[0]), def[1].min(self.min_body[1])];
        let fitted = self.fit_views(tree, body, need);
        let size = [fitted[0].max(def[0]), fitted[1].max(def[1])];
        let body = Rect::new(0.0, 0.0, fitted[0], fitted[1]);
        let at = |r: Rect| inside(r, body);
        let place = |tree: &mut Tree, ctl: &'static str, id: FrameId| -> Option<Rect> {
            let r = form_rect(forms, form, ctl, size, [0.0; 2], root).map(at)?;
            tree.set_rect(id, r);
            Some(r)
        };
        place(tree, "TxtHelp", self.help);
        place(tree, "BtnCancel", self.cancel);
        let Some(full) = &self.full else {
            return;
        };
        place(tree, "Doll", full.doll);
        place(tree, "BtnZoom", full.zoom);
        place(tree, "Gold", full.gold);
        place(tree, "BtnAccept", full.accept);
        place(tree, "BtnRandom", full.random);
        if let Some(picker) = form_rect(forms, form, "ColorPicker", size, [0.0; 2], root).map(at) {
            full.colours.layout(tree, forms, picker, body);
        }
        let Some(picker) = form_rect(forms, form, "PatternPicker", size, [0.0; 2], root).map(at)
        else {
            return;
        };
        let inner = [picker.w, picker.h];
        let put = |tree: &mut Tree, ctl: &'static str, id: FrameId| {
            if let Some(r) = form_rect(forms, FORM_PATTERN, ctl, inner, [0.0; 2], root) {
                let r = Rect::new(picker.x + r.x, picker.y + r.y, r.w, r.h);
                tree.set_rect(id, inside(r, body));
            }
        };
        put(tree, "TxtPattern", full.pattern_text);
        let names = ["BtnLeftLarge", "BtnLeft", "BtnRight", "BtnRightLarge"];
        for ((_, id), name) in full.arrows.iter().zip(names) {
            put(tree, name, *id);
        }
        // OURS: the mobile form puts the brightness slider on the emblems;
        // it goes right of the pattern arrows instead, its top on theirs (under
        // the pattern's caption, over the emblems).
        if form == FORM_FULL_MOBILE
            && let Some(last) = full.arrows.last().and_then(|&(_, id)| tree.rect(id))
        {
            let h = slider::slider_native(0, gt::BRIGHTNESSES - 1)[1];
            let x = last.x + last.w + MOBILE_SLIDER_GAP;
            let w = (body.x + body.w - MOBILE_SLIDER_GAP - x).max(0.0);
            let y = last.y;
            tree.set_rect(full.colours.slider, Rect::new(x, y, w, h));
        }
        let Some(picker) = form_rect(forms, form, "EmblemPicker", size, [0.0; 2], root).map(at)
        else {
            return;
        };
        let strip = &full.emblems;
        let Some(r) = form_rect(
            forms,
            FORM_EMBLEM,
            "Emblems",
            [picker.w, picker.h],
            [0.0; 2],
            root,
        ) else {
            return;
        };
        let view = inside(Rect::new(picker.x + r.x, picker.y + r.y, r.w, r.h), body);
        tree.set_rect(strip.view, view);
        // Two rows of native-size slots; the
        // view's content sits at the bottom of the room above the bar.
        let count = gt::valid_emblems();
        let slot_side = units(gt::SLOT_SIDE);
        let Some(v) = tree.control_mut::<ScrollView>(strip.view) else {
            return;
        };
        v.set_content_width(units(gt::slot_columns(count)) * slot_side);
        v.fit(view);
        let view_room = v.content_rect(Rect::new(0.0, 0.0, view.w, view.h)).h;
        let top = (view_room - 2.0 * slot_side).max(0.0);
        for (i, &id) in (0..count).zip(&strip.slots) {
            let (col, row) = gt::slot_cell_at(i, count);
            let y = if row == 0 { top } else { top + slot_side };
            tree.set_rect(
                id,
                Rect::new(units(col) * slot_side, y, slot_side, slot_side),
            );
        }
    }

    /// Scrolls the selected slot to the view's left edge (clamped by the bar).
    /// The page calls it when it opens, when the selection is set and after Random.
    pub fn scroll_to_emblem(&self, tree: &mut Tree) {
        let Some(full) = &self.full else {
            return;
        };
        let Some(selected) = full.emblems.selected else {
            return;
        };
        let (col, _) = gt::slot_cell_at(selected, gt::valid_emblems());
        let x = col.saturating_mul(gt::SLOT_SIDE);
        let Some(rect) = tree.rect(full.emblems.view) else {
            return;
        };
        if let Some(v) = tree.control_mut::<ScrollView>(full.emblems.view) {
            v.fit(rect);
            v.set_pos(i32::try_from(x).unwrap_or(i32::MAX));
        }
    }

    /// The error box.
    pub fn show_error(&mut self, tree: &mut Tree, text: u32) {
        MsgBox::open_error(&mut self.error, tree, "GuildTabardError", text);
    }

    /// Accept.
    #[must_use]
    pub fn accept_button(&self) -> Option<FrameId> {
        self.full.as_ref().map(|f| f.accept)
    }

    /// A pattern arrow's button.
    #[must_use]
    pub fn arrow_button(&self, kind: ArrowKind) -> Option<FrameId> {
        self.full
            .as_ref()?
            .arrows
            .iter()
            .find(|&&(k, _)| k == kind)
            .map(|&(_, id)| id)
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> TabardNotify {
        if self.error.as_ref().is_some_and(|b| b.owns(n)) {
            MsgBox::close_in(&mut self.error, tree);
            return TabardNotify::Consumed;
        }
        if let Some(note) = self.full.as_ref().and_then(|f| f.colours.notify(tree, n)) {
            return note;
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => TabardNotify::Exit,
            Notify::Activated(id) if id == self.cancel => TabardNotify::Exit,
            Notify::Activated(id) => {
                let Some(full) = &self.full else {
                    return TabardNotify::Pass(n);
                };
                if id == full.accept {
                    return if tree.is_enabled(id) {
                        TabardNotify::Accept
                    } else {
                        TabardNotify::Consumed
                    };
                }
                if id == full.random {
                    return TabardNotify::Random;
                }
                if id == full.zoom {
                    return TabardNotify::Zoom;
                }
                if let Some(i) = full.emblems.slots.iter().position(|&s| s == id) {
                    return u32::try_from(i).map_or(TabardNotify::Consumed, TabardNotify::Emblem);
                }
                full.arrows
                    .iter()
                    .find(|&&(_, b)| b == id)
                    .map_or(TabardNotify::Pass(n), |&(k, _)| TabardNotify::Arrow(k))
            }
            _ => TabardNotify::Pass(n),
        }
    }

    /// Closes the window and its box.
    pub fn close(mut self, tree: &mut Tree) {
        MsgBox::close_in(&mut self.error, tree);
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::swatch_pick::pick_cell;

    fn tree() -> Tree {
        crate::game::test_support::tree([1280, 800])
    }

    fn view(full: bool) -> TabardView {
        TabardView {
            title: StringKey::Id(3),
            full,
            design: GuildTabard::default(),
            price: 1_000,
            accept_enabled: true,
            emblem: Some(40),
            colour: ColourPicker::default(),
        }
    }

    /// The parts' frame: the body's size at the scrolled views' origin
    /// (no bar shows where the body holds the form).
    fn page(w: &TabardWindow, t: &Tree) -> Rect {
        let body = w.body(t).expect("body");
        Rect::new(0.0, 0.0, body.w, body.h)
    }

    /// Eden's runtime images share one id space: an emblem slot, a guild
    /// swatch, a main window sheet, a hero portrait and a tabard never have
    /// the same id. **Fails if** two of the ranges meet: one picture then
    /// shows in the other's place.
    #[test]
    fn the_runtime_images_have_ids_of_their_own() {
        use crate::game::main_window::icons::{GLYPHS_KEY, SHEET_KEY};
        use eden_client::web_feeds::hero_portraits::image_id;
        let ranges = [
            (slot_key(0), slot_key(0xffff)),
            (swatch_key(0), swatch_key(0xff)),
            (SHEET_KEY, GLYPHS_KEY),
            (image_id(0), image_id(u32::MAX)),
            (tabard::UI_KEY_BASE, u32::MAX),
        ];
        for pair in ranges.windows(2) {
            assert!(pair[0].1 < pair[1].0, "{pair:x?}");
        }
    }

    /// `[VnGuildTabardColor]` in `ColorPicker`: the three radios one under
    /// the other, the pick under them with its 16 swatches square in four
    /// rows of four from its top-left (`min(w / 4, h)`), the slider last, at
    /// its native height. The emblem's radio is checked; a new send count moves
    /// the slider.
    #[test]
    fn the_colour_picker_places_and_maps_its_notifies() {
        let mut t = tree();
        let mut w = TabardWindow::open(&mut t, None, &view(true));
        let c = &w.full.as_ref().expect("full").colours;
        let r = |t: &Tree, id| t.rect(id).expect("placed");
        let [(bg_t, bg), (em_t, em), (pa_t, pa)] = c.radios;
        assert_eq!(
            (bg_t, em_t, pa_t),
            (
                ColourTarget::Background,
                ColourTarget::Emblem,
                ColourTarget::Pattern
            )
        );
        let pick = r(&t, c.pick);
        let slider = r(&t, c.slider);
        for (above, below) in [
            (r(&t, em), r(&t, pa)),
            (r(&t, pa), r(&t, bg)),
            (r(&t, bg), pick),
            (pick, slider),
        ] {
            assert!(above.bottom() <= below.y, "{above:?} over {below:?}");
        }
        let side = (pick.w / 4.0).min(pick.h);
        assert_eq!(
            pick_cell([pick.w, pick.h], 5, 16, 4),
            Rect::new(side, side, side, side)
        );
        assert_eq!(
            pick_cell([140.0, 70.0], 7, 8, 2).w,
            35.0,
            "char-create's 4 × 2"
        );
        // The layout leaves the slider's height to it.
        assert_eq!(slider.h, slider::slider_native(0, 1)[1]);
        let checked = |t: &mut Tree, id| t.control_mut::<CheckBox>(id).expect("radio").checked();
        assert!(checked(&mut t, em) && !checked(&mut t, bg) && !checked(&mut t, pa));
        let (pick_id, slider_id) = (c.pick, c.slider);
        assert_eq!(
            w.notify(&mut t, Notify::CheckedOn(pa)),
            TabardNotify::ColourTarget(ColourTarget::Pattern)
        );
        assert_eq!(
            w.notify(
                &mut t,
                Notify::Selected {
                    id: pick_id,
                    index: 9
                }
            ),
            TabardNotify::Colour(9)
        );
        let value = |t: &mut Tree| t.control_mut::<Slider>(slider_id).expect("slider").value();
        assert_eq!(
            value(&mut t),
            gt::brightness_position(gt::DEFAULT_BRIGHTNESS)
        );
        t.control_mut::<Slider>(slider_id)
            .expect("slider")
            .set_value(1.0);
        assert_eq!(
            w.notify(&mut t, Notify::Activated(slider_id)),
            TabardNotify::Brightness(15)
        );
        // The same send count: the slider keeps its own position.
        w.update(&mut t, None, &view(true));
        assert_eq!(value(&mut t), 1.0);
        let mut moved = view(true);
        moved.colour.select(ColourTarget::Background);
        w.update(&mut t, None, &moved);
        assert_eq!(
            value(&mut t),
            gt::brightness_position(gt::DEFAULT_BRIGHTNESS)
        );
        assert!(checked(&mut t, bg) && !checked(&mut t, em));
    }

    /// `[VnGuildTabardEmblem]` in `EmblemPicker`: the view fills the
    /// picker, which keeps to both sides, so it spans the page's width (not
    /// only the layout's), with room for two rows over its bar; slot 0 at its top
    /// left, slot `n / 2` under it, 64 apart; the selection is on and
    /// scrolled to the left edge; a press on a slot names its emblem. The
    /// emblem table is a made-up one (no exe is read here).
    #[test]
    fn the_emblem_strip_is_two_rows_and_selects() {
        eden_client::tabard::use_test_emblems();
        let mut t = tree();
        let mut w = TabardWindow::open(&mut t, None, &view(true));
        let body = page(&w, &t);
        let full = w.full.as_ref().expect("full");
        let strip = &full.emblems;
        let count = gt::valid_emblems();
        assert_eq!(strip.slots.len(), usize::try_from(count).expect("small"));
        let view_rect = t.rect(strip.view).expect("placed");
        let form = PLAIN.forms().form(FORM_FULL).expect("the form");
        assert!(body.w > Unit::from(form.def_size[0]), "a wider page");
        assert_eq!((view_rect.x, view_rect.w), (body.x, body.w));
        let r = |i: usize| t.rect(strip.slots[i]).expect("placed");
        assert_eq!(r(0), Rect::new(0.0, 0.0, 64.0, 64.0));
        assert_eq!(r(1).x, 64.0);
        let half = usize::try_from(count >> 1).expect("small");
        assert_eq!(r(half), Rect::new(0.0, 64.0, 64.0, 64.0));
        let selected: Vec<bool> = strip
            .slots
            .iter()
            .map(|&s| t.control_mut::<EmblemSlot>(s).expect("slot").selected)
            .collect();
        assert_eq!(selected.iter().filter(|&&s| s).count(), 1);
        assert!(selected[40]);
        let (view_id, slot) = (strip.view, strip.slots[7]);
        w.scroll_to_emblem(&mut t);
        assert_eq!(
            t.control_mut::<ScrollView>(view_id).expect("view").pos(),
            40 * 64
        );
        assert_eq!(
            w.notify(&mut t, Notify::Activated(slot)),
            TabardNotify::Emblem(7)
        );
        let mut moved = view(true);
        moved.emblem = Some(7);
        w.update(&mut t, None, &moved);
        let strip = &w.full.as_ref().expect("full").emblems;
        let on = |t: &mut Tree, i: usize| {
            t.control_mut::<EmblemSlot>(strip.slots[i])
                .expect("slot")
                .selected
        };
        assert!(on(&mut t, 7));
        assert!(!on(&mut t, 40));
    }

    /// `[VnGuildTabard-Full]`: Accept, Random and Cancel side by side along
    /// the bottom, the pattern arrows in a row under `TxtPattern`; the empty
    /// page has only the help and Cancel. A press maps to its action.
    #[test]
    #[allow(clippy::float_cmp, reason = "one row, placed at the same height")]
    fn the_full_page_places_by_its_form() {
        let mut t = tree();
        let mut w = TabardWindow::open(&mut t, None, &view(false));
        assert!(w.accept_button().is_none(), "empty page");
        w.update(&mut t, None, &view(true));
        let full = w.full.as_ref().expect("full");
        let r = |id| t.rect(id).expect("placed");
        let (accept, random, cancel) = (r(full.accept), r(full.random), r(w.cancel));
        assert!(accept.right() <= random.x && random.right() <= cancel.x);
        assert_eq!(accept.y, cancel.y);
        let (left, right) = (r(full.arrows[0].1), r(full.arrows[1].1));
        assert!(left.right() <= right.x && left.y == right.y);
        // The scene's rect: at the body's left under the help.
        let body = page(&w, &t);
        let doll = r(full.doll);
        assert!(doll.x == body.x && doll.y >= r(w.help).bottom());
        assert_eq!(w.doll(&t).map(|(scene, _)| scene), Some(TABARD_DOLL));
        assert!(left.y > r(full.pattern_text).y);
        let left = full.arrows[1].1;
        let accept_id = full.accept;
        assert_eq!(
            w.notify(&mut t, Notify::Activated(left)),
            TabardNotify::Arrow(ArrowKind::Left)
        );
        assert_eq!(
            w.notify(&mut t, Notify::Activated(accept_id)),
            TabardNotify::Accept
        );
        let cancel_id = w.cancel;
        assert_eq!(
            w.notify(&mut t, Notify::Activated(cancel_id)),
            TabardNotify::Exit
        );
    }

    /// On the mobile interface the page is its `[VnGuildTabard-FullMobile]`
    /// size and placed by it: the emblems beside the doll, not under it; the
    /// colour radios beside the pick (`[VnGuildTabardColorMobile]`).
    /// Fails if mobile places by `[VnGuildTabard-Full]`.
    #[test]
    fn the_mobile_page_places_by_the_mobile_forms() {
        let mut t = tree();
        t.set_mobile_places(&[]);
        let w = TabardWindow::open(&mut t, None, &view(true));
        let body = page(&w, &t);
        assert_eq!([body.w, body.h], mobile_size());
        let full = w.full.as_ref().expect("full");
        let r = |id| t.rect(id).expect("placed");
        let doll = r(full.doll);
        assert!(r(full.emblems.view).x >= doll.right(), "{doll:?}");
        let pick = r(full.colours.pick);
        assert!(r(full.colours.radios[1].1).x >= pick.right(), "{pick:?}");
    }

    /// The plain mobile page's size.
    fn mobile_size() -> [Unit; 2] {
        let form = PLAIN.forms().form(FORM_FULL_MOBILE).expect("the form");
        form.def_size.map(Unit::from)
    }

    /// The page is the window's only page: its lone tab hides and
    /// the page takes the whole client, the help at its top. Fails if
    /// `tab_body` keeps the strip for one page.
    #[test]
    fn its_lone_tab_hides() {
        let mut t = tree();
        let w = TabardWindow::open(&mut t, None, &view(true));
        assert!(!t.visible(w.tab));
        let [_, top, ..] = client_border(WINDOW_STYLE);
        let outer = t.rect(w.outer).expect("placed");
        assert!(
            (outer.y - top).abs() < 1e-3,
            "{outer:?} at the client's top {top}"
        );
    }

    /// Every part of the full page, in a fixed order.
    fn parts(w: &TabardWindow) -> Vec<FrameId> {
        let full = w.full.as_ref().expect("full");
        let mut parts = vec![
            w.help,
            w.cancel,
            full.doll,
            full.zoom,
            full.pattern_text,
            full.gold,
            full.accept,
            full.random,
            full.emblems.view,
            full.colours.pick,
            full.colours.slider,
        ];
        parts.extend(full.arrows.iter().map(|&(_, id)| id));
        parts.extend(full.colours.radios.iter().map(|&(_, id)| id));
        parts
    }

    /// OURS: on a screen smaller than the mobile form (the largest interface
    /// size on 1280x800 leaves about 591 x 369 units; here lower still) the
    /// page keeps the form's layout, every part where it stands when the
    /// body holds the form, and scrolls it both ways; a scroll moves the
    /// doll's scene with it.
    /// Fails if laid out at the body's size (the parts moved in).
    #[test]
    fn the_mobile_page_scrolls_on_a_small_screen() {
        let mut big = tree();
        big.set_mobile_places(&[]);
        let whole = TabardWindow::open(&mut big, None, &view(true));
        let mut t = tree();
        t.set_mobile_places(&[]);
        let mut w = TabardWindow::open(&mut t, None, &view(true));
        // The window as the screen there clamps it.
        t.set_rect(w.window, Rect::new(0.0, 0.0, 591.0, 330.0));
        w.update(&mut t, None, &view(true));
        let body = page(&w, &t);
        let [form_w, form_h] = mobile_size();
        assert!(body.w < form_w && body.h < form_h, "{body:?}");
        for (a, b) in parts(&w).into_iter().zip(parts(&whole)) {
            assert_eq!(t.rect(a), big.rect(b), "as on the whole form");
        }
        let (outer, inner) = (w.outer, w.inner);
        let mut bar = |id| {
            let v = t.control_mut::<ScrollView>(id).expect("view");
            let shown = v.bar().range().max > 0;
            v.set_pos(10);
            shown
        };
        assert!(bar(outer) && bar(inner), "both bars show");
        let doll = |t: &Tree, w: &TabardWindow| {
            let id = w.full.as_ref().expect("full").doll;
            t.abs_rect(id).expect("placed")
        };
        let (after, before) = (doll(&t, &w), doll(&big, &whole));
        let win = t.abs_rect(w.window).expect("window");
        let big_win = big.abs_rect(whole.window).expect("window");
        assert_eq!(
            (after.x - win.x, after.y - win.y),
            (before.x - big_win.x - 10.0, before.y - big_win.y - 10.0),
            "scrolled 10 each way"
        );
    }

    /// OURS: on the mobile interface the brightness slider sits right of the
    /// pattern arrows, on their row, at every UI size from small to larger: it
    /// meets no emblem, no button and no swatch, and is wide enough for its
    /// knob to travel.
    /// Fails if the slider keeps the mobile form's place (it lies on the emblems).
    #[test]
    fn the_mobile_slider_has_a_free_place() {
        use crate::game::scale::{ScaleInputs, UiScale, UiScaleLevel};
        use crate::game::widgets::slider::SLIDER_METRICS;
        let meets = |a: Rect, b: Rect| {
            a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        };
        for level in &UiScaleLevel::ALL[..4] {
            let mut t = Tree::new(UiScale::new(
                ScaleInputs::desktop(*level),
                &crate::game::test_support::heights(),
                [1280, 800],
            ));
            t.set_mobile_places(&[]);
            let w = TabardWindow::open(&mut t, None, &view(true));
            let full = w.full.as_ref().expect("full");
            let r = |id| t.rect(id).expect("placed");
            let slider = r(full.colours.slider);
            assert!(slider.w >= 3.0 * SLIDER_METRICS[2], "{level:?}: {slider:?}");
            let mut others = vec![
                r(full.emblems.view),
                r(full.colours.pick),
                r(full.zoom),
                r(full.accept),
                r(full.random),
                r(w.cancel),
                r(full.pattern_text),
                r(full.gold),
            ];
            others.extend(full.arrows.iter().map(|&(_, id)| r(id)));
            others.extend(full.colours.radios.iter().map(|&(_, id)| r(id)));
            for o in others {
                assert!(!meets(slider, o), "{level:?}: {slider:?} meets {o:?}");
            }
        }
    }
}
