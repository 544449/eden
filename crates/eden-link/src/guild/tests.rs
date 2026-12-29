//! The guild table's sequence (`307`, `305`): the game
//! connect header's `unknown0`.

use super::GuildTable;
use crate::game::GuildMisc;

fn sequence(value: u32) -> GuildMisc {
    GuildMisc::Sequence { sequence: value }
}

/// The sequence: zero on a fresh login, raised only
/// upwards, reset by a `0`.
#[test]
fn the_sequence_only_rises_and_a_zero_resets_it() {
    let mut table = GuildTable::default();
    assert_eq!(table.sequence(), 0);
    table.apply(&sequence(7));
    table.apply(&sequence(3));
    assert_eq!(table.sequence(), 7);
    table.apply(&sequence(9));
    assert_eq!(table.sequence(), 9);
    table.apply(&sequence(0));
    assert_eq!(table.sequence(), 0);
}

/// `305 GuildReset` zeroes the rank and sequence; `281` leaves the sequence.
#[test]
fn a_guild_reset_clears_the_sequence_and_assign_none_keeps_it() {
    let mut table = GuildTable::default();
    table.apply(&sequence(5));
    table.apply(&GuildMisc::AssignNone);
    assert_eq!(table.sequence(), 5);
    table.apply(&GuildMisc::Reset);
    assert_eq!(table.sequence(), 0);
}

/// A new guild in the server's order, with synthetic names, keys and values:
/// after `204 {8}` the burst `305`, `289`, `280`, `287`, `303`, `307`, `285`
/// gives the new guild; the emblemer's `294` and `289` raise its level and
/// change its cape; `303` is the new announcement and its author; `302` the
/// hall's mission. Catches the record lost to the burst's `305` arriving after
/// it, a `294` that misses the record, a new cape not kept, the author dropped.
#[test]
fn a_new_guild_then_its_cape_announcement_and_hall_in_message_order() {
    use crate::game::{GuildData, GuildKey, GuildStat};
    use eden_network::game::typed::EncodedText;
    const OWN: u16 = 4;
    let key = GuildKey::new([0x5a; 16]);
    let text = |s: &str| EncodedText(s.encode_utf16().collect());
    let data = |cape: ([u8; 5], u16, u8)| GuildMisc::Data {
        data: GuildData {
            guild: OWN,
            key,
            name: text("Order Of Tests"),
            tag: text("OOT"),
            head: vec![1, 2],
            cape,
            tail: vec![0, 0, 0, 0, 0, 0],
        },
        full: true,
    };
    let mut table = GuildTable::default();
    // The create's answer.
    for message in [
        GuildMisc::Reset,
        data(([0; 5], 0, 0)),
        GuildMisc::Assign {
            guild: OWN,
            key,
            rank: 0,
        },
        GuildMisc::EventAdd {
            value: 1,
            text: text("founded"),
        },
        GuildMisc::Motd {
            text: text(""),
            author: text(""),
        },
        sequence(1),
        GuildMisc::ClientRank { rank: 0 },
    ] {
        table.apply(&message);
    }
    assert!(table.has_guild());
    assert_eq!(table.own().map(|r| (r.index, r.level)), Some((OWN, 1)));
    assert_eq!(table.roster().events().len(), 1);
    // The emblemer's Accept.
    table.apply(&GuildMisc::Stat {
        guild: OWN,
        stat: GuildStat::Level(2),
    });
    let cape = ([1, 2, 3, 4, 5], 0x0102, 6);
    table.apply(&data(cape));
    table.apply(&GuildMisc::Stat {
        guild: OWN,
        stat: GuildStat::Level(2),
    });
    assert_eq!(table.own().map(|r| (r.level, r.cape)), Some((2, cape)));
    // The announcement and its author.
    table.apply(&GuildMisc::Motd {
        text: text("Welcome"),
        author: text("Synthetic Author"),
    });
    let (motd, author) = table.roster().motd();
    assert_eq!(
        (motd, author),
        (&text("Welcome"), &text("Synthetic Author"))
    );
    // The hall petition's mission; the hall reads it once the guild's level
    // passes the floor.
    table.apply(&GuildMisc::Mission { mission: 0x51 });
    assert_eq!(table.hall_mission(), super::NO_HALL_MISSION, "level 2");
    let past_floor = u8::try_from(super::HALL_LEVEL_FLOOR.saturating_add(1)).unwrap_or(u8::MAX);
    table.apply(&GuildMisc::Stat {
        guild: OWN,
        stat: GuildStat::Level(past_floor),
    });
    assert_eq!(table.hall_mission(), 0x51);
}

/// `289`'s last word marks the record a guest's (bit 0) and the
/// hall's guild (bit 1); being in one's own hall is a guild-hall map (type 4)
/// with the player's own record not a guest's. Catches the flag word read from
/// another field, the guest bit ignored, or the test passing outside a guild
/// hall.
#[test]
fn the_full_records_flags_answer_in_my_guild_hall() {
    use super::{MISSION_TYPE_GUILD_HALL, record_flag};
    use crate::game::{GuildData, GuildKey};
    use eden_network::game::typed::EncodedText;
    const OWN: u16 = 4;
    const HOST: u16 = 9;
    let text = |s: &str| EncodedText(s.encode_utf16().collect());
    let data = |guild: u16, key: [u8; 16], flags: u32| GuildMisc::Data {
        data: GuildData {
            guild,
            key: GuildKey::new(key),
            name: text("G"),
            tag: text("G"),
            head: vec![0x28, 0],
            cape: ([0; 5], 0, 0),
            tail: vec![0, 0, 0, 0, 0, flags],
        },
        full: true,
    };
    let mut table = GuildTable::default();
    table.apply(&GuildMisc::Assign {
        guild: OWN,
        key: GuildKey::new([1; 16]),
        rank: 0,
    });
    table.apply(&data(OWN, [1; 16], record_flag::WIRE_HALL));
    assert_eq!(table.hall_guild(), Some(OWN));
    assert!(!table.is_guest());
    assert!(table.in_my_guild_hall(MISSION_TYPE_GUILD_HALL));
    assert!(!table.in_my_guild_hall(2), "an explorable area");
    // A guest in another guild's hall: the own record flagged guest.
    table.apply(&data(HOST, [2; 16], record_flag::WIRE_HALL));
    table.apply(&data(OWN, [1; 16], record_flag::WIRE_GUEST));
    assert_eq!(table.hall_guild(), Some(HOST));
    assert!(table.is_guest());
    assert!(!table.in_my_guild_hall(MISSION_TYPE_GUILD_HALL));
    assert_eq!(
        table.own().map(|r| r.flags),
        Some(record_flag::FULL | record_flag::GUEST)
    );
}

/// The alliance's list: the own guild alone as its leader while there is
/// none, then every member the server names, the leader first; a member's
/// entry ends the alliance invitations and keeps the other members; the own
/// guild's removal and leaving the guild end it. Catches members lost to the
/// next one, a leader looked for by another rank, no row without an alliance.
#[test]
fn the_alliance_keeps_every_member_with_its_leader_first() {
    use super::roster::ally_rank::{LEADER, MEMBER};
    use crate::game::GuildKey;
    use eden_network::game::typed::EncodedText;
    let key = |n: u8| GuildKey::new([n; 16]);
    let add = |guild: u16, rank| GuildMisc::AllianceMemberAdd {
        guild,
        key: key(u8::try_from(guild).unwrap_or_default()),
        rank,
        value: 0,
    };
    let rows = |t: &GuildTable| -> Vec<(u16, u8)> {
        t.alliance().iter().map(|a| (a.guild, a.rank)).collect()
    };
    let assign = GuildMisc::Assign {
        guild: 1,
        key: key(1),
        rank: 5,
    };
    let mut table = GuildTable::default();
    assert_eq!(rows(&table), []);
    assert_eq!(table.alliance_leader(), None);
    table.apply(&assign);
    assert_eq!(rows(&table), [(1, LEADER)]);
    assert_eq!(table.alliance_leader(), Some(1));
    for id in [0, 1] {
        table.apply(&GuildMisc::InviteAdd {
            key: key(9),
            name: EncodedText::default(),
            tag: EncodedText::default(),
            inviter: EncodedText::default(),
            values: [0, 0],
            id,
        });
    }
    let mut arrived = || -> Vec<u8> {
        let new = table.roster_mut().take_arrived();
        new.iter().map(|i| i.kind).collect()
    };
    assert_eq!(arrived(), [0, 1], "each new invitation once");
    assert_eq!(arrived(), []);
    for message in [add(1, MEMBER), add(2, LEADER), add(3, MEMBER)] {
        table.apply(&message);
    }
    assert_eq!(rows(&table), [(2, LEADER), (1, MEMBER), (3, MEMBER)]);
    assert_eq!(table.alliance_leader(), Some(2));
    let kinds: Vec<u8> = table
        .roster()
        .invitations()
        .iter()
        .map(|i| i.kind)
        .collect();
    assert_eq!(kinds, [1], "the guest invitation stays");
    table.apply(&GuildMisc::AllianceMemberRemove { key: key(1) });
    assert_eq!(rows(&table), [(1, LEADER)]);
    table.apply(&add(2, LEADER));
    table.apply(&GuildMisc::AssignNone);
    assert_eq!(rows(&table), []);
}
