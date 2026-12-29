//! The game-UI demo scene: one resizable dialog with a
//! tab row, a text block that shows the text styles, and three push buttons.
//!
//! **All text is authored**: literals ([`DEMO_TEXT`], reported as
//! `TextSource::Authored(index)`) or client strings by id ([`string_ids`],
//! reported as `TextSource::Authored(id)`). No runtime text enters the scene.
//!
//! **Every child rect is hand-placed** in frame units, relative to the dialog
//! and top-down. Children are anchored the way a client form's `FramePosition`
//! flags would anchor them (`Tree::add_anchored`), so they follow a resize, and
//! each window's minimum is where its content just fits. The dialog's own
//! style, skin and title are the client's (see
//! [`super::widgets::window_frame`]).

use super::forms::{SafeZone, add_form_window};
use super::layout::ResizeMode;
use super::layout::frame_flags::{BOTTOM, LEFT, RIGHT, TOP};
use super::layout_engine::{ControlLayout, DimsType, LayoutH, LayoutV, Margins};
use super::npc_dialog::{OPTION_GAP, option_height};
use super::text::{LabelText, LayoutFlags, effect};
use super::tree::spec::GRIP_SIZE;
use super::ui_art::{RichText, Template, rich_text};
use super::viewport::ViewportFrame;
use super::widgets::button::{Button, ButtonSkin, ButtonState, Press};
use super::widgets::check_box::CheckBox;
use super::widgets::dialog_button::{DialogButton, dialog_icon_size};
use super::widgets::drop_list::{self, DropList, DropListPopup};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::panel::Panel;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::slider::Slider;
use super::widgets::tab::Tab;
use super::widgets::tooltip::{Tip, TipLayer, style as tip_style};
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    FrameId, FrameSpec, GameInput, Nonclient, Notify, Rect, Resources, TextSource, Tree, Unit,
    ViewportId, WindowKey,
};
use eden_client::ui_forms::UiForms;

/// The frames the shell needs to address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemoIds {
    /// The dialog.
    pub window: FrameId,
    /// "Roster", "Status", "Guest", "Alliance".
    pub tabs: [FrameId; 4],
    /// Button 1 (skin A), button 2 (skin C, toggles 3), button 3 (skin C, starts disabled).
    pub buttons: [FrameId; 3],
    /// The Options window.
    pub options: OptionsIds,
    /// The captionless NPC dialog.
    pub npc: NpcIds,
    /// The Character window.
    pub character: FrameId,
    /// Its paper-doll viewport (scene [`DOLL_VIEWPORT`]).
    pub doll: FrameId,
    /// The Guild History window.
    pub guild_history: GuildHistoryIds,
    /// The name-entry window.
    pub name_entry: NameEntryIds,
}

/// The Guild History window's frames: a scrolled list of authored rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuildHistoryIds {
    /// The window.
    pub window: FrameId,
    /// The view control ([`ScrollView`]); the rows are its children.
    pub view: FrameId,
}

/// The name-entry window's frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameEntryIds {
    /// The window.
    pub window: FrameId,
    /// The [`EditBox`].
    pub edit: FrameId,
}

/// The captionless NPC dialog's frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NpcIds {
    /// The window (style 0: no caption, skin 134710).
    pub window: FrameId,
    /// The three option buttons, each with an icon.
    pub options: [FrameId; 3],
}

/// The Options window's frames (the Graphics page, in miniature).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionsIds {
    /// The window.
    pub window: FrameId,
    /// Reflections (4 items), Texture Quality, Frame Limiter.
    pub drops: [FrameId; 3],
    /// Full Screen Gamma.
    pub slider: FrameId,
    /// Vertical Sync, Anti-Aliasing, then HD Bloom and SSAO (disabled).
    pub checks: [FrameId; 4],
    /// "Resize from window edges": the tree's resize mode.
    pub resize_edges: FrameId,
}

/// A child's `child_offset_id` is `CHILD_CODE_BASE + i` in creation order,
/// as a dialog numbers its parts (`0x2710..`).
pub const CHILD_CODE_BASE: u32 = 0x2710;

/// Authored frame names (never runtime text), children in creation order.
const MAIN_NAMES: [&str; 14] = [
    "Tab0",
    "Tab1",
    "Tab2",
    "Tab3",
    "Page",
    "Text0",
    "Text1",
    "Text2",
    "Text3",
    "Text4",
    "TextMarkup",
    "Button0",
    "Button1",
    "Button2",
];
const OPTIONS_NAMES: [&str; 13] = [
    "LabelReflections",
    "LabelTexture",
    "LabelLimiter",
    "LabelGamma",
    "Reflections",
    "TextureQuality",
    "FrameLimiter",
    "Gamma",
    "VerticalSync",
    "AntiAliasing",
    "HdBloom",
    "Ssao",
    "ResizeFromEdges",
];
const NPC_NAMES: [&str; 4] = ["Greeting", "Option0", "Option1", "Option2"];
const CHARACTER_NAMES: [&str; 2] = ["Page", "Doll"];
const GUILD_HISTORY_NAMES: [&str; 1] = ["View"];
const NAME_ENTRY_NAMES: [&str; 2] = ["NameLabel", "NameEdit"];
/// The Guild History rows, children of its view.
const ROW_NAMES: [&str; GH_ROWS] = [
    "Row00", "Row01", "Row02", "Row03", "Row04", "Row05", "Row06", "Row07", "Row08", "Row09",
    "Row10", "Row11", "Row12", "Row13", "Row14", "Row15", "Row16", "Row17", "Row18", "Row19",
    "Row20", "Row21", "Row22", "Row23", "Row24", "Row25", "Row26", "Row27", "Row28", "Row29",
];

/// Names every demo window and child, and codes each child
/// `CHILD_CODE_BASE + i` in creation order (`Tree::set_identity`).
fn name_frames(tree: &mut Tree, ids: &DemoIds) {
    let windows: [(FrameId, &'static str, &[&'static str]); 6] = [
        (ids.window, "GameUiDemo", &MAIN_NAMES),
        (ids.options.window, "Options", &OPTIONS_NAMES),
        (ids.npc.window, "NpcDialog", &NPC_NAMES),
        (ids.character, "Character", &CHARACTER_NAMES),
        (
            ids.guild_history.window,
            "GuildHistory",
            &GUILD_HISTORY_NAMES,
        ),
        (ids.name_entry.window, "NameEntry", &NAME_ENTRY_NAMES),
    ];
    for (window, name, names) in windows {
        tree.set_identity(window, None, Some(name));
        name_children(tree, window, names);
    }
    name_children(tree, ids.guild_history.view, &ROW_NAMES);
}

fn name_children(tree: &mut Tree, parent: FrameId, names: &[&'static str]) {
    let kids = tree.children(parent).to_vec();
    for ((kid, &kid_name), code) in kids.into_iter().zip(names).zip(CHILD_CODE_BASE..) {
        tree.set_identity(kid, Some(code), Some(kid_name));
    }
}

/// The demo's layout-file key, in its own range (`0xE000..`).
pub const DEMO_WINDOW: WindowKey = WindowKey(0xE000);
/// The Options window's layout-file key.
pub const OPTIONS_WINDOW: WindowKey = WindowKey(0xE001);
/// The NPC dialog's layout-file key.
pub const NPC_WINDOW: WindowKey = WindowKey(0xE002);
/// The Character window's layout-file key.
pub const CHARACTER_WINDOW: WindowKey = WindowKey(0xE003);
/// The scene the paper doll draws (`ui_viewport_scene::DOLL` in the shell).
pub const DOLL_VIEWPORT: ViewportId = ViewportId(1);
/// Every window default's distance from the screen edges it is kept against.
///
/// The defaults tile the Large screen on 1280×800 (1097×686 units) around
/// the NPC dialog, which its form (`NPCInteract`) centres: the dialog and
/// Options across the top; Guild History, the name entry (centred) and
/// Character across the bottom. Each is kept against its edges or the centre,
/// so every gap only grows on a larger screen. On Larger, Level 3 and Level 4
/// the centred NPC dialog meets the dialog (and on Level 3 and 4 the summed
/// area exceeds the screen); each still starts on screen.
pub const SCREEN_MARGIN: Unit = 10.0;
/// The Character window's default size, kept `CHARACTER_MARGIN` from the
/// screen's right and bottom edges. Its real form, `[GmView-Dialog] Attributes
/// = 550,100,320,400, tr, 280,250`, is not used: by retail data it runs off a
/// 1280×800 screen at Level 3 and 4 (its bottom at 500 against 436 and 369
/// units) and covers Options at Normal.
pub const CHARACTER_SIZE: [Unit; 2] = [240.0, 240.0];
/// Its distance from the right and bottom edges.
pub const CHARACTER_MARGIN: [Unit; 2] = [SCREEN_MARGIN, SCREEN_MARGIN];
/// Its minimum: the doll's frame art and a 136×138 view.
pub const CHARACTER_MIN: [Unit; 2] = [160.0, 180.0];

/// The Guild History window's layout-file key.
pub const GUILD_HISTORY_WINDOW: WindowKey = WindowKey(0xE004);
/// Its default size.
pub const GUILD_HISTORY_SIZE: [Unit; 2] = [340.0, 170.0];
/// Its distance from the screen's left and bottom edges.
pub const GUILD_HISTORY_MARGIN: [Unit; 2] = [SCREEN_MARGIN, SCREEN_MARGIN];
/// Its minimum: the scroll bar's two arrows and a minimum thumb, with room
/// for a short row.
pub const GUILD_HISTORY_MIN: [Unit; 2] = [200.0, 120.0];
/// The Guild History rows: how many, and each one's height.
pub const GH_ROWS: usize = 30;
/// A Guild History row's height.
pub const GH_ROW_HEIGHT: Unit = 18.0;

/// The name-entry window's layout-file key.
pub const NAME_ENTRY_WINDOW: WindowKey = WindowKey(0xE005);
/// Its default size.
pub const NAME_ENTRY_SIZE: [Unit; 2] = [300.0, 80.0];
/// Its left edge's offset from the screen's centre (centred), and its
/// distance from the bottom edge.
pub const NAME_ENTRY_MARGIN: [Unit; 2] = [-150.0, SCREEN_MARGIN];
/// Its minimum: the label and a 100-unit field.
pub const NAME_ENTRY_MIN: [Unit; 2] = [190.0, 80.0];
/// The name field's character limit (20 holds 19 characters).
pub const NAME_MAX_CHARS: u32 = 20;

/// Every authored string. `TextSource::Authored(i)` indexes this table. The
/// entries shown by client string id ([`string_ids`]) keep their English here.
pub const DEMO_TEXT: [&str; 81] = [
    "Game UI demo",
    "Roster",
    "Status",
    "Guest",
    "Alliance",
    "Body text, style 0",
    "Emphasis text, style 1",
    "Header1 text, style 7",
    "Header2 text, style 8",
    "Body text with an outline",
    "Body text with <c=@ItemRare>a gold rare item</c>, <b>bold</b>, <u>underlined</u> and <a color=#a0f5f8 hoverColor=#ffffff>a link</a>.",
    "Primary",
    "Toggle 3",
    "Disabled",
    // Options (14..): title, row labels, drop-list items, check boxes.
    "Options",
    "Reflections:",
    "Texture Quality:",
    "Frame Limiter:",
    "Full Screen Gamma:",
    "None",
    "Terrain and Sky",
    "Default",
    "All",
    "Low",
    "Medium",
    "High",
    "Monitor Refresh Rate",
    "30 fps",
    "60 fps",
    "Unlimited",
    "Vertical Sync",
    "Anti-Aliasing",
    "HD Bloom",
    "SSAO",
    // NPC dialog (34..): the greeting, then three options.
    "Greetings, traveller. What brings you to Ascalon?",
    "I would like to trade.",
    "Tell me about this place.",
    "Farewell.",
    // Character window (38).
    "Character",
    // Options (39).
    "Resize from window edges",
    // Tooltips (40..): three buttons, four check boxes, then the resize box.
    "A push button in the primary skin.",
    "Enables or disables the button to its right.",
    "Starts disabled. Press Toggle 3 to enable it.",
    "Waits for the monitor's refresh before showing each frame.",
    "Smooths the jagged edges of models and terrain.",
    "Not available in this demo.",
    "Also not available in this demo.",
    "When checked, any edge or corner of a window can be dragged to resize it. When unchecked, only the resize grip in the corner can. The choice is saved with your window layout.",
    // Guild History (48..): the title, then 30 fictional rows, newest first.
    "Guild History",
    "Sep 21  Aeron Swiftblade joined the guild.",
    "Sep 21  Mira Dawnsong was promoted to Officer.",
    "Sep 20  Tolen Ashcroft left the guild.",
    "Sep 20  The guild won a Guild versus Guild match.",
    "Sep 19  Kessa Brightmoor joined the guild.",
    "Sep 18  The guild hall was upgraded.",
    "Sep 18  Dorran Vale was demoted to Member.",
    "Sep 17  Ilyse Thornwood joined the guild.",
    "Sep 16  The guild changed its cape.",
    "Sep 16  Corin Blackwell joined the guild.",
    "Sep 15  Brannoc Hale joined the guild.",
    "Sep 14  Sefa Morrow was promoted to Officer.",
    "Sep 13  The guild allied with the Iron Wardens.",
    "Sep 12  Quill Ambermane left the guild.",
    "Sep 11  Vessa Grey joined the guild.",
    "Sep 10  The guild lost a Guild versus Guild match.",
    "Sep 09  Hadric Stone joined the guild.",
    "Sep 08  Lune Fairwind was promoted to Officer.",
    "Sep 07  Orrin Tallow joined the guild.",
    "Sep 06  The guild hall was moved.",
    "Sep 05  Nyra Coldbrook joined the guild.",
    "Sep 04  Evander Holt left the guild.",
    "Sep 03  The guild won a Guild versus Guild match.",
    "Sep 02  Talia Reed joined the guild.",
    "Sep 01  Garrick Fenn was promoted to Officer.",
    "Aug 31  Pell Winterbourne joined the guild.",
    "Aug 30  The guild changed its name.",
    "Aug 29  Sorrel Ives joined the guild.",
    "Aug 28  Bram Oakheart joined the guild.",
    "Aug 27  Wren Ashdown founded the guild.",
    // Name entry (79..): the title, then the field's label.
    "Character Name",
    "Name:",
];

const TITLE: usize = 0;
const LINES: usize = 5;
const MARKUP: usize = 10;
const BUTTONS: usize = 11;
const OPT_LABELS: usize = 15;
const OPT_REFLECTIONS: usize = 19;
const OPT_TEXTURE: usize = 23;
const OPT_LIMITER: usize = 26;
const OPT_CHECKS: usize = 30;
const NPC_TEXT: usize = 34;
const CHARACTER_TITLE: usize = 38;
const OPT_RESIZE_EDGES: usize = 39;
const TIP_BUTTONS: usize = 40;
const TIP_CHECKS: usize = 43;
const TIP_RESIZE: usize = 47;
const GH_ROW0: usize = 49;
const NAME_TITLE: usize = 79;

/// The NPC dialog's native size: its form gives size 0, which keeps it
/// (the form's size).
pub const NPC_SIZE: [Unit; 2] = [320.0, 180.0];
/// The form section and control that place the NPC dialog:
/// `[GmView-Dialog] NPCInteract = 512, 384, 0, 0, (no locks), 0, 100`, centred.
pub const NPC_FORM: (&str, &str) = ("GmView-Dialog", "NPCInteract");
/// Without the forms file: the same placement by hand, centred (the offset of
/// its top-left corner from the screen's centre).
const NPC_CENTRED: [Unit; 2] = [-NPC_SIZE[0] / 2.0, -NPC_SIZE[1] / 2.0];

/// The option buttons' icon types: two large icons and one small. Which type
/// the server sends for which option is not this demo's claim.
pub const NPC_ICON_TYPES: [u32; 3] = [0, 13, 3];

/// The Options window's default distance from the screen's right and top
/// edges, which it keeps at every UI scale.
pub const OPTIONS_MARGIN: [Unit; 2] = [SCREEN_MARGIN, SCREEN_MARGIN];

/// The Options window's default size.
pub const OPTIONS_SIZE: [Unit; 2] = [360.0, 310.0];

/// A window default of `size`, `margin` in from the screen corner that
/// `flags` names ([`LEFT`] or [`RIGHT`], [`TOP`] or [`BOTTOM`]). With neither
/// [`LEFT`] nor [`RIGHT`], `margin[0]` is the left edge's offset from the
/// screen's centre, which the tree then keeps (`FramePosition`'s centre
/// case); likewise `margin[1]` for the top edge with neither [`TOP`] nor
/// [`BOTTOM`]. Pair it with `Tree::set_default_anchor(window, flags)` so the window
/// keeps those distances, and stays on screen, at every UI scale.
fn corner_default(tree: &Tree, size: [Unit; 2], flags: u32, margin: [Unit; 2]) -> Rect {
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let [w, h] = size;
    let [mx, my] = margin;
    let x = if flags & RIGHT != 0 {
        screen.w - mx - w
    } else if flags & LEFT != 0 {
        mx
    } else {
        screen.w * 0.5 + mx
    };
    let y = if flags & BOTTOM != 0 {
        screen.h - my - h
    } else if flags & TOP != 0 {
        my
    } else {
        screen.h * 0.5 + my
    };
    Rect { x, y, w, h }
}

/// The markup line as UTF-16 code units, for an authored [`Template`].
static MARKUP_UNITS: [u16; DEMO_TEXT[MARKUP].len()] = ascii_units(DEMO_TEXT[MARKUP]);

/// An ASCII literal as UTF-16 code units, at compile time.
#[expect(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "const evaluation: an out-of-range index or overflow fails the build, not the program"
)]
const fn ascii_units<const N: usize>(s: &str) -> [u16; N] {
    let bytes = s.as_bytes();
    let mut out = [0u16; N];
    let mut i = 0;
    while i < N {
        assert!(bytes[i].is_ascii(), "demo markup must be ASCII");
        out[i] = bytes[i] as u16;
        i += 1;
    }
    out
}

/// The dialog rect on a fresh layout: 370×280, [`SCREEN_MARGIN`] from the
/// top-left corner; 370 keeps it clear of the centred NPC dialog at Large.
pub const WINDOW_RECT: Rect = Rect {
    x: SCREEN_MARGIN,
    y: SCREEN_MARGIN,
    w: 370.0,
    h: 280.0,
};

/// The dialog's style: caption, room for title buttons, and the resize bits
/// for [`RESIZE_BOTH`] (body 134711, the four-way grip).
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable(RESIZE_BOTH);

/// The demo windows' resizable axes `[width, height]`. The same value feeds
/// the tree's grips (`Nonclient::resizable`) and the body skin's grip art
/// ([`style::resizable`]), so the two cannot disagree.
pub const RESIZE_BOTH: [bool; 2] = [true, true];

/// The dialog's client border, top-down `[l, t, r, b]` (`[14, 30, 14, 16]`): the tree lays its
/// children out inside it.
pub const DIALOG_BORDER: [Unit; 4] = client_border(WINDOW_STYLE);

/// Minimum dialog size: the border, the three buttons (316) and
/// [`BUTTON_ROW_MARGIN`]'s right, and the text block (down to 196, plus the
/// panel's 4) just fit.
pub const WINDOW_MIN: [Unit; 2] = [
    DIALOG_BORDER[0]
        + 3.0 * BUTTON_WIDTH
        + 2.0 * BUTTON_GAP
        + BUTTON_ROW_MARGIN[0]
        + DIALOG_BORDER[2],
    280.0,
];

/// The button row's right and bottom margins in the dialog's CONTENT rect
/// (inside [`DIALOG_BORDER`]). The right one keeps the row's right edge
/// clear of the resize grip ([`GRIP_SIZE`] wide from the frame's corner,
/// which children would beat in hit priority) by 4. The client's code-laid
/// dialogs keep that corner free too, though by centring the row
/// (the rename dialog's layout).
pub const BUTTON_ROW_MARGIN: [Unit; 2] = [GRIP_SIZE[0] + 4.0 - DIALOG_BORDER[2], 6.0];
/// The gap between two buttons in the row.
pub const BUTTON_GAP: Unit = 8.0;

/// The strip a window whose content fills it keeps free along its bottom
/// edge, so the resize grip ([`GRIP_SIZE`] tall) stays reachable: the grip's
/// height plus 4.
pub const GRIP_CLEAR: Unit = GRIP_SIZE[1] + 4.0;

/// Minimum Options size: the label column (148) plus a 100-unit control and
/// its 12-unit margin, and the resize check box (down to 294) plus 8.
pub const OPTIONS_MIN: [Unit; 2] = [260.0, 302.0];

/// Push-button width.
pub const BUTTON_WIDTH: Unit = 100.0;

/// Push-button height: the skin's authored 32 texels, laid 1:1 (Assumed). The
/// body art's pill is 20 texels tall inside its 32. The text inset `{10, 11,
/// 10, 9}` then leaves exactly the Body cell (12).
pub const BUTTON_HEIGHT: Unit = 32.0;

/// Client string ids the demo shows in place of its literals, which remain in
/// [`DEMO_TEXT`] as their English reading. Assumed: the four tab ids are the
/// guild window's tabs (they are adjacent). With no archive they draw as
/// digits, which is correct.
pub mod string_ids {
    use eden_client::labels::PregameButton;

    /// "Roster", "Status", "Guest", "Alliance".
    pub const TABS: [u32; 4] = [0x217, 0x218, 0x216, 0x215];
    /// The Options window's title.
    pub const OPTIONS_TITLE: u32 = 0x541;
    /// The Guild History window's title.
    pub const GUILD_HISTORY_TITLE: u32 = 0x241;
    /// "Name:".
    pub const NAME_LABEL: u32 = 0x883f;
    /// Button 1: the pregame Play button's label.
    pub const BUTTON0: u32 = PregameButton::Play.string_id();
}

/// A client string label and its probe source.
fn client_text(id: u32) -> (LabelText, TextSource) {
    (LabelText::client(id), TextSource::Authored(id))
}

fn source(i: usize) -> TextSource {
    TextSource::Authored(u32::try_from(i).unwrap_or(u32::MAX))
}

fn plain(i: usize) -> RichText {
    RichText::plain(DEMO_TEXT.get(i).copied().unwrap_or_default())
}

fn rect(x: Unit, y: Unit, w: Unit, h: Unit) -> Rect {
    Rect { x, y, w, h }
}

fn child(rect: Rect, control: Box<dyn super::Control>, enabled: bool) -> FrameSpec {
    FrameSpec {
        rect,
        control,
        enabled,
        nonclient: None,
        window: None,
        modal: false,
    }
}

/// Adds a child that keeps the edges `flags` names ([`LEFT`], [`RIGHT`],
/// [`TOP`], [`BOTTOM`]; both of an axis stretch).
///
/// The demo authors `rect` relative to the parent's FRAME. A skinned window lays its anchored
/// children out in its content rect (the frame less its client border, which the tree applies), so
/// the rect is moved into content coordinates first: every child keeps its authored place and edge
/// distances. A title button, which sits in the caption above the content, gets a negative content
/// offset.
fn anchored(
    tree: &mut Tree,
    parent: FrameId,
    rect: Rect,
    control: Box<dyn super::Control>,
    enabled: bool,
    flags: u32,
) -> FrameId {
    let [l, t, _, _] = tree.content_inset(parent);
    let rect = Rect {
        x: rect.x - l,
        y: rect.y - t,
        ..rect
    };
    tree.add_anchored(parent, child(rect, control, enabled), flags)
}

/// Builds the scene under the tree's root, every window hand-placed. All text
/// is authored literals.
pub fn build_demo(tree: &mut Tree, res: &mut Resources) -> DemoIds {
    build_demo_with_forms(tree, res, None)
}

/// [`build_demo`], with the windows that have a form section placed by it
/// (fileId 96337); `None`, or a missing section, keeps the hand placement.
pub fn build_demo_with_forms(
    tree: &mut Tree,
    _res: &mut Resources,
    forms: Option<&UiForms>,
) -> DemoIds {
    build_with(tree, forms)
}

#[cfg(test)]
fn build(tree: &mut Tree) -> DemoIds {
    build_with(tree, None)
}

fn build_with(tree: &mut Tree, forms: Option<&UiForms>) -> DemoIds {
    let root = tree.root();
    let window = tree.add(
        root,
        FrameSpec {
            rect: WINDOW_RECT,
            control: Box::new(Window::new(
                plain(TITLE),
                source(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
            enabled: true,
            nonclient: Some(Nonclient::new(
                // The title text band. width <= 0: the frame's width
                rect(0.0, 0.0, 0.0, 20.0),
                super::window_styles::WindowKind::Style(WINDOW_STYLE),
                WINDOW_MIN,
            )),
            window: Some(DEMO_WINDOW),
            modal: false,
        },
    );
    // The close box is the window's own (`window_frame::close_box`, `style::BUTTON_AREA`).
    let tabs = add_tabs(tree, window);
    add_text_block(tree, window);
    let buttons = add_buttons(tree, window);
    let options = add_options(tree);
    let npc = add_npc(tree, forms);
    let (character, doll) = add_character(tree);
    let guild_history = add_guild_history(tree);
    let name_entry = add_name_entry(tree);
    let ids = DemoIds {
        window,
        tabs,
        buttons,
        options,
        npc,
        character,
        doll,
        guild_history,
        name_entry,
    };
    name_frames(tree, &ids);
    // After the names: the layout addresses the buttons by child code. It is
    // well-formed by construction (a test pins `validate`).
    let _ = tree.set_code_layout(ids.window, Some(button_layout(tree, &ids)));
    sync_resize_check(tree, &ids);
    mouse_off_for_decoration(tree, tree.root());
    ids
}

/// Mouse-disables every plain text frame (a [`Label`] without a link) and
/// every [`Panel`] under `parent`, as the client does its text, image and
/// decoration frames. Press, hover, wheel and tooltips then reach the frame under them: the wheel
/// over a Guild History row scrolls its view. A label with a link keeps the mouse for its hover
/// colour.
fn mouse_off_for_decoration(tree: &mut Tree, parent: FrameId) {
    for id in tree.children(parent).to_vec() {
        let plain_text = tree
            .control_mut::<Label>(id)
            .is_some_and(|l| !l.has_links());
        if plain_text || tree.control_mut::<Panel>(id).is_some() {
            tree.set_mouse_enabled(id, false);
        }
        mouse_off_for_decoration(tree, id);
    }
}

/// A dialog with no header bar: with no caption style it draws 134710 over the
/// whole skin rect and no title. It has no caption to drag, and is not movable
/// here.
///
/// The window is placed by its form ([`NPC_FORM`]) when `forms` has it, else by
/// hand at the same centred rect.
fn add_npc(tree: &mut Tree, forms: Option<&UiForms>) -> NpcIds {
    let root = tree.root();
    let [w, h] = NPC_SIZE;
    let spec = FrameSpec {
        rect: rect(0.0, 0.0, w, h), // the native size; the form places it
        control: Box::new(Window::new(plain(NPC_TEXT), source(NPC_TEXT), 0, [0; 4])),
        enabled: true,
        nonclient: None,
        window: Some(NPC_WINDOW),
        modal: false,
    };
    let (section, control) = NPC_FORM;
    let placed = match forms.and_then(|f| f.form(section)) {
        Some(form) => add_form_window(tree, root, spec, form, control, SafeZone::NONE),
        None => Err(spec),
    };
    let window = placed.unwrap_or_else(|mut spec| {
        spec.rect = corner_default(tree, NPC_SIZE, 0, NPC_CENTRED);
        let id = tree.add(root, spec);
        tree.set_default_anchor(id, 0);
        id
    });
    tree.add(
        window,
        child(
            rect(14.0, 10.0, 292.0, 36.0),
            Box::new(Label::new(
                plain(NPC_TEXT),
                source(NPC_TEXT),
                0,
                0,
                LayoutFlags(0),
            )),
            true,
        ),
    );
    // Each option as tall as its icon asks and `OPTION_GAP` after the one
    // before, as the client stacks them (`npc_dialog::option_height`,
    // `npc_dialog::stack`): 40, 24, 40 here, which the fixed window holds.
    let mut options = [FrameId(0); 3];
    let mut y = 46.0;
    for ((slot, kind), i) in options.iter_mut().zip(NPC_ICON_TYPES).zip(0u8..) {
        let text = NPC_TEXT.saturating_add(1).saturating_add(usize::from(i));
        let h = option_height(None, dialog_icon_size(kind));
        *slot = tree.add(
            window,
            child(
                rect(16.0, y, 288.0, h),
                Box::new(DialogButton::new(plain(text), source(text), kind)),
                true,
            ),
        );
        y += h + OPTION_GAP;
    }
    NpcIds { window, options }
}

/// The Character window: a captioned, resizable window whose page frames the paper-doll viewport,
/// as the doll sits inside its parent's art (the viewport draws no skin). Camera input on. The
/// viewport and page stretch with the window.
fn add_character(tree: &mut Tree) -> (FrameId, FrameId) {
    let root = tree.root();
    let [w, h] = CHARACTER_SIZE;
    let default = corner_default(tree, CHARACTER_SIZE, RIGHT | BOTTOM, CHARACTER_MARGIN);
    let window = tree.add(
        root,
        FrameSpec {
            rect: default,
            control: Box::new(Window::new(
                plain(CHARACTER_TITLE),
                source(CHARACTER_TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
            enabled: true,
            nonclient: Some(Nonclient::new(
                rect(0.0, 0.0, 0.0, 20.0),
                super::window_styles::WindowKind::Style(WINDOW_STYLE),
                CHARACTER_MIN,
            )),
            window: Some(CHARACTER_WINDOW),
            modal: false,
        },
    );
    tree.set_default_anchor(window, RIGHT | BOTTOM);
    let all = LEFT | RIGHT | TOP | BOTTOM;
    anchored(
        tree,
        window,
        rect(14.0, 30.0, w - 28.0, h - 30.0 - GRIP_CLEAR),
        Box::new(Panel::new(134_714, Some(134_720))),
        true,
        all,
    );
    let doll = anchored(
        tree,
        window,
        rect(18.0, 34.0, w - 36.0, h - 38.0 - GRIP_CLEAR),
        Box::new(ViewportFrame::new(DOLL_VIEWPORT, true)),
        true,
        all,
    );
    (window, doll)
}

/// A captioned, movable, resizable window at `default`, kept against the
/// screen edges `anchor` names.
fn add_window(
    tree: &mut Tree,
    default: Rect,
    (title, title_source): (LabelText, TextSource),
    resizable: [bool; 2],
    min: [Unit; 2],
    key: WindowKey,
    anchor: u32,
) -> FrameId {
    let root = tree.root();
    let window_style = style::CAPTION | style::BUTTON_AREA | style::resizable(resizable);
    let window = tree.add(
        root,
        FrameSpec {
            rect: default,
            control: Box::new(Window::new(title, title_source, window_style, [0; 4])),
            enabled: true,
            nonclient: Some(Nonclient::new(
                rect(0.0, 0.0, 0.0, 20.0),
                super::window_styles::WindowKind::Style(window_style),
                min,
            )),
            window: Some(key),
            modal: false,
        },
    );
    tree.set_default_anchor(window, anchor);
    window
}

/// The Guild History window: the scroll view ([`ScrollView`]) over 30 authored rows. The rows are
/// the view's children, so the view scrolls and clips them; they stop short of the bar. The view
/// stretches with the window, and its bar goes when the window is taller than the rows.
fn add_guild_history(tree: &mut Tree) -> GuildHistoryIds {
    let flags = LEFT | BOTTOM;
    let default = corner_default(tree, GUILD_HISTORY_SIZE, flags, GUILD_HISTORY_MARGIN);
    let window = add_window(
        tree,
        default,
        client_text(string_ids::GUILD_HISTORY_TITLE),
        RESIZE_BOTH,
        GUILD_HISTORY_MIN,
        GUILD_HISTORY_WINDOW,
        flags,
    );
    let [w, h] = GUILD_HISTORY_SIZE;
    let view_w = w - 28.0;
    let rows = f32::from(u8::try_from(GH_ROWS).unwrap_or(u8::MAX));
    let view = anchored(
        tree,
        window,
        rect(14.0, 30.0, view_w, h - 30.0 - GRIP_CLEAR),
        Box::new(ScrollView::new(rows * GH_ROW_HEIGHT)),
        true,
        LEFT | RIGHT | TOP | BOTTOM,
    );
    let row_w = view_w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
    let one_line = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
    for (i, y) in (0..GH_ROWS).zip((0u8..).map(|i| f32::from(i) * GH_ROW_HEIGHT)) {
        let text = GH_ROW0.saturating_add(i);
        // A plain text frame: [`mouse_off_for_decoration`] lets the wheel
        // over it reach the view.
        anchored(
            tree,
            view,
            rect(0.0, y, row_w, GH_ROW_HEIGHT),
            Box::new(Label::new(plain(text), source(text), 0, 0, one_line)),
            true,
            LEFT | RIGHT | TOP,
        );
    }
    GuildHistoryIds { window, view }
}

/// The name-entry window: a "Name:" label and an [`EditBox`],
/// which stretches with the window's width. Resizable across
/// only.
fn add_name_entry(tree: &mut Tree) -> NameEntryIds {
    let flags = BOTTOM; // centred across, kept against the bottom edge
    let default = corner_default(tree, NAME_ENTRY_SIZE, flags, NAME_ENTRY_MARGIN);
    let window = add_window(
        tree,
        default,
        (plain(NAME_TITLE).into(), source(NAME_TITLE)),
        [true, false],
        NAME_ENTRY_MIN,
        NAME_ENTRY_WINDOW,
        flags,
    );
    let [w, _] = NAME_ENTRY_SIZE;
    anchored(
        tree,
        window,
        rect(18.0, 30.0, 48.0, 24.0),
        Box::new(Label::new(
            LabelText::client(string_ids::NAME_LABEL),
            TextSource::Authored(string_ids::NAME_LABEL),
            0,
            0,
            LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        )),
        true,
        LEFT | TOP,
    );
    let mut edit = EditBox::new();
    edit.set_max_char_count(NAME_MAX_CHARS);
    let edit = anchored(
        tree,
        window,
        rect(70.0, 30.0, w - 88.0, 24.0),
        Box::new(edit),
        true,
        LEFT | RIGHT | TOP,
    );
    NameEntryIds { window, edit }
}

/// The demo's tooltips: authored text at the default
/// placement (the tip's bottom-left on the owner's top-right, no clamp). The
/// resize box's tip is long and narrow (200 units), so its wrap shows.
pub fn build_demo_tips(ids: &DemoIds) -> TipLayer {
    let mut tips = TipLayer::default();
    for (i, &b) in ids.buttons.iter().enumerate() {
        tips.register(b, Tip::text(plain(TIP_BUTTONS.saturating_add(i))));
    }
    for (i, &c) in ids.options.checks.iter().enumerate() {
        tips.register(c, Tip::text(plain(TIP_CHECKS.saturating_add(i))));
    }
    tips.register(
        ids.options.resize_edges,
        Tip::text(plain(TIP_RESIZE)).with_style(tip_style::NARROW),
    );
    tips
}

fn items(from: usize, count: usize) -> Vec<RichText> {
    (from..from.saturating_add(count)).map(plain).collect()
}

/// The Options window: a label and a control per row, then four check boxes,
/// two disabled. Every rect is hand-placed.
fn add_options(tree: &mut Tree) -> OptionsIds {
    let root = tree.root();
    // Anchored right and top, so it stays on screen at every UI scale (no
    // clamp: as the client does).
    let default = corner_default(tree, OPTIONS_SIZE, RIGHT | TOP, OPTIONS_MARGIN);
    let [opt_w, _] = OPTIONS_SIZE;
    let window = tree.add(
        root,
        FrameSpec {
            rect: default,
            control: Box::new(Window::new(
                LabelText::client(string_ids::OPTIONS_TITLE),
                TextSource::Authored(string_ids::OPTIONS_TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
            enabled: true,
            nonclient: Some(Nonclient::new(
                rect(0.0, 0.0, 0.0, 20.0),
                super::window_styles::WindowKind::Style(WINDOW_STYLE),
                OPTIONS_MIN,
            )),
            window: Some(OPTIONS_WINDOW),
            modal: false,
        },
    );
    tree.set_default_anchor(window, RIGHT | TOP);
    // Rows 33 apart: the client's drop-list rows are ~38 px apart at Large.
    let row_y = |i: u8| 30.0 + 33.0 * f32::from(i);
    for i in 0..4u8 {
        let text = OPT_LABELS.saturating_add(usize::from(i));
        anchored(
            tree,
            window,
            rect(14.0, row_y(i), 130.0, 32.0),
            Box::new(Label::new(
                plain(text),
                source(text),
                0,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            )),
            true,
            LEFT | TOP,
        );
    }
    // The drop-list bar is its art's 32 units tall, as the button is.
    let lists = [
        (OPT_REFLECTIONS, 4, 3),
        (OPT_TEXTURE, 3, 2),
        (OPT_LIMITER, 4, 0),
    ];
    let mut drops = [FrameId(0); 3];
    // Drop lists and slider stretch between the label column and the right edge.
    for ((slot, (from, count, selected)), i) in drops.iter_mut().zip(lists).zip(0u8..) {
        *slot = anchored(
            tree,
            window,
            rect(146.0, row_y(i), opt_w - 160.0, 32.0),
            Box::new(DropList::new(items(from, count), source(from), selected)),
            true,
            LEFT | RIGHT | TOP,
        );
    }
    let slider = anchored(
        tree,
        window,
        rect(146.0, row_y(3), opt_w - 160.0, 32.0),
        Box::new(Slider::new(0.6)),
        true,
        LEFT | RIGHT | TOP,
    );
    let mut checks = [FrameId(0); 4];
    let states = [(true, true), (false, true), (true, false), (false, false)];
    for ((slot, (checked, enabled)), i) in checks.iter_mut().zip(states).zip(0u8..) {
        let text = OPT_CHECKS.saturating_add(usize::from(i));
        *slot = anchored(
            tree,
            window,
            rect(14.0, 176.0 + 24.0 * f32::from(i), 200.0, 22.0),
            Box::new(CheckBox::new(plain(text), source(text), checked)),
            enabled,
            LEFT | TOP,
        );
    }
    // Unchecked = the retail single corner box (the default).
    let resize_edges = anchored(
        tree,
        window,
        rect(14.0, 272.0, 200.0, 22.0),
        Box::new(CheckBox::new(
            plain(OPT_RESIZE_EDGES),
            source(OPT_RESIZE_EDGES),
            false,
        )),
        true,
        LEFT | TOP,
    );
    OptionsIds {
        window,
        drops,
        slider,
        checks,
        resize_edges,
    }
}

/// The tab row, then its page (body 134714, outline 134720).
fn add_tabs(tree: &mut Tree, window: FrameId) -> [FrameId; 4] {
    let mut tabs = [FrameId(0); 4];
    // Widths chosen for Large, 4 apart, from the client rect's corner
    // (`DIALOG_BORDER`: every child inside it).
    let placed = [(14.0, 63.0), (81.0, 63.0), (148.0, 59.0), (211.0, 70.0)];
    let labelled = placed.into_iter().zip(string_ids::TABS);
    for (i, (slot, ((x, w), id))) in tabs.iter_mut().zip(labelled).enumerate() {
        let checked = i == 0;
        *slot = anchored(
            tree,
            window,
            rect(x, 30.0, w, 24.0),
            Box::new(Tab::new(
                LabelText::client(id),
                TextSource::Authored(id),
                checked,
            )),
            true,
            LEFT | TOP,
        );
    }
    // The page stretches both ways, stopping 84 above the bottom (the buttons).
    anchored(
        tree,
        window,
        rect(14.0, 54.0, WINDOW_RECT.w - 28.0, 146.0),
        Box::new(Panel::new(134_714, Some(134_720))),
        true,
        LEFT | RIGHT | TOP | BOTTOM,
    );
    tabs
}

/// A styling check: one line per style, then the markup line.
fn add_text_block(tree: &mut Tree, window: FrameId) {
    let one_line = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
    let lines: [(u32, u32); 5] = [(0, 0), (1, 0), (7, 0), (8, 0), (0, effect::OUTLINE)];
    for ((i, (style_id, extra)), y) in lines
        .into_iter()
        .enumerate()
        .zip([60.0, 80.0, 100.0, 120.0, 140.0])
    {
        let text = LINES.saturating_add(i);
        anchored(
            tree,
            window,
            rect(20.0, y, WINDOW_RECT.w - 40.0, 20.0),
            Box::new(Label::new(
                plain(text),
                source(text),
                style_id,
                extra,
                one_line,
            )),
            true,
            LEFT | RIGHT | TOP,
        );
    }
    anchored(
        tree,
        window,
        rect(20.0, 162.0, WINDOW_RECT.w - 40.0, 34.0),
        Box::new(Label::new(
            rich_text(&Template::from_static(&MARKUP_UNITS)),
            source(MARKUP),
            0,
            0,
            LayoutFlags(0),
        )),
        true,
        LEFT | RIGHT | TOP,
    );
}

/// Three buttons along the bottom, 8 apart. Button 3 starts disabled.
fn add_buttons(tree: &mut Tree, window: FrameId) -> [FrameId; 3] {
    let skins = [
        ButtonSkin::Primary,
        ButtonSkin::Standard,
        ButtonSkin::Standard,
    ];
    let mut buttons = [FrameId(0); 3];
    let [right, bottom] = BUTTON_ROW_MARGIN;
    let pitch = BUTTON_WIDTH + BUTTON_GAP;
    // Frame-relative, as [`anchored`] takes them: the content edge is the
    // border in from the frame's.
    let last_x = WINDOW_RECT.w - DIALOG_BORDER[2] - right - BUTTON_WIDTH;
    for (i, ((slot, skin), x)) in buttons
        .iter_mut()
        .zip(skins)
        .zip([last_x - 2.0 * pitch, last_x - pitch, last_x])
        .enumerate()
    {
        let text = BUTTONS.saturating_add(i);
        // Button 1 shows a client string, the pregame Play button's.
        let (label, label_source) = if i == 0 {
            client_text(string_ids::BUTTON0)
        } else {
            (plain(text).into(), source(text))
        };
        // The same rects the code layout ([`button_layout`]) produces; it
        // runs after the anchors and wins.
        *slot = anchored(
            tree,
            window,
            rect(
                x,
                WINDOW_RECT.h - DIALOG_BORDER[3] - BUTTON_HEIGHT - bottom,
                BUTTON_WIDTH,
                BUTTON_HEIGHT,
            ),
            Box::new(Button::new(label, label_source, skin).with_min_width(BUTTON_WIDTH)),
            i != 2,
            RIGHT | BOTTOM,
        );
    }
    buttons
}

/// The button row as the client's code layout builds one: right-aligned on the bottom edge,
/// [`BUTTON_ROW_MARGIN`] in from the right and bottom (clear of the grip), each button at least
/// [`BUTTON_WIDTH`] × [`BUTTON_HEIGHT`], [`BUTTON_GAP`] apart. At the default size these are the
/// anchored rects.
fn button_layout(tree: &Tree, ids: &DemoIds) -> ControlLayout {
    let [right, bottom] = BUTTON_ROW_MARGIN;
    let mut l = ControlLayout::new();
    l.column(LayoutH::Fill, LayoutV::Fill, false);
    l.row(LayoutH::Right, LayoutV::Bottom, true)
        .set_margins(Margins {
            left: 0.0,
            bottom,
            right,
            top: 0.0,
        });
    for (i, code) in ids.buttons.iter().filter_map(|&b| tree.code(b)).enumerate() {
        if i > 0 {
            l.gap(BUTTON_GAP, LayoutH::Left, LayoutV::Top);
        }
        l.child(code, LayoutH::Left, LayoutV::Top, true)
            .set_dims([BUTTON_WIDTH, BUTTON_HEIGHT], DimsType::Min);
    }
    l.end();
    l.end();
    l
}

/// `EDEN_UI_SHOT`'s scripted input: button 1
/// hovered, button 2 pressed and held, button 3 disabled.
///
/// Button 1's hover goes through the tree (a pointer move to its centre), so
/// the probe's `hovered` matches the drawing. One pointer cannot also hold
/// button 2 down, so button 2's state is set on the control directly. The
/// probe therefore shows it neither hovered nor pressed.
pub fn script_shot_states(tree: &mut Tree, ids: &DemoIds) {
    if let Some(r) = tree.abs_rect(ids.buttons[0]) {
        let d = tree.scale().to_device(Rect {
            x: r.x + r.w / 2.0,
            y: r.y + r.h / 2.0,
            w: 0.0,
            h: 0.0,
        });
        tree.input(GameInput::PointerMoved([d.x, d.y]));
    }
    if let Some(b) = tree.control_mut::<Button>(ids.buttons[1]) {
        b.set_state(ButtonState {
            hovered: true,
            press: Press::Down,
        });
    }
    tree.set_enabled(ids.buttons[2], false);
    // The Reflections list open, its first row hovered.
    let reflections = ids.options.drops[0];
    drop_list::route(tree, Notify::Activated(reflections));
    if let Some(popup) = tree.popup_of(reflections)
        && let Some(list) = tree.control_mut::<DropListPopup>(popup)
    {
        list.set_hover(Some(0));
    }
}

/// Sets the "Resize from window edges" box from the tree's resize mode
/// [`build_demo`] calls it; call it again after
/// `Tree::apply_placements` loads a layout file.
pub fn sync_resize_check(tree: &mut Tree, ids: &DemoIds) {
    let edges = tree.resize_mode() == ResizeMode::Edges;
    if let Some(b) = tree.control_mut::<CheckBox>(ids.options.resize_edges) {
        b.set_checked(edges);
    }
}

/// Every demo window's layout-file key, in creation order.
pub const DEMO_WINDOWS: [WindowKey; 6] = [
    DEMO_WINDOW,
    OPTIONS_WINDOW,
    NPC_WINDOW,
    CHARACTER_WINDOW,
    GUILD_HISTORY_WINDOW,
    NAME_ENTRY_WINDOW,
];

impl DemoIds {
    /// Every demo window's frame, in [`DEMO_WINDOWS`] order.
    pub fn windows(&self) -> [FrameId; 6] {
        [
            self.window,
            self.options.window,
            self.npc.window,
            self.character,
            self.guild_history.window,
            self.name_entry.window,
        ]
    }
}

/// `F5`: every demo window shown again at its default placement
/// (`Tree::reset_window`, per key in [`DEMO_WINDOWS`]).
pub fn reset_all(tree: &mut Tree) {
    for key in DEMO_WINDOWS {
        tree.reset_window(key);
    }
}

/// What the shell should do after a notify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemoEvent {
    /// Nothing beyond what [`on_notify`] did.
    None,
    /// The close button was clicked, or Escape closed it, and the dialog is
    /// now hidden. F5 shows it again (`Tree::set_visible`,
    /// `Tree::reset_window`).
    Close,
}

/// The demo's reactions to the tree's notifies. Call it with every notify
/// from `Tree::input`:
/// - drop lists open, pick and close first ([`drop_list::route`]);
/// - a tab checked unchecks the others;
/// - button 2 toggles button 3's `enabled`;
/// - "Resize from window edges" sets the tree's resize mode;
/// - close, or Escape with nothing focused, hides the dialog.
pub fn on_notify(tree: &mut Tree, ids: &DemoIds, notify: Notify) -> DemoEvent {
    let Some(notify) = drop_list::route(tree, notify) else {
        return DemoEvent::None;
    };
    match notify {
        Notify::CheckedOn(id) if ids.tabs.contains(&id) => {
            for tab in ids.tabs {
                if let Some(t) = tree.control_mut::<Tab>(tab) {
                    t.set_checked(tab == id);
                }
            }
            DemoEvent::None
        }
        Notify::Activated(id) if id == ids.buttons[1] => {
            let target = ids.buttons[2];
            let enabled = tree.is_enabled(target);
            tree.set_enabled(target, !enabled);
            DemoEvent::None
        }
        Notify::CheckedOn(id) if id == ids.options.resize_edges => {
            tree.set_resize_mode(ResizeMode::Edges);
            DemoEvent::None
        }
        Notify::CheckedOff(id) if id == ids.options.resize_edges => {
            tree.set_resize_mode(ResizeMode::Client);
            DemoEvent::None
        }
        Notify::CloseClicked(id) if id == ids.window => {
            tree.set_visible(ids.window, false);
            DemoEvent::Close
        }
        // Every other window with a close box hides; F5 brings it back
        // ([`reset_all`]).
        Notify::CloseClicked(id) => {
            tree.set_visible(id, false);
            DemoEvent::None
        }
        // Escape with nothing focused: the tree has already hidden it.
        Notify::EscapeClosed(id) if id == ids.window => DemoEvent::Close,
        _ => DemoEvent::None,
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "small fixture sizes and whole-quad counts"
)]
mod tests;
