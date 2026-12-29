//! The Hotkeys window's rows and editor: what it shows, and each edit of it.

use eden_client::keybinds::KeySlot;
use eden_client::keybinds::names::{KeyLabel, KeyNames};
use eden_client::qol::equip_hotkey::EquipMatch;
use eden_client::qol::hotkeys::{self, CHANNELS, Hotkey, Instance, Kind, PROFESSIONS};
use eden_client::qol::toggle_hotkey::Target;
use eden_ui::game::hotkeys_window::{
    AddKind, EditorKind, EditorView, FLAGS, Field, Flag, HotkeysAction, HotkeysView,
};
use eden_ui::game::list_window::Piece;

use super::{HotkeysHost, flag, visible_rows};

fn set_flag(hk: &mut Hotkey, f: Flag, on: bool) {
    let slot = match f {
        Flag::Active => &mut hk.active,
        Flag::BlockKey => &mut hk.block_key,
        Flag::KeyUp => &mut hk.key_up,
        Flag::Strict => &mut hk.strict,
        Flag::BlockOthers => &mut hk.block_others,
        Flag::OnExplorable => &mut hk.on_explorable,
        Flag::OnOutpost => &mut hk.on_outpost,
        Flag::OnPvp => &mut hk.on_pvp_character,
        Flag::OnGainFocus => &mut hk.on_gain_focus,
        Flag::OnLoseFocus => &mut hk.on_lose_focus,
        Flag::DesktopMode => &mut hk.desktop_mode,
        Flag::ControllerMode => &mut hk.controller_mode,
        Flag::ShowMessage => &mut hk.show_message,
        Flag::ShowError => &mut hk.show_error,
    };
    *slot = on;
}

/// The kind's value from its text field: the message, or a decimal / `0x`
/// number (an unreadable number leaves it).
fn set_value(hk: &mut Hotkey, text: &str) {
    let number = || {
        let t = text.trim();
        match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => t.parse().ok(),
        }
    };
    match &mut hk.kind {
        Kind::SendChat { message, .. } => {
            *message = text.chars().take(hotkeys::MAX_TEXT).collect();
        }
        Kind::UseItem { model_id, .. } => {
            if let Some(n) = number() {
                *model_id = n;
            }
        }
        Kind::Dialog { id } => {
            if let Some(n) = number() {
                *id = n;
            }
        }
        Kind::Target { id, .. } => {
            *id = text.chars().take(hotkeys::MAX_TEXT).collect();
        }
        Kind::DropUseBuff { skill } => {
            if let Some(n) = number() {
                *skill = n;
            }
        }
        Kind::UiKey { action } => {
            if let Some(n) = number().and_then(|n| u16::try_from(n).ok()) {
                *action = n;
            }
        }
        Kind::ToggleTick
        | Kind::Toggle(_)
        | Kind::FlagHero { .. }
        | Kind::EquipItem { .. }
        | Kind::Move { .. }
        | Kind::CommandPet { .. }
        | Kind::Group
        | Kind::Action { .. } => {}
    }
}

/// A number field (`Field::Part`): `FlagHero`'s hero (clamped
/// 0..=11), degree (-360..=360), distance (0..=10000, `DragFloat`'s ranges);
/// `EquipItem`'s and `UseItem`'s bag and slot. An unreadable number
/// leaves it.
fn set_part(hk: &mut Hotkey, k: usize, text: &str) {
    let t = text.trim();
    match &mut hk.kind {
        Kind::FlagHero {
            hero,
            degree,
            distance,
        } => match k {
            0 => {
                if let Ok(n) = t.parse::<i64>() {
                    let max = i64::from(eden_client::qol::flag_hotkey::MAX_HERO);
                    *hero = u32::try_from(n.clamp(0, max)).unwrap_or(0);
                }
            }
            1 => {
                if let Ok(v) = t.parse::<f32>().map(|v| v.clamp(-360.0, 360.0)) {
                    *degree = hotkeys::Real(v);
                }
            }
            _ => {
                if let Ok(v) = t.parse::<f32>().map(|v| v.clamp(0.0, 10_000.0)) {
                    *distance = hotkeys::Real(v);
                }
            }
        },
        Kind::EquipItem { bag, slot, .. } | Kind::UseItem { bag, slot, .. } => {
            if let Ok(n) = t.parse::<u8>() {
                if k == 0 {
                    *bag = n;
                } else {
                    *slot = n;
                }
            }
        }
        // `InputFloat`s, unclamped (a finite number).
        Kind::Move {
            x, y, range, from, ..
        } => {
            if let Some(v) = t.parse::<f32>().ok().filter(|v| v.is_finite()) {
                let field = match k {
                    0 => x,
                    1 => y,
                    2 => range,
                    _ => from,
                };
                *field = hotkeys::Real(v);
            }
        }
        _ => {}
    }
}

/// `HotkeyMove::Description`: "Move to current target" / "Move to (%.0f, %.0f)".
fn move_description(to_target: bool, x: f32, y: f32) -> Vec<Piece> {
    use eden_client::eden_text::EdenText as T;
    let eden = |text| Piece::Key(eden_client::ui_strings::StringKey::Eden { text, num: None });
    if to_target {
        vec![
            eden(T::HotkeysAddMove),
            Piece::Plain(" ".to_owned()),
            eden(T::HotkeysAddTarget),
        ]
    } else {
        vec![
            eden(T::HotkeysAddMove),
            Piece::Plain(format!(" ({x:.0}, {y:.0})")),
        ]
    }
}

/// A label-less row's description: its kind and its value (GWToolbox's
/// `Description`s).
fn description(hk: &Hotkey) -> Vec<Piece> {
    use eden_client::eden_text::EdenText as T;
    let eden = |text| Piece::Key(eden_client::ui_strings::StringKey::Eden { text, num: None });
    match &hk.kind {
        Kind::SendChat { channel, message } => {
            vec![
                eden(T::HotkeysAddChat),
                Piece::Plain(format!(": {channel}{message}")),
            ]
        }
        // `HotkeyUseItem::Description`, by slot "… in
        // bag %d slot %d".
        Kind::UseItem {
            by_slot,
            bag,
            slot,
            model_id,
            ..
        } => {
            let value = if *by_slot {
                format!(": {bag} / {slot}")
            } else {
                format!(": {model_id}")
            };
            vec![eden(T::HotkeysAddItem), Piece::Plain(value)]
        }
        // `HotkeyAction::Description`: the action's name.
        Kind::Action { action } => vec![eden(action_text(*action))],
        Kind::Dialog { id } => {
            vec![
                eden(T::HotkeysAddDialog),
                Piece::Plain(format!(": 0x{id:X}")),
            ]
        }
        Kind::ToggleTick => vec![eden(T::HotkeysAddTick)],
        // `HotkeyToggle::Description`: "Toggle %s".
        Kind::Toggle(target) => vec![eden(match target {
            eden_client::qol::toggle_hotkey::Target::Clicker => T::HotkeysAddClicker,
            eden_client::qol::toggle_hotkey::Target::CoinDrop => T::HotkeysAddCoinDrop,
        })],
        // `HotkeyTarget::Description`: "Target <type> <id>".
        Kind::Target { target, id } => {
            let ty = eden_ui::game::hotkeys_window::TARGET_TYPES
                .get(usize::from(*target))
                .map_or(T::HotkeysTargetNpc, |&(t, _)| t);
            vec![
                eden(T::HotkeysAddTarget),
                Piece::Plain(" ".to_owned()),
                eden(ty),
                Piece::Plain(format!(" {id}")),
            ]
        }
        Kind::DropUseBuff { skill } => {
            vec![
                eden(T::HotkeysAddDropUseBuff),
                Piece::Plain(format!(": {skill}")),
            ]
        }
        // `HotkeyFlagHero::Description` ("Flag Hero %d", 0 all).
        Kind::FlagHero { hero, .. } => {
            vec![
                eden(T::HotkeysAddFlagHero),
                Piece::Plain(format!(" {hero}")),
            ]
        }
        // `HotkeyEquipItem::Description` ("… in bag %d slot %d").
        // By item, its model id (GWToolbox's
        // "Equip %s" names it; the file keeps no name).
        Kind::EquipItem {
            by_item,
            item,
            bag,
            slot,
            ..
        } => {
            let value = if *by_item {
                format!(": #{}", item.model_id)
            } else {
                format!(": {bag} / {slot}")
            };
            vec![eden(T::HotkeysAddEquipItem), Piece::Plain(value)]
        }
        // `HotkeyGWKey::Description` ("Guild Wars Key: %s"; the
        // action's id here).
        Kind::UiKey { action } => {
            vec![
                eden(T::HotkeysAddGameKey),
                Piece::Plain(format!(": 0x{action:X}")),
            ]
        }
        // `HotkeyMove::Description`: "Move to current target" /
        // "Move to (%.0f, %.0f)".
        Kind::Move {
            to_target, x, y, ..
        } => move_description(*to_target, x.0, y.0),
        // `HotkeyCommandPet::Description`: "Command Pet: %s".
        Kind::CommandPet { behavior } => {
            let name = eden_ui::game::hotkeys_window::PET_BEHAVIORS
                .get(usize::try_from(*behavior).unwrap_or(0))
                .copied()
                .unwrap_or(T::HotkeysPetFight);
            vec![
                eden(T::HotkeysAddCommandPet),
                Piece::Plain(": ".to_owned()),
                eden(name),
            ]
        }
        // `HotkeyGroup::Description`: "Group: (unnamed)" (a named group's
        // row is its label).
        Kind::Group => vec![
            eden(T::HotkeysGroupDesc),
            Piece::Plain(" ".to_owned()),
            eden(T::HotkeysGroupUnnamed),
        ],
    }
}

/// The text naming `action`.
fn action_text(action: u8) -> eden_client::eden_text::EdenText {
    use eden_client::eden_text::EdenText as T;
    eden_ui::game::hotkeys_window::ACTION_ROWS
        .get(
            hotkeys::ACTIONS
                .iter()
                .position(|&a| a == action)
                .unwrap_or(0),
        )
        .copied()
        .unwrap_or(T::HotkeysActionChest)
}

/// The editor's kind and its value line for `hk`.
fn editor_kind(hk: &Hotkey) -> (EditorKind, String) {
    match &hk.kind {
        Kind::SendChat { channel, message } => (
            EditorKind::Chat {
                channel: CHANNELS.iter().position(|c| c == channel).unwrap_or(0),
            },
            message.clone(),
        ),
        Kind::UseItem {
            model_id, by_slot, ..
        } => (EditorKind::Item { by_slot: *by_slot }, model_id.to_string()),
        Kind::Action { action } => (
            EditorKind::Action {
                row: hotkeys::ACTIONS
                    .iter()
                    .position(|a| a == action)
                    .unwrap_or(0),
            },
            String::new(),
        ),
        Kind::Dialog { id } => (EditorKind::Dialog, format!("0x{id:X}")),
        // `HotkeyToggle`'s target combo
        // (`hotkeys_window::TOGGLE_TARGETS` rows: Clicker, Coin Drop, Tick).
        Kind::Toggle(Target::Clicker) => (EditorKind::Toggle { target: 0 }, String::new()),
        Kind::Toggle(Target::CoinDrop) => (EditorKind::Toggle { target: 1 }, String::new()),
        Kind::ToggleTick => (EditorKind::Toggle { target: 2 }, String::new()),
        Kind::Target { target, id } => (
            EditorKind::Target {
                target: usize::from(*target),
            },
            id.clone(),
        ),
        Kind::DropUseBuff { skill } => (
            EditorKind::DropUseBuff {
                preset: eden_ui::game::hotkeys_window::buff_preset(*skill),
            },
            skill.to_string(),
        ),
        Kind::FlagHero { .. } => (EditorKind::FlagHero, String::new()),
        Kind::EquipItem { by_item, .. } => {
            (EditorKind::EquipItem { by_item: *by_item }, String::new())
        }
        Kind::UiKey { action } => (EditorKind::UiKey, format!("0x{action:X}")),
        Kind::Move { to_target, .. } => (
            EditorKind::Move {
                to_target: *to_target,
            },
            String::new(),
        ),
        Kind::CommandPet { behavior } => (
            EditorKind::CommandPet {
                behavior: usize::try_from(*behavior).unwrap_or(0),
            },
            String::new(),
        ),
        Kind::Group => (EditorKind::Group, String::new()),
    }
}

/// The editor's part boxes for `hk` (a hero flag, an item slot, a move).
fn editor_parts(hk: &Hotkey) -> [String; 4] {
    match &hk.kind {
        Kind::FlagHero {
            hero,
            degree,
            distance,
        } => [
            hero.to_string(),
            degree.0.to_string(),
            distance.0.to_string(),
            String::new(),
        ],
        Kind::EquipItem { bag, slot, .. } | Kind::UseItem { bag, slot, .. } => [
            bag.to_string(),
            slot.to_string(),
            String::new(),
            String::new(),
        ],
        Kind::Move {
            x, y, range, from, ..
        } => [x, y, range, from].map(|v| v.0.to_string()),
        _ => Default::default(),
    }
}

impl HotkeysHost {
    pub(super) fn names(&mut self) -> Option<&KeyNames> {
        self.names
            .get_or_insert_with(|| Some(KeyNames::client()))
            .as_ref()
    }

    /// `keys` as names joined by `+` (a code without a name as its number).
    fn key_pieces(&mut self, keys: &[u8]) -> Vec<Piece> {
        if keys.is_empty() {
            return vec![Piece::Key(eden_client::ui_strings::StringKey::Eden {
                text: eden_client::eden_text::EdenText::HotkeysNoKeys,
                num: None,
            })];
        }
        let mut out = Vec::new();
        for (i, &code) in keys.iter().enumerate() {
            if i > 0 {
                out.push(Piece::Plain(" + ".to_owned()));
            }
            let name = KeySlot::new(code).and_then(|s| self.names()?.key_name(s));
            out.push(match name {
                Some(KeyLabel::Char(c)) => Piece::Plain(c.to_string()),
                Some(KeyLabel::Text(key)) => Piece::Key(key),
                None => Piece::Plain(format!("#{code:02X}")),
            });
        }
        out
    }

    /// A row's title: the label, else the kind and its value, then the keys.
    pub(super) fn row(&mut self, hk: &Hotkey) -> Vec<Piece> {
        use eden_client::eden_text::EdenText as T;
        let eden = |text| Piece::Key(eden_client::ui_strings::StringKey::Eden { text, num: None });
        // A kind's own name, as its
        // `Description` ("Dialog %s", "Target %s", "Move to %s", "Use %s").
        let named = (hk.label.is_empty() && hk.kind.takes_name() && !hk.name.is_empty()).then_some(
            match &hk.kind {
                Kind::Dialog { .. } => T::HotkeysAddDialog,
                Kind::Target { .. } => T::HotkeysAddTarget,
                Kind::Move { .. } => T::HotkeysAddMove,
                _ => T::HotkeysAddItem,
            },
        );
        let mut out = if let Some(text) = named {
            vec![eden(text), Piece::Plain(format!(" {}", hk.name))]
        } else if hk.label.is_empty() {
            description(hk)
        } else {
            vec![Piece::Plain(hk.label.clone())]
        };
        out.push(Piece::Plain("  [".to_owned()));
        out.extend(self.key_pieces(&hk.combo));
        out.push(Piece::Plain("]".to_owned()));
        if !hk.active {
            out.insert(0, Piece::Plain("- ".to_owned()));
        }
        out
    }

    pub(super) fn view(&mut self) -> HotkeysView {
        let list = self.list.clone();
        let shown = visible_rows(&list);
        let rows = shown
            .iter()
            .filter_map(|&i| list.get(i))
            .map(|hk| self.row(hk))
            .collect();
        let selected = self.selected.and_then(|i| {
            let row = shown.iter().position(|&s| s == i)?;
            let hk = list.get(i)?;
            let keys = match &self.capturing {
                Some(captured) => {
                    let mut keys = captured.clone();
                    keys.sort_unstable();
                    keys
                }
                None => hk.combo.clone(),
            };
            let mut editor = self.editor(hk, &keys);
            // The "Hotkey Group" combo: the other groups, this one's row.
            let groups = self.other_groups(i);
            let holder = hotkeys::parent(&list, i);
            editor.group = holder
                .and_then(|g| groups.iter().position(|&o| o == g))
                .map_or(0, |k| k.saturating_add(1));
            editor.groups = groups
                .iter()
                .filter_map(|&g| list.get(g))
                .map(|g| (!g.label.is_empty()).then(|| g.label.clone()))
                .collect();
            Some((row, editor))
        });
        let mut professions = [0; 10];
        for (slot, id) in professions.iter_mut().zip(1u8..) {
            *slot = eden_client::labels::profession_string_id(id).unwrap_or(0);
        }
        HotkeysView {
            rows,
            selected,
            channels: CHANNELS.iter().map(char::to_string).collect(),
            professions,
            header: [false; 2],
            active: shown
                .iter()
                .filter_map(|&i| list.get(i))
                .map(|hk| hk.active)
                .collect(),
            ongoing: shown.iter().map(|&i| self.ongoing(i)).collect(),
            nest: shown
                .iter()
                .filter_map(|&i| list.get(i))
                .map(|hk| (hk.depth, hk.is_group().then_some(hk.open)))
                .collect(),
            equip_items: Vec::new(),
            maps: eden_base::game_tables::map_catalog(),
        }
    }

    pub(super) fn editor(&mut self, hk: &Hotkey, keys: &[u8]) -> EditorView {
        let (kind, value) = editor_kind(hk);
        let parts = editor_parts(hk);
        let flags = FLAGS.map(|(f, _)| flag(hk, f));
        let mut professions = [false; 10];
        professions.copy_from_slice(&hk.professions[1..PROFESSIONS]);
        EditorView {
            kind,
            keys: self.key_pieces(keys),
            capturing: self.capturing.is_some(),
            flags,
            instance: match hk.instance {
                Instance::Any => 0,
                Instance::Outpost => 1,
                Instance::Explorable => 2,
            },
            professions,
            texts: [
                value,
                hk.maps
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                hk.maps_exclude
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                // The character names.
                hk.player_names.join(", "),
                // The NPC range gate (empty while unset).
                if hk.in_range.1 == 0 {
                    String::new()
                } else {
                    hk.in_range.0.0.to_string()
                },
                if hk.in_range.1 == 0 {
                    String::new()
                } else {
                    hk.in_range.1.to_string()
                },
                // The label.
                hk.label.clone(),
                // The kind's name.
                hk.name.clone(),
            ],
            parts,
            equip_name: Vec::new(),
            groups: Vec::new(),
            group: 0,
        }
    }

    /// One window action onto the list; `true` when the list changed.
    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over every editor action"
    )]
    pub(super) fn apply(&mut self, action: HotkeysAction) -> bool {
        match action {
            HotkeysAction::Closed | HotkeysAction::Run | HotkeysAction::RunRow(_) => false,
            // A row's header Active box.
            HotkeysAction::ActiveRow(row, on) => {
                self.row_index(row).is_some_and(|i| self.set_active(i, on))
            }
            // The editor's Active box.
            HotkeysAction::Flag(Flag::Active, on) => {
                self.selected.is_some_and(|i| self.set_active(i, on))
            }
            // A group's fold mark; a selection inside a closed group moves
            // to the group.
            HotkeysAction::Fold(row) => {
                let Some(g) = self.row_index(row) else {
                    return false;
                };
                let end = hotkeys::subtree_end(&self.list, g);
                if let Some(hk) = self.list.get_mut(g) {
                    hk.open = !hk.open;
                    if !hk.open && self.selected.is_some_and(|s| s > g && s < end) {
                        self.selected = Some(g);
                        self.capturing = None;
                    }
                }
                false
            }
            // `SetGroup` from the combo (row 0: "(No Group)").
            HotkeysAction::Group(row) => {
                let Some(i) = self.selected else {
                    return false;
                };
                let to = match row.checked_sub(1) {
                    Some(k) => match self.other_groups(i).get(k) {
                        Some(&g) => Some(g),
                        None => return false,
                    },
                    None => None,
                };
                let Some(at) = hotkeys::set_group(&mut self.list, i, to) else {
                    return false;
                };
                self.reindexed();
                self.selected = Some(at);
                self.reveal(at);
                true
            }
            // "New Group": `SetGroup(new HotkeyGroup("Group %d"))`.
            HotkeysAction::NewGroup => {
                let Some(i) = self.selected.filter(|&i| i < self.list.len()) else {
                    return false;
                };
                if self.list.len() >= hotkeys::MAX_HOTKEYS {
                    return false;
                }
                let mut group = Hotkey::new(Kind::Group);
                group.label = hotkeys::new_group_label(&self.list, i);
                self.list.push(group);
                let g = self.list.len().saturating_sub(1);
                let at = hotkeys::set_group(&mut self.list, i, Some(g)).unwrap_or(i);
                self.reindexed();
                self.selected = Some(at);
                self.reveal(at);
                true
            }
            HotkeysAction::Add(kind) => {
                if self.list.len() >= hotkeys::MAX_HOTKEYS {
                    return false;
                }
                self.list.push(Hotkey::new(match kind {
                    AddKind::Chat => Kind::SendChat {
                        channel: '/',
                        message: String::new(),
                    },
                    // `HotkeyUseItem`'s members: `use_by = ITEM`, 0s.
                    AddKind::Item => Kind::UseItem {
                        model_id: 0,
                        by_slot: false,
                        bag: 0,
                        slot: 0,
                    },
                    // `HotkeyAction`'s `OpenXunlaiChest`.
                    AddKind::Action => Kind::Action {
                        action: hotkeys::ACTION_CHEST,
                    },
                    AddKind::Dialog => Kind::Dialog { id: 0 },
                    // "Toggle...": `HotkeyToggle`'s default
                    // target, `Clicker` (`HotkeyToggle.h:14`).
                    AddKind::Toggle => Kind::Toggle(Target::Clicker),
                    AddKind::Target => Kind::Target {
                        target: 0,
                        id: hotkeys::TARGET_DEFAULT_ID.to_owned(),
                    },
                    AddKind::DropUseBuff => Kind::DropUseBuff { skill: 0 },
                    AddKind::FlagHero => Kind::FlagHero {
                        hero: 0,
                        degree: hotkeys::Real(0.0),
                        distance: hotkeys::Real(0.0),
                    },
                    // `HotkeyEquipItem`'s `equip_by = SLOT`, `bag_idx = 0`,
                    // `slot_idx = 0`.
                    AddKind::EquipItem => Kind::EquipItem {
                        by_item: false,
                        bag: 0,
                        slot: 0,
                        item: EquipMatch::default(),
                    },
                    AddKind::UiKey => Kind::UiKey { action: 0 },
                    // `HotkeyMove`'s members: `Location`, range 0 (the ini
                    // default `Range::Compass` is only for a read file).
                    AddKind::CommandPet => Kind::CommandPet {
                        behavior: eden_client::qol::pet_hotkey::FIGHT,
                    },
                    AddKind::Move => Kind::Move {
                        to_target: false,
                        x: hotkeys::Real(0.0),
                        y: hotkeys::Real(0.0),
                        range: hotkeys::Real(0.0),
                        from: hotkeys::Real(0.0),
                    },
                    // `new HotkeyGroup(nullptr, nullptr)`: unnamed.
                    AddKind::Group => Kind::Group,
                }));
                self.selected = Some(self.list.len().saturating_sub(1));
                self.capturing = None;
                true
            }
            // `Duplicate` / `MoveUp` / `MoveDown`, the selection follows.
            HotkeysAction::Duplicate | HotkeysAction::MoveUp | HotkeysAction::MoveDown => {
                let Some(i) = self.selected else {
                    return false;
                };
                let moved = match action {
                    HotkeysAction::Duplicate => hotkeys::duplicate(&mut self.list, i),
                    HotkeysAction::MoveUp => hotkeys::move_up(&mut self.list, i),
                    _ => hotkeys::move_down(&mut self.list, i),
                };
                let Some(at) = moved else {
                    return false;
                };
                // The toggle slot names a hotkey by index.
                self.reindexed();
                self.selected = Some(at);
                self.capturing = None;
                true
            }
            HotkeysAction::Select(row) => {
                self.selected = self.row_index(row);
                self.capturing = None;
                false
            }
            HotkeysAction::Capture => {
                match self.capturing.take() {
                    Some(keys) => {
                        if let Some(hk) = self.selected.and_then(|i| self.list.get_mut(i)) {
                            hk.set_combo(keys);
                        }
                        self.matcher.release_all();
                        return true;
                    }
                    None => self.capturing = Some(Vec::new()),
                }
                false
            }
            other => {
                let Some(hk) = self.selected.and_then(|i| self.list.get_mut(i)) else {
                    return false;
                };
                match other {
                    HotkeysAction::Delete => {
                        // A group's members take its place.
                        if let Some(i) = self.selected.take() {
                            let _ = hotkeys::remove(&mut self.list, i);
                        }
                        self.capturing = None;
                        self.reindexed();
                    }
                    HotkeysAction::ClearKeys => {
                        hk.combo.clear();
                        if let Some(c) = self.capturing.as_mut() {
                            c.clear();
                        }
                    }
                    HotkeysAction::Flag(f, on) => set_flag(hk, f, on),
                    HotkeysAction::Channel(row) => {
                        if let Kind::SendChat { channel, .. } = &mut hk.kind {
                            *channel = CHANNELS.get(row).copied().unwrap_or('/');
                        }
                    }
                    HotkeysAction::TargetType(row) => {
                        if let Kind::Target { target, .. } = &mut hk.kind {
                            *target = u8::try_from(row)
                                .ok()
                                .filter(|&t| usize::from(t) < hotkeys::TARGET_WORDS.len())
                                .unwrap_or(0);
                        }
                    }
                    // The toggle combo picks the target.
                    HotkeysAction::ToggleTarget(row) => {
                        if matches!(hk.kind, Kind::Toggle(_) | Kind::ToggleTick) {
                            hk.kind = match row {
                                1 => Kind::Toggle(Target::CoinDrop),
                                2 => Kind::ToggleTick,
                                _ => Kind::Toggle(Target::Clicker),
                            };
                            self.toggles.stop();
                        }
                    }
                    // The "Skill" combo sets
                    // its skill (Other: 0, then the Skill ID field).
                    HotkeysAction::BuffPreset(row) => {
                        if let Kind::DropUseBuff { skill } = &mut hk.kind {
                            *skill = eden_ui::game::hotkeys_window::BUFF_PRESETS
                                .get(row)
                                .map_or(0, |&(_, id)| id);
                        }
                    }
                    HotkeysAction::PetBehavior(row) => {
                        if let Kind::CommandPet { behavior } = &mut hk.kind {
                            *behavior = u32::try_from(row)
                                .ok()
                                .filter(|&b| b < eden_client::qol::pet_hotkey::AI_MODES)
                                .unwrap_or(eden_client::qol::pet_hotkey::FIGHT);
                        }
                    }
                    HotkeysAction::MoveType(on) => {
                        if let Kind::Move { to_target, .. } = &mut hk.kind {
                            *to_target = on;
                        }
                    }
                    // "Use By" Item / Slot.
                    HotkeysAction::UseBy(slot) => match &mut hk.kind {
                        Kind::UseItem { by_slot, .. } => *by_slot = slot,
                        // "Equip By".
                        Kind::EquipItem { by_item, .. } => *by_item = !slot,
                        _ => {}
                    },
                    // The "Actions" combo's row.
                    HotkeysAction::ActionRow(row) => {
                        if let Kind::Action { action } = &mut hk.kind {
                            *action = hotkeys::ACTIONS
                                .get(row)
                                .copied()
                                .unwrap_or(hotkeys::ACTION_CHEST);
                        }
                    }
                    HotkeysAction::Instance(row) => {
                        hk.instance = match row {
                            1 => Instance::Outpost,
                            2 => Instance::Explorable,
                            _ => Instance::Any,
                        };
                    }
                    HotkeysAction::Profession(p, on) => {
                        if let Some(slot) = hk.professions.get_mut(usize::from(p)) {
                            *slot = on;
                        }
                    }
                    HotkeysAction::Text(Field::Value, text) => set_value(hk, &text),
                    HotkeysAction::Text(Field::Part(k), text) => set_part(hk, k, &text),
                    HotkeysAction::Text(Field::Maps, text) => {
                        hk.maps = hotkeys::map_list(&text);
                    }
                    // `map_ids_exclude`.
                    HotkeysAction::Text(Field::MapsExclude, text) => {
                        hk.maps_exclude = hotkeys::map_list(&text);
                    }
                    // `player_names` (names only in the local file).
                    HotkeysAction::Text(Field::PlayerNames, text) => {
                        hk.player_names = hotkeys::name_list(&text);
                    }
                    // The NPC range gate's two numbers.
                    HotkeysAction::Text(Field::RangeDistance, text) => {
                        hk.in_range.0 = hotkeys::Real(
                            text.trim()
                                .parse::<f32>()
                                .ok()
                                .filter(|d| d.is_finite())
                                .unwrap_or(0.0),
                        );
                    }
                    HotkeysAction::Text(Field::RangeNpc, text) => {
                        hk.in_range.1 = text.trim().parse::<u32>().unwrap_or(0);
                    }
                    // `label` (one line, `MAX_TEXT` characters).
                    HotkeysAction::Text(Field::Label, text) => {
                        hk.label = text
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(hotkeys::MAX_TEXT)
                            .collect();
                    }
                    // The kind's `name`.
                    HotkeysAction::Text(Field::Name, text) if hk.kind.takes_name() => {
                        hk.name = text
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(hotkeys::MAX_TEXT)
                            .collect();
                    }
                    _ => return false,
                }
                true
            }
        }
    }
}
