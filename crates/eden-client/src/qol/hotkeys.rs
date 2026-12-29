//! GWToolbox's configurable hotkeys
//! (`Windows/HotkeysWindow.cpp`, `Windows/Hotkeys/TBHotkey.cpp` and the
//! kinds in `Windows/Hotkeys/*`), over Eden's key codes (the client's own
//! key numbers, `keybinds::KeySlot`'s, in place of Windows virtual keys).
//!
//! | here | GWToolbox `origin/dev` |
//! |---|---|
//! | [`Hotkey`]'s fields | `TBHotkey.h` (label, `active`, `key_combo`, `strict_key_combo`, `trigger_on_key_up`, `block_gw`, `block_other_hotkeys_on_trigger`, `trigger_on_*`, `map_ids`, `prof_ids`, `instance_type`) |
//! | [`Hotkey::is_valid`] | `TBHotkey::IsValid` (`TBHotkey.cpp` 232–240; `map_ids_exclude`, `16dfb39df`) |
//! | [`Matcher::key`] | `HotkeysWindow::WndProc` 566–664: a combo matches when the key is in it and every key of it is held (strict: exactly the held keys); only the most specific matches fire; `block_gw` swallows the key-down; `block_other_hotkeys_on_trigger` stops the rest; a key-up clears the `pressed` latch |
//! | [`Matcher::map_entered`] | `OnMapChanged` 194–231 (explorable / outpost triggers) |
//! | [`Matcher::focus_changed`] | `OnWindowActivated` 234–257 |
//! | [`Kind::SendChat`] | `HotkeySendChat::Execute` (`SendChat(channel, message)`) |
//! | [`Kind::UseItem`] | `HotkeyUseItem::Execute`, by model (`UseItemByModelId(id, 1, 4)`); or by bag slot (ini `UseBy` 1, `Bag`, `Slot`) |
//! | [`Kind::Action`] | `HotkeyAction::Execute` (ini `ActionID`): `/chest`, `DropGold(1)` in an explorable area, `/title`, `/enter` |
//! | [`Kind::Dialog`] | `HotkeyDialog::Execute` (`SendChat('/', "dialog 0x%X")`, `"dialog take"` for 0) |
//! | [`Kind::ToggleTick`] | `HotkeyToggle` target `Tick` (`Tick(!GetIsPlayerTicked)`) |
//! | [`Kind::Target`] | `HotkeyTarget::Execute` (`HotkeyTarget.cpp` 72–108): `SendChat('/', "target npc\|gadget\|item <id>")`, types `NPC` / `Signpost` / `Item` |
//! | [`Kind::DropUseBuff`] | `HotkeyDropUseBuff::Execute` (`HotkeyDropUseBuff.cpp` 100–121): drop the player's buff of the skill, else cast its bar slot when recharged |
//! | [`Kind::FlagHero`] | `HotkeyFlagHero` (ini `degree`, `distance`, `hero` 0..=11; `crate::qol::flag_hotkey`) |
//! | [`Kind::EquipItem`] | `HotkeyEquipItem` by slot (ini `EquipBy` 1, `Bag`, `Slot`; `crate::qol::equip_hotkey`); by item (`EquipBy` 0, `ModelId`, `ModStructSize`, `ModStruct`; the name as `EncodedNameHash`, OURS) |
//! | [`Kind::UiKey`] | `HotkeyGWKey::Execute` (ini `ActionID`): the action's press on the game view, as its bound key |
//! | [`Kind::Move`] | `HotkeyMove::Execute` (ini `type`, `x`, `y`, `distance`, `distance_from_location`; [`move_point`]) |
//! | [`Kind::CommandPet`] | `HotkeyCommandPet::Execute` (ini `behavior`; `crate::qol::pet_hotkey`) |
//! | [`Kind::Toggle`] | `HotkeyToggle` `Clicker` / `CoinDrop` (ini `ToggleID`; `crate::qol::toggle_hotkey`, each behind its own Eden switch, off) |
//! | [`Kind::Group`] | `HotkeyGroup`: a named group in the same list; its members follow it one level deeper ([`Hotkey::depth`]); `Execute` does nothing, its `Toggle` is [`group_toggle`] |
//! | [`move_up`] / [`move_down`] | `TBHotkey::MoveUp` / `MoveDown`: a hotkey and its members swap with the sibling before / after |
//! | [`set_group`] | `TBHotkey::SetGroup` (the "Hotkey Group" combo): never into itself or its own members |
//! | [`check_order`] | `AddHotkeyIfValid`: the matchers check a group's members before the group |
//!
//! **Groups in the file**: a group is its own entry (`type=HotkeyGroup`,
//! its name in `label`); a member names its group's label in `group`, and
//! each entry keeps its place among its siblings in `sort_order`, as
//! GWToolbox's `TBHotkey::Save`. [`decode`] also reads GWToolbox's own
//! sections (`[hotkey-0003:SendChat]`, `true` / `false` switches, the keys
//! as Windows virtual keys through [`vk_key`], a key Eden has no code for
//! dropped with a note). An unnamed group's members load at the top level,
//! as in GWToolbox.
//!
//! **Automatic sends**: a hotkey fired by a map change or a
//! focus change rather than the player's key press sends on its own; each
//! such trigger is the hotkey's own switch (off, as GWToolbox's), and Eden
//! adds one master switch over all of them (`EdenPref::HotkeyAutoTriggers`,
//! off, OURS): with it off, [`Matcher::map_entered`] and
//! [`Matcher::focus_changed`] fire nothing.
//!
//! Not built: GWToolbox's other kinds (`Toggle` Pcons) (the kinds' names are
//! built, [`Hotkey::name`]), the player-name and NPC-range conditions, the
//! storage fallback in an outpost.
//!
//! The file ([`encode`], [`decode`]): `[hotkey]` sections of `key=value`
//! lines, Eden's local data (never the account's key record). At most [`MAX_HOTKEYS`] hotkeys,
//! [`MAX_KEYS`] keys a combo, [`MAX_TEXT`] characters a text, [`MAX_MAPS`] maps; anything past
//! a bound, a malformed line or an unknown key is skipped and noted.
//!
//! Source: behaviour transcribed from GWToolbox++ (`origin/dev`, MIT).
//! Key actions are the client's `keybinds`.

#[cfg(test)]
mod tests;

/// The most hotkeys the file holds (Eden's bound).
pub const MAX_HOTKEYS: usize = 256;
/// The most keys a combo holds (Eden's bound).
pub const MAX_KEYS: usize = 8;
/// The most characters a label or message holds (GWToolbox's `msg[139]`,
/// `label[128]`: Eden takes 128).
pub const MAX_TEXT: usize = 128;
/// The most map ids a hotkey's condition lists (Eden's bound).
pub const MAX_MAPS: usize = 64;
/// The professions a condition can name (`prof_ids[11]`: 0 = none).
pub const PROFESSIONS: usize = 11;

/// `instance_type` (`-1` any).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Instance {
    /// Any (`-1`).
    #[default]
    Any,
    /// An outpost (`InstanceType::Outpost`, 0).
    Outpost,
    /// An explorable area (`InstanceType::Explorable`, 1).
    Explorable,
}

impl Instance {
    /// The file's number (GWToolbox's `instance_type`).
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Any => -1,
            Self::Outpost => 0,
            Self::Explorable => 1,
        }
    }

    /// The kind for a file number; anything else is any.
    #[must_use]
    pub const fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Outpost,
            1 => Self::Explorable,
            _ => Self::Any,
        }
    }
}

/// What a hotkey does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `SendChat`: `channel` (one of `! @ # $ % " /`) and the message.
    SendChat {
        /// The channel character.
        channel: char,
        /// The message.
        message: String,
    },
    /// `UseItem`: the first carried item of this model;
    /// or (`use_by = SLOT`) the item in this bag slot, whatever it is.
    UseItem {
        /// The item model id (`item_id`).
        model_id: u32,
        /// `use_by == SLOT` (ini `UseBy` 1; default `ITEM`).
        by_slot: bool,
        /// `bag_idx`: 1 Backpack … 5 Equipment Pack.
        bag: u8,
        /// `slot_idx`: 1..=25.
        slot: u8,
    },
    /// `Action` ("Execute..."): one of [`ACTIONS`] by
    /// its `HotkeyAction::Action` number (ini `ActionID`).
    Action {
        /// [`ACTION_CHEST`], [`ACTION_DROP_GOLD`], [`ACTION_TITLE`] or
        /// [`ACTION_ENTER`].
        action: u8,
    },
    /// `Dialog`: `/dialog 0x<id>`, or `/dialog take` for 0.
    Dialog {
        /// The dialog id.
        id: u32,
    },
    /// `Toggle` with target `Tick`: the party ready flag flipped.
    ToggleTick,
    /// `Target`: `/target` of [`TARGET_WORDS`]`[target]` and the id
    /// (a model id, `nearest`, or a name; `HotkeyTarget::id`, default
    /// `nearest`).
    Target {
        /// `HotkeyTargetType`: 0 NPC, 1 Signpost, 2 Item.
        target: u8,
        /// The identifier.
        id: String,
    },
    /// `DropUseBuff`: the skill.
    DropUseBuff {
        /// The skill id.
        skill: u32,
    },
    /// `FlagHero` (`crate::qol::flag_hotkey`).
    FlagHero {
        /// 0 all, 1..=11 a hero.
        hero: u32,
        /// Degrees off the reference.
        degree: Real,
        /// The distance from the player.
        distance: Real,
    },
    /// `EquipItem` by bag slot (`crate::qol::equip_hotkey`);
    /// or (`equip_by = ITEM`) the item `item`
    /// matches.
    EquipItem {
        /// `equip_by == ITEM` (ini `EquipBy` 0; default `SLOT`).
        by_item: bool,
        /// `Bag` 1 Backpack … 5 Equipment Pack.
        bag: u8,
        /// 1..=25.
        slot: u8,
        /// `item_attributes`.
        item: crate::qol::equip_hotkey::EquipMatch,
    },
    /// `GWKey` (`HotkeyGWKey.cpp` 92–102): `Keypress(action)`,
    /// a client key action (`keybinds::KeyAction` id, GWCA `ControlAction`).
    UiKey {
        /// The action id (ini `ActionID`).
        action: u16,
    },
    /// `Move` (`HotkeyMove.cpp` 81–116, [`move_point`]).
    Move {
        /// `MoveType::Target` (else `Location`).
        to_target: bool,
        /// The location.
        x: Real,
        /// …
        y: Real,
        /// `range`: no move when farther (0: any distance; ini `distance`,
        /// default `Range::Compass` 5000).
        range: Real,
        /// `distance_from_location`: stop this short of it.
        from: Real,
    },
    /// `CommandPet` (`crate::qol::pet_hotkey`).
    CommandPet {
        /// `behavior`: Fight 0, Guard 1, Avoid Combat 2.
        behavior: u32,
    },
    /// `Toggle` with target `Clicker` or `CoinDrop`
    /// (`crate::qol::toggle_hotkey`).
    Toggle(crate::qol::toggle_hotkey::Target),
    /// `HotkeyGroup`: the hotkeys after it one level deeper are its
    /// members; its name is the hotkey's `label`.
    Group,
}

/// `HotkeyMove::Execute`'s destination: `to` (the location, or the
/// target's position) from the player at `me`; `None` when `range` is
/// non-zero and `to` is farther; with `from > 0` the point `from` short of
/// `to` along the line from the player (`location − unit · from`).
#[must_use]
pub fn move_point(me: [f32; 2], to: [f32; 2], range: f32, from: f32) -> Option<[f32; 2]> {
    let (dx, dy) = (to[0] - me[0], to[1] - me[1]);
    let dist = dx.hypot(dy);
    if range != 0.0 && dist > range {
        return None;
    }
    if from > 0.0 && dist > 0.0 {
        return Some([to[0] - dx / dist * from, to[1] - dy / dist * from]);
    }
    Some(to)
}

/// `Range::Compass`: `HotkeyMove`'s ini default range.
pub const MOVE_DEFAULT_RANGE: f32 = 5000.0;

/// An `f32` setting compared by its bits (so [`Kind`] stays `Eq`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Real(pub f32);

impl PartialEq for Real {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Real {}

/// `HotkeyTarget::Execute`'s `/target` words, by type.
pub const TARGET_WORDS: [&str; 3] = ["npc", "gadget", "item"];

/// `HotkeyTarget::type_labels` (`HotkeyTarget.h` 9), its `Description`'s.
pub const TARGET_LABELS: [&str; 3] = ["NPC", "Signpost", "Item"];

/// [`TARGET_LABELS`] in the UI's language (the editor's own words).
pub const TARGET_LABEL_TEXTS: [crate::eden_text::EdenText; 3] = [
    crate::eden_text::EdenText::HotkeysTargetNpc,
    crate::eden_text::EdenText::HotkeysTargetSignpost,
    crate::eden_text::EdenText::HotkeysTargetItem,
];

/// Eden's chat line `text` in `language`, `%1`, `%2`, … = `args` (the
/// hotkeys' messages).
#[must_use]
pub fn message(
    text: crate::eden_text::EdenText,
    args: &[&str],
    language: crate::ui_strings::Language,
) -> String {
    let mut line = crate::eden_text::template(text, language).to_owned();
    for (i, a) in args.iter().enumerate() {
        line = line.replace(&format!("%{}", i.saturating_add(1)), a);
    }
    line
}

/// `HotkeyAction::OpenXunlaiChest` (the default).
pub const ACTION_CHEST: u8 = 0;
/// `HotkeyAction::DropGoldCoin`.
pub const ACTION_DROP_GOLD: u8 = 2;
/// `HotkeyAction::ReapplyTitle`.
pub const ACTION_TITLE: u8 = 3;
/// `HotkeyAction::EnterChallenge`.
pub const ACTION_ENTER: u8 = 4;
/// `HotkeyAction::DrawSettings`' combo rows, in its order.
pub const ACTIONS: [u8; 4] = [ACTION_CHEST, ACTION_DROP_GOLD, ACTION_TITLE, ACTION_ENTER];

impl Kind {
    /// The line `Execute` flashes when "Display
    /// message when triggered" is on, in `language` (**OURS**: GWToolbox's
    /// are English literals, `e5189c58c`): `HotkeyDialog.cpp` 59-60 `"Sent dialog %s (%d)"`,
    /// `HotkeyTarget.cpp` 101-105 `"Triggered %s"` over `Description` 45-50,
    /// `HotkeyMove.cpp` 106-114 `"Moving to (%.0f, %.0f)"` (the hotkey's
    /// own `x, y`, also for a move to the target, as GWToolbox);
    /// with the kind's `name` (113 `"Moving to
    /// %s"`, Target's `"Target %s"`). `None` for the other kinds (Send Chat
    /// and Toggle print their own).
    #[must_use]
    pub fn trigger_message(
        &self,
        name: &str,
        language: crate::ui_strings::Language,
    ) -> Option<String> {
        use crate::eden_text::EdenText as T;
        let say = |text: T, args: &[&str]| message(text, args, language);
        match self {
            Self::Dialog { id } => Some(say(T::HotkeysMsgSentDialog, &[name, &id.to_string()])),
            Self::Target { .. } if !name.is_empty() => {
                Some(say(T::HotkeysMsgTriggeredTarget, &[name]))
            }
            Self::Target { target, id } => {
                let label = TARGET_LABEL_TEXTS
                    .get(usize::from(*target))
                    .copied()
                    .unwrap_or(T::HotkeysTargetNpc);
                let label = crate::eden_text::template(label, language);
                Some(say(
                    T::HotkeysMsgTriggeredTarget,
                    &[&format!("{label} {id}")],
                ))
            }
            Self::Move { .. } if !name.is_empty() => Some(say(T::HotkeysMsgMovingTo, &[name])),
            Self::Move { x, y, .. } => Some(say(
                T::HotkeysMsgMovingTo,
                &[&format!("({:.0}, {:.0})", x.0, y.0)],
            )),
            _ => None,
        }
    }

    /// Whether the kind has GWToolbox's own
    /// name field (Dialog Name, Move's Name, Target's Hotkey label, Use
    /// Item's Item Name).
    #[must_use]
    pub const fn takes_name(&self) -> bool {
        matches!(
            self,
            Self::Dialog { .. } | Self::Target { .. } | Self::Move { .. } | Self::UseItem { .. }
        )
    }
}
/// `HotkeyTarget::id`'s default.
pub const TARGET_DEFAULT_ID: &str = "nearest";

/// `HotkeySendChat`'s channels (its drop list).
pub const CHANNELS: [char; 7] = ['/', '!', '@', '#', '$', '%', '"'];

impl Kind {
    /// The file's section type (GWToolbox's `IniSection`).
    #[must_use]
    pub const fn section(&self) -> &'static str {
        match self {
            Self::SendChat { .. } => "SendChat",
            Self::UseItem { .. } => "UseItem",
            Self::Action { .. } => "Action",
            Self::Dialog { .. } => "Dialog",
            Self::ToggleTick | Self::Toggle(_) => "Toggle",
            Self::Target { .. } => "Target",
            Self::DropUseBuff { .. } => "DropUseBuff",
            Self::FlagHero { .. } => "FlagHero",
            Self::EquipItem { .. } => "EquipItem",
            Self::UiKey { .. } => "GWKey",
            Self::Move { .. } => "Move",
            Self::CommandPet { .. } => "CommandPet",
            Self::Group => "HotkeyGroup",
        }
    }

    /// What firing it does ([`Fire`]).
    #[must_use]
    pub fn fire(&self) -> Fire {
        match self {
            Self::SendChat { channel, message } => {
                Fire::Line(format!("{channel}{message}").encode_utf16().collect())
            }
            Self::UseItem {
                by_slot: true,
                bag,
                slot,
                ..
            } => Fire::UseSlot {
                bag: *bag,
                slot: *slot,
            },
            Self::UseItem { model_id, .. } => Fire::UseModel(*model_id),
            // `HotkeyAction::Execute`: chat commands, or `DropGold(1)`.
            Self::Action { action } => match *action {
                ACTION_DROP_GOLD => Fire::DropGold,
                ACTION_TITLE => Fire::Line("/title".encode_utf16().collect()),
                ACTION_ENTER => Fire::Line("/enter".encode_utf16().collect()),
                _ => Fire::Line("/chest".encode_utf16().collect()),
            },
            Self::Dialog { id } => {
                let text = if *id == 0 {
                    "/dialog take".to_owned()
                } else {
                    format!("/dialog 0x{id:X}")
                };
                Fire::Line(text.encode_utf16().collect())
            }
            Self::ToggleTick => Fire::Line("/tick".encode_utf16().collect()),
            Self::Target { target, id } => {
                let word = TARGET_WORDS.get(usize::from(*target)).unwrap_or(&"npc");
                Fire::Line(format!("/target {word} {id}").encode_utf16().collect())
            }
            Self::DropUseBuff { skill } => Fire::DropUseBuff(*skill),
            Self::FlagHero {
                hero,
                degree,
                distance,
            } => Fire::FlagHero {
                hero: *hero,
                degree: *degree,
                distance: *distance,
            },
            Self::EquipItem {
                by_item: true,
                item,
                ..
            } => Fire::EquipMatch(item.clone()),
            Self::EquipItem { bag, slot, .. } => Fire::EquipSlot {
                bag: *bag,
                slot: *slot,
            },
            Self::UiKey { action } => Fire::UiKey(*action),
            Self::Move {
                to_target,
                x,
                y,
                range,
                from,
            } => Fire::Move {
                to_target: *to_target,
                at: [*x, *y],
                range: *range,
                from: *from,
            },
            Self::CommandPet { behavior } => Fire::CommandPet(*behavior),
            Self::Toggle(target) => Fire::Toggle(*target),
            Self::Group => Fire::Group,
        }
    }
}

/// What the world does for a fired hotkey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fire {
    /// A typed chat line: through the chat's commands, else sent
    /// (`CtoS 100`), as the player's own line.
    Line(Vec<u16>),
    /// `CtoS 126 UseItem` for the first carried item of this model.
    UseModel(u32),
    /// `CtoS 126 UseItem` for the item in this bag slot.
    UseSlot {
        /// 1..=5.
        bag: u8,
        /// 1..=25.
        slot: u8,
    },
    /// `DropGold(1)` (`CtoS 47`) in an explorable area.
    DropGold,
    /// The player's buff of this skill dropped (`CtoS 41`), else its
    /// bar slot cast when recharged.
    DropUseBuff(u32),
    /// [`crate::qol::flag_hotkey::orders`].
    FlagHero {
        /// 0 all, else the hero.
        hero: u32,
        /// Degrees.
        degree: Real,
        /// Units.
        distance: Real,
    },
    /// [`crate::qol::equip_hotkey`] for this bag slot.
    EquipSlot {
        /// 1..=5.
        bag: u8,
        /// 1..=25.
        slot: u8,
    },
    /// [`crate::qol::equip_hotkey`] for the
    /// first item this matches.
    EquipMatch(crate::qol::equip_hotkey::EquipMatch),
    /// A press of this client key action on the game view.
    UiKey(u16),
    /// A walk ([`move_point`]).
    Move {
        /// To the selection rather than `at`.
        to_target: bool,
        /// The location.
        at: [Real; 2],
        /// See [`Kind::Move`].
        range: Real,
        /// See [`Kind::Move`].
        from: Real,
    },
    /// `SetPetBehavior` on the player's pet.
    CommandPet(u32),
    /// `HotkeyToggle::Toggle` of an automatic target.
    Toggle(crate::qol::toggle_hotkey::Target),
    /// A group's `Execute`: nothing (its key press and Run toggle its
    /// members, [`group_toggle`]).
    Group,
}

/// One hotkey.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's TBHotkey keeps them"
)]
pub struct Hotkey {
    /// `label` (empty: the kind's description).
    pub label: String,
    /// The kind's own `name` (Dialog
    /// `DialogName`, Move `name`, Target `TargetName`, Use Item
    /// `ItemName`; [`Kind::takes_name`]): in its description and messages
    /// when set.
    pub name: String,
    /// `active`.
    pub active: bool,
    /// `key_combo`: Eden key codes, sorted, unique.
    pub combo: Vec<u8>,
    /// `strict_key_combo`: exactly these keys held.
    pub strict: bool,
    /// `trigger_on_key_up`.
    pub key_up: bool,
    /// `block_gw`: the key-down does not reach the game.
    pub block_key: bool,
    /// `block_other_hotkeys_on_trigger`.
    pub block_others: bool,
    /// `trigger_on_explorable` (an automatic send).
    pub on_explorable: bool,
    /// `trigger_on_outpost` (an automatic send).
    pub on_outpost: bool,
    /// `trigger_on_pvp_character`: valid on a `PvP` character too.
    pub on_pvp_character: bool,
    /// `trigger_on_gain_focus` (an automatic send).
    pub on_gain_focus: bool,
    /// `trigger_on_lose_focus` (an automatic send).
    pub on_lose_focus: bool,
    /// `trigger_in_desktop_mode` (on): it triggers out of the client's
    /// gamepad mode ([`Context::controller_mode`] off; [`Self::in_mode`]).
    pub desktop_mode: bool,
    /// `trigger_in_controller_mode` (on): it triggers in the client's
    /// gamepad mode ([`Context::controller_mode`] on).
    pub controller_mode: bool,
    /// `show_message_in_emote_channel`
    /// ("Display message when triggered", `TBHotkey.h` 43: on; off for a
    /// `Target`, `HotkeyTarget.cpp` 16).
    pub show_message: bool,
    /// `show_error_on_failure` ("Display error
    /// message on failure", `TBHotkey.h` 44: on; saved always,
    /// `TBHotkey.cpp` 259): an Equip Item / Use Item failure's line.
    pub show_error: bool,
    /// `map_ids` (empty: any).
    pub maps: Vec<u32>,
    /// `player_names` (`TBHotkey.cpp` 200-203,
    /// 238; empty: any character). Character names, kept only in the
    /// player's local hotkeys file.
    pub player_names: Vec<String>,
    /// `in_range_of_distance` / `in_range_of_npc_id`
    /// (`TBHotkey.cpp` 198-199, 604-608): usable only within this many
    /// units of a living NPC of that id (0 / 0: anywhere).
    pub in_range: (Real, u32),
    /// `map_ids_exclude` (`TBHotkey.cpp` `16dfb39df`): never
    /// valid in these maps.
    pub maps_exclude: Vec<u32>,
    /// `prof_ids` (none set: any).
    pub professions: [bool; PROFESSIONS],
    /// `instance_type`.
    pub instance: Instance,
    /// What it does.
    pub kind: Kind,
    /// How many groups hold it (0: the top level). The list is GWToolbox's
    /// `all_hotkeys` order: a group, then its members one level deeper.
    pub depth: u8,
    /// A group's section is open in the window (GWToolbox's collapsing
    /// header; not in the file, closed when read).
    pub open: bool,
}

impl Hotkey {
    /// A new hotkey of `kind` as GWToolbox creates one (`TBHotkey`'s
    /// defaults: active, no keys, every trigger off).
    #[must_use]
    pub fn new(kind: Kind) -> Self {
        Self {
            label: String::new(),
            name: String::new(),
            active: true,
            combo: Vec::new(),
            strict: false,
            key_up: false,
            block_key: false,
            block_others: false,
            on_explorable: false,
            on_outpost: false,
            on_pvp_character: false,
            on_gain_focus: false,
            on_lose_focus: false,
            maps: Vec::new(),
            player_names: Vec::new(),
            in_range: (Real(0.0), 0),
            maps_exclude: Vec::new(),
            desktop_mode: true,
            controller_mode: true,
            show_message: !matches!(kind, Kind::Target { .. }),
            show_error: true,
            professions: [false; PROFESSIONS],
            instance: Instance::Any,
            kind,
            depth: 0,
            open: false,
        }
    }

    /// Whether it is a group.
    #[must_use]
    pub const fn is_group(&self) -> bool {
        matches!(self.kind, Kind::Group)
    }

    /// `TBHotkey::IsValid` for the playing character in `at`.
    #[must_use]
    pub fn is_valid(&self, at: &Context) -> bool {
        let any_profession = !self.professions.iter().any(|&p| p);
        let profession = usize::from(at.profession);
        self.active
            && (!at.pvp_character || self.on_pvp_character)
            && (self.instance == Instance::Any || Some(self.instance) == at.instance)
            && (any_profession || self.professions.get(profession).copied().unwrap_or(false))
            && (self.maps.is_empty() || self.maps.contains(&at.map))
            && !self.maps_exclude.contains(&at.map)
            && (self.player_names.is_empty()
                || self
                    .player_names
                    .iter()
                    .any(|n| at.player != 0 && crate::args::typed_name_key(n) == at.player))
    }

    /// Its mode switch for the client's mode (`HotkeysWindow.cpp` 222,
    /// 576-577): `trigger_in_controller_mode` in gamepad mode,
    /// `trigger_in_desktop_mode` out of it.
    #[must_use]
    pub const fn in_mode(&self, controller_mode: bool) -> bool {
        if controller_mode {
            self.controller_mode
        } else {
            self.desktop_mode
        }
    }

    /// Sets the combo (sorted, unique, at most [`MAX_KEYS`]).
    pub fn set_combo(&mut self, keys: impl IntoIterator<Item = u8>) {
        let mut combo: Vec<u8> = keys.into_iter().collect();
        combo.sort_unstable();
        combo.dedup();
        combo.truncate(MAX_KEYS);
        self.combo = combo;
    }
}

/// Where the player is (`CheckSetValidHotkeys`' inputs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// The instance kind; `None` while loading.
    pub instance: Option<Instance>,
    /// The primary profession (0 none).
    pub profession: u8,
    /// The map id.
    pub map: u32,
    /// A `PvP` character.
    pub pvp_character: bool,
    /// The playing character's `CharacterName::name_key` (0 unknown:
    /// a hotkey naming characters is not valid).
    pub player: u64,
    /// `GW::UI::IsInControllerMode`: the client is in its gamepad mode.
    pub controller_mode: bool,
}

/// The key state and each hotkey's `pressed` latch.
#[derive(Clone, Debug, Default)]
pub struct Matcher {
    held: Vec<u8>,
    pressed: Vec<bool>,
}

/// What a key event did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyResult {
    /// The hotkeys fired, by index, in [`check_order`].
    pub fired: Vec<usize>,
    /// A fired hotkey blocks the key-down from the game (`block_gw`).
    pub block: bool,
}

impl Matcher {
    /// One key event (`WndProc`'s `WM_KEYDOWN`/`WM_KEYUP`) for the hotkeys
    /// valid in `at`. A repeat is the held key again: nothing new fires.
    pub fn key(&mut self, hotkeys: &[Hotkey], at: &Context, key: u8, down: bool) -> KeyResult {
        self.pressed.resize(hotkeys.len(), false);
        if down && !self.held.contains(&key) && self.held.len() < MAX_KEYS * 4 {
            self.held.push(key);
        }
        let mut matching = Vec::new();
        let mut most = 0;
        for (i, hk) in check_order(hotkeys) {
            // `pressed` was resized to the list above.
            let pressed = self.pressed.get(i).copied().unwrap_or(false);
            if !down
                && pressed
                && let Some(p) = self.pressed.get_mut(i)
            {
                *p = false;
            }
            if !hk.is_valid(at) || (down && pressed) || hk.key_up == down {
                continue;
            }
            if !hk.combo.contains(&key) {
                continue;
            }
            let all_held = hk.combo.iter().all(|k| self.held.contains(k));
            // `check_trigger` (`HotkeysWindow.cpp` 571-579): a strict combo
            // answers before the mode switches are read.
            let ok = if hk.strict {
                all_held && hk.combo.len() == self.held.len()
            } else {
                hk.in_mode(at.controller_mode) && all_held
            };
            if ok {
                most = most.max(hk.combo.len());
                matching.push(i);
            }
        }
        let mut result = KeyResult::default();
        for i in matching {
            let Some(hk) = hotkeys.get(i) else {
                continue;
            };
            if hk.combo.len() != most {
                continue;
            }
            result.fired.push(i);
            if down {
                if let Some(p) = self.pressed.get_mut(i) {
                    *p = true;
                }
                result.block |= hk.block_key;
            }
            if hk.block_others {
                break;
            }
        }
        if !down {
            self.held.retain(|&k| k != key);
        }
        result
    }

    /// The window lost the focus or the keys were taken: nothing is held
    /// (`WM_ACTIVATE`'s `wndproc_keys_held.reset`).
    pub fn release_all(&mut self) {
        self.held.clear();
        self.pressed.iter_mut().for_each(|p| *p = false);
    }

    /// `OnMapChanged`: the valid hotkeys whose explorable / outpost trigger
    /// matches the instance entered, when `automatic` (the master switch).
    /// A member takes the trigger of any group holding it
    /// (`inherited_trigger`); its own mode switch must allow the client's
    /// mode (`HotkeysWindow.cpp` 222).
    #[must_use]
    pub fn map_entered(hotkeys: &[Hotkey], at: &Context, automatic: bool) -> Vec<usize> {
        if !automatic {
            return Vec::new();
        }
        let trigger = |hk: &Hotkey| match at.instance {
            Some(Instance::Explorable) => hk.on_explorable,
            Some(Instance::Outpost) => hk.on_outpost,
            _ => false,
        };
        check_order(hotkeys)
            .filter(|(_, hk)| hk.is_valid(at) && hk.in_mode(at.controller_mode))
            .filter(|&(i, hk)| {
                trigger(hk)
                    || ancestors(hotkeys, i)
                        .filter_map(|g| hotkeys.get(g))
                        .any(trigger)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// `OnWindowActivated`: the valid hotkeys whose gain / lose focus
    /// trigger matches, when `automatic`.
    #[must_use]
    pub fn focus_changed(
        hotkeys: &[Hotkey],
        at: &Context,
        gained: bool,
        automatic: bool,
    ) -> Vec<usize> {
        if !automatic || at.instance.is_none() {
            return Vec::new();
        }
        check_order(hotkeys)
            .filter(|(_, hk)| hk.is_valid(at))
            .filter(|(_, hk)| {
                if gained {
                    hk.on_gain_focus
                } else {
                    hk.on_lose_focus
                }
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// The file's first line.
pub const HEADER: &str = "# Eden hotkeys (GWToolbox's HotkeysWindow), one [hotkey] per entry";

fn flag(b: bool) -> &'static str {
    if b { "1" } else { "0" }
}

/// `TBHotkey::Duplicate` (`TBHotkey.cpp` 867–891): a copy of hotkey
/// `i` placed after it, labelled `"<base> (Copy)"`, `base` the label with a
/// `" (Copy "` suffix cut (**OURS**: the kind's section name when the label
/// is empty, GWToolbox's `Description`). The copy's index; `None` past the
/// list, at [`MAX_HOTKEYS`] or for a group (groups do not duplicate).
pub fn duplicate(list: &mut Vec<Hotkey>, i: usize) -> Option<usize> {
    if list.len() >= MAX_HOTKEYS {
        return None;
    }
    let mut copy = list.get(i).filter(|hk| !hk.is_group())?.clone();
    let base = if copy.label.is_empty() {
        copy.kind.section().to_owned()
    } else {
        copy.label
            .find(" (Copy ")
            .map_or(copy.label.clone(), |at| copy.label[..at].to_owned())
    };
    copy.label = one_line(&format!("{base} (Copy)"));
    let at = i.checked_add(1)?;
    list.insert(at, copy);
    Some(at)
}

/// The index after hotkey `i` and its members (`i + 1` for a hotkey that
/// is not a group).
#[must_use]
pub fn subtree_end(list: &[Hotkey], i: usize) -> usize {
    let Some(depth) = list.get(i).map(|hk| hk.depth) else {
        return list.len();
    };
    list.iter()
        .enumerate()
        .skip(i.saturating_add(1))
        .find(|(_, hk)| hk.depth <= depth)
        .map_or(list.len(), |(j, _)| j)
}

/// The hotkeys in the order GWToolbox checks them (`AddHotkeyIfValid`): a
/// group's members (theirs first) before the group itself.
pub fn check_order(list: &[Hotkey]) -> impl Iterator<Item = (usize, &Hotkey)> {
    let mut open: Vec<(usize, u8)> = Vec::new();
    let mut order = Vec::with_capacity(list.len());
    for (i, hk) in list.iter().enumerate() {
        while let Some(&(g, d)) = open.last() {
            if d < hk.depth {
                break;
            }
            order.push(g);
            open.pop();
        }
        if hk.is_group() {
            open.push((i, hk.depth));
        } else {
            order.push(i);
        }
    }
    order.extend(open.iter().rev().map(|&(g, _)| g));
    order
        .into_iter()
        .filter_map(move |i| list.get(i).map(|hk| (i, hk)))
}

/// The group holding hotkey `i` (`TBHotkey::group`), `None` at the top level.
#[must_use]
pub fn parent(list: &[Hotkey], i: usize) -> Option<usize> {
    let depth = list.get(i)?.depth.checked_sub(1)?;
    list.get(..i)?.iter().rposition(|hk| hk.depth == depth)
}

/// The groups holding hotkey `i`, the nearest first.
pub fn ancestors(list: &[Hotkey], i: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(parent(list, i), move |&g| parent(list, g))
}

/// Group `g`'s own members (`HotkeyGroup::hotkeys`), in order.
#[must_use]
pub fn members(list: &[Hotkey], g: usize) -> Vec<usize> {
    let Some(depth) = list
        .get(g)
        .filter(|hk| hk.is_group())
        .map(|hk| hk.depth.saturating_add(1))
    else {
        return Vec::new();
    };
    (g.saturating_add(1)..subtree_end(list, g))
        .filter(|&j| list.get(j).is_some_and(|hk| hk.depth == depth))
        .collect()
}

/// The sibling before hotkey `i` in its group (or the top level).
fn sibling_before(list: &[Hotkey], i: usize) -> Option<usize> {
    let depth = list.get(i)?.depth;
    let j = list.get(..i)?.iter().rposition(|hk| hk.depth <= depth)?;
    (list.get(j)?.depth == depth).then_some(j)
}

/// `TBHotkey::MoveUp` (`TBHotkey.cpp` 778–786): it and its members swap with
/// the sibling above (and its members); its new index, `None` at the top of
/// its group.
pub fn move_up(list: &mut [Hotkey], i: usize) -> Option<usize> {
    let above = sibling_before(list, i)?;
    let end = subtree_end(list, i);
    list.get_mut(above..end)?
        .rotate_left(i.saturating_sub(above));
    Some(above)
}

/// `TBHotkey::MoveDown` (788–798): it and its members swap with the
/// sibling below (and its members); its new index, `None` at the bottom of
/// its group.
pub fn move_down(list: &mut [Hotkey], i: usize) -> Option<usize> {
    let depth = list.get(i)?.depth;
    let next = subtree_end(list, i);
    if list.get(next)?.depth != depth {
        return None;
    }
    let end = subtree_end(list, next);
    list.get_mut(i..end)?.rotate_left(next.saturating_sub(i));
    Some(i.saturating_add(end.saturating_sub(next)))
}

/// Deletes hotkey `i`; a deleted group's members move up to the group
/// holding it, in its place (`HotkeyGroup`'s destructor).
pub fn remove(list: &mut Vec<Hotkey>, i: usize) -> Option<Hotkey> {
    let end = subtree_end(list, i);
    let removed = (i < list.len()).then(|| list.remove(i))?;
    for hk in list.get_mut(i..end.saturating_sub(1)).into_iter().flatten() {
        hk.depth = hk.depth.saturating_sub(1);
    }
    Some(removed)
}

/// `TBHotkey::SetGroup`: hotkey `i` (with its members) moved into group
/// `group` as its last member, or to the end of the top level (`None`).
/// Its new index; `None` when nothing changes: already there, not a group,
/// or a group into itself or one of its own members.
pub fn set_group(list: &mut Vec<Hotkey>, i: usize, group: Option<usize>) -> Option<usize> {
    let end = subtree_end(list, i);
    if i >= list.len() || parent(list, i) == group {
        return None;
    }
    if let Some(g) = group
        && ((i..end).contains(&g) || !list.get(g)?.is_group())
    {
        return None;
    }
    let new_depth = match group {
        Some(g) => list.get(g)?.depth.saturating_add(1),
        None => 0,
    };
    let mut block: Vec<Hotkey> = list.drain(i..end).collect();
    let old_depth = block.first()?.depth;
    for hk in &mut block {
        hk.depth = hk.depth.saturating_sub(old_depth).saturating_add(new_depth);
    }
    let at = match group {
        Some(g) if g > i => subtree_end(list, g.saturating_sub(end.saturating_sub(i))),
        Some(g) => subtree_end(list, g),
        None => list.len(),
    };
    list.splice(at..at, block);
    Some(at)
}

/// GWToolbox's "New Group" name (`"Group %d"`, the count of the groups
/// other than hotkey `i`).
#[must_use]
pub fn new_group_label(list: &[Hotkey], i: usize) -> String {
    let n = list
        .iter()
        .enumerate()
        .filter(|&(j, hk)| j != i && hk.is_group())
        .count();
    format!("Group {n}")
}

/// `HotkeyGroup::Toggle`'s members to toggle: with the group `ongoing`,
/// its members that are ongoing (it then stops); else its active members
/// (it is then ongoing when any of them is). Only its own members: a
/// member group toggles its own.
#[must_use]
pub fn group_toggle(
    list: &[Hotkey],
    g: usize,
    ongoing: bool,
    member_ongoing: impl Fn(usize) -> bool,
) -> Vec<usize> {
    members(list, g)
        .into_iter()
        .filter(|&m| {
            if ongoing {
                member_ongoing(m)
            } else {
                list.get(m).is_some_and(|hk| hk.active)
            }
        })
        .collect()
}

/// A hotkey's kind-specific lines (`TBHotkey::Save`'s per-type part).
fn encode_kind(out: &mut String, kind: &Kind) {
    use std::fmt::Write as _;
    match kind {
        Kind::SendChat { channel, message } => {
            let _ = writeln!(out, "channel={channel}");
            let _ = writeln!(out, "msg={}", one_line(message));
        }
        // `HotkeyUseItem::Save`'s keys.
        Kind::UseItem {
            model_id,
            by_slot,
            bag,
            slot,
        } => {
            let _ = writeln!(out, "UseBy={}", u8::from(*by_slot));
            let _ = writeln!(out, "ItemID={model_id}");
            let _ = writeln!(out, "Bag={bag}");
            let _ = writeln!(out, "Slot={slot}");
        }
        Kind::Action { action } => {
            let _ = writeln!(out, "ActionID={action}");
        }
        Kind::Dialog { id } => {
            let _ = writeln!(out, "DialogID={id}");
        }
        Kind::ToggleTick => {
            let _ = writeln!(out, "ToggleID=Tick");
        }
        Kind::Target { target, id } => {
            let _ = writeln!(out, "TargetType={target}");
            let _ = writeln!(out, "TargetID={}", one_line(id));
        }
        Kind::DropUseBuff { skill } => {
            let _ = writeln!(out, "SkillID={skill}");
        }
        Kind::FlagHero {
            hero,
            degree,
            distance,
        } => {
            let _ = writeln!(out, "degree={}", degree.0);
            let _ = writeln!(out, "distance={}", distance.0);
            let _ = writeln!(out, "hero={hero}");
        }
        // `HotkeyEquipItem::Save`: `EquipBy` (0 `ITEM`, 1 `SLOT`), `Bag`,
        // `Slot`, by item the attributes (the name as its hash,
        // `EncodedNameHash`, OURS, in place of `EncodedName` / `EncodedDesc`).
        Kind::EquipItem {
            by_item,
            bag,
            slot,
            item,
        } => {
            let _ = writeln!(out, "EquipBy={}", u8::from(!*by_item));
            let _ = writeln!(out, "Bag={bag}");
            let _ = writeln!(out, "Slot={slot}");
            if *by_item {
                let _ = writeln!(out, "ModelId={}", item.model_id);
                let _ = writeln!(out, "EncodedNameHash={:016x}", item.name_hash);
                let _ = writeln!(out, "ModStructSize={}", item.mods.len());
                let words: Vec<String> = item.mods.iter().map(|m| format!("{m:08x}")).collect();
                let _ = writeln!(out, "ModStruct={}", words.join(" "));
            }
        }
        Kind::UiKey { action } => {
            let _ = writeln!(out, "ActionID={action}");
        }
        Kind::Move {
            to_target,
            x,
            y,
            range,
            from,
        } => {
            let _ = writeln!(out, "type={}", u8::from(*to_target));
            let _ = writeln!(out, "x={}", x.0);
            let _ = writeln!(out, "y={}", y.0);
            let _ = writeln!(out, "distance={}", range.0);
            let _ = writeln!(out, "distance_from_location={}", from.0);
        }
        Kind::CommandPet { behavior } => {
            let _ = writeln!(out, "behavior={behavior}");
        }
        // Eden's words, as `Tick`'s.
        Kind::Toggle(target) => {
            let word = match target {
                crate::qol::toggle_hotkey::Target::Clicker => "Clicker",
                crate::qol::toggle_hotkey::Target::CoinDrop => "CoinDrop",
            };
            let _ = writeln!(out, "ToggleID={word}");
        }
        // `HotkeyGroup` saves only `TBHotkey`'s keys.
        Kind::Group => {}
    }
}

/// Each hotkey's place among its siblings (`sort_order`, as
/// `SortHotkeys` numbers them).
fn sort_orders(hotkeys: &[Hotkey]) -> Vec<usize> {
    let mut next: Vec<usize> = Vec::new();
    hotkeys
        .iter()
        .map(|hk| {
            let depth = usize::from(hk.depth);
            next.resize(depth.saturating_add(1), 0);
            let n = next.get(depth).copied().unwrap_or(0);
            if let Some(slot) = next.get_mut(depth) {
                *slot = n.saturating_add(1);
            }
            n
        })
        .collect()
}

/// The hotkeys as the file holds them.
#[must_use]
pub fn encode(hotkeys: &[Hotkey]) -> String {
    use std::fmt::Write as _;
    let mut out = String::from(HEADER);
    out.push('\n');
    let hotkeys = hotkeys.get(..MAX_HOTKEYS).unwrap_or(hotkeys);
    for ((i, hk), order) in hotkeys.iter().enumerate().zip(sort_orders(hotkeys)) {
        let _ = writeln!(out, "[hotkey]");
        let _ = writeln!(out, "type={}", hk.kind.section());
        encode_kind(&mut out, &hk.kind);
        let _ = writeln!(out, "label={}", one_line(&hk.label));
        // `TBHotkey::Save`: the group's label, and the place among siblings.
        if let Some(g) = parent(hotkeys, i).and_then(|g| hotkeys.get(g)) {
            let _ = writeln!(out, "group={}", one_line(&g.label));
        }
        let _ = writeln!(out, "sort_order={order}");
        if hk.kind.takes_name() && !hk.name.is_empty() {
            let _ = writeln!(out, "name={}", one_line(&hk.name));
        }
        let keys: Vec<String> = hk.combo.iter().map(u8::to_string).collect();
        let _ = writeln!(out, "key_combo={}", keys.join(","));
        for (key, value) in [
            ("active", hk.active),
            ("strict_key_combo", hk.strict),
            ("trigger_on_key_up", hk.key_up),
            ("block_gw", hk.block_key),
            ("block_other_hotkeys_on_trigger", hk.block_others),
            ("trigger_on_explorable", hk.on_explorable),
            ("trigger_on_outpost", hk.on_outpost),
            ("trigger_on_pvp_character", hk.on_pvp_character),
            ("trigger_on_gain_focus", hk.on_gain_focus),
            ("trigger_on_lose_focus", hk.on_lose_focus),
        ] {
            let _ = writeln!(out, "{key}={}", flag(value));
        }
        let maps: Vec<String> = hk.maps.iter().map(u32::to_string).collect();
        let _ = writeln!(out, "map_ids={}", maps.join(","));
        // Always written (`TBHotkey::Save` 257).
        let _ = writeln!(
            out,
            "show_message_in_emote_channel={}",
            flag(hk.show_message)
        );
        // Always written (`TBHotkey::Save` 259).
        let _ = writeln!(out, "show_error_on_failure={}", flag(hk.show_error));
        // Written only when off (both default on).
        for (key, value) in [
            ("trigger_in_desktop_mode", hk.desktop_mode),
            ("trigger_in_controller_mode", hk.controller_mode),
        ] {
            if !value {
                let _ = writeln!(out, "{key}={}", flag(value));
            }
        }
        // Written only with an NPC (`TBHotkey::Save` 304-306).
        if hk.in_range.1 != 0 {
            let _ = writeln!(out, "in_range_of_distance={}", hk.in_range.0.0);
            let _ = writeln!(out, "in_range_of_npc_id={}", hk.in_range.1);
        }
        // Written only when set (`TBHotkey::Save` 275-276).
        if !hk.player_names.is_empty() {
            let _ = writeln!(out, "player_names={}", hk.player_names.join(","));
        }
        // Written only when set, as `TBHotkey::Save`.
        if !hk.maps_exclude.is_empty() {
            let maps: Vec<String> = hk.maps_exclude.iter().map(u32::to_string).collect();
            let _ = writeln!(out, "map_ids_exclude={}", maps.join(","));
        }
        let profs: Vec<String> = (0..PROFESSIONS)
            .filter(|&p| hk.professions.get(p).copied().unwrap_or(false))
            .map(|p| p.to_string())
            .collect();
        let _ = writeln!(out, "prof_ids={}", profs.join(","));
        let _ = writeln!(out, "instance_type={}", hk.instance.code());
    }
    out
}

/// `TBHotkey::IsInRangeOfNPC` (`TBHotkey.cpp`
/// 881-903): with an NPC id and a positive distance, some living NPC of that
/// `player_number` (`npcs`: id and its distance from the player) is nearer
/// than the distance; anything else passes.
#[must_use]
pub fn in_range_of_npc(gate: (Real, u32), npcs: impl IntoIterator<Item = (u32, f32)>) -> bool {
    let (Real(distance), npc) = gate;
    if npc == 0 || distance <= 0.0 {
        return true;
    }
    let id = npc & 0xffff;
    npcs.into_iter()
        .any(|(n, d)| n & 0xffff == id && d < distance)
}

/// The most characters a hotkey names, and a name's length (GWToolbox's
/// `player_name_input_buf[20]`).
pub const MAX_NAMES: usize = 32;
const MAX_NAME: usize = 19;

/// A comma-separated character name list: trimmed, non-empty, at most
/// [`MAX_NAMES`] of at most 19 characters, without repeats.
#[must_use]
pub fn name_list(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in text.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let n: String = n.chars().take(MAX_NAME).collect();
        if out.len() < MAX_NAMES && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// A comma-separated map id list: each id that parses, at most
/// [`MAX_MAPS`] (the file's and the editor's rule).
#[must_use]
pub fn map_list(text: &str) -> Vec<u32> {
    text.split(',')
        .filter_map(|m| m.trim().parse::<u32>().ok())
        .take(MAX_MAPS)
        .collect()
}

/// A text kept to one line and [`MAX_TEXT`] characters.
fn one_line(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect()
}

/// The middle mouse button in a hotkey's combo: the client's key table names it
/// (its third button), but the client binds nothing to it, so only the hotkeys
/// are told of it.
pub const MIDDLE_BUTTON: u8 = 0x6d;

/// Eden's key code (the client's UI key id) for a Windows virtual key, as a
/// GWToolbox `key_combo` holds them; `None` for a key Eden has no code for:
/// the left and right mouse button (`0x01`, `0x02`), Pause, Scroll Lock,
/// the Windows and menu keys, F13..F24, the browser / media / launch keys,
/// the IME keys. Both Shifts are one code; the generic and left Control /
/// Alt are the left keys; numpad Enter shares Enter's virtual key.
/// Source: the Windows virtual-key code table (public).
#[must_use]
pub const fn vk_key(vk: u8) -> Option<u8> {
    Some(match vk {
        0x12 | 0xa4 => 0x00,
        0x11 | 0xa2 => 0x01,
        0x10 | 0xa0 | 0xa1 => 0x02,
        0xde => 0x03,
        0xdc | 0xe2 => 0x04,
        0x14 => 0x05,
        0xbc => 0x06,
        0xbd => 0x07,
        0xbb => 0x08,
        0x1b => 0x09,
        0xdb => 0x0a,
        0x90 => 0x0b,
        0xbe => 0x0c,
        0xdd => 0x0d,
        0xba => 0x0e,
        0xbf => 0x0f,
        0x2c => 0x10,
        0xc0 => 0x11,
        0x08 => 0x12,
        0x2e => 0x13,
        0x0d => 0x14,
        0x20 => 0x15,
        0x09 => 0x16,
        0x23 => 0x17,
        0x24 => 0x18,
        0x2d => 0x19,
        0x22 => 0x1a,
        0x21 => 0x1b,
        0x28 => 0x1c,
        0x25 => 0x1d,
        0x27 => 0x1e,
        0x26 => 0x1f,
        // F1..F12.
        0x70..=0x7b => vk.wrapping_sub(0x50),
        // 0..9 and A..Z are their own codes.
        0x30..=0x39 | 0x41..=0x5a => vk,
        // The middle, the 4th and the 5th mouse button.
        0x04 => MIDDLE_BUTTON,
        0x05 => 0x6e,
        0x06 => 0x6f,
        0x6b => 0x5b,
        0x6e => 0x5c,
        0x6f => 0x5d,
        0x6a => 0x5e,
        // Numpad 0..9.
        0x60..=0x69 => vk.wrapping_sub(0x01),
        0x6d => 0x6a,
        0xa5 => 0x72,
        0xa3 => 0x73,
        _ => return None,
    })
}

/// A GWToolbox section's keys (`TBHotkey`'s constructor): `key_combo`, the
/// virtual keys space-separated (`IniToBitset`: a leading number counts,
/// 0..=255), and the older `hotkey` + `modifier` (`MOD_*` bits shifted 16
/// up: Alt 1, Control 2, Shift 4, Windows 8); as Eden's codes, and the
/// virtual keys Eden has no code for.
fn gwtb_keys(get: impl Fn(&str) -> Option<String>) -> (Vec<u8>, Vec<u8>) {
    let leading = |t: &str| {
        let end = t
            .char_indices()
            .find(|&(k, c)| !(c.is_ascii_digit() || (k == 0 && (c == '-' || c == '+'))))
            .map_or(t.len(), |(k, _)| k);
        t.get(..end)?.parse::<i64>().ok()
    };
    let mut vks: Vec<u8> = get("key_combo")
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(leading)
        .filter_map(|k| u8::try_from(k).ok())
        .collect();
    let num = |key: &str| get(key).and_then(|v| v.trim().parse::<i64>().ok());
    if let Some(vk) = num("hotkey")
        .and_then(|k| u8::try_from(k).ok())
        .filter(|&k| k != 0)
    {
        vks.push(vk);
    }
    let modifier = num("modifier").unwrap_or(0).checked_shr(16).unwrap_or(0);
    for (bit, vk) in [(4, 0x10), (2, 0x11), (1, 0x12), (8, 0x5b)] {
        if modifier & bit != 0 {
            vks.push(vk);
        }
    }
    vks.sort_unstable();
    vks.dedup();
    let mut keys = Vec::new();
    let mut lost = Vec::new();
    for vk in vks {
        match vk_key(vk) {
            Some(k) => keys.push(k),
            None => lost.push(vk),
        }
    }
    (keys, lost)
}

/// One section read: its fields and, from a GWToolbox header
/// (`[hotkey-0003:SendChat]`), its type and number.
#[derive(Default)]
struct Section {
    fields: Vec<(String, String)>,
    header: Option<(String, Option<usize>)>,
}

/// A GWToolbox section header's type and number (`HotkeyFactory`: after
/// `hotkey-`, the type follows the first `:`).
fn gwtb_header(line: &str) -> Option<(String, Option<usize>)> {
    let inner = line.strip_prefix("[hotkey-")?.strip_suffix(']')?;
    let (number, ty) = inner.split_once(':')?;
    Some((ty.to_owned(), number.parse().ok()))
}

/// One read hotkey before the groups are built.
struct Node {
    hk: Hotkey,
    parent: Option<usize>,
    sort: usize,
    alive: bool,
}

/// `HotkeyGroup`'s registry while reading: the group named `label`, made
/// (empty, at the top level, numbered `sort`) when a member names it first.
fn group_node(
    nodes: &mut Vec<Node>,
    groups: &mut std::collections::BTreeMap<String, usize>,
    label: &str,
    sort: usize,
) -> usize {
    if let Some(&g) = groups.get(label) {
        return g;
    }
    let mut hk = Hotkey::new(Kind::Group);
    label.clone_into(&mut hk.label);
    nodes.push(Node {
        hk,
        parent: None,
        sort,
        alive: true,
    });
    let g = nodes.len().saturating_sub(1);
    groups.insert(label.to_owned(), g);
    g
}

/// Whether `g` is `node` or held by it (a parent there would loop).
fn holds(nodes: &[Node], node: usize, g: usize) -> bool {
    let mut at = Some(g);
    for _ in 0..=nodes.len() {
        match at {
            Some(a) if a == node => return true,
            Some(a) => at = nodes.get(a).and_then(|n| n.parent),
            None => return false,
        }
    }
    true
}

/// The hotkeys in `text`, and a note per line skipped. Groups are built as
/// GWToolbox loads them: a member joins the group its `group` names; a
/// later group entry of the same name takes the earlier one's members and
/// replaces it; siblings are ordered by `sort_order`.
#[must_use]
#[allow(clippy::similar_names, reason = "the nodes and the notes")]
pub fn decode(text: &str) -> (Vec<Hotkey>, Vec<String>) {
    let mut sections: Vec<Section> = Vec::new();
    let mut notes = Vec::new();
    let mut open = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let header = gwtb_header(line);
        if line == "[hotkey]" || header.is_some() {
            sections.push(Section {
                fields: Vec::new(),
                header,
            });
            open = true;
            continue;
        }
        match (line.split_once('='), sections.last_mut()) {
            (Some((key, value)), Some(s)) if open && s.fields.len() < 64 => {
                s.fields.push((key.trim().to_owned(), value.to_owned()));
            }
            _ => notes.push(format!("line {}: not a hotkey field", n.saturating_add(1))),
        }
    }
    let mut nodes: Vec<Node> = Vec::new();
    let mut groups = std::collections::BTreeMap::new();
    for (index, s) in sections.iter().enumerate() {
        if nodes.len() >= MAX_HOTKEYS {
            notes.push(format!("more than {MAX_HOTKEYS} hotkeys"));
            continue;
        }
        let ty = s.header.as_ref().map(|(t, _)| t.as_str());
        let Some(hk) = from_fields(&s.fields, ty) else {
            notes.push("a hotkey of an unknown type".to_owned());
            continue;
        };
        let get = |key: &str| {
            s.fields
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.trim())
        };
        if ty.is_some() {
            let (_, lost) = gwtb_keys(|k| get(k).map(str::to_owned));
            if !lost.is_empty() {
                let vks: Vec<String> = lost.iter().map(|v| format!("0x{v:02X}")).collect();
                notes.push(format!(
                    "section {index}: virtual keys with no Eden key dropped: {}",
                    vks.join(" ")
                ));
            }
        }
        let number = s.header.as_ref().and_then(|(_, n)| *n).unwrap_or(index);
        let sort = get("sort_order")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0xffff);
        let is_group = hk.is_group();
        let label = hk.label.clone();
        nodes.push(Node {
            hk,
            parent: None,
            sort,
            alive: true,
        });
        let me = nodes.len().saturating_sub(1);
        if let Some(group) = get("group").filter(|g| !g.is_empty()) {
            let g = group_node(&mut nodes, &mut groups, group, number);
            if !holds(&nodes, me, g)
                && let Some(n) = nodes.get_mut(me)
            {
                n.parent = Some(g);
            }
        }
        // `HotkeyGroup`'s constructor: a group of a name already read
        // takes that one's members and replaces it.
        if is_group
            && !label.is_empty()
            && let Some(old) = groups.insert(label, me)
        {
            if let Some(n) = nodes.get_mut(old) {
                n.alive = false;
            }
            for k in 0..nodes.len() {
                if nodes.get(k).and_then(|n| n.parent) == Some(old)
                    && k != me
                    && !holds(&nodes, k, me)
                    && let Some(n) = nodes.get_mut(k)
                {
                    n.parent = Some(me);
                }
            }
        }
    }
    (flatten(nodes), notes)
}

/// `SortHotkeys`: each group's members after it, ordered by `sort_order`
/// (ties in file order), one level deeper.
fn flatten(nodes: Vec<Node>) -> Vec<Hotkey> {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut top = Vec::new();
    for (k, n) in nodes.iter().enumerate() {
        if !n.alive {
            continue;
        }
        // A member of a replaced group with no new one goes to the top.
        match n.parent.filter(|&p| nodes.get(p).is_some_and(|p| p.alive)) {
            Some(p) => {
                if let Some(c) = children.get_mut(p) {
                    c.push(k);
                }
            }
            None => top.push(k),
        }
    }
    let sort = |v: &mut Vec<usize>| v.sort_by_key(|&k| nodes.get(k).map_or(0, |n| n.sort));
    sort(&mut top);
    for c in &mut children {
        sort(c);
    }
    let mut order: Vec<(usize, u8)> = Vec::new();
    let mut stack: Vec<(usize, u8)> = top.iter().rev().map(|&k| (k, 0)).collect();
    while let Some((k, depth)) = stack.pop() {
        if order.len() >= MAX_HOTKEYS {
            break;
        }
        order.push((k, depth));
        if let Some(c) = children.get(k) {
            stack.extend(c.iter().rev().map(|&m| (m, depth.saturating_add(1))));
        }
    }
    let mut slots: Vec<Option<Hotkey>> = nodes.into_iter().map(|n| Some(n.hk)).collect();
    order
        .into_iter()
        .filter_map(|(k, depth)| {
            let mut hk = slots.get_mut(k)?.take()?;
            hk.depth = depth;
            Some(hk)
        })
        .collect()
}

/// `EquipBy` 0's attributes from the file: the
/// model id, the name hash (hex), the mod words (hex, space-separated, at
/// most [`crate::qol::equip_hotkey::MAX_MODS`], cut to `ModStructSize` when
/// it is shorter). A malformed word ends the list.
fn equip_match(
    model: Option<&str>,
    hash: Option<&str>,
    mods: Option<&str>,
    size: Option<u32>,
) -> crate::qol::equip_hotkey::EquipMatch {
    let mut words: Vec<u32> = mods
        .unwrap_or_default()
        .split_whitespace()
        .map_while(|w| u32::from_str_radix(w, 16).ok())
        .take(crate::qol::equip_hotkey::MAX_MODS)
        .collect();
    if let Some(n) = size.and_then(|n| usize::try_from(n).ok()) {
        words.truncate(n);
    }
    crate::qol::equip_hotkey::EquipMatch {
        model_id: model.and_then(|m| m.trim().parse().ok()).unwrap_or(0),
        name_hash: hash
            .and_then(|h| u64::from_str_radix(h.trim(), 16).ok())
            .unwrap_or(0),
        mods: words,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "GWToolbox's `TBHotkey` constructor: one field per ini key, in its order"
)]
fn from_fields(fields: &[(String, String)], header: Option<&str>) -> Option<Hotkey> {
    let get = |key: &str| {
        fields
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    // Eden writes `1` / `0`, GWToolbox's ini `true` / `false`.
    let truth = |v: &str| matches!(v.trim(), "1" | "true" | "True");
    let on = |key: &str| get(key).is_some_and(truth);
    let num = |key: &str| get(key).and_then(|v| v.trim().parse::<u32>().ok());
    // A small number, 0 when absent or out of range.
    let byte = |key: &str| num(key).and_then(|n| u8::try_from(n).ok()).unwrap_or(0);
    let finite = |key: &str| {
        get(key)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
    };
    // The section's first `type` is the kind ([`encode`] writes it first);
    // `Move` writes its own `type` (`HotkeyMove`'s ini key) after it. A
    // GWToolbox section names the kind in its header.
    let mut types = fields
        .iter()
        .filter(|(k, _)| k == "type")
        .map(|(_, v)| v.as_str());
    let kind_name = match header {
        Some(t) => t,
        None => types.next()?,
    };
    let kind = match kind_name {
        "HotkeyGroup" => Kind::Group,
        "SendChat" => Kind::SendChat {
            channel: get("channel")
                .and_then(|c| c.chars().next())
                .filter(|c| CHANNELS.contains(c))
                .unwrap_or('/'),
            message: one_line(get("msg").unwrap_or_default()),
        },
        "UseItem" => Kind::UseItem {
            model_id: num("ItemID")?,
            by_slot: num("UseBy") == Some(1),
            bag: byte("Bag"),
            slot: byte("Slot"),
        },
        // `HotkeyAction`'s ini; an unknown number keeps the default chest.
        "Action" => Kind::Action {
            action: num("ActionID")
                .and_then(|a| u8::try_from(a).ok())
                .filter(|a| ACTIONS.contains(a))
                .unwrap_or(ACTION_CHEST),
        },
        "Dialog" => Kind::Dialog {
            id: num("DialogID").unwrap_or(0),
        },
        "Toggle" if get("ToggleID") == Some("Tick") => Kind::ToggleTick,
        // GWToolbox's numbers (0, 2) or Eden's words.
        "Toggle" if matches!(get("ToggleID").map(str::trim), Some("Clicker" | "0")) => {
            Kind::Toggle(crate::qol::toggle_hotkey::Target::Clicker)
        }
        "Toggle" if matches!(get("ToggleID").map(str::trim), Some("CoinDrop" | "2")) => {
            Kind::Toggle(crate::qol::toggle_hotkey::Target::CoinDrop)
        }
        // `HotkeyTarget`'s ini: `TargetType` (out of range keeps NPC),
        // `TargetID`.
        "Target" => Kind::Target {
            target: num("TargetType")
                .and_then(|t| u8::try_from(t).ok())
                .filter(|&t| usize::from(t) < TARGET_WORDS.len())
                .unwrap_or(0),
            id: one_line(get("TargetID").unwrap_or(TARGET_DEFAULT_ID)),
        },
        "DropUseBuff" => Kind::DropUseBuff {
            skill: num("SkillID").unwrap_or(0),
        },
        // `HotkeyFlagHero`'s ini (`degree`, `distance`, `hero` clamped to
        // 0..=11).
        "FlagHero" => {
            let real = |key: &str| Real(finite(key).unwrap_or(0.0));
            let hero = get("hero")
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(0)
                .clamp(0, i64::from(crate::qol::flag_hotkey::MAX_HERO));
            Kind::FlagHero {
                hero: u32::try_from(hero).unwrap_or(0),
                degree: real("degree"),
                distance: real("distance"),
            }
        }
        "GWKey" => Kind::UiKey {
            action: num("ActionID")
                .and_then(|a| u16::try_from(a).ok())
                .unwrap_or(0),
        },
        "Move" => {
            let real = |key: &str, default: f32| Real(finite(key).unwrap_or(default));
            Kind::Move {
                to_target: types.next().and_then(|t| t.trim().parse::<u32>().ok()) == Some(1),
                x: real("x", 0.0),
                y: real("y", 0.0),
                range: real("distance", MOVE_DEFAULT_RANGE),
                from: real("distance_from_location", 0.0),
            }
        }
        // `DrawSettings` puts an unnamed behaviour back to Fight.
        "CommandPet" => Kind::CommandPet {
            behavior: num("behavior")
                .filter(|&b| b < crate::qol::pet_hotkey::AI_MODES)
                .unwrap_or(crate::qol::pet_hotkey::FIGHT),
        },
        // `HotkeyEquipItem`'s ini (`EquipBy` 1 `SLOT`, the default; 0 `ITEM`
        // with its attributes).
        "EquipItem" => {
            let by_item = num("EquipBy") == Some(0);
            let item = if by_item {
                equip_match(
                    get("ModelId"),
                    get("EncodedNameHash"),
                    get("ModStruct"),
                    num("ModStructSize"),
                )
            } else {
                crate::qol::equip_hotkey::EquipMatch::default()
            };
            Kind::EquipItem {
                by_item,
                bag: byte("Bag"),
                slot: byte("Slot"),
                item,
            }
        }
        _ => return None,
    };
    let mut hk = Hotkey::new(kind);
    hk.label = one_line(get("label").unwrap_or_default());
    if hk.kind.takes_name() {
        hk.name = one_line(get("name").unwrap_or_default());
    }
    if header.is_some() {
        // A GWToolbox section's virtual keys, as Eden's codes.
        hk.set_combo(gwtb_keys(|k| get(k).map(str::to_owned)).0);
    } else {
        hk.set_combo(
            get("key_combo")
                .unwrap_or_default()
                .split(',')
                .filter_map(|k| k.trim().parse::<u8>().ok()),
        );
    }
    hk.active = get("active").is_none_or(truth);
    hk.strict = on("strict_key_combo");
    hk.key_up = on("trigger_on_key_up");
    hk.block_key = on("block_gw");
    hk.block_others = on("block_other_hotkeys_on_trigger");
    hk.on_explorable = on("trigger_on_explorable");
    hk.on_outpost = on("trigger_on_outpost");
    hk.on_pvp_character = on("trigger_on_pvp_character");
    hk.on_gain_focus = on("trigger_on_gain_focus");
    hk.on_lose_focus = on("trigger_on_lose_focus");
    // On unless written off (`TBHotkey` 195-196, both default true).
    let on_unless_off = |key: &str| get(key).is_none_or(truth);
    hk.desktop_mode = on_unless_off("trigger_in_desktop_mode");
    // The kind's default when absent.
    if let Some(v) = get("show_message_in_emote_channel") {
        hk.show_message = truth(v);
    }
    // On when absent (`TBHotkey.h` 44).
    if let Some(v) = get("show_error_on_failure") {
        hk.show_error = truth(v);
    }
    hk.controller_mode = on_unless_off("trigger_in_controller_mode");
    hk.maps = map_list(get("map_ids").unwrap_or_default());
    // `player_names`, and the older single `player_name` (`TBHotkey.cpp`
    // 200-203).
    let mut names = name_list(get("player_names").unwrap_or_default());
    for n in name_list(get("player_name").unwrap_or_default()) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    hk.player_names = names;
    // The NPC range gate.
    hk.in_range = (
        Real(finite("in_range_of_distance").unwrap_or(0.0)),
        num("in_range_of_npc_id").unwrap_or(0),
    );
    hk.maps_exclude = map_list(get("map_ids_exclude").unwrap_or_default());
    for p in get("prof_ids")
        .unwrap_or_default()
        .split(',')
        .filter_map(|p| p.trim().parse::<usize>().ok())
    {
        if let Some(slot) = hk.professions.get_mut(p) {
            *slot = true;
        }
    }
    hk.instance = Instance::from_code(
        get("instance_type")
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(-1),
    );
    Some(hk)
}
