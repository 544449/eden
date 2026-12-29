//! `CtoA` (`AUTH_CMSG`) encode — the fifteen messages the documented login,
//! heartbeat, instance-transition and character-delete routes send.
//!
//! For the wire encoding see [`crate::msg::wire`].
//!
//! # Which fifteen, and why not all 46
//!
//! The decoder has to cover **all 32** inbound opcodes because an inbound
//! message it cannot decode is one it cannot skip (see [`crate::msg::atoc`]). The
//! encoder has no such constraint: Eden sends only what Eden chooses to send,
//! so an unimplemented send opcode costs nothing and an implemented one that
//! nobody calls is speculative structure.
//!
//! So the set is exactly what the documented route needs:
//!
//! | Source | Opcodes |
//! |---|---|
//! | The login route | 8, 9, 10, 13, 14, 37, 41, 53, 56 |
//! | Required for transport B | 0 (the ~120 s heartbeat), 1 and 2 (the first real messages), 35 (the MOTD CRC) |
//! | The character-select screen's Delete | 7 |
//! | The conditional third message after keying | 22 |
//! | The account preference upload (in-range values only) | 32, 33 |
//! | The friends window's add / remove / move / rename (user actions only) | 12, 26, 27 |
//!
//! # ⚠ A leading `int32` is not always a transaction id
//!
//! The leading `int32` is not a transaction id on several messages (opcode 22's is the language):
//!
//! | Opcode | The leading `int32` is | Note |
//! |---:|---|---|
//! | 0 | the clock `\| 1`, a **timestamp** | |
//! | 1 | *absent* — the message has no `int32` at all | |
//! | 2 | the build id, a **build number** | |
//! | 14 | the player status, a **status** | values 0 and 1 |
//! | 35 | the cached MOTD's **CRC32** | |
//!
//! So **a leading `int32` is named `trans` only where it is known to be one** —
//! opcodes 7, 9, 10, 41, 53 and 56 — and `unnamed_04` everywhere else, opcode
//! 13's included.
//!
//! # The conditional send: opcode 22 `SetLanguage`
//!
//! The client also sends **opcode 22** `{u32 op, u32 value}` when the cached language is non-zero.
//! The value is the language the user set, re-sent on every reconnect. So it is
//! [`CtoA::SetLanguage`] here, and the auth engine (`eden-client`'s `Session`)
//! is to send it exactly when the cached language is non-zero, in the same write as opcodes 1 and 2
//! — **a client that never sends it is distinguishable from one that does**, which is why it is
//! encoded.
//!
//! # Names
//!
//! Opcodes 0, 1, 2, 8 and 35 are **unnamed by the client**. [`CtoA::Ping`] and [`CtoA::MotdCrc`]
//!   take their name from what the client does; the other three keep `Unnamed` in the variant name.
//!
//! # The three binary-parsing questions do not apply, and one half does
//!
//! Nothing here parses. What does carry over is the bound: every string and
//! array is checked against its descriptor's `param` **before** any byte is
//! appended, so an over-long value is [`CtoAError`] rather than a message the
//! server will tear the link down over. The client refuses in the same two
//! places.

use core::fmt;

use crate::msg::error::CtoAError;
use crate::msg::types::{ComputerName, GameToken, Guid, MachineId, UserId, UserName};
use crate::msg::wire::{write_array, write_guid, write_opcode, write_u32, write_wstr};

/// The opcode of every `AUTH_CMSG` this module encodes.
///
/// The client's full send set is 46 entries; these include the fifteen the
/// documented routes need, plus chat's `CtoA 17` (offline only).
pub mod opcode {
    /// The heartbeat.
    pub const PING: u16 = 0;
    /// Unnamed by the client. The Windows user and computer names.
    pub const UNNAMED_1: u16 = 1;
    /// Unnamed by the client. The build id and the persisted install fingerprint.
    pub const UNNAMED_2: u16 = 2;
    /// Deletes a character.
    pub const CHARACTER_DELETE: u16 = 7;
    /// Unnamed by the client. Same shape as `CharacterDelete` and `CharacterSelect`.
    pub const UNNAMED_8: u16 = 8;
    /// Sets a character's data.
    pub const CHARACTER_SET_DATA: u16 = 9;
    /// Selects the character to play.
    pub const CHARACTER_SELECT: u16 = 10;
    /// The instance-count query: a district list's counts.
    pub const QUERY_INSTANCE_COUNT: u16 = 11;
    /// Removes a friend (state 0) or moves one between the server lists.
    pub const FRIEND_UPDATE: u16 = 12;
    /// Adds a friend.
    pub const FRIEND_ADD: u16 = 26;
    /// Sets a friend's name.
    pub const FRIEND_SET_NAME: u16 = 27;
    /// The chat text the game server could not deliver, re-sent here.
    pub const SEND_TEXT: u16 = 17;
    /// `Disconnect`.
    pub const DISCONNECT: u16 = 13;
    /// `SetPlayerStatus`.
    pub const SET_PLAYER_STATUS: u16 = 14;
    /// Sets the language.
    pub const SET_LANGUAGE: u16 = 22;
    /// One chunk of the account preference blob.
    pub const ACCOUNT_SET_AUTH_DATA_CHUNK: u16 = 32;
    /// The preference-blob upload's first send: the blob's total.
    pub const ACCOUNT_SET_AUTH_DATA_BEGIN: u16 = 33;
    /// The MOTD cache CRC.
    pub const MOTD_CRC: u16 = 35;
    /// Renames a character (`{0x2a, trans, old, new}`).
    pub const CHARACTER_RENAME: u16 = 42;
    /// Renames a character, paid (`0x37`).
    pub const CHARACTER_PAID_RENAME: u16 = 55;
    /// The account's EULA version, `{int8}`.
    pub const ACCOUNT_SET_EULA_VERSION: u16 = 38;
    /// Sends the account's validation mail again (`{0x17, trans}`), `{int32}`.
    pub const ACCOUNT_RESEND_EMAIL: u16 = 23;
    /// Asks for a guild hall.
    pub const REQUEST_GUILD_HALL: u16 = 37;
    /// Asks for a game instance.
    pub const REQUEST_GAME_INSTANCE: u16 = 41;
    /// `ShopGetPromotionBits`.
    pub const SHOP_GET_PROMOTION_BITS: u16 = 53;
    /// The portal login.
    pub const ACCOUNT_LOGIN_PORTAL: u16 = 56;
    /// Creates an account from an access key.
    pub const ACCOUNT_CREATE_BY_KEY: u16 = 3;
    /// Asks an access key's type.
    pub const ACCESS_KEY_GET_TYPE: u16 = 28;
    /// Adds a CD key to the account.
    pub const ACCOUNT_ADD_CD_KEY: u16 = 30;
}

/// `param` of the `wstr[20]` character-name fields.
const NAME_BOUND: usize = 20;
/// `param` of the `wstr[32]` fields: `CtoA 1`'s two environment names and
/// `CtoA 56`'s fifth field. At most 31 UTF-16 units, since `units < param`.
const CLIENT_KIND_BOUND: usize = 32;
/// `param` of `CtoA 9`'s character-summary array.
const SUMMARY_RESERVE: usize = 64;
/// `param` of `CtoA 17`'s one field, `wstr[256]`.
const SEND_TEXT_BOUND: usize = 256;
/// `param` of the access-key `wstr[26]` fields (`CtoA 3`, 28, 30).
const ACCESS_KEY_BOUND: usize = 26;
/// `param` of `CtoA 3`'s account-name field, `wstr[64]`.
const ACCOUNT_NAME_BOUND: usize = 64;

/// `param` of `CtoA 32`'s array, `arr(512)`: the preference-blob upload's
/// chunk cap.
pub const AUTH_DATA_CHUNK: usize = 0x200;

/// `CtoA 32` — one chunk of the account preference blob, `{int32 trans,
/// arr(512)}`. Sent after [`CtoA::AccountSetAuthDataBegin`] in the same
/// write, as many as the blob needs. The blob is account data: `Debug` prints
/// its length.
pub struct AccountSetAuthDataChunk<'a> {
    /// The upload's transaction id, the `Begin`'s.
    pub trans: u32,
    /// At most [`AUTH_DATA_CHUNK`] bytes.
    pub chunk: &'a [u8],
}

impl fmt::Debug for AccountSetAuthDataChunk<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountSetAuthDataChunk")
            .field("trans", &self.trans)
            .field("len", &self.chunk.len())
            .finish()
    }
}

/// `CtoA 17` — the text send, `{wstr[256] text}` with no
/// transaction id: when `StoC 262` names a slot of the
/// client's 16-entry sent ring, the client re-sends that text verbatim here.
/// Nothing in Eden sends it on a live link.
pub struct SendText<'a> {
    /// The chat line as `CtoS 100` carried it, designator included.
    /// Private correspondence: `Debug` prints neither it nor its length.
    pub text: &'a str,
}

impl fmt::Debug for SendText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SendText { .. }")
    }
}

/// `CtoA 12 FriendUpdate` — `{int32 trans, int32 player state, blob(16)
/// Guid}`. The client sends it to remove a friend or move one between lists.
/// The `Guid` is a third party's: its `Debug` is redacted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FriendUpdate {
    /// Transaction id.
    pub trans: u32,
    /// player state: 0 removes, 1 friend, 2 ignore.
    pub state: u32,
    /// The friend's account `Guid`.
    pub guid: Guid,
}

/// `CtoA 26 FriendAdd` — `{int32 trans, int32 player state, wstr[20]
/// characterName, wstr[20] friendName}`. Both names are third parties': `Debug`
/// prints their lengths.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FriendAdd<'a> {
    /// Transaction id.
    pub trans: u32,
    /// player state.
    pub state: u32,
    /// The character name typed, `wstr[20]`.
    pub character_name: &'a str,
    /// The friend name, `wstr[20]` (the window sends the typed name twice).
    pub friend_name: &'a str,
}

/// `CtoA 27 FriendSetName` — `{int32 trans, blob(16) Guid, wstr[20] name}`
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FriendSetName<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The friend's account `Guid`.
    pub guid: Guid,
    /// The new friend name, `wstr[20]`.
    pub name: &'a str,
}

impl fmt::Debug for FriendAdd<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FriendAdd")
            .field("trans", &self.trans)
            .field("state", &self.state)
            .field("character_name", &NameLen(self.character_name))
            .field("friend_name", &NameLen(self.friend_name))
            .finish()
    }
}

impl fmt::Debug for FriendSetName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FriendSetName")
            .field("trans", &self.trans)
            .field("guid", &self.guid)
            .field("name", &NameLen(self.name))
            .finish()
    }
}

/// An access key (a CD key), typed by the user.
/// Account data: `Debug` prints its length only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AccessKey<'a>(pub &'a str);

impl fmt::Debug for AccessKey<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[access key, {} units]", self.0.encode_utf16().count())
    }
}

/// `CtoA 28 AccessKeyGetType` — `{int32 trans, wstr[26] key}`. Answered by
/// `AtoC 21 AccessKeyType`, or `AtoC 3` with network error code 102 for a
/// malformed key. Eden does not send it on a live link.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AccessKeyGetType<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The key as typed.
    pub key: AccessKey<'a>,
}

/// `CtoA 30 AccountAddCdKey` — `{int32 trans, int32, wstr[26] key}`. Answered
/// by `AtoC 6 AccountAddCdKeyResult`. **Offline only.**
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AccountAddCdKey<'a> {
    /// Transaction id.
    pub trans: u32,
    /// Meaning not known.
    pub unnamed_08: u32,
    /// The key as typed.
    pub key: AccessKey<'a>,
}

/// `CtoA 3 AccountCreateByKey` — `{int32 trans, wstr[64] name, blob(20)
/// SHA-1 digest, wstr[26] key}` (the digest goes raw). Answered by `AtoC 20`,
/// `17`, then `3` on the same transaction. The digest is credential-equivalent:
/// `Debug` prints neither it nor the name. **Offline only.**
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AccountCreateByKey<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The new account's name (an e-mail address), `wstr[64]`.
    pub name: &'a str,
    /// The client's password hash for the new password.
    pub digest: &'a [u8; 20],
    /// The key as typed.
    pub key: AccessKey<'a>,
}

impl fmt::Debug for AccountCreateByKey<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountCreateByKey")
            .field("trans", &self.trans)
            .field("name", &NameLen(self.name))
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// The compile-time literal `CtoA 56` sends as its fifth field.
///
/// The portal → link handoff: the message is
/// `{u32 trans, Guid userId, Guid gameToken, wchar charName[20],
/// wchar "Portal"[32]}` and *field 5 is a compile-time literal*. It is not a
/// parameter of [`AccountLoginPortal`] for that reason — a caller that could
/// vary it would be inventing a protocol degree of freedom the client does
/// not have.
pub const PORTAL_CLIENT_KIND: &str = "Portal";

/// `CtoA 56 AccountLoginPortal` — the portal → link handoff.
///
/// **Carries derived tokens and no credential material.** The send opcodes carrying a `blob(20)`
/// SHA-1 digest are **3, 5 and 25**, none of which appears on this route.
pub struct AccountLoginPortal<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The portal-issued account identifier.
    pub user_id: &'a UserId,
    /// The portal-issued bearer token.
    pub game_token: &'a GameToken,
    /// The character to log in as, `wstr[20]`. May be empty.
    pub character_name: &'a str,
}

/// `CtoA 41 RequestGameInstance` — asks for a game instance. Answered by
/// `AtoC 9`.
///
/// The fifth word is an **`ETerritory`** (Headquarter calls it `district`) and
/// the sixth a **`language id`**.
///
/// The requesting character's `lastOutpost` in its `AtoC 7` summary, this message's `map_id`
/// and `AtoC 9`'s are the same number. `map_type` and `region` are Headquarter's names,
/// uncorroborated.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RequestGameInstance {
    /// Transaction id.
    pub trans: u32,
    /// `map_type`. Headquarter's name, uncorroborated.
    pub map_type: u32,
    /// `map_id`. The map.
    pub map_id: u32,
    /// `region`. Headquarter's name, uncorroborated.
    pub region: u32,
    /// `ETerritory`. A plain integer, as every enum-valued field in this layer
    /// is (`atoc`'s module docs).
    pub territory: u32,
    /// `language id`.
    pub language: u32,
}

/// `CtoA 37 RequestGuildHall` — asks for a guild hall. Answered by the same
/// `AtoC 9`.
///
/// The client sends 37 instead of 41 for game type 2, so the first five words
/// are [`RequestGameInstance`]'s. It sends `{trans, 2, 0, 0, current
/// territory, the guild's Guid}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RequestGuildHall {
    /// Transaction id.
    pub trans: u32,
    /// The game type: 2 for a guild hall.
    pub map_type: u32,
    /// `EMission`: 0.
    pub map_id: u32,
    /// The district: 0.
    pub region: u32,
    /// `ETerritory`: the current one.
    pub territory: u32,
    /// The trailing `blob(16)`: the guild's `Guid`.
    pub guid: Guid,
}

/// `CtoA 9 CharacterSetData` — `{int32 trans, wstr[20] name, arr(64)}`.
///
/// The array is the character summary, as `AtoC 7` carries it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CharacterSetData<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The character name, `wstr[20]`.
    pub name: &'a str,
    /// The summary, `arr(64)`. Undecoded here, exactly as `AtoC 7`'s is.
    pub summary: &'a [u8],
}

/// `CtoA 10 CharacterSelect` — `{int32 trans, wstr[20] name}`.
///
/// The selection message, answered by `AtoC 20`, `AtoC 17` and `AtoC 3` and by
/// **no second character list**. The protocol identifies characters by *name*,
/// never by the `Guid` that `AtoC 7` also carries.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CharacterSelect<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The character to select, `wstr[20]`.
    pub name: &'a str,
}

/// `CtoA 7 CharacterDelete` — `{int32 trans, wstr[20] name}`.
///
/// Answered by one `AtoC 3` on the same transaction id and by no `AtoC 7`. Like
/// [`CharacterSelect`], the character is named, never its `Guid`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CharacterDelete<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The character to delete, `wstr[20]`.
    pub name: &'a str,
}

/// `CtoA 42 CharacterRename` / `CtoA 55 CharacterPaidRename` — `{int32
/// trans, wstr[20] old, wstr[20] new}`. Answered on the transaction by `AtoC
/// 3`. Names, never logged (`Debug` prints their lengths).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CharacterRename<'a> {
    /// Transaction id.
    pub trans: u32,
    /// The character's name now, `wstr[20]`.
    pub old_name: &'a str,
    /// The name asked for, `wstr[20]`.
    pub new_name: &'a str,
}

/// `CtoA 8` — `{int32, wstr[20]}`, unnamed by the client.
///
/// The message's purpose is unknown; the field names are this module's
/// convention.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Unnamed8<'a> {
    /// Leading `int32`. **Not assumed to be a transaction id.** See this
    /// module's "A leading `int32` is not always a transaction id".
    pub unnamed_04: u32,
    /// The `wstr[20]`. A name by its `param`; nothing names it.
    pub name: &'a str,
}

/// `CtoA 1` — `{wstr[32] userName, wstr[32] computerName}`, unnamed by the client.
///
/// One of the two *"first real messages"* of the connection. From
/// `GetUserNameA` and `GetComputerNameA`, each converted ANSI → UTF-16 and
/// capped at 32 wide characters.
///
/// Both fields are redacted. Neither is secret and nothing is derived from
/// either — see [`UserName`] and [`ComputerName`] for why that is the reason
/// to protect them rather than a reason not to.
#[derive(Debug)]
pub struct Unnamed1<'a> {
    /// `GetUserNameA`, `wstr[32]`.
    pub user_name: &'a UserName,
    /// `GetComputerNameA`, `wstr[32]`.
    pub computer_name: &'a ComputerName,
}

/// `CtoA 2` — `{int32 buildId, blob(16) machineId}`, unnamed by the client.
///
/// The other of the two *"first real messages"*.
///
/// ⚠ **The leading `int32` is the build id, not a transaction id** — see this
/// module's "A leading `int32` is not always a transaction id". And the
/// `blob(16)` is **not a system GUID and not a computer hash**, which are the
/// two labels in circulation: it is written to a 24-byte file and reused across
/// runs, regenerated only when a stored hash of the computer name no longer
/// matches. See [`MachineId`].
#[derive(Debug)]
pub struct Unnamed2<'a> {
    /// The build id. The same number the 16-byte pre-protocol header carries,
    /// sent again inside the protocol.
    pub build_id: u32,
    /// The persisted install fingerprint, `blob(16)`.
    pub machine_id: &'a MachineId,
}

/// One outbound `AUTH_CMSG`.
///
/// Borrows its strings and arrays: an encoder that owned them would copy
/// every name twice for nothing.
#[derive(Debug)]
#[non_exhaustive]
pub enum CtoA<'a> {
    /// Opcode 0 — the auth heartbeat, `{u32 timestamp}`.
    ///
    /// ⚠ **Not a bare opcode.** Headquarter's "bare header" is a
    /// simplification; the message carries a `u32` payload. The client's value
    /// is the millisecond clock `| 1` and the interval is ~120 s, from the first
    /// `AtoC 1`. The clock belongs to the driver — this module encodes whatever
    /// timestamp it is handed, so a test can be deterministic.
    ///
    /// There is **no client-side silence deadline**, so a persistent link
    /// must send this to stay alive; the server-side deadline is unknown.
    Ping {
        /// The client's millisecond clock `| 1`.
        timestamp: u32,
    },
    /// Opcode 1.
    Unnamed1(Unnamed1<'a>),
    /// Opcode 2.
    Unnamed2(Unnamed2<'a>),
    /// Opcode 7.
    CharacterDelete(CharacterDelete<'a>),
    /// Opcode 42 — a free (forced) rename ([`CharacterRename`]).
    CharacterRename(CharacterRename<'a>),
    /// Opcode 55 — a paid rename ([`CharacterRename`]'s fields).
    CharacterPaidRename(CharacterRename<'a>),
    /// Opcode 8.
    Unnamed8(Unnamed8<'a>),
    /// Opcode 9.
    CharacterSetData(CharacterSetData<'a>),
    /// Opcode 10.
    CharacterSelect(CharacterSelect<'a>),
    /// Opcode 13 — `Disconnect`, the link's explicit teardown.
    ///
    /// The presence of an explicit teardown is part of why the link reads as
    /// a persistent account session rather than a login phase.
    Disconnect {
        /// The single `int32`. The client names no field; the table's convention
        /// would make it a transaction id, and that convention is not
        /// reliable — see [`Self::SetPlayerStatus`].
        unnamed_04: u32,
    },
    /// Opcode 14 — `SetPlayerStatus`.
    ///
    /// ⚠ **The single `int32` is the status, not a transaction id.**
    ///
    /// Assumed: `1 = online`, `0 = offline`: the client sends `1` immediately
    /// after login and `0` before logout.
    SetPlayerStatus {
        /// player status.
        status: u32,
    },
    /// Opcode 22 — `SetLanguage`, `{int32}`.
    ///
    /// Sent right after opcode 2 once the link is encrypted, and only when the
    /// cached language is non-zero; see this module's docs.
    SetLanguage {
        /// The cached `language id`.
        language: u32,
    },
    /// Opcode 23 — the account resend-email: the validation mail
    /// again, `{int32 trans}`; answered by `AtoC 3` on the transaction.
    AccountResendEmail {
        /// Transaction id.
        trans: u32,
    },
    /// Opcode 38 — the accepted EULA version, `{int8}`: one byte on the
    /// wire.
    AccountSetEulaVersion {
        /// The EULA version.
        version: u8,
    },
    /// Opcode 35 — the MOTD cache CRC.
    ///
    /// Sent on `AtoC 1 RegisterResponse`, with the CRC32 of the cached MOTD
    /// (file id 10). The server replies with `AtoC 23` chunks only if the
    /// cache is stale, so
    /// sending a wrong CRC here means downloading a file you already have —
    /// or, worse, not downloading one you need.
    MotdCrc {
        /// CRC32 of the cached MOTD file.
        crc32: u32,
    },
    /// Opcode 37.
    RequestGuildHall(RequestGuildHall),
    /// Opcode 41.
    RequestGameInstance(RequestGameInstance),
    /// Opcode 53 — `ShopGetPromotionBits`. Answered by `AtoC 38`, then
    /// `AtoC 3` on the same transaction id.
    ShopGetPromotionBits {
        /// Transaction id.
        trans: u32,
    },
    /// Opcode 56.
    AccountLoginPortal(AccountLoginPortal<'a>),
    /// Opcode 17 — [`SendText`], offline only.
    SendText(SendText<'a>),
    /// Opcode 33 — the account preference upload's header, `{int32 trans,
    /// int32 total}`. The names `Begin`/`Chunk` are
    /// Eden's suffixes on one client name.
    AccountSetAuthDataBegin {
        /// The upload's transaction id; `AtoC 3` closes it.
        trans: u32,
        /// The blob's length in bytes, at most `0x800`.
        total: u32,
    },
    /// Opcode 32 — [`AccountSetAuthDataChunk`].
    AccountSetAuthDataChunk(AccountSetAuthDataChunk<'a>),
    /// Opcode 11 — `QueryInstanceCount`, `{u32 trans, u32 gameType, u32
    /// territory, u32 mission}`. Answered by `AtoC 26 ReportInstanceCount2`.
    /// Sent when a district list opens.
    QueryInstanceCount {
        /// Transaction id.
        trans: u32,
        /// The zone's game type (of `mission`).
        game_type: u32,
        /// `ETerritory`, as a `u32` (−2 is `0xfffffffe`).
        territory: u32,
        /// `EMission`.
        mission: u32,
    },
    /// Opcode 12 — [`FriendUpdate`].
    FriendUpdate(FriendUpdate),
    /// Opcode 26 — [`FriendAdd`].
    FriendAdd(FriendAdd<'a>),
    /// Opcode 27 — [`FriendSetName`].
    FriendSetName(FriendSetName<'a>),
    /// Opcode 3 — [`AccountCreateByKey`], offline only.
    AccountCreateByKey(AccountCreateByKey<'a>),
    /// Opcode 28 — [`AccessKeyGetType`], offline only.
    AccessKeyGetType(AccessKeyGetType<'a>),
    /// Opcode 30 — [`AccountAddCdKey`], offline only.
    AccountAddCdKey(AccountAddCdKey<'a>),
}

/// A character name in a `Debug` rendering: its length in UTF-16 units,
/// never its text. The canonical redaction table's character-name
/// rule reaches the send side here: `CtoA`'s `Debug` is derived, so one
/// `{:?}` of a message would otherwise print the name the message carries.
struct NameLen<'a>(&'a str);

impl fmt::Debug for NameLen<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[name, {} units]", self.0.encode_utf16().count())
    }
}

impl fmt::Debug for AccountLoginPortal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountLoginPortal")
            .field("trans", &self.trans)
            .field("user_id", &self.user_id)
            .field("game_token", &self.game_token)
            .field("character_name", &NameLen(self.character_name))
            .finish()
    }
}

impl fmt::Debug for CharacterSetData<'_> {
    /// The summary is a length too: it carries uninitialised client heap in
    /// its padding.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CharacterSetData")
            .field("trans", &self.trans)
            .field("name", &NameLen(self.name))
            .field("summary_len", &self.summary.len())
            .finish()
    }
}

impl fmt::Debug for CharacterSelect<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CharacterSelect")
            .field("trans", &self.trans)
            .field("name", &NameLen(self.name))
            .finish()
    }
}

impl fmt::Debug for CharacterRename<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CharacterRename")
            .field("trans", &self.trans)
            .field("old_name", &NameLen(self.old_name))
            .field("new_name", &NameLen(self.new_name))
            .finish()
    }
}

impl fmt::Debug for CharacterDelete<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CharacterDelete")
            .field("trans", &self.trans)
            .field("name", &NameLen(self.name))
            .finish()
    }
}

impl fmt::Debug for Unnamed8<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Unnamed8")
            .field("unnamed_04", &self.unnamed_04)
            .field("name", &NameLen(self.name))
            .finish()
    }
}

impl CtoA<'_> {
    /// Appends the encoded message to `out`.
    ///
    /// `provenance` sets the `0x8000` bit on the opcode word, and **only**
    /// there: the client sets it per connection, on the bare 2-byte word before
    /// the fields. It is a parameter because that is connection state this layer
    /// cannot see.
    ///
    /// Nothing is written before the bounds are checked *for the field that
    /// fails*, but fields before it will already have been appended. On error
    /// the caller must discard `out` back to its length before the call —
    /// [`CtoA::to_vec`] does that by construction.
    ///
    /// # Errors
    ///
    /// [`CtoAError::StringOverBound`] or [`CtoAError::ArrayOverReserve`] if a
    /// value exceeds its descriptor's `param`.
    #[allow(clippy::too_many_lines, reason = "one arm per CtoA message")]
    pub fn encode(&self, provenance: bool, out: &mut Vec<u8>) -> Result<(), CtoAError> {
        write_opcode(out, self.opcode(), provenance);
        match self {
            Self::Ping { timestamp } => write_u32(out, *timestamp),
            Self::Unnamed1(m) => {
                write_wstr(out, m.user_name.as_str_on_wire(), CLIENT_KIND_BOUND)?;
                write_wstr(out, m.computer_name.as_str_on_wire(), CLIENT_KIND_BOUND)?;
            }
            Self::Unnamed2(m) => {
                write_u32(out, m.build_id);
                write_guid(out, m.machine_id.as_guid_on_wire());
            }
            Self::CharacterDelete(m) => {
                write_u32(out, m.trans);
                write_wstr(out, m.name, NAME_BOUND)?;
            }
            Self::CharacterRename(m) | Self::CharacterPaidRename(m) => {
                write_u32(out, m.trans);
                write_wstr(out, m.old_name, NAME_BOUND)?;
                write_wstr(out, m.new_name, NAME_BOUND)?;
            }
            Self::Unnamed8(m) => {
                write_u32(out, m.unnamed_04);
                write_wstr(out, m.name, NAME_BOUND)?;
            }
            Self::CharacterSetData(m) => {
                write_u32(out, m.trans);
                write_wstr(out, m.name, NAME_BOUND)?;
                write_array(out, m.summary, SUMMARY_RESERVE)?;
            }
            Self::CharacterSelect(m) => {
                write_u32(out, m.trans);
                write_wstr(out, m.name, NAME_BOUND)?;
            }
            Self::Disconnect { unnamed_04 } => write_u32(out, *unnamed_04),
            Self::SetPlayerStatus { status } => write_u32(out, *status),
            Self::SetLanguage { language } => write_u32(out, *language),
            Self::MotdCrc { crc32 } => write_u32(out, *crc32),
            Self::AccountSetEulaVersion { version } => out.push(*version),
            Self::AccountResendEmail { trans } | Self::ShopGetPromotionBits { trans } => {
                write_u32(out, *trans);
            }
            Self::RequestGuildHall(m) => {
                write_u32(out, m.trans);
                write_u32(out, m.map_type);
                write_u32(out, m.map_id);
                write_u32(out, m.region);
                write_u32(out, m.territory);
                write_guid(out, &m.guid);
            }
            Self::RequestGameInstance(m) => {
                write_u32(out, m.trans);
                write_u32(out, m.map_type);
                write_u32(out, m.map_id);
                write_u32(out, m.region);
                write_u32(out, m.territory);
                write_u32(out, m.language);
            }
            Self::AccountLoginPortal(m) => {
                write_u32(out, m.trans);
                write_guid(out, m.user_id.as_guid_on_wire());
                write_guid(out, m.game_token.as_guid_on_wire());
                write_wstr(out, m.character_name, NAME_BOUND)?;
                write_wstr(out, PORTAL_CLIENT_KIND, CLIENT_KIND_BOUND)?;
            }
            Self::SendText(m) => write_wstr(out, m.text, SEND_TEXT_BOUND)?,
            Self::AccountSetAuthDataBegin { trans, total } => {
                write_u32(out, *trans);
                write_u32(out, *total);
            }
            Self::AccountSetAuthDataChunk(m) => {
                write_u32(out, m.trans);
                write_array(out, m.chunk, AUTH_DATA_CHUNK)?;
            }
            Self::QueryInstanceCount {
                trans,
                game_type,
                territory,
                mission,
            } => {
                write_u32(out, *trans);
                write_u32(out, *game_type);
                write_u32(out, *territory);
                write_u32(out, *mission);
            }
            Self::FriendUpdate(m) => {
                write_u32(out, m.trans);
                write_u32(out, m.state);
                write_guid(out, &m.guid);
            }
            Self::FriendAdd(m) => {
                write_u32(out, m.trans);
                write_u32(out, m.state);
                write_wstr(out, m.character_name, NAME_BOUND)?;
                write_wstr(out, m.friend_name, NAME_BOUND)?;
            }
            Self::FriendSetName(m) => {
                write_u32(out, m.trans);
                write_guid(out, &m.guid);
                write_wstr(out, m.name, NAME_BOUND)?;
            }
            Self::AccountCreateByKey(m) => {
                write_u32(out, m.trans);
                write_wstr(out, m.name, ACCOUNT_NAME_BOUND)?;
                out.extend_from_slice(m.digest);
                write_wstr(out, m.key.0, ACCESS_KEY_BOUND)?;
            }
            Self::AccessKeyGetType(m) => {
                write_u32(out, m.trans);
                write_wstr(out, m.key.0, ACCESS_KEY_BOUND)?;
            }
            Self::AccountAddCdKey(m) => {
                write_u32(out, m.trans);
                write_u32(out, m.unnamed_08);
                write_wstr(out, m.key.0, ACCESS_KEY_BOUND)?;
            }
        }
        Ok(())
    }

    /// Encodes into a fresh `Vec`.
    ///
    /// The allocation-free form is [`CtoA::encode`], which appends into a
    /// send buffer the caller reuses.
    ///
    /// # Errors
    ///
    /// As [`CtoA::encode`].
    pub fn to_vec(&self, provenance: bool) -> Result<Vec<u8>, CtoAError> {
        let mut out = Vec::new();
        self.encode(provenance, &mut out)?;
        Ok(out)
    }

    /// The opcode, unmasked.
    #[must_use]
    pub const fn opcode(&self) -> u16 {
        match self {
            Self::Ping { .. } => opcode::PING,
            Self::Unnamed1(_) => opcode::UNNAMED_1,
            Self::Unnamed2(_) => opcode::UNNAMED_2,
            Self::CharacterDelete(_) => opcode::CHARACTER_DELETE,
            Self::CharacterRename(_) => opcode::CHARACTER_RENAME,
            Self::CharacterPaidRename(_) => opcode::CHARACTER_PAID_RENAME,
            Self::Unnamed8(_) => opcode::UNNAMED_8,
            Self::CharacterSetData(_) => opcode::CHARACTER_SET_DATA,
            Self::CharacterSelect(_) => opcode::CHARACTER_SELECT,
            Self::Disconnect { .. } => opcode::DISCONNECT,
            Self::SetPlayerStatus { .. } => opcode::SET_PLAYER_STATUS,
            Self::SetLanguage { .. } => opcode::SET_LANGUAGE,
            Self::MotdCrc { .. } => opcode::MOTD_CRC,
            Self::AccountSetEulaVersion { .. } => opcode::ACCOUNT_SET_EULA_VERSION,
            Self::AccountResendEmail { .. } => opcode::ACCOUNT_RESEND_EMAIL,
            Self::RequestGuildHall(_) => opcode::REQUEST_GUILD_HALL,
            Self::RequestGameInstance(_) => opcode::REQUEST_GAME_INSTANCE,
            Self::ShopGetPromotionBits { .. } => opcode::SHOP_GET_PROMOTION_BITS,
            Self::AccountLoginPortal(_) => opcode::ACCOUNT_LOGIN_PORTAL,
            Self::SendText(_) => opcode::SEND_TEXT,
            Self::AccountSetAuthDataBegin { .. } => opcode::ACCOUNT_SET_AUTH_DATA_BEGIN,
            Self::AccountSetAuthDataChunk(_) => opcode::ACCOUNT_SET_AUTH_DATA_CHUNK,
            Self::QueryInstanceCount { .. } => opcode::QUERY_INSTANCE_COUNT,
            Self::FriendUpdate(_) => opcode::FRIEND_UPDATE,
            Self::FriendAdd(_) => opcode::FRIEND_ADD,
            Self::FriendSetName(_) => opcode::FRIEND_SET_NAME,
            Self::AccountCreateByKey(_) => opcode::ACCOUNT_CREATE_BY_KEY,
            Self::AccessKeyGetType(_) => opcode::ACCESS_KEY_GET_TYPE,
            Self::AccountAddCdKey(_) => opcode::ACCOUNT_ADD_CD_KEY,
        }
    }
}

#[cfg(test)]
mod tests;
