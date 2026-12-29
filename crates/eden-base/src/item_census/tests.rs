#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::io::Write;
use std::sync::{Arc, Mutex};

use eden_link::game::{
    CharacterMisc, ItemDetailHigh, ItemDetailLow, ItemMessage, TradeMessage, WordList,
};

use super::ItemCensus;

/// A writer the test reads back.
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Sink {
    fn lines(&self) -> Vec<String> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// The dye's model file id and model id (invented numbers).
const DYE_FILE: u32 = 0x1_2345;
const DYE_MODEL: u32 = 146;
/// "Vial of Dye"'s name words (invented id, a two-word id), unterminated
/// as `353`/`354` carry them.
const DYE_NAME: [u16; 2] = [0x8101, 0x2222];
/// The dye colour code: opcode `0x24e` over the colour (2).
const BLUE: u32 = 0x24e << 20 | 2;

fn low(item: u32, file_id: u32) -> ItemDetailLow {
    ItemDetailLow {
        item,
        file_id,
        item_type: 10,
        material: 0,
        field_22: 0,
        formula: 0,
        salvageable: 0,
        flags: 0x0100_0000,
        value: 50,
    }
}

fn high(model: u32, name: &[u16], codes: &[u32]) -> ItemDetailHigh {
    ItemDetailHigh {
        field_28: model,
        field_2c: 1,
        name: name.to_vec(),
        codes: codes.to_vec(),
    }
}

fn dye(item: u32) -> ItemMessage {
    ItemMessage::DetailAll(low(item, DYE_FILE), high(DYE_MODEL, &DYE_NAME, &[BLUE]))
}

/// Item packets → the census lines. A dye in a carried bag writes one line (its
/// codes, model ids, raw name words and Eden's shown name); the same dye again
/// writes nothing; a trader list's item is written as `trader`, its quote once
/// more with the price; a trade offer as `trade`; a customized item's literal
/// (a player name) is written as `<name>` in both strings; an item never placed
/// is written as `detail` when the log closes. Fails without dedupe (4 dye
/// lines), when the literal is written through, and when the detail is not held
/// for its context (no inventory line).
#[test]
fn item_packets_become_one_line_per_unique_item() {
    let sink = Sink::default();
    let mut census = ItemCensus::new(Box::new(sink.clone()));
    let messages = [
        ItemMessage::AddBag {
            inventory: 1,
            bag_type: eden_client::inventory::bag_type::INVENTORY,
            index: 0,
            bag_id: 7,
            slots: 20,
            item: 0,
        },
        dye(100),
        ItemMessage::Place {
            moved: false,
            inventory: 1,
            item: 100,
            bag_id: 7,
            slot: 0,
        },
        // The same dye in another slot: no line.
        dye(101),
        ItemMessage::Place {
            moved: false,
            inventory: 1,
            item: 101,
            bag_id: 7,
            slot: 1,
        },
        // A trader's list: another colour.
        ItemMessage::DetailAll(
            low(200, DYE_FILE),
            high(DYE_MODEL, &DYE_NAME, &[0x24e << 20 | 5]),
        ),
        ItemMessage::Service(CharacterMisc::Words {
            list: WordList::ItemList,
            words: vec![200],
        }),
        ItemMessage::Service(CharacterMisc::ServiceTrade {
            transaction: eden_client::vendor::service::TRADE_BUY,
            catalog: 0,
            values: [1, 0],
        }),
        ItemMessage::Service(CharacterMisc::TradeQuote {
            values: [200, 1234],
        }),
        // A customized weapon offered in a trade: "for Abc".
        ItemMessage::DetailAll(
            low(300, 0x5555),
            high(
                77,
                &[0x0a35, 0x0107, 0x41, 0x62, 0x63, 0x0001, 0],
                &[0x1234_5678],
            ),
        ),
        ItemMessage::Trade(TradeMessage::ItemReview {
            item: 300,
            quantity: 1,
        }),
        // Never placed.
        ItemMessage::DetailLow(low(400, 0x6666)),
    ];
    for m in &messages {
        census.observe(m);
    }
    drop(census);
    let lines = sink.lines();
    assert_eq!(lines.len(), 5, "{lines:#?}");
    assert!(lines[0].starts_with("{\"source\":\"inventory\",\"price\":null"));
    assert!(
        lines[0].contains("\"codes\":[\"24e00002\"]"),
        "{}",
        lines[0]
    );
    assert!(lines[0].contains("\"model_id\":146,\"model_file_id\":74565"));
    assert!(lines[0].contains("\"name\":\"8101 2222 0000\""));
    assert!(lines[0].contains("\"shown\":\"8101 2222 0000\""));
    assert!(lines[1].starts_with("{\"source\":\"trader\",\"price\":null"));
    assert!(lines[2].starts_with("{\"source\":\"quote\",\"price\":1234"));
    assert!(lines[2].contains("\"24e00005\""));
    assert!(lines[3].starts_with("{\"source\":\"trade\""));
    assert!(
        lines[3].contains("\"name\":\"0a35 0107 <name> 0001 0000\""),
        "{}",
        lines[3]
    );
    assert!(!lines[3].contains("0041"), "{}", lines[3]);
    assert!(lines[4].starts_with("{\"source\":\"detail\""));
    assert!(lines[4].contains("\"name\":null"));
}
