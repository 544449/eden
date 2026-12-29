//! The summary Eden would write against the summaries written after the same
//! messages, in a folder of logs.

use std::collections::BTreeMap;

use eden_account::msg::summary::SummaryRecord;
use eden_client::armory::CostumeSets;
use eden_core::Cursor;
use eden_link::own_state::OwnState;
use eden_network::game::build::ProtocolBuild;
use eden_network::game::typed::GameMessage;

use super::own_character;

/// Names the folder; unset, the test does nothing.
const LOGS_ENV: &str = "EDEN_SUMMARY_LOGS";

/// The bits and bytes a write does not set: offset and mask. Eden keeps the
/// received ones, so they cannot be compared.
const UNWRITTEN: [(usize, u8); 6] = [
    (0x1e, 0xFC),
    (0x1f, 0xFF),
    (0x21, 0xFF),
    (0x22, 0xFF),
    (0x23, 0xFF),
    (0x24, 0xFF),
];

fn comparable(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for (at, mask) in UNWRITTEN {
        if let Some(byte) = out.get_mut(at) {
            *byte &= !mask;
        }
    }
    out
}

/// `wrote` with everything a write sets another value: what the record could
/// have been before the first write of a log, which has none. With `stays`
/// (the place is not written there) the place is kept.
fn older(wrote: &[u8], stays: bool) -> Vec<u8> {
    let mut out = wrote.to_vec();
    let place = (0x02..0x08).chain(0x0c..0x1c).filter(|_| !stays);
    // The look but its primary profession, and every piece.
    for at in place.chain(0x08..0x0a).chain(0x25..wrote.len()) {
        out[at] ^= 0x55;
    }
    let flags = u16::from_le_bytes([out[0x1c], out[0x1d]]);
    // Level 0, another secondary profession, the first mode the other way.
    let flags = (flags & !(0x1F << 4)) ^ (0xF << 10 | 1 << 15);
    out[0x1c..0x1e].copy_from_slice(&flags.to_le_bytes());
    out[0x1e] ^= 0x03;
    out
}

/// One record of a log: its link, opcode and bytes.
fn record(line: &str) -> Option<(&str, u16, Vec<u8>)> {
    let columns: Vec<&str> = line.trim_end().split('\t').collect();
    let (&"PKT", side, opcode, hex) = (
        columns.get(2)?,
        columns.get(3)?,
        columns.get(4)?,
        columns.get(8)?,
    ) else {
        return None;
    };
    let digits: Vec<u8> = hex.bytes().filter(|b| *b != b' ').collect();
    let bytes = digits.chunks(2).map(|pair| {
        let pair = std::str::from_utf8(pair).ok()?;
        u8::from_str_radix(pair, 16).ok()
    });
    let code = u16::from_str_radix(opcode.trim_start_matches("0x"), 16).ok()?;
    Some((*side, code & 0x7FFF, bytes.collect::<Option<_>>()?))
}

/// The name (a map's key, never shown) and the summary of an `AtoC 7` or
/// `CtoA 9` whose name comes after `head` bytes.
fn summary(bytes: &[u8], head: usize) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut r = Cursor::new(bytes.get(head..)?);
    let units = usize::from(r.u16_le().ok()?);
    let name = r.take(units.checked_mul(2)?).ok()?.to_vec();
    let count = usize::from(r.u16_le().ok()?);
    Some((name, r.take(count).ok()?.to_vec()))
}

/// Every logged summary write, rebuilt by Eden from the messages before it
/// and that character's record before it ([`older`] for the first of a log):
/// equal but for the bytes a write does not set ([`UNWRITTEN`]). Prints counts
/// and offsets only.
///
/// A write whose instance began before its log is left out: Eden would not
/// write there either.
#[test]
fn logged_summary_writes_are_rebuilt_from_the_same_messages() {
    let Some(folder) = std::env::var_os(LOGS_ENV) else {
        return;
    };
    let zones = crate::maps_hud::map_tables().zone_kinds();
    assert!(zones.kind(0).is_some(), "the game program's zone table");
    let costumes = CostumeSets::client();
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .expect("the folder")
        .flatten()
        .map(|file| file.path())
        .collect();
    files.sort();
    let (mut equal, mut first, mut different, mut untold) = (0, 0, 0, 0);
    for (n, file) in files.iter().enumerate() {
        let text = std::fs::read(file).expect("a log");
        let text = String::from_utf8_lossy(&text);
        let mut held: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
        // The instance the link is in, and the one a redirect left.
        let (mut now, mut left) = (OwnState::default(), None);
        for (link, code, bytes) in text.lines().filter_map(record) {
            match (link, code) {
                ("StoC", _) => {
                    let mut cursor = Cursor::new(&bytes);
                    let message =
                        eden_network::game::decode::decode_for(ProtocolBuild::B38967, &mut cursor);
                    let typed = message.ok().map(|m| GameMessage::from_message(&m));
                    match typed {
                        Some(Ok(GameMessage::Redirect(_))) => {
                            left = Some(std::mem::take(&mut now));
                        }
                        Some(Ok(message)) => now.observe(&message),
                        _ => {}
                    }
                }
                ("AtoC", 7) => {
                    if let Some((name, blob)) = summary(&bytes, 26) {
                        held.insert(name, blob);
                    }
                }
                ("CtoA", 9) => {
                    let (name, wrote) = summary(&bytes, 6).expect("a CtoA 9");
                    let before = held.insert(name, wrote.clone());
                    let own = own_character(&now).or_else(|| own_character(left.as_ref()?));
                    let Some(own) = own else {
                        untold += 1;
                        continue;
                    };
                    let before = before.unwrap_or_else(|| {
                        first += 1;
                        older(&wrote, own.map == 1)
                    });
                    let before = SummaryRecord::received(&before).expect("version 8");
                    let ours = own.record(&before, &zones, &costumes);
                    let ours = match &ours {
                        Ok(Some(record)) => comparable(record.bytes()),
                        Ok(None) => {
                            println!("log {n}: nothing to write");
                            different += 1;
                            continue;
                        }
                        Err(why) => {
                            println!("log {n}: not written: {why}");
                            different += 1;
                            continue;
                        }
                    };
                    let theirs = comparable(&wrote);
                    let at: Vec<usize> = (0..ours.len().max(theirs.len()))
                        .filter(|i| ours.get(*i) != theirs.get(*i))
                        .collect();
                    if at.is_empty() {
                        equal += 1;
                    } else {
                        println!("log {n}: differs at {at:x?}");
                        different += 1;
                    }
                }
                _ => {}
            }
        }
    }
    println!("equal {equal} (first of a log {first}), different {different}, untold {untold}");
    assert!(equal > 0, "no summary in the folder");
    assert_eq!(different, 0);
}
