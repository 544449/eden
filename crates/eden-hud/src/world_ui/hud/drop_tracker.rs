//! GWToolbox's Drop Tracker (`eden_client::qol::drops`,
//! `eden_ui::game::drop_tracker`) on the world UI.
//!
//! The drop log looks at the session's item agents (`NameContext::
//! identities`, kind `Item`, the item id as its model) every frame after
//! the name tags, with the inventory store's records; its names are kept
//! in the string service until Clear. The window follows its switch; its
//! close box turns the switch off.
//!
//! Source: GWToolbox++ `ItemDrops.cpp`,
//! `DropTrackerWindow.cpp` (`origin/dev` `090f4ef59`).

use std::collections::BTreeMap;

use eden_client::chat::WireSink;
use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::drops::{self, DropLog, GroupKey, GroupMode};
use eden_client::qol::{QolPrefs, clock};
use eden_client::ui_strings::{StringKey, WireHandle};
use eden_client::world::AgentKind;
use eden_ui::game::drop_tracker::{
    Cell, CellText, Column, DropAction, DropTrackerView, DropTrackerWindow,
};
use eden_ui::game::{Notify, Tree};

use super::super::WorldUi;

/// The Drop Tracker's state.
#[derive(Debug, Default)]
pub(super) struct DropTracker {
    log: DropLog,
    /// The logged drops' names in the string service, by log index.
    names: BTreeMap<usize, WireHandle>,
    window: Option<DropTrackerWindow>,
    mode: GroupMode,
    actions: Vec<DropAction>,
    /// `GW::Map::GetMapID()`.
    mission: Option<u32>,
    /// A test's clock, `(UTC FILETIME, zone offset s)`.
    clock_at: Option<(u64, i64)>,
}

impl DropTracker {
    /// `OnMapLoad`.
    pub(super) fn map_loaded(&mut self) {
        self.log.map_loaded();
    }

    /// A press on the Drop Tracker, kept for the next frame.
    pub(super) fn on_notify(&mut self, n: Notify) -> bool {
        match self.window.as_ref().and_then(|w| w.action(n)) {
            Some(action) => {
                self.actions.push(action);
                true
            }
            None => false,
        }
    }
}

/// The fixed columns' widths, units (see `eden_ui::game::drop_tracker`).
mod width {
    pub(super) const ICON: f32 = 30.0;
    pub(super) const TIME: f32 = 70.0;
    pub(super) const TYPE: f32 = 100.0;
    pub(super) const RARITY: f32 = 85.0;
    pub(super) const QTY: f32 = 40.0;
    pub(super) const VALUE: f32 = 80.0;
    pub(super) const COUNT: f32 = 60.0;
    pub(super) const TOTAL_QTY: f32 = 70.0;
    pub(super) const WEAPON_COUNT: f32 = 50.0;
    pub(super) const DAMAGE: f32 = 100.0;
    pub(super) const REQUIREMENT: f32 = 120.0;
    pub(super) const AVG_VALUE: f32 = 70.0;
}

const fn column(title: EdenText, width: Option<f32>) -> Column {
    Column { title, width }
}

const fn key(text: EdenText) -> CellText {
    CellText::Key(StringKey::Eden { text, num: None })
}

/// What the window shows: `log` as `mode` lays it out (`Draw` 327–363).
/// `name`: a drop's name cell by log index; `map`: a map's name key;
/// `attribute`: an attribute's name key.
#[allow(clippy::too_many_lines, reason = "the window's rows in order")]
pub(super) fn drop_view(
    log: &DropLog,
    (mode, icon_size): (GroupMode, u32),
    tracking: bool,
    name: &dyn Fn(usize) -> Option<CellText>,
    map: &dyn Fn(Option<u32>) -> Option<StringKey>,
    attribute: &dyn Fn(u8) -> Option<StringKey>,
) -> DropTrackerView {
    use EdenText as T;
    let map_cell = |m: Option<u32>| {
        map(m).map_or_else(
            || Cell::eden(T::DropUnknownKey),
            |k| Cell {
                text: CellText::Key(k),
                colour: eden_ui::game::drop_tracker::TEXT,
            },
        )
    };
    let (columns, rows) = if mode == GroupMode::None {
        drop_table(log, name, &map_cell)
    } else {
        let groups = log.groups(mode);
        let key_cell = |g: &drops::Group| match &g.key {
            GroupKey::Name(_) => {
                let first = g.drops.first().copied();
                Cell {
                    text: first.and_then(name).unwrap_or(key(T::DropUnknownKey)),
                    colour: first
                        .and_then(|i| log.drops().get(i))
                        .map_or(eden_ui::game::drop_tracker::TEXT, |d| d.rarity.colour()),
                }
            }
            GroupKey::Map(m) => map_cell(*m),
            GroupKey::Rarity(_, r) => Cell::eden(r.name()),
            GroupKey::Type(_, t) | GroupKey::Weapon(_, Some((t, None))) => {
                Cell::eden(drops::type_name(*t))
            }
            GroupKey::Weapon(_, None) => Cell::eden(T::DropNonWeapon),
            GroupKey::Weapon(_, Some((t, Some(damage)))) => Cell {
                text: CellText::Join(vec![
                    key(drops::type_name(*t)),
                    CellText::Plain(" (".into()),
                    key(drops::damage_type_name(*damage)),
                    CellText::Plain(")".into()),
                ]),
                colour: eden_ui::game::drop_tracker::TEXT,
            },
        };
        if mode == GroupMode::Weapon {
            // `DrawWeaponsTable` 173–280.
            let columns = vec![
                column(T::DropColWeaponType, None),
                column(T::DropColCount, Some(width::WEAPON_COUNT)),
                column(T::DropColDamage, Some(width::DAMAGE)),
                column(T::DropColRequirement, Some(width::REQUIREMENT)),
                column(T::DropColTotalQty, Some(width::TOTAL_QTY)),
                column(T::DropColAvgValue, Some(width::AVG_VALUE)),
            ];
            let rows = groups
                .iter()
                .map(|g| {
                    let damage = g
                        .damage
                        .map_or_else(|| "-".to_owned(), |(lo, hi)| format!("{lo}-{hi}"));
                    vec![
                        key_cell(g),
                        Cell::plain(g.count.to_string()),
                        Cell::plain(damage),
                        requirement_cell(g, attribute),
                        Cell::plain(g.total_quantity.to_string()),
                        Cell::plain(g.average_value.to_string()),
                    ]
                })
                .collect();
            (columns, rows)
        } else {
            // `DrawDefaultGroupTable` 108–171.
            let columns = vec![
                column(mode.name(), None),
                column(T::DropColCount, Some(width::COUNT)),
                column(T::DropColTotalQty, Some(width::TOTAL_QTY)),
            ];
            let rows = groups
                .iter()
                .map(|g| {
                    vec![
                        key_cell(g),
                        Cell::plain(g.count.to_string()),
                        Cell::plain(g.total_quantity.to_string()),
                    ]
                })
                .collect();
            (columns, rows)
        }
    };
    DropTrackerView {
        tracking,
        mode: Some(mode.name()),
        total: u32::try_from(log.drops().len()).unwrap_or(u32::MAX),
        gold: u32::try_from(log.total_gold_value()).unwrap_or(u32::MAX),
        columns,
        rows,
        tail: mode == GroupMode::None,
        #[allow(clippy::cast_precision_loss, reason = "at most 64")]
        icon_size: icon_size as f32,
        icons: if mode == GroupMode::None {
            log.drops().iter().map(|d| d.icon).collect()
        } else {
            Vec::new()
        },
    }
}

/// `DrawDefaultTable` 203-247: a row per drop, its icon column first (the
/// view's `icons`; its cell has no text).
fn drop_table(
    log: &DropLog,
    name: &dyn Fn(usize) -> Option<CellText>,
    map_cell: &dyn Fn(Option<u32>) -> Cell,
) -> (Vec<Column>, Vec<Vec<Cell>>) {
    use EdenText as T;
    let columns = vec![
        column(T::DropColIcon, Some(width::ICON)),
        column(T::DropColTime, Some(width::TIME)),
        column(T::DropColItem, None),
        column(T::DropGroupType, Some(width::TYPE)),
        column(T::DropGroupRarity, Some(width::RARITY)),
        column(T::DropColQty, Some(width::QTY)),
        column(T::DropColValue, Some(width::VALUE)),
        column(T::DropGroupMap, None),
    ];
    let rows = log
        .drops()
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let (h, m, s) = d.at;
            vec![
                Cell::plain(""),
                Cell::plain(format!("{h:02}:{m:02}:{s:02}")),
                Cell {
                    text: name(i).unwrap_or(key(T::DropUnknownKey)),
                    colour: d.rarity.colour(),
                },
                Cell::eden(drops::type_name(d.item_type)),
                Cell::eden(d.rarity.name()),
                Cell::plain(d.quantity.to_string()),
                Cell::plain(d.value.to_string()),
                map_cell(d.map),
            ]
        })
        .collect();
    (columns, rows)
}

/// A weapon group's requirement cell (`DrawWeaponsTable`): `value attribute`
/// pairs, or `-` without one.
fn requirement_cell(g: &drops::Group, attribute: &dyn Fn(u8) -> Option<StringKey>) -> Cell {
    let mut parts = Vec::new();
    for (i, &(attr, value)) in g.requirements.iter().enumerate() {
        if i > 0 {
            parts.push(CellText::Plain(", ".into()));
        }
        parts.push(CellText::Plain(format!("{value} ")));
        parts.push(attribute(attr).map_or_else(|| CellText::Plain(String::new()), CellText::Key));
    }
    if parts.is_empty() {
        Cell::plain("-")
    } else {
        Cell {
            text: CellText::Join(parts),
            colour: eden_ui::game::drop_tracker::TEXT,
        }
    }
}

/// A mission's name string id, as the quest log names its map.
fn map_key(
    tables: &eden_client::ui_missions::MissionNames,
    mission: Option<u32>,
) -> Option<StringKey> {
    let m = u16::try_from(mission?).ok()?;
    tables.name_id(m).map(StringKey::Id)
}

impl WorldUi {
    /// `GW::Map::GetMapID()` for the drop log.
    pub(in crate::world_ui) const fn drop_tracker_mission(&mut self, mission: Option<u32>) {
        self.hud.drop_tracker.mission = mission;
    }

    /// Each frame after the name tags: the session's item agents into
    /// the log, the window's presses, then the window.
    pub(in crate::world_ui) fn qol_drop_log(
        &mut self,
        tree: &mut Tree,
        sink: &mut dyn WireSink,
        prefs: &QolPrefs,
    ) {
        let prefs = prefs.drops;
        let attributes = if prefs.window {
            self.skill_host.data()
        } else {
            None
        };
        let tracker = &mut self.hud.drop_tracker;
        let (utc, offset) = super::qol::clock_source(tracker.clock_at);
        let at = clock::time_of_day(clock::local_filetime(utc, offset));
        let inventory = &self.inventory_host;
        for (&agent, identity) in self.name_context.identities.iter() {
            if identity.kind == AgentKind::Item {
                let item = identity.model_id;
                tracker.log.observe(
                    prefs.tracking,
                    agent,
                    item,
                    inventory.item(item),
                    tracker.mission,
                    at,
                );
            }
        }
        tracker.log.fill_names(|i| inventory.item(i));
        for (i, d) in tracker.log.drops().iter().enumerate() {
            if let Some(name) = &d.name
                && !tracker.names.contains_key(&i)
            {
                tracker.names.insert(i, sink.submit(name.clone()));
            }
        }
        let mut closed = false;
        for action in std::mem::take(&mut tracker.actions) {
            match action {
                DropAction::Clear => {
                    for (_, handle) in std::mem::take(&mut tracker.names) {
                        sink.release(handle);
                    }
                    tracker.log.clear();
                }
                DropAction::NextMode => tracker.mode = tracker.mode.next(),
                DropAction::Close => closed = true,
            }
        }
        if closed || !prefs.window {
            if let Some(w) = tracker.window.take() {
                w.close(tree);
            }
            if closed {
                self.options
                    .set_pref(PrefId::Eden(EdenPref::DropTrackerWindow), 0);
            }
            return;
        }
        let tables = eden_base::game_tables::exe_tables().0;
        let names = &tracker.names;
        let view = drop_view(
            &tracker.log,
            (tracker.mode, prefs.icon_size),
            prefs.tracking,
            &|i| names.get(&i).map(|&h| CellText::Key(StringKey::Wire(h))),
            &|m| map_key(&tables, m),
            &|attr| {
                attributes
                    .as_ref()
                    .and_then(|d| d.attribute_name_id(attr))
                    .map(StringKey::Id)
            },
        );
        match &tracker.window {
            Some(w) => w.update(tree, &view),
            None => tracker.window = Some(DropTrackerWindow::open(tree, &view)),
        }
    }
}

/// The `hud_qol_drops` shot page: the Drop Tracker with **invented** drops
/// (plain names stand in for the coded ones; the map is Kryta's Lion's
/// Arch row, mission 55).
pub(super) fn shot_window(tree: &mut Tree) -> DropTrackerWindow {
    use drops::item_type as t;
    use eden_client::inventory::{HighDetail, Item, ItemData, NO_PROFESSION};
    const MAP: u32 = 55;
    let item = |item_type, flags, quantity, value, file_id| Item {
        data: ItemData {
            item_type,
            flags,
            value,
            file_id,
            ..ItemData::default()
        },
        quantity,
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            model_id: 1,
            count: quantity,
            name: None,
            codes: Vec::new(),
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    };
    // Three with the pcons' model files for icons; two without one (no
    // icon, as GWToolbox's `GetIcon` without a model file).
    let file = |p: eden_client::pcons::Pcon| p.model_file_id();
    let drops = [
        (
            "Fiery Dragon Sword",
            item(t::SWORD, 0x2_0000, 1, 120, 0),
            (14, 2, 11),
        ),
        (
            "Essence of Celerity",
            item(t::USABLE, 0, 1, 50, file(eden_client::pcons::Pcon::Essence)),
            (14, 2, 40),
        ),
        (
            "Grail of Might",
            item(t::USABLE, 0, 1, 50, file(eden_client::pcons::Pcon::Grail)),
            (14, 3, 5),
        ),
        (
            "Birthday Cupcake",
            item(t::USABLE, 0, 2, 5, file(eden_client::pcons::Pcon::Cupcake)),
            (14, 3, 52),
        ),
        ("Shortbow", item(t::BOW, 0x40_0000, 1, 48, 0), (14, 4, 17)),
    ];
    let mut log = DropLog::default();
    for (agent, (_, it, at)) in (1..).zip(&drops) {
        log.observe(true, agent, agent, Some(it), Some(MAP), *at);
    }
    let tables = eden_base::game_tables::exe_tables().0;
    let view = drop_view(
        &log,
        (GroupMode::None, eden_client::qol::drops::ICON_SIZE_DEFAULT),
        true,
        &|i| drops.get(i).map(|(n, ..)| CellText::Plain((*n).to_owned())),
        &|m| map_key(&tables, m),
        &|_| None,
    );
    DropTrackerWindow::open(tree, &view)
}

#[cfg(test)]
mod tests;
