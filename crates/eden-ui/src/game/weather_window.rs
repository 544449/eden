//! GWToolbox's weather settings as a window
//! (`Modules/WeatherModule.cpp` d67747b9b `DrawSettingsInternal` 1393-1600):
//! the conditions with every setting (Enabled, Name, Type, Density, Range,
//! Height, Drop size, Fall speed, Wind tilt, the camera boxes, Drift, Floor
//! decal and its chance, Tint, Overcast and its tint, Cloud cover and its
//! band, Sounds, Sound interval, 3D), "Duplicate", "Remove condition", "Add
//! condition", "Reset to defaults"; then each climate's entries (a condition
//! and its chance), "Add condition", "Remove", "Clear weather: x %",
//! "Remove climate" and "Add climate"; "Automatic weather (follow map
//! climate)" and the shown climate's force tickbox (1537-1557), the latter
//! disabled while the former is on.
//!
//! **OURS**, recorded: GWToolbox's panel is `ImGui` (no client form), so the
//! window is built from the client's controls as Eden's other GWToolbox
//! windows are (`agent_appearance_window`): a drop list picks the condition
//! and the climate (GWToolbox lists them as collapsing headers); numbers are
//! typed boxes (GWToolbox's drags); the sounds are one box of hex file ids
//! (GWToolbox: a row per sound with Test and Remove). The fields are the
//! host's ([`FieldRow`](crate::game::weather_window::FieldRow)): this window only shows and reports them.
//!
//! Source: layout and labels from GWToolbox++ `WeatherModule.cpp`.

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;

use super::form::{Grow, Placed};
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::colour_pick::{self, ColourButton, HexFormat};
use super::widgets::drop_list::{self, DropList};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border};
use super::{Control, FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenWeatherEditor";
/// The window's style word: a caption and a close box.
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// The client width (**OURS**).
pub const WIDTH: Unit = 620.0;
/// The client height shown before the body scrolls (**OURS**).
pub const HEIGHT: Unit = 640.0;
/// A form row (`super::form`: a button's native height at the default
/// scale) and the step between rows (the drawn bodies `GAP` apart).
const LINE_H: Unit = 32.0;
const GAP: Unit = super::form::ROW_GAP;
const PITCH: Unit = LINE_H + super::form::BUTTON_STACK_GAP;
/// The label column (**OURS**).
const LABEL_W: Unit = 210.0;
/// An entry row's chance box and Remove button (**OURS**).
const CHANCE_W: Unit = 90.0;
const REMOVE_W: Unit = 110.0;
/// The least of the body shown on a small screen.
const MIN_VISIBLE: Unit = 200.0;
/// A typed box's most characters (`InputText("Name", c.name, 32)`).
const TEXT_CHARS: u32 = 64;

/// What a field's control is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A typed box (a number or a name).
    Text,
    /// A check box (its label is the box's).
    Check,
    /// A drop list of these items.
    Pick(&'static [EdenText]),
    /// A colour field (`0xAARRGGBB`).
    Colour,
}

/// A field's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A typed box's text.
    Text(String),
    /// A check box.
    On(bool),
    /// A drop list's row.
    Pick(usize),
    /// A colour, `0xAARRGGBB`.
    Colour(u32),
}

/// One field of the selected condition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldRow {
    /// Its label.
    pub label: EdenText,
    /// Its control.
    pub kind: Kind,
    /// Its value.
    pub value: Value,
}

/// One entry of the selected climate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryRow {
    /// The condition's row in [`EditorView::conditions`].
    pub condition: usize,
    /// The chance as typed (percent).
    pub chance: String,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct EditorView {
    /// Every condition's name.
    pub conditions: Vec<String>,
    /// The condition shown.
    pub selected: usize,
    /// It is the one showing now (its `active` tickbox, 1399).
    pub active: bool,
    /// …and that tickbox can be ticked: automatic weather is off and the
    /// condition is enabled (1398).
    pub active_enabled: bool,
    /// Its fields, in GWToolbox's order.
    pub fields: Vec<FieldRow>,
    /// Every climate table's climate name.
    pub climates: Vec<String>,
    /// The climate shown.
    pub climate: usize,
    /// "Automatic weather (follow map climate)" (1537).
    pub follow: bool,
    /// "Hide the game's own rain and snow".
    pub hide_map_own: bool,
    /// The shown climate is the forced one (its tickbox, 1553).
    pub forced: bool,
    /// Its entries.
    pub entries: Vec<EntryRow>,
    /// "Clear weather: x %" for it, tenths of a percent.
    pub clear: u32,
    /// The climates without a table ("Add climate"'s list).
    pub addable: Vec<String>,
}

/// [`EditorView::shape`]'s parts: the conditions, the selection, the
/// fields, the climates, the climate, the entries, the entries' names.
type Shape = (
    usize,
    usize,
    Vec<(EdenText, Kind)>,
    Vec<String>,
    usize,
    usize,
    Vec<String>,
);

impl EditorView {
    /// The parts a rebuild depends on (a typed value does not rebuild).
    fn shape(&self) -> Shape {
        (
            self.conditions.len(),
            self.selected,
            self.fields.iter().map(|f| (f.label, f.kind)).collect(),
            self.climates.clone(),
            self.climate,
            self.entries.len(),
            self.addable.clone(),
        )
    }
}

/// What a press or an edit asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorAction {
    /// The close box.
    Closed,
    /// A condition picked.
    Select(usize),
    /// "Add condition".
    AddCondition,
    /// "Duplicate".
    Duplicate,
    /// "Remove condition".
    Remove,
    /// "Reset to defaults".
    Reset,
    /// Field `.0` of the selected condition set (a colour: its hex text).
    Field(usize, Value),
    /// A climate picked.
    Climate(usize),
    /// "Add climate": [`EditorView::addable`] row `.0`.
    AddClimate(usize),
    /// "Remove climate".
    RemoveClimate,
    /// Entry `.0`'s condition set to row `.1`.
    EntryCondition(usize, usize),
    /// Entry `.0`'s chance typed.
    EntryChance(usize, String),
    /// The climate's "Add condition".
    AddEntry,
    /// Entry `.0`'s "Remove".
    RemoveEntry(usize),
    /// The shown condition's `active` tickbox ticked or not: it shows
    /// now, or the weather clears.
    Active(bool),
    /// "Automatic weather (follow map climate)" ticked or not.
    Follow(bool),
    /// "Hide the game's own rain and snow" ticked or not.
    HideMapOwn(bool),
    /// The shown climate's force tickbox ticked or not.
    Force(bool),
}

fn plain(text: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(text))
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The body's frames by what they report.
#[derive(Debug, Default)]
struct Parts {
    /// Every frame in the body, where it lies at the opening width
    /// (removed on a rebuild; [`WeatherEditor::relayout`] moves them).
    all: Vec<Placed>,
    conditions: Option<FrameId>,
    add: Option<FrameId>,
    duplicate: Option<FrameId>,
    remove: Option<FrameId>,
    reset: Option<FrameId>,
    active: Option<FrameId>,
    /// Each field's control (a colour: its field), and a colour's hex edit.
    fields: Vec<(FrameId, Option<FrameId>)>,
    climates: Option<FrameId>,
    follow: Option<FrameId>,
    hide_map_own: Option<FrameId>,
    force: Option<FrameId>,
    add_climate: Option<FrameId>,
    remove_climate: Option<FrameId>,
    /// Each entry's drop list, chance box and Remove.
    entries: Vec<[FrameId; 3]>,
    add_entry: Option<FrameId>,
    clear: Option<FrameId>,
}

/// The open window.
#[derive(Debug)]
pub struct WeatherEditor {
    /// The window.
    pub window: FrameId,
    /// The scrolled body.
    body: FrameId,
    parts: Parts,
    view: EditorView,
    /// The client width it opened at, the rows' design width.
    design_w: Unit,
    /// How much wider the rows were last laid.
    laid: Option<Unit>,
    /// The screen it was cut to, units.
    screen: [Unit; 2],
}

/// Adds `c` at `r` in `body`, kept in `all` with how it widens.
fn put(
    tree: &mut Tree,
    (all, grow): (&mut Vec<Placed>, Grow),
    body: FrameId,
    r: Rect,
    c: Box<dyn Control>,
) -> FrameId {
    let id = tree.add(body, FrameSpec::new(r, c));
    all.push((id, r, grow));
    id
}

/// The body's height for `view`, units.
#[allow(clippy::cast_precision_loss, reason = "a few dozen rows")]
fn body_height(view: &EditorView) -> Unit {
    // The condition bar, the buttons, the active box, the map's own weather's
    // box, the fields, the climates' header,
    // follow box, bar and force box, the entries, their "Add condition", the
    // clear line, Add climate.
    let rows = 4usize
        .saturating_add(view.fields.len())
        .saturating_add(4)
        .saturating_add(view.entries.len())
        .saturating_add(3);
    GAP.mul_add(2.0, rows as Unit * PITCH)
}

impl WeatherEditor {
    /// Opens it over `view`, centred, cut to the screen (its body scrolls).
    pub fn open(tree: &mut Tree, view: &EditorView) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let visible = [
            WIDTH.min((screen.w - left - right).max(MIN_VISIBLE)),
            HEIGHT.min((screen.h - top - bottom).max(MIN_VISIBLE)),
        ];
        let (w, h) = (left + visible[0] + right, top + visible[1] + bottom);
        let rect = Rect::new(
            ((screen.w - w) * 0.5).max(0.0),
            ((screen.h - h) * 0.5).max(0.0),
            w,
            h,
        );
        // A GWToolbox window: it resizes both ways; the least width is the
        // rows' design width, the one it opens at.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(EdenText::WeatherEditorTitle),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [w, top + MIN_VISIBLE.min(visible[1]) + bottom],
            FRAME_NAME,
        );
        tree.set_toolbox_look(window);
        // Anchored to every edge: the body follows a resize and scrolls.
        let outer = Rect::new(0.0, 0.0, visible[0], visible[1]);
        let mut scroll = ScrollView::new(body_height(view));
        scroll.fit(outer);
        let body = tree.add_anchored(
            window,
            FrameSpec::new(outer, Box::new(scroll)),
            super::layout::frame_flags::LEFT
                | super::layout::frame_flags::RIGHT
                | super::layout::frame_flags::TOP
                | super::layout::frame_flags::BOTTOM,
        );
        tree.set_wheel_catch(body, true);
        tree.raise_top_level(window);
        let mut e = Self {
            window,
            body,
            parts: Parts::default(),
            view: view.clone(),
            design_w: visible[0],
            laid: None,
            screen: [screen.w, screen.h],
        };
        e.build(tree);
        // After the body: it is anchored against the first size.
        super::toolbox::place(tree, window, super::toolbox::key::WEATHER);
        e.relayout(tree);
        e
    }

    /// Shows `view`: a new shape rebuilds the body; otherwise each control
    /// takes its value (a typed box only when its text differs).
    pub fn update(&mut self, tree: &mut Tree, view: &EditorView) {
        if *view == self.view {
            return;
        }
        let rebuild = view.shape() != self.view.shape();
        // A renamed condition keeps the shape (its count), so the lists that
        // name the conditions take the new names here.
        let renamed = view.conditions != self.view.conditions;
        self.view = view.clone();
        if rebuild {
            for (id, ..) in std::mem::take(&mut self.parts.all) {
                tree.remove(id);
            }
            self.parts = Parts::default();
            if let Some(s) = tree.control_mut::<ScrollView>(self.body) {
                s.set_content_height(body_height(view));
            }
            self.build(tree);
        } else {
            if renamed {
                self.rename_conditions(tree);
            }
            self.fill(tree);
        }
    }

    /// The "Weather conditions" list and every entry's list take the
    /// conditions' names, each keeping its pick.
    fn rename_conditions(&self, tree: &mut Tree) {
        let names: Vec<LabelText> = self.view.conditions.iter().map(|n| plain(n)).collect();
        let picks = self.parts.conditions.map(|id| (id, self.view.selected));
        let entries = self
            .parts
            .entries
            .iter()
            .zip(&self.view.entries)
            .map(|(ids, e)| (ids[0], e.condition));
        for (id, at) in picks.into_iter().chain(entries) {
            if let Some(d) = tree.control_mut::<DropList>(id) {
                d.set_items(names.clone(), at);
            }
        }
    }

    /// The rows at the window's width: GWToolbox's fields are a share of
    /// theirs; a climate's entries keep their width, as its 160 and 110.
    /// [`Self::refit`] calls it each frame; nothing moves until the width
    /// changes.
    pub fn relayout(&mut self, tree: &mut Tree) {
        let Some(c) = super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let extra = (c.w - self.design_w).max(0.0);
        if self.laid != Some(extra) {
            self.laid = Some(extra);
            super::form::lay(tree, &self.parts.all, extra);
        }
    }

    #[allow(clippy::too_many_lines, reason = "one window's rows, top to bottom")]
    #[allow(clippy::many_single_char_names, reason = "the rows' x, y, w, h")]
    fn build(&mut self, tree: &mut Tree) {
        let body = self.body;
        let view = self.view.clone();
        let w = (self.design_w - BAR_WIDTH - CONTENT_GAP - 2.0 * GAP).max(LABEL_W);
        let (x0, fx) = (GAP, GAP + LABEL_W);
        let fw = (w - LABEL_W).max(LINE_H);
        let mut parts = Parts::default();
        let label = |text: LabelText| -> Box<dyn Control> {
            Box::new(Label::new(
                text,
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            ))
        };
        let button = |text: EdenText| -> Box<dyn Control> {
            Box::new(Button::new(
                LabelText::eden(text),
                TextSource::Runtime,
                ButtonSkin::Standard,
            ))
        };
        let names: Vec<LabelText> = view.conditions.iter().map(|n| plain(n)).collect();
        let mut y = GAP;
        // "Weather conditions": the picked condition.
        let l = put(
            tree,
            (&mut parts.all, Grow::Keep),
            body,
            Rect::new(x0, y, LABEL_W, LINE_H),
            label(LabelText::eden(EdenText::WeatherEditorCondition)),
        );
        tree.set_mouse_enabled(l, false);
        parts.conditions = Some(put(
            tree,
            (&mut parts.all, Grow::Fill),
            body,
            Rect::new(fx, y, fw, LINE_H),
            Box::new(DropList::new(
                names.clone(),
                TextSource::Runtime,
                view.selected,
            )),
        ));
        y += PITCH;
        let quarter = (w - 3.0 * GAP) * 0.25;
        let mut x = x0;
        for (slot, text) in [
            EdenText::WeatherEditorAddCondition,
            EdenText::WeatherEditorDuplicate,
            EdenText::WeatherEditorRemove,
            EdenText::WeatherEditorReset,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, t)| (u8::try_from(i).unwrap_or(0), t))
        {
            let id = put(
                tree,
                (&mut parts.all, Grow::Share { at: slot, of: 4 }),
                body,
                Rect::new(x, y, quarter, LINE_H),
                button(text),
            );
            match slot {
                0 => parts.add = Some(id),
                1 => parts.duplicate = Some(id),
                2 => parts.remove = Some(id),
                _ => parts.reset = Some(id),
            }
            x += quarter + GAP;
        }
        y += PITCH;
        // The shown condition's `active` tickbox (1399), greyed while
        // automatic weather owns it or the condition is disabled.
        let active = put(
            tree,
            (&mut parts.all, Grow::Fill),
            body,
            Rect::new(x0, y, w, LINE_H),
            Box::new(CheckBox::new(
                LabelText::eden(EdenText::WeatherEditorActive),
                TextSource::Runtime,
                view.active,
            )),
        );
        tree.set_enabled(active, view.active_enabled);
        parts.active = Some(active);
        y += PITCH;
        parts.hide_map_own = Some(put(
            tree,
            (&mut parts.all, Grow::Fill),
            body,
            Rect::new(x0, y, w, LINE_H),
            Box::new(CheckBox::new(
                LabelText::eden(EdenText::OptionsWeatherHideMapOwn),
                TextSource::Runtime,
                view.hide_map_own,
            )),
        ));
        y += PITCH;
        for f in &view.fields {
            let row = Rect::new(fx, y, fw, LINE_H);
            let ids = match f.kind {
                Kind::Check => {
                    let on = matches!(f.value, Value::On(true));
                    let id = put(
                        tree,
                        (&mut parts.all, Grow::Fill),
                        body,
                        Rect::new(x0, y, w, LINE_H),
                        Box::new(CheckBox::new(
                            LabelText::eden(f.label),
                            TextSource::Runtime,
                            on,
                        )),
                    );
                    (id, None)
                }
                Kind::Pick(items) => {
                    let l = put(
                        tree,
                        (&mut parts.all, Grow::Keep),
                        body,
                        Rect::new(x0, y, LABEL_W, LINE_H),
                        label(LabelText::eden(f.label)),
                    );
                    tree.set_mouse_enabled(l, false);
                    let at = match f.value {
                        Value::Pick(i) => i,
                        _ => 0,
                    };
                    let items: Vec<LabelText> = items.iter().map(|&t| LabelText::eden(t)).collect();
                    let id = put(
                        tree,
                        (&mut parts.all, Grow::Fill),
                        body,
                        row,
                        Box::new(DropList::new(items, TextSource::Runtime, at)),
                    );
                    (id, None)
                }
                Kind::Colour => {
                    let l = put(
                        tree,
                        (&mut parts.all, Grow::Keep),
                        body,
                        Rect::new(x0, y, LABEL_W, LINE_H),
                        label(LabelText::eden(f.label)),
                    );
                    tree.set_mouse_enabled(l, false);
                    let v = match f.value {
                        Value::Colour(c) => c,
                        _ => 0,
                    };
                    let field = colour_pick::add_field(tree, body, row, v, HexFormat::Word);
                    parts.all.push((field, row, Grow::Fill));
                    let edit = tree
                        .control_mut::<ColourButton>(field)
                        .and_then(|b| b.hex())
                        .map(|(e, _)| e);
                    (field, edit)
                }
                Kind::Text => {
                    let l = put(
                        tree,
                        (&mut parts.all, Grow::Keep),
                        body,
                        Rect::new(x0, y, LABEL_W, LINE_H),
                        label(LabelText::eden(f.label)),
                    );
                    tree.set_mouse_enabled(l, false);
                    let mut b = EditBox::new();
                    b.set_max_char_count(TEXT_CHARS);
                    if let Value::Text(t) = &f.value {
                        let _ = b.set_text(&units(t));
                    }
                    let id = put(
                        tree,
                        (&mut parts.all, Grow::Fill),
                        body,
                        super::toolbox::edit_beside_button(row, row),
                        Box::new(b),
                    );
                    (id, None)
                }
            };
            parts.fields.push(ids);
            y += PITCH;
        }
        // "Climates".
        let h = put(
            tree,
            (&mut parts.all, Grow::Fill),
            body,
            Rect::new(x0, y, w, LINE_H),
            Box::new(Label::new(
                LabelText::eden(EdenText::OptionsWeatherClimatesHeader),
                TextSource::Runtime,
                super::options::HEADER_STYLE,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            )),
        );
        tree.set_mouse_enabled(h, false);
        y += PITCH;
        parts.follow = Some(put(
            tree,
            (&mut parts.all, Grow::Fill),
            body,
            Rect::new(x0, y, w, LINE_H),
            Box::new(CheckBox::new(
                LabelText::eden(EdenText::OptionsWeatherAuto),
                TextSource::Runtime,
                view.follow,
            )),
        ));
        y += PITCH;
        let climates: Vec<LabelText> = view.climates.iter().map(|n| plain(n)).collect();
        let half = (w - GAP) * 0.5;
        if !climates.is_empty() {
            parts.climates = Some(put(
                tree,
                (&mut parts.all, Grow::Share { at: 0, of: 2 }),
                body,
                Rect::new(x0, y, half, LINE_H),
                Box::new(DropList::new(climates, TextSource::Runtime, view.climate)),
            ));
            parts.remove_climate = Some(put(
                tree,
                (&mut parts.all, Grow::Share { at: 1, of: 2 }),
                body,
                Rect::new(x0 + half + GAP, y, half, LINE_H),
                button(EdenText::WeatherEditorRemoveClimate),
            ));
            let force = put(
                tree,
                (&mut parts.all, Grow::Fill),
                body,
                Rect::new(x0, y + PITCH, w, LINE_H),
                Box::new(CheckBox::new(
                    LabelText::eden(EdenText::WeatherEditorForce),
                    TextSource::Runtime,
                    view.forced,
                )),
            );
            tree.set_enabled(force, !view.follow);
            parts.force = Some(force);
        }
        y += 2.0 * PITCH;
        let list_w = (w - CHANCE_W - REMOVE_W - 2.0 * GAP).max(LINE_H);
        for (i, e) in view.entries.iter().enumerate() {
            let list = put(
                tree,
                (&mut parts.all, Grow::Keep),
                body,
                Rect::new(x0, y, list_w, LINE_H),
                Box::new(DropList::new(
                    names.clone(),
                    TextSource::Runtime,
                    e.condition,
                )),
            );
            let mut b = EditBox::new();
            b.set_max_char_count(8);
            let _ = b.set_text(&units(&e.chance));
            let cx = x0 + list_w + GAP;
            let row = Rect::new(cx, y, CHANCE_W, LINE_H);
            let chance = put(
                tree,
                (&mut parts.all, Grow::Keep),
                body,
                super::toolbox::edit_beside_button(row, row),
                Box::new(b),
            );
            let remove = put(
                tree,
                (&mut parts.all, Grow::Keep),
                body,
                Rect::new(cx + CHANCE_W + GAP, y, REMOVE_W, LINE_H),
                button(EdenText::WeatherEditorRemoveEntry),
            );
            parts.entries.push([list, chance, remove]);
            let _ = i;
            y += PITCH;
        }
        if !view.climates.is_empty() {
            parts.add_entry = Some(put(
                tree,
                (&mut parts.all, Grow::Share { at: 0, of: 2 }),
                body,
                Rect::new(x0, y, half, LINE_H),
                button(EdenText::WeatherEditorAddCondition),
            ));
        }
        y += PITCH;
        let mut clear =
            super::options::values::ValueText::new(super::options::values::ValueUnit::Clear);
        clear.set(view.clear);
        parts.clear = Some(put(
            tree,
            (&mut parts.all, Grow::Fill),
            body,
            Rect::new(x0, y, w, LINE_H),
            Box::new(clear),
        ));
        if let Some(c) = parts.clear {
            tree.set_mouse_enabled(c, false);
        }
        y += PITCH;
        if !view.addable.is_empty() {
            let items: Vec<LabelText> =
                std::iter::once(LabelText::eden(EdenText::WeatherEditorAddClimate))
                    .chain(view.addable.iter().map(|n| plain(n)))
                    .collect();
            parts.add_climate = Some(put(
                tree,
                (&mut parts.all, Grow::Share { at: 0, of: 2 }),
                body,
                Rect::new(x0, y, half, LINE_H),
                Box::new(DropList::new(items, TextSource::Runtime, 0)),
            ));
        }
        self.parts = parts;
        self.laid = None;
        self.relayout(tree);
    }

    /// Whether `id` is one of the body's frames.
    fn has(&self, id: FrameId) -> bool {
        self.parts.all.iter().any(|f| f.0 == id)
    }

    /// Each control takes the view's value.
    fn fill(&self, tree: &mut Tree) {
        let boxes = [
            (self.parts.active, self.view.active),
            (self.parts.follow, self.view.follow),
            (self.parts.hide_map_own, self.view.hide_map_own),
            (self.parts.force, self.view.forced),
        ];
        for (id, on) in boxes {
            if let Some(c) = id.and_then(|id| tree.control_mut::<CheckBox>(id)) {
                c.set_checked(on);
            }
        }
        if let Some(force) = self.parts.force {
            tree.set_enabled(force, !self.view.follow);
        }
        if let Some(active) = self.parts.active {
            tree.set_enabled(active, self.view.active_enabled);
        }
        if let Some(c) = self
            .parts
            .clear
            .and_then(|id| tree.control_mut::<super::options::values::ValueText>(id))
        {
            c.set(self.view.clear);
        }
        if let Some(d) = self
            .parts
            .conditions
            .and_then(|id| tree.control_mut::<DropList>(id))
        {
            d.set_selected(self.view.selected);
        }
        for (f, &(id, _)) in self.view.fields.iter().zip(&self.parts.fields) {
            match &f.value {
                Value::On(on) => {
                    if let Some(c) = tree.control_mut::<CheckBox>(id) {
                        c.set_checked(*on);
                    }
                }
                Value::Pick(i) => {
                    if let Some(d) = tree.control_mut::<DropList>(id) {
                        d.set_selected(*i);
                    }
                }
                Value::Colour(c) => colour_pick::set_field(tree, id, *c),
                Value::Text(t) => {
                    if let Some(b) = tree.control_mut::<EditBox>(id)
                        && String::from_utf16_lossy(b.typed_units()) != *t
                    {
                        let _ = b.set_text(&units(t));
                    }
                }
            }
        }
        for (e, ids) in self.view.entries.iter().zip(&self.parts.entries) {
            let [list, chance, _] = *ids;
            if let Some(d) = tree.control_mut::<DropList>(list) {
                d.set_selected(e.condition);
            }
            if let Some(b) = tree.control_mut::<EditBox>(chance)
                && String::from_utf16_lossy(b.typed_units()) != e.chance
            {
                let _ = b.set_text(&units(&e.chance));
            }
        }
    }

    /// The drop list `n` picked a row of (its own or its popup's), with the
    /// row.
    fn picked(&self, tree: &mut Tree, n: Notify) -> Option<(FrameId, usize)> {
        let Notify::Activated(id) = n else {
            return None;
        };
        let lists = self
            .parts
            .conditions
            .into_iter()
            .chain(self.parts.climates)
            .chain(self.parts.add_climate)
            .chain(self.parts.fields.iter().map(|&(f, _)| f))
            .chain(self.parts.entries.iter().map(|e| e[0]));
        for list in lists {
            let owns = id == list
                || tree
                    .control_mut::<drop_list::DropListPopup>(id)
                    .is_some_and(|p| p.owner() == list);
            if !owns || tree.control_mut::<DropList>(list).is_none() {
                continue;
            }
            let Some(Notify::Activated(owner)) = drop_list::route(tree, n) else {
                return None;
            };
            let row = tree.control_mut::<DropList>(owner).map(|d| d.selected())?;
            return Some((owner, row));
        }
        None
    }

    /// Whether `n` is one of its parts' (a colour popup or a drop list's
    /// popup included).
    pub fn owns(&self, tree: &mut Tree, n: Notify) -> bool {
        if colour_pick::owned_by(tree, n, self.window) {
            return true;
        }
        let (Notify::Activated(id)
        | Notify::EditChanged(id)
        | Notify::CheckedOn(id)
        | Notify::CheckedOff(id)
        | Notify::CloseClicked(id)) = n
        else {
            return false;
        };
        id == self.window
            || self.has(id)
            || self.parts.fields.iter().any(|&(_, e)| e == Some(id))
            || tree
                .control_mut::<drop_list::DropListPopup>(id)
                .is_some_and(|p| self.has(p.owner()))
    }

    /// A notify on its parts.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<EditorAction> {
        let text = |tree: &mut Tree, f: FrameId| {
            tree.control_mut::<EditBox>(f)
                .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
        };
        // A colour field's pick or typed colour answers as its hex edit.
        let n = if colour_pick::owned_by(tree, n, self.window) {
            match colour_pick::route(tree, n)? {
                Notify::Activated(f) => self
                    .parts
                    .fields
                    .iter()
                    .find(|&&(field, _)| field == f)
                    .and_then(|&(_, edit)| edit)
                    .map_or(Notify::Activated(f), Notify::EditChanged),
                other => other,
            }
        } else {
            n
        };
        if let Some((list, row)) = self.picked(tree, n) {
            let p = &self.parts;
            return if Some(list) == p.conditions {
                Some(EditorAction::Select(row))
            } else if Some(list) == p.climates {
                Some(EditorAction::Climate(row))
            } else if Some(list) == p.add_climate {
                row.checked_sub(1).map(EditorAction::AddClimate)
            } else if let Some(k) = p.fields.iter().position(|&(f, _)| f == list) {
                Some(EditorAction::Field(k, Value::Pick(row)))
            } else {
                p.entries
                    .iter()
                    .position(|e| e[0] == list)
                    .map(|k| EditorAction::EntryCondition(k, row))
            };
        }
        let p = &self.parts;
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(EditorAction::Closed),
            Notify::Activated(id) if Some(id) == p.add => Some(EditorAction::AddCondition),
            Notify::Activated(id) if Some(id) == p.duplicate => Some(EditorAction::Duplicate),
            Notify::Activated(id) if Some(id) == p.remove => Some(EditorAction::Remove),
            Notify::Activated(id) if Some(id) == p.reset => Some(EditorAction::Reset),
            Notify::Activated(id) if Some(id) == p.remove_climate => {
                Some(EditorAction::RemoveClimate)
            }
            Notify::Activated(id) if Some(id) == p.add_entry => Some(EditorAction::AddEntry),
            Notify::Activated(id) => p
                .entries
                .iter()
                .position(|e| e[2] == id)
                .map(EditorAction::RemoveEntry),
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let on = matches!(n, Notify::CheckedOn(_));
                if Some(id) == p.active {
                    return Some(EditorAction::Active(on));
                }
                if Some(id) == p.hide_map_own {
                    return Some(EditorAction::HideMapOwn(on));
                }
                if Some(id) == p.follow {
                    return Some(EditorAction::Follow(on));
                }
                if Some(id) == p.force {
                    return Some(EditorAction::Force(on));
                }
                p.fields
                    .iter()
                    .position(|&(f, _)| f == id)
                    .map(|k| EditorAction::Field(k, Value::On(on)))
            }
            Notify::EditChanged(id) => {
                if let Some(k) = p.fields.iter().position(|&(f, e)| f == id || e == Some(id)) {
                    return Some(EditorAction::Field(k, Value::Text(text(tree, id))));
                }
                let k = p.entries.iter().position(|e| e[1] == id)?;
                Some(EditorAction::EntryChance(k, text(tree, id)))
            }
            _ => None,
        }
    }

    /// Scrolls the body to its end (the climates; a shot page's).
    pub fn scroll_to_end(&self, tree: &mut Tree) {
        let Some(rect) = tree.rect(self.body) else {
            return;
        };
        if let Some(v) = tree.control_mut::<ScrollView>(self.body) {
            v.fit(rect);
            v.set_pos(i32::MAX);
        }
    }

    /// The view it shows.
    #[must_use]
    pub const fn view(&self) -> &EditorView {
        &self.view
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }

    /// After the screen or the interface size
    /// changed, built again cut to the new screen (its body scrolling) as
    /// [`Self::open`] would; nothing while the screen is the one it was cut
    /// to. At its old place (where the
    /// player dragged it), moved only as far as it takes to be fully on the
    /// new screen, as an `ImGui` window keeps its position.
    pub fn refit(&mut self, tree: &mut Tree) {
        let screen = tree.rect(tree.root()).unwrap_or_default();
        if (screen.w - self.screen[0]).abs() < 0.01 && (screen.h - self.screen[1]).abs() < 0.01 {
            self.relayout(tree);
            return;
        }
        let at = tree.rect(self.window);
        let view = self.view.clone();
        let old = std::mem::replace(self, Self::open(tree, &view));
        old.close(tree);
        if let (Some(at), Some(r)) = (at, tree.rect(self.window)) {
            let kept = crate::game::tree::spec::keep_in_view(
                Rect::new(at.x, at.y, r.w, r.h),
                [screen.w, screen.h],
            );
            if kept != r {
                tree.set_rect(self.window, kept);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::expect_used,
        clippy::indexing_slicing,
        reason = "test fixtures"
    )]

    use eden_client::eden_text::EdenText;

    use super::{
        DropList, EditorAction, EditorView, EntryRow, FieldRow, Kind, LabelText, RichText, Value,
        WeatherEditor,
    };
    use crate::game::{Notify, Tree};

    const TYPES: &[EdenText] = &[EdenText::WeatherEditorRain, EdenText::WeatherEditorSnow];

    fn view() -> EditorView {
        EditorView {
            conditions: vec!["Heavy Rain".to_owned(), "Snow".to_owned()],
            selected: 0,
            active: false,
            active_enabled: true,
            fields: vec![
                FieldRow {
                    label: EdenText::WeatherEditorEnabled,
                    kind: Kind::Check,
                    value: Value::On(true),
                },
                FieldRow {
                    label: EdenText::WeatherEditorName,
                    kind: Kind::Text,
                    value: Value::Text("Heavy Rain".to_owned()),
                },
                FieldRow {
                    label: EdenText::WeatherEditorType,
                    kind: Kind::Pick(TYPES),
                    value: Value::Pick(0),
                },
                FieldRow {
                    label: EdenText::WeatherEditorTint,
                    kind: Kind::Colour,
                    value: Value::Colour(0xFFFF_FFFF),
                },
            ],
            climates: vec!["Temperate".to_owned()],
            climate: 0,
            follow: false,
            hide_map_own: true,
            forced: false,
            entries: vec![EntryRow {
                condition: 1,
                chance: "1.0".to_owned(),
            }],
            clear: 990,
            addable: vec!["Arid".to_owned()],
        }
    }

    /// Dragged wider, the fields reach the wider body's edge and the label
    /// and a climate's entry keep their width; a rebuild at that width (one
    /// more entry) moves no row above it; dragged back, every row is where
    /// it opened. Catches the rows staying at the opening width, or a rebuild
    /// that takes it.
    #[test]
    fn the_rows_follow_a_dragged_width_and_a_rebuild_keeps_it() {
        let mut t = tree();
        let mut v = view();
        let mut e = WeatherEditor::open(&mut t, &v);
        let rects = |e: &WeatherEditor, t: &Tree| -> Vec<_> {
            e.parts.all.iter().map(|f| t.rect(f.0)).collect()
        };
        let first = rects(&e, &t);
        let [name, entry, reset] = [
            e.parts.fields[1].0,
            e.parts.entries[0][0],
            e.parts.reset.expect("reset"),
        ];
        let at = |t: &Tree, id| t.rect(id).expect("frame");
        let before = [name, entry, reset].map(|id| at(&t, id));
        crate::game::toolbox::drag_grip(&mut t, e.window, [200.0, 0.0]);
        e.refit(&mut t);
        let wide = [name, entry, reset].map(|id| at(&t, id));
        assert!((wide[0].w - before[0].w - 200.0).abs() < 0.01, "{wide:?}");
        assert_eq!(wide[1], before[1], "an entry keeps its width");
        assert!((wide[2].right() - before[2].right() - 200.0).abs() < 0.01);
        let entry = v.entries[0].clone();
        v.entries.push(entry);
        e.update(&mut t, &v);
        assert_eq!(at(&t, e.parts.fields[1].0), wide[0], "no jump");
        v.entries.pop();
        e.update(&mut t, &v);
        crate::game::toolbox::drag_grip(&mut t, e.window, [-200.0, 0.0]);
        e.refit(&mut t);
        for (was, now) in first.iter().zip(rects(&e, &t)) {
            let (was, now) = (was.expect("first"), now.expect("back"));
            assert!(
                (was.x - now.x).abs() < 0.01 && (was.w - now.w).abs() < 0.01,
                "{was:?} {now:?}"
            );
        }
    }

    fn tree() -> Tree {
        crate::game::test_support::tree([1280, 800])
    }

    /// Each part reports its action: the buttons, a check box, a typed box
    /// (its field's index), an entry's Remove and chance; a changed value
    /// refills in place, a new entry rebuilds. Fails when the field index is
    /// taken from the frame order (a label counted). Renaming a condition keeps
    /// the editor's shape, and the condition list and every entry's list show
    /// the new name. Fails if only a rebuild sets their items: they keep the
    /// old name.
    #[test]
    fn a_renamed_condition_shows_its_new_name_in_every_list() {
        let mut t = tree();
        let mut v = view();
        let mut e = WeatherEditor::open(&mut t, &v);
        "Downpour".clone_into(&mut v.conditions[0]);
        e.update(&mut t, &v);
        let lists = e
            .parts
            .conditions
            .into_iter()
            .chain(e.parts.entries.iter().map(|ids| ids[0]))
            .collect::<Vec<_>>();
        assert!(lists.len() >= 2, "the condition list and an entry's");
        for id in lists {
            let first = t
                .control_mut::<DropList>(id)
                .and_then(|d| d.item(0).and_then(LabelText::authored).cloned());
            assert_eq!(first, Some(RichText::from_text("Downpour")), "{id:?}");
        }
    }

    #[test]
    fn the_editor_reports_each_part() {
        let mut t = tree();
        let v = view();
        let mut e = WeatherEditor::open(&mut t, &v);
        let p = |e: &WeatherEditor| (e.parts.add, e.parts.remove, e.parts.add_entry);
        let (add, remove, add_entry) = p(&e);
        let act = |e: &mut WeatherEditor, t: &mut Tree, n| e.notify(t, n);
        assert_eq!(
            act(&mut e, &mut t, Notify::Activated(add.expect("add"))),
            Some(EditorAction::AddCondition)
        );
        assert_eq!(
            act(&mut e, &mut t, Notify::Activated(remove.expect("remove"))),
            Some(EditorAction::Remove)
        );
        assert_eq!(
            act(
                &mut e,
                &mut t,
                Notify::Activated(add_entry.expect("add entry"))
            ),
            Some(EditorAction::AddEntry)
        );
        let active = e.parts.active.expect("active");
        assert_eq!(
            act(&mut e, &mut t, Notify::CheckedOn(active)),
            Some(EditorAction::Active(true))
        );
        assert!(t.is_enabled(active));
        let enabled = e.parts.fields[0].0;
        assert_eq!(
            act(&mut e, &mut t, Notify::CheckedOff(enabled)),
            Some(EditorAction::Field(0, Value::On(false)))
        );
        let name = e.parts.fields[1].0;
        assert_eq!(
            act(&mut e, &mut t, Notify::EditChanged(name)),
            Some(EditorAction::Field(1, Value::Text("Heavy Rain".to_owned())))
        );
        let [_, chance, entry_remove] = e.parts.entries[0];
        assert_eq!(
            act(&mut e, &mut t, Notify::EditChanged(chance)),
            Some(EditorAction::EntryChance(0, "1.0".to_owned()))
        );
        assert_eq!(
            act(&mut e, &mut t, Notify::Activated(entry_remove)),
            Some(EditorAction::RemoveEntry(0))
        );
        let (follow, force) = (
            e.parts.follow.expect("follow"),
            e.parts.force.expect("force"),
        );
        assert_eq!(
            act(&mut e, &mut t, Notify::CheckedOn(force)),
            Some(EditorAction::Force(true))
        );
        assert_eq!(
            act(&mut e, &mut t, Notify::CheckedOn(follow)),
            Some(EditorAction::Follow(true))
        );
        let hide = e.parts.hide_map_own.expect("the map's own weather");
        assert_eq!(
            act(&mut e, &mut t, Notify::CheckedOff(hide)),
            Some(EditorAction::HideMapOwn(false))
        );
        let window = e.window;
        assert_eq!(
            act(&mut e, &mut t, Notify::CloseClicked(window)),
            Some(EditorAction::Closed)
        );
        // A typed value: in place (the same frames).
        let mut typed = v.clone();
        typed.entries[0].chance = "2.5".to_owned();
        e.update(&mut t, &typed);
        assert_eq!(e.parts.entries[0][1], chance);
        // Another entry: rebuilt.
        let mut more = typed.clone();
        more.entries.push(EntryRow::default());
        e.update(&mut t, &more);
        assert_eq!(e.parts.entries.len(), 2);
        e.close(&mut t);
    }
}

#[cfg(test)]
mod rescale_tests {
    use super::*;
    use crate::game::{ScaleInputs, UiScale, UiScaleLevel};

    /// Catches the window left at its old size and place after the interface
    /// size grows while it is open (it ran past the screen's bottom).
    #[test]
    fn weather_window_refits_after_a_scale_change() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let mut w = WeatherEditor::open(&mut t, &EditorView::default());
        let first = w.window;
        w.refit(&mut t);
        assert_eq!(w.window, first, "nothing to do at the same scale");
        t.set_scale(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Level4),
            &crate::game::test_support::heights(),
            [1280, 800],
        ));
        w.refit(&mut t);
        let r = t.rect(w.window).expect("rect");
        let [sw, sh] = t.scale().screen;
        assert!(r.x >= 0.0 && r.y >= 0.0, "{r:?}");
        assert!(
            r.right() <= sw + 0.01 && r.bottom() <= sh + 0.01,
            "{r:?} on {sw} x {sh}"
        );
        assert!(t.rect(first).is_none(), "the old window is gone");
    }

    /// Catches a dragged window coming back centred after an interface size
    /// change, or left past the new screen's edge.
    #[test]
    fn weather_window_keeps_its_dragged_place_across_a_rescale() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let mut w = WeatherEditor::open(&mut t, &EditorView::default());
        let r = t.rect(w.window).expect("rect");
        t.set_window_rect(w.window, Rect::new(10.0, 20.0, r.w, r.h));
        t.set_scale(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Small),
            &crate::game::test_support::heights(),
            [1280, 800],
        ));
        w.refit(&mut t);
        let small = t.rect(w.window).expect("rect");
        assert_eq!(
            [small.x, small.y],
            [10.0, 20.0],
            "kept where it was dragged"
        );
        t.set_scale(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Level4),
            &crate::game::test_support::heights(),
            [1280, 800],
        ));
        w.refit(&mut t);
        let big = t.rect(w.window).expect("rect");
        let [sw, sh] = t.scale().screen;
        assert!(big.x <= 10.0 && big.y <= 20.0, "not re-centred: {big:?}");
        assert!(
            big.right() <= sw + 0.01 && big.bottom() <= sh + 0.01,
            "{big:?} on {sw} x {sh}"
        );
    }
}
