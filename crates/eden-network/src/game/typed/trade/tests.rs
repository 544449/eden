use super::TradeMessage;
use crate::game::typed::{GameMessage, ItemMessage};

/// One sample per trade opcode (`0`–`9`), fields distinct — the typed
/// layer's round-trip test takes these.
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        TradeMessage::Request {
            player: 0x0101_0007,
        },
        TradeMessage::Ack { code: 3 },
        TradeMessage::Status {
            code: 2,
            value: 0x0202_0011,
        },
        TradeMessage::FinalizeReview { gold: 98_765 },
        TradeMessage::ItemReview {
            item: 0x0303_0405,
            quantity: 250,
        },
        TradeMessage::PartnerAccepted {
            player: 0x0404_0009,
        },
        TradeMessage::PartnerConfirmed,
        TradeMessage::PartnerRevokedConfirm,
        TradeMessage::PartnerRevokedSubmit,
        TradeMessage::Execute,
    ]
    .into_iter()
    .map(|t| GameMessage::Item(ItemMessage::Trade(t)))
    .collect()
}
