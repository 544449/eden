//! The player-trade session, as the server's
//! messages build it.
//!
//! Every order is a request the server acks: `pending` is a mutex of
//! depth one, set by the order and cleared only by `Ack`; an offered item
//! enters [`TradeSession::mine`] only on `Ack 0`. The partner's side is a
//! mirror: items arrive as `ItemReview`s with `FinalizeReview(gold)`
//! when the partner submits, and a revoke clears it whole. `Execute` moves
//! nothing — the items and gold arrive as inventory messages.
//!
//! An item leaves my offer in any state but both sides confirmed
//! ([`TradeSession::take_back`]): the confirm or the submit is revoked first,
//! then the item, one order after the other's ack.

use std::collections::VecDeque;

/// The shared trade types (`eden-orders`): the
/// session reads [`TradeMessage`] and issues [`TradeOrder`] as the link
/// carries them.
pub use eden_orders::{TradeItem, TradeMessage, TradeOrder};

/// One side's offer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    /// The gold.
    pub gold: u32,
    /// The items, in the order offered.
    pub items: Vec<TradeItem>,
}

/// The most items an offer holds (the window's seven slots).
pub const MAX_OFFER_ITEMS: usize = 7;

/// The pending operation, with the item an offer or a take-back carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pending {
    /// Confirm.
    Confirm,
    /// Offer this item.
    Offer(TradeItem),
    /// Revoke the confirm.
    RevokeConfirm,
    /// Take this item back.
    RevokeItem(TradeItem),
    /// Revoke the submit.
    RevokeSubmit,
    /// Submit.
    Submit,
}

/// The session ack's codes.
pub mod ack {
    /// The request went through.
    pub const ACCEPTED: u8 = 0;
    /// The request was refused.
    pub const REFUSED: u8 = 1;
    /// The session is over.
    pub const CLOSED: u8 = 2;
    /// The trade completed (with `9 Execute` in the same tick).
    pub const COMPLETE: u8 = 3;
}

/// The status code of the partner's item count.
pub const STATUS_OFFER_COUNT: u8 = 0;

/// What the UI is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeEvent {
    /// A session opened: `incoming` when the partner asked.
    Opened {
        /// The partner asked.
        incoming: bool,
        /// The partner's player number.
        player: u32,
    },
    /// The session closed without a trade.
    Closed,
    /// The trade went through.
    Executed,
    /// An order was refused.
    Refused,
    /// The partner's offer or state changed.
    PartnerChanged,
    /// My offer or state changed.
    MineChanged,
}

/// The session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the context's independent flag bits"
)]
pub struct TradeSession {
    /// A session is open.
    pub open: bool,
    /// I submitted.
    pub submitted: bool,
    /// I confirmed.
    pub confirmed: bool,
    /// The order awaiting its `Ack`.
    pub pending: Option<Pending>,
    /// My offer, as the server acked it; its gold is what I submitted.
    pub mine: Offer,
    /// The partner's.
    pub partner: Offer,
    /// The partner's player number.
    pub player: u32,
    /// The partner asked.
    pub incoming: bool,
    /// The partner's running item count (`Status`).
    pub partner_count: u32,
    /// The partner submitted (`FinalizeReview` since the last revoke).
    pub partner_submitted: bool,
    /// The partner confirmed.
    pub partner_confirmed: bool,
    /// The partner withdrew a submitted offer at least once (the window's
    /// "This offer has been changed" warning).
    pub partner_revised: bool,
    /// What to take back, oldest first: an item of my offer, or `None` for
    /// the submit alone.
    revokes: VecDeque<Option<u32>>,
    events: Vec<TradeEvent>,
    commands: Vec<TradeOrder>,
    /// The offers a completed trade swapped, `(mine,
    /// partner's)`, kept past `Execute`'s clear for the chat lines.
    executed: Option<(Offer, Offer)>,
}

impl TradeSession {
    /// One server message. Returns whether anything changed.
    pub fn apply(&mut self, update: TradeMessage) -> bool {
        match update {
            TradeMessage::Request { player } => {
                // A trade request: open, and accept at once.
                *self = Self {
                    open: true,
                    player,
                    incoming: true,
                    events: std::mem::take(&mut self.events),
                    commands: std::mem::take(&mut self.commands),
                    ..Self::default()
                };
                self.commands.push(TradeOrder::Accept { player });
                self.events.push(TradeEvent::Opened {
                    incoming: true,
                    player,
                });
            }
            TradeMessage::PartnerAccepted { player } => {
                self.open = true;
                self.player = player;
                self.incoming = false;
                self.events.push(TradeEvent::Opened {
                    incoming: false,
                    player,
                });
            }
            TradeMessage::Ack { code } => self.ack(code),
            TradeMessage::Status { code, value } => {
                if code != STATUS_OFFER_COUNT {
                    return false;
                }
                self.partner_count = value;
                self.events.push(TradeEvent::PartnerChanged);
            }
            TradeMessage::ItemReview { item, quantity } => {
                // The window holds `MAX_OFFER_ITEMS` a side: a review past it
                // (a repeated or hostile message) is dropped, not grown.
                if self.partner.items.len() >= MAX_OFFER_ITEMS {
                    return false;
                }
                self.partner.items.push(TradeItem { item, quantity });
            }
            TradeMessage::FinalizeReview { gold } => {
                self.partner.gold = gold;
                self.partner_submitted = true;
                self.events.push(TradeEvent::PartnerChanged);
            }
            TradeMessage::PartnerConfirmed => {
                self.partner_confirmed = true;
                self.events.push(TradeEvent::PartnerChanged);
            }
            TradeMessage::PartnerRevokedConfirm => {
                self.partner = Offer::default();
                self.partner_revised |= self.partner_submitted;
                self.partner_submitted = false;
                self.partner_confirmed = false;
                self.confirmed = false;
                self.events.push(TradeEvent::PartnerChanged);
            }
            TradeMessage::PartnerRevokedSubmit => {
                self.partner = Offer::default();
                self.partner_revised |= self.partner_submitted;
                self.partner_submitted = false;
                self.partner_confirmed = false;
                self.events.push(TradeEvent::PartnerChanged);
            }
            TradeMessage::Execute => {
                let swapped = (self.mine.clone(), self.partner.clone());
                self.close();
                self.executed = Some(swapped);
                self.events.push(TradeEvent::Executed);
            }
        }
        true
    }

    /// The server's answer to the pending order.
    fn ack(&mut self, code: u8) {
        let pending = self.pending.take();
        match code {
            ack::ACCEPTED => {
                match pending {
                    Some(Pending::Offer(item)) => self.mine.items.push(item),
                    Some(Pending::RevokeItem(item)) => {
                        if let Some(at) = self.mine.items.iter().position(|i| i.item == item.item) {
                            self.mine.items.remove(at);
                        }
                    }
                    Some(Pending::RevokeConfirm) => {
                        self.confirmed = false;
                        self.submitted = false;
                    }
                    Some(Pending::RevokeSubmit) => self.submitted = false,
                    Some(Pending::Confirm | Pending::Submit) | None => {}
                }
                self.events.push(TradeEvent::MineChanged);
            }
            ack::REFUSED => {
                match pending {
                    Some(Pending::Confirm) => self.confirmed = false,
                    Some(Pending::Submit) => self.submitted = false,
                    _ => {}
                }
                self.events.push(TradeEvent::Refused);
            }
            ack::CLOSED => {
                self.close();
                self.events.push(TradeEvent::Closed);
            }
            // `3`: a notification only (the completion, before `Execute`).
            _ => {
                self.pending = pending;
                return;
            }
        }
        match pending {
            // Answered: taken back, or the server keeps it.
            Some(Pending::RevokeItem(item)) if self.revokes.front() == Some(&Some(item.item)) => {
                self.revokes.pop_front();
            }
            // OURS: a refused revoke is not asked again and again.
            Some(Pending::RevokeConfirm | Pending::RevokeSubmit) if code == ack::REFUSED => {
                self.revokes.clear();
            }
            _ => {}
        }
        self.take_back_next();
    }

    /// Both sides confirmed: nothing changes any more.
    #[must_use]
    pub const fn settled(&self) -> bool {
        self.confirmed && self.partner_confirmed
    }

    /// The Submit / Change Offer button: submits `gold` with the items, or
    /// takes the confirm or the submit back.
    pub fn modify(&mut self, gold: u32) -> bool {
        if self.settled() {
            false
        } else if self.confirmed {
            self.revoke_confirm()
        } else if self.submitted {
            self.revoke_submit()
        } else {
            self.submit(gold)
        }
    }

    /// Takes `item` out of my offer, `None` only my submit back, as soon as
    /// the server lets it.
    pub fn take_back(&mut self, item: Option<u32>) {
        if self.open && !self.settled() && !self.revokes.contains(&item) {
            self.revokes.push_back(item);
            self.take_back_next();
        }
    }

    /// My gold is `gold` now: a submitted offer of more is taken back.
    pub fn gold_changed(&mut self, gold: u32) {
        if self.submitted && gold < self.mine.gold && self.revokes.is_empty() {
            self.take_back(None);
        }
    }

    /// The next order of [`Self::take_back`]'s list, when none is pending.
    fn take_back_next(&mut self) {
        if self.pending.is_some() || self.settled() {
            return;
        }
        while let Some(&entry) = self.revokes.front() {
            if self.confirmed {
                self.revoke_confirm();
                return;
            }
            if self.submitted {
                self.revoke_submit();
                return;
            }
            if entry.is_some_and(|item| self.revoke_item(item)) {
                return;
            }
            self.revokes.pop_front();
        }
    }

    /// Everything back to idle (both offers cleared).
    fn close(&mut self) {
        let events = std::mem::take(&mut self.events);
        let commands = std::mem::take(&mut self.commands);
        *self = Self {
            events,
            commands,
            ..Self::default()
        };
    }

    /// The last completed trade's offers, `(mine,
    /// partner's)`, once.
    pub fn take_executed(&mut self) -> Option<(Offer, Offer)> {
        self.executed.take()
    }

    /// An order, if the session takes it (nothing
    /// while one is pending).
    fn order(&mut self, pending: Option<Pending>, command: TradeOrder) -> bool {
        if !self.open || self.pending.is_some() {
            return false;
        }
        self.pending = pending;
        self.commands.push(command);
        true
    }

    /// Offer item: before submitting, while there is room.
    pub fn offer_item(&mut self, item: TradeItem) -> bool {
        if self.submitted
            || self.mine.items.len() >= MAX_OFFER_ITEMS
            || self.mine.items.iter().any(|i| i.item == item.item)
        {
            return false;
        }
        self.order(
            Some(Pending::Offer(item)),
            TradeOrder::OfferItem {
                item: item.item,
                quantity: item.quantity,
            },
        )
    }

    /// Revoke item: an item of my offer.
    fn revoke_item(&mut self, item: u32) -> bool {
        let Some(&found) = self.mine.items.iter().find(|i| i.item == item) else {
            return false;
        };
        if self.submitted {
            return false;
        }
        self.order(
            Some(Pending::RevokeItem(found)),
            TradeOrder::RevokeItem {
                item: found.item,
                quantity: found.quantity,
            },
        )
    }

    /// Submit `(gold)`: not twice; marked submitted at once.
    pub fn submit(&mut self, gold: u32) -> bool {
        if self.submitted || !self.order(Some(Pending::Submit), TradeOrder::Submit { gold }) {
            return false;
        }
        self.submitted = true;
        self.mine.gold = gold;
        true
    }

    /// Revoke submit: after a submit.
    fn revoke_submit(&mut self) -> bool {
        self.submitted && self.order(Some(Pending::RevokeSubmit), TradeOrder::RevokeSubmit)
    }

    /// Confirm: marked confirmed at once.
    pub fn confirm(&mut self) -> bool {
        if !self.order(Some(Pending::Confirm), TradeOrder::Confirm) {
            return false;
        }
        self.confirmed = true;
        true
    }

    /// Revoke confirm: after a confirm; it takes the submit back too.
    fn revoke_confirm(&mut self) -> bool {
        self.confirmed && self.order(Some(Pending::RevokeConfirm), TradeOrder::RevokeConfirm)
    }

    /// Abort (the window closed): the session ends when the
    /// server's `Ack 2` arrives.
    pub fn abort(&mut self) {
        if self.open {
            self.commands.push(TradeOrder::Abort);
        }
    }

    /// Ask the player `agent` to trade (a session already open
    /// is aborted first, as the client does).
    pub fn request(&mut self, agent: u32) {
        self.abort();
        self.commands.push(TradeOrder::Request { agent });
    }

    /// The orders since the last call.
    pub fn take_commands(&mut self) -> Vec<TradeOrder> {
        std::mem::take(&mut self.commands)
    }

    /// The UI notifications since the last call.
    pub fn take_events(&mut self) -> Vec<TradeEvent> {
        std::mem::take(&mut self.events)
    }
}

/// A completed trade's chat lines on channel 10: the partner's offer
/// `RECEIVED` (`10 partner, 11 offer`), then mine `GAVE`
/// (the same), each only for a side that offered gold or items.
pub mod chat_text {
    /// The partner's offer's line.
    pub const RECEIVED: u32 = 0x44c;
    /// My offer's line.
    pub const GAVE: u32 = 0x44d;
    /// String `9`: between two parts of an offer.
    pub const SEPARATOR: u32 = 9;
    /// String `8`: between two names over a cart, `7` the literal.
    pub const CART_SEPARATOR: u32 = 8;
    /// One item's name over a cart, `10` the name.
    pub const SINGLE: u32 = 0x1_261f;
    /// The coded name flags for a stackable item with its count.
    pub const NAME_COUNTED: u32 = 0x403;
    /// ... and for any other item.
    pub const NAME_PLAIN: u32 = 1;
    /// `ItemData.flags`' stackable bit (the sorter's).
    pub const STACKABLE: u32 = 0x8_0000;
}

/// A string concatenation into a buffer that may still be empty.
fn cat_into(out: &mut Vec<u16>, part: &[u16]) {
    *out = if out.is_empty() {
        part.to_vec()
    } else {
        crate::friends::cat(out, part)
    };
}

/// An offer as one coded string: each item's coded name
/// (a stackable one with its count), [`chat_text::SEPARATOR`] between, then
/// the gold; `None` for an empty offer.
/// An item `item` cannot name is left out.
#[must_use]
pub fn offer_text(offer: &Offer, item: &dyn Fn(u32) -> Option<super::Item>) -> Option<Vec<u16>> {
    let separator = crate::guild_window::coded(chat_text::SEPARATOR, &[])?;
    let mut out = Vec::new();
    for (k, t) in offer.items.iter().enumerate() {
        let Some(it) = item(t.item) else {
            continue;
        };
        let name = if it.data.flags & chat_text::STACKABLE != 0 {
            super::naming::coded_name(&it, chat_text::NAME_COUNTED, u16::from(t.quantity))
        } else {
            super::naming::coded_name(&it, chat_text::NAME_PLAIN, 0)
        };
        let Some(name) = name else {
            continue;
        };
        if k > 0 && !out.is_empty() {
            cat_into(&mut out, &separator);
        }
        cat_into(&mut out, name.units());
    }
    if offer.gold != 0 {
        if !out.is_empty() {
            cat_into(&mut out, &separator);
        }
        cat_into(&mut out, &crate::guild_window::gold_coded(offer.gold)?);
    }
    (!out.is_empty()).then_some(out)
}

/// A cart's item-name line: each item's
/// coded name with its quantity, a single one through
/// [`chat_text::SINGLE`], [`chat_text::CART_SEPARATOR`] with ". " between.
/// `None` for an empty cart, or while `item` cannot name one of them yet.
#[must_use]
pub fn cart_text(
    items: &[TradeItem],
    item: &dyn Fn(u32) -> Option<super::Item>,
) -> Option<Vec<u16>> {
    use crate::guild_window::{Arg, coded};
    let dot: Vec<u16> = ". ".encode_utf16().collect();
    let separator = coded(chat_text::CART_SEPARATOR, &[(7, Arg::Literal(&dot))])?;
    let mut out = Vec::new();
    for t in items {
        let it = item(t.item)?;
        let name = super::naming::coded_name(&it, 0xff, u16::from(t.quantity))?;
        if !out.is_empty() {
            cat_into(&mut out, &separator);
        }
        if t.quantity == 1 {
            let single = coded(chat_text::SINGLE, &[(10, Arg::Coded(name.units()))])?;
            cat_into(&mut out, &single);
        } else {
            cat_into(&mut out, name.units());
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The two lines for a completed trade with the partner named `partner`
/// (coded, the player's coded name): received first, then given.
#[must_use]
pub fn executed_lines(
    partner: &crate::ui_strings::WireText,
    mine: &Offer,
    theirs: &Offer,
    item: &dyn Fn(u32) -> Option<super::Item>,
) -> Vec<Vec<u16>> {
    use crate::guild_window::{Arg, coded};
    [(chat_text::RECEIVED, theirs), (chat_text::GAVE, mine)]
        .into_iter()
        .filter_map(|(id, offer)| {
            let text = offer_text(offer, item)?;
            coded(
                id,
                &[(10, Arg::Coded(partner.units())), (11, Arg::Coded(&text))],
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_OFFER_ITEMS, Offer, TradeEvent, TradeItem, TradeMessage, TradeOrder, TradeSession,
        chat_text, executed_lines,
    };
    use crate::ui_strings::WireText;

    /// A session with items 1 and 2 offered and 500 gold submitted, its
    /// orders so far taken.
    fn submitted() -> TradeSession {
        let mut s = TradeSession::default();
        assert!(s.apply(TradeMessage::PartnerAccepted { player: 7 }));
        for item in [1, 2] {
            assert!(s.offer_item(TradeItem { item, quantity: 1 }));
            assert!(s.apply(ACCEPTED));
        }
        assert!(s.modify(500));
        assert!(s.apply(ACCEPTED));
        s.take_commands();
        s
    }

    const ACCEPTED: TradeMessage = TradeMessage::Ack {
        code: super::ack::ACCEPTED,
    };
    const REFUSED: TradeMessage = TradeMessage::Ack {
        code: super::ack::REFUSED,
    };

    /// Change Offer takes back what stands: the submit, or after Accept the
    /// confirm, whose ack opens the offer again; with both sides confirmed
    /// nothing. Fails if an accepted offer sends the submit's revoke, which
    /// the server refuses.
    #[test]
    fn change_offer_takes_the_confirm_back_first() {
        let mut s = submitted();
        assert!(s.modify(0));
        assert_eq!(s.take_commands(), [TradeOrder::RevokeSubmit]);
        assert!(s.apply(ACCEPTED));
        assert!(!s.submitted);

        let mut s = submitted();
        assert!(s.confirm() && s.apply(ACCEPTED));
        s.take_commands();
        assert!(s.modify(0));
        assert_eq!(s.take_commands(), [TradeOrder::RevokeConfirm]);
        assert!(s.apply(ACCEPTED));
        assert!(!s.submitted && !s.confirmed, "open for changes at once");
        assert!(s.modify(40));
        assert_eq!(s.take_commands(), [TradeOrder::Submit { gold: 40 }]);

        let mut s = submitted();
        assert!(s.confirm() && s.apply(ACCEPTED));
        assert!(s.apply(TradeMessage::PartnerConfirmed));
        s.take_commands();
        assert!(s.settled() && !s.modify(0));
        s.take_back(Some(1));
        assert_eq!(s.take_commands(), []);
    }

    /// Items dragged out of an accepted offer: the confirm goes back once,
    /// then each item after the other's ack. Fails if an item is asked for
    /// while the offer still stands, or two orders are out at once.
    #[test]
    fn items_leave_an_accepted_offer_one_by_one() {
        let revoke = |item| TradeOrder::RevokeItem { item, quantity: 1 };
        let mut s = submitted();
        assert!(s.confirm());
        s.take_commands();
        s.take_back(Some(2));
        s.take_back(Some(1));
        s.take_back(Some(2));
        assert_eq!(s.take_commands(), [], "the confirm is not answered yet");
        for (order, left) in [
            (TradeOrder::RevokeConfirm, 2),
            (revoke(2), 2),
            (revoke(1), 1),
        ] {
            assert!(s.apply(ACCEPTED));
            assert_eq!(s.take_commands(), [order]);
            assert_eq!(s.mine.items.len(), left);
        }
        assert!(s.apply(ACCEPTED));
        assert_eq!((s.take_commands(), s.mine.items.len()), (vec![], 0));
    }

    /// Less gold than offered takes the submit back, once; a refusal ends it
    /// instead of asking for ever; a refused item stays.
    #[test]
    fn too_little_gold_takes_the_offer_back() {
        let mut s = submitted();
        s.gold_changed(500);
        assert_eq!(s.take_commands(), [], "enough");
        s.gold_changed(499);
        s.gold_changed(10);
        assert_eq!(s.take_commands(), [TradeOrder::RevokeSubmit]);
        assert!(s.apply(REFUSED));
        assert_eq!(s.take_commands(), []);
        s.gold_changed(499);
        assert!(s.apply(ACCEPTED));
        s.take_commands();
        assert!(!s.submitted);
        s.take_back(Some(1));
        assert!(s.apply(REFUSED));
        assert_eq!(s.mine.items.len(), 2);
        s.take_commands();
        s.take_back(Some(1));
        assert_eq!(s.take_commands().len(), 1, "a later try is sent");
    }

    /// The partner's offer holds at most `MAX_OFFER_ITEMS` items, as the
    /// window does: a review past it is dropped.
    #[test]
    fn the_partners_offer_stops_at_the_windows_slots() {
        let mut s = TradeSession::default();
        assert!(s.apply(TradeMessage::PartnerAccepted { player: 7 }));
        for item in 0..20 {
            let _ = s.apply(TradeMessage::ItemReview { item, quantity: 1 });
        }
        assert!(s.apply(TradeMessage::Execute));
        let (_, theirs) = s.take_executed().expect("the offers kept");
        assert_eq!(theirs.items.len(), MAX_OFFER_ITEMS);
    }

    /// `Execute` keeps the swapped offers for the UI, and a side that offered
    /// something gets its line — the partner's (`0x44c`) first, then mine
    /// (`0x44d`), each `10` the partner's coded name, `11` the offer; a side
    /// that offered nothing gets none. Fails when `Execute` does not keep the
    /// offers.
    #[test]
    fn a_completed_trade_writes_what_each_side_gave() {
        let mut s = TradeSession::default();
        assert!(s.apply(TradeMessage::PartnerAccepted { player: 7 }));
        assert!(s.apply(TradeMessage::FinalizeReview { gold: 1_500 }));
        assert!(s.apply(TradeMessage::Execute));
        assert!(s.take_events().contains(&TradeEvent::Executed));
        let (mine, theirs) = s.take_executed().expect("the offers kept");
        assert_eq!(theirs.gold, 1_500);
        assert_eq!(mine, Offer::default());
        assert_eq!(s.take_executed(), None, "once");
        let partner = WireText::from_wire(
            crate::guild_window::coded(
                8,
                &[(
                    7,
                    crate::guild_window::Arg::Literal(
                        &"Qz Partner".encode_utf16().collect::<Vec<_>>(),
                    ),
                )],
            )
            .unwrap(),
        );
        let lines = executed_lines(&partner, &mine, &theirs, &|_| None);
        assert_eq!(lines.len(), 1, "nothing given: one line");
        let head = crate::guild_window::coded(chat_text::RECEIVED, &[]).unwrap();
        assert_eq!(lines[0][..head.len() - 1], head[..head.len() - 1]);
        let gold = crate::guild_window::gold_coded(1_500).unwrap();
        let gold = crate::guild_window::strip_final(&gold);
        assert!(lines[0].windows(gold.len()).any(|w| w == gold), "the gold");
    }
    /// The names over a cart: a stack's name as it is, a single one through
    /// [`chat_text::SINGLE`], one separator between; nothing while a name is
    /// missing. Fails when the unnamed item is skipped or there is no
    /// separator.
    #[test]
    fn a_carts_names_wait_for_every_item() {
        use crate::guild_window::{Arg, coded, strip_final};
        use crate::inventory::{HighDetail, Item, ItemData, NO_PROFESSION};
        let item = |id: u32| Item {
            data: ItemData::default(),
            quantity: 9,
            formula: 0,
            salvageable: 0,
            high: (id != 3).then(|| HighDetail {
                name: coded(0x1234 + id, &[]).map(WireText::from_wire),
                ..HighDetail::default()
            }),
            at: None,
            profession: NO_PROFESSION,
            customized: false,
        };
        let named = |offered: &[(u32, u8)]| {
            let items: Vec<_> = offered
                .iter()
                .map(|&(item, quantity)| super::TradeItem { item, quantity })
                .collect();
            super::cart_text(&items, &|id| Some(item(id)))
        };
        let name = |id: u32, n: u16| super::super::naming::coded_name(&item(id), 0xff, n).unwrap();
        assert_eq!(named(&[]), None);
        assert_eq!(named(&[(1, 5)]).as_deref(), Some(name(1, 5).units()));
        assert_eq!(named(&[(1, 5), (3, 1)]), None, "a name is missing");
        let single = coded(chat_text::SINGLE, &[(10, Arg::Coded(name(2, 1).units()))]).unwrap();
        let dot: Vec<u16> = ". ".encode_utf16().collect();
        let dot = coded(chat_text::CART_SEPARATOR, &[(7, Arg::Literal(&dot))]).unwrap();
        let both = named(&[(1, 5), (2, 1)]).unwrap();
        assert!(both.starts_with(strip_final(name(1, 5).units())));
        assert!(both.ends_with(&single));
        let dot = strip_final(&dot);
        assert_eq!(both.windows(dot.len()).filter(|w| *w == dot).count(), 1);
    }
}
