//! GWToolbox's hotkeys in the world
//! (`eden_client::qol::hotkeys`) and its Hotkeys window
//! (`eden_ui::game::hotkeys_window`, `EdenPref::HotkeysWindow`).
//!
//! - **Keys**: [`WorldUi::qol_hotkey_key`] sees each key before the game's
//!   (`HotkeysWindow::WndProc`), not while a text field has the focus
//!   (`GetIsTyping`: the held keys are forgotten), and swallows a key-down a
//!   fired `block_gw` hotkey asks. While the window's capture is on, the
//!   keys pressed are the combo being set and reach nothing else.
//! - **The middle mouse button** is a key for the hotkeys alone
//!   ([`WorldUi::qol_middle_button`]), wherever the pointer is; the binds of
//!   Options > Control never see it.
//! - **Sends**: a fired hotkey's line goes through the chat's commands
//!   (`/dialog`, `/tick`, …), else out as the player's own chat line
//!   (`CtoS 100`); a use is `CtoS 126` for the first carried item of the
//!   model. Only on the player's key press — or, for the automatic
//!   triggers, only with `EdenPref::HotkeyAutoTriggers` on (off) and the
//!   hotkey's own trigger on (off). Every send is logged.
//! - **Not built**: the focus triggers fire nothing (no window focus reaches
//!   the world UI). `show_error_on_failure`'s lines (Equip Item, Use Item) and
//!   the Dialog / Move / Target trigger lines are shown.
//! - **The file**: `eden-hotkeys.txt` in Eden's local data (none in a test
//!   build), written on every change.
//!
//! Eden-original glue; the rules are `eden_client::qol::hotkeys`'.

use std::path::PathBuf;

use eden_client::chat::ChatTab;
use eden_client::eden_text::EdenText;
use eden_client::inventory::ItemOrder;
use eden_client::keybinds::names::KeyNames;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::equip_hotkey::EquipMatch;
use eden_client::qol::hotkeys::{self, Context, Fire, Hotkey, Instance, Kind, Matcher, message};
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::chat::SentLine;
#[cfg(test)]
use eden_ui::game::hotkeys_window::AddKind;
use eden_ui::game::hotkeys_window::{Flag, HotkeysAction, HotkeysWindow};
use eden_ui::game::list_window::Piece;
use eden_ui::game::{KeyEvent, Notify, Tree};

use super::super::{WorldRequest, WorldUi};

/// The file's name in Eden's local data.
const STORE_FILE: &str = "eden-hotkeys.txt";
/// The carried bags (`UseItemByModelId(id, 1, 4)`), as bag slots.
const CARRIED_BAGS: std::ops::Range<u8> = 0..4;

/// The hotkeys' state.
#[derive(Debug, Default)]
pub(crate) struct HotkeysHost {
    /// Loaded from the file (once).
    loaded: bool,
    /// The file did not read: it is kept as it is and not saved over until
    /// it reads or is gone.
    held: bool,
    list: Vec<Hotkey>,
    matcher: Matcher,
    window: Option<HotkeysWindow>,
    selected: Option<usize>,
    /// The keys pressed since the capture began; `None`: not capturing.
    capturing: Option<Vec<u8>>,
    /// The window's actions since the last frame.
    actions: Vec<HotkeysAction>,
    /// The instance and map last seen (a change into a loaded map is the
    /// map-change trigger).
    last_place: Option<(Option<Instance>, u32)>,
    /// `KeyNames` from the exe, once (`None` inside: not found).
    #[allow(clippy::option_option, reason = "not read yet / none / the names")]
    names: Option<Option<KeyNames>>,
    /// The file (in a test build only in the test's own directory, if set).
    #[allow(clippy::option_option, reason = "not read yet / no store / a store")]
    store: Option<Option<PathBuf>>,
    /// `DropUseBuff`'s casts waiting for the frame (the bar's cast
    /// needs the tree).
    drop_use: Vec<u32>,
    /// The `EquipItem` tries running (`ongoing`).
    equips: Vec<eden_client::qol::equip_hotkey::Try>,
    /// The items of [`Self::equips`] whose hotkey shows its failure.
    equip_errors: Vec<u32>,
    /// Their clock's epoch.
    epoch: Option<std::time::Instant>,
    /// `GWKey` presses waiting for the frame.
    action_keys: Vec<u16>,
    /// The `Toggle` Clicker / `CoinDrop` slot.
    toggles: eden_client::qol::toggle_hotkey::Toggles,
    /// The groups running (`HotkeyGroup::ongoing`), by index.
    groups_on: Vec<usize>,
    /// Shift is held while this frame's window actions apply (a Shift+Click
    /// on a group's Active box sets its members).
    shift: bool,
    /// The carried and equipped items' composed
    /// names, while an Equip Item by item is being edited
    /// ([`WorldUi::qol_hotkeys_equip_names`]).
    equip_names: std::collections::BTreeMap<u32, eden_client::ui_strings::WireHandle>,
}

impl HotkeysHost {
    /// The open window's Add buttons as wide as their labels
    /// (each frame with the resources).
    pub(crate) fn measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }
}

/// A hotkey's bag-slot error `text`, `%1` = `bag`, `%2` = `slot`.
fn bag_slot_line(text: EdenText, bag: u8, slot: u8, language: Language) -> String {
    message(text, &[&bag.to_string(), &slot.to_string()], language)
}

/// The list indices the window shows as rows: every hotkey whose groups
/// are all open.
fn visible_rows(list: &[Hotkey]) -> Vec<usize> {
    let mut closed: Option<u8> = None;
    let mut out = Vec::new();
    for (i, hk) in list.iter().enumerate() {
        if closed.is_some_and(|d| hk.depth > d) {
            continue;
        }
        closed = (hk.is_group() && !hk.open).then_some(hk.depth);
        out.push(i);
    }
    out
}

impl HotkeysHost {
    /// The list index of window row `row`.
    fn row_index(&self, row: usize) -> Option<usize> {
        visible_rows(&self.list).get(row).copied()
    }

    /// Hotkey `i` runs (`ongoing`): a running toggle or group.
    fn ongoing(&self, i: usize) -> bool {
        self.groups_on.contains(&i) || self.toggles.running().is_some_and(|(h, _)| h == i)
    }

    /// The list's indices moved: what names a hotkey by index stops.
    fn reindexed(&mut self) {
        self.toggles.stop();
        self.groups_on.clear();
    }

    /// The groups other than hotkey `i`, in list order (the group combo's
    /// rows after "(No Group)").
    fn other_groups(&self, i: usize) -> Vec<usize> {
        self.list
            .iter()
            .enumerate()
            .filter(|&(j, hk)| j != i && hk.is_group())
            .map(|(j, _)| j)
            .collect()
    }

    /// Hotkey `i`'s Active box set `on`: with Shift held, a group's
    /// members (theirs too) are set alike (`TBHotkey::Draw`'s `set_active`).
    /// Whether anything changed.
    fn set_active(&mut self, i: usize, on: bool) -> bool {
        let Some(group) = self.list.get(i).map(Hotkey::is_group) else {
            return false;
        };
        let end = if self.shift && group {
            hotkeys::subtree_end(&self.list, i)
        } else {
            i.saturating_add(1)
        };
        let mut changed = false;
        for hk in self.list.get_mut(i..end).into_iter().flatten() {
            changed |= hk.active != on;
            hk.active = on;
        }
        changed
    }

    /// Opens every group holding hotkey `i`, so its row shows.
    fn reveal(&mut self, i: usize) {
        let held: Vec<usize> = hotkeys::ancestors(&self.list, i).collect();
        for g in held {
            if let Some(hk) = self.list.get_mut(g) {
                hk.open = true;
            }
        }
    }

    /// The equip tries' clock, ms since the first call.
    fn now_ms(&mut self) -> u64 {
        let epoch = *self.epoch.get_or_insert_with(std::time::Instant::now);
        u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The window's notifies (`hud::on_notify`'s chain).
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            Some(action) => {
                self.actions.push(action);
                true
            }
            None => false,
        }
    }

    fn store(&mut self) -> Option<PathBuf> {
        self.store
            .get_or_insert_with(|| {
                if cfg!(any(test, feature = "test-support")) {
                    eden_base::account_store::test_root().map(|r| r.join(STORE_FILE))
                } else {
                    eden_base::profile::data_file(STORE_FILE)
                }
            })
            .clone()
    }

    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let Some(path) = self.store() else {
            return;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                eden_base::report(&format_args!(
                    "{}: {e}; kept as it is, not saved over",
                    path.display()
                ));
                eden_base::saved_file::name_held(&path);
                self.held = true;
                return;
            }
        };
        let (list, notes) = hotkeys::decode(&text);
        for note in notes {
            eden_base::report(&format_args!("{}: {note}; skipped", path.display()));
        }
        self.list = list;
    }

    fn save(&mut self) {
        let Some(path) = self.store() else {
            return;
        };
        if self.held {
            // Saved again once the held file is gone, or reads: then its
            // hotkeys come first and the ones made since follow them.
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    let (mut list, _) = hotkeys::decode(&text);
                    list.append(&mut self.list);
                    self.list = list;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return,
            }
            self.held = false;
        }
        // Through a synced temp file renamed over it: an interrupted write
        // keeps the old list.
        if let Err(e) = eden_client::setup::settings::write_atomic(
            &path,
            hotkeys::encode(&self.list).as_bytes(),
        ) {
            eden_base::report(&format_args!("{}: {e}", path.display()));
        }
    }

    /// Starts equipping `item`, anew when it was already being tried; with
    /// `show_error` its failure is said.
    fn start_equip(&mut self, item: u32, show_error: bool) {
        let now = self.now_ms();
        self.equips.retain(|t| t.item != item);
        self.equips
            .push(eden_client::qol::equip_hotkey::Try::start(item, now));
        self.equip_errors.retain(|&e| e != item);
        if show_error {
            self.equip_errors.push(item);
        }
    }
}

/// A switch's state.
const fn flag(hk: &Hotkey, f: Flag) -> bool {
    match f {
        Flag::Active => hk.active,
        Flag::BlockKey => hk.block_key,
        Flag::KeyUp => hk.key_up,
        Flag::Strict => hk.strict,
        Flag::BlockOthers => hk.block_others,
        Flag::OnExplorable => hk.on_explorable,
        Flag::OnOutpost => hk.on_outpost,
        Flag::OnPvp => hk.on_pvp_character,
        Flag::OnGainFocus => hk.on_gain_focus,
        Flag::OnLoseFocus => hk.on_lose_focus,
        Flag::DesktopMode => hk.desktop_mode,
        Flag::ControllerMode => hk.controller_mode,
        Flag::ShowMessage => hk.show_message,
        Flag::ShowError => hk.show_error,
    }
}

impl WorldUi {
    /// `CheckSetValidHotkeys`' inputs for the playing character.
    fn qol_hotkey_context(&self) -> Context {
        let instance = self.qol_outpost().map(|outpost| {
            if outpost {
                Instance::Outpost
            } else {
                Instance::Explorable
            }
        });
        let profession = self
            .own_hud_agent()
            .and_then(|a| self.party_host.professions_of(a))
            .map_or(0, |(primary, _)| primary);
        Context {
            instance,
            profession,
            map: self.alcohol.mission().unwrap_or(0),
            pvp_character: self.skills.template_context().0,
            // The played card's name, as a comparison key only.
            player: self
                .hud
                .reroll
                .roster
                .as_ref()
                .and_then(|p| p.roster.characters().get(p.index))
                .map_or(0, |c| c.name.name_key()),
            controller_mode: self.gamepad.gamepad_mode(),
        }
    }

    /// Hotkey `i`'s NPC range gate over the living
    /// NPCs (`32`'s NPC-tagged model id: its `player_number`) and their
    /// distance from the player (`hotkeys::in_range_of_npc`).
    fn qol_hotkey_in_range(&self, i: usize) -> bool {
        /// `32`'s NPC tag (`agent_model::NPC_CLASS_TAG`).
        const NPC_TAG: u32 = 0x2000_0000;
        let Some(gate) = self.hud.qol.hotkeys.list.get(i).map(|hk| hk.in_range) else {
            return false;
        };
        if gate.1 == 0 {
            return true;
        }
        let Some((me, _)) = self.targeting.own_origin() else {
            return false;
        };
        let npcs = self
            .name_context
            .identities
            .iter()
            .filter(|(_, id)| {
                matches!(id.kind, eden_client::world::AgentKind::Living)
                    && id.model_id & 0xF000_0000 == NPC_TAG
            })
            .filter_map(|(&agent, id)| {
                let at = self.targeting.position(agent)?;
                Some((id.model_id & 0xffff, (at[0] - me[0]).hypot(at[1] - me[1])))
            });
        hotkeys::in_range_of_npc(gate, npcs)
    }

    /// `TBHotkey::CanUse`: a map loaded, not observing, a character played.
    fn qol_hotkey_can_use(&self) -> bool {
        self.qol_outpost().is_some() && !self.observer() && self.own_hud_agent().is_some()
    }

    /// GWToolbox's hotkeys on one key event (`WndProc`); `true` when the key
    /// is taken (the capture, or a fired `block_gw` hotkey's key-down).
    pub(in crate::world_ui) fn qol_hotkey_key(
        &mut self,
        tree: &mut Tree,
        key: &KeyEvent,
        ui_key: Option<u8>,
    ) -> bool {
        let Some(code) = ui_key else {
            return false;
        };
        // No hotkey fires while a settings import is up (`eden_feeds::share_host`).
        if self.share.import_open() {
            return false;
        }
        let host = &mut self.hud.qol.hotkeys;
        if let Some(captured) = host.capturing.as_mut() {
            if key.pressed && !captured.contains(&code) && captured.len() < hotkeys::MAX_KEYS {
                captured.push(code);
            }
            return true;
        }
        if tree.key_focus().is_some() {
            host.matcher.release_all();
            return false;
        }
        host.load();
        if host.list.is_empty() {
            return false;
        }
        let at = self.qol_hotkey_context();
        let host = &mut self.hud.qol.hotkeys;
        let result = host.matcher.key(&host.list, &at, code, key.pressed);
        if !self.qol_hotkey_can_use() {
            return false;
        }
        for i in result.fired {
            self.qol_hotkey_toggle(i, "key");
        }
        result.block
    }

    /// The middle mouse button in `events`, before anyone else reads them, as
    /// the hotkeys' key (`WndProc`'s `WM_MBUTTONDOWN` / `WM_MBUTTONUP`): an
    /// event they take goes no further. None while `typing` in an egui field;
    /// then, and when the window loses the focus, no release need come, so the
    /// held keys are forgotten.
    pub fn qol_middle_button(
        &mut self,
        tree: &mut Tree,
        events: &mut Vec<egui::Event>,
        typing: bool,
    ) {
        events.retain(|event| {
            let &egui::Event::PointerButton {
                button: egui::PointerButton::Middle,
                pressed,
                ..
            } = event
            else {
                if matches!(event, egui::Event::WindowFocused(false)) {
                    self.hud.qol.hotkeys.matcher.release_all();
                }
                return true;
            };
            if typing {
                self.hud.qol.hotkeys.matcher.release_all();
                return true;
            }
            let code = hotkeys::MIDDLE_BUTTON;
            let key = KeyEvent {
                key: eden_ui::game::UiKey::Other(u32::from(code)),
                pressed,
                repeat: false,
                mods: eden_ui::game::Modifiers::default(),
            };
            !self.qol_hotkey_key(tree, &key, Some(code))
        });
    }

    /// `TBHotkey::Toggle` (a key press, Run): a group's
    /// `HotkeyGroup::Toggle` over its members ([`hotkeys::group_toggle`]),
    /// any other hotkey's action.
    fn qol_hotkey_toggle(&mut self, i: usize, why: &str) {
        let host = &self.hud.qol.hotkeys;
        if !host.list.get(i).is_some_and(Hotkey::is_group) {
            self.qol_hotkey_fire(i, why);
            return;
        }
        let ongoing = host.groups_on.contains(&i);
        let members = hotkeys::group_toggle(&host.list, i, ongoing, |m| host.ongoing(m));
        tracing::info!(
            hotkey = i,
            why,
            ongoing,
            members = members.len(),
            "hotkey: group toggle"
        );
        for &m in &members {
            self.qol_hotkey_toggle(m, why);
        }
        let host = &mut self.hud.qol.hotkeys;
        host.groups_on.retain(|&g| g != i);
        if !ongoing && members.iter().any(|&m| host.ongoing(m)) {
            host.groups_on.push(i);
        }
    }

    /// Hotkey `i`'s action (`Execute`), logged with `why`.
    #[allow(clippy::too_many_lines, reason = "one dispatch over every hotkey kind")]
    fn qol_hotkey_fire(&mut self, i: usize, why: &str) {
        let Some(fire) = self.hud.qol.hotkeys.list.get(i).map(|hk| hk.kind.fire()) else {
            return;
        };
        // `CanUse`'s `IsInRangeOfNPC`.
        if !self.qol_hotkey_in_range(i) {
            tracing::info!(hotkey = i, "hotkey: not in range of its NPC");
            return;
        }
        let language = self.chat_language();
        // `shown` (`HotkeySendChat::Execute` 106-108): a `/` line is shown
        // first when "Display message when triggered" is on. `kind_name`:
        // the kind's name, for its lines. `flash`: Dialog / Target flash once
        // sent; Move once it walks (below).
        let (shown, show_message, show_error, kind_name, flash) =
            self.hud.qol.hotkeys.list.get(i).map_or_default(|hk| {
                let shown = match &hk.kind {
                    Kind::SendChat {
                        channel: '/',
                        message,
                    } if hk.show_message => Some(format!("/{message}")),
                    _ => None,
                };
                let flash = hk
                    .show_message
                    .then(|| hk.kind.trigger_message(&hk.name, language))
                    .flatten();
                let name = hk.name.clone();
                (shown, hk.show_message, hk.show_error, name, flash)
            });
        if let Some(line) = shown {
            self.cmd_text(&line);
        }
        let (flash_now, flash_move) = match fire {
            Fire::Move { .. } => (None, flash),
            _ => (flash, None),
        };
        if let Some(line) = flash_now {
            self.cmd_text(&line);
        }
        match fire {
            Fire::Line(typed) => {
                tracing::info!(hotkey = i, why, "hotkey: chat line");
                if self.timers_command(&typed)
                    || self.dialog_command(&typed)
                    || self.qol_command(&typed)
                    || self.chat_command(&typed)
                {
                    return;
                }
                let line = SentLine {
                    tab: ChatTab::All,
                    typed,
                    name: Vec::new(),
                };
                if let Some((agent, text)) =
                    eden_feeds::chat_feed::compose_line(&line, self.selected)
                {
                    let text = self.qol_whisper(text);
                    self.requests.push(WorldRequest::Chat { agent, text });
                }
            }
            Fire::UseModel(model) => {
                let item = CARRIED_BAGS
                    .flat_map(|bag| self.inventory_host.bag_contents(bag).0)
                    .find(|&id| {
                        self.inventory_host
                            .item(id)
                            .and_then(|it| it.high.as_ref())
                            .is_some_and(|h| h.model_id == model)
                    });
                if let Some(item) = item {
                    tracing::info!(hotkey = i, why, model, "hotkey: CtoS 126 UseItem");
                    self.requests
                        .push(WorldRequest::Item(ItemOrder::Use { item }));
                } else {
                    tracing::info!(hotkey = i, model, "hotkey: no carried item of the model");
                    // `HotkeyUseItem.cpp` 110-115: by its name when set.
                    if show_error {
                        let line = if kind_name.is_empty() {
                            let model = model.to_string();
                            message(EdenText::HotkeysMsgItemNotFound, &[&model], language)
                        } else {
                            message(EdenText::HotkeysMsgNamedNotFound, &[&kind_name], language)
                        };
                        self.cmd_text(&line);
                    }
                }
            }
            // `HotkeyUseItem::Execute` by slot
            // (`HotkeyUseItem.cpp` 81-101, its errors in the UI's language).
            Fire::UseSlot { bag, slot } => {
                use eden_client::qol::equip_hotkey as equip;
                if !equip::BAGS.contains(&bag) || !equip::SLOTS.contains(&slot) {
                    tracing::info!(hotkey = i, bag, slot, "hotkey: invalid bag slot");
                    if show_error {
                        let text = EdenText::HotkeysMsgInvalidSlot;
                        self.cmd_text(&bag_slot_line(text, bag, slot, language));
                    }
                    return;
                }
                let item = self
                    .inventory_host
                    .bag_slot_item(bag.saturating_sub(1), usize::from(slot.saturating_sub(1)));
                let Some(item) = item else {
                    tracing::info!(hotkey = i, bag, slot, "hotkey: no item in bag slot");
                    if show_error {
                        let text = EdenText::HotkeysMsgNoItemInSlot;
                        self.cmd_text(&bag_slot_line(text, bag, slot, language));
                    }
                    return;
                };
                tracing::info!(hotkey = i, why, bag, slot, "hotkey: CtoS 126 UseItem");
                self.requests
                    .push(WorldRequest::Item(ItemOrder::Use { item }));
            }
            // `HotkeyAction` `DropGoldCoin`: one coin,
            // only in an explorable area (`isExplorable()`).
            Fire::DropGold => {
                if self.qol_outpost() == Some(false) {
                    tracing::info!(hotkey = i, why, "hotkey: CtoS 47 drop gold 1");
                    self.requests
                        .push(WorldRequest::Item(ItemOrder::DropGold { amount: 1 }));
                }
            }
            // `HotkeyDropUseBuff::Execute`: the player's buff of the
            // skill dropped (`CtoS 41`), else its slot cast at the frame.
            Fire::DropUseBuff(skill) => {
                let buff = self.party_host.controlled().and_then(|me| {
                    self.effect_host
                        .buffs_of(me)
                        .into_iter()
                        .find(|b| b.skill == skill)
                });
                if let Some(b) = buff {
                    tracing::info!(
                        hotkey = i,
                        why,
                        buff = b.buff_id,
                        "hotkey: CtoS 41 drop buff"
                    );
                    self.requests
                        .push(WorldRequest::Item(ItemOrder::CancelBuff {
                            buff_id: b.buff_id,
                        }));
                } else {
                    self.hud.qol.hotkeys.drop_use.push(skill);
                }
            }
            // `HotkeyFlagHero::Execute` with the player's
            // place and the selected living agent's (not the player's own),
            // handed to the maps HUD (`take_flag_hotkeys`).
            Fire::FlagHero {
                hero,
                degree,
                distance,
            } => {
                let Some((player, facing)) = self.targeting.own_origin() else {
                    return;
                };
                let own = self.targeting.own();
                let target = self
                    .selected
                    .filter(|&s| Some(s) != own)
                    .and_then(|s| self.targeting.living(s))
                    .map(|(_, pos)| pos);
                tracing::info!(hotkey = i, why, hero, "hotkey: flag hero");
                self.flag_hotkeys.push(eden_base::world_types::FlagHotkey {
                    hero,
                    degree: degree.0,
                    distance: distance.0,
                    player,
                    facing,
                    target,
                });
            }
            // `HotkeyEquipItem::Execute` by slot, step 1.
            // `FindMatchingItem` over the
            // equipped bag, then Backpack … Equipment Pack; then step 1.
            Fire::EquipMatch(m) => {
                use eden_client::qol::equip_hotkey as equip;
                let found = self.qol_equip_candidates(true).into_iter().find(|&id| {
                    self.qol_equip_attributes(id)
                        .is_some_and(|a| m.check(a.model_id, a.name_hash, &a.mods))
                });
                let equippable = found
                    .and_then(|id| self.inventory_host.item(id))
                    .is_some_and(|it| equip::equippable(it.data.item_type));
                let Some(item) = found.filter(|_| equippable) else {
                    tracing::info!(hotkey = i, model = m.model_id, "hotkey: no matching item");
                    // `HotkeyEquipItem.cpp` 311.
                    if show_error {
                        self.cmd_text(&message(EdenText::HotkeysMsgNoEquippable, &[], language));
                    }
                    return;
                };
                self.hud.qol.hotkeys.start_equip(item, show_error);
            }
            Fire::EquipSlot { bag, slot } => {
                use eden_client::qol::equip_hotkey as equip;
                if !equip::BAGS.contains(&bag) || !equip::SLOTS.contains(&slot) {
                    tracing::info!(hotkey = i, bag, slot, "hotkey: invalid bag slot");
                    // `HotkeyEquipItem.cpp` 290.
                    if show_error {
                        let text = EdenText::HotkeysMsgInvalidSlot;
                        self.cmd_text(&bag_slot_line(text, bag, slot, language));
                    }
                    return;
                }
                let item = self
                    .inventory_host
                    .bag_slot_item(bag.saturating_sub(1), usize::from(slot.saturating_sub(1)));
                let equippable = item
                    .and_then(|id| self.inventory_host.item(id))
                    .is_some_and(|it| equip::equippable(it.data.item_type));
                let Some(item) = item.filter(|_| equippable) else {
                    tracing::info!(
                        hotkey = i,
                        bag,
                        slot,
                        "hotkey: no equippable item in bag slot"
                    );
                    // `HotkeyEquipItem.cpp` 317.
                    if show_error {
                        let text = EdenText::HotkeysMsgNoEquippableInSlot;
                        self.cmd_text(&bag_slot_line(text, bag, slot, language));
                    }
                    return;
                };
                self.hud.qol.hotkeys.start_equip(item, show_error);
            }
            // `HotkeyGWKey::Execute`'s `Keypress(action)`, as
            // the bound key's press, at the frame (it needs the tree).
            Fire::UiKey(action) => {
                tracing::info!(hotkey = i, why, action, "hotkey: client key action");
                self.hud.qol.hotkeys.action_keys.push(action);
            }
            // `HotkeyMove::Execute`: the location, or the
            // selection's place; the walk goes through the agent view.
            Fire::Move {
                to_target,
                at,
                range,
                from,
            } => {
                let Some((me, _)) = self.targeting.own_origin() else {
                    return;
                };
                let to = if to_target {
                    let Some(pos) = self.selected.and_then(|s| self.targeting.position(s)) else {
                        tracing::info!(hotkey = i, "hotkey: move to target, no target");
                        return;
                    };
                    pos
                } else {
                    [at[0].0, at[1].0]
                };
                if let Some(dest) = hotkeys::move_point(me, to, range.0, from.0) {
                    tracing::info!(hotkey = i, why, x = dest[0], y = dest[1], "hotkey: move");
                    self.move_hotkeys.push(dest);
                    if let Some(line) = flash_move {
                        self.cmd_text(&line);
                    }
                } else {
                    tracing::info!(hotkey = i, "hotkey: move out of range");
                }
            }
            // `HotkeyCommandPet::Execute` (`SetPetBehavior`):
            // `CtoS 22` then `CtoS 21`, each only when it changes the pet.
            // `HotkeyToggle::Toggle` (each target behind its
            // own switch, off).
            Fire::Toggle(target) => {
                let allowed = self.qol_toggle_allowed();
                if let Some(on) = self.hud.qol.hotkeys.toggles.toggle(i, target, allowed) {
                    tracing::info!(hotkey = i, why, ?target, on, "hotkey: toggle");
                    // `HotkeyToggle` flashes only with the switch on.
                    if show_message {
                        self.qol_toggle_flash(target, on);
                    }
                } else {
                    tracing::info!(
                        hotkey = i,
                        ?target,
                        "hotkey: toggle switched off in Options"
                    );
                }
            }
            // `HotkeyGroup::Execute` (a map or focus trigger): nothing.
            Fire::Group => tracing::debug!(hotkey = i, why, "hotkey: a group's execute"),
            Fire::CommandPet(behavior) => {
                use eden_client::game_order::GameOrder;
                use eden_client::qol::pet_hotkey::{self as pet, PetOrder};
                let me = self.party_host.controlled();
                // The pet panel's button takes any selection (the active selection).
                let pet_of = me.and_then(|m| self.qol_pet_of(m));
                let orders = pet::orders(pet_of, behavior, self.selected);
                tracing::info!(
                    hotkey = i,
                    why,
                    behavior,
                    orders = orders.len(),
                    "hotkey: command pet"
                );
                for order in orders {
                    let command = match order {
                        PetOrder::Target { agent, target } => {
                            GameOrder::CommandAiPriorityTarget { agent, target }
                        }
                        PetOrder::Mode { agent, mode } => GameOrder::CommandAiMode { agent, mode },
                    };
                    self.requests.push(WorldRequest::game(command));
                }
            }
        }
    }

    /// The switches over the automatic `Toggle` targets.
    fn qol_toggle_allowed(&self) -> eden_client::qol::toggle_hotkey::Allowed {
        let prefs = self.options.prefs();
        eden_client::qol::toggle_hotkey::Allowed {
            clicker: prefs.get(PrefId::Eden(EdenPref::HotkeyClicker)) != 0,
            coin_drop: prefs.get(PrefId::Eden(EdenPref::HotkeyCoinDrop)) != 0,
        }
    }

    /// `HotkeyToggle::Toggle`'s flash line.
    fn qol_toggle_flash(&mut self, target: eden_client::qol::toggle_hotkey::Target, on: bool) {
        use eden_client::eden_text::EdenText;
        use eden_client::qol::toggle_hotkey::Target;
        let text = match (target, on) {
            (Target::Clicker, true) => EdenText::QolClickerOn,
            (Target::Clicker, false) => EdenText::QolClickerOff,
            (Target::CoinDrop, true) => EdenText::QolCoinDropOn,
            (Target::CoinDrop, false) => EdenText::QolCoinDropOff,
        };
        self.cmd_line(text);
    }

    /// The running `Toggle`'s `Execute`, once per frame: the
    /// Clicker's click goes to the map view's input
    /// ([`WorldUi::take_clicker_clicks`]), `CoinDrop`'s `CtoS 47 {1}`.
    fn qol_hotkey_toggles(&mut self, tree: &Tree) {
        use eden_client::qol::toggle_hotkey::{Act, Facts};
        if self.hud.qol.hotkeys.toggles.running().is_none() {
            return;
        }
        let allowed = self.qol_toggle_allowed();
        let facts = Facts {
            typing: tree.key_focus().is_some(),
            can_use: self.qol_hotkey_can_use(),
            explorable: self.qol_outpost() == Some(false),
            clicker_ms: self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::HotkeyClickerDelay)),
        };
        let host = &mut self.hud.qol.hotkeys;
        let now = host.now_ms();
        match host.toggles.step(now, facts, allowed) {
            Some(Act::Click) => self.clicker_clicks = self.clicker_clicks.saturating_add(1),
            Some(Act::DropGold) => {
                tracing::debug!("hotkey: coin drop, CtoS 47 {{1}}");
                self.requests
                    .push(WorldRequest::Item(ItemOrder::DropGold { amount: 1 }));
            }
            Some(Act::Stopped(target)) => self.qol_toggle_flash(target, false),
            None => {}
        }
    }

    /// The Clicker's clicks fed since the last call; the map view
    /// gives each as a press and release (`WM_LBUTTONUP` clears the
    /// Clicker's `processing`).
    pub fn take_clicker_clicks(&mut self) -> u32 {
        let n = std::mem::take(&mut self.clicker_clicks);
        if n > 0 {
            self.hud.qol.hotkeys.toggles.mouse_up();
        }
        n
    }

    /// The `GWKey` hotkeys' presses, through the game view's
    /// key path ([`WorldUi::key_action`]).
    fn qol_hotkey_game_keys(&mut self, tree: &mut Tree) {
        for action in std::mem::take(&mut self.hud.qol.hotkeys.action_keys) {
            let took = self.key_action(tree, action, false, false);
            tracing::debug!(action, took, "hotkey: key action dispatched");
        }
    }

    /// Steps 2–4 of every running `EquipItem` (`ongoing`),
    /// once per frame; an equip goes as `CtoS 48`.
    fn qol_hotkey_equips(&mut self) {
        use eden_client::qol::equip_hotkey::{self as equip, Facts, Step};
        let tries = std::mem::take(&mut self.hud.qol.hotkeys.equips);
        let now = self.hud.qol.hotkeys.now_ms();
        let own = self.targeting.own();
        let equipped = self.inventory_host.equipped_items();
        let mut keep = Vec::new();
        for mut t in tries {
            let facts = Facts {
                item_ok: self
                    .inventory_host
                    .item(t.item)
                    .is_some_and(|it| equip::equippable(it.data.item_type)),
                equipped: equipped.contains(&t.item),
                alive: own.is_some() && !self.targeting.own_dead(),
                casting: own.is_some_and(|a| self.hud.casts.current(a).is_some()),
                model_state: self.own_model_state,
            };
            match t.step(now, facts) {
                Step::Wait => keep.push(t),
                Step::Equip(item) => {
                    tracing::info!(item, "hotkey: CtoS 48 equip");
                    self.requests
                        .push(WorldRequest::Item(ItemOrder::Equip { item }));
                }
                // `Move(p->pos)`: a walk to where the player stands.
                Step::Move => {
                    if let Some((pos, _)) = self.targeting.own_origin() {
                        tracing::info!(item = t.item, "hotkey: equip, move to clear the action");
                        self.move_hotkeys.push(pos);
                    }
                }
                Step::Done => {}
                Step::Failed(why) => {
                    tracing::info!(item = t.item, ?why, "hotkey: equip failed");
                    // `show_error_on_failure`'s `Log::Error`.
                    if self.hud.qol.hotkeys.equip_errors.contains(&t.item) {
                        let language = self.chat_language();
                        self.cmd_text(&message(why, &[], language));
                    }
                }
            }
        }
        let host = &mut self.hud.qol.hotkeys;
        host.equip_errors
            .retain(|e| keep.iter().any(|t| t.item == *e));
        host.equips = keep;
    }

    /// `DropUseBuff`'s use half (`GetSkillSlot(id)`, then `UseSkill(slot)`
    /// when its `recharge == 0`), through the bar's own cast at the selection.
    fn qol_hotkey_drop_use(&mut self, tree: &mut Tree) {
        use eden_client::qol::use_skill::BarSlot;
        for skill in std::mem::take(&mut self.hud.qol.hotkeys.drop_use) {
            let slot = (0..8u8).find(|&hk| {
                matches!(self.skill_host.use_skill_slot(hk), Some(BarSlot::Known(f)) if f.skill == skill)
            });
            let Some(hk) = slot else {
                tracing::info!(skill, "hotkey: the skill is not on the bar");
                continue;
            };
            let ready = matches!(
                self.skill_host.use_skill_slot(hk),
                Some(BarSlot::Known(f)) if f.recharge_ms == 0
            );
            if !ready {
                continue;
            }
            if let Some(command) = self.skill_host.use_skill_cast(tree, hk, self.selected) {
                tracing::info!(skill, slot = hk, "hotkey: slot cast (DropUseBuff)");
                self.push_skill(command);
            }
        }
    }

    /// One frame: the window by its switch, its actions, the map-change
    /// triggers (only with `EdenPref::HotkeyAutoTriggers` on).
    pub(in crate::world_ui) fn qol_hotkeys_frame(&mut self, tree: &mut Tree) {
        self.hud.qol.hotkeys.load();
        // The automatic triggers and the window's actions wait while a
        // settings import is up (`eden_feeds::share_host`).
        if self.share.import_open() {
            return;
        }
        let prefs = self.options.prefs();
        let shown = prefs.get(PrefId::Eden(EdenPref::HotkeysWindow)) != 0;
        let automatic = prefs.get(PrefId::Eden(EdenPref::HotkeyAutoTriggers)) != 0;
        let actions = std::mem::take(&mut self.hud.qol.hotkeys.actions);
        self.hud.qol.hotkeys.shift = self.held_mods.shift_held();
        let mut changed = false;
        for action in actions {
            if action == HotkeysAction::Closed {
                self.options
                    .set_pref(PrefId::Eden(EdenPref::HotkeysWindow), 0);
                continue;
            }
            // Run (`TBHotkey::Toggle`) fires it now.
            let run = match action {
                HotkeysAction::Run => self.hud.qol.hotkeys.selected,
                HotkeysAction::RunRow(row) => self.hud.qol.hotkeys.row_index(row),
                _ => None,
            };
            if matches!(action, HotkeysAction::Run | HotkeysAction::RunRow(_)) {
                if let Some(i) = run {
                    self.qol_hotkey_toggle(i, "run");
                }
                continue;
            }
            // The picked item's attributes
            // (`item_attributes.set(*ai)`).
            if let HotkeysAction::EquipPick(id) = action {
                let picked = self.qol_equip_match(id);
                let host = &mut self.hud.qol.hotkeys;
                if let (Some(m), Some(hk)) =
                    (picked, host.selected.and_then(|i| host.list.get_mut(i)))
                    && let Kind::EquipItem { item, .. } = &mut hk.kind
                {
                    *item = m;
                    changed = true;
                }
                continue;
            }
            changed |= self.hud.qol.hotkeys.apply(action);
        }
        let host = &mut self.hud.qol.hotkeys;
        if changed {
            host.save();
        }
        let shown = shown
            && self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::HotkeysWindow))
                != 0;
        match (shown, host.window.is_some()) {
            (true, _) => {
                let mut view = host.view();
                // The picker's rows and the chosen
                // item's name.
                let (items, chosen) = self.qol_equip_view();
                view.equip_items = items;
                if let Some((_, e)) = view.selected.as_mut() {
                    e.equip_name = chosen;
                }
                let host = &mut self.hud.qol.hotkeys;
                // The two header switches.
                let prefs = self.options.prefs();
                view.header = [
                    EdenPref::HotkeysActiveInHeader,
                    EdenPref::HotkeysRunInHeader,
                ]
                .map(|p| prefs.get(PrefId::Eden(p)) != 0);
                match host.window.as_mut() {
                    Some(w) => w.update(tree, &view),
                    None => host.window = Some(HotkeysWindow::open(tree, &view)),
                }
            }
            (false, true) => {
                if let Some(w) = host.window.take() {
                    w.close(tree);
                }
                host.capturing = None;
            }
            (false, false) => {}
        }
        // `OnMapChanged`: once per map entered.
        let at = self.qol_hotkey_context();
        let place = (at.instance, at.map);
        let host = &mut self.hud.qol.hotkeys;
        let entered = at.instance.is_some() && host.last_place != Some(place);
        // A map counts as entered once hotkeys can run there: a map whose
        // kind arrives before the controlled agent still fires.
        let can_use = self.qol_hotkey_can_use();
        if !entered || can_use {
            self.hud.qol.hotkeys.last_place = Some(place);
        }
        if entered && can_use {
            let fired = Matcher::map_entered(&self.hud.qol.hotkeys.list, &at, automatic);
            for i in fired {
                self.qol_hotkey_fire(i, "map change (automatic)");
            }
        }
        self.qol_hotkey_drop_use(tree);
        self.qol_hotkey_equips();
        self.qol_hotkey_game_keys(tree);
        self.qol_hotkey_toggles(tree);
    }

    /// The hotkeys, for the tests.
    #[cfg(test)]
    pub(in crate::world_ui) fn qol_hotkeys_set(&mut self, list: Vec<Hotkey>) {
        let host = &mut self.hud.qol.hotkeys;
        host.loaded = true;
        host.list = list;
    }
}

impl WorldUi {
    /// The items an Equip Item by item looks at
    /// (`FindMatchingItem`'s order): the equipped bag (with `equipped`),
    /// then Backpack … Equipment Pack.
    fn qol_equip_candidates(&self, equipped: bool) -> Vec<u32> {
        let mut out = if equipped {
            self.inventory_host.equipped_items()
        } else {
            Vec::new()
        };
        for bag in EQUIP_BAGS {
            out.extend(self.inventory_host.bag_contents(bag).0);
        }
        out
    }

    /// Item `id`'s attributes (`HotkeyEquipItemAttributes(item)`): its
    /// model id, its base name's hash and its mod words; `None` without
    /// high detail.
    fn qol_equip_attributes(&self, id: u32) -> Option<EquipMatch> {
        let high = self.inventory_host.item(id)?.high.as_ref()?;
        Some(EquipMatch {
            model_id: high.model_id,
            name_hash: high
                .name
                .as_ref()
                .map_or(0, eden_client::ui_strings::WireText::enc_name_hash),
            mods: high
                .codes
                .iter()
                .copied()
                .take(eden_client::qol::equip_hotkey::MAX_MODS)
                .collect(),
        })
    }

    /// The picked item's match, if it is still carried and equippable.
    fn qol_equip_match(&self, id: u32) -> Option<EquipMatch> {
        let it = self.inventory_host.item(id)?;
        eden_client::qol::equip_hotkey::equippable(it.data.item_type)
            .then(|| self.qol_equip_attributes(id))
            .flatten()
    }

    /// Whether the selected hotkey is an Equip Item by item (the picker and
    /// its names are wanted).
    fn qol_equip_editing(&self) -> Option<&EquipMatch> {
        let host = &self.hud.qol.hotkeys;
        host.window.as_ref()?;
        match &host.list.get(host.selected?)?.kind {
            Kind::EquipItem {
                by_item: true,
                item,
                ..
            } => Some(item),
            _ => None,
        }
    }

    /// The picker's rows (each bag's equippable items with a composed name)
    /// and the chosen item's name (the first carried or equipped item its
    /// match accepts; none: "No item chosen").
    fn qol_equip_view(&self) -> (EquipPickerRows, Vec<Piece>) {
        let Some(chosen) = self.qol_equip_editing().cloned() else {
            return (Vec::new(), Vec::new());
        };
        let names = &self.hud.qol.hotkeys.equip_names;
        let mut rows = Vec::new();
        for (bag, label) in EQUIP_BAGS.zip(EQUIP_BAG_NAMES) {
            let list: Vec<(u32, StringKey)> = self
                .inventory_host
                .bag_contents(bag)
                .0
                .into_iter()
                .filter(|&id| self.qol_equip_match(id).is_some())
                .filter_map(|id| Some((id, StringKey::Wire(*names.get(&id)?))))
                .collect();
            if !list.is_empty() {
                rows.push((label, list));
            }
        }
        let name = (chosen.model_id != 0)
            .then(|| {
                self.qol_equip_candidates(true).into_iter().find(|&id| {
                    self.qol_equip_attributes(id)
                        .is_some_and(|a| chosen.check(a.model_id, a.name_hash, &a.mods))
                })
            })
            .flatten()
            .and_then(|id| names.get(&id))
            .map_or_else(
                || {
                    if chosen.model_id == 0 {
                        Vec::new()
                    } else {
                        vec![Piece::Plain(format!("#{}", chosen.model_id))]
                    }
                },
                |&h| vec![Piece::Key(StringKey::Wire(h))],
            );
        (rows, name)
    }

    /// Each frame with the string service: while
    /// an Equip Item by item is edited, every carried and equipped item's
    /// composed name (the item's coded name `(item, 0, 0)`) is handed to the
    /// service once; the rest are released.
    pub(in crate::world_ui) fn qol_hotkeys_equip_names(
        &mut self,
        service: &mut eden_client::ui_strings::StringService,
    ) {
        let wanted = if self.qol_equip_editing().is_some() {
            self.qol_equip_candidates(true)
        } else {
            Vec::new()
        };
        let names = &mut self.hud.qol.hotkeys.equip_names;
        names.retain(|id, h| {
            let keep = wanted.contains(id);
            if !keep {
                service.release(*h);
            }
            keep
        });
        for id in wanted {
            if names.contains_key(&id) {
                continue;
            }
            if let Some(name) = self.inventory_host.item_name(id, 0) {
                names.insert(id, service.submit_wire(name));
            }
        }
    }
}

/// Backpack … Equipment Pack as bag slots.
const EQUIP_BAGS: std::ops::RangeInclusive<u8> = 0..=4;
/// Their names in the picker (GWToolbox's `bags[1..6]`).
const EQUIP_BAG_NAMES: [EdenText; 5] = [
    EdenText::AccountInvBagBackpack,
    EdenText::AccountInvBagBeltPouch,
    EdenText::AccountInvBagBag1,
    EdenText::AccountInvBagBag2,
    EdenText::AccountInvBagEquipmentPack,
];

/// The `hud_qol_hotkeys` shot page: the window over **invented** hotkeys,
/// row `selected` selected (key names from the exe when `EDEN_GAME_DAT` names
/// one); with an Action, a Use Item by slot and an open group of two.
pub(super) fn shot_window(tree: &mut Tree, selected: usize) -> HotkeysWindow {
    let mut greet = Hotkey::new(Kind::SendChat {
        channel: '#',
        message: "Ready to go".to_owned(),
    });
    greet.set_combo([0x11, 0x46]);
    greet.block_key = true;
    greet.instance = Instance::Outpost;
    greet.maps = vec![55, 248];
    greet.professions[3] = true;
    let mut item = Hotkey::new(Kind::UseItem {
        model_id: 6370,
        by_slot: false,
        bag: 0,
        slot: 0,
    });
    item.set_combo([0x47]);
    let mut dialog = Hotkey::new(Kind::Dialog { id: 0x84 });
    dialog.set_combo([0x48]);
    dialog.depth = 1;
    let mut tick = Hotkey::new(Kind::ToggleTick);
    tick.depth = 1;
    // An open group holding the dialog and the tick.
    let mut group = Hotkey::new(Kind::Group);
    "Farm".clone_into(&mut group.label);
    group.open = true;
    group.set_combo([0x4C]);
    let mut action = Hotkey::new(Kind::Action {
        action: hotkeys::ACTION_TITLE,
    });
    action.set_combo([0x49]);
    let mut slot = Hotkey::new(Kind::UseItem {
        model_id: 0,
        by_slot: true,
        bag: 1,
        slot: 3,
    });
    slot.set_combo([0x4A]);
    // By item, with an **invented** picker
    // (Eden's Armory tree headers stand in for item names).
    let mut equip = Hotkey::new(Kind::EquipItem {
        by_item: true,
        bag: 0,
        slot: 0,
        item: EquipMatch {
            model_id: 9528,
            name_hash: 1,
            mods: Vec::new(),
        },
    });
    equip.set_combo([0x4B]);
    let mut host = HotkeysHost {
        loaded: true,
        list: vec![greet, group, dialog, tick, item, action, slot, equip],
        selected: Some(selected),
        // The group runs: its Run reads "Stop".
        groups_on: vec![1],
        ..HotkeysHost::default()
    };
    let mut view = host.view();
    let stand_in = |text, n| StringKey::Eden { text, num: Some(n) };
    view.equip_items = vec![
        (
            EdenText::AccountInvBagBackpack,
            vec![
                (1, stand_in(EdenText::ArmorySwordsCount, 1)),
                (2, stand_in(EdenText::ArmoryShieldsCount, 2)),
            ],
        ),
        (
            EdenText::AccountInvBagEquipmentPack,
            vec![(3, stand_in(EdenText::ArmoryBowsCount, 3))],
        ),
    ];
    if let Some((_, e)) = view.selected.as_mut() {
        e.equip_name = vec![Piece::Key(stand_in(EdenText::ArmoryShieldsCount, 2))];
    }
    HotkeysWindow::open(tree, &view)
}

/// The equip picker's rows: each bag's name and its equippable items (id, composed name).
type EquipPickerRows = Vec<(EdenText, Vec<(u32, StringKey)>)>;

mod editor;
#[cfg(test)]
mod tests;
