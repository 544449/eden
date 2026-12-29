//! GWToolbox's playbook editor (`Windows/Playbooks/PlaybookWindow.cpp`
//! `Editor::Draw`, `DrawBody`, `DrawCardList`, `DrawCardBody`,
//! `DrawDrawingControls`, `DrawTeamSizeControls`, `DrawLocationControls`,
//! `DrawMap` at `048730134`): the caption "Playbook: `<title>`", the title,
//! author and map, Reset and Save, the trigger (party size, professions,
//! the skills that must and must not be on the bar), the map ([`canvas`]:
//! a right click adds an entry or draws there), then the entries, each an
//! enabled box and a collapsing header that opens its fields. Reset opens
//! GWToolbox's `ConfirmButton` popup, a modal "Discard unsaved changes?"
//! with OK and Cancel (the client's confirm box). A file that
//! will not read shows only that. The state is
//! `eden_client::qol::playbook::editor`'s; a field's change comes back as
//! its [`Edit`].
//!
//! Built from the client's parts: the captioned window, labels, edit boxes,
//! check boxes, standard buttons, the client's group header (its expander),
//! the map picker, the colour swatch and the client's view control
//! ([`ScrollView`]).
//!
//! **OURS**: the window's place and size; the map sits under the trigger,
//! full width, and the entries under it (GWToolbox: the list at 40% left of
//! the map), so an open entry's fields keep their width; "Add entry" under
//! the map also adds one at the host's point; the pickers open as their own
//! windows from a button that names the picks' count; Delete removes the
//! open entry while the map has the keyboard (GWToolbox: anywhere in the
//! window but a text box); the map colour is each editor's.
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

pub mod canvas;

use eden_client::eden_text::EdenText;
use eden_client::qol::playbook::editor::{Coord, Edit, TitleProblem, has_location, lines_text};
use eden_client::qol::playbook::map_view::{MapEvent, WALKABLE_COLOUR};
use eden_client::qol::playbook::{EntryKind, Playbook, geometry};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::{Language, StringKey};

use self::canvas::{MapCanvas, MapData};
use super::dlg_msg::ConfirmBox;
use super::layout::frame_flags;
use super::main_window::icons::Glyph;
use super::skills_window::parts::{GroupHeader, header_h};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::colour_pick::{self, ColourButton};
use super::widgets::edit_box::{self, EditBox};
use super::widgets::glyph_button::GlyphButton;
use super::widgets::label::Label;
use super::widgets::map_picker::{MapCatalog, MapPicker, PickerSpec};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::world_map::{MapMenu, MapMenuPoll};
use super::{Control, FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The client's "OK" and "Cancel" (a confirm's buttons, GWToolbox's).
pub(crate) const OK_CANCEL: [u32; 2] = [0x17, 0x18];
/// Reset's confirm's identity (**OURS**).
const RESET_CONFIRM_NAME: &str = "PlaybookResetConfirm";

/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 =
    style::CAPTION | style::BUTTON_AREA | super::window_styles::GWTB.style;
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [120.0, 80.0];
/// The fields' column (`400 * FontScale`).
const FIELDS_W: Unit = 400.0;
/// The trigger column (**OURS**).
const TRIGGER_W: Unit = 500.0;
/// Between the columns (the table's cell padding, 12).
const COLUMN_GAP: Unit = 12.0;
/// A field's caption width (**OURS**).
const CAPTION_W: Unit = 80.0;
/// A trigger picker's button (`200 * FontScale`, less the caption's share).
const PICKER_W: Unit = 150.0;
/// A number box (`72 * FontScale`).
const NUMBER_W: Unit = 72.0;
/// A team box (`60 * FontScale`).
const TEAM_W: Unit = 60.0;
/// Reset's and Save's width.
const ACTION_W: Unit = 130.0;
/// The gap between parts.
const GAP: Unit = 4.0;
/// The enabled box's column.
const BOX_W: Unit = 24.0;
/// An open entry's indent.
const INDENT: Unit = 24.0;
/// The entries' list height when opened (**OURS**).
const LIST_H: Unit = 240.0;
/// The map's height (**OURS**).
const MAP_H: Unit = 320.0;
/// The map's swatch and reset button: their inset from its bottom-left
/// (`8`).
const MAP_INSET: Unit = 8.0;
/// An icon button's width: the map's view reset, Reset and Save (GWToolbox's
/// undo, undo and save icons; **OURS**: the Playbooks rows' width).
const ICON_W: Unit = super::playbooks_window::ICON_W;
/// The menu's values: "Add entry", "Draw line", "Draw circle", "Draw polygon".
const MENU: [(u32, EdenText); 4] = [
    (0, EdenText::PlaybookMapAddEntry),
    (1, EdenText::PlaybookMapDrawLine),
    (2, EdenText::PlaybookMapDrawCircle),
    (3, EdenText::PlaybookMapDrawPolygon),
];
/// The instruction text box's lines (`GetTextLineHeight() * 5`).
const TEXT_LINES: Unit = 5.0;
/// An entry text's capacity (`lines_max_length`, Assumed).
const MAX_TEXT: u32 = 4096;
/// A name's capacity (`name_max_length`, Assumed).
const MAX_NAME: u32 = 128;
/// The problem text's colour (`ImVec4(1, 0.4, 0.4, 1)`).
const PROBLEM: [u8; 4] = [0xff, 0x66, 0x66, 0xff];
/// Anchored at the client area's top-left.
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;
/// Anchored at the client area's top, as wide as it: the map and the
/// entries' headers follow the window (GWToolbox's list and map share its
/// width); the fields keep theirs.
const TOP_WIDE: u32 = TOP_LEFT | frame_flags::RIGHT;
/// The view's bar and the gap beside it.
const BAR_W: Unit = super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP;

/// What a press or a typed change in the editor asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorEvent {
    /// A field changed the playbook.
    Edit(Edit),
    /// The professions' button: the picker.
    PickProfessions,
    /// The skills that must be on the bar: the picker.
    PickInclude,
    /// The skills that must not: the picker.
    PickExclude,
    /// "Add entry".
    AddEntry,
    /// Save.
    Save,
    /// Reset's confirm answered OK.
    Reset,
    /// The editor's, nothing to do (Reset's press opening its confirm, a box typed
    /// into that holds no number yet, the map list opened).
    Consumed,
}

/// What the editor shows besides the playbook.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorState {
    /// Unsaved changes: Save and Reset enabled.
    pub dirty: bool,
    /// The title's problem: Save held, its text shown.
    pub problem: Option<TitleProblem>,
    /// The last save failed.
    pub save_failed: bool,
    /// The caption's name: the title, or the file's name before it read
    /// or while the title is empty.
    pub shown_title: String,
}

/// One entry field's frame and what it edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Enabled(usize),
    Header(usize),
    Name(usize),
    Radius(usize),
    Coord(Coord),
    Lines(usize),
    Filled(usize),
    Draw(usize),
    Direction(usize),
    ArrowSize(usize),
    ArrowSpacing(usize),
    Thickness(usize),
    Colour(usize),
    AddCorner(usize),
    RemoveCorner(usize, usize),
    Remove(usize),
}

/// An Eden string's key.
const fn eden(text: EdenText) -> StringKey {
    StringKey::Eden { text, num: None }
}

/// A standard button with `text`.
fn eden_button(text: EdenText) -> Box<Button> {
    Box::new(Button::new(
        LabelText::eden(text),
        TextSource::Runtime,
        ButtonSkin::Standard,
    ))
}

/// A one-line caption.
fn caption(text: EdenText) -> Box<Label> {
    Box::new(
        Label::new(
            LabelText::eden(text),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        )
        .clipped(),
    )
}

/// A caption that wraps onto a second line.
fn wrapped(text: EdenText) -> Box<Label> {
    Box::new(Label::new(
        LabelText::eden(text),
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE),
    ))
}

/// A text box holding `text`.
fn text_box(text: &str, max: u32) -> Box<EditBox> {
    let mut b = EditBox::new();
    b.set_max_char_count(max);
    let units: Vec<u16> = text.encode_utf16().collect();
    let _ = b.set_text(&units);
    b.caret_to_start();
    Box::new(b)
}

/// One caption and number box of an entry's field row, either left out.
type FieldPair = (Option<EdenText>, Option<(f32, Field)>);

/// A number box holding `v` (`"%.0f"`).
fn number_box(v: f32) -> Box<EditBox> {
    text_box(&format!("{v:.0}"), 16)
}

/// The view's width now, less its bar's column.
fn content_width(tree: &Tree, list: FrameId) -> Unit {
    tree.rect(list).map_or(0.0, |r| (r.w - BAR_W).max(0.0))
}

/// The open editor.
#[derive(Debug)]
pub struct PlaybookEditor {
    /// The window frame.
    pub window: FrameId,
    problem: FrameId,
    reset: FrameId,
    save: FrameId,
    title: FrameId,
    author: FrameId,
    map: MapPicker,
    team: [FrameId; 2],
    professions: FrameId,
    include: FrameId,
    exclude: FrameId,
    count: FrameId,
    add: FrameId,
    list: FrameId,
    /// The map pane ([`MapCanvas`]), its colour swatch and its reset.
    map_pane: FrameId,
    map_colour: FrameId,
    fit: FrameId,
    /// The add menu open on the map, and its game point.
    menu: Option<(MapMenu, [f32; 2])>,
    /// The caption shown.
    caption: String,
    /// The load failure's text (the editor shows only it).
    failed: Option<FrameId>,
    /// The entries' frames and their fields.
    fields: Vec<(FrameId, Field)>,
    /// The list's frames (removed on a rebuild).
    entry_frames: Vec<FrameId>,
    /// Reset's confirm, while open.
    confirm: Option<ConfirmBox>,
    /// Where the entries start in the view.
    entries_y: Unit,
    /// The fields' width: the content's when opened, whatever the window's
    /// now.
    width: Unit,
    line_h: Unit,
    button_h: Unit,
}

impl PlaybookEditor {
    /// Opens it on `p` with entry `selected` open.
    #[expect(
        clippy::too_many_lines,
        reason = "the window's controls built top to bottom, in order"
    )]
    pub fn open(
        tree: &mut Tree,
        catalog: MapCatalog,
        p: &Playbook,
        selected: Option<usize>,
    ) -> Self {
        let line_h = edit_box::native_height(tree.scale());
        let bh = button::native_height(tree.scale());
        let row = line_h.max(bh);
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let screen = tree.scale().screen;
        let full_w = FIELDS_W + COLUMN_GAP + TRIGGER_W;
        let free_w = screen[0] - left - right;
        let pitch = row + GAP;
        // Problem, title, author, map, actions; trigger head, team caption,
        // team boxes, three pickers of two lines each.
        let fields_h = 5.0 * pitch;
        let trigger_h = 3.0 * pitch + 3.0 * (2.0 * row + GAP);
        // Two columns (the table's), or on a narrow screen the trigger
        // under the fields (**OURS**).
        let two = free_w >= full_w;
        let (width, tx, trigger_y, trigger_w, top_h) = if two {
            (
                full_w,
                FIELDS_W + COLUMN_GAP,
                pitch,
                TRIGGER_W,
                fields_h.max(pitch + trigger_h),
            )
        } else {
            let w = FIELDS_W.min(free_w);
            (w, 0.0, fields_h, w, fields_h + trigger_h)
        };
        // The whole client area is one view that scrolls when the screen is
        // too short (**OURS**; ImGui's window scrolls).
        let bar = BAR_W;
        let client_h = (top_h + MAP_H + GAP + pitch + LIST_H).min(screen[1] - top_border - bottom);
        let rect = Rect::new(
            ORIGIN[0].min((screen[0] - width - bar - left - right).max(0.0)),
            ORIGIN[1].min((screen[1] - client_h - top_border - bottom).max(0.0)),
            width + bar + left + right,
            client_h + top_border + bottom,
        );
        let chrome = Window::new(
            LabelText::eden(EdenText::PlaybookEditorTitle),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("playbook_editor");
        // Never narrower than the content (its parts sit by the left).
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [rect.w, 4.0 * row + top_border + bottom],
            "QolPlaybookEditor",
        );
        let list = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, width + bar, client_h),
                Box::new(ScrollView::new(0.0)),
            ),
            TOP_WIDE | frame_flags::BOTTOM,
        );
        // Its saved place (else where it opens), once the view is anchored
        // to the size it was built for: a saved size resizes it.
        super::toolbox::place(tree, window, super::toolbox::key::PLAYBOOK_EDITOR);
        tree.set_wheel_catch(list, true);
        let add = |tree: &mut Tree, r: Rect, c: Box<dyn Control>| {
            tree.add_anchored(list, FrameSpec::new(r, c), TOP_LEFT)
        };
        // The fields' column.
        let mut problem_label = Label::new(
            LabelText::eden(EdenText::PlaybookEditorNoTitle),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        )
        .clipped();
        problem_label.set_colour(Some(PROBLEM));
        let fw = FIELDS_W.min(width);
        let problem = add(tree, Rect::new(0.0, 0.0, fw, row), Box::new(problem_label));
        let edit_w = fw - CAPTION_W - GAP;
        let mut y = pitch;
        let field = |tree: &mut Tree, text: EdenText, c: Box<dyn Control>, y: Unit| {
            add(tree, Rect::new(0.0, y, CAPTION_W, row), caption(text));
            add(tree, Rect::new(CAPTION_W + GAP, y, edit_w, line_h), c)
        };
        let title = field(
            tree,
            EdenText::PlaybookEditorTitleField,
            text_box(&p.title, MAX_NAME),
            y,
        );
        y += pitch;
        let author = field(
            tree,
            EdenText::PlaybookEditorAuthor,
            text_box(&p.author, MAX_NAME),
            y,
        );
        y += pitch;
        add(
            tree,
            Rect::new(0.0, y, CAPTION_W, row),
            caption(EdenText::PlaybookEditorMap),
        );
        let spec = PickerSpec {
            multi: false,
            none_label: None,
            any_label: None,
            preview_label: None,
            include_unavailable: false,
        };
        let map = MapPicker::add(
            tree,
            (list, Rect::new(CAPTION_W + GAP, y, edit_w, row), TOP_LEFT),
            catalog,
            spec,
            vec![p.map_id],
        );
        y += pitch;
        let reset = add(
            tree,
            Rect::new(fw - 2.0 * ICON_W - GAP, y, ICON_W, bh),
            Box::new(GlyphButton::new(
                Glyph::Undo,
                eden(EdenText::PlaybookEditorReset),
            )),
        );
        let save = add(
            tree,
            Rect::new(fw - ICON_W, y, ICON_W, bh),
            Box::new(GlyphButton::new(
                Glyph::Save,
                eden(EdenText::PlaybookEditorSave),
            )),
        );
        // The trigger column.
        add(
            tree,
            Rect::new(tx, trigger_y, trigger_w, row),
            caption(EdenText::PlaybookEditorTrigger),
        );
        add(
            tree,
            Rect::new(tx, trigger_y + pitch, trigger_w, row),
            caption(EdenText::PlaybookEditorTeam),
        );
        let ty = trigger_y + 2.0 * pitch;
        let and_w = 40.0;
        let min = add(
            tree,
            Rect::new(tx, ty, TEAM_W, line_h),
            text_box(&p.min_team.to_string(), 16),
        );
        add(
            tree,
            Rect::new(tx + TEAM_W + GAP, ty, and_w, row),
            caption(EdenText::PlaybookEditorTeamAnd),
        );
        let max_x = tx + TEAM_W + and_w + 2.0 * GAP;
        let max = add(
            tree,
            Rect::new(max_x, ty, TEAM_W, line_h),
            text_box(&p.max_team.to_string(), 16),
        );
        let players_x = max_x + TEAM_W + GAP;
        add(
            tree,
            Rect::new(players_x, ty, (tx + trigger_w - players_x).max(0.0), row),
            caption(EdenText::PlaybookEditorTeamPlayers),
        );
        let label_w = trigger_w - PICKER_W - GAP;
        let mut py = ty + pitch;
        let mut picker = |tree: &mut Tree, text: EdenText| {
            let h = 2.0 * row;
            add(tree, Rect::new(tx, py, label_w, h), wrapped(text));
            let b = add(
                tree,
                Rect::new(tx + label_w + GAP, py + (h - bh) * 0.5, PICKER_W, bh),
                eden_button(EdenText::PlaybooksAny),
            );
            py += h + GAP;
            b
        };
        let professions = picker(tree, EdenText::PlaybookEditorProfessions);
        let include = picker(tree, EdenText::PlaybookEditorInclude);
        let exclude = picker(tree, EdenText::PlaybookEditorExclude);
        // The map, its colour swatch and its reset at its bottom-left. The
        // two sit over the map as the view's children, not the map's: a
        // wheel over them scrolls the view (the map's wheel zooms).
        // The map is as wide as the view, at its saved width too.
        let map_w = content_width(tree, list);
        let map_pane = tree.add_anchored(
            list,
            FrameSpec::new(
                Rect::new(0.0, top_h, map_w, MAP_H),
                Box::new(MapCanvas::new(WALKABLE_COLOUR)),
            ),
            TOP_WIDE,
        );
        let swatch = Rect::new(MAP_INSET, MAP_H - bh - MAP_INSET, bh, bh);
        let map_colour = add(
            tree,
            swatch.translate([0.0, top_h]),
            Box::new(ColourButton::new(WALKABLE_COLOUR).bare()),
        );
        let fit = add(
            tree,
            Rect::new(swatch.x + bh + GAP, top_h + swatch.y, ICON_W, bh),
            Box::new(GlyphButton::new(
                Glyph::Undo,
                eden(EdenText::PlaybookMapResetTip),
            )),
        );
        if let Some(c) = tree.control_mut::<MapCanvas>(map_pane) {
            c.set_swatch(swatch);
        }
        let top_h = top_h + MAP_H + GAP;
        // The entries.
        let count = add(
            tree,
            Rect::new(0.0, top_h, fw - ACTION_W - GAP, row),
            Box::new(
                Label::new(
                    LabelText::Client(TextSlot::new(entries_key(0))),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                )
                .clipped(),
            ),
        );
        let add_entry = add(
            tree,
            Rect::new(fw - ACTION_W, top_h, ACTION_W, bh),
            eden_button(EdenText::PlaybookEditorAddEntry),
        );
        let mut e = Self {
            entries_y: top_h + pitch,
            width,
            window,
            problem,
            reset,
            save,
            title,
            author,
            map,
            team: [min, max],
            professions,
            include,
            exclude,
            count,
            add: add_entry,
            list,
            map_pane,
            map_colour,
            fit,
            menu: None,
            caption: String::new(),
            failed: None,
            fields: Vec::new(),
            entry_frames: Vec::new(),
            confirm: None,
            line_h,
            button_h: bh,
        };
        e.set_picks(tree, p);
        e.rebuild(tree, p, selected);
        e
    }

    /// The header fields written from `p` again (a reset).
    pub fn refill(&mut self, tree: &mut Tree, p: &Playbook, selected: Option<usize>) {
        for (id, text) in [
            (self.title, p.title.as_str()),
            (self.author, p.author.as_str()),
        ] {
            if let Some(b) = tree.control_mut::<EditBox>(id) {
                let units: Vec<u16> = text.encode_utf16().collect();
                let _ = b.set_text(&units);
                b.caret_to_start();
            }
        }
        for (id, n) in self.team.into_iter().zip([p.min_team, p.max_team]) {
            if let Some(b) = tree.control_mut::<EditBox>(id) {
                b.set_number(n);
            }
        }
        self.map.set_selected(tree, vec![p.map_id]);
        self.set_picks(tree, p);
        self.rebuild(tree, p, selected);
    }

    /// The pickers' buttons: "Any" / "None", or the picks' count.
    pub fn set_picks(&self, tree: &mut Tree, p: &Playbook) {
        let rows = [
            (
                self.professions,
                p.professions.len(),
                EdenText::PlaybooksAny,
            ),
            (self.include, p.include_skills.len(), EdenText::PlaybooksAny),
            (
                self.exclude,
                p.exclude_skills.len(),
                EdenText::PlaybookEditorNone,
            ),
        ];
        for (id, n, empty) in rows {
            let key = if n == 0 {
                eden(empty)
            } else {
                StringKey::EdenArgs {
                    text: EdenText::PlaybookEditorPicked,
                    nums: [u32::try_from(n).unwrap_or(u32::MAX), 0, 0],
                    strs: [None; 2],
                }
            };
            if let Some(b) = tree.control_mut::<Button>(id) {
                b.set_label_key(key);
            }
        }
    }

    /// Each frame: the caption "Playbook: `<title>`", Save and Reset enabled
    /// while dirty (Save also needs a title without a problem), the problem
    /// (naming the stem or the file) or the save's failure shown.
    pub fn show(&mut self, tree: &mut Tree, state: &EditorState) {
        let language = Language(u8::try_from(tree.scale().inputs.language).unwrap_or(0));
        let words = |text: EdenText, word: &str| {
            eden_client::eden_text::resolve_words(text, [0; 3], [word, ""], language)
        };
        let caption = words(EdenText::PlaybookEditorCaption, &state.shown_title);
        if caption != self.caption {
            if let Some(w) = tree.control_mut::<Window>(self.window) {
                w.set_title(LabelText::Authored(RichText::from_text(&caption)));
            }
            self.caption = caption;
        }
        tree.set_enabled(self.reset, state.dirty);
        tree.set_enabled(self.save, state.dirty && state.problem.is_none());
        // `TitleProblem`'s texts name the stem and the file.
        let text = match &state.problem {
            Some(TitleProblem::Empty) => Some(Err(EdenText::PlaybookEditorNoTitle)),
            Some(TitleProblem::Taken(stem)) => {
                Some(Ok(words(EdenText::PlaybookEditorTitleTaken, stem)))
            }
            Some(TitleProblem::FileExists(file)) => {
                Some(Ok(words(EdenText::PlaybookEditorFileExists, file)))
            }
            None => state
                .save_failed
                .then_some(Err(EdenText::PlaybookEditorSaveFailed)),
        };
        let shown = text.is_some();
        if let (Some(l), Some(text)) = (tree.control_mut::<Label>(self.problem), text) {
            match text {
                Ok(s) => l.set_authored(&s),
                Err(key) => l.set_key(eden(key)),
            }
        }
        tree.set_visible(self.problem, shown && self.failed.is_none());
    }

    /// The file did not read (`!loaded`): the window shows only
    /// "The playbook could not be read".
    pub fn fail(&mut self, tree: &mut Tree) {
        if self.failed.is_some() {
            return;
        }
        tree.set_visible(self.list, false);
        let row = edit_box::native_height(tree.scale()).max(button::native_height(tree.scale()));
        let w = tree.rect(self.list).map_or(FIELDS_W, |r| r.w);
        let mut label = Label::new(
            LabelText::eden(EdenText::PlaybookEditorLoadFailed),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::V_CENTRE),
        );
        label.set_colour(Some(PROBLEM));
        self.failed = Some(tree.add_anchored(
            self.window,
            FrameSpec::new(Rect::new(0.0, 0.0, w, 2.0 * row), Box::new(label)),
            TOP_WIDE,
        ));
    }

    /// The entries' list built again from `p`, entry `selected` open.
    pub fn rebuild(&mut self, tree: &mut Tree, p: &Playbook, selected: Option<usize>) {
        for id in self.entry_frames.drain(..) {
            tree.remove(id);
        }
        self.fields.clear();
        if let Some(l) = tree.control_mut::<Label>(self.count) {
            l.set_key(entries_key(p.cards.len()));
        }
        let width = self.width;
        let mut y = self.entries_y;
        for (i, card) in p.cards.iter().enumerate() {
            self.entry(tree, (i, card), selected == Some(i), width, &mut y);
        }
        let rect = tree.rect(self.list);
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
            if let Some(r) = rect {
                v.fit(r);
            }
        }
        self.sync_map(tree, p, selected);
    }

    /// One entry's header and, open, its fields, from `y` down.
    #[allow(
        clippy::too_many_lines,
        reason = "one entry's fields by kind, as DrawCardBody"
    )]
    #[expect(
        clippy::many_single_char_names,
        reason = "layout maths in the usual x, y, w, h, l, t, r, b names"
    )]
    fn entry(
        &mut self,
        tree: &mut Tree,
        (i, card): (usize, &eden_client::qol::playbook::Card),
        open: bool,
        width: Unit,
        y: &mut Unit,
    ) {
        let (line_h, bh) = (self.line_h, self.button_h);
        let row = line_h.max(bh);
        let pitch = row + GAP;
        let list = self.list;
        let gh = header_h(tree);
        let put =
            |s: &mut Self, tree: &mut Tree, r: Rect, c: Box<dyn Control>, f: Option<Field>| {
                let id = tree.add_anchored(list, FrameSpec::new(r, c), TOP_LEFT);
                s.entry_frames.push(id);
                if let Some(f) = f {
                    s.fields.push((id, f));
                }
                id
            };
        let head_h = gh.max(row);
        put(
            self,
            tree,
            Rect::new(0.0, *y, BOX_W, head_h),
            Box::new(CheckBox::new(
                LabelText::Authored(RichText::default()),
                TextSource::Runtime,
                card.enabled,
            )),
            Some(Field::Enabled(i)),
        );
        // As wide as the view, whatever its width now (the fields keep
        // theirs).
        let head_w = content_width(tree, list) - BOX_W;
        let head = tree.add_anchored(
            list,
            FrameSpec::new(
                Rect::new(BOX_W, *y + (head_h - gh) * 0.5, head_w, gh),
                Box::new(header(&card.name, open)),
            ),
            TOP_WIDE,
        );
        self.entry_frames.push(head);
        self.fields.push((head, Field::Header(i)));
        *y += head_h + GAP;
        if !open {
            return;
        }
        let x = INDENT;
        let w = width - INDENT;
        put(
            self,
            tree,
            Rect::new(x, *y, CAPTION_W, row),
            caption(EdenText::PlaybookEditorName),
            None,
        );
        put(
            self,
            tree,
            Rect::new(
                x + CAPTION_W + GAP,
                *y,
                (w - CAPTION_W - GAP).min(FIELDS_W),
                line_h,
            ),
            text_box(&card.name, MAX_NAME),
            Some(Field::Name(i)),
        );
        *y += pitch;
        // "Draw on map" (`IsDrawn`: instructions off by default).
        put(
            self,
            tree,
            Rect::new(x, *y, w.min(FIELDS_W), row),
            Box::new(CheckBox::new(
                LabelText::eden(EdenText::PlaybookEditorDrawOnMap),
                TextSource::Runtime,
                geometry::is_drawn(card),
            )),
            Some(Field::Draw(i)),
        );
        *y += pitch;
        // A row of (caption, box) pairs from `x`.
        let pairs = |s: &mut Self, tree: &mut Tree, y: &mut Unit, parts: &[FieldPair]| {
            let mut px = x;
            for (text, value) in parts {
                if let Some(text) = text {
                    put(
                        s,
                        tree,
                        Rect::new(px, *y, CAPTION_W, row),
                        caption(*text),
                        None,
                    );
                    px += CAPTION_W + GAP;
                }
                if let Some((v, f)) = value {
                    put(
                        s,
                        tree,
                        Rect::new(px, *y, NUMBER_W, line_h),
                        number_box(*v),
                        Some(*f),
                    );
                    px += NUMBER_W + GAP;
                }
            }
            *y += pitch;
        };
        let coord = |point: Option<usize>, axis: usize| {
            Field::Coord(Coord {
                card: i,
                point,
                axis,
            })
        };
        let [lx, ly] = card.location;
        match card.kind {
            EntryKind::Instruction => {
                pairs(
                    self,
                    tree,
                    y,
                    &[
                        (
                            Some(EdenText::PlaybookEditorWithin),
                            Some((card.radius, Field::Radius(i))),
                        ),
                        (
                            Some(EdenText::PlaybookEditorGwinchesOf),
                            Some((lx, coord(None, 0))),
                        ),
                        (None, Some((ly, coord(None, 1)))),
                    ],
                );
                put(
                    self,
                    tree,
                    Rect::new(x, *y, w, row),
                    caption(EdenText::PlaybookEditorLines),
                    None,
                );
                *y += pitch;
                let mut b = EditBox::new();
                b.set_max_char_count(MAX_TEXT);
                b.set_multi_line(true);
                b.set_line_breaks(true);
                let units: Vec<u16> = lines_text(card).encode_utf16().collect();
                let _ = b.set_text(&units);
                b.caret_to_start();
                let h = line_h * TEXT_LINES;
                put(
                    self,
                    tree,
                    Rect::new(x, *y, w.min(FIELDS_W), h),
                    Box::new(b),
                    Some(Field::Lines(i)),
                );
                *y += h + GAP;
            }
            EntryKind::Circle => {
                pairs(
                    self,
                    tree,
                    y,
                    &[
                        (
                            Some(EdenText::PlaybookEditorCentre),
                            Some((lx, coord(None, 0))),
                        ),
                        (None, Some((ly, coord(None, 1)))),
                        (
                            Some(EdenText::PlaybookEditorRadius),
                            Some((card.radius, Field::Radius(i))),
                        ),
                    ],
                );
            }
            EntryKind::Line => {
                for (n, text) in [EdenText::PlaybookEditorStart, EdenText::PlaybookEditorEnd]
                    .into_iter()
                    .enumerate()
                {
                    let Some(&[px, py]) = card.points.get(n) else {
                        break;
                    };
                    pairs(
                        self,
                        tree,
                        y,
                        &[
                            (Some(text), Some((px, coord(Some(n), 0)))),
                            (None, Some((py, coord(Some(n), 1)))),
                        ],
                    );
                }
            }
            EntryKind::Polygon => {
                for (n, &[px, py]) in card.points.iter().enumerate() {
                    let at = *y;
                    pairs(
                        self,
                        tree,
                        y,
                        &[
                            (
                                Some(EdenText::PlaybookEditorCorner),
                                Some((px, coord(Some(n), 0))),
                            ),
                            (None, Some((py, coord(Some(n), 1)))),
                        ],
                    );
                    let bx = x + CAPTION_W + 2.0 * (NUMBER_W + GAP) + GAP;
                    put(
                        self,
                        tree,
                        Rect::new(bx, at, bh, bh),
                        eden_button(EdenText::PlaybookEditorRemoveCorner),
                        Some(Field::RemoveCorner(i, n)),
                    );
                }
                put(
                    self,
                    tree,
                    Rect::new(x, *y, ACTION_W, bh),
                    eden_button(EdenText::PlaybookEditorAddCorner),
                    Some(Field::AddCorner(i)),
                );
                *y += pitch;
            }
        }
        if matches!(card.kind, EntryKind::Circle | EntryKind::Polygon) {
            put(
                self,
                tree,
                Rect::new(x, *y, w.min(FIELDS_W), row),
                Box::new(CheckBox::new(
                    LabelText::eden(EdenText::PlaybookEditorFilled),
                    TextSource::Runtime,
                    card.filled,
                )),
                Some(Field::Filled(i)),
            );
            *y += pitch;
        }
        // A line or unfilled polygon's arrows.
        if card.kind == EntryKind::Line || (card.kind == EntryKind::Polygon && !card.filled) {
            put(
                self,
                tree,
                Rect::new(x, *y, w.min(FIELDS_W), row),
                Box::new(CheckBox::new(
                    LabelText::eden(EdenText::PlaybookEditorDirection),
                    TextSource::Runtime,
                    card.direction,
                )),
                Some(Field::Direction(i)),
            );
            *y += pitch;
            if card.direction {
                pairs(
                    self,
                    tree,
                    y,
                    &[(
                        Some(EdenText::PlaybookEditorArrowSize),
                        Some((card.arrow_size, Field::ArrowSize(i))),
                    )],
                );
                pairs(
                    self,
                    tree,
                    y,
                    &[(
                        Some(EdenText::PlaybookEditorArrowSpacing),
                        Some((card.arrow_spacing, Field::ArrowSpacing(i))),
                    )],
                );
            }
        }
        if !has_location(card.kind) || card.kind == EntryKind::Circle {
            #[allow(clippy::cast_precision_loss, reason = "a thickness of 1..200")]
            let t = card.thickness as f32;
            pairs(
                self,
                tree,
                y,
                &[(
                    Some(EdenText::PlaybookEditorThickness),
                    Some((t, Field::Thickness(i))),
                )],
            );
        }
        // A drawing's colour (`ColorButtonPicker("Colour")`).
        if card.kind != EntryKind::Instruction {
            put(
                self,
                tree,
                Rect::new(x, *y, CAPTION_W, row),
                caption(EdenText::PlaybookEditorColour),
                None,
            );
            put(
                self,
                tree,
                Rect::new(x + CAPTION_W + GAP, *y + (row - bh) * 0.5, bh, bh),
                Box::new(ColourButton::new(card.colour).bare()),
                Some(Field::Colour(i)),
            );
            *y += pitch;
        }
        put(
            self,
            tree,
            Rect::new(x, *y, ACTION_W, bh),
            eden_button(EdenText::PlaybookEditorRemoveEntry),
            Some(Field::Remove(i)),
        );
        *y += pitch + GAP;
    }

    /// Entry `i`'s header renamed `name` (the open fields kept).
    fn rename_header(&self, tree: &mut Tree, i: usize, name: &str) {
        let Some(&(id, _)) = self.fields.iter().find(|&&(_, f)| f == Field::Header(i)) else {
            return;
        };
        if let Some(h) = tree.control_mut::<GroupHeader>(id) {
            h.name = header_name(name);
        }
    }

    /// The entries drawn on the map, entry `selected` open.
    pub fn sync_map(&self, tree: &mut Tree, p: &Playbook, selected: Option<usize>) {
        if let Some(c) = tree.control_mut::<MapCanvas>(self.map_pane) {
            c.set_cards(&p.cards, selected);
        }
    }

    /// The map's trapezoids (being read, or read).
    pub fn set_map_data(&self, tree: &mut Tree, data: MapData) {
        let size = tree.rect(self.map_pane).map(|r| [r.w, r.h]);
        if let Some(c) = tree.control_mut::<MapCanvas>(self.map_pane) {
            c.set_data(data);
            if let Some(size) = size {
                c.resize(size);
            }
        }
    }

    /// Entry `i` shown in the list (`scroll_to_selected`), its Name box
    /// focused when `focus` (`focus_name`: a new entry).
    pub fn reveal(&self, tree: &mut Tree, i: usize, focus: bool) {
        let Some(&(header, _)) = self.fields.iter().find(|&&(_, f)| f == Field::Header(i)) else {
            return;
        };
        if focus && let Some(&(name, _)) = self.fields.iter().find(|&&(_, f)| f == Field::Name(i)) {
            tree.set_key_focus(Some(name));
        }
        let (Some(at), Some(view)) = (tree.rect(header), tree.rect(self.list)) else {
            return;
        };
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            // `SetScrollHereY(0.3)`: the header 30% down the view.
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a scroll position in units"
            )]
            let pos = (at.y - view.h * 0.3).max(0.0).round() as i32;
            v.set_pos(pos);
        }
    }

    /// What the map asked since the last call, as edits: a click opens an
    /// entry, a drag moves the open one, a finished drawing is added,
    /// Delete removes the open one; a right click opens the add menu, whose
    /// "Add entry" adds one there and whose draw items start a plot.
    pub fn take_map_events(&mut self, tree: &mut Tree) -> Vec<EditorEvent> {
        let mut out: Vec<EditorEvent> = self.take_reset(tree).into_iter().collect();
        if let Some((menu, at)) = self.menu.as_ref() {
            match menu.poll(tree) {
                MapMenuPoll::Open => {}
                MapMenuPoll::Closed => self.menu = None,
                MapMenuPoll::Picked(value) => {
                    let at = *at;
                    self.menu = None;
                    let kind = match value {
                        1 => Some(EntryKind::Line),
                        2 => Some(EntryKind::Circle),
                        3 => Some(EntryKind::Polygon),
                        _ => None,
                    };
                    match kind {
                        Some(kind) => {
                            if let Some(c) = tree.control_mut::<MapCanvas>(self.map_pane) {
                                c.start_plot(kind);
                            }
                        }
                        None => out.push(EditorEvent::Edit(Edit::AddEntry(at))),
                    }
                }
            }
        }
        let events = tree
            .control_mut::<MapCanvas>(self.map_pane)
            .map_or_default(MapCanvas::take_events);
        for e in events {
            match e {
                MapEvent::Select(i) => out.push(EditorEvent::Edit(Edit::Open(i))),
                MapEvent::Move(i, d) => out.push(EditorEvent::Edit(Edit::Move(i, d))),
                MapEvent::Corner(i, n, at) => out.push(EditorEvent::Edit(Edit::Corner(i, n, at))),
                MapEvent::Plotted(card) => out.push(EditorEvent::Edit(Edit::AddCard(card))),
                MapEvent::Remove(i) => out.push(EditorEvent::Edit(Edit::Remove(i))),
                MapEvent::Menu(game, screen) => {
                    if let Some((m, _)) = self.menu.take() {
                        m.close(tree);
                    }
                    let entries = MENU.map(|(v, t)| (v, eden(t)));
                    self.menu =
                        MapMenu::open(tree, self.map_pane, screen, &entries).map(|m| (m, game));
                }
            }
        }
        out
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// What `notify` asks for; `None` when it is not the editor's. Any
    /// press but Reset's second disarms Reset.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> Option<EditorEvent> {
        // A colour swatch, its picker or the picker's hex line: an entry's
        // colour, or the map's.
        if colour_pick::owned_by(tree, notify, self.window) {
            let Some(Notify::Activated(id)) = colour_pick::route(tree, notify) else {
                return Some(EditorEvent::Consumed);
            };
            let Some(value) = tree.control_mut::<ColourButton>(id).map(|b| b.value()) else {
                return Some(EditorEvent::Consumed);
            };
            if id == self.map_colour {
                if let Some(c) = tree.control_mut::<MapCanvas>(self.map_pane) {
                    c.set_walkable(value);
                }
                return Some(EditorEvent::Consumed);
            }
            return Some(match self.fields.iter().find(|(f, _)| *f == id) {
                Some(&(_, Field::Colour(i))) => EditorEvent::Edit(Edit::Colour(i, value)),
                _ => EditorEvent::Consumed,
            });
        }
        if notify == Notify::Activated(self.fit) {
            if let Some(c) = tree.control_mut::<MapCanvas>(self.map_pane) {
                c.fit();
            }
            return Some(EditorEvent::Consumed);
        }
        if let Some(changed) = self.map.on_notify(tree, notify) {
            let map = self.map.map(tree);
            return Some(if changed && map != 0 {
                EditorEvent::Edit(Edit::Map(map))
            } else {
                EditorEvent::Consumed
            });
        }
        let (id, on) = match notify {
            Notify::Activated(id) | Notify::EditChanged(id) => (id, None),
            Notify::CheckedOn(id) => (id, Some(true)),
            Notify::CheckedOff(id) => (id, Some(false)),
            _ => return None,
        };
        let typed = matches!(notify, Notify::EditChanged(_));
        let text = |tree: &mut Tree| {
            tree.control_mut::<EditBox>(id)
                .map_or_default(|b| String::from_utf16_lossy(b.typed_units()))
        };
        let number = |tree: &mut Tree| text(tree).trim().parse::<f32>().ok();
        let event = if id == self.title && typed {
            EditorEvent::Edit(Edit::Title(text(tree)))
        } else if id == self.author && typed {
            EditorEvent::Edit(Edit::Author(text(tree)))
        } else if let Some(side) = self.team.iter().position(|&t| t == id).filter(|_| typed) {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a party size"
            )]
            let n = number(tree).filter(|n| *n >= 0.0).map(|n| n as u32);
            match (side, n) {
                (0, Some(n)) => EditorEvent::Edit(Edit::TeamMin(n)),
                (_, Some(n)) => EditorEvent::Edit(Edit::TeamMax(n)),
                (_, None) => EditorEvent::Consumed,
            }
        } else if id == self.professions {
            EditorEvent::PickProfessions
        } else if id == self.include {
            EditorEvent::PickInclude
        } else if id == self.exclude {
            EditorEvent::PickExclude
        } else if id == self.add {
            EditorEvent::AddEntry
        } else if id == self.save {
            EditorEvent::Save
        } else if id == self.reset {
            self.ask_reset(tree);
            EditorEvent::Consumed
        } else {
            return self.field_event(tree, id, on, typed);
        };
        Some(event)
    }

    /// [`Self::on_notify`] of entry field `id` (`on`: a box's tick;
    /// `typed`: an edit's change); `None` when `id` is no field.
    fn field_event(
        &mut self,
        tree: &mut Tree,
        id: FrameId,
        on: Option<bool>,
        typed: bool,
    ) -> Option<EditorEvent> {
        let text = |tree: &mut Tree| {
            tree.control_mut::<EditBox>(id)
                .map_or_default(|b| String::from_utf16_lossy(b.typed_units()))
        };
        let number = |tree: &mut Tree| text(tree).trim().parse::<f32>().ok();
        let &(_, field) = self.fields.iter().find(|(f, _)| *f == id)?;
        Some(match (field, on) {
            (Field::Enabled(i), Some(on)) => EditorEvent::Edit(Edit::Enabled(i, on)),
            (Field::Filled(i), Some(on)) => EditorEvent::Edit(Edit::Filled(i, on)),
            (Field::Draw(i), Some(on)) => EditorEvent::Edit(Edit::Draw(i, on)),
            (Field::Direction(i), Some(on)) => EditorEvent::Edit(Edit::Direction(i, on)),
            (Field::ArrowSize(i), _) if typed => number(tree).map_or(EditorEvent::Consumed, |v| {
                EditorEvent::Edit(Edit::ArrowSize(i, v))
            }),
            (Field::ArrowSpacing(i), _) if typed => number(tree)
                .map_or(EditorEvent::Consumed, |v| {
                    EditorEvent::Edit(Edit::ArrowSpacing(i, v))
                }),
            (Field::Header(i), _) => EditorEvent::Edit(Edit::Select(i)),
            (Field::Name(i), _) if typed => {
                let name = text(tree);
                self.rename_header(tree, i, &name);
                EditorEvent::Edit(Edit::Name(i, name))
            }
            (Field::Lines(i), _) if typed => EditorEvent::Edit(Edit::Lines(i, text(tree))),
            (Field::Radius(i), _) if typed => number(tree).map_or(EditorEvent::Consumed, |v| {
                EditorEvent::Edit(Edit::Radius(i, v))
            }),
            (Field::Coord(at), _) if typed => number(tree).map_or(EditorEvent::Consumed, |v| {
                EditorEvent::Edit(Edit::Coord(at, v))
            }),
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a thickness"
            )]
            (Field::Thickness(i), _) if typed => number(tree)
                .filter(|v| *v >= 0.0)
                .map_or(EditorEvent::Consumed, |v| {
                    EditorEvent::Edit(Edit::Thickness(i, v as u32))
                }),
            (Field::AddCorner(i), _) => EditorEvent::Edit(Edit::AddCorner(i)),
            (Field::RemoveCorner(i, n), _) => EditorEvent::Edit(Edit::RemoveCorner(i, n)),
            (Field::Remove(i), _) => EditorEvent::Edit(Edit::Remove(i)),
            _ => EditorEvent::Consumed,
        })
    }

    /// GWToolbox's `ConfirmButton`: Reset opens a modal "Discard unsaved
    /// changes?" with OK and Cancel.
    fn ask_reset(&mut self, tree: &mut Tree) {
        if let Some(old) = self.confirm.take() {
            old.close(tree);
        }
        let body = (
            LabelText::eden(EdenText::PlaybookEditorResetConfirm),
            TextSource::Runtime,
        );
        self.confirm = Some(ConfirmBox::open_body(
            tree,
            body,
            OK_CANCEL,
            0,
            RESET_CONFIRM_NAME,
        ));
    }

    /// Reset's confirm answer since the last call: [`EditorEvent::Reset`]
    /// on OK; the box closes on either answer.
    fn take_reset(&mut self, tree: &mut Tree) -> Option<EditorEvent> {
        let yes = self.confirm.as_ref()?.take_answer(tree)?;
        if let Some(c) = self.confirm.take() {
            c.close(tree);
        }
        yes.then_some(EditorEvent::Reset)
    }

    /// Removes the window (and the map list, menu and Reset's confirm).
    pub fn close(mut self, tree: &mut Tree) {
        if let Some((m, _)) = self.menu.take() {
            m.close(tree);
        }
        if let Some(c) = self.confirm.take() {
            c.close(tree);
        }
        self.map.close(tree);
        tree.remove(self.window);
    }
}

/// "%num1% entries".
fn entries_key(n: usize) -> StringKey {
    StringKey::EdenArgs {
        text: EdenText::PlaybookEditorEntries,
        nums: [u32::try_from(n).unwrap_or(u32::MAX), 0, 0],
        strs: [None; 2],
    }
}

/// An entry's header name: its name, or "(unnamed)".
fn header_name(name: &str) -> LabelText {
    if name.is_empty() {
        LabelText::eden(EdenText::PlaybookEditorUnnamed)
    } else {
        LabelText::Authored(RichText::from_text(name))
    }
}

/// An entry's collapsing header (`CollapsingHeader`), open or closed.
fn header(name: &str, open: bool) -> GroupHeader {
    GroupHeader {
        name: header_name(name),
        open,
        fixed: false,
    }
}

#[cfg(test)]
mod tests;
