//! The catalogue's code streams: a synthetic table, then the live
//! the game executable beside `EDEN_GAME_DAT` (skipped, and said so, without one).

use super::*;
use crate::retail_dat::plain;
/// The game executable beside `EDEN_GAME_DAT`, as the window's host finds it.
pub(crate) fn live_catalogue() -> Option<PvpCatalogue> {
    let dat = crate::retail_dat::game_dat()?;
    let exe = std::path::Path::new(&dat).with_file_name("Gw.exe");
    Some(PvpCatalogue::open(&exe).expect("the catalogue reads"))
}

/// A record's count and pointer give its stream; a zero, oversize or
/// unreadable one is empty.
///
/// Fails when the count is read at the pointer's offset.
#[test]
fn code_streams_follow_count_and_pointer() {
    let mut table = vec![0u8; ITEM_STRIDE * 3];
    let put = |t: &mut Vec<u8>, at: usize, v: u32| t[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut table, ITEM_CODE_COUNT, 2);
    put(&mut table, ITEM_CODE_STREAM, 0x40_1000);
    put(&mut table, ITEM_STRIDE + ITEM_CODE_COUNT, MAX_CODES + 1);
    put(&mut table, ITEM_STRIDE + ITEM_CODE_STREAM, 0x40_1000);
    let read = |va: u64, len: u32| {
        (va == 0x40_1000 && len == 8).then(|| {
            [0x2790_0905u32, 7]
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect()
        })
    };
    let streams = code_streams(
        &table,
        ITEM_STRIDE,
        (ITEM_CODE_COUNT, ITEM_CODE_STREAM),
        &read,
    );
    assert_eq!(streams, [vec![0x2790_0905, 7], vec![], vec![]]);
}

/// The LIVE source (the game executable the window's host reads in game): the
/// listed items and unlocks carry their code streams, which the names and
/// stat lines are composed from.
#[test]
fn the_live_catalogue_keeps_every_code_stream() {
    let Some(cat) = live_catalogue() else {
        return;
    };
    let items: Vec<u32> = (1..u32::try_from(ITEM_COUNT).unwrap())
        .filter(|&i| cat.item(i).is_some_and(|d| d.model_file != 0))
        .collect();
    let with_codes = items
        .iter()
        .filter(|&&i| !cat.item_codes(i).is_empty())
        .count();
    assert!(
        with_codes * 10 >= items.len() * 9,
        "{with_codes} of {} items have codes",
        items.len()
    );
    let unlocks: Vec<u32> = (1..u32::try_from(UNLOCK_COUNT).unwrap())
        .filter(|&i| cat.unlock(i).is_some_and(|d| d.model_file != 0))
        .collect();
    let with_codes = unlocks
        .iter()
        .filter(|&&i| !cat.unlock_codes(i).is_empty())
        .count();
    assert!(
        with_codes * 10 >= unlocks.len() * 9,
        "{with_codes} of {} unlocks have codes",
        unlocks.len()
    );
}

/// The rune names the client's tables give.
struct LiveTexts(crate::inventory::naming::ItemTexts);

impl crate::inventory::naming::ItemTables for LiveTexts {
    fn attribute_name(&self, _: u32) -> Option<u32> {
        None
    }
    fn skill(&self, _: u32) -> Option<&crate::skill::SkillRecord> {
        None
    }
    fn rune_name(&self, rune: u32) -> Option<u32> {
        self.0.attribute_text(rune)
    }
    fn upgrade_text(&self, index: u32) -> Option<u32> {
        self.0.description_text(index)
    }
}

/// The LIVE source decoded: the game executable and the archive the window uses in
/// game, each row composed as the client composes it and decoded through
/// the string service. Base items read "`PvP` …"; the inscriptions read
/// "Inscription: …", each its own.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT)"]
fn the_live_rows_decode_to_their_own_names() {
    use crate::inventory::naming::{coded_name_with, flag};
    use crate::ui_strings::{Language, StringKey, StringService};
    let Some(cat) = live_catalogue() else {
        return;
    };
    let dat = std::path::PathBuf::from(std::env::var_os("EDEN_GAME_DAT").expect("set"));
    let exe = dat.with_file_name("Gw.exe");
    let texts = LiveTexts(crate::inventory::naming::ItemTexts::client().clone());
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut decode = |w: crate::ui_strings::WireText| -> String {
        let h = s.submit_wire(w);
        s.request(StringKey::Wire(h));
        let start = std::time::Instant::now();
        let text = loop {
            if let Some(l) = s.poll().into_iter().find(|l| l.key == StringKey::Wire(h)) {
                break l.result.map_or_default(|t| plain(&t));
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "nothing landed"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        s.release(h);
        text
    };
    let staff = (1..u32::try_from(ITEM_COUNT).unwrap())
        .filter_map(|i| {
            cat.item_entry(i)
                .filter(|_| cat.item(i).is_some_and(|d| d.model_file != 0))
        })
        .map(|it| coded_name_with(&it, flag::NONE, 0, &texts).map_or_default(&mut decode))
        .find(|n| n.contains("Water Staff"));
    assert!(
        staff.is_some_and(|n| n.starts_with("PvP")),
        "a base item decodes"
    );
    let inscriptions: Vec<String> = (1..u32::try_from(UNLOCK_COUNT).unwrap())
        .filter(|&i| {
            cat.unlock(i)
                .is_some_and(|d| d.model_file != 0 && d.family & 0x400_0000 != 0)
        })
        .filter_map(|i| cat.unlock_entry(i))
        .filter_map(|it| coded_name_with(&it, flag::NONE, 0, &texts).map(&mut decode))
        .collect();
    println!(
        "{} inscriptions, e.g. {:?}",
        inscriptions.len(),
        inscriptions.iter().take(4).collect::<Vec<_>>()
    );
    let own = inscriptions
        .iter()
        .filter(|n| n.starts_with("Inscription:"))
        .count();
    assert!(
        own * 2 > inscriptions.len(),
        "{own} of {} read \"Inscription: …\"",
        inscriptions.len()
    );
    let distinct: std::collections::BTreeSet<&String> = inscriptions.iter().collect();
    assert!(distinct.len() * 2 > inscriptions.len(), "each its own name");
}

/// The upgrade lists' captions by base type and
/// list: a staff (`0x1a`) gives Staff Heads / Staff Wrappings, every type's
/// inscription list "Inscriptions" (`0x9be2`), a shield (`0x18`) only a
/// second-list caption, an unknown type none.
///
/// Fails when the staff's pair is swapped.
#[test]
fn captions_follow_the_base_type_and_the_list() {
    let [first, second, inscription] = UNLOCK_FAMILIES;
    assert_eq!(unlock_description(0x1a, first), Some(0x21b3));
    assert_eq!(unlock_description(0x1a, second), Some(0x21bf));
    assert_eq!(unlock_description(0x1a, inscription), Some(0x9be2));
    assert_eq!(unlock_description(TYPE_UNSET, inscription), Some(0x9be2));
    assert_eq!(unlock_description(2, first), Some(0x21b0));
    assert_eq!(unlock_description(0x24, second), Some(0x9a74));
    assert_eq!(unlock_description(0x10, first), Some(0xd1d5));
    assert_eq!(unlock_description(0x10, second), Some(0x21b5));
    assert_eq!(unlock_description(0x18, first), None);
    assert_eq!(unlock_description(0x18, second), Some(0x9aed));
    assert_eq!(unlock_description(TYPE_UNSET, first), None);
}

/// Each arm falls through to "the upgrade's type is the base's": a staff
/// (`0x1a`) takes its own heads and wrappings (type `0x1a`) and its
/// inscriptions (`0x25` / `0x28` / `0x29`), not an axe's (2); armour (`0x10`)
/// its runes (0) and its own type.
///
/// Fails with the arms alone (no fall-through).
#[test]
fn an_upgrade_of_the_base_items_own_type_fits() {
    assert!(accepts_upgrade(0x1a, 0x1a));
    assert!(accepts_upgrade(0x1a, 0x29));
    assert!(!accepts_upgrade(0x1a, 2));
    assert!(accepts_upgrade(0x10, 0));
    assert!(accepts_upgrade(0x10, 0x10));
    assert!(!accepts_upgrade(0x10, 5));
    assert!(accepts_upgrade(2, 2) && accepts_upgrade(2, 0x26));
    assert!(accepts_upgrade(TYPE_UNSET, 7));
}
