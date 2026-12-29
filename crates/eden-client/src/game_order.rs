//! The UI's character- and party-block orders that are neither item orders nor
//! casts: hero commands and flags, compass strokes, bar edits, attribute
//! changes, calls, the viewpoint and target selection, titles, travel.
//! Neutral values the composition root hands the game link as
//! [`crate::inventory::ItemOrder::Game`]: the shared
//! [`eden_orders::GameOrder`] that `eden-network`'s `ctos` encodes, one
//! variant for one (the client's own
//! `GameCommand` copy is gone).
//!
//! **Real sends**. Every
//! sender keeps one tracing line next to the order. Names, texts and `Guid`s
//! travel as [`WireText`] / [`GuidBytes`], whose `Debug` prints no content
//! (no content in logs).

pub use eden_orders::{
    ATTRIB_SET_ALL, GUILD_SERVICE_WORDS, GameOrder, GuidBytes, PVP_ITEM_PARTS, SELECT_BATTLE_UNITS,
    WireText,
};

/// `52 OrderGuildAddService {u32 cost, u8 service, no words}`: the
/// guild lord's Add (`crate::vendor::guild_service`): no words (`count` 0).
#[must_use]
pub const fn guild_add_service(cost: u32, service: u8) -> GameOrder {
    GameOrder::GuildAddService {
        cost,
        service,
        count: 0,
        words: [0; GUILD_SERVICE_WORDS],
    }
}

/// `56 OrderGuildSetTabard {price, tabard}`: the emblemer's Accept, the
/// tabard as `crate::vendor::guild_tabard::wire` lays it out (five bytes, its
/// word, its last byte).
#[must_use]
pub const fn guild_set_tabard(price: u32, tabard: ([u8; 5], u16, u8)) -> GameOrder {
    let (bytes, word, byte) = tabard;
    GameOrder::GuildSetTabard {
        price,
        bytes,
        word,
        byte,
    }
}

/// `170 SearchBeginRequest {search mode, wstr[32], unsigned}`: the Trade
/// window's Seek Party (`GW::PartyMgr::SearchParty(type, text)`: the client's
/// party-search seek with its last argument 0). The text is cut to the
/// message's 31 units, as the client's copy into it cuts.
#[must_use]
pub fn search_begin(mode: u8, text: &[u16]) -> GameOrder {
    search_begin_for(mode, text, 0)
}

/// [`search_begin`] for the Party Search window: `target` is the listing
/// "Join" was pressed on, 0 for none.
#[must_use]
pub fn search_begin_for(mode: u8, text: &[u16], target: u16) -> GameOrder {
    let used = text.len().min(eden_orders::SEARCH_TEXT_UNITS);
    let mut units = [0; eden_orders::SEARCH_TEXT_UNITS];
    for (slot, &unit) in units.iter_mut().zip(text) {
        *slot = unit;
    }
    GameOrder::SearchBegin {
        mode,
        text: WireText {
            units,
            len: u8::try_from(used).unwrap_or(0),
        },
        value: target,
    }
}
