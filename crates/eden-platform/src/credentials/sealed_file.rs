//! Eden's credential file on Android, as data: the plaintext the Keystore
//! key seals, and the file around the sealed bytes. The Keystore side is
//! `android`; this part has no JVM, so it is tested on every platform.
//!
//! Eden-original; no reference-project provenance.
//!
//! - Plaintext: the account's UTF-8 length (u16, little-endian), the
//!   account, then the password's UTF-8.
//! - File: a format byte ([`FORMAT`]), the nonce's length (one byte), the
//!   nonce, then the sealed plaintext (AES-GCM, its tag at the end).

use eden_core::Password;

use super::StoredCredential;

/// The file's format byte.
const FORMAT: u8 = 1;

/// The Keystore alias of Eden's key for `target`: Eden-owned, never another
/// program's.
pub(super) fn key_alias(target: &str) -> String {
    format!("eden-credential:{target}")
}

/// The credential file's name for `target`, in the app's no-backup folder.
pub(super) fn file_name(target: &str) -> String {
    format!("{target}.credential")
}

/// `account` and `password` as the plaintext to seal; `None` for an account
/// too long to frame or an empty password. The caller wipes the result.
pub(super) fn plaintext(account: &str, password: &Password) -> Option<Vec<u8>> {
    let password = password.opaque_on_wire().as_bytes_on_wire();
    let length = u16::try_from(account.len()).ok()?;
    if password.is_empty() {
        return None;
    }
    let mut plain = Vec::with_capacity(
        2_usize
            .checked_add(account.len())?
            .checked_add(password.len())?,
    );
    plain.extend_from_slice(&length.to_le_bytes());
    plain.extend_from_slice(account.as_bytes());
    plain.extend_from_slice(password);
    Some(plain)
}

/// The unsealed plaintext as the kept credential: a framed account and a
/// non-empty UTF-8 password; `None` otherwise (the caller deletes the file).
/// `plain` is zeroed either way.
pub(super) fn credential(plain: &mut [u8]) -> Option<StoredCredential> {
    let read = (|| {
        let (length, rest) = plain.split_first_chunk::<2>()?;
        let (account, password) =
            rest.split_at_checked(usize::from(u16::from_le_bytes(*length)))?;
        let account = std::str::from_utf8(account).ok()?.to_owned();
        let password = std::str::from_utf8(password)
            .ok()
            .filter(|p| !p.is_empty())?;
        Some(StoredCredential {
            account,
            password: Password::new(password.to_owned()),
        })
    })();
    plain.fill(0);
    std::hint::black_box(&plain);
    read
}

/// The file's bytes around `nonce` and `sealed`; `None` for a nonce too long
/// to frame.
pub(super) fn file_bytes(nonce: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let length = u8::try_from(nonce.len()).ok()?;
    let mut bytes = vec![FORMAT, length];
    bytes.extend_from_slice(nonce);
    bytes.extend_from_slice(sealed);
    Some(bytes)
}

/// The nonce and the sealed bytes of a file; `None` for a file Eden did not
/// write in this format (the caller deletes it).
pub(super) fn split_file(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (&[format, length], rest) = bytes.split_first_chunk::<2>()?;
    if format != FORMAT || length == 0 {
        return None;
    }
    let (nonce, sealed) = rest.split_at_checked(usize::from(length))?;
    (!sealed.is_empty()).then_some((nonce, sealed))
}

/// Whether a refusal to open the file is final: the Java exception's class
/// says that the sealed bytes are not this key's, or that the key is void.
/// Any other failure may pass (a busy or restarting Keystore).
pub(super) fn refused_for_good(exception: &str) -> bool {
    matches!(
        exception,
        "javax.crypto.AEADBadTagException"
            | "android.security.keystore.KeyPermanentlyInvalidatedException"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        credential, file_bytes, file_name, key_alias, plaintext, refused_for_good, split_file,
    };
    use eden_core::Password;

    /// Catches a kept sign-in deleted for a failure that passes.
    #[test]
    fn only_a_wrong_tag_or_a_void_key_is_final() {
        assert!(refused_for_good("javax.crypto.AEADBadTagException"));
        assert!(refused_for_good(
            "android.security.keystore.KeyPermanentlyInvalidatedException"
        ));
        for passing in [
            "java.security.ProviderException",
            "java.security.KeyStoreException",
            "java.security.UnrecoverableKeyException",
            "javax.crypto.IllegalBlockSizeException",
            "UNKNOWN",
            "",
        ] {
            assert!(!refused_for_good(passing), "{passing}");
        }
    }

    #[test]
    fn the_names_are_edens_own_per_target() {
        assert_eq!(key_alias("Eden"), "eden-credential:Eden");
        assert_eq!(file_name("Eden test 1"), "Eden test 1.credential");
    }

    #[test]
    fn a_credential_round_trips_through_the_plaintext_and_is_wiped() {
        let mut plain =
            plaintext("a@example.invalid", &Password::new("pw".to_owned())).expect("framed");
        let read = credential(&mut plain).expect("decodes");
        assert_eq!(read.account, "a@example.invalid");
        assert_eq!(
            read.password.opaque_on_wire().as_str_on_wire().ok(),
            Some("pw")
        );
        assert!(plain.iter().all(|&b| b == 0));
        assert!(plaintext("a", &Password::new(String::new())).is_none());
        for mut bad in [
            vec![],
            vec![5, 0, b'a'],
            vec![1, 0, b'a'],
            vec![1, 0, b'a', 0xff],
        ] {
            assert!(credential(&mut bad).is_none());
            assert!(bad.iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn only_a_file_in_edens_format_splits() {
        let bytes = file_bytes(&[7; 12], &[9; 20]).expect("framed");
        assert_eq!(split_file(&bytes), Some((&[7_u8; 12][..], &[9_u8; 20][..])));
        assert!(split_file(&[]).is_none());
        assert!(split_file(&[2, 12]).is_none(), "another format");
        assert!(split_file(&bytes[..14]).is_none(), "nothing sealed");
    }
}
