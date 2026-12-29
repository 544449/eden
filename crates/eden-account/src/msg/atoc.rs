//! `AtoC` (`AUTH_SMSG`) decode — all 32 messages the client registers on the
//! account link.
//!
//! For the wire encoding see [`crate::msg::wire`].
//!
//! # Why all 32
//!
//! Because a partial decoder is not a smaller version of a whole one — it is
//! a broken one, and the reason is structural rather than a matter of
//! confidence.
//!
//! There is **no length prefix, no delimiter and no per-message envelope** on
//! this wire; message extent is implied entirely by the field list of the
//! opcode just read. So a
//! message this crate cannot decode is a message it cannot *skip* either: the
//! next opcode would be read from the middle of the previous body and the
//! stream desynchronises permanently. Decoding ten of 32 would work until the
//! first `AtoC 11 FriendNotify` and then produce confident garbage.
//!
//! Computing a length without decoding needs the same field list that decoding
//! needs, so the cheaper-looking option costs the same and yields less.
//!
//! # The three binary-parsing questions
//!
//! 1. **Minimum valid input: 4 bytes**, and the message that achieves it is
//!    `AtoC 23 MotdTextResponse` — a `u16` opcode and an empty `arr(4096)`'s
//!    `u16` count, with no transaction id. Every other message is at least
//!    6 bytes (`AtoC 0` and `AtoC 19`, an opcode and one `u32`). A 2-byte
//!    buffer decodes no message at all; a 0-byte buffer is well-formed input
//!    that yields [`AtoCError::Cursor`].
//!
//! 2. **Maximum induced allocation: one `Vec<u16>` of at most 4 KiB, from
//!    `AtoC 4 StringResponse`.** That is the whole channel's ceiling, and it
//!    is a descriptor bound rather than a measurement: `wstr[2048]` admits at
//!    most 2,047 UTF-16 units, 4,094 bytes. Every other message is far under
//!    it — the largest of the other 31 is `AtoC 13 SendText` at two
//!    `wstr[256]`, ≤ 1,020 bytes.
//!
//!    **Every array is borrowed, so it costs nothing**: `AtoC 23`'s 4 KiB
//!    chunk, `AtoC 22`'s 2 KiB blob and `AtoC 17`'s 200-byte feature list are
//!    `&'a [u8]` into the caller's buffer. The one other `Vec` on the channel is
//!    `AtoC 26 ReportInstanceCount2`'s repeat group, capped at 11 two-byte
//!    entries by its own descriptor and sized only after
//!    [`Cursor::bounded_count`](eden_core::Cursor::bounded_count).
//!
//!    None of these bounds is trusted from the wire. Each is the descriptor's
//!    `param`, checked **before** the payload is read.
//!
//! 3. **Truncation, unknown version, invalid offset.**
//!    - *Truncation* is [`AtoCError::Cursor`], and on a live link it means
//!      **"need more bytes"** rather than "malformed" — see "The transport
//!      seam" below. A failed read never advances the cursor.
//!    - *Unknown version*: **this format has no version field anywhere.** The
//!      descriptor tables are compiled into the client; the closest thing to a
//!      version is the build id in the pre-protocol header, which is
//!      transport's business and not this layer's. What stands in for a version
//!      check is the opcode: one the client does not register is
//!      [`AtoCError::UnregisteredOpcode`], the same graceful teardown the
//!      client performs.
//!    - *Invalid offset*: there are **no offsets on this wire at all** —
//!      no pointers, no seeks, nothing self-referential. Every field is read
//!      sequentially from the cursor, so the class does not arise.
//!
//! # The transport seam — what this module deliberately does not do
//!
//! No socket, no Diffie-Hellman, no RC4, no framing, no resumable stream
//! state. [`AtoC::decode`] takes a [`Cursor`] and advances it past exactly one
//! message. A driver above supplies the plaintext and owns the loop:
//!
//! - **Resumability** is the driver's, and the cursor is the whole mechanism
//!   it needs. `Cursor` is `Clone`: snapshot it before `decode`, and on
//!   [`AtoCError::Cursor`] restore the snapshot and wait for more bytes.
//!   Every other error is a protocol violation and tears the link down, which
//!   is what the client does.
//! - **`AtoC 23 MotdTextResponse` accumulation** is the driver's too. This
//!   module decodes one chunk; the stream is terminated by a zero-length
//!   chunk, then decompressed and CRC-checked and written to file id 10.
//!   That path touches the decompressor and the
//!   filesystem and belongs nowhere near a pure decoder.
//! - **Nothing is carried from one message to the next.** Eden decodes into
//!   fresh values, so earlier traffic — other players' names and account GUIDs
//!   — cannot show up in a later message.
//!
//! # Naming
//!
//! Message names are the client's own —
//! **not** the reference projects', which are wrong at least twice. `AtoC 20`
//! is `AccountEMailStatus`, not `FRIEND_STREAM_END`; `AtoC 38` is
//! `ShopPromotionBits`, not `SERVER_RESPONSE`. Both mislabels survive a size
//! check.
//!
//! **A field the client does not name is called `unnamed_<n>`.** There are eighteen
//! of them. The alternative — borrowing a plausible name from Headquarter — is what
//! produced `FRIEND_STREAM_END`. Where a name *is* assumed, the field's doc says so.
//!
//! Enum-valued fields (network error code, `ETerritory`, player state, …) are
//! plain integers here. Their value sets are not known. The one exception is
//! [`NET_SUCCESS`], which is named because the client names it.

use eden_core::Cursor;

use crate::msg::error::AtoCError;
use crate::msg::types::{Guid, NetAddress};
use crate::msg::wire::{
    read_array, read_guid, read_net_address, read_repeat_count, read_u8_slot, read_u16_slot,
    read_units, read_wstr,
};

/// The opcode of every `AUTH_SMSG` the client registers.
///
/// The set is
/// `{0,1,2,3,4,6,7,8,9,10,11,12,13,14,16,17,18,19,20,21,22,23,24,26,27,28,29,32,33,35,38,39}`
/// — 32 entries. The eight other numbers in `0..=39` are not inbound messages.
pub mod opcode {
    /// `PingResponse`.
    pub const PING_RESPONSE: u16 = 0;
    /// `RegisterResponse`.
    pub const REGISTER_RESPONSE: u16 = 1;
    /// `BetaInviteCount`.
    pub const BETA_INVITE_COUNT: u16 = 2;
    /// `ErrorResponse`.
    pub const ERROR_RESPONSE: u16 = 3;
    /// `StringResponse`.
    pub const STRING_RESPONSE: u16 = 4;
    /// `AccountAddCdKeyResult`.
    pub const ACCOUNT_ADD_CD_KEY_RESULT: u16 = 6;
    /// `CharacterListData`.
    pub const CHARACTER_LIST_DATA: u16 = 7;
    /// `LocationError`.
    pub const LOCATION_ERROR: u16 = 8;
    /// `RedirectClientResponse`.
    pub const REDIRECT_CLIENT_RESPONSE: u16 = 9;
    /// `FriendListData`.
    pub const FRIEND_LIST_DATA: u16 = 10;
    /// `FriendNotify`.
    pub const FRIEND_NOTIFY: u16 = 11;
    /// `PlayerWhisper`.
    pub const PLAYER_WHISPER: u16 = 12;
    /// `SendText`.
    pub const SEND_TEXT: u16 = 13;
    /// `AccountTimedKeyData`.
    pub const ACCOUNT_TIMED_KEY_DATA: u16 = 14;
    /// `MessageListData`.
    pub const MESSAGE_LIST_DATA: u16 = 16;
    /// `AccountInfo`.
    pub const ACCOUNT_INFO: u16 = 17;
    /// `MessageReceive`.
    pub const MESSAGE_RECEIVE: u16 = 18;
    /// `MessageGetAck`.
    pub const MESSAGE_GET_ACK: u16 = 19;
    /// `AccountEMailStatus`. **Not** `FRIEND_STREAM_END`.
    pub const ACCOUNT_EMAIL_STATUS: u16 = 20;
    /// `AccessKeyType`.
    pub const ACCESS_KEY_TYPE: u16 = 21;
    /// `AccountAuthData`.
    pub const ACCOUNT_AUTH_DATA: u16 = 22;
    /// `MotdTextResponse`.
    pub const MOTD_TEXT_RESPONSE: u16 = 23;
    /// `AccountRightsUpdated`.
    pub const ACCOUNT_RIGHTS_UPDATED: u16 = 24;
    /// `ReportInstanceCount2`.
    pub const REPORT_INSTANCE_COUNT2: u16 = 26;
    /// `BlockInfoError`.
    pub const BLOCK_INFO_ERROR: u16 = 27;
    /// `ShopStatusResponse`.
    pub const SHOP_STATUS_RESPONSE: u16 = 28;
    /// `ShopCatalogGenResponse`.
    pub const SHOP_CATALOG_GEN_RESPONSE: u16 = 29;
    /// `FriendLocationUpdated`.
    pub const FRIEND_LOCATION_UPDATED: u16 = 32;
    /// `GuildLocationUpdated`.
    pub const GUILD_LOCATION_UPDATED: u16 = 33;
    /// `ShopCatalogItemResponse`.
    pub const SHOP_CATALOG_ITEM_RESPONSE: u16 = 35;
    /// `ShopPromotionBits`. **Not** `SERVER_RESPONSE`.
    pub const SHOP_PROMOTION_BITS: u16 = 38;
    /// `ShopValidateReceiptResponse`.
    pub const SHOP_VALIDATE_RECEIPT_RESPONSE: u16 = 39;
}

/// The network error code for success.
pub const NET_SUCCESS: u32 = 0;

/// `param` of every `wstr` carrying a character, friend or account name:
/// `wstr[20]`, so at most 19 UTF-16 units.
const NAME_BOUND: usize = 20;
/// `param` of the `wstr[256]` message-body fields.
const TEXT_BOUND: usize = 256;
/// `param` of `AtoC 4 StringResponse`'s `wstr[2048]` — the largest string on
/// the channel and the source of its allocation ceiling.
const LONG_TEXT_BOUND: usize = 2048;

/// `param` of `AtoC 7`'s character-summary array.
///
/// The summary's own layout (appearance, professions, level, campaign) is
/// **not** decoded here: it is a
/// structure inside a field, not a field of the message.
const SUMMARY_RESERVE: usize = 64;
/// `param` of the access-feature arrays in `AtoC 17` and `AtoC 24`.
///
/// The count is in **bytes**, four to a feature.
const FEATURES_RESERVE: usize = 200;
/// `param` of `AtoC 14`'s array of timed keys.
const TIMED_KEY_RESERVE: usize = 32;
/// `param` of `AtoC 22 AccountAuthData`'s array.
const AUTH_DATA_RESERVE: usize = 2048;
/// `param` of `AtoC 23`'s MOTD chunk and `AtoC 39`'s receipt array.
const BLOB_4K_RESERVE: usize = 4096;
/// `param` of `AtoC 26`'s repeat group. An outpost index is also below 11.
const OUTPOST_MAX: usize = 11;

/// `AtoC 0 PingResponse` — `{u32}`.
///
/// The client ignores it. The `CtoA 0` it answers carries `{u32 op, u32
/// timestamp = the millisecond clock | 1}`, so this field is *plausibly* the
/// echoed timestamp; it is left unnamed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PingResponse {
    /// Unnamed `u32`.
    pub unnamed_04: u32,
}

/// `AtoC 1 RegisterResponse` — `{u32, u32 ETerritory}`.
///
/// **Has side effects in the client, and a reimplementation that treats it as
/// a plain data message will not log in.** On the first one of a connection
/// the client starts its ~120 s ping and sends `AUTH_CMSG 35 {u32 crc32}`, the
/// CRC32 of its cached MOTD file: it declares which MOTD revision it holds,
/// which is what makes the server withhold or send `AtoC 23`. None of that is
/// this layer's job; it is recorded here because this is where a reader will
/// look for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RegisterResponse {
    /// Unnamed `u32`.
    pub unnamed_04: u32,
    /// `ETerritory`: the user's location.
    pub territory: u32,
}

/// `AtoC 2 BetaInviteCount` — `{u32 trans, u32}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BetaInviteCount {
    /// Transaction id.
    pub trans: u32,
    /// Unnamed `u32`. The count, by the message's name.
    pub unnamed_08: u32,
}

/// `AtoC 3 ErrorResponse` — `{u32 trans, u32 network error code}`.
///
/// The channel's generic transaction response: `error` answers the request
/// with the same `trans`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ErrorResponse {
    /// Transaction id.
    pub trans: u32,
    /// network error code. See [`NET_SUCCESS`].
    pub error: u32,
}

/// `AtoC 4 StringResponse` — `{u32 trans, wstr[2048]}`.
///
/// The channel's allocation ceiling; see the module docs, question 2.
#[derive(Clone, PartialEq, Eq)]
pub struct StringResponse {
    /// Transaction id.
    pub trans: u32,
    /// The string.
    pub text: Vec<u16>,
}

/// `AtoC 6 AccountAddCdKeyResult` — `{u32 trans, u64 ×4, u32}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AccountAddCdKeyResult {
    /// Transaction id.
    pub trans: u32,
    /// Unnamed `u64`.
    pub unnamed_08: u64,
    /// Unnamed `u64`.
    pub unnamed_10: u64,
    /// Unnamed `u64`.
    pub unnamed_18: u64,
    /// Unnamed `u64`.
    pub unnamed_20: u64,
    /// Unnamed `u32`.
    pub unnamed_28: u32,
}

/// `AtoC 7 CharacterListData` — one message **per character**, with no count
/// and no terminator.
///
/// The pregame character list is this message repeated. `AtoC 17 AccountInfo`
/// arrives first; the client does not learn how many characters to expect.
#[derive(Clone, PartialEq, Eq)]
pub struct CharacterListData<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The character's `Guid`.
    pub character_guid: Guid,
    /// Per-character network error code.
    pub error: u32,
    /// The character name.
    pub name: String,
    /// The character summary, at most **64** bytes (`SUMMARY_RESERVE`).
    ///
    /// Borrowed and undecoded here — see `SUMMARY_RESERVE`. It contains
    /// uninitialised process memory in its padding, so it is never to be
    /// committed as a fixture.
    ///
    /// [`CharacterSummary::parse`](super::summary::CharacterSummary::parse)
    /// decodes it, and reading it through that rather than by hand is what
    /// keeps the padding out of everything downstream.
    pub summary: &'a [u8],
}

/// `AtoC 8 LocationError` — `{u32 trans, u32 ETerritory, NetAddress, u32
/// network error code}`.
///
/// **`Debug` is hand-written**: the address is a game server's, the
/// same kind as `AtoC 9`'s, so it is redacted like that one (the crate docs'
/// redaction table, row "handoff").
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LocationError {
    /// Transaction id.
    pub trans: u32,
    /// `ETerritory`.
    pub territory: u32,
    /// The address the location refers to.
    pub address: NetAddress,
    /// network error code.
    pub error: u32,
}

impl core::fmt::Debug for LocationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LocationError")
            .field("trans", &self.trans)
            .field("territory", &self.territory)
            .field("address", &format_args!("[redacted]"))
            .field("error", &self.error)
            .finish()
    }
}

/// `AtoC 9 RedirectClientResponse` — the B → C handoff.
///
/// Answers `CtoA 41 RequestGameInstance` **or** `CtoA 37 RequestGuildHall`;
/// the same reply serves both. This is the message that turns *"you hold a
/// token"* into *"you know where to send it"*.
///
/// **`Debug` is hand-written**: the two tokens are what the game
/// server is presented with on connect, and the address locates the
/// instance, so all three are the handoff's credentials (the crate docs'
/// redaction table, row "handoff"). It prints the transaction and the map
/// only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RedirectClientResponse {
    /// Transaction id. Pairs with the `CtoA 41`/`37` request.
    pub trans: u32,
    /// Do not assume it is sequential; do not assume it is unpredictable.
    pub map_token: u32,
    /// The map id.
    ///
    /// The requesting character's `lastOutpost` in its `AtoC 7` summary, `CtoA
    /// 41`'s third `u32`, and this field are the same number in the same
    /// transaction.
    pub map_id: u32,
    /// Where the game server is.
    pub address: NetAddress,
    /// Presented to the game server on connect.
    pub player_token: u32,
}

impl core::fmt::Debug for RedirectClientResponse {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RedirectClientResponse")
            .field("trans", &self.trans)
            .field("map_token", &format_args!("[redacted]"))
            .field("map_id", &self.map_id)
            .field("address", &format_args!("[redacted]"))
            .field("player_token", &format_args!("[redacted]"))
            .finish()
    }
}

/// `AtoC 10 FriendListData` — `{u32 trans, u32 player state, Guid,
/// wstr[20]}`.
#[derive(Clone, PartialEq, Eq)]
pub struct FriendListData {
    /// Transaction id.
    pub trans: u32,
    /// player state.
    pub player_state: u32,
    /// The friend's `Guid`.
    pub guid: Guid,
    /// The friend's name.
    pub name: Vec<u16>,
}

/// `AtoC 11 FriendNotify` — `{u32 player status, Guid, wstr[20], wstr[20]}`.
///
/// **No transaction id.** It is a subscription push, not a reply, which is
/// most of why this link reads as a persistent account
/// session rather than a login handshake.
#[derive(Clone, PartialEq, Eq)]
pub struct FriendNotify {
    /// player status.
    ///
    /// Assumed: **`1 = online`, `0 = offline`**: a `1` is followed by an `AtoC
    /// 32` location update for that friend, a `1` is the only case where
    /// [`character_name`](Self::character_name) is populated, and the client
    /// sends `CtoA 14 SetPlayerStatus = 1` right after login and `= 0` before
    /// logout.
    pub player_status: u32,
    /// The friend's `Guid`.
    pub guid: Guid,
    /// The friend's account name.
    pub friend_name: Vec<u16>,
    /// The friend's current character. Empty unless
    /// [`player_status`](Self::player_status) is `1`.
    pub character_name: Vec<u16>,
}

/// `AtoC 12 PlayerWhisper` — `{u32, wstr[20], wstr[256]}`.
///
/// **`Debug` is hand-written**: the name is another player's and the text
/// is their words (the crate docs' redaction table, row "chat"). It prints
/// the `u32` and two lengths.
#[derive(Clone, PartialEq, Eq)]
pub struct PlayerWhisper {
    /// Unnamed `u32`.
    pub unnamed_04: u32,
    /// `wstr[20]`. Assumed to be a name: 20 is the channel's character-name
    /// bound.
    pub name: Vec<u16>,
    /// `wstr[256]`. Assumed: the whisper body.
    pub text: Vec<u16>,
}

/// `AtoC 13 SendText` — `{u32 network error code, u32, wstr[256], wstr[256]}`.
///
/// Shown as system text; the meaning of neither string is known.
///
/// **`Debug` is hand-written**, like [`PlayerWhisper`]'s: the strings may hold
/// anything, so they are treated as chat (redaction table, row "chat"). It
/// prints both `u32`s and two lengths.
#[derive(Clone, PartialEq, Eq)]
pub struct SendText {
    /// network error code.
    pub error: u32,
    /// Unnamed `u32`.
    pub unnamed_08: u32,
    /// First `wstr[256]`.
    pub text_a: Vec<u16>,
    /// Second `wstr[256]`.
    pub text_b: Vec<u16>,
}

/// A string rendered as its kind and UTF-16 length, never its content.
struct Units(&'static str, usize);

impl core::fmt::Debug for Units {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "[{}, {} units]", self.0, self.1)
    }
}

impl core::fmt::Debug for PlayerWhisper {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PlayerWhisper")
            .field("unnamed_04", &self.unnamed_04)
            .field("name", &Units("name", self.name.len()))
            .field("text", &Units("text", self.text.len()))
            .finish()
    }
}

impl core::fmt::Debug for SendText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SendText")
            .field("error", &self.error)
            .field("unnamed_08", &self.unnamed_08)
            .field("text_a", &Units("text", self.text_a.len()))
            .field("text_b", &Units("text", self.text_b.len()))
            .finish()
    }
}

// Every other `AtoC` carrying a player name, free text, or an opaque payload
// that may be a key, a receipt or client heap renders those as lengths — the
// redaction table's "personal data" and "chat" rows. Integers, enums and the
// (already redacting) `Guid` print as themselves.

impl core::fmt::Debug for StringResponse {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StringResponse")
            .field("trans", &self.trans)
            .field("text", &Units("text", self.text.len()))
            .finish()
    }
}

impl core::fmt::Debug for CharacterListData<'_> {
    /// The summary is a length too: it carries uninitialised client heap in
    /// its padding.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CharacterListData")
            .field("trans", &self.trans)
            .field("character_guid", &self.character_guid)
            .field("error", &self.error)
            .field("name", &Units("name", self.name.encode_utf16().count()))
            .field("summary_len", &self.summary.len())
            .finish()
    }
}

impl core::fmt::Debug for FriendListData {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FriendListData")
            .field("trans", &self.trans)
            .field("player_state", &self.player_state)
            .field("guid", &self.guid)
            .field("name", &Units("name", self.name.len()))
            .finish()
    }
}

impl core::fmt::Debug for FriendNotify {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FriendNotify")
            .field("player_status", &self.player_status)
            .field("guid", &self.guid)
            .field("friend_name", &Units("name", self.friend_name.len()))
            .field("character_name", &Units("name", self.character_name.len()))
            .finish()
    }
}

impl core::fmt::Debug for AccountTimedKeyData<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AccountTimedKeyData")
            .field("unnamed_04", &self.unnamed_04)
            .field("unnamed_08", &self.unnamed_08)
            .field("keys_len", &self.keys.len())
            .finish()
    }
}

impl core::fmt::Debug for MailData {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MailData")
            .field("mail_type", &self.mail_type)
            .field("unnamed_08", &self.unnamed_08)
            .field("guid", &self.guid)
            .field("name_a", &Units("name", self.name_a.len()))
            .field("name_b", &Units("name", self.name_b.len()))
            .field("text", &Units("text", self.text.len()))
            .finish()
    }
}

impl core::fmt::Debug for AccountAuthData<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AccountAuthData")
            .field("trans", &self.trans)
            .field("data_len", &self.data.len())
            .finish()
    }
}

impl core::fmt::Debug for LocationUpdated {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LocationUpdated")
            .field("map_id", &self.map_id)
            .field("district", &self.district)
            .field("territory", &self.territory)
            .field("language", &self.language)
            .field("name", &Units("name", self.name.len()))
            .finish()
    }
}

impl core::fmt::Debug for ShopValidateReceiptResponse<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ShopValidateReceiptResponse")
            .field("trans", &self.trans)
            .field("data_len", &self.data.len())
            .finish()
    }
}

/// `AtoC 14 AccountTimedKeyData` — `{u32, u32, arr(32)
/// timed keys}`.
#[derive(Clone, PartialEq, Eq)]
pub struct AccountTimedKeyData<'a> {
    /// Unnamed `u32`.
    pub unnamed_04: u32,
    /// Unnamed `u32`.
    pub unnamed_08: u32,
    /// The timed-key payload. Borrowed and undecoded: the element layout is not
    /// known.
    pub keys: &'a [u8],
}

/// The shared layout of `AtoC 16 MessageListData` and `AtoC 18
/// MessageReceive` — `{u32 net mail message type, u32, Guid, wstr[20], wstr[20],
/// wstr[256]}`.
///
/// 18 has the same layout as 16. One struct, two variants: the
/// opcode is the discriminant and it is in [`AtoC`], where a reader already
/// has to look.
#[derive(Clone, PartialEq, Eq)]
pub struct MailData {
    /// The mail message type.
    pub mail_type: u32,
    /// Unnamed `u32`.
    pub unnamed_08: u32,
    /// The message's `Guid`.
    pub guid: Guid,
    /// First `wstr[20]`.
    pub name_a: Vec<u16>,
    /// Second `wstr[20]`.
    pub name_b: Vec<u16>,
    /// The body, `wstr[256]`.
    pub text: Vec<u16>,
}

/// `AtoC 17 AccountInfo` — the account, its rights, and the character it will
/// play.
///
/// ⚠ **The re-select instance of this message is reduced, and Eden must not
/// assume that away.** After `CtoA 10 CharacterSelect`, both `u64`s are zero
/// and the feature array is empty. The login instance's non-zero values are not
/// invariants of the message.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AccountInfo<'a> {
    /// Transaction id.
    pub trans: u32,
    /// `ETerritory`.
    pub territory: u32,
    /// Unnamed `u32`.
    pub unnamed_0c: u32,
    /// Unnamed `u64`. Paired with [`unnamed_18`](Self::unnamed_18) and with the
    /// feature array; the same pair appears in `AtoC 24 AccountRightsUpdated`,
    /// which reads as an account-rights bitmask; not named on that basis.
    pub unnamed_10: u64,
    /// Unnamed `u64`. See [`unnamed_10`](Self::unnamed_10).
    pub unnamed_18: u64,
    /// The account `Guid`.
    pub account_guid: Guid,
    /// The character `Guid`. Equals the `Guid` of one specific `AtoC 7` record,
    /// and **changes to the newly selected character's** after `CtoA 10`.
    pub character_guid: Guid,
    /// net billing info.
    pub billing: u32,
    /// The access-feature array (count in **bytes**), at most **200** bytes
    /// (`FEATURES_RESERVE`). See [`AccountInfo::access_features`].
    pub features: &'a [u8],
    /// Unnamed `u8` slot.
    ///
    /// ⚠ **Not an EULA flag.** It occupies a zero-extended 4-byte slot.
    pub unnamed_110: u32,
    /// Unnamed `u32`.
    pub unnamed_114: u32,
}

impl AccountInfo<'_> {
    /// The access-feature entries, four bytes each.
    ///
    /// The array's count is in **bytes**. A trailing partial entry, which the
    /// wire admits, is dropped, as the client drops it.
    pub fn access_features(&self) -> impl Iterator<Item = u32> + '_ {
        self.features
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
    }
}

/// `AtoC 19 MessageGetAck` — `{u32 network error code}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MessageGetAck {
    /// network error code.
    pub error: u32,
}

/// `AtoC 20 AccountEMailStatus` — `{u32 trans, u32 net account email status}`.
///
/// **Not `FRIEND_STREAM_END`.** It arrives inside the `CtoA 10 CharacterSelect`
/// transaction, in which no friend message is sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AccountEMailStatus {
    /// Transaction id.
    pub trans: u32,
    /// The e-mail status; `2` and `3` are the client's two validation failures.
    pub status: u32,
}

/// `AtoC 21 AccessKeyType` — `{u32 trans, u64, u64, u32, u32 ETerritory,
/// u32}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AccessKeyType {
    /// Transaction id.
    pub trans: u32,
    /// Unnamed `u64`.
    pub unnamed_08: u64,
    /// Unnamed `u64`.
    pub unnamed_10: u64,
    /// Unnamed `u32`.
    pub unnamed_18: u32,
    /// `ETerritory`.
    pub territory: u32,
    /// Unnamed `u32`.
    pub unnamed_20: u32,
}

/// `AtoC 22 AccountAuthData` — `{u32 trans, arr(2048)}`.
#[derive(Clone, PartialEq, Eq)]
pub struct AccountAuthData<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The payload, at most **2048** bytes (`AUTH_DATA_RESERVE`). Borrowed and
    /// undecoded.
    pub data: &'a [u8],
}

/// `AtoC 23 MotdTextResponse` — one chunk of a chunked, compressed,
/// CRC-checked file transfer.
///
/// **The only `AtoC` with no transaction id and the only one that touches the
/// filesystem** — and neither of those is this layer's problem. The client
/// appends each chunk to a buffer; a **zero-length chunk terminates** the
/// stream; the accumulated buffer is then `{u32 uncompressedSize; u32 crc32; u8
/// compressed[]}`, requires `len >= 8` and `uncompressedSize <= 0x8000`, is
/// decompressed, and its CRC32 must match before it is written to file id 10.
///
/// Decoding one chunk is this module's whole share of that. The accumulator
/// belongs to the driver — see the module docs, "The transport seam".
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MotdTextResponse<'a> {
    /// The chunk, at most **4096** bytes (`BLOB_4K_RESERVE`). **Empty means end
    /// of stream.**
    pub chunk: &'a [u8],
}

/// `AtoC 24 AccountRightsUpdated` — `{u32 (unused), u64, u64, arr(200)
/// access-feature[]}`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AccountRightsUpdated<'a> {
    /// Unnamed `u32`, *unused* by the client. Decoded anyway, because the field
    /// occupies wire bytes.
    pub unnamed_04: u32,
    /// Unnamed `u64`.
    pub unnamed_08: u64,
    /// Unnamed `u64`.
    pub unnamed_10: u64,
    /// The access-feature array (count in bytes), at most **200** bytes
    /// (`FEATURES_RESERVE`).
    pub features: &'a [u8],
}

/// One entry of `AtoC 26`'s repeat group: `{u8 index, u8 count}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OutpostInfo {
    /// The outpost index, below 11.
    pub index: u32,
    /// The instance count.
    pub count: u32,
}

/// `AtoC 26 ReportInstanceCount2` — `{u32 trans, rep(11){u8 index, u8
/// count}}`.
///
/// The channel's only repeat group.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReportInstanceCount2 {
    /// Transaction id.
    pub trans: u32,
    /// The group. At most **11** entries (`OUTPOST_MAX`).
    pub outposts: Vec<OutpostInfo>,
}

/// `AtoC 27 BlockInfoError` — `{u32, u32, u32 net gm reason, u32 network error code}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BlockInfoError {
    /// Unnamed `u32`.
    pub unnamed_04: u32,
    /// Unnamed `u32`.
    pub unnamed_08: u32,
    /// The GM reason.
    pub gm_reason: u32,
    /// network error code.
    pub error: u32,
}

/// `AtoC 28 ShopStatusResponse` — `{u32 trans, u32}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShopStatusResponse {
    /// Transaction id.
    pub trans: u32,
    /// Unnamed `u32`.
    pub unnamed_08: u32,
}

/// `AtoC 29 ShopCatalogGenResponse` — `{u32 trans, u32, u32 (unused)}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShopCatalogGenResponse {
    /// Transaction id.
    pub trans: u32,
    /// Unnamed `u32`.
    pub unnamed_08: u32,
    /// Unnamed `u32`, *unused* by the client.
    pub unnamed_0c: u32,
}

/// The shared layout of `AtoC 32 FriendLocationUpdated` and `AtoC 33
/// GuildLocationUpdated` — `{u32 mapId, u16 district, u8 ETerritory,
/// u8 language id, wstr[20] name}`.
///
/// ⚠ **Three of the five fields are narrow.** On the wire this message is
/// `2 + 4 + 2 + 1 + 1 + (2 + 2·units)` bytes, not five dwords.
#[derive(Clone, PartialEq, Eq)]
pub struct LocationUpdated {
    /// `u32`. Assumed to be the map id; **not a client name**.
    pub map_id: u32,
    /// `u16`, in a 4-byte slot. Assumed to be the district.
    pub district: u32,
    /// `ETerritory`, a `u8` in a 4-byte slot.
    pub territory: u32,
    /// `language id`, a `u8` in a 4-byte slot.
    pub language: u32,
    /// The name.
    pub name: Vec<u16>,
}

/// `AtoC 35 ShopCatalogItemResponse` — `{u32 trans, u32, blob(16)}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShopCatalogItemResponse {
    /// Transaction id.
    pub trans: u32,
    /// Unnamed `u32`.
    pub unnamed_08: u32,
    /// The 16-byte blob. It is a `blob(16)` descriptor like every other `Guid`
    /// on the channel, and is typed as one here without claiming it identifies
    /// an account.
    pub guid: Guid,
}

/// `AtoC 38 ShopPromotionBits` — `{u32 trans, u32}`.
///
/// **Not `SERVER_RESPONSE`.** It answers `CtoA 53 ShopGetPromotionBits`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShopPromotionBits {
    /// Transaction id.
    pub trans: u32,
    /// The promotion bits. Assumed from the message name.
    pub bits: u32,
}

/// `AtoC 39 ShopValidateReceiptResponse` — `{u32 trans, arr(4096)}`.
#[derive(Clone, PartialEq, Eq)]
pub struct ShopValidateReceiptResponse<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The payload, at most **4096** bytes (`BLOB_4K_RESERVE`).
    pub data: &'a [u8],
}

/// One decoded `AUTH_SMSG`.
///
/// Borrows the buffer it was decoded from, for the array payloads only:
/// strings are owned because their units are not aligned in it, arrays are
/// borrowed because they are the wire bytes at the wire's stride. A string is
/// its raw UTF-16 units, well-formed or not; only `AtoC 7`'s character name,
/// which goes back to the server, is a `String`.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum AtoC<'a> {
    /// Opcode 0.
    PingResponse(PingResponse),
    /// Opcode 1.
    RegisterResponse(RegisterResponse),
    /// Opcode 2.
    BetaInviteCount(BetaInviteCount),
    /// Opcode 3.
    ErrorResponse(ErrorResponse),
    /// Opcode 4.
    StringResponse(StringResponse),
    /// Opcode 6.
    AccountAddCdKeyResult(AccountAddCdKeyResult),
    /// Opcode 7.
    CharacterListData(CharacterListData<'a>),
    /// Opcode 8.
    LocationError(LocationError),
    /// Opcode 9.
    RedirectClientResponse(RedirectClientResponse),
    /// Opcode 10.
    FriendListData(FriendListData),
    /// Opcode 11.
    FriendNotify(FriendNotify),
    /// Opcode 12.
    PlayerWhisper(PlayerWhisper),
    /// Opcode 13.
    SendText(SendText),
    /// Opcode 14.
    AccountTimedKeyData(AccountTimedKeyData<'a>),
    /// Opcode 16.
    MessageListData(MailData),
    /// Opcode 17.
    AccountInfo(AccountInfo<'a>),
    /// Opcode 18 — the same layout as opcode 16.
    MessageReceive(MailData),
    /// Opcode 19.
    MessageGetAck(MessageGetAck),
    /// Opcode 20.
    AccountEMailStatus(AccountEMailStatus),
    /// Opcode 21.
    AccessKeyType(AccessKeyType),
    /// Opcode 22.
    AccountAuthData(AccountAuthData<'a>),
    /// Opcode 23.
    MotdTextResponse(MotdTextResponse<'a>),
    /// Opcode 24.
    AccountRightsUpdated(AccountRightsUpdated<'a>),
    /// Opcode 26.
    ReportInstanceCount2(ReportInstanceCount2),
    /// Opcode 27.
    BlockInfoError(BlockInfoError),
    /// Opcode 28.
    ShopStatusResponse(ShopStatusResponse),
    /// Opcode 29.
    ShopCatalogGenResponse(ShopCatalogGenResponse),
    /// Opcode 32.
    FriendLocationUpdated(LocationUpdated),
    /// Opcode 33 — the same layout as opcode 32.
    GuildLocationUpdated(LocationUpdated),
    /// Opcode 35.
    ShopCatalogItemResponse(ShopCatalogItemResponse),
    /// Opcode 38.
    ShopPromotionBits(ShopPromotionBits),
    /// Opcode 39.
    ShopValidateReceiptResponse(ShopValidateReceiptResponse<'a>),
}

impl<'a> AtoC<'a> {
    /// Decodes exactly one message, advancing `cur` past it.
    ///
    /// The opcode word is read **unmasked**: `0x8000` is outbound-only and that the client never
    /// expects to receive it. An inbound id with bit 15 set is therefore
    /// `>= 0x8000`, past any table, and comes back here as
    /// [`AtoCError::UnregisteredOpcode`] — the client's own outcome.
    ///
    /// On failure the cursor is left wherever the failing read stopped. A
    /// stream driver that wants to retry with more bytes clones the cursor
    /// before the call; see the module docs.
    ///
    /// # Errors
    ///
    /// Every variant of [`AtoCError`]. On a live link, distinguish
    /// [`AtoCError::Cursor`] — "need more bytes" — from the rest, which are
    /// protocol violations and tear the link down.
    #[allow(
        clippy::too_many_lines,
        reason = "a flat 32-arm opcode dispatch, which is what the client's own \
                  recv table is. Splitting it by \
                  opcode range would put an arbitrary seam through a table and \
                  make the missing-opcode check harder to see, not easier."
    )]
    pub fn decode(cur: &mut Cursor<'a>) -> Result<Self, AtoCError> {
        let opcode = cur.u16_le()?;
        match opcode {
            opcode::PING_RESPONSE => Ok(Self::PingResponse(PingResponse {
                unnamed_04: cur.u32_le()?,
            })),
            opcode::REGISTER_RESPONSE => Ok(Self::RegisterResponse(RegisterResponse {
                unnamed_04: cur.u32_le()?,
                territory: cur.u32_le()?,
            })),
            opcode::BETA_INVITE_COUNT => Ok(Self::BetaInviteCount(BetaInviteCount {
                trans: cur.u32_le()?,
                unnamed_08: cur.u32_le()?,
            })),
            opcode::ERROR_RESPONSE => Ok(Self::ErrorResponse(ErrorResponse {
                trans: cur.u32_le()?,
                error: cur.u32_le()?,
            })),
            opcode::STRING_RESPONSE => Ok(Self::StringResponse(StringResponse {
                trans: cur.u32_le()?,
                text: read_units(cur, LONG_TEXT_BOUND)?,
            })),
            opcode::ACCOUNT_ADD_CD_KEY_RESULT => {
                Ok(Self::AccountAddCdKeyResult(AccountAddCdKeyResult {
                    trans: cur.u32_le()?,
                    unnamed_08: cur.u64_le()?,
                    unnamed_10: cur.u64_le()?,
                    unnamed_18: cur.u64_le()?,
                    unnamed_20: cur.u64_le()?,
                    unnamed_28: cur.u32_le()?,
                }))
            }
            opcode::CHARACTER_LIST_DATA => Ok(Self::CharacterListData(CharacterListData {
                trans: cur.u32_le()?,
                character_guid: read_guid(cur)?,
                error: cur.u32_le()?,
                name: read_wstr(cur, NAME_BOUND)?,
                summary: read_array(cur, SUMMARY_RESERVE)?,
            })),
            opcode::LOCATION_ERROR => Ok(Self::LocationError(LocationError {
                trans: cur.u32_le()?,
                territory: cur.u32_le()?,
                address: read_net_address(cur)?,
                error: cur.u32_le()?,
            })),
            opcode::REDIRECT_CLIENT_RESPONSE => {
                Ok(Self::RedirectClientResponse(RedirectClientResponse {
                    trans: cur.u32_le()?,
                    map_token: cur.u32_le()?,
                    map_id: cur.u32_le()?,
                    address: read_net_address(cur)?,
                    player_token: cur.u32_le()?,
                }))
            }
            opcode::FRIEND_LIST_DATA => Ok(Self::FriendListData(FriendListData {
                trans: cur.u32_le()?,
                player_state: cur.u32_le()?,
                guid: read_guid(cur)?,
                name: read_units(cur, NAME_BOUND)?,
            })),
            opcode::FRIEND_NOTIFY => Ok(Self::FriendNotify(FriendNotify {
                player_status: cur.u32_le()?,
                guid: read_guid(cur)?,
                friend_name: read_units(cur, NAME_BOUND)?,
                character_name: read_units(cur, NAME_BOUND)?,
            })),
            opcode::PLAYER_WHISPER => Ok(Self::PlayerWhisper(PlayerWhisper {
                unnamed_04: cur.u32_le()?,
                name: read_units(cur, NAME_BOUND)?,
                text: read_units(cur, TEXT_BOUND)?,
            })),
            opcode::SEND_TEXT => Ok(Self::SendText(SendText {
                error: cur.u32_le()?,
                unnamed_08: cur.u32_le()?,
                text_a: read_units(cur, TEXT_BOUND)?,
                text_b: read_units(cur, TEXT_BOUND)?,
            })),
            opcode::ACCOUNT_TIMED_KEY_DATA => Ok(Self::AccountTimedKeyData(AccountTimedKeyData {
                unnamed_04: cur.u32_le()?,
                unnamed_08: cur.u32_le()?,
                keys: read_array(cur, TIMED_KEY_RESERVE)?,
            })),
            opcode::MESSAGE_LIST_DATA => Ok(Self::MessageListData(parse_mail(cur)?)),
            opcode::MESSAGE_RECEIVE => Ok(Self::MessageReceive(parse_mail(cur)?)),
            opcode::ACCOUNT_INFO => Ok(Self::AccountInfo(AccountInfo {
                trans: cur.u32_le()?,
                territory: cur.u32_le()?,
                unnamed_0c: cur.u32_le()?,
                unnamed_10: cur.u64_le()?,
                unnamed_18: cur.u64_le()?,
                account_guid: read_guid(cur)?,
                character_guid: read_guid(cur)?,
                billing: cur.u32_le()?,
                features: read_array(cur, FEATURES_RESERVE)?,
                unnamed_110: read_u8_slot(cur)?,
                unnamed_114: cur.u32_le()?,
            })),
            opcode::MESSAGE_GET_ACK => Ok(Self::MessageGetAck(MessageGetAck {
                error: cur.u32_le()?,
            })),
            opcode::ACCOUNT_EMAIL_STATUS => Ok(Self::AccountEMailStatus(AccountEMailStatus {
                trans: cur.u32_le()?,
                status: cur.u32_le()?,
            })),
            opcode::ACCESS_KEY_TYPE => Ok(Self::AccessKeyType(AccessKeyType {
                trans: cur.u32_le()?,
                unnamed_08: cur.u64_le()?,
                unnamed_10: cur.u64_le()?,
                unnamed_18: cur.u32_le()?,
                territory: cur.u32_le()?,
                unnamed_20: cur.u32_le()?,
            })),
            opcode::ACCOUNT_AUTH_DATA => Ok(Self::AccountAuthData(AccountAuthData {
                trans: cur.u32_le()?,
                data: read_array(cur, AUTH_DATA_RESERVE)?,
            })),
            opcode::MOTD_TEXT_RESPONSE => Ok(Self::MotdTextResponse(MotdTextResponse {
                chunk: read_array(cur, BLOB_4K_RESERVE)?,
            })),
            opcode::ACCOUNT_RIGHTS_UPDATED => {
                Ok(Self::AccountRightsUpdated(AccountRightsUpdated {
                    unnamed_04: cur.u32_le()?,
                    unnamed_08: cur.u64_le()?,
                    unnamed_10: cur.u64_le()?,
                    features: read_array(cur, FEATURES_RESERVE)?,
                }))
            }
            opcode::REPORT_INSTANCE_COUNT2 => {
                Ok(Self::ReportInstanceCount2(parse_instance_counts(cur)?))
            }
            opcode::BLOCK_INFO_ERROR => Ok(Self::BlockInfoError(BlockInfoError {
                unnamed_04: cur.u32_le()?,
                unnamed_08: cur.u32_le()?,
                gm_reason: cur.u32_le()?,
                error: cur.u32_le()?,
            })),
            opcode::SHOP_STATUS_RESPONSE => Ok(Self::ShopStatusResponse(ShopStatusResponse {
                trans: cur.u32_le()?,
                unnamed_08: cur.u32_le()?,
            })),
            opcode::SHOP_CATALOG_GEN_RESPONSE => {
                Ok(Self::ShopCatalogGenResponse(ShopCatalogGenResponse {
                    trans: cur.u32_le()?,
                    unnamed_08: cur.u32_le()?,
                    unnamed_0c: cur.u32_le()?,
                }))
            }
            opcode::FRIEND_LOCATION_UPDATED => {
                Ok(Self::FriendLocationUpdated(parse_location(cur)?))
            }
            opcode::GUILD_LOCATION_UPDATED => Ok(Self::GuildLocationUpdated(parse_location(cur)?)),
            opcode::SHOP_CATALOG_ITEM_RESPONSE => {
                Ok(Self::ShopCatalogItemResponse(ShopCatalogItemResponse {
                    trans: cur.u32_le()?,
                    unnamed_08: cur.u32_le()?,
                    guid: read_guid(cur)?,
                }))
            }
            opcode::SHOP_PROMOTION_BITS => Ok(Self::ShopPromotionBits(ShopPromotionBits {
                trans: cur.u32_le()?,
                bits: cur.u32_le()?,
            })),
            opcode::SHOP_VALIDATE_RECEIPT_RESPONSE => Ok(Self::ShopValidateReceiptResponse(
                ShopValidateReceiptResponse {
                    trans: cur.u32_le()?,
                    data: read_array(cur, BLOB_4K_RESERVE)?,
                },
            )),
            other => Err(AtoCError::UnregisteredOpcode { opcode: other }),
        }
    }

    /// The opcode this message was decoded from.
    #[must_use]
    pub const fn opcode(&self) -> u16 {
        match self {
            Self::PingResponse(_) => opcode::PING_RESPONSE,
            Self::RegisterResponse(_) => opcode::REGISTER_RESPONSE,
            Self::BetaInviteCount(_) => opcode::BETA_INVITE_COUNT,
            Self::ErrorResponse(_) => opcode::ERROR_RESPONSE,
            Self::StringResponse(_) => opcode::STRING_RESPONSE,
            Self::AccountAddCdKeyResult(_) => opcode::ACCOUNT_ADD_CD_KEY_RESULT,
            Self::CharacterListData(_) => opcode::CHARACTER_LIST_DATA,
            Self::LocationError(_) => opcode::LOCATION_ERROR,
            Self::RedirectClientResponse(_) => opcode::REDIRECT_CLIENT_RESPONSE,
            Self::FriendListData(_) => opcode::FRIEND_LIST_DATA,
            Self::FriendNotify(_) => opcode::FRIEND_NOTIFY,
            Self::PlayerWhisper(_) => opcode::PLAYER_WHISPER,
            Self::SendText(_) => opcode::SEND_TEXT,
            Self::AccountTimedKeyData(_) => opcode::ACCOUNT_TIMED_KEY_DATA,
            Self::MessageListData(_) => opcode::MESSAGE_LIST_DATA,
            Self::AccountInfo(_) => opcode::ACCOUNT_INFO,
            Self::MessageReceive(_) => opcode::MESSAGE_RECEIVE,
            Self::MessageGetAck(_) => opcode::MESSAGE_GET_ACK,
            Self::AccountEMailStatus(_) => opcode::ACCOUNT_EMAIL_STATUS,
            Self::AccessKeyType(_) => opcode::ACCESS_KEY_TYPE,
            Self::AccountAuthData(_) => opcode::ACCOUNT_AUTH_DATA,
            Self::MotdTextResponse(_) => opcode::MOTD_TEXT_RESPONSE,
            Self::AccountRightsUpdated(_) => opcode::ACCOUNT_RIGHTS_UPDATED,
            Self::ReportInstanceCount2(_) => opcode::REPORT_INSTANCE_COUNT2,
            Self::BlockInfoError(_) => opcode::BLOCK_INFO_ERROR,
            Self::ShopStatusResponse(_) => opcode::SHOP_STATUS_RESPONSE,
            Self::ShopCatalogGenResponse(_) => opcode::SHOP_CATALOG_GEN_RESPONSE,
            Self::FriendLocationUpdated(_) => opcode::FRIEND_LOCATION_UPDATED,
            Self::GuildLocationUpdated(_) => opcode::GUILD_LOCATION_UPDATED,
            Self::ShopCatalogItemResponse(_) => opcode::SHOP_CATALOG_ITEM_RESPONSE,
            Self::ShopPromotionBits(_) => opcode::SHOP_PROMOTION_BITS,
            Self::ShopValidateReceiptResponse(_) => opcode::SHOP_VALIDATE_RECEIPT_RESPONSE,
        }
    }

    /// The transaction id, for the eighteen messages the client gives a `u32 trans`
    /// in; `None` for the fourteen that carry none.
    ///
    /// The id pairs a reply with its pending request. A message with no
    /// `trans` is unsolicited from the transaction layer's point of view even
    /// when it follows a request — `AtoC 1` after the key exchange, the `AtoC
    /// 11` feed — and is never matched to one here.
    #[must_use]
    pub const fn trans(&self) -> Option<u32> {
        match self {
            Self::BetaInviteCount(m) => Some(m.trans),
            Self::ErrorResponse(m) => Some(m.trans),
            Self::StringResponse(m) => Some(m.trans),
            Self::AccountAddCdKeyResult(m) => Some(m.trans),
            Self::CharacterListData(m) => Some(m.trans),
            Self::LocationError(m) => Some(m.trans),
            Self::RedirectClientResponse(m) => Some(m.trans),
            Self::FriendListData(m) => Some(m.trans),
            Self::AccountInfo(m) => Some(m.trans),
            Self::AccountEMailStatus(m) => Some(m.trans),
            Self::AccessKeyType(m) => Some(m.trans),
            Self::AccountAuthData(m) => Some(m.trans),
            Self::ReportInstanceCount2(m) => Some(m.trans),
            Self::ShopStatusResponse(m) => Some(m.trans),
            Self::ShopCatalogGenResponse(m) => Some(m.trans),
            Self::ShopCatalogItemResponse(m) => Some(m.trans),
            Self::ShopPromotionBits(m) => Some(m.trans),
            Self::ShopValidateReceiptResponse(m) => Some(m.trans),
            Self::PingResponse(_)
            | Self::RegisterResponse(_)
            | Self::FriendNotify(_)
            | Self::PlayerWhisper(_)
            | Self::SendText(_)
            | Self::AccountTimedKeyData(_)
            | Self::MessageListData(_)
            | Self::MessageReceive(_)
            | Self::MessageGetAck(_)
            | Self::MotdTextResponse(_)
            | Self::AccountRightsUpdated(_)
            | Self::BlockInfoError(_)
            | Self::FriendLocationUpdated(_)
            | Self::GuildLocationUpdated(_) => None,
        }
    }
}

/// The shared body of opcodes 16 and 18.
fn parse_mail(cur: &mut Cursor<'_>) -> Result<MailData, AtoCError> {
    Ok(MailData {
        mail_type: cur.u32_le()?,
        unnamed_08: cur.u32_le()?,
        guid: read_guid(cur)?,
        name_a: read_units(cur, NAME_BOUND)?,
        name_b: read_units(cur, NAME_BOUND)?,
        text: read_units(cur, TEXT_BOUND)?,
    })
}

/// The shared body of opcodes 32 and 33.
fn parse_location(cur: &mut Cursor<'_>) -> Result<LocationUpdated, AtoCError> {
    Ok(LocationUpdated {
        map_id: cur.u32_le()?,
        district: read_u16_slot(cur)?,
        territory: read_u8_slot(cur)?,
        language: read_u8_slot(cur)?,
        name: read_units(cur, NAME_BOUND)?,
    })
}

/// Opcode 26's body, including the walk of its repeat group.
///
/// The `Vec` is the channel's only allocation from an input-derived count,
/// and it is sized only after the count clears **both** guards: the
/// descriptor's own `count <= 11`, and
/// [`Cursor::bounded_count`](eden_core::Cursor::bounded_count) against what
/// the buffer actually holds at two wire bytes per entry.
fn parse_instance_counts(cur: &mut Cursor<'_>) -> Result<ReportInstanceCount2, AtoCError> {
    let trans = cur.u32_le()?;
    let declared = read_repeat_count(cur, OUTPOST_MAX)?;
    let count = cur.bounded_count(declared, 2)?;
    let mut outposts = Vec::with_capacity(count);
    for _ in 0..count {
        outposts.push(OutpostInfo {
            index: read_u8_slot(cur)?,
            count: read_u8_slot(cur)?,
        });
    }
    Ok(ReportInstanceCount2 { trans, outposts })
}

#[cfg(test)]
mod tests;
