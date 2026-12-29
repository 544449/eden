//! [`GameSessionConfig`]: what the game session needs that it may not invent.
//!
//! Split out of `session.rs` for size and re-exported from
//! [`super::session`], so its path there is unchanged.

use crate::game::connect::GameConnectHeader;
use crate::game::ctos::{HardwareReport, PingReply, PlatformReport};

/// The blob `CtoS 144` carries, in bytes.
pub const REQUEST_PLAYERS_BLOB_LEN: usize = 16;

/// The audio language `CtoS 145` names: English.
///
/// The client names its own, which by default follows the text language where
/// the client has voices for it (0 to 5). Eden plays no voices in any language,
/// so it asks for none but the default. To be changed when Eden plays the
/// server's voice messages (`StoC 169`); until then `CtoS 149` is not sent
/// either.
pub const AUDIO_LANGUAGE: u8 = 0;

/// What the session needs that it may not invent.
///
/// Every field is either handed over by transport B, build-coupled, or a value
/// Eden does not know — the same reason `eden-client`'s `LinkConfig` takes its
/// inputs from a caller.
pub struct GameSessionConfig {
    /// The 64-byte connect payload. `build_id`, `map_id` and the two GUIDs are
    /// the caller's; `map_id` is the one `AtoC 9 GameServerInfo` carried.
    pub header: GameConnectHeader,

    /// The client's Diffie-Hellman public value, already computed.
    ///
    /// **Not computed here.** `eden-network` may name only `eden-core` and
    /// `eden-compress`, so it holds no bignum and no cipher; the driver runs
    /// the exchange (`eden-account`'s `crypto` is where the account link's
    /// equivalent lives) and hands the public value in. At most 64 bytes —
    /// the client requires a public key of at most `0x40` bytes, and
    /// [`crate::game::connect::RawFrame::to_bytes`] enforces it.
    pub client_public: Vec<u8>,

    /// Whether to set [`crate::game::encode::PROVENANCE_MASK`] on outbound
    /// opcodes.
    ///
    /// `true` for retail. A parameter rather than a constant for
    /// [`mod@crate::game::encode`]'s stated reason.
    pub provenance: bool,

    /// The text language `CtoS 145` names (`language id`; `0`, English, by
    /// default). Its second field, the audio language, is always
    /// [`AUDIO_LANGUAGE`].
    pub language: u8,

    /// The 16-byte blob of `CtoS 144`: **the persistent system GUID**, the
    /// same 16 bytes as `CtoA 2`. Identifying — the user's value; default
    /// all-zero, which no retail client sends.
    pub request_players_blob: [u8; REQUEST_PLAYERS_BLOB_LEN],

    /// The trailing field of `CtoS 144`. Retail sends `1`; default `1`.
    pub request_players_byte: u8,

    /// What `StoC 12` is answered with.
    pub ping_reply: PingReply,

    /// `CtoS 10`, sent right after keying when present. `None`
    /// sends nothing — a known divergence from retail, not a default.
    pub hardware_report: Option<HardwareReport>,

    /// `CtoS 11`, sent right after `10` when present.
    pub platform_report: Option<PlatformReport>,
}

impl core::fmt::Debug for GameSessionConfig {
    /// Hand-written: `request_players_blob` is the persistent system GUID
    /// and is never printed; the public value is printed by length.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GameSessionConfig")
            .field("header", &self.header)
            .field("client_public_len", &self.client_public.len())
            .field("provenance", &self.provenance)
            .field("language", &self.language)
            .field("request_players_blob", &"[redacted system guid]")
            .field("request_players_byte", &self.request_players_byte)
            .field("ping_reply", &self.ping_reply)
            .field("hardware_report", &self.hardware_report)
            .field("platform_report", &self.platform_report)
            .finish()
    }
}

impl GameSessionConfig {
    /// A configuration carrying only what is known: the header, the public
    /// value, and retail's provenance bit.
    ///
    /// The identifying payloads (`request_players_blob`, the two reports)
    /// are left empty: they are the composition root's to fill.
    #[must_use]
    pub fn new(header: GameConnectHeader, client_public: Vec<u8>) -> Self {
        Self {
            header,
            client_public,
            provenance: true,
            language: 0,
            request_players_blob: [0; REQUEST_PLAYERS_BLOB_LEN],
            request_players_byte: 1,
            ping_reply: PingReply::default(),
            hardware_report: None,
            platform_report: None,
        }
    }
}
