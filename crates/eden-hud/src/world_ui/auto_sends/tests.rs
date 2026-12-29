#![allow(clippy::unwrap_used, reason = "test fixtures")]

use eden_client::casting::notify;
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::auto_sends::{KEY_OPTION, LOCKPICK_OPTION, UNYIELDING_AURA};
use eden_link::game::{
    BuffAgentId, BuffMessage, InteractMessage, InteractSource, ItemMessage, MissionMessage,
};
use eden_link::guild::EncodedText;
use eden_ui::game::Tree;

use super::super::{WorldRequest, WorldUi};
use crate::world_ui::test_support::plain_1280x800 as tree;

/// The locked chest (a gadget).
const CHEST: u32 = 9;
/// Its key option's id.
const KEY_ID: u32 = 0x81;
/// Its lockpick option's id.
const PICK_ID: u32 = 0x82;
/// The Unyielding Aura buff the player maintains.
const UA_BUFF: u32 = 77;

/// The offline party (the controlled player leads), the player
/// maintaining Unyielding Aura on an ally.
fn world(tree: &mut Tree) -> (WorldUi, u32) {
    let mut ui = WorldUi::default();
    let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
    ui.party_host
        .pump(tree, eden_feeds::party_feed::mock_party(player));
    ui.effect_host.pump_upkeep(
        tree,
        None,
        None,
        &[BuffMessage::SourceAdd {
            agent: BuffAgentId(player),
            target: BuffAgentId(player + 1),
            skill: u16::try_from(UNYIELDING_AURA).unwrap(),
            value: 0,
            buff_id: UA_BUFF,
        }],
    );
    (ui, player)
}

/// A locked chest's dialog with its key and lockpick options, a warmup of
/// Unyielding Aura by the player, a `472` offer: one frame of each sender's
/// trigger.
fn triggers(ui: &mut WorldUi, tree: &mut Tree, player: u32) {
    let gadget = |m| ItemMessage::Interact(m);
    let button = |text: &[u16], id| {
        gadget(InteractMessage::Button {
            source: InteractSource::Gadget,
            icon: 0,
            text: EncodedText(text.to_vec()),
            id,
            word: u32::MAX,
        })
    };
    let messages = vec![
        gadget(InteractMessage::Data {
            source: InteractSource::Gadget,
            text: EncodedText(eden_client::npc_dialog::string_units(0x100)),
        }),
        gadget(InteractMessage::Finalize {
            source: InteractSource::Gadget,
            agent: CHEST,
        }),
        button(KEY_OPTION, KEY_ID),
        button(LOCKPICK_OPTION, PICK_ID),
        ItemMessage::AgentNotify {
            id: notify::SPELL_WARMUP,
            agent: player,
            src: 0,
            value: UNYIELDING_AURA,
            float: false,
        },
        ItemMessage::Mission(MissionMessage::RedirectState {
            state: 0,
            b: 0,
            text: EncodedText(Vec::new()),
        }),
        ItemMessage::RedirectOffer,
    ];
    ui.pump_items(messages, tree);
    ui.auto_sends_frame();
}

/// The senders' requests and dialog replies.
fn sent(ui: &mut WorldUi) -> (Vec<String>, Vec<GameOrder>) {
    let requests = ui
        .requests
        .drain(..)
        .filter(|r| {
            matches!(
                r,
                WorldRequest::CinematicSkip
                    | WorldRequest::Item(
                        ItemOrder::CancelBuff { .. } | ItemOrder::Game(GameOrder::SelectOffer)
                    )
            )
        })
        .map(|r| format!("{r:?}"))
        .collect();
    (requests, ui.take_npc_orders())
}

/// **The rule**: with the four switches at their defaults (off),
/// every trigger arrives and NOTHING is sent — no dialog reply, no `CtoS
/// 41`, no `167`, no `99`. Catches any sender that ignores its switch.
///
/// Fails when `chest_option`'s switch test is removed (a `CtoS 83`).
#[test]
fn nothing_is_sent_while_the_switches_are_off() {
    let mut tree = tree();
    let (mut ui, player) = world(&mut tree);
    triggers(&mut ui, &mut tree, player);
    let (requests, orders) = sent(&mut ui);
    assert!(requests.is_empty(), "{requests:?}");
    assert!(orders.is_empty(), "{orders:?}");
}

/// Each switch on sends exactly its client `CtoS`: the key option's reply
/// as the gadget's `83`, the aura's `41`, the leader's `167` (once).
/// Catches a lost route (the link's `472`, the item feed's warmup or the
/// frame's reply).
#[test]
fn each_switch_sends_its_own_client_ctos() {
    let mut tree = tree();
    let (mut ui, player) = world(&mut tree);
    for pref in [
        EdenPref::AutoChestKey,
        EdenPref::DropUaOnCast,
        EdenPref::AutoReturnOnDefeat,
    ] {
        ui.options.set_pref(PrefId::Eden(pref), 1);
    }
    triggers(&mut ui, &mut tree, player);
    let (requests, orders) = sent(&mut ui);
    assert_eq!(
        requests,
        [
            format!(
                "{:?}",
                WorldRequest::Item(ItemOrder::CancelBuff { buff_id: UA_BUFF })
            ),
            format!(
                "{:?}",
                WorldRequest::Item(ItemOrder::Game(GameOrder::SelectOffer))
            ),
        ]
    );
    assert_eq!(orders, [GameOrder::UseResponse { option: KEY_ID }]);
}

/// A `472` opens the defeat dialog (the leader's view, the
/// button shown). Its button sends `CtoS 167` once, the same request `AutoReturnOnDefeat`'s
/// automation sends, and nothing else: a second press is refused by
/// `SelectOffer`'s guard. The close box removes the dialog. With the automation
/// on, the offer itself presses it, and the dialog's button then sends nothing
/// more. Fails when the button skips `select`'s guard (a second `167`).
#[test]
fn the_defeat_dialogs_button_sends_what_the_clients_does() {
    let mut tree = tree();
    let (mut ui, _) = world(&mut tree);
    ui.pump_items(vec![ItemMessage::RedirectOffer], &mut tree);
    ui.redirect_dialog_frame(&mut tree);
    let dialog = ui.auto_sends.dialog.as_ref().expect("open");
    assert!(dialog.button_shown(&tree), "the leader's view");
    let button = dialog.button();
    let window = dialog.window;
    assert!(ui.redirect_dialog_notify(&mut tree, eden_ui::game::Notify::Activated(button)));
    assert!(ui.redirect_dialog_notify(&mut tree, eden_ui::game::Notify::Activated(button)));
    let (requests, _) = sent(&mut ui);
    assert_eq!(
        requests,
        [format!(
            "{:?}",
            WorldRequest::Item(ItemOrder::Game(GameOrder::SelectOffer))
        )],
        "once"
    );
    assert!(ui.redirect_dialog_notify(&mut tree, eden_ui::game::Notify::CloseClicked(window)));
    assert!(ui.auto_sends.dialog.is_none());

    let (mut ui, _) = world(&mut tree);
    ui.options
        .set_pref(PrefId::Eden(EdenPref::AutoReturnOnDefeat), 1);
    ui.pump_items(vec![ItemMessage::RedirectOffer], &mut tree);
    ui.redirect_dialog_frame(&mut tree);
    let button = ui.auto_sends.dialog.as_ref().expect("open").button();
    assert!(ui.redirect_dialog_notify(&mut tree, eden_ui::game::Notify::Activated(button)));
    let (requests, _) = sent(&mut ui);
    assert_eq!(
        requests.len(),
        1,
        "the automation's press only: {requests:?}"
    );
}
