//! GWToolbox's Agent
//! Appearance window (`Windows/AgentAppearanceWindow.cpp` `Draw` /
//! `CustomAgent::DrawSettings`, `e5189c58c`): the rules listed, one added or
//! deleted, and the selected rule's first settings — Active, Layer
//! (`layer_names`, `.cpp` 57), the agent type (`agent_type_options`' first
//! five, `.h` 140-146), Color (`0xAARRGGBB`, its override on when set),
//! Scale and Shape (`shape_items`, `.cpp` 1200). The rules and the file are
//! the host's (`eden_client::qol::agent_appearance::rules_file`).
//!
//! **OURS**, recorded: GWToolbox's window is `ImGui` (no client form), so
//! this is built from the client's controls as Eden's other GWToolbox
//! windows are (`hotkeys_window`): the client's captioned window, a drop list
//! picks the rule (GWToolbox lists them as collapsible headers), the colour
//! is typed (GWToolbox's hue wheel). The defaults block (`DrawSettings`, `.cpp`
//! 714-731), always shown; its colours typed, its sliders typed boxes. The
//! block at the top as GWToolbox draws it (in two columns, no heading:
//! GWToolbox has none), the filter box beside Add (`.cpp` 733-751: it hides
//! list rows only) and the "Preview layer" list with the target readout under
//! the right column (`.cpp` 828-861). The rule's Label and Group boxes head the
//! right column; **OURS**: the Label box has no generated hint (GWToolbox's
//! `DefaultLabel`), the rule list's row shows it. Under the filter row: Clone
//! (a row's copy button), "Export rules..." and "Import rules..." (the
//! footer's; an import appends), and "Bulk actions" ([`BULK`]) on the rules the
//! filter shows. A rule list row dragged onto another moves its rule there (the
//! table's drag).
//!
//! Source: layout and labels from GWToolbox++ `AgentAppearanceWindow`.

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::form::{self, Grow};
use super::measure::{self, Measure};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{BORDER_SUM, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::colour_pick::{self, ColourButton, HexFormat};
use super::widgets::drop_list::{self, DropList};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Control, FrameId, FrameSpec, Nonclient, Notify, Rect, Resources, TextSource, Tree, Unit,
};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenAgentAppearance";
/// The window's style word: a caption and a close box.
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// The client size (**OURS**). As tall as the
/// right column (the defaults band, eleven rows with the encoded name,
/// "Preview layer") and the longest readout, so the tighter rows leave no
/// empty band below. `ec1649b4a`: or as tall as the left column, when its
/// Targettable row makes it the taller.
pub const SIZE: [Unit; 2] = [840.0, BAND + max(LEFT_H, RIGHT_H)];
/// The right column under the band: Label, Group, Stop, three lists, the
/// [`ALLEGIANCES`] boxes, seven text rows ([`RIGHT_ROWS`]), "Preview
/// layer", the readout.
#[allow(clippy::cast_precision_loss, reason = "a row count")]
const RIGHT_H: Unit = GAP + (RIGHT_ROWS + 1) as Unit * PITCH + READOUT_LINES * READOUT_H + GAP;
/// The right column's rows above "Preview layer".
const RIGHT_ROWS: usize = 6 + grid_rows(ALLEGIANCES.len()) + 7;
/// The left column under the band: the rule, the filter row, Clone /
/// Export / Import, "Bulk actions" (and its gap), "Active", "Selectable",
/// Layer, the [`TYPES`] boxes, Shape, "Filled", the [`EDITS`] and the
/// [`STATES`] rows by [`PITCH`], then "Outposts only".
#[allow(clippy::cast_precision_loss, reason = "a row count")]
const LEFT_H: Unit = 2.0 * GAP
    + (9 + grid_rows(TYPES.len()) + EDITS.len() + STATES.len()) as Unit * PITCH
    + LINE_H
    + GAP;

/// A box grid's rows: two boxes a row.
const fn grid_rows(boxes: usize) -> usize {
    boxes.div_ceil(2)
}

const fn max(a: Unit, b: Unit) -> Unit {
    if a > b { a } else { b }
}
/// The readout's most lines (`qol::agent_appearance::preview_lines`: the
/// target line and four).
const READOUT_LINES: Unit = 5.0;
/// One column's design width (the rows above in the left
/// one, the rest rows in the right one); a wider body widens it
/// ([`AppearanceWindow::lay`]).
const COLUMN_W: Unit = 420.0;
/// A line's height and the gap under it: the shared
/// form row (`super::form`: a button's native height, 32 at the default
/// scale; rows step by [`PITCH`]).
const LINE_H: Unit = 32.0;
const GAP: Unit = super::form::ROW_GAP;
///From one row's top to
/// the next's: the controls' drawn bodies [`GAP`] apart, the rects
/// overlapping by the art's clear rows (`super::form::BUTTON_STACK_GAP`; the
/// shared form pitch left 15 units between them).
const PITCH: Unit = LINE_H + super::form::BUTTON_STACK_GAP;
/// The defaults band's height ([`BAND_LINES`]
/// rows, two columns) above the rule rows.
#[allow(clippy::cast_precision_loss, reason = "a row count")]
const BAND: Unit = BAND_LINES as Unit * PITCH;
/// The target readout's line height (**OURS**).
const READOUT_H: Unit = 24.0;
/// The least of the body shown on a small screen.
const MIN_VISIBLE: Unit = 200.0;
/// The labels' column width (**OURS**; 160, so
/// "Target Border thickness" keeps to one line).
const LABEL_W: Unit = 160.0;
/// `layer_names` (`.cpp` 57): the first and the last named, the others a
/// number.
pub const LAYERS: [Result<EdenText, &str>; 5] = [
    Ok(EdenText::AppearanceLayerPrimary),
    Err("2"),
    Err("3"),
    Err("4"),
    Ok(EdenText::AppearanceLayerBack),
];
/// `f286acaf6` `agent_type_choices`: the "Agent types" boxes (several per
/// rule): Item, Gadget, NPC, Player, Other.
pub const TYPES: [EdenText; 5] = [
    EdenText::AppearanceTypeItem,
    EdenText::AppearanceTypeGadget,
    EdenText::AppearanceTypeNpc,
    EdenText::AppearanceTypePlayer,
    EdenText::AppearanceTypeOther,
];
/// `f286acaf6` `allegiance_choices`: the "Allegiance" boxes (several per
/// rule; none ticked: any).
pub const ALLEGIANCES: [EdenText; 6] = [
    EdenText::TargetInfoAlly,
    EdenText::TargetInfoNeutral,
    EdenText::TargetInfoEnemy,
    EdenText::TargetInfoSpiritPet,
    EdenText::TargetInfoMinion,
    EdenText::TargetInfoNpc,
];
/// `shape_items` (`f286acaf6`): Inherit, then Tear, Circle, Square, Star
/// (the big circle is gone: a circle with its size).
pub const SHAPES: [EdenText; 5] = [
    EdenText::AppearanceShapeInherit,
    EdenText::AppearanceShapeTear,
    EdenText::AppearanceShapeCircle,
    EdenText::AppearanceShapeSquare,
    EdenText::AppearanceShapeStar,
];
/// The left column's typed rows: Color (a colour field), then Scale,
/// Brightness and the circle's Line thickness (empty: no override).
pub const EDITS: [EdenText; 4] = [
    EdenText::AppearanceColour,
    EdenText::AppearanceScale,
    EdenText::AppearanceBrightness,
    EdenText::AppearanceLineThickness,
];

/// The state rows (`CustomAgent::DrawSettings`,
/// `.cpp` 1126-1168), each a drop list: its label and items.
/// Target (`target_states`), Boss / Dead / Quest (`StateCombo`s,
/// Any, then the two), Combat / Weapon (`ec1649b4a`: Any
/// first, as every row), Targettable (`ec1649b4a`; **OURS**: shown for
/// every type, GWToolbox draws it for a gadget rule only).
pub const STATES: [(EdenText, &[EdenText]); 7] = [
    (
        EdenText::AppearanceTarget,
        &[
            EdenText::AppearanceAny,
            EdenText::AppearanceTargeted,
            EdenText::AppearanceNotTargeted,
            EdenText::AppearanceMarked,
        ],
    ),
    (
        EdenText::AppearanceBoss,
        &[
            EdenText::AppearanceAny,
            EdenText::AppearanceBossYes,
            EdenText::AppearanceBossNo,
        ],
    ),
    (
        EdenText::AppearanceDead,
        &[
            EdenText::AppearanceAny,
            EdenText::AppearanceDeadYes,
            EdenText::AppearanceDeadNo,
        ],
    ),
    (
        EdenText::AppearanceQuest,
        &[
            EdenText::AppearanceAny,
            EdenText::AppearanceQuestYes,
            EdenText::AppearanceQuestNo,
        ],
    ),
    (
        EdenText::AppearanceCombat,
        &[
            EdenText::AppearanceAny,
            EdenText::AppearanceInCombat,
            EdenText::AppearanceNotInCombat,
        ],
    ),
    (
        EdenText::AppearanceWeapon,
        &[
            EdenText::AppearanceAny,
            EdenText::AppearanceHasWeapon,
            EdenText::AppearanceNoWeapon,
        ],
    ),
    (
        EdenText::AppearanceTargettable,
        &[
            EdenText::AppearanceAny,
            EdenText::AppearanceTargettableYes,
            EdenText::AppearanceTargettableNo,
        ],
    ),
];

/// The right column's drop lists (`.cpp` 54-55,
/// `.h` 149-154): player relation (`agent_type_options`' relation part),
/// profession (`profession_names`: "Any", then the client's names,
/// `more_items`), the name's language (`f286acaf6` `language_items`;
/// **OURS**: each language by its own name, as the Options list them).
pub const MORE: [(EdenText, &[EdenText]); 3] = [
    (
        EdenText::AppearanceRelation,
        &[
            EdenText::AppearanceAny,
            EdenText::AppearanceRelationSelf,
            EdenText::AppearanceRelationOther,
            EdenText::AppearanceRelationFriend,
            EdenText::AppearanceRelationGuild,
            EdenText::AppearanceRelationMyParty,
            EdenText::AppearanceRelationInParty,
        ],
    ),
    (EdenText::AppearanceProfession, &[EdenText::AppearanceAny]),
    (
        EdenText::AppearanceLanguage,
        &[
            EdenText::AppearanceLanguageCurrent,
            EdenText::LanguageNameEnglish,
            EdenText::LanguageNameKorean,
            EdenText::LanguageNameFrench,
            EdenText::LanguageNameGerman,
            EdenText::LanguageNameItalian,
            EdenText::LanguageNameSpanish,
            EdenText::LanguageNameTraditionalChinese,
            EdenText::LanguageNameJapanese,
            EdenText::LanguageNamePolish,
            EdenText::LanguageNameRussian,
        ],
    ),
];
/// The professions the profession row lists after "Any".
const PROFESSIONS: core::ops::RangeInclusive<u8> = 1..=10;
/// The [`TEXTS`] boxes' prompts (maps, the colours,
/// the encoded name's example).
const TEXT_PROMPTS: [Option<EdenText>; 9] = [
    None,
    None,
    Some(EdenText::AppearanceMapsPrompt),
    Some(EdenText::AppearanceHexNonePrompt),
    Some(EdenText::AppearanceThicknessNonePrompt),
    Some(EdenText::AppearanceHexNonePrompt),
    Some(EdenText::AppearanceEncNamePrompt),
    None,
    None,
];
/// The right column's text rows (`.cpp` 1115-1194): identifier, match
/// name, map ids, border colour, border thickness, text colour; the
/// encoded name (**OURS**: GWToolbox draws it after
/// the match name); the rule's Label (`name`) and Group (`group`), drawn at
/// the column's top (`DrawSettings` puts them after Active).
pub const TEXTS: [EdenText; 9] = [
    EdenText::AppearanceIdentifier,
    EdenText::AppearanceMatchName,
    EdenText::AppearanceMaps,
    EdenText::AppearanceBorderColour,
    EdenText::AppearanceBorderThickness,
    EdenText::AppearanceTextColour,
    EdenText::AppearanceEncodedName,
    EdenText::AppearanceLabel,
    EdenText::AppearanceGroup,
];
/// The [`TEXTS`] rows drawn first: Label and Group.
const TOP_TEXTS: usize = 7;
/// The [`TEXTS`] row of the border's thickness.
const BORDER_THICKNESS_TEXT: usize = 4;
/// The [`TEXTS`] row of the encoded name.
pub const ENC_NAME_TEXT: usize = 6;

/// (`ParseEncName`'s "Invalid encoded name"): the units of every word of
/// an encoded name that does not parse, marked red in its box.
fn invalid_enc_units(units: &[u16]) -> Vec<bool> {
    let mut out = vec![false; units.len()];
    let is_space = |u: u16| char::from_u32(u32::from(u)).is_some_and(char::is_whitespace);
    let mut start = 0;
    while start < units.len() {
        let Some(len) = units
            .get(start..)
            .map(|rest| rest.iter().take_while(|&&u| !is_space(u)).count())
        else {
            break;
        };
        if len == 0 {
            start = start.saturating_add(1);
            continue;
        }
        let end = start.saturating_add(len);
        let word = String::from_utf16_lossy(units.get(start..end).unwrap_or_default());
        if eden_client::qol::agent_appearance::parse_enc_name(&word).is_none() {
            for m in out.get_mut(start..end).into_iter().flatten() {
                *m = true;
            }
        }
        start = end;
    }
    out
}

/// The defaults block's text rows (`.cpp`
/// 715-730, the shape's drop list between the first two): Default Size,
/// Default Color, Agent / Target Border thickness, Agent modifier, Agent
/// damaged modifier; `f286acaf6`: the default circle's Line thickness
/// (`DrawCircleStyle(default_circle)`, under "Filled").
pub const DEFAULT_TEXTS: [EdenText; 7] = [
    EdenText::AppearanceDefaultSize,
    EdenText::AppearanceDefaultColour,
    EdenText::AppearanceAgentBorder,
    EdenText::AppearanceTargetBorder,
    EdenText::AppearanceAgentModifier,
    EdenText::AppearanceDamagedModifier,
    EdenText::AppearanceLineThickness,
];
/// Each [`DEFAULT_TEXTS`] box's line in the band (0-4 the left column,
/// 5-9 the right one): Size, then Shape (1), Filled (2) and Line
/// thickness (3), Color, the borders and the modifiers.
const DEFAULT_ROWS: [usize; 7] = [0, 4, 5, 6, 7, 8, 3];
/// The band's lines per column.
const BAND_LINES: usize = 5;

/// The defaults block as the window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DefaultsView {
    /// "Default Shape": the [`SHAPES`] row less one.
    pub shape: usize,
    /// The default circle's "Filled".
    pub circle_filled: bool,
    /// The [`DEFAULT_TEXTS`] as typed.
    pub texts: [String; 7],
}

/// The "Preview layer" row and the target
/// readout (the host's text, `qol::agent_appearance::preview_lines`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreviewView {
    /// The [`LAYERS`] row.
    pub layer: usize,
    /// The readout's lines.
    pub lines: Vec<String>,
}

/// The selected rule as the editor shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the editor's independent check boxes, one field each"
)]
pub struct RuleView {
    /// `active`.
    pub active: bool,
    /// `selectable`.
    pub selectable: bool,
    /// The [`LAYERS`] row.
    pub layer: usize,
    /// The [`TYPES`] boxes ticked.
    pub types: [bool; 5],
    /// The [`ALLEGIANCES`] boxes ticked.
    pub allegiances: [bool; 6],
    /// The [`SHAPES`] row (Inherit: no shape override).
    pub shape: usize,
    /// The circle's "Filled".
    pub circle_filled: bool,
    /// The [`EDITS`] as typed: the colour (`0xAARRGGBB`), scale,
    /// brightness, line thickness (each empty: no override).
    pub edits: [String; 4],
    /// The [`STATES`] rows.
    pub states: [usize; 7],
    /// `outpost_only`.
    pub outpost_only: bool,
    /// The [`MORE`] rows.
    pub more: [usize; 3],
    /// The [`TEXTS`] as typed.
    pub texts: [String; 9],
    /// `stop_processing_rules`.
    pub stop: bool,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppearanceView {
    /// One label per rule.
    pub rows: Vec<String>,
    /// The selected rule.
    pub selected: Option<(usize, RuleView)>,
    /// The defaults block.
    pub defaults: DefaultsView,
    /// The filter as typed (set on open).
    pub filter: String,
    /// The preview layer and the target readout.
    pub preview: PreviewView,
}

/// What a press asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppearanceAction {
    /// The close box.
    Closed,
    /// A rule picked.
    Select(usize),
    /// "Add".
    Add,
    /// Delete the selected.
    Delete,
    /// Active on / off.
    Active(bool),
    /// A [`LAYERS`] row.
    Layer(usize),
    /// "Selectable" on / off.
    Selectable(bool),
    /// [`TYPES`] box `.0` ticked (`.1`) or not.
    AgentType(usize, bool),
    /// [`ALLEGIANCES`] box `.0` ticked (`.1`) or not.
    Allegiance(usize, bool),
    /// A [`SHAPES`] row.
    Shape(usize),
    /// The circle's "Filled" on / off.
    CircleFilled(bool),
    /// [`EDITS`] row `.0`'s text changed.
    Edit(usize, String),
    /// The default circle's "Filled" on / off.
    DefaultCircleFilled(bool),
    /// [`STATES`] row `.0` set to item `.1`.
    State(usize, usize),
    /// "Outposts only".
    OutpostOnly(bool),
    /// [`MORE`] row `.0` set to item `.1`.
    More(usize, usize),
    /// [`TEXTS`] row `.0`'s text changed.
    Text(usize, String),
    /// "Stop processing this layer".
    Stop(bool),
    /// "Default Shape" set to `Shape_e` `.0`.
    DefaultShape(usize),
    /// [`DEFAULT_TEXTS`] row `.0`'s text changed.
    DefaultText(usize, String),
    /// The filter text changed.
    Filter(String),
    /// A "Preview layer" row.
    PreviewLayer(usize),
    /// "Move rule up" / "Move rule down".
    MoveUp,
    /// See [`Self::MoveUp`].
    MoveDown,
    /// "Restore Defaults", confirmed.
    RestoreDefaults,
    /// "Clone" (`clone_from`): a copy of the selected rule after it, then
    /// selected.
    Clone,
    /// "Export rules..." (`ExportRules`): every rule to a file.
    Export,
    /// "Import rules..." (`ImportRules`): a file's rules appended.
    Import,
    /// The rule list's row `.0` dragged onto row `.1` (rows as shown).
    Reorder(usize, usize),
    /// A "Bulk actions" row, on the rules the filter shows.
    Bulk(BulkAction),
}

/// The "Bulk actions" list's rows after its first ("Pick an action"):
/// GWToolbox's bulk popup (Enable, Disable, Bulk edit..., Export...) on
/// the rules the filter shows. **OURS**: GWToolbox ticks rules one by one;
/// its "Bulk edit..." copies the fields changed in a draft, Eden's copies
/// the selected rule's look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkAction {
    /// Every shown rule active.
    Enable,
    /// Every shown rule inactive.
    Disable,
    /// The selected rule's look (`BulkField`s but Active) on every shown
    /// rule.
    CopyLook,
    /// The shown rules to a file.
    Export,
}

/// The "Bulk actions" rows: the prompt, then [`BulkAction`]'s.
pub const BULK: [(EdenText, Option<BulkAction>); 5] = [
    (EdenText::AppearanceBulkPick, None),
    (EdenText::AppearanceBulkEnable, Some(BulkAction::Enable)),
    (EdenText::AppearanceBulkDisable, Some(BulkAction::Disable)),
    (EdenText::AppearanceBulkCopy, Some(BulkAction::CopyLook)),
    (EdenText::AppearanceBulkExport, Some(BulkAction::Export)),
];

/// An edit box in form row `row`, its drawn frame on
/// the buttons' rows (`super::toolbox::edit_beside_button`).
fn edit_rect(row: Rect) -> Rect {
    super::toolbox::edit_beside_button(row, row)
}

/// A box with `prompt` shown while empty.
fn prompted(max: u32, prompt: Option<EdenText>) -> EditBox {
    let mut b = EditBox::new();
    b.set_max_char_count(max);
    b.set_prompt(prompt.map(|text| StringKey::Eden { text, num: None }));
    b
}

/// A colour field (a label, a colour square and a hex value) in form row `row`
/// (`colour_pick::add_field`, GWToolbox's `0xAARRGGBB`), its hex edit empty
/// with `prompt`; the field and the edit.
fn colour_field(
    tree: &mut Tree,
    parent: FrameId,
    row: Rect,
    prompt: EdenText,
) -> (FrameId, FrameId) {
    let field = colour_pick::add_field(tree, parent, row, 0, HexFormat::Word);
    let edit = tree
        .control_mut::<ColourButton>(field)
        .and_then(|b| b.hex())
        .map_or(field, |(e, _)| e);
    if let Some(b) = tree.control_mut::<EditBox>(edit) {
        b.set_prompt(Some(StringKey::Eden {
            text: prompt,
            num: None,
        }));
        let _ = b.set_text(&[]);
    }
    (field, edit)
}

/// `text` into the edit box `edit` unless it already holds it, so a refill
/// keeps the caret of the box being typed in.
fn set_typed(tree: &mut Tree, edit: FrameId, text: &str) {
    if let Some(b) = tree.control_mut::<EditBox>(edit) {
        let units: Vec<u16> = text.encode_utf16().collect();
        if b.typed_units() != units.as_slice() {
            let _ = b.set_text(&units);
        }
    }
}

fn plain(text: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(text))
}

/// A [`MORE`] row's drop-list items as listed; the profession row then names
/// the professions in the game's language (the client's profession strings,
/// GWToolbox's `GetProfessionName`).
fn more_items(row: EdenText, items: &[EdenText]) -> Vec<LabelText> {
    let mut out: Vec<LabelText> = items.iter().map(|&t| LabelText::eden(t)).collect();
    if row == EdenText::AppearanceProfession {
        out.extend(
            PROFESSIONS
                .filter_map(eden_client::profession_string_id)
                .map(|id| LabelText::Client(TextSlot::new(StringKey::Id(id)))),
        );
    }
    out
}

/// The [`LAYERS`] rows' items.
fn layer_items() -> Vec<LabelText> {
    LAYERS
        .iter()
        .map(|l| l.map_or_else(plain, LabelText::eden))
        .collect()
}

/// The open window.
#[derive(Debug)]
pub struct AppearanceWindow {
    /// The window.
    pub window: FrameId,
    /// The scrolled body every control sits in.
    body: FrameId,
    /// The rule list.
    pub rules: FrameId,
    /// Add and Delete.
    pub add: FrameId,
    /// Delete.
    pub delete: FrameId,
    /// Clone, "Export rules..." and "Import rules...".
    pub files: [FrameId; 3],
    /// The "Bulk actions" list ([`BULK`]).
    pub bulk: FrameId,
    /// Active.
    pub active: FrameId,
    /// "Selectable".
    pub selectable: FrameId,
    /// The two drop lists: layer, shape.
    pub lists: [FrameId; 2],
    /// The [`TYPES`] boxes.
    pub types: [FrameId; 5],
    /// The circle's "Filled".
    pub circle_filled: FrameId,
    /// The [`EDITS`] boxes.
    pub edits: [FrameId; 4],
    /// The [`STATES`] drop lists.
    pub states: [FrameId; 7],
    /// "Outposts only".
    pub outpost: FrameId,
    /// The right column.
    pub right: RightColumn,
    /// The defaults block.
    pub defaults: DefaultsBlock,
    /// The filter box.
    pub filter: FrameId,
    /// The "Preview layer" list.
    pub preview_layer: FrameId,
    /// The readout's labels, their design top left and the text they show.
    readout: (Vec<FrameId>, (Unit, Unit), Vec<String>),
    /// Every body frame's design place (the readout's labels aside);
    /// [`Self::lay`] alone moves the frames from it.
    placed: Vec<Placed>,
    /// The outer view's rect and the filter row's widths the body was last
    /// laid out for, and its columns then.
    laid: Option<(Rect, Option<[Unit; 2]>, Columns)>,
    /// The size the last refit gave it (a grip size is kept until the fit
    /// changes).
    sized: Option<[Unit; 2]>,
    /// Add's and Delete's native widths, once measured
    /// ([`Self::fit_filter_row`]).
    filter_fit: Option<[Unit; 2]>,
    /// Restore Defaults' confirm, while open
    /// (`SmallConfirmButton`).
    confirm: Option<super::item_drop::DropConfirm>,
    /// The colour fields and their hex edits (the edits
    /// are the ids in `defaults.texts`, `edits` and `right.texts`).
    colour_fields: Vec<(FrameId, FrameId)>,
    /// The editor's frames (hidden with no selection).
    editor: Vec<FrameId>,
    view: AppearanceView,
}

/// The right column's frames.
#[derive(Debug, Clone, Copy)]
pub struct RightColumn {
    /// "Stop processing this layer".
    pub stop: FrameId,
    /// The [`MORE`] drop lists.
    pub more: [FrameId; 3],
    /// The [`ALLEGIANCES`] boxes.
    pub allegiances: [FrameId; 6],
    /// The [`TEXTS`] boxes.
    pub texts: [FrameId; 9],
}

/// A check box at `r`.
fn check(tree: &mut Tree, window: FrameId, r: Rect, text: LabelText) -> FrameId {
    tree.add(
        window,
        FrameSpec::new(r, Box::new(CheckBox::new(text, TextSource::Runtime, false))),
    )
}

/// A row's label `text` at `r`, which takes no press.
fn row_label(tree: &mut Tree, window: FrameId, r: Rect, text: EdenText) -> FrameId {
    let label = Label::new(
        LabelText::eden(text),
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE),
    );
    let id = tree.add(window, FrameSpec::new(r, Box::new(label)));
    tree.set_mouse_enabled(id, false);
    id
}

/// `labels`' boxes from `(x, y)` in `w`, two a row (the `CheckboxFlags`
/// rows of GWToolbox's combo, laid open).
fn check_grid<const N: usize>(
    tree: &mut Tree,
    window: FrameId,
    (x, y, w): (Unit, Unit, Unit),
    labels: [LabelText; N],
) -> [FrameId; N] {
    let half = (w - GAP) * 0.5;
    let mut out = [window; N];
    for (k, (slot, text)) in out.iter_mut().zip(labels).enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "a few boxes")]
        let (col, row) = ((k % 2) as Unit, k.div_euclid(2) as Unit);
        *slot = check(
            tree,
            window,
            Rect::new(x + col * (half + GAP), y + row * PITCH, half, LINE_H),
            text,
        );
    }
    out
}

impl RightColumn {
    /// The column at `x0` from `top` in `window`; its frames join `editor`;
    /// its colour fields and their hex edits.
    #[allow(clippy::arithmetic_side_effects, reason = "constant row counts")]
    fn add(
        tree: &mut Tree,
        window: FrameId,
        (x0, top): (Unit, Unit),
        editor: &mut Vec<FrameId>,
    ) -> (Self, Vec<(FrameId, FrameId)>) {
        let w = COLUMN_W - 2.0 * GAP;
        let (fx, fw) = (x0 + LABEL_W, w - LABEL_W);
        // Label and Group first, then the rest.
        #[allow(clippy::cast_precision_loss, reason = "two rows")]
        let mut y = top + GAP + (TEXTS.len() - TOP_TEXTS) as Unit * PITCH;
        let stop = check(
            tree,
            window,
            Rect::new(x0, y, w, LINE_H),
            LabelText::eden(EdenText::AppearanceStop),
        );
        editor.push(stop);
        y += PITCH;
        let label = |tree: &mut Tree, y: Unit, text: EdenText, editor: &mut Vec<FrameId>| {
            editor.push(row_label(
                tree,
                window,
                Rect::new(x0, y, LABEL_W, LINE_H),
                text,
            ));
        };
        let mut more = [stop; 3];
        for (slot, &(text, items)) in more.iter_mut().zip(MORE.iter()) {
            label(tree, y, text, editor);
            *slot = tree.add(
                window,
                FrameSpec::new(
                    Rect::new(fx, y, fw, LINE_H),
                    Box::new(DropList::new(
                        more_items(text, items),
                        TextSource::Runtime,
                        0,
                    )),
                ),
            );
            editor.push(*slot);
            y += PITCH;
        }
        // `f286acaf6`: the allegiances as boxes, several per rule.
        label(tree, y, EdenText::AppearanceAllegiance, editor);
        let allegiances = check_grid(tree, window, (fx, y, fw), ALLEGIANCES.map(LabelText::eden));
        editor.extend(allegiances);
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let grid_h = grid_rows(ALLEGIANCES.len()) as Unit * PITCH;
        y += grid_h;
        let mut texts = [stop; 9];
        let mut fields = Vec::new();
        let rest = y;
        for (k, (slot, &text)) in texts.iter_mut().zip(TEXTS.iter()).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "two rows")]
            let y = if k < TOP_TEXTS {
                rest + k as Unit * PITCH
            } else {
                top + GAP + (k - TOP_TEXTS) as Unit * PITCH
            };
            label(tree, y, text, editor);
            let row = Rect::new(fx, y, fw, LINE_H);
            // The border and text colours, colour fields.
            if let Some(prompt) = TEXT_PROMPTS.get(k).copied().flatten()
                && prompt == EdenText::AppearanceHexNonePrompt
            {
                let (field, edit) = colour_field(tree, window, row, prompt);
                *slot = edit;
                fields.push((field, edit));
                editor.push(field);
            } else {
                let mut b = prompted(128, TEXT_PROMPTS.get(k).copied().flatten());
                if k == ENC_NAME_TEXT {
                    b.set_validator(Some(invalid_enc_units));
                }
                *slot = tree.add(window, FrameSpec::new(edit_rect(row), Box::new(b)));
                editor.push(*slot);
            }
        }
        (
            Self {
                stop,
                more,
                allegiances,
                texts,
            },
            fields,
        )
    }
}

/// The defaults block's frames.
#[derive(Debug, Clone, Copy)]
pub struct DefaultsBlock {
    /// "Default Shape".
    pub shape: FrameId,
    /// The default circle's "Filled".
    pub circle_filled: FrameId,
    /// The [`DEFAULT_TEXTS`] boxes.
    pub texts: [FrameId; 7],
    /// Move up, Move down and Restore Defaults
    /// (`Draw` 783-797, 820), on the right column's fourth line.
    pub buttons: [FrameId; 3],
}

impl DefaultsBlock {
    /// The block in two columns from `(left, top)` of `window`: Size, Shape,
    /// Color and the agent border on the left, the rest on the right
    /// (GWToolbox's order, top to bottom); its colour fields and their hex
    /// edits.
    fn add(
        tree: &mut Tree,
        window: FrameId,
        (left, top): (Unit, Unit),
    ) -> (Self, Vec<(FrameId, FrameId)>) {
        let w = COLUMN_W - 2.0 * GAP;
        let row = |k: usize| {
            let (column, line) = if k < BAND_LINES {
                (0.0, k)
            } else {
                (1.0, k.saturating_sub(BAND_LINES))
            };
            #[allow(clippy::cast_precision_loss, reason = "five rows")]
            let line = line as Unit;
            // The right column's x, as the rule rows'.
            let x0 = left + GAP + column * COLUMN_W;
            (x0, top + GAP + line * PITCH)
        };
        let label = |tree: &mut Tree, (x0, y): (Unit, Unit), text: EdenText| {
            row_label(tree, window, Rect::new(x0, y, LABEL_W, LINE_H), text);
        };
        let field = |(x0, y): (Unit, Unit)| Rect::new(x0 + LABEL_W, y, w - LABEL_W, LINE_H);
        label(tree, row(1), EdenText::AppearanceDefaultShape);
        let shape = tree.add(
            window,
            FrameSpec::new(
                field(row(1)),
                Box::new(DropList::new(
                    SHAPES.iter().skip(1).map(|&t| LabelText::eden(t)).collect(),
                    TextSource::Runtime,
                    0,
                )),
            ),
        );
        // `f286acaf6` `DrawCircleStyle(default_circle)`: "Filled" under the
        // shape (GWToolbox shows the two rows for a circle only).
        let (cx, cy) = row(2);
        let circle_filled = check(
            tree,
            window,
            Rect::new(cx, cy, w, LINE_H),
            LabelText::eden(EdenText::AppearanceFilled),
        );
        let mut texts = [window; 7];
        let mut fields = Vec::new();
        for (k, (slot, &text)) in texts.iter_mut().zip(DEFAULT_TEXTS.iter()).enumerate() {
            let at = row(DEFAULT_ROWS.get(k).copied().unwrap_or(0));
            label(tree, at, text);
            // Default Color and the two modifiers: colour fields.
            if matches!(k, 1 | 4 | 5) {
                let prompt = EdenText::AppearanceHexPrompt;
                let (f, edit) = colour_field(tree, window, field(at), prompt);
                *slot = edit;
                fields.push((f, edit));
            } else {
                let b = prompted(16, None);
                *slot = tree.add(window, FrameSpec::new(edit_rect(field(at)), Box::new(b)));
            }
        }
        // The three buttons share the free line.
        let (bx, by) = row(2 * BAND_LINES - 1);
        let bw = (w - 2.0 * GAP) / 3.0;
        let mut buttons = [window; 3];
        for (k, (slot, text)) in buttons
            .iter_mut()
            .zip([
                EdenText::AppearanceMoveUp,
                EdenText::AppearanceMoveDown,
                EdenText::AppearanceRestore,
            ])
            .enumerate()
        {
            #[allow(clippy::cast_precision_loss, reason = "three buttons")]
            let x = bx + k as Unit * (bw + GAP);
            *slot = tree.add(
                window,
                FrameSpec::new(
                    Rect::new(x, by, bw, LINE_H),
                    Box::new(Button::new(
                        LabelText::eden(text),
                        TextSource::Runtime,
                        ButtonSkin::Standard,
                    )),
                ),
            );
        }
        (
            Self {
                shape,
                circle_filled,
                texts,
                buttons,
            },
            fields,
        )
    }
}

/// A body frame: its rect in the design layout (two columns [`COLUMN_W`]
/// wide, the body's origin at 0, 0) and how it takes a wider column.
#[derive(Clone, Copy, Debug)]
struct Placed {
    id: FrameId,
    rect: Rect,
    grow: Grow,
}

/// The body's layout at one width: two columns side by side, or one (the
/// defaults band's right half under its left half, then the left column,
/// then the right column).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    /// Two side by side.
    two: bool,
    /// What each column is wider than [`COLUMN_W`].
    extra: Unit,
    /// How far the left column (with the band) reaches down in the design
    /// layout.
    left_bottom: Unit,
    /// The least size the content takes.
    content: [Unit; 2],
}

impl Columns {
    /// Whether `r` is in the design layout's right column.
    fn right(r: Rect) -> bool {
        r.x >= COLUMN_W - 1.0
    }

    /// `placed`'s columns in a body `width` wide.
    fn at(placed: &[Placed], width: Unit) -> Self {
        let bottom = |right: bool, least: Unit| {
            placed
                .iter()
                .filter(|p| Self::right(p.rect) == right)
                .map(|p| p.rect.bottom())
                .fold(least, Unit::max)
        };
        let (two, extra) = form::columns(width, COLUMN_W);
        let left_bottom = bottom(false, BAND);
        let content = if two {
            SIZE
        } else {
            [COLUMN_W, left_bottom + bottom(true, SIZE[1])]
        };
        Self {
            two,
            extra,
            left_bottom,
            content,
        }
    }

    /// Where design rect `r` goes.
    fn place(&self, r: Rect, grow: Grow) -> Rect {
        let (band, right) = (r.y < BAND, Self::right(r));
        let x0 = if right { COLUMN_W } else { 0.0 };
        let mut at = grow.widen(Rect { x: r.x - x0, ..r }, self.extra);
        if self.two {
            at.x += if right { COLUMN_W + self.extra } else { 0.0 };
        } else {
            at.y += match (band, right) {
                (true, false) => 0.0,
                (_, false) | (true, true) => BAND,
                (false, true) => self.left_bottom,
            };
        }
        at
    }
}

/// The filter row's rects (the filter, Add, Delete) from their placed ones:
/// Add and Delete `buttons` wide at the row's right edge, the filter filling
/// the rest.
fn filter_row([f, a, d]: [Rect; 3], buttons: [Unit; 2]) -> [Rect; 3] {
    let (left, right) = (f.x, d.right());
    // A label wider than the whole row keeps the filter at nothing.
    let dw = buttons[1].min((right - left).max(0.0));
    let d = Rect {
        x: right - dw,
        w: dw,
        ..d
    };
    let aw = buttons[0].min((d.x - GAP - left).max(0.0));
    let a = Rect {
        x: d.x - GAP - aw,
        w: aw,
        ..a
    };
    let f = Rect {
        w: (a.x - GAP - left).max(0.0),
        ..f
    };
    [f, a, d]
}

/// The body's size in the outer (vertical) view at `outer` for `content`:
/// the width beside the up-down bar when that shows, and the height with the
/// sideways bar's under the content when that shows.
fn body_size(outer: Rect, content: [Unit; 2]) -> [Unit; 2] {
    let mut view = ScrollView::new(content[1]);
    view.fit(outer);
    let inner_w = view.content_rect(outer).w;
    let mut probe = ScrollView::horizontal(content[0]);
    let all = Rect::new(0.0, 0.0, inner_w, content[1]);
    probe.fit(all);
    let inner_h = 2.0 * content[1] - probe.content_rect(all).h;
    view.set_content_height(inner_h);
    view.fit(outer);
    [view.content_rect(outer).w, inner_h]
}

/// The window's place on
/// a screen: at a large interface size it is cut to the screen and its body
/// scrolls (the view control each way, the client's scrolling view), centred as
/// far as it fits.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    /// The window, centred on the screen.
    window: Rect,
    /// The outer (vertical) view in the window.
    outer: Rect,
    /// The body's size inside the outer view.
    inner: [Unit; 2],
}

impl Fit {
    /// The window's place on `screen` for a body of `content` size.
    fn at(screen: Rect, content: [Unit; 2]) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let high = content[1].min((screen.h - top - bottom).max(MIN_VISIBLE));
        // Room for the up-down bar beside the content, so a
        // body as wide as the screen allows is not cut by it.
        let bar = if content[1] > high + 0.5 {
            super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP
        } else {
            0.0
        };
        let visible = [
            (content[0] + bar).min((screen.w - left - right).max(MIN_VISIBLE)),
            high,
        ];
        let (w, h) = (left + visible[0] + right, top + visible[1] + bottom);
        let window = Rect::new(
            ((screen.w - w) * 0.5).max(0.0),
            ((screen.h - h) * 0.5).max(0.0),
            w,
            h,
        );
        let outer_rect = Rect::new(left, top, visible[0], visible[1]);
        Self {
            window,
            outer: outer_rect,
            inner: body_size(outer_rect, content),
        }
    }
}

impl AppearanceWindow {
    /// The window frame itself, under the root; its client area's left and
    /// top border.
    fn add_window(tree: &mut Tree) -> (FrameId, FrameId) {
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let fit = Fit::at(screen, SIZE);
        let mut spec = FrameSpec::new(
            fit.window,
            Box::new(Window::new(
                LabelText::eden(EdenText::AppearanceTitle),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::window_styles::WindowKind::Toolbox,
            [0.0, 0.0],
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some(FRAME_NAME));
        tree.set_toolbox_look(window);
        let mut outer = ScrollView::new(fit.inner[1]);
        outer.set_content_height(fit.inner[1]);
        outer.fit(fit.outer);
        let outer = tree.add(window, FrameSpec::new(fit.outer, Box::new(outer)));
        tree.set_wheel_catch(outer, true);
        let [inner_w, inner_h] = fit.inner;
        let body = tree.add(
            outer,
            FrameSpec::new(
                Rect::new(0.0, 0.0, inner_w, inner_h),
                Box::new(ScrollView::horizontal(SIZE[0])),
            ),
        );
        (window, body)
    }

    /// Opens it over `view`.
    #[allow(clippy::too_many_lines, reason = "one window's frames, top to bottom")]
    pub fn open(tree: &mut Tree, view: &AppearanceView) -> Self {
        // Every control in the scrolled body, at its
        // origin (no border offset).
        let (frame, window) = Self::add_window(tree);
        let (left, top) = (0.0, 0.0);
        let add =
            |tree: &mut Tree, r: Rect, c: Box<dyn Control>| tree.add(window, FrameSpec::new(r, c));
        let (x0, w) = (left + GAP, COLUMN_W - 2.0 * GAP);
        let (fx, fw) = (x0 + LABEL_W, w - LABEL_W);
        // The defaults first, as GWToolbox draws them.
        let (defaults, mut colour_fields) = DefaultsBlock::add(tree, window, (left, top));
        let top = top + BAND;
        let mut y = top + GAP;
        let label = |tree: &mut Tree, y: Unit, text: EdenText| {
            row_label(tree, window, Rect::new(x0, y, LABEL_W, LINE_H), text)
        };
        let button = |label: EdenText| -> Box<dyn Control> {
            Box::new(Button::new(
                LabelText::eden(label),
                TextSource::Runtime,
                ButtonSkin::Standard,
            ))
        };
        let drop = |items: Vec<LabelText>| -> Box<dyn Control> {
            Box::new(DropList::new(items, TextSource::Runtime, 0))
        };
        let rule_label = label(tree, y, EdenText::AppearanceRule);
        // A row dragged onto another moves its rule (GWToolbox's table drag).
        let rules = add(
            tree,
            Rect::new(fx, y, fw, LINE_H),
            Box::new(
                DropList::new(
                    view.rows.iter().map(|r| plain(r)).collect(),
                    TextSource::Runtime,
                    0,
                )
                .with_reorder(),
            ),
        );
        y += PITCH;
        // The filter box, then Add and Delete.
        let half = (w - GAP) * 0.5;
        let quarter = (half - GAP) * 0.5;
        let mut filter_box = EditBox::new();
        filter_box.set_max_char_count(63);
        filter_box.set_prompt(Some(StringKey::Eden {
            text: EdenText::AppearanceFilterHint,
            num: None,
        }));
        let filter = add(
            tree,
            edit_rect(Rect::new(x0, y, half, LINE_H)),
            Box::new(filter_box),
        );
        let add_button = add(
            tree,
            Rect::new(x0 + half + GAP, y, quarter, LINE_H),
            button(EdenText::AppearanceAdd),
        );
        let delete = add(
            tree,
            Rect::new(x0 + half + quarter + 2.0 * GAP, y, quarter, LINE_H),
            button(EdenText::AppearanceDelete),
        );
        y += PITCH;
        // Clone (GWToolbox's per-row copy button) and the footer's
        // "Export rules..." / "Import rules...", a third each.
        let third = (w - 2.0 * GAP) / 3.0;
        let mut files = [delete; 3];
        for (k, (slot, text)) in files
            .iter_mut()
            .zip([
                EdenText::AppearanceClone,
                EdenText::AppearanceExport,
                EdenText::AppearanceImport,
            ])
            .enumerate()
        {
            #[allow(clippy::cast_precision_loss, reason = "three buttons")]
            let x = x0 + k as Unit * (third + GAP);
            *slot = add(tree, Rect::new(x, y, third, LINE_H), button(text));
        }
        y += PITCH;
        // GWToolbox's "Bulk actions" popup as a list; a pick acts and the
        // list shows its prompt again.
        let _ = label(tree, y, EdenText::AppearanceBulk);
        let bulk = add(
            tree,
            Rect::new(fx, y, fw, LINE_H),
            drop(BULK.iter().map(|&(t, _)| LabelText::eden(t)).collect()),
        );
        y += PITCH + GAP;
        let active = check(
            tree,
            window,
            Rect::new(x0, y, w, LINE_H),
            LabelText::eden(EdenText::AppearanceActive),
        );
        y += PITCH;
        // `f286acaf6`: "Selectable" under Active.
        let selectable = check(
            tree,
            window,
            Rect::new(x0, y, w, LINE_H),
            LabelText::eden(EdenText::AppearanceSelectable),
        );
        y += PITCH;
        let mut editor = vec![delete, files[0], active, selectable];
        editor.push(label(tree, y, EdenText::AppearanceLayer));
        let layer = add(tree, Rect::new(fx, y, fw, LINE_H), drop(layer_items()));
        editor.push(layer);
        y += PITCH;
        // The agent types as boxes, several per rule.
        editor.push(label(tree, y, EdenText::AppearanceType));
        let types = check_grid(tree, window, (fx, y, fw), TYPES.map(LabelText::eden));
        editor.extend(types);
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let grid_h = grid_rows(TYPES.len()) as Unit * PITCH;
        y += grid_h;
        editor.push(label(tree, y, EdenText::AppearanceShape));
        let shape = add(
            tree,
            Rect::new(fx, y, fw, LINE_H),
            drop(SHAPES.iter().map(|&t| LabelText::eden(t)).collect()),
        );
        editor.push(shape);
        y += PITCH;
        let lists = [layer, shape];
        // The circle's style (`DrawCircleStyle`): "Filled" here, its Line
        // thickness the last of the [`EDITS`].
        let circle_filled = check(
            tree,
            window,
            Rect::new(x0, y, w, LINE_H),
            LabelText::eden(EdenText::AppearanceFilled),
        );
        editor.push(circle_filled);
        y += PITCH;
        let mut edits = [active; 4];
        for (k, text) in EDITS.into_iter().enumerate() {
            editor.push(label(tree, y, text));
            let row = Rect::new(fx, y, fw, LINE_H);
            // The rule's colour, a colour field.
            let edit = if k == 0 {
                let (field, edit) =
                    colour_field(tree, window, row, EdenText::AppearanceHexNonePrompt);
                colour_fields.push((field, edit));
                editor.push(field);
                edit
            } else {
                let edit = add(tree, edit_rect(row), Box::new(prompted(16, None)));
                editor.push(edit);
                edit
            };
            if let Some(slot) = edits.get_mut(k) {
                *slot = edit;
            }
            y += PITCH;
        }
        // The state rows, then "Outposts only".
        let mut states = [active; 7];
        for (slot, &(text, items)) in states.iter_mut().zip(STATES.iter()) {
            editor.push(label(tree, y, text));
            *slot = add(
                tree,
                Rect::new(fx, y, fw, LINE_H),
                drop(items.iter().map(|&t| LabelText::eden(t)).collect()),
            );
            editor.push(*slot);
            y += PITCH;
        }
        let outpost = check(
            tree,
            window,
            Rect::new(x0, y, w, LINE_H),
            LabelText::eden(EdenText::AppearanceOutpostOnly),
        );
        editor.push(outpost);
        let (right, more_fields) =
            RightColumn::add(tree, window, (left + COLUMN_W + GAP, top), &mut editor);
        colour_fields.extend(more_fields);
        // "Preview layer" under the right column's
        // [`RIGHT_ROWS`] rows (Label, Group, the allegiance boxes), the
        // readout under it.
        let rx = left + COLUMN_W + GAP;
        #[allow(clippy::cast_precision_loss, reason = "a row count")]
        let py = top + GAP + RIGHT_ROWS as Unit * PITCH;
        row_label(
            tree,
            window,
            Rect::new(rx, py, LABEL_W, LINE_H),
            EdenText::AppearancePreviewLayer,
        );
        let preview_layer = add(
            tree,
            Rect::new(rx + LABEL_W, py, fw, LINE_H),
            drop(layer_items()),
        );
        let _ = rule_label;
        tree.raise_top_level(frame);
        let mut w = Self {
            window: frame,
            body: window,
            rules,
            add: add_button,
            delete,
            files,
            bulk,
            active,
            selectable,
            lists,
            types,
            circle_filled,
            edits,
            states,
            outpost,
            right,
            defaults,
            filter,
            preview_layer,
            readout: (Vec::new(), (rx, py + PITCH), Vec::new()),
            placed: Vec::new(),
            laid: None,
            sized: None,
            filter_fit: None,
            confirm: None,
            colour_fields,
            editor,
            view: AppearanceView::default(),
        };
        w.placed = tree
            .children(window)
            .iter()
            .filter_map(|&id| Some((id, tree.rect(id)?)))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|(id, rect)| Placed {
                id,
                rect,
                grow: w.grow_of(tree, id),
            })
            .collect();
        w.fill(tree, view, true);
        // Fitted first, then its saved place and size (the next refit keeps
        // a size it did not give).
        w.refit(tree);
        super::toolbox::place(tree, frame, super::toolbox::key::AGENT_APPEARANCE);
        w
    }

    /// How body frame `id` takes a wider column: a label stays, a row's
    /// boxes or buttons share the column, a number or colour edit stops at
    /// [`form::NUMBER_MAX_W`], the rest reaches the column's right edge.
    fn grow_of(&self, tree: &mut Tree, id: FrameId) -> Grow {
        if tree.control_mut::<Label>(id).is_some() {
            return Grow::Keep;
        }
        let cell = |row: &[FrameId], of: u8| {
            let mut cells = row.iter().zip((0..of).cycle());
            let (_, at) = cells.find(|&(&f, _)| f == id)?;
            Some(Grow::Share { at, of })
        };
        let shared = cell(&self.files, 3)
            .or_else(|| cell(&self.defaults.buttons, 3))
            .or_else(|| cell(&self.types, 2))
            .or_else(|| cell(&self.right.allegiances, 2));
        if let Some(share) = shared {
            return share;
        }
        // The border's thickness is typed in a text row.
        let number = self.colour_fields.iter().any(|&(field, _)| field == id)
            || self.edits.contains(&id)
            || self.defaults.texts.contains(&id)
            || id == self.right.texts[BORDER_THICKNESS_TEXT];
        if number {
            Grow::Capped(form::NUMBER_MAX_W)
        } else {
            Grow::Fill
        }
    }

    /// The filter row as GWToolbox lays it (`AgentAppearanceWindow.cpp`
    /// 1237-1245: the filter `avail - Add - spacing` wide, Add at its
    /// label's width): Add and Delete (Eden's stand-in for the rows' trash
    /// button) at their one-line native widths at the row's right, the
    /// filter filling the rest, so its hint fits. Run each frame; it acts
    /// once the labels have landed and when their widths change.
    pub fn fit_filter_row(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let native = |tree: &mut Tree, res: &mut Resources, id| {
            let b = tree.control_mut::<Button>(id)?;
            let line = Measure::line(u32::MAX);
            let [w, _] = measure::label_size(res, &scale, b.label(), &[], line)?;
            Some(w.ceil() + BORDER_SUM[0])
        };
        let (Some(aw), Some(dw)) = (native(tree, res, self.add), native(tree, res, self.delete))
        else {
            return;
        };
        if self.filter_fit == Some([aw, dw]) {
            return;
        }
        self.filter_fit = Some([aw, dw]);
        if let Some((outer, ..)) = self.laid {
            self.lay(tree, outer);
        }
    }

    /// Shows `view`; the selected rule's fields are refilled when the
    /// selection changes.
    pub fn update(&mut self, tree: &mut Tree, view: &AppearanceView) {
        self.refit(tree);
        if *view == self.view {
            return;
        }
        let refill = self.view.selected.as_ref().map(|(i, _)| *i)
            != view.selected.as_ref().map(|(i, _)| *i)
            || self.view.rows != view.rows;
        self.fill(tree, view, refill);
    }

    /// After the screen or the interface size
    /// changed, the window is cut to the new screen again (its body
    /// scrolls) and kept fully on it; nothing moves while it still fits. On
    /// a screen narrower than the two columns it opens one column wide. A
    /// size the player gave it by the grip is kept, and the body follows it
    /// ([`Self::lay`]).
    pub fn refit(&mut self, tree: &mut Tree) {
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let widest = (screen.w - left - right).min(SIZE[0]);
        let fit = Fit::at(screen, Columns::at(&self.placed, widest).content);
        let Some(r) = tree.rect(self.window) else {
            return;
        };
        // Sized to the fit when that changes, else as it is.
        let auto = [fit.window.w, fit.window.h];
        let refit = self.sized.replace(auto) != Some(auto);
        let size = if refit { auto } else { [r.w, r.h] };
        let kept = crate::game::tree::spec::keep_in_view(
            Rect::new(r.x, r.y, size[0], size[1]),
            [screen.w, screen.h],
        );
        if kept != r {
            tree.set_rect(self.window, kept);
        }
        let outer = Rect::new(
            left,
            top,
            (kept.w - left - right).max(0.0),
            (kept.h - top - bottom).max(0.0),
        );
        self.lay(tree, outer);
    }

    /// Lays the body out in the outer view at `outer`, the one place its
    /// frames are moved: two columns while both fit beside the up-down bar,
    /// else one; the columns share the width and each control takes its
    /// column's by its [`Grow`]; the filter row by its buttons' widths. It
    /// acts when either changed.
    fn lay(&mut self, tree: &mut Tree, outer: Rect) {
        if matches!(self.laid, Some((o, f, _)) if o == outer && f == self.filter_fit) {
            return;
        }
        let Some(view) = tree.parent(self.body) else {
            return;
        };
        let wide = body_size(outer, SIZE)[0];
        let mut columns = Columns::at(&self.placed, wide);
        let mut body = body_size(outer, columns.content);
        if !columns.two {
            // The longer column's own bar.
            columns = Columns::at(&self.placed, body[0].min(wide));
            body = body_size(outer, columns.content);
        }
        self.laid = Some((outer, self.filter_fit, columns));
        let mut rects: Vec<(FrameId, Rect)> = self
            .placed
            .iter()
            .map(|p| (p.id, columns.place(p.rect, p.grow)))
            .collect();
        if let Some(buttons) = self.filter_fit {
            let row = [self.filter, self.add, self.delete];
            let at = row.map(|id| rects.iter().find(|r| r.0 == id).map_or_default(|r| r.1));
            for (id, rect) in row.into_iter().zip(filter_row(at, buttons)) {
                if let Some(slot) = rects.iter_mut().find(|r| r.0 == id) {
                    slot.1 = rect;
                }
            }
        }
        rects.extend(self.readout.0.iter().copied().zip(self.readout_rects()));
        for (id, rect) in rects {
            if tree.rect(id) != Some(rect) {
                tree.set_rect(id, rect);
            }
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.body) {
            v.set_content_width(columns.content[0]);
        }
        if let Some(v) = tree.control_mut::<ScrollView>(view) {
            v.set_content_height(body[1]);
            v.fit(outer);
        }
        tree.set_rect(view, outer);
        tree.set_rect(self.body, Rect::new(0.0, 0.0, body[0], body[1]));
    }

    /// The readout's lines, top to bottom, as the columns stand.
    fn readout_rects(&self) -> impl Iterator<Item = Rect> + use<> {
        let (x, y) = self.readout.1;
        let line = Rect::new(x, y, COLUMN_W - 2.0 * GAP, READOUT_H);
        let first = self
            .laid
            .map_or(line, |(_, _, c)| c.place(line, Grow::Fill));
        std::iter::successors(Some(first), |r| {
            Some(Rect {
                y: r.y + READOUT_H,
                ..*r
            })
        })
    }

    fn fill(&mut self, tree: &mut Tree, view: &AppearanceView, refill: bool) {
        self.view = view.clone();
        let selected = view.selected.as_ref().map_or(0, |(i, _)| *i);
        if let Some(d) = tree.control_mut::<DropList>(self.rules) {
            d.set_items(view.rows.iter().map(|r| plain(r)).collect(), selected);
        }
        // The defaults block, shown with or without a rule.
        if let Some(d) = tree.control_mut::<DropList>(self.defaults.shape) {
            d.set_selected(view.defaults.shape);
        }
        if let Some(c) = tree.control_mut::<CheckBox>(self.defaults.circle_filled) {
            c.set_checked(view.defaults.circle_filled);
        }
        // The preview layer and its readout.
        if let Some(d) = tree.control_mut::<DropList>(self.preview_layer) {
            d.set_selected(view.preview.layer);
        }
        self.show_readout(tree, &view.preview.lines);
        if refill {
            if let Some(b) = tree.control_mut::<EditBox>(self.filter) {
                let units: Vec<u16> = view.filter.encode_utf16().collect();
                if b.typed_units() != units.as_slice() {
                    let _ = b.set_text(&units);
                }
            }
            for (&edit, text) in self.defaults.texts.iter().zip(&view.defaults.texts) {
                set_typed(tree, edit, text);
            }
            self.sync_swatches(tree);
        }
        let shown = view.selected.is_some();
        for &f in &self.editor {
            tree.set_visible(f, shown);
        }
        let Some((_, r)) = view.selected.as_ref() else {
            return;
        };
        let checks = [
            (self.active, r.active),
            (self.selectable, r.selectable),
            (self.circle_filled, r.circle_filled),
            (self.outpost, r.outpost_only),
            (self.right.stop, r.stop),
        ];
        let boxes = self.types.iter().copied().zip(r.types);
        let boxes = boxes.chain(self.right.allegiances.iter().copied().zip(r.allegiances));
        for (id, on) in checks.into_iter().chain(boxes) {
            if let Some(c) = tree.control_mut::<CheckBox>(id) {
                c.set_checked(on);
            }
        }
        let rows = self.lists.iter().zip([r.layer, r.shape]);
        for (&list, row) in rows.chain(self.states.iter().zip(r.states)) {
            if let Some(d) = tree.control_mut::<DropList>(list) {
                d.set_selected(row);
            }
        }
        for (&list, row) in self.right.more.iter().zip(r.more) {
            if let Some(d) = tree.control_mut::<DropList>(list) {
                d.set_selected(row);
            }
        }
        if refill {
            for (&edit, text) in self.right.texts.iter().zip(&r.texts) {
                set_typed(tree, edit, text);
            }
            for (&edit, text) in self.edits.iter().zip(&r.edits) {
                set_typed(tree, edit, text);
            }
            self.sync_swatches(tree);
        }
    }

    /// Each colour field's swatch shows the colour its
    /// hex edit spells; clear (the alpha checkerboard) when it spells none
    /// (empty: no override).
    fn sync_swatches(&self, tree: &mut Tree) {
        for &(field, edit) in &self.colour_fields {
            let typed = tree
                .control_mut::<EditBox>(edit)
                .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
            if let Some(b) = tree.control_mut::<ColourButton>(field) {
                b.set_value(HexFormat::Word.parse(&typed).unwrap_or(0));
            }
        }
    }

    /// The readout's labels again when its text
    /// changed.
    fn show_readout(&mut self, tree: &mut Tree, lines: &[String]) {
        if self.readout.2.as_slice() == lines {
            return;
        }
        let rects = self.readout_rects();
        let (labels, _, shown) = &mut self.readout;
        for id in labels.drain(..) {
            tree.remove(id);
        }
        for (line, rect) in lines.iter().zip(rects) {
            let id = tree.add(
                self.body,
                FrameSpec::new(
                    rect,
                    Box::new(Label::new(
                        plain(line),
                        TextSource::Runtime,
                        u32::MAX,
                        0,
                        LayoutFlags(LayoutFlags::V_CENTRE),
                    )),
                ),
            );
            tree.set_mouse_enabled(id, false);
            labels.push(id);
        }
        *shown = lines.to_vec();
    }

    /// What the window shows now.
    #[must_use]
    pub const fn view(&self) -> &AppearanceView {
        &self.view
    }

    /// A notify of this window's, as an action.
    #[allow(clippy::too_many_lines, reason = "one match over every field's notify")]
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<AppearanceAction> {
        let text = |tree: &mut Tree, f: FrameId| {
            tree.control_mut::<EditBox>(f)
                .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
        };
        // The confirm's Yes restores, No closes it.
        if let Some(choice) = self.confirm.as_ref().and_then(|c| c.notify(n)) {
            if let Some(c) = self.confirm.take() {
                c.close(tree);
            }
            return (choice != super::item_drop::DropChoice::Cancel)
                .then_some(AppearanceAction::RestoreDefaults);
        }
        // A colour field's swatch, picker or hex edit; a
        // pick or a typed colour answers as its hex edit's text changed.
        let n = if colour_pick::owned_by(tree, n, self.window) {
            match colour_pick::route(tree, n)? {
                Notify::Activated(f) => self
                    .colour_fields
                    .iter()
                    .find(|&&(field, _)| field == f)
                    .map_or(Notify::Activated(f), |&(_, edit)| Notify::EditChanged(edit)),
                other => other,
            }
        } else {
            n
        };
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(AppearanceAction::Closed),
            Notify::Activated(id) if id == self.defaults.buttons[0] => {
                Some(AppearanceAction::MoveUp)
            }
            Notify::Activated(id) if id == self.defaults.buttons[1] => {
                Some(AppearanceAction::MoveDown)
            }
            Notify::Activated(id) if id == self.defaults.buttons[2] => {
                if self.confirm.is_none() {
                    let c = super::item_drop::DropConfirm::open(tree, 0, 0);
                    c.set_prompt(
                        tree,
                        StringKey::Eden {
                            text: EdenText::AppearanceRestoreConfirm,
                            num: None,
                        },
                    );
                    self.confirm = Some(c);
                }
                None
            }
            Notify::Activated(id) if id == self.add => Some(AppearanceAction::Add),
            Notify::Activated(id) if id == self.delete => Some(AppearanceAction::Delete),
            Notify::Activated(id) if id == self.files[0] => Some(AppearanceAction::Clone),
            Notify::Activated(id) if id == self.files[1] => Some(AppearanceAction::Export),
            Notify::Activated(id) if id == self.files[2] => Some(AppearanceAction::Import),
            Notify::Activated(id) => {
                let [layer, shape] = self.lists;
                let states = self.states;
                let more = self.right.more;
                let default_shape = self.defaults.shape;
                let preview = self.preview_layer;
                for list in [self.rules, layer, shape, default_shape, preview, self.bulk]
                    .into_iter()
                    .chain(states)
                    .chain(more)
                {
                    let owns = id == list
                        || tree
                            .control_mut::<drop_list::DropListPopup>(id)
                            .is_some_and(|p| p.owner() == list);
                    if !owns {
                        continue;
                    }
                    let Some(Notify::Activated(owner)) = drop_list::route(tree, n) else {
                        return None;
                    };
                    let d = tree.control_mut::<DropList>(owner)?;
                    if let Some((from, to)) = d.take_moved() {
                        return Some(AppearanceAction::Reorder(from, to));
                    }
                    let row = d.selected();
                    if owner == self.bulk {
                        d.set_selected(0);
                        return BULK
                            .get(row)
                            .and_then(|&(_, a)| a)
                            .map(AppearanceAction::Bulk);
                    }
                    return Some(match owner {
                        o if o == self.rules => AppearanceAction::Select(row),
                        o if o == layer => AppearanceAction::Layer(row),
                        o if o == shape => AppearanceAction::Shape(row),
                        o if o == default_shape => AppearanceAction::DefaultShape(row),
                        o if o == preview => AppearanceAction::PreviewLayer(row),
                        o if more.contains(&o) => AppearanceAction::More(
                            more.iter().position(|&s| s == o).unwrap_or(0),
                            row,
                        ),
                        o => AppearanceAction::State(
                            states.iter().position(|&s| s == o).unwrap_or(0),
                            row,
                        ),
                    });
                }
                None
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) if self.is_check(id) => {
                Some(self.checked(id, matches!(n, Notify::CheckedOn(_))))
            }
            Notify::EditChanged(id) if id == self.filter => {
                Some(AppearanceAction::Filter(text(tree, id)))
            }
            Notify::EditChanged(id) if self.defaults.texts.contains(&id) => {
                let k = self
                    .defaults
                    .texts
                    .iter()
                    .position(|&t| t == id)
                    .unwrap_or(0);
                Some(AppearanceAction::DefaultText(k, text(tree, id)))
            }
            Notify::EditChanged(id) if self.right.texts.contains(&id) => {
                let k = self.right.texts.iter().position(|&t| t == id).unwrap_or(0);
                Some(AppearanceAction::Text(k, text(tree, id)))
            }
            Notify::EditChanged(id) if self.edits.contains(&id) => {
                let k = self.edits.iter().position(|&t| t == id).unwrap_or(0);
                Some(AppearanceAction::Edit(k, text(tree, id)))
            }
            _ => None,
        }
    }

    /// Whether `id` is one of the window's check boxes.
    fn is_check(&self, id: FrameId) -> bool {
        [
            self.active,
            self.selectable,
            self.circle_filled,
            self.outpost,
            self.right.stop,
            self.defaults.circle_filled,
        ]
        .contains(&id)
            || self.types.contains(&id)
            || self.right.allegiances.contains(&id)
    }

    /// Check box `id` (one of [`Self::is_check`]'s) set `on`, as an action.
    fn checked(&self, id: FrameId, on: bool) -> AppearanceAction {
        let at = |boxes: &[FrameId]| boxes.iter().position(|&b| b == id);
        if let Some(k) = at(&self.types) {
            AppearanceAction::AgentType(k, on)
        } else if let Some(k) = at(&self.right.allegiances) {
            AppearanceAction::Allegiance(k, on)
        } else if id == self.active {
            AppearanceAction::Active(on)
        } else if id == self.selectable {
            AppearanceAction::Selectable(on)
        } else if id == self.circle_filled {
            AppearanceAction::CircleFilled(on)
        } else if id == self.outpost {
            AppearanceAction::OutpostOnly(on)
        } else if id == self.right.stop {
            AppearanceAction::Stop(on)
        } else {
            AppearanceAction::DefaultCircleFilled(on)
        }
    }

    /// Removes it (and an open confirm).
    pub fn close(self, tree: &mut Tree) {
        if let Some(c) = self.confirm {
            c.close(tree);
        }
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use super::{
        AppearanceAction, AppearanceView, AppearanceWindow, DefaultsView, PreviewView, RuleView,
    };
    use crate::game::Notify;

    fn view() -> AppearanceView {
        AppearanceView {
            rows: vec!["NPC".to_owned(), "Player (Self)".to_owned()],
            selected: Some((
                1,
                RuleView {
                    active: true,
                    selectable: true,
                    layer: 0,
                    types: [false, false, false, true, false],
                    allegiances: [false, false, true, false, false, false],
                    shape: 1,
                    circle_filled: true,
                    edits: [
                        "0xFFFF8000".to_owned(),
                        "1".to_owned(),
                        String::new(),
                        String::new(),
                    ],
                    states: [0, 0, 1, 0, 0, 0, 0],
                    outpost_only: false,
                    more: [0, 1, 0],
                    texts: Default::default(),
                    stop: false,
                },
            )),
            defaults: DefaultsView {
                shape: 0,
                circle_filled: true,
                texts: [
                    "100".to_owned(),
                    "0xFFFFFFFF".to_owned(),
                    "0".to_owned(),
                    "50".to_owned(),
                    "0x001E1E1E".to_owned(),
                    "0x00505050".to_owned(),
                    "5".to_owned(),
                ],
            },
            filter: String::new(),
            preview: PreviewView::default(),
        }
    }

    /// Opened at one interface size, then the
    /// screen grows smaller in frame units (a larger interface size): the
    /// next update cuts the window to the screen again and keeps it fully on
    /// it, its body scrolling; at every level the window ends on screen.
    /// Fails without `refit` in `update` (the window keeps its old size and
    /// place, past the screen's edge). The filter row as GWToolbox's: Add and
    /// Delete at their native widths at the row's right edge, the filter
    /// filling the rest from the row's left (so a long hint fits); a second run
    /// with the same widths changes nothing. Fails when `fit_filter_row`
    /// returns at once (the half / quarter split).
    #[test]
    fn the_filter_fills_the_row_beside_add_and_delete() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let mut w = AppearanceWindow::open(&mut tree, &view());
        let rect = |t: &crate::game::Tree, id| t.rect(id).expect("placed");
        let (f0, d0) = (rect(&tree, w.filter), rect(&tree, w.delete));
        w.fit_filter_row(&mut tree, &mut res);
        let (f, a, d) = (
            rect(&tree, w.filter),
            rect(&tree, w.add),
            rect(&tree, w.delete),
        );
        assert!(w.filter_fit.is_some(), "the labels measured");
        assert!((f.x - f0.x).abs() < 0.01 && (d.right() - d0.right()).abs() < 0.01);
        assert!((a.x - (f.right() + super::GAP)).abs() < 0.01, "{f:?} {a:?}");
        assert!((d.x - (a.right() + super::GAP)).abs() < 0.01, "{a:?} {d:?}");
        assert!(f.w > f0.w, "wider than half: {f:?} vs {f0:?}");
        w.fit_filter_row(&mut tree, &mut res);
        assert_eq!(rect(&tree, w.filter), f);
    }

    #[test]
    fn the_window_stays_on_screen_when_the_interface_size_changes() {
        use crate::game::{ScaleInputs, UiScale, UiScaleLevel};
        let heights = crate::game::test_support::heights();
        for level in UiScaleLevel::ALL {
            let mut tree = crate::game::test_support::tree([1280, 800]);
            let mut w = AppearanceWindow::open(&mut tree, &view());
            tree.set_scale(UiScale::new(
                ScaleInputs::desktop(level),
                &heights,
                [1100, 640],
            ));
            w.update(&mut tree, &AppearanceView::default());
            let [sw, sh] = tree.scale().screen;
            let r = tree.rect(w.window).expect("the window");
            assert!(
                r.x >= -0.01 && r.y >= -0.01 && r.right() <= sw + 0.01 && r.bottom() <= sh + 0.01,
                "{level:?}: {r:?} on {sw} x {sh}"
            );
            let body = tree.abs_rect(w.body).expect("the body");
            assert!(body.w > 0.0 && body.h > 0.0, "{level:?}");
        }
    }

    /// `f286acaf6`'s controls: the type and allegiance boxes show the rule's
    /// masks and answer per box; Selectable, Filled (the rule's and the
    /// default circle's) and the typed rows answer as their actions.
    /// Fails when a box answers as another, or a mask shows on the wrong box.
    #[test]
    fn appearance_mask_boxes_and_new_rows_answer() {
        use crate::game::widgets::check_box::CheckBox;
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut w = AppearanceWindow::open(&mut tree, &view());
        let on =
            |tree: &mut crate::game::Tree, f| tree.control_mut::<CheckBox>(f).map(|c| c.checked());
        assert_eq!(on(&mut tree, w.types[3]), Some(true), "Player");
        assert_eq!(on(&mut tree, w.types[2]), Some(false));
        assert_eq!(on(&mut tree, w.right.allegiances[2]), Some(true), "Enemy");
        assert_eq!(
            w.notify(&mut tree, Notify::CheckedOn(w.types[1])),
            Some(AppearanceAction::AgentType(1, true))
        );
        assert_eq!(
            w.notify(&mut tree, Notify::CheckedOff(w.right.allegiances[2])),
            Some(AppearanceAction::Allegiance(2, false))
        );
        assert_eq!(
            w.notify(&mut tree, Notify::CheckedOff(w.selectable)),
            Some(AppearanceAction::Selectable(false))
        );
        assert_eq!(
            w.notify(&mut tree, Notify::CheckedOff(w.circle_filled)),
            Some(AppearanceAction::CircleFilled(false))
        );
        assert_eq!(
            w.notify(&mut tree, Notify::CheckedOff(w.defaults.circle_filled)),
            Some(AppearanceAction::DefaultCircleFilled(false))
        );
        assert_eq!(
            w.notify(&mut tree, Notify::EditChanged(w.edits[2])),
            Some(AppearanceAction::Edit(2, String::new()))
        );
        w.close(&mut tree);
    }

    /// Move up / down answer at once; Restore Defaults first opens its confirm
    /// and answers nothing. Fails when Restore answers without the confirm.
    #[test]
    fn the_window_answers_its_buttons_and_hides_the_editor_without_a_rule() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let mut w = AppearanceWindow::open(&mut tree, &view());
        assert_eq!(
            w.notify(&mut tree, Notify::Activated(w.add)),
            Some(AppearanceAction::Add)
        );
        assert_eq!(
            w.notify(&mut tree, Notify::Activated(w.delete)),
            Some(AppearanceAction::Delete)
        );
        assert_eq!(
            w.notify(&mut tree, Notify::CheckedOff(w.active)),
            Some(AppearanceAction::Active(false))
        );
        let [up, down, restore] = w.defaults.buttons;
        assert_eq!(
            w.notify(&mut tree, Notify::Activated(up)),
            Some(AppearanceAction::MoveUp)
        );
        assert_eq!(
            w.notify(&mut tree, Notify::Activated(down)),
            Some(AppearanceAction::MoveDown)
        );
        assert_eq!(w.notify(&mut tree, Notify::Activated(restore)), None);
        assert!(w.confirm.is_some(), "asked first");
        assert!(tree.visible(w.active));
        w.update(&mut tree, &AppearanceView::default());
        assert!(!tree.visible(w.active), "no rule, no editor");
        w.close(&mut tree);
    }

    /// The defaults block shows the host's values,
    /// stays without a selected rule, and a typed box or the shape list
    /// answers as a default edit. Fails when the block's boxes join the
    /// editor's frames.
    #[test]
    fn appearance_defaults_block_shows_and_answers() {
        use crate::game::widgets::drop_list::DropList;
        use crate::game::widgets::edit_box::EditBox;
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let mut w = AppearanceWindow::open(&mut tree, &view());
        let size = w.defaults.texts[0];
        let typed = |tree: &mut crate::game::Tree, f| {
            tree.control_mut::<EditBox>(f)
                .map(|e| String::from_utf16_lossy(e.typed_units()))
        };
        assert_eq!(typed(&mut tree, size).as_deref(), Some("100"));
        assert_eq!(
            typed(&mut tree, w.defaults.texts[5]).as_deref(),
            Some("0x00505050")
        );
        assert_eq!(
            w.notify(&mut tree, crate::game::Notify::EditChanged(size)),
            Some(AppearanceAction::DefaultText(0, "100".to_owned()))
        );
        let mut star = view();
        star.selected = None;
        star.defaults.shape = 3;
        w.update(&mut tree, &star);
        assert!(!tree.visible(w.active), "no rule, no editor");
        assert!(tree.visible(size), "the defaults stay");
        assert_eq!(
            tree.control_mut::<DropList>(w.defaults.shape)
                .map(|d| d.selected()),
            Some(3)
        );
        w.close(&mut tree);
    }

    /// A rows change (a keystroke in a label the rows are built from) refills
    /// the boxes, and a box already holding its text keeps its caret. Fails
    /// if the refill sets every box again: the caret jumps to the end.
    #[test]
    fn a_refill_keeps_the_caret_of_a_box_holding_its_text() {
        use crate::game::widgets::edit_box::EditBox;
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let mut w = AppearanceWindow::open(&mut tree, &view());
        let size = w.defaults.texts[0];
        tree.control_mut::<EditBox>(size)
            .expect("the size box")
            .caret_to_start();
        let mut more = view();
        more.rows.push("Typed".to_owned());
        w.update(&mut tree, &more);
        let b = tree.control_mut::<EditBox>(size).expect("the size box");
        assert_eq!(String::from_utf16_lossy(b.typed_units()), "100");
        assert_eq!(b.caret(), 0);
        w.close(&mut tree);
    }

    /// The filter box answers as a filter, the
    /// preview list shows the host's layer and the readout its lines, redrawn
    /// when they change. Fails when `show_readout` keeps the old labels.
    #[test]
    fn appearance_filter_and_preview_answer() {
        use crate::game::widgets::drop_list::DropList;
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let mut v = view();
        v.preview = PreviewView {
            layer: 2,
            lines: vec!["No current target.".to_owned()],
        };
        let mut w = AppearanceWindow::open(&mut tree, &v);
        assert_eq!(
            w.notify(&mut tree, crate::game::Notify::EditChanged(w.filter)),
            Some(AppearanceAction::Filter(String::new()))
        );
        assert_eq!(
            tree.control_mut::<DropList>(w.preview_layer)
                .map(|d| d.selected()),
            Some(2)
        );
        assert_eq!(w.readout.0.len(), 1);
        let first = w.readout.0[0];
        v.selected = None;
        v.preview.lines = vec!["Target #7: 0 matching rules".to_owned(), "x".to_owned()];
        w.update(&mut tree, &v);
        assert_eq!(w.readout.0.len(), 2);
        assert!(!w.readout.0.contains(&first), "the old line is gone");
        assert!(tree.visible(w.preview_layer), "shown without a rule");
        w.close(&mut tree);
    }

    /// Opens `list`'s list; each row's centre, device pixels.
    fn open_rows(
        tree: &mut crate::game::Tree,
        w: &mut AppearanceWindow,
        list: crate::game::FrameId,
    ) -> Vec<[f32; 2]> {
        use crate::game::widgets::drop_list::{DropList, DropListPopup, row_rect};
        assert_eq!(w.notify(tree, Notify::Activated(list)), None, "opens");
        let popup = tree.popup_of(list).expect("open");
        let rect = tree.abs_rect(popup).expect("placed");
        let rows = tree
            .control_mut::<DropListPopup>(popup)
            .expect("a list")
            .rows_rect_for_test(rect);
        let n = tree.control_mut::<DropList>(list).map_or(0, |d| d.len());
        (0..n)
            .map(|i| {
                let r = tree.scale().to_device(row_rect(rows, i));
                [r.x + r.w * 0.5, r.y + r.h * 0.5]
            })
            .collect()
    }

    /// A press at `from`, a move to and a release at `to`: the actions.
    fn drag(
        tree: &mut crate::game::Tree,
        w: &mut AppearanceWindow,
        from: [f32; 2],
        to: [f32; 2],
    ) -> Vec<AppearanceAction> {
        use crate::game::GameInput;
        let mut raw = tree.input(GameInput::PointerMoved(from));
        for (at, pressed) in [(from, true), (to, false)] {
            raw.extend(tree.input(GameInput::PointerMoved(at)));
            raw.extend(tree.input(GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed,
            }));
        }
        raw.into_iter().filter_map(|n| w.notify(tree, n)).collect()
    }

    /// Clone, Export and Import answer; a "Bulk actions" pick answers its
    /// action and the list shows its prompt again; a rule row dragged onto
    /// another answers the move and a release on the pressed row still
    /// picks. Fails when a drag is read as a pick of the row released on, the
    /// bulk list is left on the action, or a button is unanswered.
    #[test]
    fn appearance_clone_files_bulk_and_drag_answer() {
        use super::BulkAction;
        use crate::game::widgets::drop_list::DropList;
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let mut v = view();
        v.rows.push("Gadget".to_owned());
        let mut w = AppearanceWindow::open(&mut tree, &v);
        let [clone, export, import] = w.files;
        for (id, want) in [
            (clone, AppearanceAction::Clone),
            (export, AppearanceAction::Export),
            (import, AppearanceAction::Import),
        ] {
            assert_eq!(w.notify(&mut tree, Notify::Activated(id)), Some(want));
        }
        let bulk = w.bulk;
        let rows = open_rows(&mut tree, &mut w, bulk);
        assert_eq!(rows.len(), super::BULK.len());
        assert_eq!(
            drag(&mut tree, &mut w, rows[3], rows[3]),
            [AppearanceAction::Bulk(BulkAction::CopyLook)]
        );
        assert_eq!(
            tree.control_mut::<DropList>(bulk).map(|d| d.selected()),
            Some(0)
        );
        let rules = w.rules;
        let rows = open_rows(&mut tree, &mut w, rules);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            drag(&mut tree, &mut w, rows[0], rows[2]),
            [AppearanceAction::Reorder(0, 2)]
        );
        assert_eq!(tree.popup_of(rules), None, "closed");
        let rows = open_rows(&mut tree, &mut w, rules);
        assert_eq!(
            drag(&mut tree, &mut w, rows[2], rows[2]),
            [AppearanceAction::Select(2)]
        );
        w.close(&mut tree);
    }

    /// The six colour boxes are colour fields: the
    /// swatch shows the box's colour, a swatch click opens the picker, and a
    /// pick answers as the box's text in GWToolbox's `0xAARRGGBB`; an empty
    /// override's swatch is clear. Fails when a picked field is passed on as
    /// itself (no action).
    #[test]
    fn appearance_colour_boxes_are_fields_and_a_pick_answers() {
        type BoxAction = (crate::game::FrameId, fn(String) -> AppearanceAction);
        use crate::game::widgets::colour_pick::{ColourButton, ColourPopup};
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut w = AppearanceWindow::open(&mut tree, &view());
        let swatch = |tree: &mut crate::game::Tree, edit| {
            let field = tree.parent(edit).expect("the field");
            let v = tree.control_mut::<ColourButton>(field).map(|b| b.value());
            (field, v)
        };
        assert_eq!(swatch(&mut tree, w.defaults.texts[5]).1, Some(0x0050_5050));
        assert_eq!(swatch(&mut tree, w.edits[0]).1, Some(0xFFFF_8000));
        assert_eq!(
            swatch(&mut tree, w.right.texts[3]).1,
            Some(0),
            "no override"
        );
        let boxes: [BoxAction; 6] = [
            (w.defaults.texts[1], |t| AppearanceAction::DefaultText(1, t)),
            (w.defaults.texts[4], |t| AppearanceAction::DefaultText(4, t)),
            (w.defaults.texts[5], |t| AppearanceAction::DefaultText(5, t)),
            (w.edits[0], |t| AppearanceAction::Edit(0, t)),
            (w.right.texts[3], |t| AppearanceAction::Text(3, t)),
            (w.right.texts[5], |t| AppearanceAction::Text(5, t)),
        ];
        for (edit, want) in boxes {
            let (field, _) = swatch(&mut tree, edit);
            assert_eq!(w.notify(&mut tree, Notify::Activated(field)), None);
            let popup = tree.popup_of(field).expect("the picker");
            if let Some(p) = tree.control_mut::<ColourPopup>(popup) {
                p.set_value(0xFF12_3456);
            }
            let want = want("0xFF123456".to_owned());
            assert_eq!(w.notify(&mut tree, Notify::Activated(popup)), Some(want));
            tree.close_popup(popup);
        }
        w.close(&mut tree);
    }

    /// Every edit draws on its row's buttons' rows and a
    /// row's buttons and drop lists are one height (`form::row_mismatches`).
    /// Fails when the filter box takes the row's full height.
    #[test]
    fn appearance_form_rows_use_the_shared_metrics() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let w = AppearanceWindow::open(&mut tree, &view());
        assert_eq!(
            crate::game::form::row_mismatches(&tree, w.window),
            Vec::<String>::new()
        );
        w.close(&mut tree);
    }

    /// In a body narrower
    /// than the two columns they stack in one: the band's right
    /// half under its left half, the left column under that, the right
    /// column last; nothing left right of one column. Fails when `place` keeps
    /// the right column's x.
    #[test]
    fn a_narrow_body_stacks_in_one_column() {
        use super::{BAND, COLUMN_W, Columns, FrameId, Grow, Placed, Rect};
        let at = |x, y| Rect::new(x, y, 100.0, 30.0);
        let design = [
            at(10.0, 0.0),
            at(COLUMN_W + 10.0, 0.0),
            at(10.0, BAND + 10.0),
            at(COLUMN_W + 10.0, BAND + 10.0),
        ];
        let placed = design.map(|rect| Placed {
            id: FrameId(1),
            rect,
            grow: Grow::Fill,
        });
        let c = Columns::at(&placed, COLUMN_W);
        assert!(!c.two && c.extra == 0.0, "{c:?}");
        assert_eq!(c.content[0], COLUMN_W);
        assert!((c.left_bottom - (BAND + 40.0)).abs() < 1e-3);
        let [band_l, band_r, left, right] = design.map(|r| c.place(r, Grow::Fill));
        assert_eq!(band_l, design[0], "the band's left half stays");
        assert_eq!(band_r, at(10.0, BAND));
        assert_eq!(left, at(10.0, 2.0 * BAND + 10.0));
        assert!(right.x < COLUMN_W && right.y >= left.bottom(), "{right:?}");
        let all = [band_l, band_r, left, right];
        assert!(all.iter().all(|r| r.right() <= COLUMN_W));
        // A little wider: still one column, its controls to the edge.
        let c = Columns::at(&placed, COLUMN_W + 100.0);
        assert!(!c.two);
        assert_eq!(c.place(design[3], Grow::Fill).w, 200.0);
    }

    /// The window at `size` (as the grip leaves it), laid out by the host's
    /// next frame.
    fn dragged(tree: &mut crate::game::Tree, w: &mut AppearanceWindow, size: [f32; 2]) {
        let r = tree.rect(w.window).expect("the window");
        tree.set_rect(w.window, crate::game::Rect::new(0.0, r.y, size[0], size[1]));
        let shown = w.view().clone();
        w.update(tree, &shown);
        let now = tree.rect(w.window).expect("the window");
        assert_eq!([now.w, now.h], size, "the player's size is kept");
    }

    /// The window dragged wider: the columns share the body's width and
    /// their controls follow it (drop lists and text edits to the column's
    /// edge, number and colour edits to their cap, buttons sharing the row,
    /// labels as they were); dragged narrower than two columns it stacks,
    /// and back at its size every frame is where it opened. Fails when `lay`
    /// decides by the opening width, or `Grow::Fill` keeps its width.
    #[test]
    fn the_controls_follow_a_dragged_width() {
        use crate::game::form::NUMBER_MAX_W;
        let mut tree = crate::game::test_support::tree([1600, 1200]);
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let mut v = view();
        v.preview.lines = vec!["Target #7: 0 matching rules".to_owned()];
        let mut w = AppearanceWindow::open(&mut tree, &v);
        w.fit_filter_row(&mut tree, &mut res);
        let all = |t: &crate::game::Tree, w: &AppearanceWindow| -> Vec<_> {
            t.children(w.body).iter().map(|&id| t.rect(id)).collect()
        };
        let rect = |t: &crate::game::Tree, id| t.rect(id).expect("placed");
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let opened = all(&tree, &w);
        let size = {
            let r = rect(&tree, w.window);
            [r.w, r.h]
        };
        let (rules0, profession0) = (rect(&tree, w.rules), rect(&tree, w.right.more[1]));
        let margin = super::COLUMN_W - rules0.right();

        dragged(&mut tree, &mut w, [size[0] + 300.0, size[1]]);
        let body = rect(&tree, w.body);
        let column = body.w * 0.5;
        assert!(column > super::COLUMN_W + 140.0, "{body:?}");
        let rules = rect(&tree, w.rules);
        assert!(near(rules.x, rules0.x) && near(rules.right(), column - margin));
        let profession = rect(&tree, w.right.more[1]);
        assert!(near(profession.right(), body.w - margin));
        assert!(near(profession.x - column, profession0.x - super::COLUMN_W));
        assert!(near(rect(&tree, w.right.texts[1]).right(), body.w - margin));
        assert!(near(rect(&tree, w.edits[1]).w, NUMBER_MAX_W));
        let [load, save, more] = w.files.map(|id| rect(&tree, id));
        assert!(near(load.w, save.w) && near(save.w, more.w));
        assert!(near(more.right(), column - margin));
        assert!(near(save.x - load.right(), super::GAP));
        assert!(near(more.x - save.right(), super::GAP));
        let (filter, delete) = (rect(&tree, w.filter), rect(&tree, w.delete));
        assert!(near(delete.right(), column - margin));
        assert!(filter.w > rules0.w, "{filter:?}");
        let line = rect(&tree, w.readout.0[0]);
        assert!(near(line.x, column + super::GAP), "{line:?}");

        dragged(&mut tree, &mut w, [size[0] - 200.0, size[1]]);
        let body = rect(&tree, w.body);
        assert!(body.w < 2.0 * super::COLUMN_W);
        let profession = rect(&tree, w.right.more[1]);
        assert!(near(profession.x, rules0.x) && near(profession.right(), body.w - margin));
        assert!(
            profession.y > rect(&tree, w.outpost).y,
            "under the left one"
        );

        dragged(&mut tree, &mut w, size);
        assert_eq!(all(&tree, &w), opened);
        w.close(&mut tree);
    }
}
