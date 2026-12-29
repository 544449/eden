use super::{HOT_KEYS, HotKeyBar, SKILL_BITS_WORDS, SkillBits, SkillId, SkillKey, SkillMessage};
use crate::game::decode::decode;
use crate::game::error::GameDecodeError;
use crate::game::opcode::StocOpcode;
use crate::game::typed::{AgentId, GameMessage};
use eden_core::Cursor;

const AGENT: AgentId = AgentId(0x0102_0304);

fn key(skill: u32, copy: u32) -> SkillKey {
    SkillKey {
        skill: SkillId(skill),
        copy,
    }
}

/// Words with skills 0, 33 and 4095 set (bit `i % 32` of word `i / 32`).
fn bits() -> SkillBits {
    let mut words = vec![0u32; SKILL_BITS_WORDS];
    words[0] = 1;
    words[1] = 1 << 1;
    words[SKILL_BITS_WORDS - 1] = 1 << 31;
    SkillBits::from_words(words).expect("128 words")
}

/// One sample per skill opcode (`220`–`225` included), every field distinct
/// where it can be — the typed layer's round-trip test takes these.
#[allow(clippy::too_many_lines)]
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    let bar = HotKeyBar {
        agent: AGENT,
        skill_len: 3,
        skills: [842, 223, 842, 0, 0, 0, 0, 0],
        copy_len: 3,
        copies: [0, 0, 1, 0, 0, 0, 0, 0],
        flag: 1,
    };
    [
        SkillMessage::AccountUnlocked(bits()),
        SkillMessage::CharacterLearned(SkillBits::from_words(vec![0, 6]).expect("2 words")),
        SkillMessage::HotKey {
            agent: AGENT,
            hot_key: 5,
            key: key(842, 1),
        },
        SkillMessage::HotKeys(bar),
        SkillMessage::AdrenalineBoost {
            agent: AGENT,
            amount: 25,
        },
        SkillMessage::AdrenalineClear { agent: AGENT },
        SkillMessage::AdrenalineSet {
            agent: AGENT,
            key: key(352, 2),
            value: 150,
        },
        SkillMessage::AdrenalineSpend {
            agent: AGENT,
            key: key(352, 3),
        },
        SkillMessage::OrderCancel {
            agent: AGENT,
            key: key(10, 4),
        },
        SkillMessage::OrderComplete {
            agent: AGENT,
            key: key(11, 5),
        },
        SkillMessage::OrderIssue {
            agent: AGENT,
            key: key(12, 6),
        },
        SkillMessage::Recharge {
            agent: AGENT,
            key: key(13, 7),
            seconds: 20,
        },
        SkillMessage::RechargeComplete {
            agent: AGENT,
            key: key(14, 8),
        },
        SkillMessage::RechargePerm {
            agent: AGENT,
            key: key(15, 9),
        },
        SkillMessage::RechargeSet {
            agent: AGENT,
            key: key(16, 10),
            total_seconds: 45,
            remaining_seconds: 12.5,
        },
        SkillMessage::ClientFlags { flags: 0x8002 },
        SkillMessage::Combo {
            caster: AGENT,
            target: AgentId(99),
            state: 3,
        },
        SkillMessage::DisableAi {
            agent: AGENT,
            hot_key: 4,
            disabled: 1,
        },
        SkillMessage::DisableAiBits {
            agent: AGENT,
            bits: 0b1010_0001,
        },
        SkillMessage::Prioritize {
            agent: AGENT,
            key: key(17, 11),
        },
        SkillMessage::Unprioritize { agent: AGENT },
        SkillMessage::InventoryAdd {
            skill: SkillId(0x0b01),
            copies: 0x0b01_0001,
        },
        SkillMessage::InventoryCount {
            skill: SkillId(0x0b02),
            count: 0x0b01_0002,
        },
        SkillMessage::InventoryRemove {
            skill: SkillId(0x0b03),
        },
        SkillMessage::InventorySetSeal {
            agent: AgentId(0x0b01_0003),
            seed: 0x0b01_0004,
        },
        SkillMessage::List {
            kind: 2,
            skills: vec![0x0b01_0005, 0x0b01_0006, 0x0b01_0007],
        },
        SkillMessage::ListFinalize { transaction: 7 },
    ]
    .into_iter()
    .map(GameMessage::Skill)
    .collect()
}

fn typed(wire: &[u8]) -> GameMessage {
    let mut cursor = Cursor::new(wire);
    let message = decode(&mut cursor).expect("decodes");
    assert!(cursor.is_empty());
    GameMessage::from_message(&message).expect("types")
}

/// **`29` and `219` are two sets**: the same bytes
/// under the two opcodes type as the account's unlocks and the character's
/// learned skills, never one as the other.
///
/// Catches `219` typed as an unlock set (the community label `SKILLS_UNLOCKED`)
/// or the two folded into one variant.
#[test]
fn the_account_unlocks_and_the_learned_skills_are_two_messages() {
    let account = GameMessage::Skill(SkillMessage::AccountUnlocked(bits()))
        .to_wire()
        .expect("29");
    let mut learned = account.clone();
    learned[..2].copy_from_slice(&StocOpcode::SkillInventory.code().to_le_bytes());
    assert_eq!(account[2..], learned[2..], "identical bodies");

    assert!(matches!(
        typed(&account),
        GameMessage::Skill(SkillMessage::AccountUnlocked(_))
    ));
    let GameMessage::Skill(SkillMessage::CharacterLearned(set)) = typed(&learned) else {
        panic!("219 is the character's learned skills");
    };
    assert_eq!(set, bits());
}

/// The bit order is the client's bit array's: skill `i` is bit `i % 32` of word `i / 32`.
#[test]
fn a_skill_bitmap_is_lsb_first_per_word() {
    let set = bits();
    let ids: Vec<u32> = set.skills().map(|s| s.0).collect();
    assert_eq!(ids, [0, 33, 4095]);
    assert!(set.contains(SkillId(33)));
    assert!(!set.contains(SkillId(32)));
    assert!(!set.contains(SkillId(4096)), "past the words is not set");
    assert!(SkillBits::from_words(vec![0; SKILL_BITS_WORDS + 1]).is_none());
    assert_eq!(format!("{set:?}"), "SkillBits(128 words, 3 set)");
}

/// `218`: the slots pair `skills[i]` with `copies[i]` up to the skill count,
/// and `flag == 0` is the carry-over path.
#[test]
fn a_bar_reads_as_slots_and_its_flag_selects_carry_over() {
    let GameMessage::Skill(SkillMessage::HotKeys(bar)) = samples().swap_remove(3) else {
        panic!("sample 3 is the bar");
    };
    let slots: Vec<SkillKey> = bar.slots().collect();
    assert_eq!(slots, [key(842, 0), key(223, 0), key(842, 1)]);
    assert!(!bar.carries_over());
    assert!(HotKeyBar { flag: 0, ..bar }.carries_over());
    assert_eq!(SkillMessage::HotKeys(bar).agent(), Some(AGENT), "per-agent");
    assert_eq!(SkillMessage::AccountUnlocked(bits()).agent(), None);
}

/// Malformed input: a bar declaring nine slots is past the `0x82b` reserve
/// and refused by the decoder; a truncated event is "need more bytes".
#[test]
fn a_nine_slot_bar_and_a_short_event_are_refused() {
    let mut wire = StocOpcode::SkillHotKeys.code().to_le_bytes().to_vec();
    wire.extend_from_slice(&AGENT.0.to_le_bytes());
    let nine = u16::try_from(HOT_KEYS + 1).expect("small");
    wire.extend_from_slice(&nine.to_le_bytes());
    wire.extend(std::iter::repeat_n(0u8, (HOT_KEYS + 1) * 4));
    assert!(decode(&mut Cursor::new(&wire)).is_err(), "over the reserve");

    let full = GameMessage::Skill(SkillMessage::Recharge {
        agent: AGENT,
        key: key(1, 0),
        seconds: 8,
    })
    .to_wire()
    .expect("229");
    for cut in 0..full.len() {
        assert!(
            matches!(
                decode(&mut Cursor::new(&full[..cut])),
                Err(GameDecodeError::Cursor(_))
            ),
            "{cut} bytes"
        );
    }
}

/// `232`'s remaining time is a float in a `0x404` slot, read by its bits.
#[test]
fn the_recharge_reseat_carries_its_remaining_time_as_float_bits() {
    let wire = samples().swap_remove(14).to_wire().expect("232");
    let tail = &wire[wire.len() - 4..];
    assert_eq!(tail, 12.5f32.to_bits().to_le_bytes());
}
