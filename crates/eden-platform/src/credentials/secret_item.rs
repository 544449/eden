//! Eden's item in a freedesktop Secret Service keyring (Linux), as data:
//! the attributes that find it, the probe's decision and the decoding of a
//! read. The D-Bus side is `secret_service`; this part has no bus, so it is
//! tested on every platform.
//!
//! Eden-original; no reference-project provenance.

use eden_core::Password;

use super::{CredentialError, StoredCredential};

/// What went wrong talking to the keyring, as far as the outcome cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// No keyring service, or no session bus.
    Unavailable,
    /// The user dismissed the unlock prompt, or the call was called off
    /// (the bus connection closed under it).
    Dismissed,
    /// The keyring has nothing to answer with (no default collection).
    NoResult,
    /// Anything else.
    Other,
}

/// A failure as the store's error; `reason` carries no account and no
/// password (it is the bus's error text).
pub(super) fn error(failure: Failure, reason: String) -> CredentialError {
    match failure {
        Failure::Unavailable => CredentialError::NoStorage,
        Failure::Dismissed => CredentialError::Cancelled,
        Failure::NoResult | Failure::Other => CredentialError::Refused(reason),
    }
}

/// The keyring service's bus name.
pub(super) const SERVICE: &str = "org.freedesktop.secrets";
/// The attribute naming the program that owns an item.
const APPLICATION_KEY: &str = "application";
/// Eden's value of [`APPLICATION_KEY`].
const APPLICATION: &str = "eden";
/// The attribute naming Eden's entry: [`super::TARGET`], or a test's own.
const TARGET_KEY: &str = "eden-target";
/// The attribute holding the account as typed.
pub(super) const ACCOUNT_KEY: &str = "account";

/// The attributes that find Eden's entry `target`. Both are Eden's own, so
/// no other program's item (the desktop's, the game client's) matches.
pub(super) const fn search_attributes(target: &str) -> [(&'static str, &str); 2] {
    [(APPLICATION_KEY, APPLICATION), (TARGET_KEY, target)]
}

/// The attributes a write gives the item: the search's and the account.
pub(super) const fn item_attributes<'a>(
    target: &'a str,
    account: &'a str,
) -> [(&'static str, &'a str); 3] {
    let [application, target] = search_attributes(target);
    [application, target, (ACCOUNT_KEY, account)]
}

/// Whether the keyring is there: [`SERVICE`] has an owner, or the bus can
/// start it. A locked keyring is there (it asks to be unlocked when used);
/// no owner and nothing to start is no storage.
pub(super) fn service_present<'a>(
    has_owner: bool,
    activatable: impl IntoIterator<Item = &'a str>,
) -> bool {
    has_owner || activatable.into_iter().any(|name| name == SERVICE)
}

/// An item's account attribute and secret as the kept credential: a
/// non-empty UTF-8 secret and an account. `None` otherwise: an item that
/// does not decode is nothing kept (the caller deletes it). `secret` is
/// zeroed either way.
pub(super) fn decode(account: Option<&str>, secret: &mut [u8]) -> Option<StoredCredential> {
    let password = std::str::from_utf8(secret)
        .ok()
        .filter(|text| !text.is_empty())
        .map(|text| Password::new(text.to_owned()));
    secret.fill(0);
    std::hint::black_box(&secret);
    Some(StoredCredential {
        account: account?.to_owned(),
        password: password?,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        Failure, SERVICE, decode, error, item_attributes, search_attributes, service_present,
    };
    use crate::credentials::CredentialError;

    #[test]
    fn a_dismissed_prompt_is_cancelled_and_no_service_is_no_storage() {
        let reason = || "bus error text".to_owned();
        assert!(matches!(
            error(Failure::Dismissed, reason()),
            CredentialError::Cancelled
        ));
        assert!(matches!(
            error(Failure::Unavailable, reason()),
            CredentialError::NoStorage
        ));
        for failure in [Failure::NoResult, Failure::Other] {
            assert!(matches!(
                error(failure, reason()),
                CredentialError::Refused(text) if text == "bus error text"
            ));
        }
    }

    #[test]
    fn eden_finds_only_its_own_item() {
        let search = search_attributes("Eden test 1");
        assert_eq!(
            search,
            [("application", "eden"), ("eden-target", "Eden test 1")]
        );
        let item = item_attributes("Eden", "a@example.invalid");
        assert_eq!(item[..2], search_attributes("Eden"));
        assert_eq!(item[2], ("account", "a@example.invalid"));
    }

    #[test]
    fn a_locked_or_startable_keyring_is_storage_and_none_is_not() {
        assert!(service_present(true, []));
        assert!(service_present(false, ["org.example.Other", SERVICE]));
        assert!(!service_present(false, ["org.example.Other"]));
    }

    #[test]
    fn only_a_non_empty_utf8_secret_with_an_account_decodes_and_the_secret_is_wiped() {
        let mut secret = b"pw".to_vec();
        let read = decode(Some("a@example.invalid"), &mut secret).expect("decodes");
        assert_eq!(read.account, "a@example.invalid");
        assert_eq!(
            read.password.opaque_on_wire().as_str_on_wire().ok(),
            Some("pw")
        );
        assert_eq!(secret, [0, 0]);
        for (account, mut secret) in [
            (Some("a"), Vec::new()),
            (Some("a"), vec![0xff, 0xfe]),
            (None, b"pw".to_vec()),
        ] {
            assert!(decode(account, &mut secret).is_none());
            assert!(secret.iter().all(|&b| b == 0));
        }
    }
}
