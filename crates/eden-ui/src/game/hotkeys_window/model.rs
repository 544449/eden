//! What the window shows, what a press asks, and the rows its lists offer.

use super::super::list_window::Piece;
use super::super::widgets::map_picker::MapCatalog;
use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;

/// The kinds the "Create Hotkey" popup creates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddKind {
    /// `SendChat`.
    Chat,
    /// `UseItem`.
    Item,
    /// `HotkeyAction` ("Execute...").
    Action,
    /// `Dialog`.
    Dialog,
    /// "Toggle...": `HotkeyToggle` at its default target,
    /// `Clicker` (`HotkeyToggle.h:14`); the editor's list picks the target
    /// ([`TOGGLE_TARGETS`]).
    Toggle,
    /// `Target`.
    Target,
    /// `DropUseBuff`.
    DropUseBuff,
    /// `FlagHero`.
    FlagHero,
    /// `EquipItem` (by bag slot).
    EquipItem,
    /// `GWKey`.
    UiKey,
    /// `Move`.
    Move,
    /// `CommandPet`.
    CommandPet,
    /// `HotkeyGroup` (unnamed, as `new HotkeyGroup(nullptr, nullptr)`).
    Group,
}

/// The "Create Hotkey" popup's entries in GWToolbox's order
/// (`HotkeysWindow.cpp` 384-460: Send Chat, Use Item, Drop or Use Buff,
/// Toggle..., Execute..., Guild Wars Key, Target, Move to, Dialog, Equip
/// Item, Flag Hero, Command Pet, a separator ([`CREATE_SEPARATOR`]),
/// Hotkey Group). An entry's value is its index.
pub const CREATE: [(AddKind, EdenText); 13] = [
    (AddKind::Chat, EdenText::HotkeysAddChat),
    (AddKind::Item, EdenText::HotkeysAddItem),
    (AddKind::DropUseBuff, EdenText::HotkeysAddDropUseBuff),
    (AddKind::Toggle, EdenText::HotkeysCreateToggle),
    (AddKind::Action, EdenText::HotkeysAddAction),
    (AddKind::UiKey, EdenText::HotkeysAddGameKey),
    (AddKind::Target, EdenText::HotkeysAddTarget),
    (AddKind::Move, EdenText::HotkeysAddMove),
    (AddKind::Dialog, EdenText::HotkeysAddDialog),
    (AddKind::EquipItem, EdenText::HotkeysAddEquipItem),
    (AddKind::FlagHero, EdenText::HotkeysAddFlagHero),
    (AddKind::CommandPet, EdenText::HotkeysAddCommandPet),
    (AddKind::Group, EdenText::HotkeysCreateGroup),
];
/// The [`CREATE`] entry the separator sits above ("Hotkey Group").
pub const CREATE_SEPARATOR: usize = 12;

/// A `Toggle` hotkey's targets in `HotkeyToggle::GetText`'s
/// order (Clicker, Pcons, Coin Drop, Tick), Pcons left out (not
/// implemented); **OURS** labels: the former Add buttons' "Toggle …" texts.
pub const TOGGLE_TARGETS: [EdenText; 3] = [
    EdenText::HotkeysAddClicker,
    EdenText::HotkeysAddCoinDrop,
    EdenText::HotkeysAddTick,
];

/// `HotkeyAction`'s "Actions" combo rows
/// (`HotkeyAction::GetText`, in `DrawSettings`' order; the client's numbers
/// are `eden_client::qol::hotkeys::ACTIONS`).
pub const ACTION_ROWS: [EdenText; 4] = [
    EdenText::HotkeysActionChest,
    EdenText::HotkeysActionDropGold,
    EdenText::HotkeysActionTitle,
    EdenText::HotkeysActionEnter,
];

/// The picker's Cancel value (no item id is 0).
pub(super) const PICK_CANCEL: u32 = 0;
/// …: a bag name row's value (never picked: the row is disabled).
pub(super) const PICK_HEADER: u32 = u32::MAX;

/// `HotkeyUseItem`'s "Use By" radio buttons, as a list:
/// Item, Slot.
pub const USE_BY: [EdenText; 2] = [EdenText::HotkeysUseByItem, EdenText::HotkeysUseBySlot];

/// The number fields ([`Field::Part`]).
pub const PARTS: usize = 4;

/// The number fields' prompts, by kind (`None`: the field
/// is hidden).
pub const FLAG_PARTS: [Option<EdenText>; PARTS] = [
    Some(EdenText::HotkeysHeroPrompt),
    Some(EdenText::HotkeysDegreePrompt),
    Some(EdenText::HotkeysDistancePrompt),
    None,
];
/// … `EquipItem`'s: bag, slot.
pub const EQUIP_PARTS: [Option<EdenText>; PARTS] = [
    Some(EdenText::HotkeysBagPrompt),
    Some(EdenText::HotkeysSlotPrompt),
    None,
    None,
];
/// `Move`'s: x, y, trigger range, distance from location.
pub const MOVE_PARTS: [Option<EdenText>; PARTS] = [
    Some(EdenText::HotkeysXPrompt),
    Some(EdenText::HotkeysYPrompt),
    Some(EdenText::HotkeysRangePrompt),
    Some(EdenText::HotkeysFromPrompt),
];
/// `HotkeyMove`'s two radio buttons, as a list: Location, Target.
pub const MOVE_TYPES: [EdenText; 2] = [EdenText::HotkeysMoveLocation, EdenText::HotkeysAddTarget];
/// `HotkeyDropUseBuff`'s "Skill" combo
/// (`HotkeyDropUseBuff.cpp` 71-89): Recall, Unyielding Aura, Holy Veil and
/// their skill ids (the client's), then Other (its own Skill ID field).
pub const BUFF_PRESETS: [(EdenText, u32); 4] = [
    (EdenText::HotkeysBuffRecall, 925),
    (EdenText::HotkeysBuffUnyieldingAura, 268),
    (EdenText::HotkeysBuffHolyVeil, 309),
    (EdenText::HotkeysBuffOther, 0),
];
/// [`BUFF_PRESETS`]' Other row.
pub const BUFF_OTHER: usize = 3;

/// The preset row of a Drop/Use Buff's `skill` (Other when none names it).
#[must_use]
pub fn buff_preset(skill: u32) -> usize {
    BUFF_PRESETS[..BUFF_OTHER]
        .iter()
        .position(|&(_, id)| id == skill)
        .unwrap_or(BUFF_OTHER)
}

/// `HotkeyCommandPet`'s `behaviors`, in `GW::HeroBehavior` order.
pub const PET_BEHAVIORS: [EdenText; 3] = [
    EdenText::HotkeysPetFight,
    EdenText::HotkeysPetGuard,
    EdenText::HotkeysPetAvoid,
];

/// `HotkeyTarget`'s type rows (`type_labels`) and each one's value
/// prompt (`identifier_labels`).
pub const TARGET_TYPES: [(EdenText, EdenText); 3] = [
    (EdenText::HotkeysTargetNpc, EdenText::HotkeysTargetNpcPrompt),
    (
        EdenText::HotkeysTargetSignpost,
        EdenText::HotkeysTargetSignpostPrompt,
    ),
    (
        EdenText::HotkeysTargetItem,
        EdenText::HotkeysTargetItemPrompt,
    ),
];

/// One per-hotkey switch (`TBHotkey`'s bools).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// `active`.
    Active,
    /// `block_gw`.
    BlockKey,
    /// `trigger_on_key_up`.
    KeyUp,
    /// `strict_key_combo`.
    Strict,
    /// `block_other_hotkeys_on_trigger`.
    BlockOthers,
    /// `trigger_on_explorable`.
    OnExplorable,
    /// `trigger_on_outpost`.
    OnOutpost,
    /// `trigger_on_pvp_character`.
    OnPvp,
    /// `trigger_on_gain_focus`.
    OnGainFocus,
    /// `trigger_on_lose_focus`.
    OnLoseFocus,
    /// `trigger_in_desktop_mode`.
    DesktopMode,
    /// `trigger_in_controller_mode`.
    ControllerMode,
    /// `show_message_in_emote_channel`.
    ShowMessage,
    /// `show_error_on_failure`.
    ShowError,
}

/// The switches' boxes, in their order.
pub const FLAGS: [(Flag, EdenText); 14] = [
    (Flag::Active, EdenText::HotkeysActive),
    (Flag::BlockKey, EdenText::HotkeysBlockKey),
    (Flag::KeyUp, EdenText::HotkeysKeyUp),
    (Flag::Strict, EdenText::HotkeysStrict),
    (Flag::BlockOthers, EdenText::HotkeysBlockOthers),
    (Flag::OnExplorable, EdenText::HotkeysOnExplorable),
    (Flag::OnOutpost, EdenText::HotkeysOnOutpost),
    (Flag::OnPvp, EdenText::HotkeysOnPvp),
    (Flag::OnGainFocus, EdenText::HotkeysOnGainFocus),
    (Flag::OnLoseFocus, EdenText::HotkeysOnLoseFocus),
    // `TBHotkey.cpp` 579 / 581.
    (Flag::DesktopMode, EdenText::HotkeysDesktopMode),
    (Flag::ControllerMode, EdenText::HotkeysControllerMode),
    // One box for every kind (GWToolbox shows it on
    // Dialog, Move, Send Chat `/`, Target and Toggle).
    (Flag::ShowMessage, EdenText::HotkeysShowMessage),
    // One box for every kind (GWToolbox shows it on
    // Equip Item and Use Item, `HotkeyEquipItem.cpp` 226, `HotkeyUseItem.cpp` 66).
    (Flag::ShowError, EdenText::HotkeysShowError),
];

/// The instance drop list's rows (any, outpost, explorable).
pub const INSTANCES: [EdenText; 3] = [
    EdenText::HotkeysAnyInstance,
    EdenText::HotkeysOutpost,
    EdenText::HotkeysExplorable,
];

/// The editor's text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The kind's value: the message, the item model id or the dialog id.
    Value,
    /// The map ids.
    Maps,
    /// The excluded map ids (`map_ids_exclude`).
    MapsExclude,
    /// The character names (`player_names`).
    PlayerNames,
    /// The NPC range gate's distance.
    RangeDistance,
    /// The NPC range gate's NPC id.
    RangeNpc,
    /// The label (`TBHotkey.cpp` 552).
    Label,
    /// The kind's own name (Dialog Name,
    /// Move's Name, Target's Hotkey label, Item Name).
    Name,
    /// Number field `0..PARTS` (`FlagHero`: hero, degree,
    /// distance; `EquipItem`: bag, slot; `Move`: x, y, range, from).
    Part(usize),
}

/// The selected hotkey's kind as the editor shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorKind {
    /// A chat line: its channel's row in the channel list.
    Chat {
        /// The row.
        channel: usize,
    },
    /// An item model id; or (`by_slot`) a bag slot
    /// ([`EQUIP_PARTS`]).
    Item {
        /// "Use By" Slot.
        by_slot: bool,
    },
    /// An action's row ([`ACTION_ROWS`]).
    Action {
        /// The row.
        row: usize,
    },
    /// A dialog id.
    Dialog,
    /// Nothing to edit.
    Tick,
    /// A target query: its type row ([`TARGET_TYPES`]).
    Target {
        /// The row.
        target: usize,
    },
    /// A skill id; its preset row
    /// ([`BUFF_PRESETS`]).
    DropUseBuff {
        /// The row.
        preset: usize,
    },
    /// Hero, degree, distance ([`FLAG_PARTS`]).
    FlagHero,
    /// Bag, slot ([`EQUIP_PARTS`]);
    /// or (`by_item`) the chosen item and its Edit
    /// button.
    EquipItem {
        /// "Equip By" Item.
        by_item: bool,
    },
    /// An action id.
    UiKey,
    /// [`MOVE_PARTS`] and the type.
    Move {
        /// `MoveType::Target`.
        to_target: bool,
    },
    /// A behaviour row ([`PET_BEHAVIORS`]).
    CommandPet {
        /// The row.
        behavior: usize,
    },
    /// A `Toggle`: its target's row ([`TOGGLE_TARGETS`]).
    Toggle {
        /// The row.
        target: usize,
    },
    /// A `HotkeyGroup`: nothing of its own to edit (its members are its
    /// section's rows).
    Group,
}

/// The selected hotkey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorView {
    /// What it does.
    pub kind: EditorKind,
    /// Its keys, as names.
    pub keys: Vec<Piece>,
    /// The key capture is on.
    pub capturing: bool,
    /// [`FLAGS`]' states.
    pub flags: [bool; FLAGS.len()],
    /// The instance row.
    pub instance: usize,
    /// Professions 1..=10.
    pub professions: [bool; 10],
    /// The value, maps and excluded maps texts, set when the selection
    /// changes; index 7 the kind's name.
    pub texts: [String; 8],
    /// The number fields' texts ([`Field::Part`]).
    pub parts: [String; PARTS],
    /// The chosen item's name (empty: none, "No
    /// item chosen").
    pub equip_name: Vec<Piece>,
    /// The "Hotkey Group" combo's groups after "(No Group)", every group
    /// but this one in list order (`None`: unnamed).
    pub groups: Vec<Option<String>>,
    /// The combo's row: 0 "(No Group)", else `groups[row - 1]`.
    pub group: usize,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HotkeysView {
    /// One title per hotkey.
    pub rows: Vec<Vec<Piece>>,
    /// The selected row and its editor.
    pub selected: Option<(usize, EditorView)>,
    /// The channel list's rows (`! @ # $ % " /` as typed).
    pub channels: Vec<String>,
    /// The profession boxes' labels (client string ids, 1..=10).
    pub professions: [u32; 10],
    /// `show_active_in_header`, `show_run_in_header`
    /// (`HotkeysWindow.cpp` 484 / 485): each row carries its Active box and
    /// Run button, and the editor drops its own.
    pub header: [bool; 2],
    /// Each row's `active` (drawn with `header[0]`).
    pub active: Vec<bool>,
    /// Each row's `ongoing`: its Run button reads "Stop" (`TBHotkey.cpp`
    /// 398 / 728).
    pub ongoing: Vec<bool>,
    /// Each row's depth (members are indented under their group) and,
    /// for a group, whether its section is open (its fold mark).
    pub nest: Vec<(u8, Option<bool>)>,
    /// The picker's rows: each carried bag's
    /// name and its equippable items (item id, name), bags with none left
    /// out (`available_items`).
    pub equip_items: Vec<(EdenText, Vec<(u32, StringKey)>)>,
    /// The maps the two map pickers list.
    pub maps: MapCatalog,
}

/// What a press asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeysAction {
    /// The close box.
    Closed,
    /// A "Create Hotkey" popup entry.
    Add(AddKind),
    /// A row.
    Select(usize),
    /// Delete the selected.
    Delete,
    /// The capture toggle (Set keys / Save keys).
    Capture,
    /// Clear keys.
    ClearKeys,
    /// A switch.
    Flag(Flag, bool),
    /// A channel row.
    Channel(usize),
    /// A text field changed.
    Text(Field, String),
    /// An instance row.
    Instance(usize),
    /// Profession `1..=10` on or off.
    Profession(u8, bool),
    /// A target type row.
    TargetType(usize),
    /// A `Toggle`'s target row ([`TOGGLE_TARGETS`]).
    ToggleTarget(usize),
    /// `TBHotkey::Duplicate` on the selected.
    Duplicate,
    /// `MoveUp` on the selected.
    MoveUp,
    /// `MoveDown` on the selected.
    MoveDown,
    /// `Move`'s type (`true`: Target).
    MoveType(bool),
    /// Use Item's "Use By" (`true`: Slot);
    /// Equip Item's "Equip By" too.
    UseBy(bool),
    /// The picker's item (its item id).
    EquipPick(u32),
    /// The "Actions" row ([`ACTION_ROWS`]).
    ActionRow(usize),
    /// `CommandPet`'s behaviour row.
    PetBehavior(usize),
    /// Drop/Use Buff's "Skill" row
    /// ([`BUFF_PRESETS`]).
    BuffPreset(usize),
    /// Run (`TBHotkey::Toggle`, `TBHotkey.cpp`
    /// 351 / 728) on the selected.
    Run,
    /// A row's header Run button.
    RunRow(usize),
    /// A row's header Active box.
    ActiveRow(usize, bool),
    /// A group row's fold mark: its section opens or closes.
    Fold(usize),
    /// The "Hotkey Group" combo's row ([`EditorView::group`]).
    Group(usize),
    /// "New Group": a new group holding the selected.
    NewGroup,
}
