//! `ident_hash` — the only admissible rendering of an identifier.
//!
//! Eden-original; no reference-project provenance.
//!
//! The portal's identifiers — `UserId`, login name /
//! email, account alias, account and character `Guid`s — are logged at most as
//! a stable hash, never raw. This is the algorithm, the key, and the
//! stability property that sentence turns into.
//!
//! # The seven properties, each of which is a decision
//!
//! 1. **Keyed `SipHash-1-3`**, through one process-wide
//!    `OnceLock<RandomState>`; each call takes a fresh
//!    `BuildHasher::build_hasher()` from it. No new dependency.
//! 2. **Keyed, not salt-prefixed.** The key is the 128 bits `RandomState`
//!    generates, and it is a *key*, not data fed to the hasher.
//! 3. **The key is generated once per process, never persisted, never logged,
//!    and has no accessor.** [`IdentHash`] exposes no `u64`.
//! 4. **Domain-separated by field kind** — `write_u8(kind as u8)` before the
//!    value, so the same string appearing as a login name and as an alias does
//!    not produce equal hashes, and any future weakness is confined to one
//!    field.
//! 5. **The exact bytes Eden holds** are hashed. No lowercasing, no trimming,
//!    no Unicode normalisation; `Guid`s are hashed as their 16 raw bytes,
//!    never as a rendered string, so two renderings of one `Guid` cannot
//!    produce two hashes.
//! 6. **Rendered as `#` plus the low 24 bits in lowercase hex.** Truncation is
//!    a second, unconditional barrier: even if the key leaked, a 24-bit image
//!    has millions of preimages in any realistic dictionary.
//! 7. **Not stable across runs.** Stated as the property, not as a side
//!    effect.
//!
//! # Why cross-run stability is refused
//!
//! "Stable across runs" and "not reversible" cannot both hold for an email
//! address. The input space is not merely low-entropy: for the attacker who
//! matters here — someone reading a bug report — it is frequently of **size
//! one**, because the reporter's own email address is usually in the report
//! text beside the log. Any construction producing the same digest tomorrow,
//! from a key that reader can also obtain or that does not exist, is reversed
//! by computing one candidate.
//!
//! What is delivered instead: **correlation is guaranteed within one
//! process's output and nowhere else.** Every event mentioning one identifier
//! in one log file agrees; two logs from two runs, or two users, do not
//! correlate. That is what a log reader actually needs.
//!
//! # Consequences a caller must know
//!
//! [`IdentHash`] is non-deterministic across runs and is therefore
//! inadmissible in a decision payload, in any fixture, and in any assertion
//! that compares against a committed value.
//!
//! `RandomState`'s algorithm is not guaranteed stable across Rust releases.
//! That is **correct here and must not be "fixed"**: nothing persists an
//! `IdentHash`, the key is per-process, and pinning the algorithm would be
//! work in service of a property this module deliberately declines to
//! provide.

use core::fmt;
use core::hash::{BuildHasher, Hasher};
use std::collections::hash_map::RandomState;
use std::sync::OnceLock;

/// Which identifier field a value came from, so that the same bytes in two
/// roles do not hash alike.
///
/// The portal's six identifiers, plus the system
/// `Guid` (all three of the PII fields
/// are identifiers for logging purposes — hashed, or not logged).
///
/// Discriminants are explicit because they are hashed: renumbering them
/// silently changes every hash, which matters only within a process but would
/// make two Eden versions in one log stream disagree.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum IdentKind {
    /// The portal user `Guid` — `<UserId>`, 16 raw bytes.
    UserId = 0,
    /// The login name / email — `<LoginName>`.
    LoginName = 1,
    /// A game-account alias — `<Alias>` / `<AccountAlias>`.
    AccountAlias = 2,
    /// The account `Guid` from the auth server (Leg B).
    AccountGuid = 3,
    /// The character `Guid` from the auth server (Leg B).
    CharacterGuid = 4,
    /// The persistent installation fingerprint (Leg B, `AUTH_CMSG` opcode 2).
    SystemGuid = 5,
}

/// A keyed, truncated, per-process hash of one identifier.
///
/// The only rendering of an identifier the logging rules admit,
/// under a field named `*.hash`. Exposes no `u64` and no way back to the
/// input.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct IdentHash(u32);

impl fmt::Display for IdentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06x}", self.0)
    }
}

// `%hash` and `?hash` must agree; see `Endpoint`'s note.
impl fmt::Debug for IdentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The process key. Generated on first use, never read back out.
fn process_key() -> &'static RandomState {
    static KEY: OnceLock<RandomState> = OnceLock::new();
    KEY.get_or_init(RandomState::new)
}

/// The construction, parameterised on the key so that the "it is keyed rather
/// than merely hashed" property is assertable without giving the process key
/// an accessor.
fn hash_with(key: &RandomState, kind: IdentKind, bytes: &[u8]) -> IdentHash {
    let mut hasher = key.build_hasher();
    // Domain separation first, so the kind cannot be forged by a value that
    // happens to start with the next kind's byte.
    hasher.write_u8(kind as u8);
    hasher.write(bytes);
    let full = hasher.finish();
    // Low 24 bits. `try_from` cannot fail after the mask; it is written this
    // way rather than as `as u32` so no truncating cast appears in a crate
    // whose lint policy exists to make truncating casts visible.
    IdentHash(u32::try_from(full & 0x00ff_ffff).unwrap_or(0))
}

/// Hashes one identifier for logging.
///
/// See the [module docs](self) for the guarantees and, more importantly, for
/// the one guarantee deliberately not provided: the result is **not stable
/// across runs**, so it must never be compared against a committed value.
///
/// # Example
///
/// ```
/// use eden_core::{IdentKind, ident_hash};
///
/// let email = "sentinel@example.invalid";
/// let rendered = ident_hash(IdentKind::LoginName, email.as_bytes()).to_string();
///
/// assert_eq!(rendered.len(), 7);
/// assert!(rendered.starts_with('#'));
/// assert!(!rendered.contains("sentinel"));
/// ```
#[must_use]
pub fn ident_hash(kind: IdentKind, bytes: &[u8]) -> IdentHash {
    hash_with(process_key(), kind, bytes)
}

#[cfg(test)]
mod tests {
    use super::{IdentHash, IdentKind, hash_with, ident_hash};
    use std::collections::hash_map::RandomState;

    const EMAIL: &[u8] = b"sentinel@example.invalid";

    #[test]
    fn stable_within_a_process_for_one_input() {
        // The property a log reader actually needs: "these fourteen lines are
        // about the same account".
        let a = ident_hash(IdentKind::LoginName, EMAIL);
        let b = ident_hash(IdentKind::LoginName, EMAIL);
        assert_eq!(a, b);
        assert_eq!(a.to_string(), b.to_string());
    }

    #[test]
    fn differs_across_kinds_for_the_same_input() {
        // Property 4. The same string as a login name and as an alias must
        // not produce equal hashes.
        let name = ident_hash(IdentKind::LoginName, b"SentinelAlias");
        let alias = ident_hash(IdentKind::AccountAlias, b"SentinelAlias");
        assert_ne!(name, alias);
    }

    #[test]
    fn every_kind_is_domain_separated_from_every_other() {
        let kinds = [
            IdentKind::UserId,
            IdentKind::LoginName,
            IdentKind::AccountAlias,
            IdentKind::AccountGuid,
            IdentKind::CharacterGuid,
            IdentKind::SystemGuid,
        ];
        let mut seen: Vec<IdentHash> = kinds
            .iter()
            .map(|k| ident_hash(*k, b"the same sixteen"))
            .collect();
        let count = seen.len();
        seen.sort_unstable_by_key(std::string::ToString::to_string);
        seen.dedup();
        // A 24-bit image makes a genuine collision possible at ~1 in 5.6
        // million per pair; six values give 15 pairs, so this asserting
        // exactly `count` is safe enough to be a hard assertion and is worth
        // more than a weaker one that could not catch a missing `write_u8`.
        assert_eq!(seen.len(), count, "two kinds produced the same hash");
    }

    #[test]
    fn renders_as_hash_plus_six_lowercase_hex_digits() {
        // Property 6, and the form the logs already use: `#3f9c21`.
        let rendered = ident_hash(IdentKind::UserId, &[0u8; 16]).to_string();
        assert_eq!(rendered.len(), 7);
        assert!(rendered.starts_with('#'));
        assert!(
            rendered[1..]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(
            format!("{:?}", ident_hash(IdentKind::UserId, &[0u8; 16])),
            rendered
        );
    }

    #[test]
    fn contains_no_substring_of_its_input() {
        let rendered = ident_hash(IdentKind::LoginName, EMAIL).to_string();
        let email = core::str::from_utf8(EMAIL).expect("ascii");
        for start in 0..email.len() {
            for end in (start + 3)..=email.len() {
                assert!(
                    !rendered.contains(&email[start..end]),
                    "rendering leaked a substring of the input"
                );
            }
        }
    }

    #[test]
    fn a_different_key_gives_a_different_hash() {
        // The assertion that proves it is *keyed* rather than merely hashed.
        // Two independently
        // generated `RandomState`s stand in for two processes.
        let a = hash_with(&RandomState::new(), IdentKind::LoginName, EMAIL);
        let b = hash_with(&RandomState::new(), IdentKind::LoginName, EMAIL);
        assert_ne!(
            a, b,
            "two process keys produced the same hash; either the key is not \
             in play or a 1-in-16M collision was drawn -- re-run once"
        );
    }

    #[test]
    fn guids_are_hashed_as_bytes_not_as_a_rendering() {
        // Property 5, stated as a caller obligation and asserted as the
        // difference it makes: the two renderings of one GUID must not be
        // able to produce two hashes, which they will if a caller passes a
        // string.
        let raw: [u8; 16] = [
            0xde, 0xad, 0xbe, 0xef, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0x0a, 0x0b,
        ];
        let from_bytes = ident_hash(IdentKind::UserId, &raw);
        let rendered = "deadbeef-0001-0203-0405-060708090a0b";
        let from_string = ident_hash(IdentKind::UserId, rendered.as_bytes());
        assert_ne!(
            from_bytes, from_string,
            "if these agreed, the byte form would not be the canonical one"
        );
    }
}
