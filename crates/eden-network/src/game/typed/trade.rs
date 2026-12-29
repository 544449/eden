//! The player-trade messages (`StoC` 0–9, trade block): what the client's trade context
//! learns from the server. Field order is the recv table's (`Ack {u8}`,
//! `Status {u8, u32}`, `ItemReview {u32 item, u8 quantity}`).

use super::wire::{Value, u};
use super::{Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// The enum lives in `eden-orders`, shared with
/// `eden-client`; its wire reads stay here.
pub use eden_orders::TradeMessage;

/// The message `named` is, if it is one of these.
pub(super) fn read(
    named: StocOpcode,
    r: &mut Reader<'_, '_>,
) -> Result<Option<TradeMessage>, TypedError> {
    use StocOpcode as S;
    use TradeMessage as M;
    Ok(Some(match named {
        S::Request => M::Request { player: r.u32()? },
        S::Ack => M::Ack { code: r.u8()? },
        S::Status => M::Status {
            code: r.u8()?,
            value: r.u32()?,
        },
        S::FinalizeReview => M::FinalizeReview { gold: r.u32()? },
        S::ItemReview => M::ItemReview {
            item: r.u32()?,
            quantity: r.u8()?,
        },
        S::PartnerAccepted => M::PartnerAccepted { player: r.u32()? },
        S::PartnerConfirmed => M::PartnerConfirmed,
        S::PartnerRevokedConfirm => M::PartnerRevokedConfirm,
        S::PartnerRevokedSubmit => M::PartnerRevokedSubmit,
        S::Execute => M::Execute,
        _ => return Ok(None),
    }))
}

/// `message`'s opcode and its values in descriptor order.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the same signature as every module's values()"
)]
pub(super) fn values(message: &TradeMessage) -> (StocOpcode, Vec<Value>) {
    use StocOpcode as S;
    use TradeMessage as M;
    match *message {
        M::Request { player } => (S::Request, vec![u(player)]),
        M::Ack { code } => (S::Ack, vec![u(code)]),
        M::Status { code, value } => (S::Status, vec![u(code), u(value)]),
        M::FinalizeReview { gold } => (S::FinalizeReview, vec![u(gold)]),
        M::ItemReview { item, quantity } => (S::ItemReview, vec![u(item), u(quantity)]),
        M::PartnerAccepted { player } => (S::PartnerAccepted, vec![u(player)]),
        M::PartnerConfirmed => (S::PartnerConfirmed, vec![]),
        M::PartnerRevokedConfirm => (S::PartnerRevokedConfirm, vec![]),
        M::PartnerRevokedSubmit => (S::PartnerRevokedSubmit, vec![]),
        M::Execute => (S::Execute, vec![]),
    }
}

#[cfg(test)]
pub(super) mod tests;
