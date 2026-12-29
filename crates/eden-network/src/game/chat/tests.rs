//! Chat assembly tests. Every string is synthetic.

use super::{ChatAccumulator, ChatMessage, ChatSender, MAX_CHAT_TEXT_UNITS};
use crate::game::typed::{
    AgentId, ChatText, CommChannel, GameMessage, GuildTag, SYSTEM_SENDER_SLOT, SenderName,
};

/// A marker unit: its decimal and hex renderings are what the redaction
/// tests look for.
const MARK: u16 = 0x7A7A; // 31354

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn chunk(s: &str) -> GameMessage {
    GameMessage::ChatChunk(ChatText(units(s)))
}

const CHANNEL: CommChannel = CommChannel(10);

/// Chunks concatenate in order; each finalize names its sender; the
/// accumulator starts clean after each message.
#[test]
fn chunks_join_and_every_finalize_names_its_sender() {
    let mut acc = ChatAccumulator::default();
    assert_eq!(acc.push(&chunk("ab")), None);
    assert_eq!(acc.push(&chunk("cd")), None);
    let msg = acc
        .push(&GameMessage::ChatFinalize {
            player: 6,
            channel: CHANNEL,
        })
        .expect("a message");
    assert_eq!(msg.text, ChatText(units("abcd")));
    assert_eq!((msg.channel, msg.sender), (CHANNEL, ChatSender::Slot(6)));
    assert_eq!(acc.pending_units(), 0);

    let system = acc.push(&GameMessage::ChatFinalize {
        player: SYSTEM_SENDER_SLOT,
        channel: CHANNEL,
    });
    assert!(matches!(
        system,
        Some(ChatMessage {
            sender: ChatSender::System,
            ..
        })
    ));

    acc.push(&chunk("x"));
    let agent = acc.push(&GameMessage::ChatFinalizeAgent {
        agent: AgentId(7),
        channel: CHANNEL,
        name: SenderName(units("Nm")),
    });
    assert!(matches!(
        agent,
        Some(ChatMessage {
            sender: ChatSender::Agent {
                agent: AgentId(7),
                ..
            },
            ..
        })
    ));

    let external = acc.push(&GameMessage::ChatFinalizeExternal {
        channel: CHANNEL,
        name: SenderName(units("Nm")),
        guild_tag: GuildTag(units("TG")),
    });
    assert!(matches!(
        external,
        Some(ChatMessage {
            sender: ChatSender::External { .. },
            ..
        })
    ));

    let player = acc.push(&GameMessage::ChatFinalizePlayer {
        player: 2,
        channel: CommChannel(11),
    });
    assert!(matches!(
        player,
        Some(ChatMessage {
            sender: ChatSender::PlayerSlot(2),
            ..
        })
    ));
    assert_eq!(acc.push(&GameMessage::EnterWorld), None, "not chat");
}

/// Past the cap the message is dropped whole and counted, and the next one
/// is unaffected. Retail has no cap; this is Eden's bound.
#[test]
fn an_overlong_message_is_dropped_whole_and_counted() {
    let mut acc = ChatAccumulator::default();
    let big = GameMessage::ChatChunk(ChatText(vec![MARK; MAX_CHAT_TEXT_UNITS]));
    acc.push(&big);
    assert_eq!(
        acc.pending_units(),
        MAX_CHAT_TEXT_UNITS,
        "exactly at the cap"
    );
    acc.push(&chunk("y"));
    assert_eq!(acc.pending_units(), 0, "discarded, not truncated");
    acc.push(&chunk("more"));
    assert_eq!(acc.pending_units(), 0, "stays discarded until the finalize");
    let finalize = GameMessage::ChatFinalizePlayer {
        player: 3,
        channel: CHANNEL,
    };
    assert_eq!(acc.push(&finalize), None);
    assert_eq!(acc.overflowed(), 1);

    acc.push(&chunk("ok"));
    let next = acc.push(&finalize).expect("the next message is clean");
    assert_eq!(next.text, ChatText(units("ok")));
}

/// Nothing prints a unit: the accumulator, a message, and every chat type,
/// plain and pretty, decimal and hex.
#[test]
fn no_chat_value_prints_its_text() {
    let mut acc = ChatAccumulator::default();
    acc.push(&GameMessage::ChatChunk(ChatText(vec![MARK; 5])));
    let pending = format!("{acc:?} {acc:#?}");
    let msg = acc
        .push(&GameMessage::ChatFinalizeExternal {
            channel: CHANNEL,
            name: SenderName(vec![MARK; 3]),
            guild_tag: GuildTag(vec![MARK; 2]),
        })
        .expect("a message");
    let text = format!("{pending} {msg:?} {msg:#?}");
    for forbidden in ["31354", "7a7a", "7A7A", "zz"] {
        assert!(!text.contains(forbidden), "{forbidden} in {text}");
    }
    assert!(text.contains("redacted"), "{text}");
}
