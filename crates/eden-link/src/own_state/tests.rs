//! What the server's messages leave in the tracker. Values invented.

use super::{OWN_SLOTS, OwnState};
use crate::guild::{HALL_LEVEL_FLOOR, record_flag};
use eden_core::Cursor;
use eden_network::game::typed::{
    AgentId, CharacterMisc, EncodedText, GameMessage, GuildData, GuildKey, GuildMisc,
    ItemDetailLow, ItemMessage, MiscMessage,
};

const PLAYER: u32 = 3;
const AGENT: u32 = 40;
const OTHER_AGENT: u32 = 41;
const CHEST: u32 = 900;
const HAT: u32 = 901;

fn see(own: &mut OwnState, messages: impl IntoIterator<Item = GameMessage>) {
    for message in messages {
        own.observe(&message);
    }
}

/// `89`, as the wire has it: only the decoder makes one.
fn class(player: u32, agent: u32, appearance: u32) -> GameMessage {
    let mut wire = 89u16.to_le_bytes().to_vec();
    for word in [player, agent, appearance] {
        wire.extend(word.to_le_bytes());
    }
    wire.push(0);
    wire.extend([0; 8 + 2]);
    let message = eden_network::game::decode::decode(&mut Cursor::new(&wire)).expect("a row");
    GameMessage::from_message(&message).expect("typed")
}

fn map(mission: u16, map: u8) -> GameMessage {
    GameMessage::MapData {
        agent: AgentId(PLAYER),
        map_id: mission,
        bytes: [map, 0, 0],
        word_10: 0,
        tail: None,
    }
}

fn item(item: u32, file_id: u32) -> GameMessage {
    GameMessage::Item(ItemMessage::DetailLow(ItemDetailLow {
        item,
        file_id,
        item_type: 0,
        material: 7,
        field_22: 0x0102,
        formula: 0,
        salvageable: 0,
        flags: 4,
        value: 0,
    }))
}

fn level(agent: u32, value: u32) -> GameMessage {
    GameMessage::Item(ItemMessage::AgentNotify {
        id: 0x24,
        agent,
        src: 0,
        value,
        float: false,
    })
}

fn stat_vis(value: u32, mask: u32) -> GameMessage {
    GameMessage::Item(ItemMessage::StatVis { value, mask })
}

fn badge(player: u16, set: u32, clear: u32) -> GameMessage {
    GameMessage::Misc(MiscMessage::Character(CharacterMisc::BadgeUpdate {
        a: player,
        values: [set, clear],
    }))
}

fn guild(message: GuildMisc) -> GameMessage {
    GameMessage::Misc(MiscMessage::Guild(message))
}

fn slots(chest: u32, hat: u32) -> GameMessage {
    let mut slots = [0; OWN_SLOTS];
    (slots[2], slots[8]) = (chest, hat);
    GameMessage::EquipInitPlayer {
        agent: AgentId(AGENT),
        slots,
    }
}

/// The equipment and the level may come before the player's own row, other
/// players' never count, and the mask words change only their bits.
///
/// Fails when the last class row is taken whoever's it is.
#[test]
fn only_the_players_own_messages_count() {
    let mut own = OwnState::default();
    see(
        &mut own,
        [
            map(55, 0),
            item(CHEST, 1234),
            slots(CHEST, 0),
            level(AGENT, 12),
            level(OTHER_AGENT, 20),
            class(PLAYER, AGENT, 0x0040_0001),
            class(PLAYER + 1, OTHER_AGENT, 0x0050_0002),
            GameMessage::Professions {
                agent: AgentId(AGENT),
                primary: 4,
                secondary: 5,
            },
            GameMessage::StartLocation { value: 77 },
            stat_vis(0xFF, 0xFF),
            stat_vis(0, 1 << 3),
            badge(3, 0b101, 0),
            badge(3, 0, 0b001),
            badge(4, 0b010, 0),
        ],
    );
    let instance = own.instance().expect("told");
    assert_eq!((instance.mission, instance.map), (55, 0));
    assert_eq!(own.appearance(), Some(0x0040_0001));
    assert_eq!(own.level(), Some(12));
    assert_eq!(own.professions(), Some((4, 5)));
    assert_eq!(own.start_token(), Some(77));
    assert_eq!(own.stat_vis(), Some(0xF7));
    assert_eq!(own.badges(), 0b100);
}

/// A slot whose item was not told leaves the whole equipment unknown; a slot
/// told empty is empty.
///
/// Fails when an untold item reads as an empty slot.
#[test]
fn an_untold_item_is_not_an_empty_slot() {
    let mut own = OwnState::default();
    see(&mut own, [class(PLAYER, AGENT, 0), map(55, 0)]);
    see(&mut own, [class(PLAYER, AGENT, 0)]);
    assert_eq!(own.worn(), None, "no equipment told");
    see(&mut own, [slots(CHEST, HAT), item(CHEST, 0x8000_1234)]);
    assert_eq!(own.worn(), None, "the hat is not told");
    see(&mut own, [item(HAT, 4321)]);
    let worn = own.worn().expect("all told");
    let chest = worn[2].expect("a chest");
    assert_eq!((chest.file_id, chest.material), (0x1234, 7));
    assert_eq!((chest.color, chest.flags), (0x0102, 4));
    assert!(worn[8].is_some());
    see(
        &mut own,
        [GameMessage::EquipUpdate {
            agent: AgentId(AGENT),
            words: [2, 0],
        }],
    );
    let worn = own.worn().expect("told empty");
    assert!(worn[2].is_none() && worn[8].is_some());
}

/// The hall counts as the character's own only when it is no guest there and
/// its guild has the level for one.
///
/// Fails without the guest or the level condition.
#[test]
fn a_hall_is_the_own_one_without_a_guest_pass_and_with_the_level() {
    const OWN: u16 = 4;
    let past = u8::try_from(HALL_LEVEL_FLOOR + 1).expect("a byte");
    let text = || EncodedText(vec![u16::from(b'G')]);
    let hall = |level: u8, flags: u32| {
        let key = GuildKey::new([0x5A; 16]);
        let data = GuildData {
            guild: OWN,
            key,
            name: text(),
            tag: text(),
            head: vec![level, 0],
            cape: ([0; 5], 0, 0),
            tail: vec![0, 0, 0, 0, 0, flags],
        };
        let mut own = OwnState::default();
        see(
            &mut own,
            [
                guild(GuildMisc::Assign {
                    guild: OWN,
                    key,
                    rank: 0,
                }),
                guild(GuildMisc::Data { data, full: true }),
            ],
        );
        own.own_hall().is_some()
    };
    let (here, guest) = (record_flag::WIRE_HALL, record_flag::WIRE_GUEST);
    assert!(hall(past, here));
    assert!(!hall(past, 0), "not in a hall");
    assert!(!hall(past, here | guest), "a guest");
    assert!(!hall(past - 1, here), "the guild's level");
}

/// Its debug print tells what came, never what it was.
#[test]
fn nothing_told_is_printed() {
    let mut own = OwnState::default();
    see(&mut own, [class(PLAYER, 987_654, 0x0040_0001), map(55, 0)]);
    see(&mut own, [class(PLAYER, 987_654, 0x0040_0001)]);
    let print = format!("{own:?}");
    assert!(print.contains("agent: true"), "{print}");
    assert!(
        !print.contains("987654") && !print.contains("55"),
        "{print}"
    );
}
