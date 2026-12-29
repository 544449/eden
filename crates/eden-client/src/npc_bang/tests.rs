//! The quest NPC's bang.

use super::*;

/// **THE FILE COLUMN IS PICKED BY THE CLASS FLAGS, `0x40` FIRST**, and a value
/// past the table's rows has none (the client asserts). Over the made-up rows
/// (bang `k`: `1000 + 10k`, `+1`, `+2`; four bangs). Catches `0x80` checked
/// first, the column index off by one, the table bound `<=`.
#[test]
fn the_bang_file_follows_the_class_flags_and_the_table_bound() {
    use_test_bangs();
    assert_eq!(file(0, 0), Some(1000));
    assert_eq!(file(1, SECOND_COLUMN_FLAG), Some(1011));
    assert_eq!(file(2, THIRD_COLUMN_FLAG), Some(1022));
    assert_eq!(
        file(3, SECOND_COLUMN_FLAG | THIRD_COLUMN_FLAG),
        Some(1031),
        "0x40 wins"
    );
    assert_eq!(
        file(3, 0x10 | 0x20),
        Some(1030),
        "other bits pick the first column"
    );
    assert_eq!(file(4, 0), None);
    assert_eq!(file(u32::MAX, 0), None);
}

/// Without a test table the client's eight bangs stand: bangs 0 and 5 share
/// their files, as do 3 and 4, and past the eighth there is none.
#[test]
fn the_client_bangs_stand_without_a_test_table() {
    for flags in [0, SECOND_COLUMN_FLAG, THIRD_COLUMN_FLAG] {
        assert_eq!(file(0, flags), file(5, flags));
        assert_eq!(file(3, flags), file(4, flags));
    }
    assert_eq!(file(0, 0), Some(22568));
    assert_eq!(file(7, THIRD_COLUMN_FLAG), Some(333_487));
    assert_eq!(file(8, 0), None);
}

/// **ONE BANG PER AGENT, REPLACED, THEN GONE**: an NPC offered a quest gets
/// its bang; a second `0x0B` of another value replaces it (the old id's
/// link removed first); the same value again changes nothing; `0x0C` (the
/// quest accepted, or reported) takes it; an NPC never notified has none.
/// The links follow: a held link of the old value is dropped and the new
/// one made. Catches two links kept for one agent, a repeat re-made, `0x0C`
/// ignored.
#[test]
fn an_npcs_bang_comes_changes_and_goes() {
    const GIVER: u32 = 30;
    const BYSTANDER: u32 = 31;
    let mut bangs = Bangs::default();
    bangs.available(GIVER, 0);
    assert_eq!(bangs.get(GIVER), Some(0));
    assert_eq!(bangs.get(BYSTANDER), None);
    let mut held = BTreeMap::new();
    assert_eq!(
        bangs.changes(&held),
        Changes {
            drop: vec![],
            make: vec![(GIVER, 0)]
        }
    );
    held.insert(GIVER, 0);
    assert_eq!(
        bangs.changes(&held),
        Changes::default(),
        "held: nothing to do"
    );
    bangs.available(GIVER, 0);
    assert_eq!(
        bangs.changes(&held),
        Changes::default(),
        "a repeat is flags 1"
    );
    bangs.available(GIVER, 3);
    assert_eq!(
        bangs.changes(&held),
        Changes {
            drop: vec![GIVER],
            make: vec![(GIVER, 3)]
        }
    );
    held.insert(GIVER, 3);
    bangs.unavailable(GIVER);
    assert_eq!(bangs.get(GIVER), None);
    assert_eq!(
        bangs.changes(&held),
        Changes {
            drop: vec![GIVER],
            make: vec![]
        }
    );
}

/// **THE BANG OWNS THE QUEST STATUS BIT** (`status::QUEST`, what the test
/// type's mask `4` admits): set by `0x0B` of any value, kept through a
/// replacement, cleared by `0x0C`; never on an agent with no bang, and no other
/// bit. Catches the bit read from the value (bang `0` is falsy), kept after
/// `0x0C`, or a whole status word.
#[test]
fn the_bang_sets_the_quest_status_bit_until_it_goes() {
    use crate::agent_text::filter::status;
    const GIVER: u32 = 30;
    const BYSTANDER: u32 = 31;
    let mut bangs = Bangs::default();
    assert_eq!(bangs.status(GIVER), 0);
    bangs.available(GIVER, 0);
    assert_eq!(bangs.status(GIVER), status::QUEST);
    assert_eq!(bangs.status(BYSTANDER), 0);
    bangs.available(GIVER, 6);
    assert_eq!(bangs.status(GIVER), status::QUEST, "replaced, still set");
    bangs.unavailable(GIVER);
    assert_eq!(bangs.status(GIVER), 0);
}
