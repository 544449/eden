//! The bug report's "target equipment": the selected character's worn items,
//! else (nothing selected) the player's own, printed as the server sent them
//! (`eden_client::inventory::naming::readout`).
//!
//! The slots are those the equipment messages set
//! (`SessionWorld::equipment_ids`), read when the grab starts. The names and
//! lines are then asked of the string service in the UI's language, and the
//! grab waits for them a moment ([`TEXT_WAIT_FRAMES`]); one that did not come
//! is printed as its coded words. A mark's triage keeps the grab's print.
//!
//! Eden-original.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use eden_client::armory::EQUIP_SLOTS;
use eden_client::inventory::naming::readout::Readout;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle, WireText};
use eden_ui::game::strings::plain_text;

use super::MapView;
use crate::world_ui::WorldUi;

/// How many frames a grab waits for its item texts.
const TEXT_WAIT_FRAMES: u32 = 60;

/// A grab's target equipment, its texts on the way.
#[derive(Debug)]
pub(super) struct TargetItems {
    /// Whose it is.
    head: String,
    /// `None`: no equipment message came for that agent.
    readout: Option<Readout>,
    language: Language,
    /// The strings asked for that are not in yet.
    waiting: Vec<(WireHandle, WireText)>,
    texts: BTreeMap<WireText, String>,
    /// Frames since they were asked for.
    frames: u32,
}

impl TargetItems {
    /// `agent`'s print, its strings asked for (none without a text table).
    fn ask(
        (agent, selected): (u32, bool),
        held: Option<(usize, Readout)>,
        service: &mut StringService,
    ) -> Self {
        let whose = if selected {
            "the selected target"
        } else {
            "nothing selected: the player's own character"
        };
        let sent = held.as_ref().map_or_else(
            || "no equipment message came for it".to_owned(),
            |(slots, _)| {
                format!(
                    "{slots} of {EQUIP_SLOTS} slots, as the server's equipment messages set \
                     them"
                )
            },
        );
        let language = service.language();
        let mut waiting = Vec::new();
        for text in held.iter().flat_map(|(_, readout)| readout.texts()) {
            let handle = service.submit_wire(text.clone());
            if service.request_in(StringKey::Wire(handle), language) {
                waiting.push((handle, text));
            } else {
                service.release(handle);
            }
        }
        Self {
            head: format!("agent {agent} ({whose}): {sent}"),
            readout: held.map(|(_, readout)| readout),
            language,
            waiting,
            texts: BTreeMap::new(),
            frames: 0,
        }
    }

    /// Takes the strings that came.
    fn take(&mut self, service: &mut StringService) {
        let waiting = &mut self.waiting;
        let language = self.language;
        let landed = service.poll_in(|l, key| {
            l == language && waiting.iter().any(|&(h, _)| StringKey::Wire(h) == key)
        });
        for (_, landed) in landed {
            let at = waiting
                .iter()
                .position(|&(h, _)| StringKey::Wire(h) == landed.key);
            let Some(at) = at else { continue };
            let (handle, text) = waiting.swap_remove(at);
            service.release(handle);
            if let Ok(shown) = landed.result {
                self.texts.insert(text, plain_text(&shown));
            }
        }
    }

    /// One frame of the wait; whether it is over.
    fn frame(&mut self, service: &mut StringService) -> bool {
        self.take(service);
        self.frames = self.frames.saturating_add(1);
        self.waiting.is_empty() || self.frames >= TEXT_WAIT_FRAMES
    }

    /// The report's section, the strings still out given up.
    fn print(mut self, service: &mut StringService) -> String {
        self.take(service);
        for (handle, _) in self.waiting.drain(..) {
            service.release(handle);
        }
        let mut out = format!("\n--- target equipment ---\n{}\n", self.head);
        if let Some(readout) = self.readout.as_ref() {
            for line in readout.lines(&|text| self.texts.get(text).cloned()) {
                let _ = writeln!(out, "{line}");
            }
        }
        out
    }
}

impl MapView {
    /// The grab starts: its target equipment read and the texts asked for.
    /// None without a session or the world's interface.
    pub(super) fn ask_target_items(&mut self) {
        let (Some(world), Some(overlay)) = (self.session_world.as_ref(), self.overlay.as_mut())
        else {
            return;
        };
        self.bug.asked = overlay
            .with_content_strings(|ui: &mut WorldUi, _, _, service| {
                let whose = ui.readout_agent()?;
                let held = world
                    .equipment_ids(whose.0)
                    .map(|ids| (ids.len(), ui.worn_readout(&ids)));
                Some(TargetItems::ask(whose, held, service))
            })
            .flatten();
    }

    /// One frame of a grab: whether its target equipment is ready to print.
    pub(in crate::map_view) fn target_items_ready(&mut self) -> bool {
        let (Some(asked), Some(overlay)) = (self.bug.asked.as_mut(), self.overlay.as_mut()) else {
            return true;
        };
        overlay
            .with_content_strings(|_: &mut WorldUi, _, _, service| asked.frame(service))
            .unwrap_or(true)
    }

    /// The grab's section, once; empty without one.
    pub(in crate::map_view) fn take_target_items(&mut self) -> String {
        let (Some(asked), Some(overlay)) = (self.bug.asked.take(), self.overlay.as_mut()) else {
            return String::new();
        };
        overlay
            .with_content_strings(|_: &mut WorldUi, _, _, service| asked.print(service))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use eden_client::armory::EquipSlot;
    use eden_client::inventory::naming::NoTables;
    use eden_client::inventory::naming::readout::{TableRow, WornSlot};

    use super::*;

    fn asked(service: &mut StringService) -> TargetItems {
        let slots = EquipSlot::BY_CHAR_SLOT.map(|slot| WornSlot {
            slot,
            id: 0,
            item: None,
            table: None,
        });
        let readout = Readout::of(&slots, &NoTables);
        TargetItems::ask((37, true), Some((slots.len(), readout)), service)
    }

    /// A grab waits for its texts, but not for good: with one that never
    /// comes it goes on after [`TEXT_WAIT_FRAMES`] and gives the string back.
    /// Catches a bug report that never opens, and a text kept for good.
    #[test]
    fn a_text_that_never_comes_holds_the_report_only_a_moment() {
        let mut service = StringService::unavailable();
        let mut items = asked(&mut service);
        assert!(items.frame(&mut service), "nothing to wait for");
        let text = eden_client::guild_window::seal(vec![0x279d, 0]).expect("a coded string");
        items.waiting = vec![(service.submit_wire(text.clone()), text)];
        items.frames = 0;
        for frame in 1..TEXT_WAIT_FRAMES {
            assert!(!items.frame(&mut service), "frame {frame}");
        }
        assert!(items.frame(&mut service), "given up");
        let _ = items.print(&mut service);
        assert_eq!(service.wires(), 0);
    }

    /// Frames until `items` waits for no text any more.
    fn until_read(items: &mut TargetItems, service: &mut StringService) {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(16));
            // The scene's own poll, which takes the results off the worker.
            let _ = service.poll();
            if items.frame(service) {
                break;
            }
        }
    }

    /// A sword with fourteen words, and the leg armor in the left hand's place,
    /// asked, waited for and printed in the game's own words, within the
    /// wait. Catches a word's text on another word, a name the string service
    /// never gets, and the looked-up name printed as sent.
    #[test]
    #[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT)"]
    fn looked_up_items_print_in_the_games_words() {
        use eden_client::inventory::{HighDetail, Item, ItemData, NO_PROFESSION};
        use eden_client::pvp_catalogue::PvpCatalogue;
        use eden_client::skill::SkillData;

        let dat = std::env::var_os("EDEN_GAME_DAT").expect("EDEN_GAME_DAT");
        let dat = std::path::PathBuf::from(dat);
        let exe = dat.with_file_name("Gw.exe");
        let tables = SkillData::from_exe(&exe).expect("the exe's tables");
        let rows = PvpCatalogue::open(&exe).expect("the PvP item table");
        let mut service =
            StringService::open(&dat, &exe, Language::ENGLISH).expect("the string service");
        let item = |data, high| Item {
            data,
            quantity: 1,
            formula: 0,
            salvageable: 0,
            high,
            at: None,
            profession: NO_PROFESSION,
            customized: false,
        };
        let sword = item(
            ItemData {
                file_id: 9454,
                item_type: 27,
                material: 3,
                color: 9,
                value: 0,
                flags: 0x3e11_1100,
            },
            Some(HighDetail {
                model_id: 18114,
                count: 1,
                name: eden_client::guild_window::seal(vec![0x279d, 0]),
                codes: vec![
                    0x2798_1409,
                    0x24b8_0200,
                    0x2768_009e,
                    0x2408_0098,
                    0x2530_0130,
                    0x2468_01e2,
                    0x2408_00dd,
                    0x2530_01bb,
                    0x2348_1a00,
                    0x2408_015c,
                    0x2532_02b8,
                    0x22d8_0005,
                    0xa7a8_160f,
                    0xa498_7800,
                ],
            }),
        );
        let legs = item(
            ItemData {
                file_id: 425,
                item_type: 19,
                material: 9,
                color: 9,
                value: 0,
                flags: 0x3011_1106,
            },
            None,
        );
        let worn = |slot, id, item, table| WornSlot {
            slot,
            id,
            item: Some(item),
            table,
        };
        let row = rows.item(91).map(|d| TableRow {
            row: 91,
            name_id: d.name_id,
            profession: d.profession,
        });
        let readout = Readout::of(
            &[
                worn(EquipSlot::RightHand, 1090, &sword, None),
                worn(EquipSlot::LeftHand, 1091, &legs, row),
            ],
            &tables,
        );
        let mut items = TargetItems::ask((37, true), Some((2, readout)), &mut service);
        assert!(!items.waiting.is_empty(), "its texts were asked for");
        until_read(&mut items, &mut service);
        println!("{} frames", items.frames);
        let text = items.print(&mut service);
        println!("{text}");
        for part in [
            "\n1090 | 0 right hand | Cruel PvP Sword of Fortitude | ",
            " | 27 Sword | not sent (0xb) | 9454 (0x24EE) | 18114 | 09 00 Silver | 3 | 0 | \
             0x3E111100 | Slashing Dmg: 15-22 (Requires 9 Swordsmanship); Lengthens Deep Wound",
            "2768009e (op 0x276, 0, 158): unknown\n",
            "25300130 (op 0x253, 1, 48): the name becomes Cruel PvP Sword\n",
            "23481a00 (op 0x234, 26, 0): Health +26\n",
            "a4987800 (op 0x249, 120, 0): Damage +20%\n",
            "\n1091 | 1 left hand | PvP Theatrical Hose (looked up, not sent) | common | \
             19 Leg armor | not sent (0xb), table: Mesmer (5) | 425 (0x1A9) | ",
        ] {
            assert!(text.contains(part), "{part}");
        }
        assert!(!text.contains("text not read"));
    }

    /// The section names whose equipment it is and lists every slot; an
    /// agent no equipment message came for says so. Catches an empty slot left
    /// out, and silence where nothing was sent.
    #[test]
    fn the_section_says_whose_equipment_it_is_and_what_never_came() {
        let mut service = StringService::unavailable();
        let text = asked(&mut service).print(&mut service);
        assert!(
            text.starts_with(
                "\n--- target equipment ---\nagent 37 (the selected target): 9 of 9 slots, "
            ),
            "{text}"
        );
        assert_eq!(text.matches(" | empty\n").count(), EQUIP_SLOTS, "{text}");
        let text = TargetItems::ask((12, false), None, &mut service).print(&mut service);
        assert!(
            text.ends_with("own character): no equipment message came for it\n"),
            "{text}"
        );
    }
}
