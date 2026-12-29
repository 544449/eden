//! Chat and system-text payloads of the typed layer: `StoC 14`, `93`–`97`
//! and `262` (named in [`crate::game::opcode::StocOpcode`]).
//!
//! **Every string here is content or a third party's identity**: a chat body is private correspondence, a sender name
//! and a guild tag identify someone who never consented. So each has its own
//! type whose `Debug` prints a length and nothing else, and nothing in this
//! crate logs them. Eden sends no chat (`CtoS 100` has a format and no
//! sender).
//!
//! Chat text is a **coded string**, kept as received;
//! resolving and validating it is the UI's.

/// Declares a units wrapper whose `Debug` prints the length only.
macro_rules! redacted_units {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, Default)]
        pub struct $name(pub Vec<u16>);

        impl core::fmt::Debug for $name {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                write!(f, "{}([redacted; {} units])", stringify!($name), self.0.len())
            }
        }
    };
}

redacted_units! {
    /// Coded chat or system text, UTF-16 units as received. **Content.**
    ChatText
}

redacted_units! {
    /// A sender's character name (`95`'s `wstr[8]`, `96`'s `wstr[32]`).
    /// **Third-party personal data.**
    SenderName
}

redacted_units! {
    /// A sender's guild tag, `96`'s second string (`wstr[6]`; the chat log
    /// composes `Name [TAG]` for an external message). **Third-party data.**
    GuildTag
}

/// A comm type: the receive channel byte (colours by value). Most values' names are unknown, so it
/// stays a number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CommChannel(pub u8);

/// `94`'s player slot for "no player": the system (no ignore check, and the
/// local player's sex suffix).
pub const SYSTEM_SENDER_SLOT: u16 = 0;

/// `262`'s ring: the client keeps the last 16 sent texts and acts only on
/// `index < 0x10`.
pub const UNDELIVERED_RING_SLOTS: u32 = 0x10;

/// `14`: the same shape as `AtoC 13`'s net event; the client treats both alike.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct SystemText {
    /// The client's net-error code: it selects the error's string.
    pub reason: u32,
    /// A numeric template parameter (param 1).
    pub value: u32,
    /// `wstr[256]`, a literal template parameter (param 7). Content.
    pub str1: ChatText,
    /// `wstr[256]`, a literal template parameter (param 8). Content.
    pub str2: ChatText,
}

impl SystemText {
    /// A text built outside this crate (a mock or a
    /// test that speaks for the server).
    #[must_use]
    pub const fn new(reason: u32, value: u32, str1: ChatText, str2: ChatText) -> Self {
        Self {
            reason,
            value,
            str1,
            str2,
        }
    }
}
