use eden_client::ui_strings::{StringService, WireHandle};
use eden_link::game::{InteractMessage, InteractSource, ItemMessage, MiscMessage, MissionMessage};
use eden_link::guild::EncodedText;

use super::Decoding;
use crate::world_ui::WorldUi;

fn text(n: u16) -> EncodedText {
    EncodedText(vec![0x108, 0x107, n, 0x1])
}

/// "Log NPC Dialogs" queues the strings GWToolbox's `OnMessagePacket`
/// reads: an NPC's body chunk and option (not a gadget's), a dialogue
/// line, a speech bubble, a goal's text added and updated and the zone's
/// text, each once and in order; nothing while the switch is off; a string
/// the service cannot take is dropped.
/// Fails when the switch is not read, the gadget's chunk is queued or any one
/// message's arm is dropped.
#[test]
fn npc_dialog_strings_are_queued_while_the_switch_is_on() {
    let mut ui = WorldUi::default();
    let messages = [
        ItemMessage::Interact(InteractMessage::Data {
            source: InteractSource::Npc,
            text: text(1),
        }),
        ItemMessage::Interact(InteractMessage::Data {
            source: InteractSource::Gadget,
            text: text(99),
        }),
        ItemMessage::Interact(InteractMessage::Button {
            source: InteractSource::Npc,
            icon: 0,
            text: text(2),
            id: 0x84,
            word: u32::MAX,
        }),
        ItemMessage::Dialogue {
            agent: 7,
            name: text(98),
            flag: 0,
            line: text(3),
        },
        ItemMessage::Monolog {
            agent: 7,
            text: text(4),
        },
        ItemMessage::Mission(MissionMessage::GoalAdd {
            id: 1,
            kind: 0,
            text: text(5),
        }),
        ItemMessage::Mission(MissionMessage::GoalUpdate {
            id: 1,
            text: text(6),
        }),
        ItemMessage::MissionText(MiscMessage::MissionTextData { text: text(7) }),
        ItemMessage::BlankAgent { agent: 7 },
    ];
    for m in &messages {
        ui.packet_logger_item(m);
    }
    assert!(ui.hud.dev_tools.packet_logger.dialogs.is_empty());
    ui.hud.dev_tools.packet_logger.logger.npc_dialogs = true;
    for m in &messages {
        ui.packet_logger_item(m);
    }
    let queued: Vec<u16> = ui
        .hud
        .dev_tools
        .packet_logger
        .dialogs
        .iter()
        .map(|u| u[2])
        .collect();
    assert_eq!(queued, [1, 2, 3, 4, 5, 6, 7]);
    let mut service = StringService::unavailable();
    ui.packet_logger_dialogs(&mut service);
    let host = &ui.hud.dev_tools.packet_logger;
    assert!(host.dialogs.is_empty() && host.decoding.is_empty());
    assert!(host.logger.lines().is_empty());
}

/// `Update` logs one decoded string a frame, the first in the queue that
/// has landed; one that decoded to nothing goes unlogged. Both are handed
/// back for release.
/// Fails when every landed string is logged at once, the empty one is logged or
/// a logged handle is not handed back.
#[test]
fn one_decoded_dialog_is_logged_a_frame() {
    let mut ui = WorldUi::default();
    let host = &mut ui.hud.dev_tools.packet_logger;
    let language = eden_client::ui_strings::Language::ENGLISH;
    for (n, t) in [(1, Some("")), (2, None), (3, Some("Hi")), (4, Some("Yo"))] {
        host.decoding.push(Decoding {
            handle: WireHandle(n),
            language,
            units: vec![u16::try_from(n).unwrap_or_default()],
            text: t.map(str::to_owned),
        });
    }
    assert_eq!(host.log_decoded(), [WireHandle(1), WireHandle(3)]);
    let lines: Vec<&str> = host
        .logger
        .lines()
        .iter()
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(lines, ["0x3 ", "Hi"]);
    assert_eq!(host.log_decoded(), [WireHandle(4)]);
    assert_eq!(host.logger.lines().len(), 4);
    assert_eq!(host.log_decoded(), []);
    assert_eq!(host.decoding.len(), 1);
}
