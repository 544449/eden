//! The `PvP` equipment window's host (`eden_ui::game::pvp_item`): the
//! catalogue (`eden_client::pvp_catalogue`, read from the game executable beside the
//! archive on first open), the account state it filters by, and its two
//! sends.
//!
//! - The window asks for the equipment spec as it opens (`CtoS 133`):
//!   [`PvpHost::toggle`].
//! - The spec is in (`StoC 348`), Create may enable; the unlocks are in
//!   (`StoC 27`, `UnlockBits`); the `PvP` chapter mask (`StoC 380`, value 2):
//!   [`PvpHost::pump`].
//! - Create clicked and confirmed (the create info from the active tab, the
//!   two modals, then `CtoS 134` and Create disabled), and a base item pick
//!   re-filtering the upgrade lists: [`PvpHost::on_notify`].
//!
//! The portraits pick whose equipment is made
//! (an agent change: that agent's inventory's spec is asked,
//! assumed; a hero's lists filter by its profession; the note shows instead of
//! the check); the dye strip's pick goes to the active tab and every later one
//! and Create sends its colour; each row's stat lines and the upgrade lists'
//! captions are composed beside the names.
//!
//! Assumed (the window's module docs list the UI's): each tab starts selected
//! on the agent's `PvP` equipment ([`PvpHost::pump`]); a tab switch shows it.
//! The window opens on the held weapon's tab
//! ([`PvpHost::set_page_from_equipment`]). The Items list's first row is the
//! slot's equipped item ("(none)" without one), and the spec's item is selected
//! only while that equipped item is not a `PvP` item (`flags & 0x10000010`),
//! else the first row ([`PvpHost::set_equipped`]); the modals use the item-drop
//! confirm box (its button strings `0x19` / `0x1a`); for a hero the equip
//! check's state is used as is, and the modals test the controlled character's
//! equipment.
//!
//! Eden-original glue; the rules are the catalogue's and the window's.

use crate::wire_release::release_all;
use std::collections::BTreeMap;
use std::sync::Arc;

use eden_client::game_order::{GameOrder, PVP_ITEM_PARTS};
use eden_client::inventory::ItemOrder;
use eden_client::inventory::naming::readout::TableRow;
use eden_client::inventory::naming::{self, ItemTables, NoTables};
use eden_client::pvp_catalogue::{
    ANY_PROFESSION, PvpCatalogue, PvpFilter, TAB_TO_SLOT, TABS, TYPE_UNSET, UNLOCK_FAMILIES,
    UnlockBits, test_equip_slot, unlock_description,
};
use eden_client::skill::SkillData;
use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::ItemMessage;
use eden_ui::game::Notify;
use eden_ui::game::Tree;
use eden_ui::game::inventory::posse::PosseView;
use eden_ui::game::item_drop::{DropChoice, DropConfirm};
use eden_ui::game::pvp_item::{
    DYES, PVP_DOLLS, PvpItemView, PvpItemWindow, PvpListView, PvpNotify, PvpRowView, text,
};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{DrawList, Resources, ViewportId};

/// `ItemData.flags`: a `PvP` item (what Create tests).
const PVP_ITEM: u32 = 0x1000_0000;
/// `ItemData.flags`: the overwrite test's bit (`flags & 0x10`).
const OVERWRITE_BIT: u32 = 0x10;
/// The create order's flag: equip on creation.
const EQUIP_NOW: u8 = 0;
/// … leave it unequipped (slot 9).
const LEAVE_UNEQUIPPED: u8 = 0xff;
/// The unequipped create's slot.
const NO_SLOT: u8 = 9;

/// The equipment the create checks: per equip slot, the item's flags.
pub(crate) type EquippedFlags = [Option<u32>; 9];

/// One tab's selections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TabPick {
    /// The base item's catalogue index (0 = the first row: the equipped
    /// item, or "(none)").
    base: u32,
    /// The upgrade lists' unlock indices (0 = none).
    unlocks: [u32; 3],
    /// The spec entry's base type while the first row is selected over it (the
    /// upgrade lists are filtered by it).
    spec_type: Option<u32>,
}

impl TabPick {
    /// The base type the upgrade lists filter by.
    fn base_type(self, cat: &PvpCatalogue) -> u32 {
        cat.item(self.base)
            .filter(|_| self.base != 0)
            .map(|d| d.item_type)
            .or(self.spec_type)
            .unwrap_or(TYPE_UNSET)
    }
}

/// An equipped item, the Items list's first row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EquippedRow {
    /// The item.
    item: u32,
    /// `ItemData.flags`.
    flags: u32,
    /// `ItemData.item_type`: which of the two weapon tabs sharing slot 0 it
    /// belongs on ([`test_equip_slot`]).
    item_type: u32,
    /// Its icon.
    icon: (u32, ItemDye),
    /// Its composed name and description (the item's coded name).
    name: WireHandle,
    desc: Option<WireHandle>,
}

impl EquippedRow {
    /// A `PvP` item (`flags & 0x10000010`).
    const fn is_pvp(&self) -> bool {
        self.flags & PVP_ITEM_FLAGS == PVP_ITEM_FLAGS
    }
}

/// A `PvP` item's flags.
const PVP_ITEM_FLAGS: u32 = 0x1000_0010;

/// The window's host.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent client window flags"
)]
pub(crate) struct PvpHost {
    catalogue: Option<Arc<PvpCatalogue>>,
    /// The catalogue failed to read once: not retried.
    catalogue_failed: bool,
    /// The exe's tables the composer looks rune
    /// names and attributes up in (read with the catalogue).
    skills: Option<Arc<SkillData>>,
    /// The composed names, per `(unlock?, index)`, as the service holds them.
    names: BTreeMap<(bool, u32), WireHandle>,
    unlocks: UnlockBits,
    chapter_mask: u32,
    profession: u32,
    window: Option<PvpItemWindow>,
    tab: usize,
    picks: [TabPick; TABS],
    equip: bool,
    /// The inventory the window asked the spec for, and whether it arrived.
    inventory: Option<u16>,
    ready: bool,
    /// Create is off after a send until the next pick or a `348`; a create
    /// leaves the spec ready (the server answers it with `349`).
    held: bool,
    /// An open confirmation, and whether it is the overwrite one.
    confirm: Option<DropConfirm>,
    /// Orders for the link.
    orders: Vec<ItemOrder>,
    /// The window's size and the button height it was last laid out at
    /// ([`Self::relayout`]).
    laid: Option<[eden_ui::game::Unit; 3]>,
    /// The composed descriptions (the stat lines),
    /// per `(unlock?, index)`, as [`Self::names`].
    descs: BTreeMap<(bool, u32), WireHandle>,
    /// The upgrade lists' headers, per the unlock description string
    /// (text `0xd4e9` naming `id`).
    headers: BTreeMap<u32, WireHandle>,
    /// The portraits (the posse): the controlled agent first, then the
    /// heroes, each with its inventory (the agent's inventory).
    posse: Vec<(u32, Option<u16>)>,
    /// The heroes' primary professions, by agent.
    hero_professions: BTreeMap<u32, u32>,
    /// The portrait whose equipment is made.
    agent: Option<u32>,
    /// Per tab, the dye strip's pick (an index into `DYES`).
    dyes: [usize; TABS],
    /// The hovered row's item tip (Eden's addition, below).
    tip: eden_ui::game::widgets::item_tip::ItemTipLayer,
    /// The shown inventory's equipped items by slot.
    equipped: BTreeMap<u32, EquippedRow>,
    /// The `(slot, id, item)` rows [`Self::equipped`] was last built from: an
    /// item changes under its id.
    equipped_from: Vec<(u32, u32, eden_client::inventory::Item)>,
    /// The picked agent's `PvP` equipment (`348`'s entries), which each tab
    /// starts selected on.
    spec: Vec<eden_client::template::EquipItem>,
}

impl PvpHost {
    /// The portraits (the posse: the controlled
    /// agent, then the heroes, with their inventories). A picked agent that
    /// left falls back to the controlled one.
    pub(crate) fn set_posse(&mut self, tree: &mut Tree, posse: Vec<(u32, Option<u16>)>) {
        if self.posse == posse {
            return;
        }
        self.posse = posse;
        if self
            .agent
            .is_some_and(|a| !self.posse.iter().any(|&(p, _)| p == a))
        {
            self.select_agent(self.posse.first().map(|&(a, _)| a));
        }
        self.refresh(tree);
    }

    /// The picked agent, else the controlled one.
    fn agent(&self) -> Option<u32> {
        self.agent.or_else(|| self.posse.first().map(|&(a, _)| a))
    }

    /// Whether the picked agent is the controlled one (the check shows; else
    /// the note).
    fn controlled_picked(&self) -> bool {
        self.agent.is_none() || self.agent == self.posse.first().map(|&(a, _)| a)
    }

    /// An agent change: whose equipment is made; its inventory's spec is asked
    /// again (assumed).
    fn select_agent(&mut self, agent: Option<u32>) {
        if agent == self.agent() {
            return;
        }
        self.agent = agent;
        let inventory = agent.and_then(|a| {
            self.posse
                .iter()
                .find(|&&(p, _)| p == a)
                .and_then(|&(_, i)| i)
        });
        self.inventory = inventory;
        self.ready = false;
        self.picks = [TabPick::default(); TABS];
        self.spec.clear();
        if let Some(inventory) = inventory
            && self.window.is_some()
        {
            self.orders
                .push(ItemOrder::Game(GameOrder::PvpEquipSpecRequest {
                    inventory,
                }));
        }
    }

    /// The portraits' scenes this frame: `(viewport, agent)` while open.
    pub(crate) fn dolls(&self) -> Vec<(ViewportId, u32)> {
        if self.window.is_none() {
            return Vec::new();
        }
        self.posse
            .iter()
            .take(eden_ui::game::inventory::posse::CELLS)
            .enumerate()
            .map(|(i, &(a, _))| {
                (
                    eden_ui::game::inventory::posse::doll_viewport(PVP_DOLLS, i),
                    a,
                )
            })
            .collect()
    }

    /// The shot page's pick: the active tab's first base item of
    /// `item_type`.
    pub(crate) fn pick_first_of_type(&mut self, tree: &mut Tree, item_type: u32) {
        let (base, _) = self.lists();
        let cat = self.catalogue.clone();
        let row = base.iter().position(|&i| {
            i != 0
                && cat
                    .as_deref()
                    .and_then(|c| c.item(i))
                    .is_some_and(|d| d.item_type == item_type)
        });
        if let Some(row) = row {
            let _ = self.apply(tree, PvpNotify::Base(row), &[None; 9]);
        }
    }

    /// The window's text sizes and swatch art (`PvpItemWindow::measure`).
    pub(crate) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// The window follows its size while a grip drag resizes it (the
    /// tree's `Resized` comes only on release) or the UI scale changes:
    /// laid out again when its size or the button height moved.
    pub(crate) fn relayout(&mut self, tree: &mut Tree) {
        let Some(w) = self.window.as_ref() else {
            self.laid = None;
            return;
        };
        let Some(r) = tree.rect(w.window) else {
            return;
        };
        let key = [
            r.w,
            r.h,
            eden_ui::game::widgets::button::native_height(tree.scale()),
        ];
        if self.laid != Some(key) {
            self.laid = Some(key);
            w.layout(tree);
        }
    }

    /// The account and spec messages (`17`, `25`–`27`, `348`, `380`).
    pub(crate) fn pump(&mut self, tree: &mut Tree, messages: &[ItemMessage]) {
        let mut changed = false;
        for m in messages {
            match m {
                ItemMessage::ChapterMask(values) => {
                    // The PvP mask.
                    self.chapter_mask = u32::from(values[1]);
                    changed = true;
                }
                &ItemMessage::ItemUnlocked { item, flag, .. } => {
                    if flag.is_some() {
                        self.unlocks.unlock(item);
                    } else {
                        self.unlocks.stage(item);
                    }
                    changed = true;
                }
                &ItemMessage::ItemLocked { item } => {
                    self.unlocks.lock(item);
                    changed = true;
                }
                ItemMessage::ItemUnlockInitFinalize => {
                    self.unlocks.commit();
                    changed = true;
                }
                ItemMessage::PvpEquipSpec { inventory, entries }
                    if Some(*inventory) == self.inventory =>
                {
                    self.ready = true;
                    self.held = false;
                    // The spec's arrival: each of the eight tabs selects.
                    self.spec = entries.iter().map(crate::skills_feed::spec_entry).collect();
                    self.init_selection();
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            self.refresh(tree);
        }
    }

    /// The controlled agent's primary profession and, by `hero`, each
    /// hero's (the lists' filter).
    pub(crate) fn set_professions(
        &mut self,
        tree: &mut Tree,
        profession: u32,
        hero: impl Fn(u32) -> Option<u32>,
    ) {
        let heroes = self.posse.iter().skip(1);
        let heroes = heroes.filter_map(|&(a, _)| Some((a, hero(a)?))).collect();
        if self.profession != profession || self.hero_professions != heroes {
            self.profession = profession;
            self.hero_professions = heroes;
            self.refresh(tree);
        }
    }

    /// The catalogue and the exe's tables, read once.
    fn open_tables(&mut self) {
        if self.catalogue.is_none() && !self.catalogue_failed {
            self.catalogue = load_catalogue();
            self.catalogue_failed = self.catalogue.is_none();
            self.skills = load_skills();
        }
    }

    /// Opens (asking the spec, `CtoS 133`) or closes the window.
    pub(crate) fn toggle(&mut self, tree: &mut Tree, inventory: Option<u16>) {
        if let Some(w) = self.window.take() {
            w.close(tree);
            self.close_confirm(tree);
            return;
        }
        self.open_tables();
        self.agent = None;
        self.inventory = inventory;
        self.ready = false;
        self.held = false;
        self.equip = true;
        if let Some(inventory) = inventory {
            self.orders
                .push(ItemOrder::Game(GameOrder::PvpEquipSpecRequest {
                    inventory,
                }));
        }
        let view = self.view();
        self.window = Some(PvpItemWindow::open(tree, &view));
    }

    /// The window opens on the held weapon's tab. `weapons` are the item types
    /// of the opened inventory's equipped slot 0 and slot 1 items (slot 1 when
    /// slot 0 is empty): the first of tabs 0–2 that takes the type
    /// ([`test_equip_slot`]), else (or with neither item) tab 3.
    pub(crate) fn set_page_from_equipment(&mut self, tree: &mut Tree, weapons: [Option<u8>; 2]) {
        if self.window.is_none() {
            return;
        }
        self.tab = page_from_equipment(weapons);
        self.refresh(tree);
    }

    /// Whether the window is open.
    pub(crate) fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<ItemOrder> {
        std::mem::take(&mut self.orders)
    }

    fn close_confirm(&mut self, tree: &mut Tree) {
        if let Some(c) = self.confirm.take() {
            c.close(tree);
        }
    }

    fn refresh(&mut self, tree: &mut Tree) {
        let view = self.view();
        if let Some(w) = self.window.as_mut() {
            w.update(tree, &view);
        }
    }

    /// A row's name: the composed one once [`Self::compose_names`] has it,
    /// else the def's base name.
    fn name_key(&self, unlock: bool, index: u32, base: u32) -> StringKey {
        self.names
            .get(&(unlock, index))
            .map_or(StringKey::Id(base), |&h| StringKey::Wire(h))
    }

    /// Each listed row's name composed from the def's codes (a type 8's own
    /// name, the affixes) and handed to the service, once per row; the window
    /// shows them as they land. The descriptions (the stat lines) and the
    /// upgrade lists' headers too. A closed window gives them back. Called each
    /// frame with the frame's service.
    pub(crate) fn compose_names(&mut self, tree: &mut Tree, service: &mut StringService) {
        if self.window.is_none() {
            let held = std::mem::take(&mut self.names)
                .into_values()
                .chain(std::mem::take(&mut self.descs).into_values())
                .chain(std::mem::take(&mut self.headers).into_values());
            release_all(service, held);
            return;
        }
        let Some(cat) = self.catalogue.clone() else {
            return;
        };
        let skills = self.skills.clone();
        let tables: &dyn ItemTables = skills.as_deref().map_or(&NoTables, |s| s);
        let (base, unlocks) = self.lists();
        let wanted = base
            .iter()
            .map(|&i| (false, i))
            .chain(unlocks.iter().flatten().map(|&i| (true, i)))
            .filter(|&(_, i)| i != 0);
        let mut added = false;
        for key in wanted {
            if self.names.contains_key(&key) && self.descs.contains_key(&key) {
                continue;
            }
            let (unlock, i) = key;
            let entry = if unlock {
                cat.unlock_entry(i)
            } else {
                cat.item_entry(i)
            };
            let Some(item) = entry else {
                continue;
            };
            // Name and description.
            if !self.names.contains_key(&key)
                && let Some(name) = naming::coded_name_with(&item, naming::flag::NONE, 0, tables)
            {
                self.names.insert(key, service.submit_wire(name));
                added = true;
            }
            if !self.descs.contains_key(&key)
                && let Some(desc) =
                    naming::coded_description(&item, naming::flag::NONE, 1, 0, tables)
            {
                self.descs.insert(key, service.submit_wire(desc));
                added = true;
            }
        }
        for id in self.header_ids().into_iter().flatten() {
            if self.headers.contains_key(&id) {
                continue;
            }
            let args = [(10, eden_client::guild_window::Arg::Table(id))];
            if let Some(wire) = eden_client::guild_window::coded_wire(text::UNLOCK_HEADER, &args) {
                self.headers.insert(id, service.submit_wire(wire));
                added = true;
            }
        }
        if added {
            self.refresh(tree);
        }
    }

    /// The picked agent's profession: the controlled one's, a hero's,
    /// else any (`0xb`).
    fn agent_profession(&self) -> u32 {
        if self.controlled_picked() {
            return self.profession;
        }
        self.agent
            .and_then(|a| self.hero_professions.get(&a).copied())
            .unwrap_or(ANY_PROFESSION)
    }

    fn filter(&self) -> PvpFilter {
        PvpFilter {
            chapter_mask: self.chapter_mask,
            profession: self.agent_profession(),
        }
    }

    /// The active tab's base type: the picked base item's, else unset.
    fn base_type(&self) -> u32 {
        let pick = self.picks.get(self.tab).copied().unwrap_or_default();
        self.catalogue
            .as_deref()
            .map_or(TYPE_UNSET, |c| pick.base_type(c))
    }

    /// The list header's strings for the upgrade lists
    /// (by base type and upgrade family).
    fn header_ids(&self) -> [Option<u32>; 3] {
        let base_type = self.base_type();
        UNLOCK_FAMILIES.map(|family| unlock_description(base_type, family))
    }

    /// The active tab's lists: "(none)" then the filtered rows.
    fn lists(&self) -> (Vec<u32>, [Vec<u32>; 3]) {
        self.lists_of(self.tab)
    }

    /// Tab `tab`'s equipped item, when it belongs on that tab. The
    /// Two-Handed and One-Handed tabs share equip slot 0, so the item in it
    /// is the one tab's or the other's by its type ([`test_equip_slot`], the
    /// test the tab's own rows pass): a bow is not One-Handed's.
    fn equipped_on(&self, tab: usize) -> Option<&EquippedRow> {
        let slot = TAB_TO_SLOT.get(tab)?;
        self.equipped
            .get(slot)
            .filter(|e| test_equip_slot(tab, e.item_type))
    }

    /// Tab `tab`'s lists ([`Self::lists`]).
    fn lists_of(&self, tab: usize) -> (Vec<u32>, [Vec<u32>; 3]) {
        let Some(cat) = self.catalogue.as_deref() else {
            return (vec![0], [vec![0], vec![0], vec![0]]);
        };
        let filter = self.filter();
        let mut base = vec![0];
        base.extend(cat.base_items(tab, &filter));
        let pick = self.picks.get(tab).copied().unwrap_or_default();
        let base_type = pick.base_type(cat);
        let unlocks = UNLOCK_FAMILIES.map(|family| {
            let mut rows = vec![0];
            rows.extend(cat.unlocks(family, base_type, &filter));
            rows
        });
        (base, unlocks)
    }

    /// The selection on every tab: the picked agent's `PvP` equipment entry
    /// whose slot is the tab's ([`TAB_TO_SLOT`]) and whose base item the tab
    /// lists (the equip-slot test) is selected with its upgrades (the lists
    /// populated from that entry); a tab without one starts on "(none)".
    /// Assumed: each upgrade goes to the list that holds it.
    fn init_selection(&mut self) {
        for tab in 0..TABS {
            let slot = TAB_TO_SLOT.get(tab).copied().unwrap_or(u32::MAX);
            self.set_pick(tab, TabPick::default());
            let (base, _) = self.lists_of(tab);
            let Some(entry) = self
                .spec
                .iter()
                .find(|e| e.slot == slot && e.item != 0 && base.contains(&e.item))
                .copied()
            else {
                continue;
            };
            let mut pick = TabPick {
                base: entry.item,
                unlocks: [0; 3],
                spec_type: None,
            };
            self.set_pick(tab, pick);
            let (_, lists) = self.lists_of(tab);
            let count = usize::try_from(entry.mod_count).unwrap_or(0);
            let mods: Vec<u32> = entry
                .mods
                .iter()
                .take(count)
                .copied()
                .filter(|&m| m != 0)
                .collect();
            for (slot, list) in pick.unlocks.iter_mut().zip(&lists) {
                if let Some(&m) = mods.iter().find(|m| list.contains(m)) {
                    *slot = m;
                }
            }
            // The spec's item is selected only while the slot's equipped item
            // is not a `PvP` item; else the equipped row, over the upgrades the
            // spec picked.
            if self.equipped_on(tab).is_some_and(EquippedRow::is_pvp) {
                pick.spec_type = self
                    .catalogue
                    .as_deref()
                    .and_then(|c| c.item(pick.base))
                    .map(|d| d.item_type);
                pick.base = 0;
            }
            self.set_pick(tab, pick);
        }
    }

    /// The inventory whose equipment the window shows (the host reads its
    /// equipped items, [`Self::set_equipped`]).
    pub(crate) const fn inventory(&self) -> Option<u16> {
        self.inventory
    }

    /// The shown inventory's equipped items, by equip slot, as `(slot, item id,
    /// item)`: the Items list's first row shows the tab slot's item, its name
    /// and description composed as the inventory's (the item's coded name). A
    /// change re-runs the selection while the spec is in.
    pub(crate) fn set_equipped(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        items: &[(u32, u32, &eden_client::inventory::Item)],
    ) {
        // Keyed on every item given, those whose name does not compose
        // included: they stay out of the rows, and a key without them would
        // never match and re-run all of this each frame.
        let from = self
            .equipped_from
            .iter()
            .map(|(slot, id, it)| (*slot, *id, it));
        if from.eq(items.iter().copied()) {
            return;
        }
        self.equipped_from = items
            .iter()
            .map(|&(slot, id, it)| (slot, id, it.clone()))
            .collect();
        for e in std::mem::take(&mut self.equipped).into_values() {
            service.release(e.name);
            if let Some(d) = e.desc {
                service.release(d);
            }
        }
        let skills = self.skills.clone();
        let tables: &dyn ItemTables = skills.as_deref().map_or(&NoTables, |s| s);
        for &(slot, id, it) in items {
            let Some(name) = naming::coded_name(it, naming::flag::ALL, 0) else {
                continue;
            };
            let desc = naming::coded_description(it, naming::flag::ALL, 0, 0, tables)
                .map(|w| service.submit_wire(w));
            let d = &it.data;
            self.equipped.insert(
                slot,
                EquippedRow {
                    item: id,
                    flags: d.flags,
                    item_type: u32::from(d.item_type),
                    icon: (
                        d.file_id,
                        ItemDye {
                            flags: d.flags,
                            color: d.color,
                            material: d.material,
                        },
                    ),
                    name: service.submit_wire(name),
                    desc,
                },
            );
        }
        if self.ready {
            self.init_selection();
        }
        self.refresh(tree);
    }

    fn set_pick(&mut self, tab: usize, pick: TabPick) {
        if let Some(p) = self.picks.get_mut(tab) {
            *p = pick;
        }
    }

    /// The hovered row's item tip, Eden's inventory one
    /// (`eden_ui::game::widgets::item_tip`) over the row's composed name and
    /// stat lines ([`Self::compose_names`]), placed at the default tip place.
    /// Eden's addition: the game shows only a text tip, "requires {campaign}"
    /// (text `0x175`), for a row whose chapter is outside the `PvP` chapter
    /// mask, which the item test already keeps out of the lists.
    pub(crate) fn paint_tip(&mut self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        let Some((key, owner)) = self.tip_row(tree) else {
            return;
        };
        let Some((name, desc)) = self.tip_texts(key) else {
            return;
        };
        let wire = |h| LabelText::Client(TextSlot::new(StringKey::Wire(h)));
        let tip = eden_ui::game::widgets::item_tip::ItemTip {
            name: wire(name),
            description: desc.map(wire),
            salvage: Vec::new(),
            prices: Vec::new(),
            nicholas: None,
            account: Vec::new(),
        };
        self.tip.paint(
            &[tip],
            owner,
            &eden_ui::game::widgets::tooltip::TipPlacement::default(),
            out,
            res,
            tree.scale(),
        );
    }

    /// The hovered row's `(unlock?, index)` and rect (absolute); "(none)"
    /// has no tip. The Items list's row 0 holding the slot's
    /// equipped item is `(false, 0)`.
    fn tip_row(&self, tree: &Tree) -> Option<((bool, u32), eden_ui::game::Rect)> {
        let (list, row, frame) = self.window.as_ref()?.hovered_row(tree)?;
        let (base, unlocks) = self.lists();
        let index = match list.checked_sub(1) {
            None => base.get(row).copied(),
            Some(l) => unlocks.get(l).and_then(|u| u.get(row)).copied(),
        }?;
        let key = (list != 0, index);
        if index == 0 {
            self.tip_texts(key)?;
        }
        Some((key, tree.abs_rect(frame)?))
    }

    /// A row's tip texts (name, description): the catalogue row's composed
    /// ones, or row 0's equipped item's (the item's coded name).
    fn tip_texts(&self, key: (bool, u32)) -> Option<(WireHandle, Option<WireHandle>)> {
        if key == (false, 0) {
            let e = self.equipped_on(self.tab)?;
            return Some((e.name, e.desc));
        }
        if key.1 == 0 {
            return None;
        }
        let name = *self.names.get(&key)?;
        Some((name, self.descs.get(&key).copied()))
    }

    /// A row's composed description, once the service holds it.
    fn desc_key(&self, unlock: bool, index: u32) -> Option<StringKey> {
        self.descs
            .get(&(unlock, index))
            .map(|&h| StringKey::Wire(h))
    }

    fn view(&self) -> PvpItemView {
        let (base, unlocks) = self.lists();
        let pick = self.picks.get(self.tab).copied().unwrap_or_default();
        let cat = self.catalogue.as_deref();
        let none_row = PvpRowView {
            index: 0,
            name: StringKey::Id(text::NONE_ROW),
            desc: None,
            icon: None,
            locked: false,
        };
        // The Items list's first row is the tab slot's equipped item when it
        // belongs on this tab, "(none)" without one.
        let first_row = self.equipped_on(self.tab).map_or(none_row, |e| PvpRowView {
            index: 0,
            name: StringKey::Wire(e.name),
            desc: e.desc.map(StringKey::Wire),
            icon: Some(e.icon),
            locked: false,
        });
        let base_rows: Vec<PvpRowView> = base
            .iter()
            .map(|&i| {
                cat.and_then(|c| c.item(i))
                    .filter(|_| i != 0)
                    .map_or(first_row, |d| PvpRowView {
                        index: i,
                        name: self.name_key(false, i, d.name_id),
                        desc: self.desc_key(false, i),
                        icon: Some((
                            d.model_file,
                            ItemDye {
                                flags: d.flags,
                                color: 0,
                                material: u8::try_from(d.material).unwrap_or(0),
                            },
                        )),
                        locked: false,
                    })
            })
            .collect();
        let headers = self.header_ids();
        let unlock_list = |l: usize, rows: &[u32], picked: u32| {
            let rows: Vec<PvpRowView> = rows
                .iter()
                .map(|&i| {
                    cat.and_then(|c| c.unlock(i))
                        .filter(|_| i != 0)
                        .map_or(none_row, |d| PvpRowView {
                            index: i,
                            name: self.name_key(true, i, d.name_id),
                            desc: self.desc_key(true, i),
                            icon: Some((d.model_file, ItemDye::default())),
                            locked: self.unlocks.locked(i),
                        })
                })
                .collect();
            let selected = rows.iter().position(|r| r.index == picked);
            // A list with no entry past "(none)" hides.
            let shown = rows.len() > 1;
            let header = headers
                .get(l)
                .copied()
                .flatten()
                .and_then(|id| self.headers.get(&id))
                .map(|&h| StringKey::Wire(h));
            PvpListView {
                rows,
                selected,
                header,
                shown,
            }
        };
        let selected = base_rows.iter().position(|r| r.index == pick.base);
        let [a, b, c] = &unlocks;
        let [pa, pb, pc] = pick.unlocks;
        PvpItemView {
            posse: PosseView {
                agents: self.posse.iter().map(|&(a, _)| a).collect(),
                selected: self.agent(),
            },
            tab: self.tab,
            base: PvpListView {
                rows: base_rows,
                selected,
                header: Some(StringKey::Id(text::BASE_HEADER)),
                shown: true,
            },
            unlocks: [
                unlock_list(0, a, pa),
                unlock_list(1, b, pb),
                unlock_list(2, c, pc),
            ],
            dye: self.dyes.get(self.tab).copied().unwrap_or(0),
            // Create: the spec is ready, and (assumed) a base item is picked.
            create_enabled: self.ready && !self.held && pick.base != 0,
            equip_checked: self.equip,
            // The check for the controlled agent, the note for a hero.
            equip_shown: self.controlled_picked(),
        }
    }

    /// A notify for the window or its confirmation; `None` when used.
    pub(crate) fn on_notify(
        &mut self,
        tree: &mut Tree,
        n: Notify,
        equipped: &EquippedFlags,
    ) -> Option<Notify> {
        if let Some(choice) = self.confirm.as_ref().and_then(|c| c.notify(n)) {
            self.close_confirm(tree);
            if matches!(choice, DropChoice::Drop(_)) {
                self.create(tree, true, equipped);
            }
            return None;
        }
        // A closed window passes the notify on.
        let Some(w) = self.window.as_ref() else {
            return Some(n);
        };
        let pn = w.notify(tree, n);
        self.apply(tree, pn, equipped)
    }

    /// The window's notify, applied.
    fn apply(
        &mut self,
        tree: &mut Tree,
        pn: PvpNotify,
        equipped: &EquippedFlags,
    ) -> Option<Notify> {
        // A list pick, the tab, the check or a portrait enables Create again (the
        // dye does not).
        if matches!(
            pn,
            PvpNotify::Tab(_)
                | PvpNotify::Base(_)
                | PvpNotify::Unlock { .. }
                | PvpNotify::Equip(_)
                | PvpNotify::Agent(_)
        ) {
            self.held = false;
        }
        match pn {
            PvpNotify::Pass(n) => return Some(n),
            PvpNotify::Consumed => {}
            PvpNotify::Close => {
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
                self.close_confirm(tree);
                return None;
            }
            PvpNotify::Tab(tab) => {
                self.tab = tab.min(TABS - 1);
            }
            PvpNotify::Base(row) => {
                let (base, _) = self.lists();
                if let (Some(&index), Some(pick)) = (base.get(row), self.picks.get_mut(self.tab)) {
                    // A new base item re-filters the upgrade lists, which
                    // drop their picks.
                    if pick.base != index {
                        *pick = TabPick {
                            base: index,
                            unlocks: [0; 3],
                            spec_type: None,
                        };
                    }
                }
            }
            PvpNotify::Unlock { list, row } => {
                let (_, unlocks) = self.lists();
                let index = unlocks.get(list).and_then(|l| l.get(row)).copied();
                if let (Some(index), Some(pick)) = (index, self.picks.get_mut(self.tab))
                    && let Some(slot) = pick.unlocks.get_mut(list)
                {
                    *slot = index;
                }
            }
            PvpNotify::Equip(on) => self.equip = on,
            // An agent change: whose equipment is made.
            PvpNotify::Agent(agent) => self.select_agent(Some(agent)),
            // The pick goes to this tab and every later one.
            PvpNotify::Dye(i) => {
                for d in self.dyes.iter_mut().skip(self.tab) {
                    *d = i.min(DYES.len().saturating_sub(1));
                }
            }
            PvpNotify::Create => self.create(tree, false, equipped),
        }
        self.refresh(tree);
        None
    }

    /// A Create click, `confirmed` after its modal.
    fn create(&mut self, tree: &mut Tree, confirmed: bool, equipped: &EquippedFlags) {
        let Some(inventory) = self.inventory else {
            return;
        };
        let pick = self.picks.get(self.tab).copied().unwrap_or_default();
        let (slot, flag) = if self.equip {
            let slot = TAB_TO_SLOT.get(self.tab).copied().unwrap_or(9);
            if !confirmed
                && let Some(Some(flags)) = usize::try_from(slot).ok().and_then(|s| equipped.get(s))
            {
                // Not a `PvP` item: a modal (`0xd8ec`); a `PvP` one with `0x10`
                // and a base picked: another (`0x11214`). No send.
                let prompt = if flags & PVP_ITEM == 0 {
                    Some(text::NOT_PVP)
                } else if flags & OVERWRITE_BIT != 0 && pick.base != 0 {
                    Some(text::OVERWRITE)
                } else {
                    None
                };
                if let Some(prompt) = prompt {
                    self.close_confirm(tree);
                    self.confirm = Some(DropConfirm::open(tree, pick.base, prompt));
                    return;
                }
            }
            (u8::try_from(slot).unwrap_or(NO_SLOT), EQUIP_NOW)
        } else {
            (NO_SLOT, LEAVE_UNEQUIPPED)
        };
        // The three lists' picks, zeros skipped.
        let mut unlocks = [0u16; PVP_ITEM_PARTS];
        let mut count = 0u8;
        for &u in pick.unlocks.iter().filter(|&&u| u != 0) {
            if let Some(slot) = unlocks.get_mut(usize::from(count)) {
                *slot = u16::try_from(u).unwrap_or(0);
                count = count.saturating_add(1);
            }
        }
        let command = GameOrder::PvpItemCreate {
            inventory,
            item: u16::try_from(pick.base).unwrap_or(0),
            count,
            unlocks,
            // The strip's colour.
            color: DYES
                .get(self.dyes.get(self.tab).copied().unwrap_or(0))
                .copied()
                .unwrap_or(0),
            slot,
            flag,
        };
        tracing::info!(?command, "pvp equipment: create sent");
        self.orders.push(ItemOrder::Game(command));
        // Create is off until the next pick.
        self.held = true;
    }
}

impl super::InventoryHost {
    /// For item `id`, a `PvP` item sent without a name: the catalogue's one
    /// row with its model file and type. `None` when no row or more than one
    /// fits.
    pub fn pvp_table_row(&mut self, id: u32) -> Option<TableRow> {
        let item = self.store.item(id)?;
        let named = item.high.as_ref().is_some_and(|h| h.name.is_some());
        if named || item.data.flags & PVP_ITEM == 0 {
            return None;
        }
        self.pvp.open_tables();
        only_row(
            self.pvp.catalogue.as_deref()?,
            item.data.file_id,
            item.data.item_type,
        )
    }
}

/// The one row of `cat` with model file `file` and type `item_type`.
fn only_row(cat: &PvpCatalogue, file: u32, item_type: u8) -> Option<TableRow> {
    let mut rows = (1_u32..)
        .map_while(|row| Some((row, cat.item(row)?)))
        .filter(|(_, d)| d.model_file == file && d.item_type == u32::from(item_type));
    let (row, def) = rows.next()?;
    rows.next().is_none().then_some(TableRow {
        row,
        name_id: def.name_id,
        profession: def.profession,
    })
}

/// [`PvpHost::set_page_from_equipment`]'s tab.
fn page_from_equipment(weapons: [Option<u8>; 2]) -> usize {
    let [main, off] = weapons;
    let Some(item_type) = main.or(off).map(u32::from) else {
        return 3;
    };
    (0..3)
        .find(|&tab| eden_client::pvp_catalogue::test_equip_slot(tab, item_type))
        .unwrap_or(3)
}

/// The exe's skill and item text tables (the composer's lookups), from the
/// same game executable; `None` without it.
fn load_skills() -> Option<Arc<SkillData>> {
    let exe = eden_base::game_exe::program()?;
    SkillData::from_exe(&exe)
        .inspect_err(|error| tracing::warn!(%error, "pvp equipment: the exe's tables did not read"))
        .ok()
        .map(Arc::new)
}

/// The catalogue from the game executable beside `EDEN_GAME_DAT`; `None` (logged)
/// without it.
fn load_catalogue() -> Option<Arc<PvpCatalogue>> {
    let exe = eden_base::game_exe::program()?;
    match PvpCatalogue::open(&exe) {
        Ok(c) => Some(Arc::new(c)),
        Err(error) => {
            tracing::warn!(%error, "pvp equipment: the catalogue did not read");
            None
        }
    }
}

#[cfg(test)]
mod live_tests;

#[cfg(test)]
mod window_tests;

#[cfg(test)]
mod tests {
    use eden_client::pvp_catalogue::{ITEM_COUNT, ITEM_STRIDE, UNLOCK_COUNT, UNLOCK_STRIDE};
    use eden_ui::game::{FaceHeights, Rect, ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::{PvpCatalogue, PvpHost, TableRow, only_row};

    fn tree() -> Tree {
        let heights = FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        };
        Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights,
            [1280, 800],
        ))
    }

    /// An item without a name takes the table's only when one row has both its
    /// model file and its type. Catches the first of two rows taken for the
    /// item's, and a row of another type.
    #[test]
    fn only_a_single_matching_row_names_an_item() {
        let mut items = vec![0u8; ITEM_COUNT * ITEM_STRIDE];
        let rows = [(1, 425, 900, 19), (2, 426, 901, 19), (3, 426, 902, 19)];
        for (row, file, name, item_type) in rows {
            for (at, v) in [(0, file), (4, name), (8, item_type), (0x10, 5)] {
                let at = row * ITEM_STRIDE + at;
                items[at..at + 4].copy_from_slice(&u32::to_le_bytes(v));
            }
        }
        let unlocks = vec![0u8; UNLOCK_COUNT * UNLOCK_STRIDE];
        let cat = PvpCatalogue::from_bytes(&items, &unlocks).expect("the synthetic tables");
        let row = TableRow {
            row: 1,
            name_id: 900,
            profession: 5,
        };
        assert_eq!(only_row(&cat, 425, 19), Some(row));
        assert_eq!(only_row(&cat, 425, 16), None, "another type");
        assert_eq!(only_row(&cat, 426, 19), None, "two rows");
    }

    /// While a grip drag resizes the window (no `Resized` until release),
    /// the per-frame relayout moves its children with the new size; an
    /// unchanged size lays nothing out again.
    /// Fails if `relayout` never calls `layout`: the children stay.
    #[test]
    fn the_window_follows_a_resize_drag() {
        let mut tree = tree();
        let mut host = PvpHost {
            catalogue_failed: true,
            ..PvpHost::default()
        };
        host.toggle(&mut tree, None);
        let window = host.window.as_ref().map(|w| w.window).expect("open");
        host.relayout(&mut tree);
        let rects = |t: &Tree| -> Vec<Option<Rect>> {
            t.children(window).iter().map(|&c| t.rect(c)).collect()
        };
        let before = rects(&tree);
        let r = tree.rect(window).expect("placed");
        tree.set_rect(window, Rect::new(r.x, r.y, r.w + 120.0, r.h + 80.0));
        assert_eq!(rects(&tree), before, "the drag alone moves nothing");
        host.relayout(&mut tree);
        assert_ne!(rects(&tree), before, "laid out at the new size");
        let key = host.laid;
        host.relayout(&mut tree);
        assert_eq!(host.laid, key);
    }
}
