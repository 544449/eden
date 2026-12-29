//! The Target Info window's equipment (**OURS**;
//! GWToolbox's window has none): what the target wears, slot by slot, as the
//! server sent it (`eden_client::inventory::naming::readout`), and every raw
//! value under a closed "Advanced" row.
//!
//! It is read again when the target, one of its slots, one of its items or
//! the language changes, and its rows made again when that happens or a text
//! lands ([`Equipment::turn`]); no other frame builds anything.

use eden_feeds::wire_release::release_all;
use std::collections::BTreeMap;

use eden_client::armory::EquipSlot;
use eden_client::eden_text::EdenText;
use eden_client::inventory::naming::readout::Readout;
use eden_client::inventory::naming::readout::view::{ItemView, Named, RawView, SlotView};
use eden_client::inventory::{Item, NO_PROFESSION};
use eden_client::pvp_catalogue::ANY_PROFESSION;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle, WireText};
use eden_ui::game::Resources;
use eden_ui::game::list_window::{ListRow, Piece};
use eden_ui::game::strings::{StringState, plain_text};

use super::{TEXT, eden, heading, line};
use crate::world_ui::WorldUi;

/// What stands before an item's lines, under its slot's row.
const INDENT: &str = "   ";

/// The target's equipment, followed.
#[derive(Debug, Default)]
pub(super) struct Equipment {
    worn: Option<Worn>,
    /// "Advanced" is open (kept from target to target).
    pub(super) advanced: bool,
    /// Counts what changed the rows.
    turn: u32,
}

/// One agent's equipment as read.
#[derive(Debug)]
struct Worn {
    from: Source,
    readout: Readout,
    /// Its coded strings, held at the string service.
    texts: BTreeMap<WireText, WireHandle>,
    /// How many of them had landed (or failed) when [`Self::slots`] was
    /// read; `None`: not read yet.
    landed: Option<usize>,
    slots: Vec<SlotView>,
}

/// What a readout was made from: another one makes another readout.
#[derive(Debug, PartialEq)]
struct Source {
    agent: u32,
    /// The item ids by `EquipSlot` index.
    held: Vec<u32>,
    items: Vec<Option<Item>>,
    /// The exe's tables were read.
    tables: bool,
    language: Language,
}

impl Worn {
    fn new(from: Source, readout: Readout, service: &mut StringService) -> Self {
        let texts = readout
            .window_texts()
            .into_iter()
            .map(|text| (text.clone(), service.submit_wire(text)))
            .collect();
        Self {
            from,
            readout,
            texts,
            landed: None,
            slots: Vec::new(),
        }
    }

    /// Reads the texts that came; whether the slots read otherwise now.
    fn read(&mut self, res: &mut Resources) -> bool {
        if self.landed == Some(self.texts.len()) {
            return false;
        }
        let mut landed = 0_usize;
        let mut shown = BTreeMap::new();
        for (text, &handle) in &self.texts {
            match res.strings().get(StringKey::Wire(handle)) {
                StringState::Pending => continue,
                StringState::Ready(t) => {
                    shown.insert(text, plain_text(&t));
                }
                StringState::Failed(_) => {}
            }
            landed = landed.saturating_add(1);
        }
        if self.landed == Some(landed) {
            return false;
        }
        self.landed = Some(landed);
        self.slots = self.readout.slots(&|text| shown.get(text).cloned());
        true
    }

    fn release(self, service: &mut StringService) {
        release_all(service, self.texts.into_values());
    }
}

impl Equipment {
    /// Another number when the rows are others.
    pub(super) const fn turn(&self) -> u32 {
        self.turn
    }

    /// Reads the texts that came; whether the rows are others now.
    pub(super) fn read(&mut self, res: &mut Resources) -> bool {
        let changed = self.worn.as_mut().is_some_and(|w| w.read(res));
        if changed {
            self.turn = self.turn.wrapping_add(1);
        }
        changed
    }

    /// "Advanced" pressed.
    pub(super) const fn toggle_advanced(&mut self) {
        self.advanced = !self.advanced;
        self.turn = self.turn.wrapping_add(1);
    }

    /// The keys of its coded strings.
    #[cfg(test)]
    pub(super) fn keys(&self) -> Vec<StringKey> {
        let texts = self.worn.iter().flat_map(|w| w.texts.values());
        texts.map(|&h| StringKey::Wire(h)).collect()
    }

    /// The rows, and the "Advanced" row's place among them.
    pub(super) fn rows(&self) -> Option<(Vec<ListRow>, usize)> {
        let worn = self.worn.as_ref()?;
        let key = |text: &WireText| worn.texts.get(text).map(|&h| StringKey::Wire(h));
        Some(rows(&worn.slots, &key, self.advanced))
    }
}

impl WorldUi {
    /// One frame of the target's equipment: `held` is the target and the
    /// item ids it was sent (`SessionWorld::equipment_ids`), `None` when the
    /// window shows none.
    pub(super) fn follow_equipment(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
        held: Option<(u32, Vec<u32>)>,
    ) {
        let Some((agent, held)) = held else {
            let equipment = &mut self.hud.target_info.equipment;
            if let Some(old) = equipment.worn.take() {
                old.release(service);
                equipment.turn = equipment.turn.wrapping_add(1);
            }
            return;
        };
        let language = res.strings().language();
        let tables = self.skill_host.data().is_some();
        let same = self
            .hud
            .target_info
            .equipment
            .worn
            .as_ref()
            .is_some_and(|w| {
                let f = &w.from;
                f.agent == agent
                    && f.held == held
                    && f.tables == tables
                    && f.language == language
                    && held
                        .iter()
                        .zip(&f.items)
                        .all(|(&id, item)| self.inventory_host.item(id) == item.as_ref())
            });
        if !same {
            let items = held
                .iter()
                .map(|&id| self.inventory_host.item(id).cloned())
                .collect();
            let readout = self.worn_readout(&held);
            let from = Source {
                agent,
                held,
                items,
                tables,
                language,
            };
            let new = Worn::new(from, readout, service);
            if let Some(old) = self.hud.target_info.equipment.worn.replace(new) {
                old.release(service);
            }
        }
        self.hud.target_info.equipment.read(res);
    }
}

/// `slot`'s name.
const fn slot_name(slot: EquipSlot) -> EdenText {
    match slot {
        EquipSlot::RightHand => EdenText::AppearanceWeapon,
        EquipSlot::LeftHand => EdenText::DropTypeOffhand,
        EquipSlot::Chest => EdenText::DropTypeChestpiece,
        EquipSlot::Legs => EdenText::DropTypeLeggings,
        EquipSlot::Head => EdenText::DropTypeHeadpiece,
        EquipSlot::Boots => EdenText::DropTypeBoots,
        EquipSlot::Gloves => EdenText::DropTypeGloves,
        EquipSlot::CostumeBody => EdenText::ArmoryCostume,
        EquipSlot::CostumeHead => EdenText::ArmoryCostumeHead,
    }
}

fn text(s: impl Into<String>) -> Piece {
    Piece::Plain(s.into())
}

/// The rows of `slots`, `key` being a coded string's; and the place of the
/// "Advanced" row, `advanced` with the raw values below it.
fn rows(
    slots: &[SlotView],
    key: &dyn Fn(&WireText) -> Option<StringKey>,
    advanced: bool,
) -> (Vec<ListRow>, usize) {
    let mut out = vec![heading(EdenText::TargetInfoEquipment)];
    for slot in slots {
        let mut row = vec![eden(slot_name(slot.slot), None), text(": ")];
        match &slot.item {
            _ if slot.id == 0 => row.push(eden(EdenText::ArmoryEmptySlotTip, None)),
            None => row.push(eden(EdenText::TargetInfoItemNoData, None)),
            Some(item) => row.extend(name(item, key)),
        }
        out.push(line(row, TEXT));
        let Some(item) = slot.item.as_ref() else {
            continue;
        };
        for l in &item.lines {
            out.push(line(vec![text(format!("{INDENT}{l}"))], TEXT));
        }
        if item.raw.words.is_empty() {
            let none = eden(EdenText::TargetInfoItemNoWords, None);
            out.push(line(vec![text(INDENT), none], TEXT));
        }
    }
    let header = out.len();
    out.push(heading(EdenText::DayNightAdvanced));
    if advanced {
        for slot in slots {
            let head = vec![
                text(format!("{} ", slot.number)),
                eden(slot_name(slot.slot), None),
            ];
            out.push(line(head, TEXT));
            value(
                &mut out,
                EdenText::TargetInfoItemNumber,
                vec![text(slot.id.to_string())],
            );
            if let Some(item) = &slot.item {
                raw_rows(&mut out, &item.raw);
            }
        }
    }
    (out, header)
}

/// An item's name in its rarity's colour, and whether it was only looked up.
fn name(item: &ItemView, key: &dyn Fn(&WireText) -> Option<StringKey>) -> Vec<Piece> {
    let Some(name) = item.name.as_ref().and_then(key) else {
        return vec![eden(EdenText::TargetInfoItemUnnamed, None)];
    };
    let mut out = vec![Piece::Key(name)];
    if item.looked_up {
        out.extend([
            text(" ("),
            eden(EdenText::TargetInfoItemLookedUp, None),
            text(")"),
        ]);
    }
    out
}

/// One raw value: its label, then `pieces`.
fn value(out: &mut Vec<ListRow>, label: EdenText, pieces: Vec<Piece>) {
    let mut row = vec![text(INDENT), eden(label, None), text(" ")];
    row.extend(pieces);
    out.push(line(row, TEXT));
}

/// "Mesmer (5)", or the number alone.
fn named((id, name): &Named) -> Piece {
    text(
        name.as_ref()
            .map_or_else(|| id.to_string(), |name| format!("{name} ({id})")),
    )
}

fn raw_rows(out: &mut Vec<ListRow>, raw: &RawView) {
    let not_sent = || eden(EdenText::TargetInfoItemNotSent, None);
    value(
        out,
        EdenText::TargetInfoItemType,
        vec![named(&raw.item_type)],
    );
    let mut profession = match &raw.profession {
        Some(sent) => vec![named(sent)],
        None => vec![not_sent(), text(format!(" (0x{NO_PROFESSION:x})"))],
    };
    if let Some(table) = &raw.table_profession {
        profession.extend([
            text(", "),
            eden(EdenText::TargetInfoItemTable, None),
            text(" "),
        ]);
        if table.0 == ANY_PROFESSION {
            profession.push(eden(EdenText::AppearanceAny, None));
            profession.push(text(format!(" (0x{ANY_PROFESSION:x})")));
        } else {
            profession.push(named(table));
        }
    }
    value(out, EdenText::TargetInfoProfession, profession);
    let file = format!("{} (0x{:X})", raw.file, raw.file);
    value(out, EdenText::TargetInfoItemFile, vec![text(file)]);
    let model = raw.model.map_or_else(not_sent, |m| text(m.to_string()));
    value(out, EdenText::TargetInfoItemModel, vec![model]);
    let [low, high] = raw.dye;
    let dye = format!("{low:02x} {high:02x} {}", raw.dyes.join(" + "));
    value(out, EdenText::TargetInfoItemDye, vec![text(dye.trim_end())]);
    for (label, shown) in [
        (EdenText::TargetInfoItemMaterial, raw.material.to_string()),
        (EdenText::TargetInfoItemValue, raw.value.to_string()),
        (
            EdenText::TargetInfoItemFlags,
            format!("0x{:08X}", raw.flags),
        ),
    ] {
        value(out, label, vec![text(shown)]);
    }
    for word in &raw.words {
        let mut row = vec![text(format!("{INDENT}{:08x}: ", word.code))];
        row.push(if !word.gains.is_empty() {
            text(word.gains.join("; "))
        } else if word.unknown {
            eden(EdenText::DropTypeUnknown, None)
        } else {
            eden(EdenText::TargetInfoItemNoLine, None)
        });
        out.push(line(row, TEXT));
    }
    if raw.words.is_empty() {
        let none = eden(EdenText::TargetInfoItemNoWords, None);
        out.push(line(vec![text(INDENT), none], TEXT));
    }
}

#[cfg(test)]
mod tests {
    use eden_client::inventory::naming::readout::view::WordView;

    use super::*;

    /// The coded name's key.
    const NAME: StringKey = StringKey::Id(7);

    fn item(looked_up: bool, lines: &[&str], words: Vec<WordView>) -> ItemView {
        ItemView {
            name: eden_client::guild_window::seal(vec![0x279d, 0]),
            looked_up,
            lines: lines.iter().map(|&l| l.to_owned()).collect(),
            raw: RawView {
                item_type: (27, Some("Sword".to_owned())),
                profession: None,
                table_profession: None,
                file: 9454,
                model: Some(18114),
                dye: [9, 0],
                dyes: vec!["Silver".to_owned()],
                material: 3,
                value: 0,
                flags: 0x3e11_1100,
                words,
            },
        }
    }

    fn word(code: u32, gains: &[&str], unknown: bool) -> WordView {
        WordView {
            code,
            gains: gains.iter().map(|&g| g.to_owned()).collect(),
            unknown,
        }
    }

    /// A row's text: Eden's strings by their ids, the item's name as `NAME`.
    fn shown(row: &ListRow) -> String {
        let piece = |p: &Piece| match p {
            Piece::Plain(s) => s.clone(),
            Piece::Key(StringKey::Eden { text, .. }) => format!("{text:?}"),
            Piece::Key(k) if *k == NAME => "NAME".to_owned(),
            Piece::Key(k) => format!("{k:?}"),
        };
        row.text.iter().map(piece).collect()
    }

    /// Every slot has its row, an empty one and one without item data too;
    /// the lines stand under their item, a looked-up name is marked, and the
    /// raw values are there only with "Advanced" open. Catches a slot left out,
    /// a looked-up name shown as sent, and an unknown word passed over.
    #[test]
    fn every_slot_has_its_rows_and_the_raw_values_are_under_advanced() {
        let words = vec![
            word(0x2768_009e, &[], true),
            word(0x2798_1409, &[], false),
            word(0x2348_1a00, &["Health +26"], false),
        ];
        let mut armor = item(true, &[], Vec::new());
        armor.raw.model = None;
        armor.raw.table_profession = Some((5, Some("Mesmer".to_owned())));
        let slot = |slot, number, id, item| SlotView {
            slot,
            number,
            id,
            item,
        };
        let sword = item(false, &["Damage +20%", "Health +26"], words);
        let slots = [
            slot(EquipSlot::RightHand, 0, 1090, Some(sword)),
            slot(EquipSlot::LeftHand, 1, 1091, Some(armor)),
            slot(EquipSlot::Chest, 2, 0, None),
            slot(EquipSlot::Head, 6, 1094, None),
        ];
        let read = |advanced| {
            let (rows, header) = rows(&slots, &|_| Some(NAME), advanced);
            (rows.iter().map(shown).collect::<Vec<_>>(), header)
        };
        let (closed, header) = read(false);
        assert_eq!(
            closed,
            [
                "TargetInfoEquipment",
                "AppearanceWeapon: NAME",
                "   Damage +20%",
                "   Health +26",
                "DropTypeOffhand: NAME (TargetInfoItemLookedUp)",
                "   TargetInfoItemNoWords",
                "DropTypeChestpiece: ArmoryEmptySlotTip",
                "DropTypeHeadpiece: TargetInfoItemNoData",
                "DayNightAdvanced",
            ]
        );
        assert_eq!(header, 8);
        let (open, header) = read(true);
        assert_eq!(header, 8);
        assert_eq!(open.get(..9), Some(closed.as_slice()));
        assert_eq!(
            open.get(9..).unwrap_or_default(),
            [
                "0 AppearanceWeapon",
                "   TargetInfoItemNumber 1090",
                "   TargetInfoItemType Sword (27)",
                "   TargetInfoProfession TargetInfoItemNotSent (0xb)",
                "   TargetInfoItemFile 9454 (0x24EE)",
                "   TargetInfoItemModel 18114",
                "   TargetInfoItemDye 09 00 Silver",
                "   TargetInfoItemMaterial 3",
                "   TargetInfoItemValue 0",
                "   TargetInfoItemFlags 0x3E111100",
                "   2768009e: DropTypeUnknown",
                "   27981409: TargetInfoItemNoLine",
                "   23481a00: Health +26",
                "1 DropTypeOffhand",
                "   TargetInfoItemNumber 1091",
                "   TargetInfoItemType Sword (27)",
                "   TargetInfoProfession TargetInfoItemNotSent (0xb), \
                 TargetInfoItemTable Mesmer (5)",
                "   TargetInfoItemFile 9454 (0x24EE)",
                "   TargetInfoItemModel TargetInfoItemNotSent",
                "   TargetInfoItemDye 09 00 Silver",
                "   TargetInfoItemMaterial 3",
                "   TargetInfoItemValue 0",
                "   TargetInfoItemFlags 0x3E111100",
                "   TargetInfoItemNoWords",
                "2 DropTypeChestpiece",
                "   TargetInfoItemNumber 0",
                "6 DropTypeHeadpiece",
                "   TargetInfoItemNumber 1094",
            ]
        );
    }

    /// The profession as sent; the table's beside it, "Any" by its name.
    /// Catches a profession shown for an item that came without one.
    #[test]
    fn a_profession_not_sent_is_said_beside_the_tables() {
        let mesmer = || Some((5, Some("Mesmer".to_owned())));
        for (sent, table, want) in [
            (mesmer(), None, "Mesmer (5)"),
            (
                None,
                Some((ANY_PROFESSION, None)),
                "TargetInfoItemNotSent (0xb), TargetInfoItemTable AppearanceAny (0xb)",
            ),
        ] {
            let mut raw = item(false, &[], Vec::new()).raw;
            raw.profession = sent;
            raw.table_profession = table;
            let mut out = Vec::new();
            raw_rows(&mut out, &raw);
            let want = format!("   TargetInfoProfession {want}");
            assert!(out.iter().any(|r| shown(r) == want), "{want}");
        }
    }
}
