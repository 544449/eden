//! GWToolbox's shorthand weapon ping in the world
//! (`eden_client::qol::item_ping` has the rules and the provenance).
//!
//! - The weapon bar blocks its call (`CtoS 37`) while
//!   `EdenPref::ShorthandItemPing` is on and hands over the set's two items
//!   (`hud::weapons`, the player's own press with the alert held only).
//! - [`super::WorldUi::item_ping_frame`] (every frame, with the strings): each
//!   item's `PingItem(item, NAME | DESC)` message is composed from Eden's
//!   coded name and description and submitted to the string service; a
//!   decoded message becomes party chat sends (`#`, `CtoS 100` through
//!   `eden_client::chat::compose`), as `PendingChatMessage::Send` packs them.
//!   A message that fails to decode sends nothing.
//!
//! GWToolbox's 0.5 s `Cooldown` gates re-sends of one pending message, which
//! this path never makes; nothing else is delayed.
//!
//! Eden-original glue.

use eden_client::chat::ChatTab;
use eden_client::chat::compose::{self, Outgoing};
use eden_client::inventory::naming::ItemTables;
use eden_client::qol::item_ping;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::Resources;
use eden_ui::game::strings::{StringState, plain_text};

/// How long a message waits for its text before it is dropped (as the party-add
/// and target-search waits): a wire that never lands (one the string service
/// evicted) would otherwise hold every later ping.
const PING_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// The messages waiting for their text, oldest first, with when each was
/// submitted.
#[derive(Debug, Default)]
pub(crate) struct PingHost {
    pending: Vec<(WireHandle, std::time::Instant)>,
    /// `/pingitem`'s items and parts, for the next frame.
    queued: Vec<(u32, u8)>,
}

impl PingHost {
    /// `PingItem(item, parts)` for each, in order.
    pub(crate) fn queue(&mut self, items: impl IntoIterator<Item = (u32, u8)>) {
        self.queued.extend(items);
    }
}

/// The party chat line for one packed chunk: `#` + the text.
pub(crate) fn party_send(chunk: &[u16]) -> Option<(u32, Vec<u16>)> {
    match compose::compose(ChatTab::Party, chunk, &[], None) {
        Ok(Outgoing::Send { agent, text }) => Some((agent, text)),
        Ok(Outgoing::Local(_)) | Err(_) => None,
    }
}

impl super::WorldUi {
    /// Each frame (with the strings): the blocked calls' items composed and
    /// submitted; decoded messages sent to party chat.
    pub fn item_ping_frame(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
        tables: &dyn ItemTables,
    ) {
        // `PingItem(weapon_item_id)`, then `PingItem(offhand_item_id)` (both
        // parts); then `/pingitem`'s. An id the store does not hold pings
        // nothing.
        let weapons = self
            .hud
            .take_weapon_pings()
            .into_iter()
            .flatten()
            .map(|id| (id, item_ping::PART_BOTH));
        let typed = std::mem::take(&mut self.item_pings.queued);
        for (id, parts) in weapons.chain(typed) {
            if let Some(wire) = self
                .inventory_host
                .item(id)
                .and_then(|i| item_ping::ping_wire(i, parts, tables))
            {
                self.item_pings
                    .pending
                    .push((service.submit_wire(wire), std::time::Instant::now()));
            }
        }
        // In order: a later message waits for an earlier one, up to
        // [`PING_TIMEOUT`].
        while let Some(&(h, since)) = self.item_pings.pending.first() {
            match res.strings().get(StringKey::Wire(h)) {
                StringState::Pending if since.elapsed() < PING_TIMEOUT => break,
                StringState::Pending => {
                    tracing::warn!(
                        "shorthand item ping: the message did not decode in time; nothing sent"
                    );
                }
                StringState::Ready(text) => {
                    for chunk in item_ping::send_chunks(&plain_text(&text)) {
                        if let Some((agent, text)) = party_send(&chunk) {
                            tracing::info!("shorthand item ping: party chat sent");
                            self.requests
                                .push(super::WorldRequest::Chat { agent, text });
                        }
                    }
                }
                StringState::Failed(_) => {
                    tracing::warn!("shorthand item ping: the message did not decode; nothing sent");
                }
            }
            self.item_pings.pending.remove(0);
            service.release(h);
        }
    }
}

#[cfg(test)]
mod tests {
    /// A message whose text never lands is dropped after [`PING_TIMEOUT`],
    /// so the pings behind it go on. Fails without the timeout: it waits
    /// for ever and holds every later ping.
    ///
    /// [`PING_TIMEOUT`]: super::PING_TIMEOUT
    #[test]
    fn a_message_that_never_decodes_is_dropped_in_time() {
        let mut res = eden_ui::game::test_support::resources();
        let mut service = eden_client::ui_strings::StringService::unavailable();
        let mut ui = super::super::WorldUi::default();
        let wire = eden_client::agent_text::names::literal_name("Ping").expect("a wire");
        let h = service.submit_wire(wire);
        let long_ago = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(10))
            .expect("a past instant");
        ui.item_pings.pending.push((h, long_ago));
        let tables = eden_client::inventory::naming::NoTables;
        ui.item_ping_frame(&mut res, &mut service, &tables);
        let none: [(eden_client::ui_strings::WireHandle, std::time::Instant); 0] = [];
        assert_eq!(ui.item_pings.pending, none);
    }

    /// The ping goes to party chat: `#` and the text, agent 0.
    #[test]
    fn a_chunk_is_a_party_line() {
        let chunk: Vec<u16> = "Sword, Dmg 15-22".encode_utf16().collect();
        let (agent, text) = super::party_send(&chunk).expect("sent");
        assert_eq!(agent, 0);
        assert_eq!(text.first(), Some(&u16::from(b'#')));
        assert_eq!(text.get(1..), Some(chunk.as_slice()));
    }
}
