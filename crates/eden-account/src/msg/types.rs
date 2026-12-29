//! The values the account link carries that are not plain integers: a
//! [`Guid`], the five identifiers that are redacted, and the [`NetAddress`]
//! that hands the session to the game server.
//!
//! # Redaction — and it stops at this module's edge
//!
//! **Bearer tokens and account identifiers, not credentials; redact for
//! impersonation and correlation, not secrecy.**
//!
//! ⚠ **That is `msg`'s line, not the crate's**, and quoting it as the crate's
//! is the specific error [`crate`]'s canonical table exists to prevent: key
//! material is a category the line's own test waves straight through, and it
//! lives in [`crate::crypto`].
//!
//! **The five categories, their harms and which field is in which are
//! [`crate`]'s table** — one statement, cited, not restated here. What this
//! module owns is the *types* that implement it: [`GameToken`], [`UserId`],
//! [`UserName`], [`ComputerName`] and [`MachineId`], each documented below
//! with the client behaviour it comes from.
//!
//! **The deciding property is bearer-or-correlation, not derivability and
//! not secrecy.** None of them is secret, and that is precisely why nothing
//! else in the pipeline will protect them: an *"is it secret?"* test waves all
//! three through, and a *"can it be inverted?"* test never engages because
//! there is nothing to invert.
//!
//! There is still no `Password` and no `OtpCode`. Neither `CtoA 56` nor `CtoA 1`
//! carries them.
//!
//! [`Guid`] itself also redacts its `Debug`, which is **one step beyond** that table. The reason:
//! a `Guid` decoded from this link is often *another player's* account identifier, arriving in
//! `AtoC 10`/`11`/`16`. Correlation is exactly what the rule redacts for. Costs nothing:
//! [`Guid::as_bytes`] is the accessor, and a test asserts on that rather than on `Debug`.
//!
//! [`Opaque`](eden_core::Opaque) and the no-`len()` rule are **not**
//! load-bearing here: a `Guid` is fixed 16 bytes and leaks nothing by length.

use core::fmt;
use std::net::Ipv4Addr;

/// A 16-byte game `Guid`, exactly as it sits on the wire.
///
/// The descriptor is `blob(16)` — type 5, `param` 16 — which is **16 raw
/// bytes with no length prefix in either direction**.
/// Nothing about the internal structure
/// of those bytes is known or needed; this type does not claim they are a
/// UUID of any particular variant.
///
/// Owned rather than borrowed, against the usual rule, because 16 bytes is
/// smaller than the `&[u8]` that would point at them and because a `Copy`
/// value keeps the message structs free of a lifetime they would otherwise
/// carry for nothing.
///
/// `Debug` is redacting — see the module docs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Guid([u8; Guid::LEN]);

impl Guid {
    /// Bytes in a `Guid`, and the `param` of every `blob` descriptor that
    /// carries one on this channel.
    pub const LEN: usize = 16;

    /// Wraps the 16 wire bytes.
    #[must_use]
    pub const fn new(bytes: [u8; Self::LEN]) -> Self {
        Self(bytes)
    }

    /// The 16 wire bytes, in wire order.
    ///
    /// Named plainly rather than `_on_wire`: unlike a credential this is not
    /// an audited escape, only a redacted-rendering convention. Anything that
    /// *logs* the result is the defect, and that is a review obligation,
    /// not something a name can enforce.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; Self::LEN] {
        &self.0
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted guid]")
    }
}

eden_core::redacted_newtype!(
    /// The portal-issued account identifier, `CtoA 56` field 2.
    ///
    /// **A permanent account identifier** — a correlation property that an
    /// *"is it secret?"* test waves straight through, which is why it is
    /// redacted. It is
    /// portal-issued, arrives already opaque, and the client transforms it
    /// not at all, so there is nothing to invert and nothing that being
    /// irreversible would buy.
    ///
    /// **Declared here rather than in `eden-core`**, though the type belongs
    /// there. See the crate docs' "Open seams".
    pub struct UserId(Guid) as "user id"
);

impl UserId {
    /// The `Guid` the encoder appends, and the only route back out.
    ///
    /// `_on_wire` follows `eden_core::Opaque`'s convention: the name is for
    /// the grep, not for the reader.
    #[must_use]
    pub const fn as_guid_on_wire(&self) -> &Guid {
        &self.0
    }
}

eden_core::redacted_newtype!(
    /// The portal-issued game token, `CtoA 56` field 3.
    ///
    /// **A bearer token — credential-equivalent for its lifetime**, which is
    /// the sharper half of the redaction rule. Everything else in
    /// [`UserId`]'s note applies verbatim.
    pub struct GameToken(Guid) as "game token"
);

impl GameToken {
    /// The `Guid` the encoder appends, and the only route back out.
    #[must_use]
    pub const fn as_guid_on_wire(&self) -> &Guid {
        &self.0
    }
}

eden_core::redacted_newtype!(
    /// The Windows user name, `CtoA 1` field 1 — `GetUserNameA`, converted
    /// ANSI → UTF-16 and capped at 32 wide characters.
    ///
    /// **Correlating PII at OS scope** ([`crate`]'s table, row 3), and this
    /// is a different harm from [`UserId`] rather than a larger amount of it:
    /// a Windows user name is the same value other software on that machine
    /// logs, so leaking it **joins Eden's logs to the logs of unrelated
    /// programs** rather than merely linking Eden sessions to each other. It
    /// is also very often a real person's given name.
    ///
    /// It is not secret, is not a credential, and nothing is derived from it
    /// — which is the point. The properties that usually trigger protection
    /// are all absent, so nothing else in the pipeline will protect it.
    pub struct UserName(String) as "user name"
);

impl UserName {
    /// The string the encoder appends, and the only route back out.
    #[must_use]
    pub fn as_str_on_wire(&self) -> &str {
        &self.0
    }
}

eden_core::redacted_newtype!(
    /// The Windows computer name, `CtoA 1` field 2 — `GetComputerNameA`,
    /// converted ANSI → UTF-16 and capped at 32 wide characters.
    ///
    /// **Correlating PII at OS scope** ([`crate`]'s table, row 3), for the
    /// same reason as [`UserName`]: it is a value unrelated software on the
    /// same machine also logs, so it correlates *outside* the publisher's
    /// namespace. Weaker than [`MachineId`], which survives a rename.
    pub struct ComputerName(String) as "computer name"
);

impl ComputerName {
    /// The string the encoder appends, and the only route back out.
    #[must_use]
    pub fn as_str_on_wire(&self) -> &str {
        &self.0
    }
}

eden_core::redacted_newtype!(
    /// The persisted install fingerprint, `CtoA 2` field 2.
    ///
    /// ⚠ **Not a GUID and not a hash.** The value is **written to a 24-byte
    /// file and reused across runs**, regenerated only when a stored hash of
    /// the computer name no longer matches. So it is not computed fresh from
    /// the machine — it is **stored**, and it is an install/device fingerprint
    /// by construction.
    ///
    /// **That makes it the strongest correlator in the crate** — its own row
    /// in [`crate`]'s table rather than a variant of row 3 — and stronger
    /// than [`ComputerName`] specifically: renaming the machine regenerates
    /// it, but nothing else does, so it ties together every login from one
    /// install and keeps doing so after a rename would have broken the
    /// name-based link.
    ///
    /// It is 16 bytes on the wire — a `blob(16)`, like every other fixed
    /// binary field on this channel — but the width is all it shares with a
    /// [`Guid`], and the type is separate so that nothing reaches for a
    /// `Guid`'s vocabulary by accident.
    pub struct MachineId(Guid) as "machine id"
);

impl MachineId {
    /// The 16 wire bytes the encoder appends, and the only route back out.
    #[must_use]
    pub const fn as_guid_on_wire(&self) -> &Guid {
        &self.0
    }
}

/// The 24-byte `NetAddress` field: `sockaddr_in`'s first eight bytes, then
/// sixteen bytes of padding.
///
/// Carried by `AtoC 8 LocationError` and `AtoC 9 RedirectClientResponse`,
/// where it is the whole point of the message — the B → C handoff
/// ("The B → C handoff").
///
/// | Off | Width | Content |
/// |---|---|---|
/// | `+0x00` | u16 LE | `sa_family`, `2` = `AF_INET` |
/// | `+0x02` | u16 **BE** | port |
/// | `+0x04` | 4 B | IPv4 address |
/// | `+0x08` | 16 B | padding, zero |
///
/// **The port is big-endian**, network order.
///
/// **The address bytes are not byte-swapped here**, and that is forced
/// rather than chosen: `sin_addr` is network order by definition, and
/// `Ipv4Addr::from([u8; 4])` reads its argument in that same order, so the
/// decode is the identity on those four bytes. Anything that swapped them
/// would print the quad backwards.
///
/// The 16 padding bytes are consumed and discarded. Assumed: they are IPv6
/// headroom; nothing here depends on it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NetAddress {
    /// `sa_family`, unvalidated. Expected to be [`AF_INET`](Self::AF_INET); see
    /// [`NetAddress::socket_addr`] for the checked projection.
    pub family: u16,
    /// The port, in host order — already `ntohs`-ed out of the wire's
    /// big-endian field.
    pub port: u16,
    /// The IPv4 address.
    pub addr: Ipv4Addr,
}

impl NetAddress {
    /// Bytes the field occupies on the wire and in the unpacked struct alike:
    /// `blob(24)` is fixed and unprefixed in both.
    pub const LEN: usize = 24;

    /// `sa_family` for IPv4.
    pub const AF_INET: u16 = 2;

    /// The address as a `SocketAddrV4`, or `None` if `family` is not
    /// [`AF_INET`](Self::AF_INET).
    ///
    /// The check is here rather than in the parser deliberately: a family
    /// this crate does not recognise is not a *wire* violation, so rejecting it
    /// during the descriptor walk would invent a protocol rule. The caller
    /// that wants to open a socket is the one that needs an `AF_INET`, and
    /// this is where it says so.
    #[must_use]
    pub fn socket_addr(&self) -> Option<std::net::SocketAddrV4> {
        (self.family == Self::AF_INET).then(|| std::net::SocketAddrV4::new(self.addr, self.port))
    }
}

#[cfg(test)]
mod tests {
    use super::{ComputerName, GameToken, Guid, MachineId, NetAddress, UserId, UserName};
    use std::net::Ipv4Addr;

    #[test]
    fn a_guid_never_renders_its_bytes() {
        let g = Guid::new([
            0xde, 0xad, 0xbe, 0xef, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
        ]);
        let rendered = format!("{g:?}");
        assert_eq!(rendered, "[redacted guid]");
        assert!(!rendered.contains("de"));
        assert!(!rendered.contains("ad"));
        // The accessor is the one route, and it hands over the real bytes --
        // a redaction that also lied to the encoder would be useless.
        assert_eq!(g.as_bytes()[0], 0xde);
    }

    #[test]
    fn the_two_portal_identifiers_never_render_their_guid() {
        let inner = Guid::new([0xAB; Guid::LEN]);
        let user = UserId::new(inner);
        let token = GameToken::new(inner);

        assert_eq!(format!("{user:?}"), "[redacted user id]");
        assert_eq!(user.to_string(), "[redacted]");
        assert_eq!(format!("{token:?}"), "[redacted game token]");
        assert_eq!(token.to_string(), "[redacted]");

        for rendering in [
            format!("{user:?}"),
            user.to_string(),
            format!("{token:?}"),
            token.to_string(),
        ] {
            assert!(!rendering.contains("ab"), "{rendering}");
            assert!(!rendering.contains("171"), "{rendering}"); // 0xAB as decimal
        }

        // The wire escape still yields the real bytes.
        assert_eq!(user.as_guid_on_wire().as_bytes(), &[0xAB; Guid::LEN]);
        assert_eq!(token.as_guid_on_wire().as_bytes(), &[0xAB; Guid::LEN]);
    }

    #[test]
    fn the_three_environment_identifiers_never_render_their_value() {
        // None of these is secret, which is the whole reason they need a type
        // to protect them: an "is it secret?" test waves all three through.
        let user = UserName::new("username".to_owned());
        let computer = ComputerName::new("COMPANY-LAPTOP-07".to_owned());
        let machine = MachineId::new(Guid::new([0xCD; Guid::LEN]));

        assert_eq!(format!("{user:?}"), "[redacted user name]");
        assert_eq!(format!("{computer:?}"), "[redacted computer name]");
        assert_eq!(format!("{machine:?}"), "[redacted machine id]");

        for rendering in [
            format!("{user:?}"),
            user.to_string(),
            format!("{computer:?}"),
            computer.to_string(),
            format!("{machine:?}"),
            machine.to_string(),
        ] {
            assert!(!rendering.contains("username"), "{rendering}");
            assert!(!rendering.contains("COMPANY"), "{rendering}");
            assert!(!rendering.contains("cd"), "{rendering}");
            assert!(!rendering.contains("205"), "{rendering}"); // 0xCD
        }

        // The wire escapes still hand over the real values.
        assert_eq!(user.as_str_on_wire(), "username");
        assert_eq!(computer.as_str_on_wire(), "COMPANY-LAPTOP-07");
        assert_eq!(machine.as_guid_on_wire().as_bytes(), &[0xCD; Guid::LEN]);
    }

    #[test]
    fn a_struct_holding_them_is_safe_under_derive_debug() {
        #[derive(Debug)]
        struct Login {
            #[allow(dead_code, reason = "read only through the derived Debug")]
            user: UserId,
            #[allow(dead_code, reason = "read only through the derived Debug")]
            token: GameToken,
        }

        let rendered = format!(
            "{:?}",
            Login {
                user: UserId::new(Guid::new([1; Guid::LEN])),
                token: GameToken::new(Guid::new([2; Guid::LEN])),
            }
        );
        assert!(rendered.contains("[redacted user id]"));
        assert!(rendered.contains("[redacted game token]"));
    }

    #[test]
    fn socket_addr_is_offered_only_for_af_inet() {
        let ok = NetAddress {
            family: NetAddress::AF_INET,
            port: 6112,
            addr: Ipv4Addr::new(203, 0, 113, 7),
        };
        let sock = ok.socket_addr().expect("AF_INET must project");
        assert_eq!(sock.port(), 6112);
        assert_eq!(*sock.ip(), Ipv4Addr::new(203, 0, 113, 7));

        let other = NetAddress { family: 10, ..ok };
        assert!(other.socket_addr().is_none());
    }
}
